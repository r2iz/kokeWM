// SPDX-License-Identifier: GPL-3.0-or-later
//! A layer surface's size (`zwlr_layer_surface_v1.set_size`, two u32) through a compositor
//! (L2; Smithay patch 23): a width or height past i32::MAX ends its client with
//! `zwlr_layer_surface_v1.invalid_size`, before it is stored, and kokeWM serves the others;
//! i32::MAX itself is no error. Smithay cast the u32 to an i32 that went negative, and
//! `Size::new`'s debug assertion, which the session profile keeps, ended the session.

use tracing::Level;
use wayland_client::backend::WaylandError;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1;

use crate::testkit::client::{ClientError, LayerSpec};
use crate::testkit::fixture::{Fixture, FixtureError};
use crate::testkit::log_capture::capture;

/// The message of patch 23's `invalid_size` for a size past i32.
const TOO_LARGE: &str = "width or height larger than 2147483647 requested";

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

/// Patch 23 (N3): an on-screen display asking for a width or a height past i32::MAX ends its
/// client with `invalid_size`, logging no ERROR and one WARN at most; then another client
/// maps a window and is served.
#[test]
fn a_layer_surface_sized_past_i32_ends_its_client_with_invalid_size() {
    let past = 1u32 << 31;
    for size in [(past, 10), (10, past), (u32::MAX, u32::MAX)] {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        client
            .create_layer_surface(&LayerSpec::osd(size))
            .expect("a layer surface");

        let (error, log) = capture(|| protocol_error(fixture.roundtrip(&mut client)));
        assert_eq!(
            error,
            (
                "zwlr_layer_surface_v1".to_owned(),
                zwlr_layer_surface_v1::Error::InvalidSize as u32,
                TOO_LARGE.to_owned()
            ),
            "{size:?}"
        );
        assert!(log.at_or_above(Level::ERROR).is_empty(), "{log:?}");
        assert!(log.at_or_above(Level::WARN).len() <= 1, "{log:?}");

        let mut other = fixture.connect().expect("another client");
        fixture
            .map_toplevel(&mut other)
            .expect("another client's window");
        drop(client);
        fixture.settle(&mut [&mut other]).expect("settled");
        assert_eq!(fixture.state().windows().len(), 1, "{size:?}");
        fixture
            .roundtrip(&mut other)
            .expect("the other client stays");
    }
}

/// Patch 23 (N3): a width and a height of i32::MAX are no error: the surface is configured
/// at most as large as its output (1280x800), maps, and its client is served.
#[test]
fn a_layer_surface_sized_i32_max_is_no_error() {
    let largest = i32::MAX.unsigned_abs();
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let layer = client
        .create_layer_surface(&LayerSpec::osd((largest, largest)))
        .expect("a layer surface");
    fixture.roundtrip(&mut client).expect("configured");
    assert_eq!(client.layer_sizes(layer), [(1280, 800)]);

    client.ack_layer_and_attach(layer).expect("a drawn layer");
    fixture.roundtrip(&mut client).expect("mapped");
    fixture
        .roundtrip(&mut client)
        .expect("the client is served");
}
