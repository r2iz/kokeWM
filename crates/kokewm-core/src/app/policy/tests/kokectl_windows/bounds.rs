// SPDX-License-Identifier: GPL-3.0-or-later
//! What the requests refuse or bound: an output that is off, a window that would not be on the
//! output it is sent to, and sizes no window should take.

use super::pending::shown_in;
use super::*;
use crate::testkit::client::DecorationMode as Decoration;
use crate::testkit::fixture::OutputSpec;

fn refusal(answer: Response) -> String {
    let Response::Error { code, message } = answer else {
        panic!("refused");
    };
    assert_eq!(code, ErrorCode::Refused);
    message
}

#[test]
fn no_window_goes_to_an_output_that_is_off_while_another_is_on() {
    let mut desk = Desk::new(&[((100.0, 50.0, 400.0, 300.0), 11)]);
    let [one, two] = desk.hosted.fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let power = |desk: &mut Desk, id, on| {
        let state = desk.hosted.fixture.state_mut();
        state.set_output_powered(id, on);
    };
    power(&mut desk, two, false);
    for request in [
        to(&desk.name(0), 20.0, 30.0, Some("fixture-2")),
        send(&desk.name(0), None, Some("fixture-2")),
        send(&desk.name(0), Some(30), Some("fixture-2")),
        send(&desk.name(0), Some(21), None),
    ] {
        let message = refusal(desk.ask(request));
        assert!(message.contains("fixture-2"), "{message}");
        assert!(message.contains("power on"), "{message}");
    }
    assert_eq!(desk.rect(0), (100.0, 50.0, 400.0, 300.0));
    assert_eq!(shown_in(&desk, 0), (Some(11), true));

    // With every output off, none is less in reach than another.
    power(&mut desk, one, false);
    assert_eq!(desk.ask(send(&desk.name(0), Some(21), None)), DONE);
    assert_eq!(desk.rect(0), (1380.0, 50.0, 400.0, 300.0));
    // Off its dark output again, and within it.
    power(&mut desk, one, true);
    assert_eq!(desk.ask(send(&desk.name(0), Some(30), None)), DONE);
    assert_eq!(desk.group(0), Some(30));
    assert_eq!(desk.ask(send(&desk.name(0), Some(11), None)), DONE);
    assert_eq!(desk.rect(0), (100.0, 50.0, 400.0, 300.0));
}

#[test]
fn a_window_that_would_be_mostly_on_its_old_output_is_not_sent() {
    let spec = |mode| OutputSpec { mode, scale: 120 };
    let fixture = Fixture::with_outputs(&[spec((600, 800)), spec((1280, 800))]);
    let wide = ((600.0, 0.0, 1280.0, 800.0), 21);
    let mut desk = Desk::on(fixture.expect("a fixture"), &[wide]);
    for request in [
        send(&desk.name(0), None, Some("fixture-1")),
        send(&desk.name(0), Some(12), None),
    ] {
        let message = refusal(desk.ask(request));
        assert!(message.contains("fixture-1"), "{message}");
    }
    assert_eq!(desk.rect(0), wide.0);
    assert_eq!(shown_in(&desk, 0), (Some(21), true));
    assert!(desk.told_interactive().is_empty());
}

#[test]
fn a_size_is_no_larger_than_the_outputs_together() {
    let mut desk = Desk::new(&[((100.0, 50.0, 400.0, 300.0), 11)]);
    assert_eq!(desk.ask(sized(&desk.name(0), 90_000.0, 90_000.0)), DONE);
    desk.roundtrip();
    let asked = desk.client.last_configure(desk.windows[0].toplevel);
    assert_eq!(asked.expect("a configure").size, (2560, 800));
}

/// Asked for no size at all, a client chooses one: a window its decoration alone fills has
/// none of the client's left.
#[test]
fn a_decorated_window_keeps_a_pixel_of_its_client() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    (client.decorate(toplevel, Some(Decoration::Server))).expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let tiny = sized(&WindowSelector::Focused, 2.0, 2.0);
    assert_eq!(ask(&mut fixture, tiny), DONE);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let asked = client.last_configure(toplevel).expect("a configure");
    assert_eq!(asked.size, (1, 1));
}
