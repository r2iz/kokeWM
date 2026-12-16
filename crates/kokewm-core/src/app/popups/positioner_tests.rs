// SPDX-License-Identifier: GPL-3.0-or-later
//! Positioners at the edges of 32-bit coordinates, against the headless fixture (L2; SHOT-A#1,
//! Smithay patch 22): a `get_popup` or a `reposition` whose popup would leave i32 ends its
//! client with `xdg_wm_base.invalid_positioner`, and kokeWM serves the others; a flip that
//! would leave i32 is not taken; popups accepted at the edges are placed, drawn, hit and
//! forgotten (the boundary probe). Under the session profile's overflow checks, each of these
//! panicked before patch 22 and ended the session.
//!
//! Smithay patch 23: a negative `xdg_positioner.set_parent_size` ends its client with
//! `xdg_positioner.invalid_input` (Smithay made it a `Size`, whose debug assertion the session
//! profile keeps, and ended the session); a zero one is no error.

use koke_geom::Point;
use tracing::Level;
use wayland_client::backend::WaylandError;
use wayland_protocols::xdg::shell::client::xdg_positioner::{
    Anchor, ConstraintAdjustment, Gravity,
};
use wayland_protocols::xdg::shell::client::{xdg_positioner, xdg_wm_base};

use super::tests::map_popup;
use crate::app::focus::{FocusTarget, Hit};
use crate::assert_census_eq;
use crate::elements::scene::surface_elements;
use crate::testkit::client::{
    ClientError, ClientPopup, ClientSurface, ClientToplevel, PopupConfigure, PopupParent,
    PopupSpec, TestClient,
};
use crate::testkit::fixture::{Fixture, FixtureError, OutputSpec};
use crate::testkit::log_capture::capture;
use crate::testkit::recording::RecordingRenderer;

/// The message of patch 22's `invalid_positioner`.
const OUTSIDE: &str = "the popup or its anchor point is outside the 32-bit coordinate range";

/// The message of patch 23's `invalid_input` for a negative parent size.
const NEGATIVE_PARENT_SIZE: &str = "Invalid parent size for positioner.";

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

/// A fixture with one client and its window (64x48 at the origin).
fn one_window() -> (Fixture, TestClient, ClientToplevel) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    (fixture, client, toplevel)
}

/// A 1x1 popup anchored at `anchor` of `anchor_rect`, towards the bottom right.
fn anchored(anchor_rect: [i32; 4], anchor: Anchor) -> PopupSpec {
    PopupSpec {
        anchor_rect,
        anchor,
        ..PopupSpec::at((0, 0), (1, 1))
    }
}

/// The client's next roundtrip ends it with `invalid_positioner`, logging no ERROR and one
/// WARN at most; then another client maps a window and is served.
fn ends_with_invalid_positioner(fixture: Fixture, client: TestClient) {
    let error = (
        "xdg_wm_base",
        xdg_wm_base::Error::InvalidPositioner as u32,
        OUTSIDE,
    );
    ends_with(fixture, client, error);
}

/// The client's next roundtrip ends it with `error` (its interface, code and message),
/// logging no ERROR and one WARN at most; then another client maps a window and is served.
fn ends_with(mut fixture: Fixture, mut client: TestClient, error: (&str, u32, &str)) {
    let (got, log) = capture(|| protocol_error(fixture.roundtrip(&mut client)));
    let (interface, code, message) = error;
    assert_eq!(got, (interface.to_owned(), code, message.to_owned()));
    assert!(log.at_or_above(Level::ERROR).is_empty(), "{log:?}");
    assert!(log.at_or_above(Level::WARN).len() <= 1, "{log:?}");

    let mut other = fixture.connect().expect("another client");
    fixture
        .map_toplevel(&mut other)
        .expect("another client's window");
    drop(client);
    fixture.settle(&mut [&mut other]).expect("settled");
    assert_eq!(
        fixture.state().windows().len(),
        1,
        "the other client's window alone"
    );
    fixture
        .roundtrip(&mut other)
        .expect("the other client stays");
}

/// An anchor point past i32 (the right edge of an anchor rectangle at i32::MAX): Smithay's
/// `get_popup` computed it before any handler and overflowed.
#[test]
fn a_popup_anchored_past_i32_ends_its_client_with_invalid_positioner() {
    let (fixture, mut client, toplevel) = one_window();
    client
        .create_popup(
            PopupParent::Toplevel(toplevel),
            anchored([i32::MAX, 0, 1, 1], Anchor::Right),
        )
        .expect("a popup");
    ends_with_invalid_positioner(fixture, client);
}

/// A popup inside i32 whose anchor point is past it (the gravity and the offset bring the
/// popup back): the anchor point alone refuses it.
#[test]
fn a_popup_inside_i32_anchored_past_it_ends_its_client_with_invalid_positioner() {
    let (fixture, mut client, toplevel) = one_window();
    let spec = PopupSpec {
        gravity: Gravity::Left,
        offset: (-10, 0),
        ..anchored([i32::MAX, 0, 2, 1], Anchor::Right)
    };
    client
        .create_popup(PopupParent::Toplevel(toplevel), spec)
        .expect("a popup");
    ends_with_invalid_positioner(fixture, client);
}

/// An offset that puts the popup's corner at i32::MAX exactly: its far edge is past i32, and
/// kokeWM's placement overflowed in Smithay's `compute_offsets`.
#[test]
fn a_popup_offset_past_i32_ends_its_client_with_invalid_positioner() {
    let (fixture, mut client, toplevel) = one_window();
    let spec = PopupSpec {
        offset: (i32::MAX, 0),
        ..PopupSpec::at((0, 0), (1, 1))
    };
    client
        .create_popup(PopupParent::Toplevel(toplevel), spec)
        .expect("a popup");
    ends_with_invalid_positioner(fixture, client);
}

/// A mapped popup repositioned past i32: kokeWM's placement asked for its anchor point and
/// overflowed.
#[test]
fn a_reposition_past_i32_ends_its_client_with_invalid_positioner() {
    let (mut fixture, mut client, toplevel) = one_window();
    let popup = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Toplevel(toplevel),
        PopupSpec::at((10, 10), (100, 50)),
        false,
    );
    client
        .reposition_popup(popup, anchored([i32::MAX, 0, 1, 1], Anchor::Right), 7)
        .expect("a reposition request");
    ends_with_invalid_positioner(fixture, client);
}

/// Patch 23 (N2): a negative parent size, on a positioner no popup uses yet. Smithay made
/// it a `Size` in the request's arm, and `Size::new`'s debug assertion ended the session.
#[test]
fn a_negative_parent_size_ends_its_client_with_invalid_input() {
    for (width, height) in [(-1, 0), (0, -1), (i32::MIN, i32::MAX)] {
        let (fixture, mut client, _) = one_window();
        client
            .send_positioner_parent_size(width, height)
            .expect("sent");
        let error = (
            "xdg_positioner",
            xdg_positioner::Error::InvalidInput as u32,
            NEGATIVE_PARENT_SIZE,
        );
        ends_with(fixture, client, error);
    }
}

/// Patch 23 (N2): a parent size of zero is no error (only a negative one is; `set_size`'s
/// `< 1` would end real clients that send 0), nor is the largest one.
#[test]
fn a_zero_or_large_parent_size_is_no_error() {
    for (width, height) in [(0, 0), (0, 1), (1, 0), (i32::MAX, i32::MAX)] {
        let (mut fixture, mut client, _) = one_window();
        client
            .send_positioner_parent_size(width, height)
            .expect("sent");
        fixture
            .roundtrip(&mut client)
            .expect("the client is served");
    }
}

/// A popup 5 short of i32::MAX, past its output's right edge, that may flip and slide: the
/// flip would put it past i32, so it is not taken, and the popup slides back into the
/// output (1280 wide).
#[test]
fn a_popup_whose_flip_would_leave_i32_is_slid_into_its_area() {
    let (mut fixture, mut client, toplevel) = one_window();
    let spec = PopupSpec {
        size: (100, 10),
        anchor_rect: [i32::MAX - 5, 0, 1, 1],
        anchor: Anchor::Left,
        gravity: Gravity::Left,
        adjust: ConstraintAdjustment::FlipX | ConstraintAdjustment::SlideX,
        offset: (0, 0),
        reactive: false,
    };
    let popup = client
        .create_popup(PopupParent::Toplevel(toplevel), spec)
        .expect("a popup");
    client.commit_popup(popup).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.popup_configure(popup),
        Some(PopupConfigure {
            at: (1180, -5),
            size: (100, 10)
        })
    );
    fixture
        .roundtrip(&mut client)
        .expect("the client is served");
}

/// The popups of one of the boundary probe's variants: each one's parent (the window, or
/// the variant's popup at that index) and positioner.
type Probe = &'static [(Option<usize>, PopupSpec)];

/// Where the popups of a variant are configured, in their parents' coordinates.
type Places = &'static [(i32, i32)];

/// A 50x20 popup anchored at the corner `anchor` of a 1x1 rectangle at `at`, towards
/// `gravity`, not to be adjusted.
const fn probe(at: (i32, i32), anchor: Anchor, gravity: Gravity) -> PopupSpec {
    PopupSpec {
        size: (50, 20),
        anchor_rect: [at.0, at.1, 1, 1],
        anchor,
        gravity,
        adjust: ConstraintAdjustment::empty(),
        offset: (0, 0),
        reactive: false,
    }
}

const K1: PopupSpec = probe((i32::MAX - 200, 0), Anchor::TopLeft, Gravity::BottomRight);
const K3: PopupSpec = probe((i32::MIN + 200, 0), Anchor::TopLeft, Gravity::TopLeft);

/// The boundary probe's variants: their name, their popups, and where they are configured.
const PROBES: [(&str, Probe, Places); 6] = [
    ("k1", &[(None, K1)], &[(i32::MAX - 200, 0)]),
    // The right edge at i32::MAX exactly.
    (
        "k2",
        &[(
            None,
            probe((i32::MAX - 51, 0), Anchor::TopRight, Gravity::BottomRight),
        )],
        &[(i32::MAX - 50, 0)],
    ),
    ("k3", &[(None, K3)], &[(i32::MIN + 150, -20)]),
    (
        "k4",
        &[(
            None,
            probe((0, i32::MAX - 100), Anchor::TopLeft, Gravity::BottomRight),
        )],
        &[(0, i32::MAX - 100)],
    ),
    // Each inside i32 on its own, their sum not: the child's origin on the desktop is past
    // i32, and its area there is empty.
    (
        "k5",
        &[
            (None, K1),
            (
                Some(0),
                PopupSpec {
                    offset: (i32::MAX - 100, 0),
                    ..probe((0, 0), Anchor::TopLeft, Gravity::BottomRight)
                },
            ),
        ],
        &[(i32::MAX - 200, 0), (i32::MAX - 100, 0)],
    ),
    // The child's area comes through the saturating casts of its parent's origin: from
    // i32::MAX - 149 to i32::MAX (the output's 0 to 1280 from i32::MIN + 150), where it slides.
    (
        "k6",
        &[
            (None, K3),
            (
                Some(0),
                PopupSpec {
                    adjust: ConstraintAdjustment::SlideX,
                    ..probe((0, 0), Anchor::TopLeft, Gravity::BottomRight)
                },
            ),
        ],
        &[(i32::MIN + 150, -20), (i32::MAX - 149, 0)],
    ),
];

/// Whether `at` and `size`'s far edges are inside i32, computed in i64.
fn inside_i32(at: (i32, i32), size: (i32, i32)) -> bool {
    i64::from(at.0) + i64::from(size.0) <= i64::from(i32::MAX)
        && i64::from(at.1) + i64::from(size.1) <= i64::from(i32::MAX)
}

/// The boundary probe (no mutation: a probe): popups patch 22 accepts at the edges of i32
/// are configured where their positioners say, inside i32, then drawn, hit around and
/// forgotten without a panic, on an output at scale 1 and one at scale 2. All but k6's
/// child sit about 2^31 from the output, out of the pointer's reach (that one is just above
/// it): what is probed is the gathering of their elements, bounds and outputs around the
/// draw and the hit, and kokeWM's sums over their positions.
#[test]
fn popups_at_the_edges_of_i32_are_placed_drawn_hit_and_forgotten() {
    for scale in [120, 240] {
        for (name, popups, places) in PROBES {
            let mut fixture = Fixture::with_outputs(&[OutputSpec {
                mode: (1280, 800),
                scale,
            }])
            .expect("a fixture");
            let mut client = fixture.connect().expect("a client");
            let toplevel = fixture
                .map_toplevel(&mut client)
                .expect("a mapped toplevel");
            let base = fixture.census();

            let mut mapped: Vec<ClientPopup> = Vec::new();
            for (parent, spec) in popups {
                let parent = match parent {
                    Some(i) => PopupParent::Popup(mapped[*i]),
                    None => PopupParent::Toplevel(toplevel),
                };
                mapped.push(map_popup(&mut fixture, &mut client, parent, *spec, false));
            }
            for ((popup, (_, spec)), place) in mapped.iter().zip(popups.iter()).zip(places.iter()) {
                let configure = client.popup_configure(*popup).expect("configured");
                assert_eq!(configure.size, spec.size, "{name} at {scale}");
                assert_eq!(configure.at, *place, "{name} at {scale}");
                assert!(
                    inside_i32(configure.at, configure.size),
                    "{name} at {scale}"
                );
            }

            let frame = fixture
                .state()
                .output_frame(fixture.output_id())
                .expect("an output");
            let placed = surface_elements(
                &mut RecordingRenderer::new(),
                &fixture.state().scene_snapshot(),
                &frame,
                &crate::elements::color::SceneColor::default(),
            );
            assert!(!placed.elements.is_empty(), "{name} at {scale}: the window");
            let hit = fixture.state().hit(Point::new(10.0, 10.0));
            assert!(
                matches!(
                    hit,
                    Some(Hit::Surface {
                        target: FocusTarget::Window(_),
                        ..
                    })
                ),
                "{name} at {scale}: {hit:?}"
            );
            fixture.pointer_at(10.0, 10.0);
            fixture.roundtrip(&mut client).expect("a roundtrip");
            assert_eq!(
                client.pointer_focus(),
                Some(ClientSurface::Toplevel(toplevel)),
                "{name} at {scale}"
            );

            for popup in mapped.iter().rev() {
                client.destroy_popup(*popup).expect("destroyed");
            }
            fixture.roundtrip(&mut client).expect("a roundtrip");
            assert_census_eq!(base, fixture.census());
        }
    }
}
