// SPDX-License-Identifier: GPL-3.0-or-later

use koke_dbus::Reply;
use koke_dbus::mutter::{CastId, CastRequest, CastSource, CursorMode};
use koke_ipc::reply::SwitchableShare as Shows;
use koke_ipc::{ErrorCode, Response, WindowSelector};

use super::{nothing, output, status, window};
use crate::app::screencast::switchable::SWITCHABLE;
use crate::testkit::fake_cast_stream::FakeCastStreams;
use crate::testkit::fixture::Fixture;
use crate::testkit::locker::Locker;

/// The switchable share `id` runs.
fn share(fixture: &mut Fixture, id: u64) {
    if !fixture.state().serves_casts() {
        let streams = Box::new(FakeCastStreams::default());
        fixture.state_mut().serve_casts(streams);
    }
    let (answer, _reply) = Reply::channel();
    let request = CastRequest {
        id: CastId::from_raw(id),
        source: CastSource::Window { id: SWITCHABLE },
        cursor: CursorMode::Hidden,
    };
    fixture.state_mut().start_cast(request, answer);
}

fn refused(response: Response) -> (ErrorCode, String) {
    match response {
        Response::Error { code, message } => (code, message),
        other => panic!("an error: {other:?}"),
    }
}

/// `share window|output|none` turn the shares that run, by the names `toplevel list` and
/// `outputs` tell, and `share status` tells what they show.
#[test]
fn the_share_commands_turn_the_switchable_shares() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut app = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut app).expect("a window");
    let list = fixture.state().toplevel_list();
    let id = list.identifier(list.list()[0].id);
    assert_eq!(status(fixture.state()).shares, []);
    share(&mut fixture, 1);
    share(&mut fixture, 2);
    assert_eq!(
        status(fixture.state()).shares,
        [Shows::Nothing, Shows::Nothing]
    );
    let done = Response::ok(&());
    let both = |shows: Shows| [shows.clone(), shows];

    let state = fixture.state_mut();
    assert_eq!(window(state, &WindowSelector::Id(id.clone())), done);
    assert_eq!(status(state).shares, both(Shows::Window(id.clone())));
    assert_eq!(output(state, Some("fixture-2")), done);
    assert_eq!(
        status(state).shares,
        both(Shows::Output("fixture-2".into()))
    );
    assert_eq!(window(state, &WindowSelector::Focused), done);
    assert_eq!(status(state).shares, both(Shows::Window(id)));
    assert_eq!(output(state, None), done);
    let focused = state.windows.focus().expect("the focus");
    let shows = state.output_of_window(focused).expect("its output");
    let name = state
        .outputs
        .get(shows)
        .expect("there")
        .identity
        .connector
        .clone();
    assert_eq!(status(state).shares, both(Shows::Output(name)));
    assert_eq!(nothing(state), done);
    assert_eq!(status(state).shares, both(Shows::Nothing));
}

/// What cannot be shared says why, and leaves the shares as they are.
#[test]
fn a_share_command_that_cannot_be_done_says_why() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut locker = Locker::connect(&mut fixture);
    let state = fixture.state_mut();
    let (code, why) = refused(nothing(state));
    assert_eq!(code, ErrorCode::Refused);
    assert!(why.contains("not offered"), "no PipeWire: {why}");
    let streams = Box::new(FakeCastStreams::default());
    state.serve_casts(streams);
    let (code, why) = refused(nothing(state));
    assert_eq!(code, ErrorCode::NotFound);
    assert!(why.contains("no switchable share is running"), "{why}");
    let focused = refused(window(state, &WindowSelector::Focused));
    let none = "no window has the focus".to_owned();
    assert_eq!(focused, (ErrorCode::NotFound, none));

    share(&mut fixture, 1);
    let state = fixture.state_mut();
    let (code, why) = refused(output(state, Some("DP-9")));
    assert_eq!(code, ErrorCode::NotFound);
    assert!(why.contains("DP-9"), "{why}");
    let name = {
        let (id, entry) = state.outputs.iter().next().expect("an output");
        let name = entry.identity.connector.clone();
        state.set_output_lit(id, false);
        let off = "the output is off".to_owned();
        let answer = refused(output(state, Some(&name)));
        assert_eq!(answer, (ErrorCode::Refused, off));
        state.set_output_lit(id, true);
        name
    };
    let unknown = WindowSelector::Id("0000002a.7".into());
    assert_eq!(refused(window(state, &unknown)).0, ErrorCode::NotFound);

    locker.lock(&mut fixture);
    locker.hold(&mut fixture);
    let state = fixture.state_mut();
    let locked = "the session is locked".to_owned();
    let answer = refused(output(state, Some(&name)));
    assert_eq!(answer, (ErrorCode::Refused, locked));
    assert_eq!(nothing(state), Response::ok(&()));
    assert_eq!(status(state).shares, [Shows::Nothing]);
}
