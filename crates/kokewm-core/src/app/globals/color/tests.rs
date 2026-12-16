// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m5b-plan Q1, m5b-tables 1.1 の 3): real Wayland clients bind wp_color_manager_v1 at
//! versions 1, 2 and 3 against the headless fixture and are told what m5b-tables 1.2 offers
//! their version, in order, then `done`. Sandboxed clients see the global too (ADR-029
//! decision 20), a request newer than the bound version never reaches kokeWM (m5b-tables
//! 1.3). What the objects the manager makes do is `app::color`'s L2.

use std::os::unix::net::UnixStream;

use wayland_client::backend::WaylandError;
use wayland_client::backend::protocol::ProtocolError;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Feature, Primaries, RenderIntent, TransferFunction,
};

use crate::app::client::ClientCaps;
use crate::testkit::client::{ClientColorManager, ClientError, ColorManagerEvent, TestClient};
use crate::testkit::fixture::{Fixture, FixtureError};

fn feature(feature: Feature) -> ColorManagerEvent {
    ColorManagerEvent::Feature(feature.into())
}

fn tf(tf: TransferFunction) -> ColorManagerEvent {
    ColorManagerEvent::TfNamed(tf.into())
}

fn primaries(primaries: Primaries) -> ColorManagerEvent {
    ColorManagerEvent::PrimariesNamed(primaries.into())
}

/// What m5b-tables 1.2 tells a manager bound at `version`, in the order kokeWM sends it.
fn table_1_2(version: u32) -> Vec<ColorManagerEvent> {
    let mut told = vec![ColorManagerEvent::Intent(RenderIntent::Perceptual.into())];
    told.extend(
        [
            Feature::Parametric,
            Feature::SetPrimaries,
            Feature::SetLuminances,
            Feature::SetMasteringDisplayPrimaries,
            Feature::ExtendedTargetVolume,
            Feature::WindowsScrgb,
        ]
        .map(feature),
    );
    if version >= 3 {
        told.push(feature(Feature::WindowsBt2100));
    }
    told.extend(
        [
            TransferFunction::Bt1886,
            TransferFunction::Gamma22,
            TransferFunction::ExtLinear,
        ]
        .map(tf),
    );
    if version == 1 {
        told.push(tf(TransferFunction::Srgb));
    }
    told.push(tf(TransferFunction::St2084Pq));
    if version >= 2 {
        told.push(tf(TransferFunction::CompoundPower24));
    }
    told.extend(
        [
            Primaries::Srgb,
            Primaries::Bt2020,
            Primaries::DciP3,
            Primaries::DisplayP3,
        ]
        .map(primaries),
    );
    told.push(ColorManagerEvent::Done);
    told
}

/// A client of the fixture with a manager bound at `version`, told what it is told.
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

/// m5b-tables 1.2: version 1 is told srgb, and neither compound_power_2_4 (since 2) nor
/// windows_bt2100 (its request is since 3).
#[test]
fn a_manager_bound_at_v1_is_told_v1s_offers_then_done() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (client, manager) = bound(&mut fixture, 1);
    assert_eq!(client.color_manager_events(manager), table_1_2(1));
}

/// m5b-tables 1.2: version 2 is told compound_power_2_4 and not srgb (deprecated since 2).
#[test]
fn a_manager_bound_at_v2_is_told_v2s_offers_then_done() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (client, manager) = bound(&mut fixture, 2);
    assert_eq!(client.color_manager_events(manager), table_1_2(2));
}

/// m5b-tables 1.2: version 3 is told windows_bt2100 as well.
#[test]
fn a_manager_bound_at_v3_is_told_v3s_offers_then_done() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (client, manager) = bound(&mut fixture, 3);
    assert_eq!(client.color_manager_events(manager), table_1_2(3));
}

/// Each manager is told by its own version, also when one client binds several.
#[test]
fn managers_of_one_client_are_each_told_their_versions_offers() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let managers = [3, 1, 2].map(|v| (v, client.bind_color_manager(v).expect("a manager")));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    for (version, manager) in managers {
        assert_eq!(
            client.color_manager_events(manager),
            table_1_2(version),
            "v{version}"
        );
    }
}

/// ADR-029 decision 20 (m5b-plan 3 の 12): a sandboxed client (Flatpak's Chromium, Steam)
/// and every other client sees the global at version 3 and is told the same.
#[test]
fn every_client_sees_the_color_manager_sandboxed_or_not() {
    let mut fixture = Fixture::new().expect("a fixture");
    for caps in [
        ClientCaps::SANDBOXED,
        ClientCaps::NONE,
        ClientCaps::ORDINARY,
    ] {
        let (server_end, client_end) = UnixStream::pair().expect("a socket pair");
        fixture
            .state_mut()
            .insert_client_with(server_end, caps)
            .expect("a client");
        let mut client = TestClient::new(client_end).expect("a client");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(client.color_manager_global_version(), Some(3), "{caps:?}");
        let manager = client.bind_color_manager(3).expect("a manager");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            client.color_manager_events(manager),
            table_1_2(3),
            "{caps:?}"
        );
    }
    let client = fixture.connect().expect("a client");
    assert_eq!(client.color_manager_global_version(), Some(3));
}

/// m5b-tables 1.3 and 2.7: `create_windows_bt2100` (since 3) on a manager of version 1 or 2
/// is refused by wayland-backend before kokeWM sees it (`wl_display.invalid_method`), not
/// kokeWM's `unsupported_feature`. At version 3 it makes an image description.
#[test]
fn a_request_newer_than_the_managers_version_never_reaches_kokewm() {
    for version in [1, 2] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut client, manager) = bound(&mut fixture, version);
        client.create_windows_bt2100(manager).expect("a request");
        let error = protocol_error(fixture.roundtrip(&mut client));
        assert_eq!(
            (error.object_interface.as_str(), error.code),
            ("wl_display", 1),
            "v{version}: {error:?}"
        );
    }
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 3);
    let description = client.create_windows_bt2100(manager).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.image_description_events(description).len(), 1);
}

/// m5b-tables 2.2: kokeWM offers no ICC feature, so `create_icc_creator` is the manager's
/// `unsupported_feature` (0) at every version.
#[test]
fn an_icc_creator_is_an_unsupported_feature_at_every_version() {
    for version in 1..=3 {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut client, manager) = bound(&mut fixture, version);
        client.create_icc_creator(manager).expect("a request");
        let error = protocol_error(fixture.roundtrip(&mut client));
        assert_eq!(
            (error.object_interface.as_str(), error.code),
            ("wp_color_manager_v1", 0),
            "v{version}: {error:?}"
        );
    }
}

/// m5b-plan Q5 (4.8; ADR-029 decisions 20, 21): wp_color_representation_manager_v1 is
/// offered at version 1 to every client, sandboxed or not, and a manager bound is told every
/// alpha mode, the seven pairs of coefficients and range, then `done`.
#[test]
fn every_client_sees_the_color_representation_manager_and_its_offers() {
    use wayland_protocols::wp::color_representation::v1::client::wp_color_representation_surface_v1::{
        AlphaMode, Coefficients, Range,
    };

    use crate::testkit::client::RepresentationOffer;

    let pair =
        |c: Coefficients, r: Range| RepresentationOffer::CoefficientsAndRange(c.into(), r.into());
    let offers = [
        RepresentationOffer::AlphaMode(AlphaMode::PremultipliedElectrical.into()),
        RepresentationOffer::AlphaMode(AlphaMode::PremultipliedOptical.into()),
        RepresentationOffer::AlphaMode(AlphaMode::Straight.into()),
        pair(Coefficients::Identity, Range::Full),
        pair(Coefficients::Bt709, Range::Full),
        pair(Coefficients::Bt709, Range::Limited),
        pair(Coefficients::Bt601, Range::Full),
        pair(Coefficients::Bt601, Range::Limited),
        pair(Coefficients::Bt2020, Range::Full),
        pair(Coefficients::Bt2020, Range::Limited),
        RepresentationOffer::Done,
    ];
    let mut fixture = Fixture::new().expect("a fixture");
    for caps in [
        ClientCaps::SANDBOXED,
        ClientCaps::NONE,
        ClientCaps::ORDINARY,
    ] {
        let (server_end, client_end) = UnixStream::pair().expect("a socket pair");
        fixture
            .state_mut()
            .insert_client_with(server_end, caps)
            .expect("a client");
        let mut client = TestClient::new(client_end).expect("a client");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            client.color_representation_global_version(),
            Some(1),
            "{caps:?}"
        );
        let manager = client.bind_color_representation(1).expect("a manager");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(client.representation_offers(manager), offers, "{caps:?}");
    }
}
