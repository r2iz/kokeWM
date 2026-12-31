// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokectl may do with windows and the session (ADR-020 decisions 13 to 16) next to
//! the agents: no agent's socket takes it, and the user's kokectl moves a window an agent
//! controls.
use koke_ipc::{Request, StateChange, WindowState};

use super::*;

#[test]
fn no_version_of_the_agent_socket_takes_the_window_commands_or_the_exit() {
    let mut rig = Rig::new();
    let (_client, _, id, name) = rig.window();
    let v1 = rig.state().agent_connect(71).unwrap();
    let v2 = rig.agent();
    let before = rig.state().windows.world();
    let window = || name.as_str().into();
    for request in [
        Request::ToplevelMove {
            id: window(),
            x: 5.0,
            y: 5.0,
            output: None,
        },
        Request::ToplevelResize {
            id: window(),
            width: 300.0,
            height: 200.0,
        },
        Request::ToplevelState {
            id: window(),
            state: WindowState::Maximized,
            to: StateChange::On,
        },
        Request::ToplevelSend {
            id: window(),
            workspace: Some(1),
            output: None,
        },
        Request::ToplevelActivate { id: window() },
        Request::ToplevelClose { id: window() },
        Request::ShareWindow { id: window() },
        Request::ShareOutput { output: None },
        Request::ShareNothing,
        Request::ShareStatus,
        Request::SessionExit,
    ] {
        let request = serde_json::to_value(request).unwrap();
        let mut named = request.clone();
        let op = named.as_object_mut().unwrap().remove("request").unwrap();
        named["op"] = op;
        for command in [request, named] {
            let reply = rig.state().agent_answer(v1, command.clone());
            assert_eq!(reply["ok"], false, "{command}: {reply}");
            assert_eq!(reply["error"], "invalid command", "{command}");
            assert_eq!(
                rig.code(v2, command.clone()),
                "invalid_request",
                "{command}"
            );
        }
    }
    assert_eq!(rig.state().windows.world(), before);
    assert_eq!(before.stack, [id]);
}

#[test]
fn kokectl_moves_a_window_an_agent_controls() {
    let mut rig = Rig::new();
    let (_client, _, id, name) = rig.window();
    let peer = rig.agent();
    let epoch = rig.granted(peer, json!({"op":"request","window":name}));
    let s = rig.state();
    assert!(s.agent_blocked(id));
    let at = s.windows.rect(id).unwrap().origin();
    s.move_window(id, (at.x() + 24.0, at.y() + 16.0), None)
        .unwrap();
    let now = s.windows.rect(id).unwrap().origin();
    assert_eq!((now.x() - at.x(), now.y() - at.y()), (24.0, 16.0));
    rig.done(peer, json!({"op":"release","epoch":epoch}));
}
