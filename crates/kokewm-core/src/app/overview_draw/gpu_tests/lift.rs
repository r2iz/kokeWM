// SPDX-License-Identifier: GPL-3.0-or-later
//! K6's L3 (judgment-log 142.8, S8: T-K6.7, T-K6.8; feature `gpu-tests`, run through
//! `scripts/check-gpu.sh`): a declared mode that lifts a window, as the user's Flip under the
//! policy edit P does (a WINDOW card for its item and the item's window in place at an alpha
//! of 0), drawn on the GPU and read back by an independent device. The desk is a white
//! wallpaper (a background layer surface over the whole output); the window `layers`' 1-px
//! checker, with a checker popup to the right of it; the mode's background transparent, so
//! that the desktop shows wherever the mode draws nothing.
//!
//! - T-K6.7: once its card has a picture, the window and its popup leave their places to the
//!   wallpaper and the card shows the window pixel for pixel, at the scales 1 and 1.5; the
//!   frame before (its card's first picture) still shows it in place (K6's picture gate).
//! - T-K6.8: while the pool refuses every image, the card has no picture and the window stays
//!   whole in place: no hole (D3 of judgment-log 142.1); once the pool has room again, the
//!   card gets its picture and the next frame lifts the window.

use koke_geom::{Homography, OutputPhysical, Rect, Scale120};
use koke_render::reference::Image8;
use koke_time::Clock as _;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    Anchor, KeyboardInteractivity,
};

use super::layers::{checker, desk, differing, frame_of, item_rect, pictures};
use super::{after, close, grouped, open};
use crate::app::clock::MonotonicClock;
use crate::app::overview::declared::check::DeclaredMode;
use crate::app::overview::declared::mode::{Source, View};
use crate::app::overview_draw::tests::modes::{Look, mode_on, rect, template, unit_onto};
use crate::testkit::client::{
    ClientToplevel, LayerSpec, PopupParent, PopupSpec, ShmContents, TestClient,
};
use crate::testkit::gpu_fixture::GpuFixture;

/// How far the card rests from its window, in logical px (whole physical px at 1 and 1.5),
/// clear of the window and its popup.
const CARD_SHIFT: (f64, f64) = (120.0, 64.0);

/// The popup: its corner at x 71 (past the 64-px window's right edge) and y 10 of the
/// window's geometry, 40 × 30, a 1-px checker.
const MENU: ((i32, i32), (i32, i32)) = ((71, 10), (40, 30));

/// Maps a white wallpaper of `client`: a background layer surface over the whole output.
fn wallpaper(gpu: &mut GpuFixture, client: &mut TestClient) {
    let spec = LayerSpec {
        layer: Layer::Background,
        output: None,
        size: (0, 0),
        anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
        exclusive_zone: -1,
        margin: (0, 0, 0, 0),
        keyboard: KeyboardInteractivity::None,
    };
    let layer = client.create_layer_surface(&spec).expect("a wallpaper");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    client.ack_layer_and_attach(layer).expect("drawn");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
}

/// Maps the [`MENU`] popup of `toplevel`.
fn menu(gpu: &mut GpuFixture, client: &mut TestClient, toplevel: ClientToplevel) {
    let (at, (width, height)) = MENU;
    let spec = PopupSpec {
        offset: (at.0 - 63, 0),
        ..PopupSpec::at((63, at.1), (width, height))
    };
    let popup = (client.create_popup(PopupParent::Toplevel(toplevel), spec)).expect("a popup");
    client.commit_popup(popup).expect("the initial commit");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    (client.ack_popup_and_attach(popup, ShmContents::Checker { width, height })).expect("mapped");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
}

/// A mode over the output's windows that lifts each: its WINDOW card mapped by `card`, its
/// window in place (WINDOWS_IN_PLACE, mapped by `place`) at an alpha of 0, over a transparent
/// background.
fn lifting(
    card: Homography<OutputPhysical, OutputPhysical>,
    place: Homography<OutputPhysical, OutputPhysical>,
) -> std::rc::Rc<DeclaredMode> {
    mode_on(
        Source::OutputWindows,
        vec![
            template(View::Window, true, 0),
            template(View::WindowsInPlace, true, 1),
        ],
        &[Look::once(card), Look::once(place).tint(1.0, 0.0)],
        0,
    )
}

/// The pixels of `image` (x, y) that differ from `other`'s by more than 1 in a channel, of
/// those `at` holds: how many, and the first few.
fn differing_at(
    image: &Image8,
    other: &Image8,
    at: impl Iterator<Item = (u32, u32)>,
) -> (usize, Vec<(u32, u32)>) {
    let mut count = 0;
    let mut first = Vec::new();
    for (x, y) in at {
        let (a, b) = (image.rgba(x, y), other.rgba(x, y));
        if a.iter().zip(&b).take(3).any(|(p, q)| p.abs_diff(*q) > 1) {
            count += 1;
            if first.len() < 6 {
                first.push((x, y));
            }
        }
    }
    (count, first)
}

/// Every pixel of `image` (x, y).
fn every_pixel(image: &Image8) -> impl Iterator<Item = (u32, u32)> + use<> {
    let (w, h) = (image.width, image.height);
    (0..h).flat_map(move |y| (0..w).map(move |x| (x, y)))
}

/// Every pixel of `image` but those of `out` grown by `by` px.
fn pixels_but(
    image: &Image8,
    out: Rect<i32, OutputPhysical>,
    by: i32,
) -> impl Iterator<Item = (u32, u32)> + use<> {
    every_pixel(image).filter(move |&(x, y)| {
        let (x, y) = (x as i32, y as i32);
        let within_x = out.left() - by <= x && x < out.right() + by;
        let within_y = out.top() - by <= y && y < out.bottom() + by;
        !(within_x && within_y)
    })
}

/// Shifts `r` by `(dx, dy)`.
fn shifted(r: Rect<i32, OutputPhysical>, (dx, dy): (i32, i32)) -> Rect<i32, OutputPhysical> {
    Rect::from_edges(r.left() + dx, r.top() + dy, r.right() + dx, r.bottom() + dy).expect("a rect")
}

/// T-K6.7 (judgment-log 142.8, K6 of 142.1; plan 3.4): a lifted window leaves the wallpaper,
/// and its card shows it, at the scales 1 and 1.5. A mode draws the window's card [`CARD_SHIFT`]
/// away at its own size (OPEN 0's card, moved) and the window in place at an alpha of 0:
/// - its first frame, whose card's picture is drawn in it, shows the window and its popup in
///   place (the picture gate: no hole before the card shows it);
/// - the next frame shows, everywhere but on the card, exactly what the wallpaper alone showed:
///   the window's place and its popup's (the popup is not drawn at an alpha of 0 in place);
/// - the card shows, inside its edges, the pixels the window drew in place (its own layer,
///   K4');
/// - once the mode ends, the output is as it was.
///
/// The mutation "in-place alpha ignored" (fx samples every window's visual at an alpha in
/// place of 1) draws the window and its popup in place under the lift: red at the second
/// frame's wallpaper comparison (its scene is then the first one's, so that frame is skipped and
/// the host still shows the first). The second frame is damage-tracked, as on a real output: the
/// mutation "damage blind" (Smithay's damage tracker damages neither what changed nor what left
/// the frame) leaves the window in place on the reused buffer, red there too.
#[test]
fn a_lifted_window_leaves_the_wallpaper_and_its_card_shows_it() {
    for wire in [120, 180] {
        let scale = Scale120::from_wire(wire).expect("a scale");
        let mut gpu = desk(
            &format!("a_lifted_window_leaves_the_wallpaper_and_its_card_shows_it_{wire}"),
            scale,
        );
        let mut client = gpu.fixture().connect().expect("a client");
        wallpaper(&mut gpu, &mut client);
        assert!(gpu.present(), "{wire}: the wallpaper");
        let bare = gpu.read_output();
        let (w, h) = (bare.width - 1, bare.height - 1);
        for (x, y) in [(0, 0), (w, 0), (0, h), (w, h)] {
            assert_eq!(
                bare.rgba(x, y)[..3],
                [255; 3],
                "{wire}: the wallpaper at {x}, {y}"
            );
        }
        let (id, toplevel) = checker(&mut gpu, &mut client);
        grouped(&mut gpu, 1, 1, &[(id, 1)]);
        menu(&mut gpu, &mut client, toplevel);
        assert!(gpu.present(), "{wire}: the desktop");
        let desktop = gpu.read_output();
        let (frame, drawn) = frame_of(&mut gpu, id);
        let popup: Vec<(u32, u32)> = pixels_but(&desktop, drawn, 0)
            .filter(|&(x, y)| desktop.rgba(x, y)[..3] != bare.rgba(x, y)[..3])
            .collect();
        assert!(
            popup.len() > 100,
            "{wire}: the popup drawn past the window: {} px",
            popup.len()
        );

        let k = scale.as_f64();
        let shift = ((CARD_SHIFT.0 * k) as i32, (CARD_SHIFT.1 * k) as i32);
        let item = item_rect(&gpu, frame);
        let card = rect(
            item.left() + f64::from(shift.0),
            item.top() + f64::from(shift.1),
            item.width(),
            item.height(),
        );
        open(&mut gpu, lifting(unit_onto(card), unit_onto(item)));
        let t = MonotonicClock.now();
        let first = gpu.present_prepared_at(after(t, 20));
        let [Some(_)] = &pictures(&first)[..] else {
            panic!("{wire}: its card's picture drawn in the first frame");
        };
        let alpha = gpu.fixture().state().fx.in_place_alpha(id);
        assert_eq!(alpha, 1.0, "{wire}: whole at first");
        let shown = gpu.read_output();
        let (count, at) = differing(&shown, &desktop, drawn, 1);
        assert_eq!(
            count, 0,
            "{wire}: the first frame shows the window in place: {at:?}"
        );
        let (count, at) = differing_at(&shown, &desktop, popup.iter().copied());
        assert_eq!(count, 0, "{wire}: and its popup: {at:?}");

        let second = gpu.prepared_scene_at(after(t, 40));
        let committed = gpu.present_scene(&second);
        drop(second);
        assert_eq!(
            gpu.fixture().state().fx.in_place_alpha(id),
            0.0,
            "{wire}: lifted"
        );
        let lifted = if committed { gpu.read_output() } else { shown };
        let path = (gpu.env().artifact_dir()).join(format!("lifted-{wire}.ppm"));
        koke_render::reference::write_ppm(&path, &lifted)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let on_card = shifted(drawn, shift);
        let (count, at) = differing(&lifted, &bare, drawn, 1);
        assert_eq!(
            count,
            0,
            "{wire}: the window's place shows the wallpaper, at {count} of {} px not: {at:?}",
            drawn.width() * drawn.height()
        );
        let (count, at) = differing_at(&lifted, &bare, popup.iter().copied());
        assert_eq!(
            count,
            0,
            "{wire}: the popup's place shows the wallpaper, at {count} of {} px not: {at:?}",
            popup.len()
        );
        let (count, at) = differing_at(&lifted, &bare, pixels_but(&lifted, on_card, 2));
        assert_eq!(
            count, 0,
            "{wire}: the wallpaper everywhere but on the card: {at:?}"
        );
        let mut differ = Vec::new();
        for y in (drawn.top() + 1)..(drawn.bottom() - 1) {
            for x in (drawn.left() + 1)..(drawn.right() - 1) {
                let (x, y) = (x as u32, y as u32);
                let (sx, sy) = (x + shift.0 as u32, y + shift.1 as u32);
                let (a, b) = (lifted.rgba(sx, sy), desktop.rgba(x, y));
                if a.iter().zip(&b).take(3).any(|(p, q)| p.abs_diff(*q) > 1) {
                    differ.push((sx, sy, a, b));
                }
            }
        }
        assert!(
            differ.is_empty(),
            "{wire}: the card shows the window inside its edges; it differs at {} px \
             (x, y, card, in place): {:?}",
            differ.len(),
            &differ[..differ.len().min(6)]
        );

        close(&mut gpu);
        assert!(gpu.present_at(after(t, 60)), "{wire}: a frame");
        let back = gpu.read_output();
        let (count, at) = differing_at(&back, &desktop, every_pixel(&back));
        assert_eq!(count, 0, "{wire}: as it was once the mode ends: {at:?}");
        drop(client);
        gpu.fixture().settle(&mut []).expect("settled");
        gpu.settle();
        gpu.finish();
    }
}

/// T-K6.8 (judgment-log 142.8; D3 of 142.1, J-10715): a window whose card the pool refuses a
/// picture stays in place. With the offscreen pool's budget at 0, a lifting mode's card gets
/// no picture (neither its window's layer nor a thumbnail): for three frames the window stays
/// whole in place (fx names no alpha for it) and the output shows the desktop as it was, its
/// card nothing. The three are drawn in full: their scene is the desktop's, which the damage
/// tracker would skip, so no hole would be read back. With the budget back, the card gets its
/// picture within a few frames, in a frame that still shows the window in place, and the next
/// frame lifts it: its place shows the wallpaper.
///
/// The mutation "every card pictured" (the frame's pictures not read: the gate lets every
/// carded window go) hides the window at the second frame with no card to show it: red at
/// that frame's read-back.
#[test]
fn a_window_whose_card_the_pool_refuses_a_picture_stays_in_place() {
    let mut gpu = desk(
        "a_window_whose_card_the_pool_refuses_a_picture_stays_in_place",
        Scale120::ONE,
    );
    let mut client = gpu.fixture().connect().expect("a client");
    wallpaper(&mut gpu, &mut client);
    assert!(gpu.present(), "the wallpaper");
    let bare = gpu.read_output();
    let (id, _) = checker(&mut gpu, &mut client);
    grouped(&mut gpu, 1, 1, &[(id, 1)]);
    assert!(gpu.present(), "the desktop");
    let desktop = gpu.read_output();
    let (frame, drawn) = frame_of(&mut gpu, id);
    let item = item_rect(&gpu, frame);
    let card = rect(
        item.left() + CARD_SHIFT.0,
        item.top() + CARD_SHIFT.1,
        item.width(),
        item.height(),
    );
    let renderer = gpu.renderer();
    renderer.borrow_mut().set_offscreen_budget(0);
    open(&mut gpu, lifting(unit_onto(card), unit_onto(item)));
    let t = MonotonicClock.now();
    let alpha = |gpu: &mut GpuFixture| gpu.fixture().state().fx.in_place_alpha(id);
    let mut ms = 0;
    for n in 1..=3 {
        ms += 20;
        let scene = gpu.prepared_scene_at(after(t, ms));
        assert!(
            gpu.present_scene_in_full(&scene),
            "frame {n}: drawn in full"
        );
        assert!(
            matches!(&pictures(&scene)[..], [None]),
            "frame {n}: the pool refuses its card's picture"
        );
        let image = gpu.read_output();
        let (count, at) = differing_at(&image, &desktop, every_pixel(&image));
        assert_eq!(
            count, 0,
            "frame {n}: the desktop as it was, no hole: {at:?}"
        );
        assert_eq!(alpha(&mut gpu), 1.0, "frame {n}: whole in place");
    }

    renderer
        .borrow_mut()
        .set_offscreen_budget(koke_render::Renderer::OFFSCREEN_BUDGET);
    drop(renderer);
    let pictured = loop {
        ms += 20;
        let scene = gpu.prepared_scene_at(after(t, ms));
        gpu.present_scene(&scene);
        assert_eq!(
            alpha(&mut gpu),
            1.0,
            "at {ms} ms: whole until its card had a picture"
        );
        if matches!(&pictures(&scene)[..], [Some(_)]) {
            break ms;
        }
        assert!(
            ms < 60 + 6 * 20,
            "its card gets a picture once the pool has room"
        );
    };
    gpu.present_prepared_at(after(t, pictured + 20));
    assert_eq!(alpha(&mut gpu), 0.0, "lifted once its card has a picture");
    let lifted = gpu.read_output();
    let (count, at) = differing(&lifted, &bare, drawn, 1);
    assert_eq!(count, 0, "its place shows the wallpaper: {at:?}");

    close(&mut gpu);
    assert!(gpu.present_at(after(t, pictured + 40)), "a frame");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}
