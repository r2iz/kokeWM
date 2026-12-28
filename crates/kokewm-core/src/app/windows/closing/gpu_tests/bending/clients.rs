// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 of the blur a client asked for behind its window (ADR-040) once the window closes bent or
//! turned: its ghost keeps it whatever the window's last frame drew in its place, and the masks
//! of the ghosts draw no more of the clients' regions in one frame than the frame may.

use super::*;
use crate::app::windows::closing::testing::close_turned;
use crate::elements::ghost::{GhostGlass, GhostMask};
use crate::elements::ui::aero::LyingImage;
use crate::fx::VisualState;
use crate::vk_smithay::renderer::snapshots::Snapshot;

const TURN: f32 = 0.3;
/// How far the glasses blur: the frame's and its client's fit in what a frame of [`DESK`] may
/// blur.
const BLUR: f32 = 8.0;

/// How the last frame of a window drew it, before it closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Last {
    AtRest,
    /// Four fifths as large, as in the middle of a transition.
    Smaller,
}

/// How its close draws its ghost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Closes {
    Turned,
    /// On the mesh of a squeeze that hardly began.
    Bent,
}

/// The largest difference of a channel across [`EDGE`] on row `y`.
fn contrast(image: &Image8, y: f64) -> u8 {
    let y = y as u32;
    let (a, b) = (
        image.rgba(EDGE as u32 - 2, y),
        image.rgba(EDGE as u32 + 1, y),
    );
    (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0)
}

/// While a window is moved or scaled, its frame's glass is drawn over the client it leaves out
/// too, in place of the client's own blur. Its ghost, whose frame leaves the client out again,
/// blurs behind it as its client asked, and only then.
#[test]
fn a_window_closed_as_it_is_scaled_keeps_the_blur_its_client_asked_for_on_the_gpu() {
    for last in [Last::AtRest, Last::Smaller] {
        for closes in [Closes::Turned, Closes::Bent] {
            for asked in [true, false] {
                keeps_its_clients_blur(last, closes, asked);
            }
        }
    }
}

fn keeps_its_clients_blur(last: Last, closes: Closes, asked: bool) {
    let what = format!("closing-client-blur-{last:?}-{closes:?}-{asked}");
    let mut gpu = desk(&what, Scale120::ONE);
    let state = gpu.fixture().state_mut();
    let mut config = state.config().clone();
    config.effects.client_blur.radius = f64::from(BLUR);
    state.use_config(config);
    let mut client = gpu.fixture().connect().expect("a client");
    let behind = map_behind(&mut gpu, &mut client);
    let size = (WINDOW.0 as u32, WINDOW.1 as u32);
    let around = tinted_glass_decoration(size, BLUR, Color(0), Some(false), None);
    let (toplevel, id) = map_decorated(&mut gpu, &mut client, around, AT);
    let whole = (0, 0, WINDOW.0, WINDOW.1);
    client
        .fill(toplevel, [0x40; 4], [0, 0, WINDOW.0, WINDOW.1])
        .expect("translucent");
    if asked {
        client
            .set_blur_region(toplevel, Some(&[whole]))
            .expect("asked");
        client.commit(toplevel).expect("a commit");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let state = gpu.fixture().state_mut();
    match closes {
        Closes::Turned => close_turned(state, TURN),
        Closes::Bent => close_bent(state, Some(0.02)),
    }
    let rest = state.windows().rect(id).expect("a frame");
    let middle = rest.top() + rest.height() / 2.0;
    let scene = gpu.prepared_scene_with(MonotonicClock.now(), |scene| {
        let mut windows = scene.windows.iter_mut();
        let window = windows.find(|w| w.decoration.as_ref().is_some_and(|d| d.ui.window == id));
        if last == Last::Smaller {
            let (w, h) = (rest.width(), rest.height());
            let drawn = Rect::from_edges(
                rest.left() + w * 0.1,
                rest.top() + h * 0.1,
                rest.right() - w * 0.1,
                rest.bottom() - h * 0.1,
            );
            window.expect("the window").visual = Some(VisualState {
                drawn: drawn.expect("a frame"),
                ..VisualState::identity(rest)
            });
        }
    });
    let live = contrast(&shown(&mut gpu, &scene), middle);

    let start = close(&mut gpu, &mut client, toplevel);
    let scene = scene_of(&mut gpu, after(start, 40), None);
    assert_eq!(scene.ghosts.len(), 1, "{what}: its ghost");
    let image = shown(&mut gpu, &scene);
    let sharp = contrast(&image, 2.0);
    assert!(sharp > 0x80, "{what}: the premise: {sharp:#x}");
    let blurred = |inside: u8| inside < sharp / 2;
    assert_eq!(
        blurred(live),
        asked || last == Last::Smaller,
        "{what}: behind the window: {live:#x} of {sharp:#x}"
    );
    let inside = contrast(&image, middle);
    assert_eq!(
        blurred(inside),
        asked,
        "{what}: behind the ghost: {inside:#x} of {sharp:#x}"
    );
    finish(gpu, client, &[toplevel, behind[1], behind[0]]);
}

/// How many rectangles the mask of `glass` draws in an image of `size`.
fn drawn_in_its_mask(
    glass: &GhostGlass,
    size: smithay::utils::Size<i32, smithay::utils::Buffer>,
) -> usize {
    let at = Size::new(f64::from(size.w), f64::from(size.h)).expect("a size");
    let image = LyingImage {
        texture: (),
        size: (size.w as u32, size.h as u32),
        at: Rect::from_size(at),
        identity: 0,
    };
    glass.coverage_showing(&image).len()
}

/// The masks the ghosts have: how many rectangles each draws of what its client asked for.
fn masks(gpu: &mut GpuFixture) -> Vec<usize> {
    let images = gpu.fixture().state().fx().ghost_images();
    images
        .flat_map(|image| {
            let of = |mask: &GhostMask<Snapshot>| {
                let glass = image.glasses.iter().find(|glass| mask.is_of(glass));
                drawn_in_its_mask(glass.expect("its glass"), image.snapshot.content())
            };
            let drawn = image.masks.iter().filter(|mask| mask.image.is_some());
            drawn.map(of).collect::<Vec<_>>()
        })
        .collect()
}

/// Five windows whose clients ask for 512 px of a checkerboard each, half of each off the output,
/// close bent at once: the masks of their ghosts, which hold the regions whole, draw in the frame
/// that starts them what it may draw beside the windows that stay, and the other ghosts go
/// without a blur to their end.
#[test]
fn ghosts_masks_draw_no_more_rectangles_than_a_frame_may_on_the_gpu() {
    const FRAME_RECTS: usize = 2048;
    let rows = (0..32).flat_map(|y| (0..32).map(move |x| (x, y)));
    let checkered: Vec<_> = rows
        .filter(|(x, y)| (x + y) % 2 == 0)
        .map(|(x, y)| (x, y, 1, 1))
        .collect();
    for stays in [false, true] {
        let what = format!("closing-masks-{stays}");
        let mut gpu = desk(&what, Scale120::ONE);
        let mut client = gpu.fixture().connect().expect("a client");
        let mut asking = |gpu: &mut GpuFixture, at| {
            let window = map_decorated(gpu, &mut client, borderless(), at);
            client
                .set_blur_region(window.0, Some(&checkered))
                .expect("asked");
            client.commit(window.0).expect("a commit");
            gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
            window
        };
        // The client lies 28 px below the frame's top.
        let half_off = f64::from(DESK.1) - 16.0 - 28.0;
        let mut open: Vec<_> = (0..5)
            .map(|at| asking(&mut gpu, (45.0 * f64::from(at), half_off)))
            .collect();
        open.extend(stays.then(|| asking(&mut gpu, (10.0, 10.0))));
        let state = gpu.fixture().state_mut();
        for &(_, id) in &open {
            publish(state, id, borderless());
        }
        close_bent(state, Some(0.02));
        let scene = scene_of(&mut gpu, MonotonicClock.now(), None);
        shown(&mut gpu, &scene);

        let mut start = MonotonicClock.now();
        for &(toplevel, _) in &open[..5] {
            start = close(&mut gpu, &mut client, toplevel);
        }
        let live = if stays { 512 } else { 0 };
        let most = (FRAME_RECTS - live) / 512;
        for at in [40, 60] {
            let scene = scene_of(&mut gpu, after(start, at), None);
            assert_eq!(scene.ghosts.len(), 5, "{what}: the ghosts");
            assert_eq!(masks(&mut gpu), vec![512; most], "{what} after {at} ms");
            shown(&mut gpu, &scene);
        }
        let open: Vec<_> = open.iter().map(|(toplevel, _)| *toplevel).collect();
        finish(gpu, client, &open);
    }
}
