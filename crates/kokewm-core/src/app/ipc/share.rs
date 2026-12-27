// SPDX-License-Identifier: GPL-3.0-or-later
//! kokectl's `share` commands (ADR-051): what the switchable shares that run show.

use koke_ipc::{ErrorCode, Response, WindowSelector, reply};

use super::shell::{not_found, selected};
use crate::app::State;
use crate::app::screencast::switchable::{ShareTarget, SwitchShareError};

/// `share window WINDOW`: they show the window `selector` names; `not_found` when it names no
/// mapped toplevel.
pub(crate) fn window(state: &mut State, selector: &WindowSelector) -> Response {
    let window = match selected(state, selector) {
        Ok(selected) => state.toplevel_list().window(selected.toplevel),
        Err(missing) => return missing,
    };
    match window {
        Some(window) => switched(state, ShareTarget::Window(window)),
        None => not_found(selector),
    }
}

/// `share output NAME|--focused`: they show the output `name`, or the focused one
/// (`State::focused_output`).
pub(crate) fn output(state: &mut State, name: Option<&str>) -> Response {
    let id = match name {
        Some(name) => (state.outputs.iter())
            .find(|(_, entry)| entry.identity.connector == name)
            .map(|(id, _)| id),
        None => state.focused_output(),
    };
    match (id, name) {
        (Some(id), _) => switched(state, ShareTarget::Output(id)),
        (None, Some(name)) => Response::error(
            ErrorCode::NotFound,
            format!("no output {name:?} shows the desktop"),
        ),
        (None, None) => Response::error(
            ErrorCode::NotFound,
            "no window has the focus, and the pointer is on no output",
        ),
    }
}

/// `share none`: they show black.
pub(crate) fn nothing(state: &mut State) -> Response {
    switched(state, ShareTarget::Nothing)
}

/// `share status`: what each shows.
pub(crate) fn status(state: &State) -> reply::SwitchableShares {
    use reply::SwitchableShare as Shows;

    let list = state.toplevel_list();
    let shares = state.switchable_shares().into_iter();
    let shares = shares
        .map(|target| match target {
            ShareTarget::Nothing => Shows::Nothing,
            ShareTarget::Window(window) => {
                (list.id_of(window)).map_or(Shows::Nothing, |id| Shows::Window(list.identifier(id)))
            }
            ShareTarget::Output(id) => (state.outputs.get(id)).map_or(Shows::Nothing, |entry| {
                Shows::Output(entry.identity.connector.clone())
            }),
        })
        .collect();
    reply::SwitchableShares { shares }
}

fn switched(state: &mut State, target: ShareTarget) -> Response {
    let Err(e) = state.switch_shares(target) else {
        return Response::ok(&());
    };
    let code = match e {
        SwitchShareError::NoShare | SwitchShareError::Gone => ErrorCode::NotFound,
        SwitchShareError::NotOffered | SwitchShareError::Locked | SwitchShareError::OutputOff => {
            ErrorCode::Refused
        }
    };
    Response::error(code, e.to_string())
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
