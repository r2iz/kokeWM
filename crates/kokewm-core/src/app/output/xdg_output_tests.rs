// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-output through a compositor (L2; Smithay patch 23): a client that kept the wl_output
//! of a head that is gone (its global removed) and asks for its xdg_output gets an inert one,
//! which is told nothing, and kokeWM goes on serving it. zxdg_output_manager_v1 has no
//! protocol error for that. Smithay unwrapped the output of the wl_output, which was gone: a
//! panic in every profile, which ended the session.

use tracing::Level;

use crate::testkit::client::XdgOutputEvent;
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::capture;

/// The name of the fixture's second output, which the tests remove.
const RIGHT: &str = "fixture-2";

/// What the xdg_output of the fixture's first output (1280x800 at the origin) is told.
fn told_of_the_first_output(events: &[XdgOutputEvent]) {
    for event in [
        XdgOutputEvent::LogicalPosition(0, 0),
        XdgOutputEvent::LogicalSize(1280, 800),
        XdgOutputEvent::Name("fixture-1".to_owned()),
    ] {
        assert!(events.contains(&event), "{event:?} in {events:?}");
    }
}

/// Patch 23 (P4): the xdg_output of a removed output's wl_output is inert: no error ends the
/// client, nothing is told of it, and the client goes on (the xdg_output of the remaining
/// output is told its place, and a window maps).
#[test]
fn the_xdg_output_of_a_removed_output_is_inert() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.roundtrip(&mut client).expect("the outputs bound");
    let right = fixture.output_ids()[1];
    fixture.remove_output(right);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let (gone, log) = capture(|| {
        let gone = client.xdg_output(RIGHT).expect("asked");
        fixture
            .roundtrip(&mut client)
            .expect("no error ends the client");
        gone
    });
    assert_eq!(client.xdg_output_events(gone), [], "told nothing");
    assert!(log.at_or_above(Level::WARN).is_empty(), "{log:?}");

    let live = client.xdg_output("fixture-1").expect("asked");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    told_of_the_first_output(&client.xdg_output_events(live));
    fixture.map_toplevel(&mut client).expect("a window");
    assert_eq!(fixture.state().windows().len(), 1);
}

/// Patch 23 (P4), the pin: the xdg_output of an output that is there is told its place, as
/// before.
#[test]
fn the_xdg_output_of_an_output_is_told_its_place() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture.roundtrip(&mut client).expect("the outputs bound");
    let first = client.xdg_output("fixture-1").expect("asked");
    let right = client.xdg_output(RIGHT).expect("asked");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    told_of_the_first_output(&client.xdg_output_events(first));
    let told = client.xdg_output_events(right);
    for event in [
        XdgOutputEvent::LogicalPosition(1280, 0),
        XdgOutputEvent::Name(RIGHT.to_owned()),
    ] {
        assert!(told.contains(&event), "{event:?} in {told:?}");
    }
}
