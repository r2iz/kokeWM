// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 of the blur a client asked for behind its window (ADR-040) once the window closes bent: the
//! masks of the ghosts draw no more of the clients' regions in one frame than the frame may.

use super::*;
use crate::elements::ghost::{GhostGlass, GhostMask};
use crate::elements::ui::aero::LyingImage;
use crate::vk_smithay::renderer::snapshots::Snapshot;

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
