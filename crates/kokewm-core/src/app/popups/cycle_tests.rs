// SPDX-License-Identifier: GPL-3.0-or-later
//! Popups whose parents go round in a cycle, against the headless fixture (L2; W6C-1):
//! xdg_surface.get_popup takes any xdg_surface as the parent, its own or that of a popup it is
//! the parent of, and Smithay's walks up a popup's parents would never end. The `get_popup`
//! that closes the cycle ends its client with `xdg_wm_base.invalid_popup_parent`, and kokeWM
//! serves the others.

use wayland_client::backend::WaylandError;

use crate::testkit::client::ClientError;
use crate::testkit::fixture::{Fixture, FixtureError};
use crate::testkit::log_capture::capture;

/// The interface, code and message of the protocol error that ended the client whose
/// roundtrip gave `result`.
fn protocol_error(result: Result<(), FixtureError>) -> (String, u32, String) {
    match result {
        Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => {
            (e.object_interface, e.code, e.message)
        }
        other => panic!("not a protocol error: {other:?}"),
    }
}

/// The error that ends the client: `xdg_wm_base.invalid_popup_parent` (3), on the popup's
/// surface.
fn invalid_parent() -> (String, u32, String) {
    (
        "wl_surface".to_owned(),
        3,
        "a popup's parents come back to it".to_owned(),
    )
}

/// A client makes `n` popups in a cycle: the last `get_popup` ends it, the log tells it once,
/// and another client maps a window and is served.
fn a_cycle_ends_its_client(n: usize) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    client.create_popup_chain(n, true).expect("sent");
    let ((), log) = capture(|| {
        assert_eq!(
            protocol_error(fixture.roundtrip(&mut client)),
            invalid_parent()
        );
    });
    let ended = log.lines("a client is ended: a popup's parents come back to it");
    assert_eq!(ended.len(), 1, "{log:?}");
    assert_eq!(ended[0].level, tracing::Level::WARN);

    let mut other = fixture.connect().expect("another client");
    fixture
        .map_toplevel(&mut other)
        .expect("another client's window");
    drop(client);
    fixture.settle(&mut [&mut other]).expect("settled");
    assert_eq!(
        fixture.state().windows().len(),
        1,
        "the other client's window"
    );
    fixture
        .roundtrip(&mut other)
        .expect("the other client stays");
}

/// A popup made the child of its own xdg_surface.
#[test]
fn a_popup_made_the_child_of_itself_ends_its_client() {
    a_cycle_ends_its_client(1);
}

/// Two popups, each the child of the other: the first is made the child of an xdg_surface
/// without a role yet, which then becomes its parent's popup.
#[test]
fn two_popups_made_the_children_of_each_other_end_their_client() {
    a_cycle_ends_its_client(2);
}

/// The guard: three popups made as in a cycle, each the child of the next, the last of an
/// xdg_surface without a role, are served (no cycle).
#[test]
fn a_chain_of_popups_without_a_cycle_is_served() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    client.create_popup_chain(3, false).expect("sent");
    fixture.roundtrip(&mut client).expect("no protocol error");
}
