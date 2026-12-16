// SPDX-License-Identifier: GPL-3.0-or-later
//! The snapshot draws (M4 N4; ADR-003's M4 addendum, 2 and 4; ADR-014's M4 addendum, 4):
//! queued on the renderer like the layer draws, and recorded by whichever submission comes
//! next, before its uploads, so that a snapshot keeps what a persistent shm texture showed
//! before the commit that the same submission uploads into it. A snapshot reads the
//! clients' textures only: an offscreen image, drawn after the uploads, is refused.

use std::time::Duration;

use koke_gpu::testing::GpuTestEnv;
use koke_gpu::{ContractError, GpuError};
use koke_render::ops::{DrawOp, Premultiplied};
use koke_render::reference::Image8;
use koke_render::{FrameTimes, OffscreenKind, RenderError, Renderer, ShmFormat, Texture};

use super::support::{
    PLUS_MINUS_1, buffer_size, check_within, frame_size, full, one_to_one, sdr, target_image, wait,
};
use super::{argb_gradient, import_target, one_to_one_reference};

/// The size of the window the snapshot copies: smaller than its size class (64x64).
const W: i32 = 24;
const H: i32 = 20;

/// Uploads `image` as an shm texture: its upload waits for the next submission.
fn upload(renderer: &mut Renderer, image: &Image8) -> Texture {
    renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            buffer_size(image.width as i32, image.height as i32),
            image.stride,
            &image.bytes,
        )
        .expect("a texture")
}

/// Writes `tex` (`w`x`h`) 1:1 with its top-left corner at `x`.
fn write_at(tex: &Texture, x: i32, w: i32, h: i32) -> DrawOp<Texture> {
    let dst = super::support::rect(x, 0, x + w, h);
    DrawOp::Texture {
        tex: tex.clone(),
        draw: one_to_one(w, h, dst),
        damage: vec![dst],
        blend: false,
    }
}

/// Which pass copies the window's old contents.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Copy {
    /// A snapshot draw: before the uploads.
    Snapshot,
    /// A layer draw: after the uploads (the red side).
    Layer,
}

/// Uploads A into a persistent shm texture and submits it; queues the copy of the texture
/// (by `copy`'s pass), then stages B into the same texture; one frame shows the texture
/// (left, B) and the copy (right). Returns the right half, and the frame's times.
fn copy_then_update(copy: Copy) -> (Image8, Image8, FrameTimes) {
    let env = GpuTestEnv::new("a_snapshot_draw_is_recorded_before_the_uploads");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let a = argb_gradient(W as u32, H as u32, 7);
    let b = argb_gradient(W as u32, H as u32, 23);
    let shm = upload(&mut renderer, &a);
    assert!(!shm.has_contents(), "its first upload is not submitted yet");
    wait(
        &renderer
            .flush_uploads()
            .expect("the flush")
            .expect("the upload"),
    );
    assert!(shm.has_contents(), "its first upload was submitted");
    let kind = match copy {
        Copy::Snapshot => OffscreenKind::Snapshot,
        Copy::Layer => OffscreenKind::Layer,
    };
    let image = renderer
        .lease_offscreen(kind, buffer_size(W, H))
        .expect("an image");
    let ops = vec![write_at(&shm, 0, W, H)];
    let draw = match copy {
        Copy::Snapshot => renderer.draw_snapshot(&image, ops),
        Copy::Layer => renderer.draw_layer(&image, ops),
    }
    .expect("queued");
    assert!(renderer.is_draw_pending(draw));
    assert_eq!(renderer.pending_draw(&image), Some(draw));
    renderer
        .update_texture(
            &shm,
            &[koke_geom::Rect::from_size(buffer_size(W, H))],
            b.stride,
            &b.bytes,
        )
        .expect("B staged into the same texture");

    let buffer = env.buffers().allocate(
        2 * W as u32,
        H as u32,
        koke_gpu::Fourcc::ARGB8888,
        koke_gpu::Modifier::LINEAR,
        koke_gpu::testing::GbmUsage::Rendering,
    );
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer
        .create_scene(frame_size(2 * W, H))
        .expect("a scene");
    let mut backdrops = koke_render::Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.record(write_at(&shm, 0, W, H));
    frame.record(write_at(&image, W, W, H));
    let fence = frame
        .finish(koke_render::EncodeDamage::Full, &sdr())
        .expect("a frame");
    wait(&fence);
    assert!(!renderer.is_draw_pending(draw), "the frame recorded it");
    let shown = target_image(&second, &buffer);
    let half = |left: bool| {
        Image8::from_fn(W as u32, H as u32, shown.format, |x, y| {
            shown.rgba(if left { x } else { x + W as u32 }, y)
        })
    };
    check_within(
        &env,
        &format!("{copy:?}: the texture shows B"),
        &one_to_one_reference(&b, false),
        &half(true),
        PLUS_MINUS_1,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let times = renderer.frame_times(fence.point());
    let right = half(false);
    drop((scene, target, buffer, shm, image, renderer, second));
    env.finish();
    (right, one_to_one_reference(&a, false), times)
}

/// A snapshot draw is recorded before the uploads of the submission that records it: it
/// copies A though the same frame uploads B into the texture it copies, and the frame times
/// its pass apart. The same copy drawn as a layer, after the uploads, shows B (the red
/// side).
#[test]
fn a_snapshot_draw_is_recorded_before_the_uploads_of_its_submission() {
    let (copied, a, times) = copy_then_update(Copy::Snapshot);
    let env = GpuTestEnv::new("a_snapshot_draw_is_recorded_before_the_uploads_check");
    check_within(&env, "the snapshot keeps A", &a, &copied, PLUS_MINUS_1)
        .unwrap_or_else(|e| panic!("{e}"));
    if let FrameTimes::Measured(times) = times {
        assert!(
            times.snapshot.is_some_and(|t| t > Duration::ZERO),
            "{times:?}"
        );
        assert!(times.layer.is_none(), "{times:?}");
    }
    let (layered, _, _) = copy_then_update(Copy::Layer);
    assert!(
        check_within(&env, "a layer keeps A", &a, &layered, PLUS_MINUS_1).is_err(),
        "red: a layer draw, after the uploads, copies B"
    );
    env.finish();
}

/// A snapshot copies the clients' textures only: a draw that samples an offscreen image (a
/// layer, drawn after the uploads) is refused, and so is a target that is no offscreen
/// image. A cancelled snapshot draw is recorded by no submission.
#[test]
fn a_snapshot_draw_of_an_offscreen_image_is_refused() {
    let env = GpuTestEnv::new("a_snapshot_draw_of_an_offscreen_image_is_refused");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
        .expect("a layer");
    let snapshot = renderer
        .lease_offscreen(OffscreenKind::Snapshot, buffer_size(W, H))
        .expect("a snapshot");
    let shm = upload(&mut renderer, &argb_gradient(W as u32, H as u32, 3));
    let refused = |r: Result<_, RenderError>| match r {
        Err(RenderError::Gpu(GpuError::Contract(e))) => e,
        other => panic!("{other:?}"),
    };
    assert!(matches!(
        renderer.draw_snapshot(&snapshot, vec![write_at(&layer, 0, W, H)]),
        Err(RenderError::SnapshotOfOffscreen)
    ));
    assert!(matches!(
        refused(renderer.draw_snapshot(&shm, vec![write_at(&shm, 0, W, H)])),
        ContractError::MissingUsage { .. }
    ));
    let solid = DrawOp::Solid {
        dst: full(W, H),
        damage: vec![full(W, H)],
        color: Premultiplied([0.0, 1.0, 0.0, 1.0]),
    };
    let draw = renderer
        .draw_snapshot(&snapshot, vec![solid])
        .expect("queued");
    assert!(renderer.is_draw_pending(draw));
    assert!(renderer.cancel_draw(draw));
    assert!(!renderer.is_draw_pending(draw));
    assert_eq!(renderer.pending_draw(&snapshot), None);
    wait(
        &renderer
            .flush_uploads()
            .expect("the flush")
            .expect("the upload"),
    );
    assert!(
        renderer.flush_uploads().expect("the flush").is_none(),
        "nothing is left to submit"
    );
    drop((shm, layer, snapshot, renderer));
    env.finish();
}

/// A snapshot draw that a submission cannot record (here it samples a texture of another
/// device) is dropped with its error and told once (`take_dropped_draws`): its image holds no
/// contents, and the next submission records the rest without it (J-1037).
#[test]
fn a_snapshot_draw_that_cannot_be_recorded_is_dropped_and_told() {
    let env = GpuTestEnv::new("a_snapshot_draw_that_cannot_be_recorded_is_dropped_and_told");
    let census = koke_resource::census::Census::default();
    let other_device = own_device(&env, &census);
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut other = Renderer::new(&other_device).expect("another device's renderer");
    let foreign = upload(&mut other, &argb_gradient(W as u32, H as u32, 9));
    wait(
        &other
            .flush_uploads()
            .expect("the flush")
            .expect("the upload"),
    );
    assert!(foreign.has_contents(), "kept by the snapshot's ops");
    let snapshot = renderer
        .lease_offscreen(OffscreenKind::Snapshot, buffer_size(W, H))
        .expect("a snapshot");
    let draw = renderer
        .draw_snapshot(&snapshot, vec![write_at(&foreign, 0, W, H)])
        .expect("queued");
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
        .expect("a layer");
    let solid = DrawOp::Solid {
        dst: full(W, H),
        damage: vec![full(W, H)],
        color: Premultiplied([0.0, 1.0, 0.0, 1.0]),
    };
    let on_layer = renderer.draw_layer(&layer, vec![solid]).expect("queued");

    let failed = renderer.flush_uploads();
    assert!(
        matches!(
            failed,
            Err(RenderError::Gpu(
                GpuError::Contract(ContractError::WrongDevice) | GpuError::StaleDevice
            ))
        ),
        "{failed:?}"
    );
    assert!(!renderer.is_draw_pending(draw));
    assert_eq!(renderer.pending_draw(&snapshot), None);
    assert_eq!(renderer.take_dropped_draws(), [draw]);
    assert!(renderer.take_dropped_draws().is_empty(), "told once");
    assert!(!snapshot.has_contents(), "no submission drew it");
    assert!(
        renderer.is_draw_pending(on_layer),
        "the layer waits for the next"
    );
    wait(
        &renderer
            .flush_uploads()
            .expect("the flush")
            .expect("the layer"),
    );
    assert!(!renderer.is_draw_pending(on_layer));
    assert!(layer.has_contents());
    assert!(!snapshot.has_contents());
    drop((foreign, other, snapshot, layer, renderer));
    drop(other_device);
    env.finish();
}

/// A device of its own on the test device's node (no GPU slot of its own: its work is this
/// test's), counted in `census`, whose validation messages go to the test device's
/// diagnostics (so `GpuTestEnv::finish` checks them).
fn own_device(env: &GpuTestEnv, census: &koke_resource::census::Census) -> koke_gpu::GpuDevice {
    koke_gpu::GpuDevice::open_with_diagnostics(
        koke_gpu::DeviceOptions {
            node: env.device().info().render_node,
            census: census.clone(),
            validation: koke_gpu::Validation::CoreAndSync,
            max_in_flight: std::num::NonZeroU32::new(4).expect("4"),
            epoch: koke_gpu::DeviceEpoch::FIRST,
            timeline_from: koke_resource::retire::GpuPoint::ZERO,
        },
        std::sync::Arc::clone(&env.device().diagnostics()),
    )
    .expect("a device of the test's own")
}

/// Snapshot and layer draws have distinct ids: cancelling one never cancels the other.
#[test]
fn snapshot_and_layer_draws_are_told_apart() {
    let env = GpuTestEnv::new("snapshot_and_layer_draws_are_told_apart");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
        .expect("a layer");
    let snapshot = renderer
        .lease_offscreen(OffscreenKind::Snapshot, buffer_size(W, H))
        .expect("a snapshot");
    let solid = || DrawOp::Solid {
        dst: full(W, H),
        damage: vec![full(W, H)],
        color: Premultiplied([0.0, 0.0, 1.0, 1.0]),
    };
    let on_layer = renderer.draw_layer(&layer, vec![solid()]).expect("queued");
    let on_snapshot = renderer
        .draw_snapshot(&snapshot, vec![solid()])
        .expect("queued");
    assert_ne!(on_layer, on_snapshot);
    assert!(renderer.cancel_draw(on_snapshot));
    assert!(renderer.is_draw_pending(on_layer), "the layer's draw stays");
    let fence = renderer
        .flush_uploads()
        .expect("the flush")
        .expect("the layer");
    wait(&fence);
    if let FrameTimes::Measured(times) = renderer.frame_times(fence.point()) {
        assert!(times.snapshot.is_none(), "{times:?}");
    }
    drop((layer, snapshot, renderer));
    env.finish();
}

/// The GPU time of one ghost's snapshot (m4-plan 6.3: the Snapshot budget, 0.6 ms a frame,
/// and the ghost's own, 0.6 ms) in the worst case, a window as large as DP-2's 4K mode: the
/// snapshot pass of ten submissions, each copying the whole window into its FP16 image, by
/// the pass timestamps (`PassTimes::snapshot`). The median must stay within the budget
/// monitor's trip point (twice the budget); the times are printed for ADR-027's record.
#[test]
fn a_full_screen_snapshot_fits_its_gpu_time_budget() {
    let env = GpuTestEnv::new("a_full_screen_snapshot_fits_its_gpu_time_budget");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let (w, h) = (3840, 2160);
    let window = upload(&mut renderer, &argb_gradient(w as u32, h as u32, 11));
    wait(
        &renderer
            .flush_uploads()
            .expect("the flush")
            .expect("the upload"),
    );
    let mut times = Vec::new();
    for _ in 0..10 {
        let snapshot = renderer
            .lease_offscreen(OffscreenKind::Snapshot, buffer_size(w, h))
            .expect("a snapshot");
        renderer
            .draw_snapshot(&snapshot, vec![write_at(&window, 0, w, h)])
            .expect("queued");
        let fence = renderer
            .flush_uploads()
            .expect("the flush")
            .expect("the snapshot");
        wait(&fence);
        match renderer.frame_times(fence.point()) {
            FrameTimes::Measured(t) => times.push(t.snapshot.expect("a snapshot pass")),
            other => {
                eprintln!("no pass times on this device: {other:?}");
                break;
            }
        }
        renderer.return_offscreen(snapshot);
    }
    if !times.is_empty() {
        times.sort();
        let (median, max) = (times[times.len() / 2], times[times.len() - 1]);
        eprintln!(
            "4K snapshot pass: median {median:?}, max {max:?} over {} runs",
            times.len()
        );
        assert!(
            median < Duration::from_micros(1200),
            "past twice the Snapshot budget: {times:?}"
        );
    }
    drop((window, renderer));
    env.finish();
}
