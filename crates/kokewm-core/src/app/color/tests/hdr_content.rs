// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan 4.11 (W3): what a window shows beyond SDR white for its captures, from its
//! surfaces' applied colors. An untagged or identity window shows SDR; a PQ window is an HDR
//! window; a managed window whose headroom is SDR white's may still go beyond it (its clamp on
//! an HDR output is the display's limit), and is not an HDR window.

use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use super::{bound, described, gamma22, named, pq};
use crate::app::color::HdrContent;
use crate::testkit::client::{ClientColorManager, ClientToplevel, ParamsRequest, TestClient};
use crate::testkit::fixture::Fixture;

const PERCEPTUAL: u32 = 0;

/// What the fixture's only window shows.
fn shown(fixture: &Fixture) -> HdrContent {
    let windows = fixture.state().windows();
    assert_eq!(windows.len(), 1, "one window");
    let (_, record) = windows.iter().next().expect("one window");
    HdrContent::of(record.window())
}

/// A v2 client with a mapped toplevel.
fn mapped() -> (Fixture, TestClient, ClientColorManager, ClientToplevel) {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 2);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    (fixture, client, manager, toplevel)
}

/// The window of `toplevel` described by `requests` from its next commit on.
fn describe(
    fixture: &mut Fixture,
    client: &mut TestClient,
    manager: ClientColorManager,
    toplevel: ClientToplevel,
    requests: &[ParamsRequest],
) {
    let surface = client
        .get_color_surface(manager, toplevel)
        .expect("a surface");
    let description = described(client, manager, requests);
    fixture.roundtrip(client).expect("a roundtrip");
    client
        .set_surface_description(surface, description, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(client).expect("a roundtrip");
}

const SDR: HdrContent = HdrContent {
    hdr: false,
    beyond_white: false,
};

#[test]
fn an_untagged_window_shows_sdr() {
    let (fixture, _client, _manager, _toplevel) = mapped();
    assert_eq!(shown(&fixture), SDR);
}

#[test]
fn an_identity_window_shows_sdr() {
    let (mut fixture, mut client, manager, toplevel) = mapped();
    describe(&mut fixture, &mut client, manager, toplevel, &gamma22());
    assert_eq!(shown(&fixture), SDR);
}

#[test]
fn a_pq_window_is_an_hdr_window() {
    let (mut fixture, mut client, manager, toplevel) = mapped();
    describe(&mut fixture, &mut client, manager, toplevel, &pq());
    assert_eq!(
        shown(&fixture),
        HdrContent {
            hdr: true,
            beyond_white: true,
        }
    );
}

/// gamma22 on BT.2020: managed (its primaries are not BT.709's), its headroom SDR white's.
#[test]
fn a_managed_window_without_headroom_may_go_beyond_white_but_is_no_hdr_window() {
    let (mut fixture, mut client, manager, toplevel) = mapped();
    let wide = named(TransferFunction::Gamma22, Primaries::Bt2020);
    describe(&mut fixture, &mut client, manager, toplevel, &wide);
    assert_eq!(
        shown(&fixture),
        HdrContent {
            hdr: false,
            beyond_white: true,
        }
    );
}

/// The description unset, the next commit shows SDR again.
#[test]
fn a_window_whose_description_is_unset_shows_sdr_again() {
    let (mut fixture, mut client, manager, toplevel) = mapped();
    let surface = client
        .get_color_surface(manager, toplevel)
        .expect("a surface");
    let description = described(&mut client, manager, &pq());
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .set_surface_description(surface, description, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(shown(&fixture).hdr);
    client.unset_surface_description(surface).expect("an unset");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(shown(&fixture), SDR);
}
