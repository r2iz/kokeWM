// SPDX-License-Identifier: GPL-3.0-or-later
//! kokectl's `toplevel` and `workspace` commands (m6-plan I4): the toplevels and workspaces
//! as a taskbar sees them, and what a taskbar asks of them, through the same decision points
//! as the protocols: a toplevel's activate or close is a taskbar's request of
//! wlr-foreign-toplevel-management (`State::taskbar_request`: the policy's `Toplevel`
//! request, its rows of the lock and the stand-in), a workspace's activate an ext-workspace
//! activate and commit (`State::kokectl_activate_workspace`: the policy's switch of the
//! group, the bundle's drops and the lock). The answers tell what was asked, not what the
//! policy decided. Titles never leave kokeWM.

use koke_ipc::{ErrorCode, Response, reply};

use super::observe;
use crate::app::State;
use crate::app::policy::toplevel::TaskbarAction;
use crate::app::workspaces::WorkspaceActivateError;
use crate::wm::groups::GroupId;

/// `toplevel list`: the mapped toplevels in the order they mapped, as the subscribers'
/// `toplevels` tells them.
pub(crate) fn toplevel_list(state: &mut State) -> reply::ToplevelList {
    state.refresh_published();
    reply::ToplevelList {
        toplevels: observe::toplevels(state),
    }
}

/// `toplevel activate|close ID`: the toplevel of identifier `id` goes the way a taskbar's
/// `action` goes; `not_found` when no mapped toplevel has it.
pub(crate) fn toplevel_action(state: &mut State, id: &str, action: TaskbarAction) -> Response {
    state.refresh_published();
    let list = state.toplevel_list();
    let Some(toplevel) = list
        .list()
        .iter()
        .find(|toplevel| list.identifier(toplevel.id) == id)
        .map(|toplevel| toplevel.id)
    else {
        return Response::error(
            ErrorCode::NotFound,
            format!("no mapped window has the identifier {id:?}"),
        );
    };
    tracing::debug!(?toplevel, ?action, "kokectl asks of a toplevel");
    state.taskbar_request(toplevel, action);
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
