// SPDX-License-Identifier: GPL-3.0-or-later
//! A chain of popups on popups, against the headless fixture (L2; J-11347): Smithay walks a
//! chain by recursion (`PopupNode::try_insert`, `iter_popups_relative_to`, its cleanup), so
//! the `get_popup` that makes a chain longer than [`MAX_DEPTH`] popups ends its client with
//! `wl_display.error(no_memory)`, before the popup is tracked, and kokeWM serves the others.

use wayland_client::backend::WaylandError;

use crate::app::census_keys::POPUPS;
use crate::app::compositor::tree_depth::MAX_DEPTH;
use crate::testkit::client::{ClientError, PopupParent, PopupSpec, ShmContents};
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

/// A client maps a chain of [`MAX_DEPTH`] popups, each on the one before (the first on its
/// window), and is served; one more popup on the last ends it with `no_memory`, the log
/// tells it once, and another client maps a window and is served.
#[test]
fn a_popup_past_the_depth_of_popup_chains_ends_its_client() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let spec = PopupSpec::at((0, 0), (10, 10));
    let contents = ShmContents::SizedPattern {
        width: 10,
        height: 10,
    };
    let mut parent = PopupParent::Toplevel(toplevel);
    for level in 1..=MAX_DEPTH {
        let popup = client.create_popup(parent, spec).expect("a popup");
        client.commit_popup(popup).expect("its initial commit");
        fixture.roundtrip(&mut client).expect("configured");
        client
            .ack_popup_and_attach(popup, contents)
            .expect("mapped");
        fixture
            .roundtrip(&mut client)
            .unwrap_or_else(|e| panic!("level {level} is served: {e:?}"));
        parent = PopupParent::Popup(popup);
    }
    assert_eq!(
        fixture.census().count(POPUPS),
        u64::try_from(MAX_DEPTH).expect("a count")
    );

    let past = client
        .create_popup(parent, spec)
        .expect("one popup too many");
    client.commit_popup(past).expect("its initial commit");
    let ((), log) = capture(|| {
        assert_eq!(
            protocol_error(fixture.roundtrip(&mut client)),
            (
                "wl_display".to_owned(),
                2,
                format!(
                    "a popup chain too deep: {} popups (limit {MAX_DEPTH})",
                    MAX_DEPTH + 1
                )
            )
        );
    });
    let ended = log.lines("a client is ended: past the depth of popup chains (no_memory)");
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
