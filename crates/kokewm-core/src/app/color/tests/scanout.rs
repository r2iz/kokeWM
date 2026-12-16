// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan W5 (3 の 22 and 23; ADR-029 decisions 27 and 28): whether a surface's buffer may
//! bypass composition, from what its latest commit applied: its plan's description, its
//! current color-representation metadata and its buffer's format. The metadata is set on the
//! server's current state: the test client speaks no color-representation (its global is
//! wave 4's Q5 wiring).

use koke_color::ycbcr::{ChromaLocation, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use koke_color::{ScanoutBlock, ScanoutEligibility};
use smithay::backend::allocator::Fourcc;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::with_states;

use super::{bound, described, gamma22, pq, window_surface};
use crate::app::color::scanout_eligibility;
use crate::protocols::color_representation::{AlphaMode, ColorRepresentation};
use crate::testkit::fixture::Fixture;

const PERCEPTUAL: u32 = 0;

/// What `surface` with `representation` current says of a buffer in `fourcc`.
fn eligibility(
    surface: &WlSurface,
    representation: ColorRepresentation,
    fourcc: Fourcc,
) -> ScanoutEligibility {
    with_states(surface, |states| {
        *states.cached_state.get::<ColorRepresentation>().current() = representation;
        scanout_eligibility(states, fourcc)
    })
}

#[test]
fn a_surface_is_eligible_only_with_identity_color_and_no_metadata() {
    use ScanoutEligibility::{Eligible, Ineligible};
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 2);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let surface = window_surface(&fixture);
    let none = ColorRepresentation::default();
    let identity = Some(YcbcrModel::new(
        YcbcrCoefficients::Identity,
        YcbcrRange::Full,
    ));
    let bt709 = Some(YcbcrModel::new(
        YcbcrCoefficients::Bt709,
        YcbcrRange::Limited,
    ));
    let rows: [(&str, ColorRepresentation, Fourcc, ScanoutEligibility); 10] = [
        ("untagged XR24", none, Fourcc::Xrgb8888, Eligible),
        ("untagged AB24", none, Fourcc::Abgr8888, Eligible),
        (
            "untagged AR30",
            none,
            Fourcc::Argb2101010,
            Ineligible(ScanoutBlock::Format),
        ),
        (
            "untagged NV12",
            none,
            Fourcc::Nv12,
            Ineligible(ScanoutBlock::Format),
        ),
        (
            "RGB565, no decode",
            none,
            Fourcc::Rgb565,
            Ineligible(ScanoutBlock::Format),
        ),
        (
            "straight α",
            ColorRepresentation::with(Some(AlphaMode::Straight), None, None),
            Fourcc::Argb8888,
            Ineligible(ScanoutBlock::Alpha),
        ),
        (
            "optical α",
            ColorRepresentation::with(Some(AlphaMode::PremultipliedOptical), None, None),
            Fourcc::Argb8888,
            Ineligible(ScanoutBlock::Alpha),
        ),
        // J-2645: a value set, even the default's, is metadata.
        (
            "electrical α set",
            ColorRepresentation::with(Some(AlphaMode::PremultipliedElectrical), None, None),
            Fourcc::Argb8888,
            Ineligible(ScanoutBlock::Representation),
        ),
        (
            "(identity, full)",
            ColorRepresentation::with(None, identity, None),
            Fourcc::Xrgb8888,
            Ineligible(ScanoutBlock::Representation),
        ),
        // The commit's check refuses it; the gate does not scan out what has no decode.
        (
            "a YCbCr matrix on RGB",
            ColorRepresentation::with(None, bt709, Some(ChromaLocation::Type0)),
            Fourcc::Xrgb8888,
            Ineligible(ScanoutBlock::Representation),
        ),
    ];
    for (what, representation, fourcc, expected) in rows {
        assert_eq!(
            eligibility(&surface, representation, fourcc),
            expected,
            "{what}"
        );
    }

    let color = client
        .get_color_surface(manager, toplevel)
        .expect("a color object");
    for (what, requests, expected) in [
        (
            "PQ on BT.2020",
            pq(),
            Ineligible(ScanoutBlock::ColorManaged),
        ),
        ("gamma 2.2 on sRGB's primaries", gamma22(), Eligible),
    ] {
        let description = described(&mut client, manager, &requests);
        client
            .set_surface_description(color, description, PERCEPTUAL)
            .expect("a set");
        client.commit(toplevel).expect("a commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            eligibility(&surface, none, Fourcc::Xrgb8888),
            expected,
            "{what}"
        );
        assert_eq!(
            eligibility(&surface, none, Fourcc::Nv12),
            Ineligible(ScanoutBlock::Format),
            "{what}: the format first"
        );
    }
    client.unset_surface_description(color).expect("an unset");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        eligibility(&surface, none, Fourcc::Xrgb8888),
        Eligible,
        "untagged again"
    );
}
