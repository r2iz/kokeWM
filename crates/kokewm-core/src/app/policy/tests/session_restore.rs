// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: a window its application's session brings back (`app::session_restore`), with a policy
//! host: the host is asked for its placement as for any window, the remembered place wins over
//! its answer, and the host is told where the window is.

use koke_policy::contract::{
    Command, Event, GridCell, GroupDecl, GroupId, RequestKind, ToPolicy, WindowState,
};

use super::{Hosted, RemoteLimits, placed};
use crate::app::policy::bridge::{self, Effect};
use crate::testkit::client::{SessionEvent, SessionReason, TestClient};
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;
use crate::wm::ops::{WindowMode, WmOp};

/// Maps the window "main" of a session of `client`'s, new (`id`: `None`) or restored, which the
/// host places at (`x`, `y`). Returns the session's id and the window.
fn map_main(
    hosted: &mut Hosted,
    client: &mut TestClient,
    id: Option<&str>,
    (x, y): (f64, f64),
) -> (String, WindowId) {
    let session = client
        .get_session(SessionReason::SessionRestore, id)
        .expect("the global");
    hosted.fixture.roundtrip(client).expect("a roundtrip");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    let id = match client.session_events(session) {
        [SessionEvent::Created(id)] => {
            let id = id.clone();
            client
                .add_to_session(session, toplevel, "main")
                .expect("added");
            id
        }
        [SessionEvent::Restored] => {
            client
                .restore_in_session(session, toplevel, "main")
                .expect("restored");
            id.expect("the id asked for").to_owned()
        }
        other => panic!("created or restored: {other:?}"),
    };
    client.commit(toplevel).expect("the first commit");
    hosted.fixture.roundtrip(client).expect("a roundtrip");
    let request = hosted.request();
    assert!(
        matches!(request.kind, RequestKind::Manage { .. }),
        "the host is asked: {request:?}"
    );
    assert!(
        client.configures(toplevel).is_empty(),
        "nothing is asked of the client before the host's answer"
    );
    hosted.answer(&request, placed(x, y));
    hosted.fixture.roundtrip(client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("attached");
    hosted.fixture.roundtrip(client).expect("a roundtrip");
    let (window, _) = *hosted.corners().last().expect("the window");
    (id, window)
}

/// The workspaces of the host, one below the other; the output shows the first.
fn two_workspaces() -> Vec<GroupDecl> {
    (0..2)
        .map(|row| GroupDecl {
            id: GroupId(row + 1),
            name: String::new(),
            output: None,
            cell: Some(GridCell { column: 0, row }),
        })
        .collect()
}

#[test]
fn a_restored_window_is_asked_about_and_told_of_and_is_where_it_was() {
    let mut hosted = Hosted::with(Fixture::new().expect("a fixture"), RemoteLimits::default());
    hosted.send(vec![Command::DeclareGroups(two_workspaces())]);
    let mut first = hosted.fixture.connect().expect("a client");
    let (id, window) = map_main(&mut hosted, &mut first, None, (120.0, 80.0));
    let was = hosted.corners()[0].1;
    let state = hosted.fixture.state_mut();
    state.apply_effect(Effect::Wm(WmOp::SetMode(window, WindowMode::Maximized)));
    hosted.send(vec![Command::SetGroup {
        id: bridge::policy_window(window),
        group: Some(GroupId(2)),
    }]);
    hosted.fixture.disconnect(first).expect("it goes");
    assert!(hosted.corners().is_empty());
    hosted.host.pending();

    let mut again = hosted.fixture.connect().expect("a client");
    let (same, window) = map_main(&mut hosted, &mut again, Some(&id), (400.0, 300.0));
    assert_eq!(same, id);
    let windows = hosted.fixture.state().windows();
    let own = windows.restore(window).expect("what it goes back to");
    assert_eq!(own.origin(), was, "not where the host said");

    let told = hosted.host.pending();
    let mapped = told.iter().find_map(|msg| match msg {
        ToPolicy::Event(Event::WindowMapped(info)) => Some(info.clone()),
        _ => None,
    });
    let mapped = mapped.unwrap_or_else(|| panic!("told of the window: {told:?}"));
    assert_eq!((mapped.rect.x, mapped.rect.y), (0.0, 0.0), "maximized");
    assert_eq!(mapped.state, WindowState::Maximized);
    assert_eq!(mapped.group, Some(GroupId(2)));
}
