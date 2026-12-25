// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: kokectl's `toplevel` and `workspace` commands (m6-plan I4) through the decision points
//! of the protocols, against the app with a host of the third stage: a toplevel's activate
//! and close are the policy's `Toplevel` requests of a taskbar, a workspace's activate is the
//! switch an ext-workspace commit asks for (held while the session is locked), and what the
//! host allows is done.

use koke_ipc::reply::Workspace;
use koke_ipc::{ErrorCode, Response, Value};
use koke_policy::contract::{
    ActivateGroupReply, Command, GridCell, GroupDecl, GroupId, GroupSwitchCause, HeadIdentity,
    PolicyOutputId, Reply, RequestKind, ToPolicy, ToplevelAction,
};

use super::super::bridge;
use super::super::remote::RemoteLimits;
use super::Hosted;
use crate::app::ipc::shell;
use crate::app::policy::toplevel::TaskbarAction;
use crate::input::OutputId;
use crate::testkit::client::TestClient;
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;

/// The identifiers `toplevel list` gives the mapped windows, in the order they mapped, with
/// their windows.
fn listed(hosted: &mut Hosted) -> Vec<(String, WindowId)> {
    let state = hosted.fixture.state_mut();
    let ids: Vec<String> = shell::toplevel_list(state)
        .toplevels
        .into_iter()
        .map(|t| t.info.id)
        .collect();
    let list = state.toplevel_list();
    ids.into_iter()
        .map(|id| {
            let window = list
                .list()
                .iter()
                .find(|t| list.identifier(t.id) == id)
                .and_then(|t| list.window(t.id))
                .expect("a mapped window");
            (id, window)
        })
        .collect()
}

/// The requests the host was sent and has not read.
pub(super) fn requests(hosted: &mut Hosted) -> Vec<RequestKind> {
    hosted
        .host
        .pending()
        .into_iter()
        .filter_map(|msg| match msg {
            ToPolicy::Request(request) => Some(request.kind),
            _ => None,
        })
        .collect()
}

pub(super) fn code(response: Response) -> Option<ErrorCode> {
    match response {
        Response::Error { code, .. } => Some(code),
        Response::Ok(_) => None,
    }
}

#[test]
fn kokectls_toplevel_activate_and_close_ask_the_policy_as_a_taskbars_do() {
    let mut hosted = Hosted::speaking(
        Fixture::new().expect("a fixture"),
        RemoteLimits::default(),
        3,
    );
    let mut client = hosted.fixture.connect().expect("a client");
    let first = hosted.map_placed(&mut client, 0.0, 0.0);
    let _second = hosted.map_placed(&mut client, 300.0, 0.0);
    let listed = listed(&mut hosted);
    assert_eq!(listed.len(), 2);
    let (id, window) = listed[0].clone();
    let _ = hosted.host.pending();

    let asked = shell::toplevel_action(
        hosted.fixture.state_mut(),
        &id.as_str().into(),
        TaskbarAction::Activate,
    );
    assert_eq!(asked, Response::Ok(Value::Null), "answered once asked");
    let request = hosted.request();
    assert!(
        matches!(&request.kind, RequestKind::Toplevel(t)
            if t.action == ToplevelAction::Activate && t.id == bridge::policy_window(window)),
        "{:?}",
        request.kind
    );
    hosted.answer(&request, Reply::Allow(true));
    assert_eq!(hosted.fixture.state().windows.focus(), Some(window));

    let asked = shell::toplevel_action(
        hosted.fixture.state_mut(),
        &id.as_str().into(),
        TaskbarAction::Close,
    );
    assert_eq!(asked, Response::Ok(Value::Null));
    let request = hosted.request();
    assert!(
        matches!(&request.kind, RequestKind::Toplevel(t) if t.action == ToplevelAction::Close),
        "{:?}",
        request.kind
    );
    assert!(
        !client.close_requested(first),
        "not before the policy allows"
    );
    hosted.answer(&request, Reply::Allow(true));
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.close_requested(first));

    let missing = shell::toplevel_action(
        hosted.fixture.state_mut(),
        &"nobody.0".into(),
        TaskbarAction::Activate,
    );
    assert_eq!(code(missing), Some(ErrorCode::NotFound));
    assert_eq!(requests(&mut hosted), [], "nothing asked");
}

/// Groups 11 and 12 of fixture-1 on a grid, 21 of fixture-2, and 30 for any output.
pub(super) fn groups() -> Vec<GroupDecl> {
    let decl = |id, monitor: Option<u32>, cell: Option<(u32, u32)>| GroupDecl {
        id: GroupId(id),
        name: String::new(),
        output: monitor.map(|n| HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: format!("fixture-{n}"),
        }),
        cell: cell.map(|(column, row)| GridCell { column, row }),
    };
    vec![
        decl(11, Some(1), Some((0, 0))),
        decl(12, Some(1), Some((1, 0))),
        decl(21, Some(2), None),
        decl(30, None, None),
    ]
}

fn allow() -> Reply {
    Reply::ActivateGroup(ActivateGroupReply {
        allow: true,
        transition: None,
    })
}

#[test]
fn kokectls_workspace_activate_commits_as_a_taskbars_do() {
    let mut hosted = Hosted::speaking(
        Fixture::two_outputs().expect("a fixture"),
        RemoteLimits::default(),
        3,
    );
    let ids = hosted.fixture.output_ids();
    let outputs: [OutputId; 2] = [ids[0], ids[1]];
    let show = |output: OutputId, group: u32| Command::ActivateGroup {
        output: PolicyOutputId(output.0),
        group: GroupId(group),
        transition: None,
    };
    hosted.send(vec![
        Command::ResetDeclarations,
        Command::DeclareGroups(groups()),
        show(outputs[0], 11),
        show(outputs[1], 21),
    ]);
    let listed = shell::workspace_list(hosted.fixture.state());
    let workspace = |id, name: &str, output: Option<&str>, coordinates, active| Workspace {
        id,
        name: name.into(),
        output: output.map(Into::into),
        coordinates,
        active,
    };
    assert_eq!(
        listed.workspaces,
        [
            workspace(11, "1,1", Some("fixture-1"), Some([0, 0]), true),
            workspace(12, "2,1", Some("fixture-1"), Some([1, 0]), false),
            workspace(21, "21", Some("fixture-2"), None, true),
            workspace(30, "30", None, None, false),
        ]
    );
    let _ = hosted.host.pending();

    let asked = shell::workspace_activate(hosted.fixture.state_mut(), 12);
    assert_eq!(asked, Response::Ok(Value::Null));
    let request = hosted.request();
    assert_eq!(
        request.kind,
        RequestKind::ActivateGroup {
            output: PolicyOutputId(outputs[0].0),
            group: GroupId(12),
            cause: GroupSwitchCause::ExtWorkspace,
            mode: None,
        }
    );
    hosted.answer(&request, allow());
    assert_eq!(
        hosted.fixture.state().windows.shown_group(outputs[0]),
        Some(crate::wm::groups::GroupId(12))
    );

    let any = shell::workspace_activate(hosted.fixture.state_mut(), 30);
    assert_eq!(code(any), Some(ErrorCode::Refused));
    let missing = shell::workspace_activate(hosted.fixture.state_mut(), 99);
    assert_eq!(code(missing), Some(ErrorCode::NotFound));
    assert_eq!(requests(&mut hosted), [], "nothing asked");

    // Locked: held unasked, asked at the unlock.
    let fixture = &mut hosted.fixture;
    let mut locker: TestClient = fixture.connect().expect("a lock client");
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    for id in outputs {
        assert!(fixture.state_mut().scene_lock(id).is_some());
        fixture.state_mut().lock_frame_shown(id);
    }
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert!(locker.is_locked());
    let _ = hosted.host.pending();
    let held = shell::workspace_activate(hosted.fixture.state_mut(), 11);
    assert_eq!(held, Response::Ok(Value::Null));
    assert_eq!(requests(&mut hosted), [], "nothing asked while locked");
    locker.unlock_session().expect("an unlock");
    hosted.fixture.roundtrip(&mut locker).expect("a roundtrip");
    let request = hosted.request();
    assert_eq!(
        request.kind,
        RequestKind::ActivateGroup {
            output: PolicyOutputId(outputs[0].0),
            group: GroupId(11),
            cause: GroupSwitchCause::ExtWorkspace,
            mode: None,
        }
    );
}
