// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m5b-plan Q2, Q3): real Wayland clients against the headless fixture make image
//! descriptions with the creators, set them on surfaces and follow their preferred
//! descriptions. Each protocol error of m5b-tables 2.2 and each `failed` cause of 2.3 has a
//! red test here (`coverage` reads the XML and checks that none is left out).

mod budgets;
mod commits;
mod coverage;
mod creators;
mod elements;
mod hdr_content;
mod information;
mod preferred;
mod representation;
mod revisions;
mod scanout;
mod surfaces;

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use wayland_client::backend::WaylandError;
use wayland_client::backend::protocol::ProtocolError;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use crate::testkit::client::{
    ClientColorManager, ClientError, ClientImageDescription, ClientParams, ImageDescriptionEvent,
    ParamsRequest, TestClient,
};
use crate::testkit::fixture::{Fixture, FixtureError};

/// A client of the fixture with a manager bound at `version`, told its offers.
fn bound(fixture: &mut Fixture, version: u32) -> (TestClient, ClientColorManager) {
    let mut client = fixture.connect().expect("a client");
    let manager = client.bind_color_manager(version).expect("a manager");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (client, manager)
}

/// The protocol error `result` ended the client with.
fn protocol_error(result: Result<(), FixtureError>) -> ProtocolError {
    match result {
        Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => e,
        other => panic!("not a protocol error: {other:?}"),
    }
}

/// The interface and code of the protocol error `result` ended the client with.
fn error_of(result: Result<(), FixtureError>) -> (String, u32) {
    let error = protocol_error(result);
    (error.object_interface, error.code)
}

/// A parametric creator of `manager` with `requests` sent.
fn creator(
    client: &mut TestClient,
    manager: ClientColorManager,
    requests: &[ParamsRequest],
) -> ClientParams {
    let creator = client.create_params(manager).expect("a creator");
    for &request in requests {
        client.params(creator, request).expect("a request");
    }
    creator
}

/// The image description of `requests` on a creator of `manager`.
fn described(
    client: &mut TestClient,
    manager: ClientColorManager,
    requests: &[ParamsRequest],
) -> ClientImageDescription {
    let creator = creator(client, manager, requests);
    client.create_from_params(creator).expect("a create")
}

/// `set_tf_named` and `set_primaries_named` of `tf` and `primaries`.
fn named(tf: TransferFunction, primaries: Primaries) -> [ParamsRequest; 2] {
    [
        ParamsRequest::TfNamed(tf.into()),
        ParamsRequest::PrimariesNamed(primaries.into()),
    ]
}

/// gamma22 on sRGB's primaries: the simplest complete set.
fn gamma22() -> [ParamsRequest; 2] {
    named(TransferFunction::Gamma22, Primaries::Srgb)
}

/// PQ on BT.2020.
fn pq() -> [ParamsRequest; 2] {
    named(TransferFunction::St2084Pq, Primaries::Bt2020)
}

/// The identity `description` was told it is ready with (of either width), if it was.
fn ready_identity(client: &TestClient, description: ClientImageDescription) -> Option<u64> {
    match client.image_description_events(description) {
        [ImageDescriptionEvent::Ready(id)] => Some(u64::from(*id)),
        [ImageDescriptionEvent::Ready2(id)] => Some(*id),
        _ => None,
    }
}

/// The cause `description` was told it failed with, if it was.
fn failed_cause(client: &TestClient, description: ClientImageDescription) -> Option<u32> {
    match client.image_description_events(description) {
        [ImageDescriptionEvent::Failed(cause)] => Some(*cause),
        _ => None,
    }
}

/// The server's surface of the fixture's only window.
fn window_surface(fixture: &Fixture) -> WlSurface {
    let windows = fixture.state().windows();
    assert_eq!(windows.len(), 1, "one window");
    let (_, record) = windows.iter().next().expect("one window");
    record
        .window()
        .toplevel()
        .expect("a toplevel")
        .wl_surface()
        .clone()
}

/// The server's subsurfaces of `parent`, in the order Smithay keeps them.
fn children(parent: &WlSurface) -> Vec<WlSurface> {
    smithay::wayland::compositor::get_children(parent)
}
