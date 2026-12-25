// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: a window its application's session brings back (`app::session_restore`), with a policy
//! host: the host is asked for its placement as for any window, the remembered place wins over
//! its answer, and the host is told where the window is.

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_policy::contract::{
    Command, DecorationMode, Event, GridCell, GroupDecl, GroupId, ManageReply, Reply, RequestKind,
    ToPolicy, WindowState,
};

use super::{Hosted, RemoteLimits, placed};
use crate::app::policy::bridge::{self, Effect};
use crate::testkit::client::{
    ClientError, ClientToplevel, DecorationMode as ClientDecoration, SessionEvent, SessionReason,
    ShmContents, TestClient, ToplevelConfigure,
};
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;
use crate::wm::ops::{WindowMode, WmOp};

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

/// Maps the window "main" of a session of `client`'s, new (`id`: `None`) or restored, which the
/// host places at (`x`, `y`). Returns the session's id, the toplevel and the window.
fn map_main(
    hosted: &mut Hosted,
    client: &mut TestClient,
    id: Option<&str>,
    (x, y): (f64, f64),
) -> (String, ClientToplevel, WindowId) {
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
    (id, toplevel, window)
}

/// Lets `client` take the size of its latest configure.
fn take_latest(hosted: &mut Hosted, client: &mut TestClient, toplevel: ClientToplevel) {
    let (serial, configure) = *client.configures(toplevel).last().expect("a configure");
    let (width, height) = configure.size;
    client.ack_configure(toplevel, serial).expect("acked");
    client
        .attach_shm(toplevel, ShmContents::SizedPattern { width, height })
        .expect("committed");
    hosted.fixture.roundtrip(client).expect("a roundtrip");
}

/// The first commit of the window "main" of session `id`, restored; its client asks for `before`
/// before it.
fn asked_again(
    hosted: &mut Hosted,
    client: &mut TestClient,
    id: &str,
    before: impl FnOnce(&mut TestClient, ClientToplevel) -> Result<(), ClientError>,
) -> ClientToplevel {
    let session = client
        .get_session(SessionReason::SessionRestore, Some(id))
        .expect("the global");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .restore_in_session(session, toplevel, "main")
        .expect("a request");
    before(client, toplevel).expect("a request");
    client.commit(toplevel).expect("the first commit");
    hosted.fixture.roundtrip(client).expect("a roundtrip");
    toplevel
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
    let (id, _, window) = map_main(&mut hosted, &mut first, None, (120.0, 80.0));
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
    let (same, _, window) = map_main(&mut hosted, &mut again, Some(&id), (400.0, 300.0));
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

/// Who decorates the window and whether it takes the focus are the host's to say.
#[test]
fn a_restored_window_follows_the_rest_of_the_answer() {
    let mut hosted = Hosted::with(Fixture::new().expect("a fixture"), RemoteLimits::default());
    let mut first = hosted.fixture.connect().expect("a client");
    let (id, ..) = map_main(&mut hosted, &mut first, None, (120.0, 80.0));
    let was = hosted.corners()[0].1;
    hosted.fixture.disconnect(first).expect("it goes");
    let mut other = hosted.fixture.connect().expect("a client");
    let (.., other) = map_main(&mut hosted, &mut other, None, (0.0, 0.0));
    hosted.host.pending();

    let mut client = hosted.fixture.connect().expect("a client");
    let toplevel = asked_again(&mut hosted, &mut client, &id, |client, toplevel| {
        client.decorate(toplevel, None)
    });
    let request = hosted.request();
    let Reply::Manage(reply) = placed(400.0, 300.0) else {
        unreachable!("a manage reply")
    };
    hosted.answer(
        &request,
        Reply::Manage(ManageReply {
            decoration: DecorationMode::Server,
            focus: false,
            ..reply
        }),
    );
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("attached");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let (window, at) = *hosted.corners().last().expect("the window");
    assert_eq!(at, was, "restored");
    let modes = client.decoration_modes(toplevel);
    assert_eq!(modes.last(), Some(&ClientDecoration::Server));
    let windows = hosted.fixture.state().windows();
    assert!(windows.is_shown(window));
    assert_eq!(windows.focus(), Some(other));
}

/// A client may commit again while the host is still to answer: what it asked for gives way all
/// the same, and the window has its own size to go back to.
#[test]
fn a_window_whose_client_commits_before_the_answer_comes_back_as_it_was() {
    let mut hosted = Hosted::with(Fixture::new().expect("a fixture"), RemoteLimits::default());
    let mut first = hosted.fixture.connect().expect("a client");
    let (id, toplevel, window) = map_main(&mut hosted, &mut first, None, (120.0, 80.0));
    let own = rect(120.0, 80.0, 500.0, 300.0);
    let state = hosted.fixture.state_mut();
    state.apply_effect(Effect::Wm(WmOp::Place(window, own)));
    hosted.fixture.roundtrip(&mut first).expect("a roundtrip");
    take_latest(&mut hosted, &mut first, toplevel);
    hosted.fixture.disconnect(first).expect("it goes");
    hosted.host.pending();

    let mut client = hosted.fixture.connect().expect("a client");
    let toplevel = asked_again(&mut hosted, &mut client, &id, |client, toplevel| {
        client.set_maximized(toplevel)
    });
    for _ in 0..2 {
        client.commit(toplevel).expect("committed");
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    }
    assert!(client.configures(toplevel).is_empty());
    let request = hosted.request();
    hosted.answer(&request, placed(400.0, 300.0));
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let configures: Vec<_> = client.configures(toplevel).iter().map(|c| c.1).collect();
    let restored = ToplevelConfigure {
        size: (500, 300),
        ..ToplevelConfigure::default()
    };
    assert_eq!(configures, [restored]);
    take_latest(&mut hosted, &mut client, toplevel);
    let (window, _) = *hosted.corners().last().expect("the window");
    let windows = hosted.fixture.state().windows();
    assert_eq!(windows.rect(window), Some(own));
    assert_eq!(windows.mode(window), Some(WindowMode::Normal));
}
