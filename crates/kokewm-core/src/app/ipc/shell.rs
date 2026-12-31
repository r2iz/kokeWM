// SPDX-License-Identifier: GPL-3.0-or-later
//! kokectl's `toplevel`, `workspace` and `session` commands (m6-plan I4; ADR-020 decisions 13 to
//! 16): the toplevels and workspaces as a taskbar sees them, and what is asked of them. What a
//! taskbar asks too goes through the same decision points as the protocols: a toplevel's
//! activate, close and states are a taskbar's requests of wlr-foreign-toplevel-management
//! (`State::taskbar_request`: the policy's `Toplevel` request, its rows of the lock and the
//! stand-in), a workspace's activate an ext-workspace activate and commit
//! (`State::kokectl_activate_workspace`: the policy's switch of the group, the bundle's drops
//! and the lock); those answers tell what was asked, not what the policy decided. A move, a
//! resize and a send, which no taskbar has, are carried out (`policy::window_requests`).
//! Titles never leave kokeWM.

use koke_ipc::{ErrorCode, Response, StateChange, WindowSelector, WindowState, reply};

use super::{IpcTarget, observe};
use crate::app::State;
use crate::app::policy::toplevel::TaskbarAction;
use crate::app::policy::window_requests::WindowRequestError;
use crate::app::workspaces::WorkspaceActivateError;
use crate::wm::WindowId;
use crate::wm::export::{ExportId, ToplevelState};
use crate::wm::groups::GroupId;

/// `toplevel list`: the mapped toplevels in the order they mapped, as the subscribers'
/// `toplevels` tells them, with where they are and their workspaces.
pub(crate) fn toplevel_list(state: &mut State) -> reply::ToplevelList {
    state.refresh_published();
    let list = state.toplevel_list();
    let windows = list.list().iter().map(|toplevel| list.window(toplevel.id));
    let toplevels = observe::toplevels(state)
        .into_iter()
        .zip(windows)
        .map(|(info, window)| reply::ListedToplevel {
            info,
            geometry: window
                .and_then(|id| state.windows.rect(id))
                .map(|rect| reply::Geometry {
                    x: rect.left(),
                    y: rect.top(),
                    width: rect.width(),
                    height: rect.height(),
                }),
            workspace: window
                .and_then(|id| state.windows.group(id))
                .map(|group| group.0),
        })
        .collect();
    reply::ToplevelList { toplevels }
}

/// A mapped toplevel a request names.
pub(super) struct Selected {
    pub(super) toplevel: ExportId,
    states: ToplevelState,
}

/// The mapped toplevel `selector` names now; else the `not_found` that says so.
pub(super) fn selected(state: &mut State, selector: &WindowSelector) -> Result<Selected, Response> {
    state.refresh_published();
    let list = state.toplevel_list();
    let toplevel = list.list().iter().find(|toplevel| match selector {
        WindowSelector::Focused => toplevel.state.focused,
        WindowSelector::Id(id) => list.identifier(toplevel.id) == *id,
    });
    match toplevel {
        Some(toplevel) => Ok(Selected {
            toplevel: toplevel.id,
            states: toplevel.state,
        }),
        None => Err(not_found(selector)),
    }
}

/// The answer for a `selector` that names no mapped toplevel.
pub(super) fn not_found(selector: &WindowSelector) -> Response {
    let why = match selector {
        WindowSelector::Focused => "no window has the focus".to_owned(),
        WindowSelector::Id(id) => format!("no mapped window has the identifier {id:?}"),
    };
    Response::error(ErrorCode::NotFound, why)
}

/// The identifier of the mapped toplevel with the focus; else the `not_found` that says so.
pub(super) fn focused(state: &mut State) -> Result<String, Response> {
    let selected = selected(state, &WindowSelector::Focused)?;
    Ok(state.toplevel_list().identifier(selected.toplevel))
}

/// `toplevel activate|close WINDOW`: the toplevel goes the way a taskbar's `action` goes;
/// `not_found` when `window` names no mapped one.
pub(crate) fn toplevel_action(
    state: &mut State,
    window: &WindowSelector,
    action: TaskbarAction,
) -> Response {
    toplevel_asked(state, window, |_| action)
}

/// `toplevel maximize|minimize|fullscreen WINDOW on|off|toggle`: the toplevel goes the way a
/// taskbar's request of the state goes, a toggle's as it is when it is asked; `not_found` when
/// `window` names no mapped one.
pub(crate) fn toplevel_state(
    state: &mut State,
    window: &WindowSelector,
    which: WindowState,
    to: StateChange,
) -> Response {
    toplevel_asked(state, window, |now| {
        let has = match which {
            WindowState::Maximized => now.maximized,
            WindowState::Minimized => now.minimized,
            WindowState::Fullscreen => now.fullscreen,
        };
        let on = match to {
            StateChange::On => true,
            StateChange::Off => false,
            StateChange::Toggle => !has,
        };
        match which {
            WindowState::Maximized => TaskbarAction::SetMaximized(on),
            WindowState::Minimized => TaskbarAction::SetMinimized(on),
            WindowState::Fullscreen => TaskbarAction::SetFullscreen {
                fullscreen: on,
                output: None,
            },
        }
    })
}

/// Asks, as a taskbar, the action `action` gives for the states the toplevel `window` names
/// has.
fn toplevel_asked(
    state: &mut State,
    window: &WindowSelector,
    action: impl FnOnce(&ToplevelState) -> TaskbarAction,
) -> Response {
    let Selected { toplevel, states } = match selected(state, window) {
        Ok(selected) => selected,
        Err(missing) => return missing,
    };
    let action = action(&states);
    tracing::debug!(?toplevel, ?action, "kokectl asks of a toplevel");
    state.taskbar_request(toplevel, action);
    Response::ok(&())
}

/// `toplevel move|resize|send WINDOW`: carries `request` out on the window; `not_found` when
/// `window` names no mapped toplevel, or as the request fails.
pub(crate) fn toplevel_request(
    state: &mut State,
    window: &WindowSelector,
    request: impl FnOnce(&mut State, WindowId) -> Result<(), WindowRequestError>,
) -> Response {
    let toplevel = match selected(state, window) {
        Ok(selected) => selected.toplevel,
        Err(missing) => return missing,
    };
    let Some(id) = state.toplevel_list().window(toplevel) else {
        return not_found(window);
    };
    match request(state, id) {
        Ok(()) => Response::ok(&()),
        Err(e) => Response::error(request_code(&e), e.to_string()),
    }
}

fn request_code(e: &WindowRequestError) -> ErrorCode {
    use WindowRequestError as E;
    match e {
        E::UnknownOutput(_) | E::UnknownWorkspace(_) => ErrorCode::NotFound,
        E::Nowhere | E::Place(_) => ErrorCode::BadRequest,
        E::Locked
        | E::Dragged
        | E::Maximized
        | E::Fullscreen
        | E::NotPlaced
        | E::NotSized
        | E::OutputOff(_)
        | E::MonitorAway(_)
        | E::NotForOutput { .. }
        | E::TooLarge(_) => ErrorCode::Refused,
    }
}

/// `session exit`: ends the session as the exit binding pressed twice does; `refused` while it
/// is locked (the binding does nothing then), `unsupported` from a backend that cannot.
pub(crate) fn session_exit(target: &mut impl IpcTarget) -> Response {
    if target.state_mut().session_locked() {
        return Response::error(ErrorCode::Refused, "the session is locked");
    }
    if !target.end_session() {
        return Response::error(
            ErrorCode::Unsupported,
            "this backend cannot end the session",
        );
    }
    tracing::info!("exiting on kokectl's request");
    Response::ok(&())
}

/// `workspace list`: every group the policy declared, as ext-workspace shows it.
pub(crate) fn workspace_list(state: &State) -> reply::Workspaces {
    let output_name = |id| {
        state
            .outputs
            .get(id)
            .map(|entry| entry.identity.connector.clone())
    };
    reply::Workspaces {
        workspaces: state
            .workspace_list()
            .into_iter()
            .map(|w| reply::Workspace {
                id: w.id.0,
                name: w.name,
                output: w.group.and_then(output_name),
                coordinates: w.coordinates.map(|(column, row)| [column, row]),
                active: w.active,
            })
            .collect(),
    }
}

/// `workspace activate ID`: group `id`'s workspace is activated and committed as a taskbar's
/// is; `not_found` for a group the policy did not declare, `refused` for the workspace of no
/// output.
pub(crate) fn workspace_activate(state: &mut State, id: u32) -> Response {
    match state.kokectl_activate_workspace(GroupId(id)) {
        Ok(()) => Response::ok(&()),
        Err(e @ WorkspaceActivateError::NotDeclared(_)) => {
            Response::error(ErrorCode::NotFound, e.to_string())
        }
        Err(e @ WorkspaceActivateError::NoOutput(_)) => {
            Response::error(ErrorCode::Refused, e.to_string())
        }
    }
}
