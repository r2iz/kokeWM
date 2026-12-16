// SPDX-License-Identifier: GPL-3.0-or-later
//! A client's surface damage (`wl_surface.damage`) through a compositor (L2; Smithay patch
//! 23). wl_surface.damage has no protocol error, so a damage Smithay cannot map is dropped
//! and its client goes on drawing: one of a negative width or height (N1), the part of one
//! that lies outside a transformed buffer's surface (P1). A surface that its viewport shows
//! at no size (N5) maps no damage; its client ends only where Smithay posts
//! `wp_viewport.bad_size` for that viewport. Before the patch each of them panicked inside
//! Smithay and ended the session: the negative-`Size` debug assertion (which the session
//! profile keeps), or an i32 overflow in the transform.

use smithay::backend::renderer::utils::{CommitCounter, with_renderer_surface_state};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use tracing::Level;
use wayland_client::backend::WaylandError;
use wayland_client::protocol::wl_output::Transform;
use wayland_protocols::wp::viewporter::client::wp_viewport;

use crate::testkit::client::{ClientError, ClientToplevel, ShmContents, TestClient};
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

/// The compositor's surface of the fixture's only window.
fn window_surface(fixture: &Fixture) -> WlSurface {
    let (_, record) = fixture.state().windows().iter().next().expect("the window");
    record
        .window()
        .toplevel()
        .expect("a Wayland toplevel")
        .wl_surface()
        .clone()
}

/// The commit of `surface`'s buffer damage.
fn commit_of(surface: &WlSurface) -> CommitCounter {
    with_renderer_surface_state(surface, |s| s.current_commit()).expect("a renderer state")
}

/// The buffer damage `surface`'s commits brought since `since`, as `[x, y, w, h]`.
fn damage_since(surface: &WlSurface, since: CommitCounter) -> Vec<[i32; 4]> {
    with_renderer_surface_state(surface, |s| s.damage_since(Some(since)))
        .expect("a renderer state")
        .iter()
        .map(|r| [r.loc.x, r.loc.y, r.size.w, r.size.h])
        .collect()
}

/// A fixture showing a client's 64x48 window.
fn mapped() -> (Fixture, TestClient, ClientToplevel) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a window");
    (fixture, client, toplevel)
}

/// The client draws on: a damage of `[1, 2, 3, 4]`, which the compositor keeps as `buffer`
/// (in its buffer, under the surface's transform), and its frame callbacks are answered.
fn draws_on(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    buffer: [i32; 4],
) {
    let surface = window_surface(fixture);
    let before = commit_of(&surface);
    client
        .redraw_surface(toplevel, &[[1, 2, 3, 4]])
        .expect("sent");
    fixture.roundtrip(client).expect("the client stays");
    assert_eq!(damage_since(&surface, before), [buffer]);
    let frames = client.frames_done(toplevel);
    let id = fixture.output_id();
    let now = koke_time::Clock::now(&crate::app::clock::MonotonicClock);
    fixture.state_mut().send_frame_callbacks(id, now, None);
    fixture.roundtrip(client).expect("the client stays");
    assert!(
        client.frames_done(toplevel) > frames,
        "its frames are answered"
    );
    assert_eq!(fixture.state().windows().len(), 1, "its window stays");
}

/// Patch 23 (N1): a damage of a negative width or height is dropped in the request, where
/// Smithay made a `Size` of it: no error ends the client, its commit brings no damage, and
/// it draws on.
#[test]
fn a_surface_damage_of_a_negative_size_is_dropped() {
    for damage in [[0, 0, -1, 1], [0, 0, 1, -1], [10, 10, i32::MIN, i32::MIN]] {
        let (mut fixture, mut client, toplevel) = mapped();
        let surface = window_surface(&fixture);
        let before = commit_of(&surface);
        let ((), log) = capture(|| {
            client.redraw_surface(toplevel, &[damage]).expect("sent");
            fixture
                .roundtrip(&mut client)
                .expect("no error ends the client");
        });
        assert_eq!(commit_of(&surface), before, "no damage: {damage:?}");
        assert!(log.at_or_above(Level::WARN).is_empty(), "{log:?}");
        draws_on(&mut fixture, &mut client, toplevel, [1, 2, 3, 4]);
    }
}

/// Patch 23 (N1), the pin: a damage of one pixel is kept, and one of no size damages
/// nothing, as before.
#[test]
fn a_surface_damage_of_one_pixel_is_kept() {
    let (mut fixture, mut client, toplevel) = mapped();
    let surface = window_surface(&fixture);
    let before = commit_of(&surface);
    client
        .redraw_surface(toplevel, &[[7, 9, 1, 1], [3, 3, 0, 0]])
        .expect("sent");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(damage_since(&surface, before), [[7, 9, 1, 1]]);
}

/// Patch 23 (P1): damage reaching into a transformed buffer's surface from far outside it
/// (a rectangle from i32::MIN + 10, i32::MAX wide or high), and damage far outside it,
/// overflowed in Smithay's transform at the commit. The far damage is dropped and the
/// reaching one clipped to the surface; no error ends the client, which draws on.
#[test]
fn a_surface_damage_far_outside_a_transformed_buffer_is_clipped_to_its_surface() {
    // The 64x48 buffer's surface is 48x64 under the 90-degree transforms. Clipped, the two
    // reaching rectangles are (0, 20, 9, 1) and (30, 0, 1, 9) of the surface.
    for (transform, left, up, drawn) in [
        (Transform::_90, [43, 0, 1, 9], [55, 30, 9, 1], [58, 1, 4, 3]),
        (
            Transform::_180,
            [55, 27, 9, 1],
            [33, 39, 1, 9],
            [60, 42, 3, 4],
        ),
        (
            Transform::_270,
            [20, 39, 1, 9],
            [0, 17, 9, 1],
            [2, 44, 4, 3],
        ),
        (
            Transform::Flipped,
            [55, 20, 9, 1],
            [33, 0, 1, 9],
            [60, 2, 3, 4],
        ),
        (
            Transform::Flipped90,
            [43, 39, 1, 9],
            [55, 17, 9, 1],
            [58, 44, 4, 3],
        ),
        (
            Transform::Flipped180,
            [0, 27, 9, 1],
            [30, 39, 1, 9],
            [1, 42, 3, 4],
        ),
        (
            Transform::Flipped270,
            [20, 0, 1, 9],
            [0, 30, 9, 1],
            [2, 1, 4, 3],
        ),
    ] {
        let (mut fixture, mut client, toplevel) = mapped();
        let surface = window_surface(&fixture);
        let before = commit_of(&surface);
        let ((), log) = capture(|| {
            client
                .set_buffer_transform(toplevel, transform)
                .expect("sent");
            client
                .redraw_surface(
                    toplevel,
                    &[
                        [i32::MIN, 0, 1, 1],
                        [0, i32::MIN, 1, 1],
                        [i32::MIN + 10, 20, i32::MAX, 1],
                        [30, i32::MIN + 10, 1, i32::MAX],
                    ],
                )
                .expect("sent");
            fixture
                .roundtrip(&mut client)
                .expect("no error ends the client");
        });
        assert_eq!(damage_since(&surface, before), [left, up], "{transform:?}");
        assert!(log.at_or_above(Level::WARN).is_empty(), "{log:?}");
        draws_on(&mut fixture, &mut client, toplevel, drawn);
    }
}

/// Patch 23 (P1), the pin: the whole surface damaged as clients do (0, 0, i32::MAX,
/// i32::MAX) is the whole buffer under every transform.
#[test]
fn a_surface_damaged_whole_is_its_whole_buffer_under_every_transform() {
    for transform in [
        Transform::Normal,
        Transform::_90,
        Transform::_180,
        Transform::_270,
        Transform::Flipped,
        Transform::Flipped90,
        Transform::Flipped180,
        Transform::Flipped270,
    ] {
        let (mut fixture, mut client, toplevel) = mapped();
        let surface = window_surface(&fixture);
        let before = commit_of(&surface);
        client
            .set_buffer_transform(toplevel, transform)
            .expect("sent");
        client
            .redraw_surface(toplevel, &[[0, 0, i32::MAX, i32::MAX]])
            .expect("sent");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            damage_since(&surface, before),
            [[0, 0, 64, 48]],
            "{transform:?}"
        );
    }
}

/// Patch 23 (N5): a viewport source less than a unit wide and high, with no destination,
/// shows the surface at no size (its scale is zero), and a damage of no size at a positive
/// offset then reached the negative-`Size` assert at the commit. Here the viewport came after
/// the surface's first buffer, and Smithay adds its check for such a source (the
/// `wp_viewport.bad_size` pre-commit hook) only for a viewport that came before: no error
/// ends the client. The commit maps no damage; once the viewport is unset, the client draws
/// on. That no error ends the client is the missing hook, a known gap left to the user
/// (third_party/smithay/README.md, 23's edges): if the hook is added, this client ends with
/// `bad_size` as in the next test.
#[test]
fn a_surface_its_viewport_shows_at_no_size_maps_no_damage() {
    let (mut fixture, mut client, toplevel) = mapped();
    let surface = window_surface(&fixture);
    let before = commit_of(&surface);
    let ((), log) = capture(|| {
        client
            .set_viewport(toplevel, Some([0.0, 0.0, 0.5, 0.5]), None)
            .expect("sent");
        client
            .redraw_surface(toplevel, &[[1, 1, 0, 0]])
            .expect("sent");
        fixture
            .roundtrip(&mut client)
            .expect("no error ends the client");
    });
    assert_eq!(commit_of(&surface), before, "no damage");
    assert!(log.at_or_above(Level::WARN).is_empty(), "{log:?}");

    client.set_viewport(toplevel, None, None).expect("sent");
    draws_on(&mut fixture, &mut client, toplevel, [1, 2, 3, 4]);
}

/// Patch 23 (N5): the same, with the viewport got before the surface's first buffer (an
/// integer source then, which is no error). The commit with the source under a unit maps no
/// damage; the client ends with the `wp_viewport.bad_size` Smithay posted for that source
/// (no new error), and kokeWM serves the others.
#[test]
fn a_surface_shown_at_no_size_ends_its_client_with_bad_size() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(&mut client, ShmContents::Zero, |client, toplevel| {
            client.set_viewport(toplevel, Some([0.0, 0.0, 32.0, 24.0]), None)
        })
        .expect("a window");
    client
        .set_viewport(toplevel, Some([0.0, 0.0, 0.5, 0.5]), None)
        .expect("sent");
    client
        .redraw_surface(toplevel, &[[1, 1, 0, 0]])
        .expect("sent");

    let (error, log) = capture(|| protocol_error(fixture.roundtrip(&mut client)));
    assert_eq!(
        error,
        (
            "wp_viewport".to_owned(),
            wp_viewport::Error::BadSize as u32,
            "destination size is not integer".to_owned()
        )
    );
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
