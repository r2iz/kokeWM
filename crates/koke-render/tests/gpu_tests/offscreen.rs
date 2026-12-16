// SPDX-License-Identifier: GPL-3.0-or-later
//! The offscreen images of the renderer's generation (M4 G5; ADR-003's and ADR-005's M4
//! addenda): layer draws queued on the renderer and recorded by whichever submission comes
//! next, after its uploads; the pool that hands the images out by size class, counts them by
//! who holds them, and reuses one only once its last use has completed.

use std::time::Duration;

use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice};
use koke_gpu::{ContractError, Fourcc, GpuDevice, GpuError, MemoryCategory, Modifier};
use koke_render::ops::{DrawOp, Premultiplied};
use koke_render::reference::Image8;
use koke_render::{
    Backdrops, EncodeDamage, EncodeDest, EncodeTarget, FrameRecorder, FrameTimes, OffscreenKind,
    OffscreenStats, RenderError, Renderer, ShmFormat, Texture,
};
use koke_resource::pool::TrimReason;
use koke_time::MonoTime;

use super::support::{
    PLUS_MINUS_1, buffer_size, check_within, frame_size, full, one_to_one, sdr, target_image, wait,
};
use super::{argb_gradient, import_target, one_to_one_reference};

/// The size of the layers' contents: smaller than their size class (64x64).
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

/// Writes `tex` (`w`x`h`) 1:1 at the origin.
fn write(tex: &Texture, w: i32, h: i32) -> DrawOp<Texture> {
    DrawOp::Texture {
        tex: tex.clone(),
        draw: one_to_one(w, h, full(w, h)),
        damage: vec![full(w, h)],
        blend: false,
    }
}

/// Shows `w`x`h` of `layer` 1:1 over red (written, not blended) on a LINEAR ARGB8888 target,
/// in a frame of its own; returns what the target shows and the frame's point.
fn show(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    layer: &Texture,
    (w, h): (i32, i32),
) -> (Image8, koke_resource::retire::GpuPoint) {
    let buffer = env.buffers().allocate(
        w.unsigned_abs(),
        h.unsigned_abs(),
        Fourcc::ARGB8888,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = import_target(renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(w, h)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.record(DrawOp::Clear {
        color: Premultiplied([1.0, 0.0, 0.0, 1.0]),
        at: vec![full(w, h)],
    });
    frame.record(write(layer, w, h));
    let fence = frame.finish(EncodeDamage::Full, &sdr()).expect("a frame");
    wait(&fence);
    (target_image(second, &buffer), fence.point())
}

/// `image` in the top left corner of a transparent `w`x`h` image.
fn padded(image: &Image8, w: u32, h: u32) -> Image8 {
    Image8::from_fn(w, h, image.format, |x, y| {
        if x < image.width && y < image.height {
            image.rgba(x, y)
        } else {
            [0; 4]
        }
    })
}

/// (count, bytes) of the device's images in `category`.
fn images(device: &GpuDevice, category: MemoryCategory) -> (u64, u64) {
    device
        .memory_report()
        .by_category
        .into_iter()
        .find(|(c, _, _)| *c == category)
        .map(|(_, count, bytes)| (count, bytes))
        .expect("the category is reported")
}

/// The counts of layer, snapshot, returning and idle pool images, after the device let go
/// of what its completed submissions no longer use.
fn pool_counts(device: &GpuDevice) -> [u64; 4] {
    device.maintain().expect("the device's maintenance");
    [
        MemoryCategory::Layer,
        MemoryCategory::Snapshot,
        MemoryCategory::PoolReturning,
        MemoryCategory::PoolIdle,
    ]
    .map(|c| images(device, c).0)
}

#[derive(Copy, Clone, Debug)]
enum Next {
    /// `Renderer::flush_uploads`, as when no frame follows.
    Flush,
    /// A capture-only submission (`Renderer::encode_scene`).
    Capture,
    /// The frame that samples the layer.
    Frame,
}

/// A layer draw queued on the renderer is recorded by whichever submission comes next (the
/// flush of the uploads, a capture-only encode, or the very frame that samples it), after
/// that submission's uploads: an shm texture uploaded in the same submission shows in the
/// layer. The whole layer is cleared first, so the rest of its size class is transparent.
/// The flush times the layer's pass apart from the uploads.
#[test]
fn a_layer_draw_is_recorded_by_whichever_submission_comes_next() {
    let env = GpuTestEnv::new("a_layer_draw_is_recorded_by_whichever_submission_comes_next");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    for (seed, next) in [(3, Next::Flush), (11, Next::Capture), (29, Next::Frame)] {
        let contents = argb_gradient(W as u32, H as u32, seed);
        let shm = upload(&mut renderer, &contents);
        let layer = renderer
            .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
            .expect("a layer");
        assert!(layer.is_offscreen());
        assert_eq!(layer.size(), buffer_size(64, 64), "its size class");
        let draw = renderer
            .draw_layer(&layer, vec![write(&shm, W, H)])
            .expect("queued");
        assert!(renderer.is_draw_pending(draw));
        assert_eq!(renderer.pending_draw(&layer), Some(draw));
        match next {
            Next::Flush => {
                let fence = renderer
                    .flush_uploads()
                    .expect("the flush")
                    .expect("something to submit");
                wait(&fence);
                if let FrameTimes::Measured(times) = renderer.frame_times(fence.point()) {
                    assert!(times.layer.is_some_and(|t| t > Duration::ZERO), "{times:?}");
                    assert!(times.upload > Duration::ZERO, "{times:?}");
                }
            }
            Next::Capture => {
                let mut scene = renderer.create_scene(frame_size(8, 8)).expect("a scene");
                let image = renderer
                    .create_capture_image(frame_size(8, 8), Fourcc::ARGB8888)
                    .expect("a capture image");
                let capture = EncodeTarget {
                    dest: EncodeDest::Image(&image),
                    damage: EncodeDamage::Full,
                    color: sdr(),
                    cursor: None,
                    readback: None,
                };
                let encoded = renderer
                    .encode_scene(&mut scene, &[capture])
                    .expect("a capture-only submission");
                wait(&encoded.fence);
            }
            Next::Frame => {}
        }
        let (shown, _) = show(&env, &second, &mut renderer, &layer, (64, 64));
        assert!(!renderer.is_draw_pending(draw), "{next:?} recorded it");
        assert_eq!(renderer.pending_draw(&layer), None);
        check_within(
            &env,
            &format!("{next:?}"),
            &one_to_one_reference(&padded(&contents, 64, 64), false),
            &shown,
            PLUS_MINUS_1,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        renderer.return_offscreen(layer);
    }
    drop((renderer, second));
    env.finish();
}

/// A cancelled draw is recorded by no submission; the draws no submission could record are
/// refused when queued: of a texture that is not an offscreen image, and of a layer that
/// samples itself.
#[test]
fn a_cancelled_or_refused_layer_draw_is_recorded_by_no_submission() {
    let env = GpuTestEnv::new("a_cancelled_or_refused_layer_draw_is_recorded_by_no_submission");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
        .expect("a layer");
    let solid = DrawOp::Solid {
        dst: full(W, H),
        damage: vec![full(W, H)],
        color: Premultiplied([0.0, 1.0, 0.0, 1.0]),
    };
    let draw = renderer
        .draw_layer(&layer, vec![solid.clone()])
        .expect("queued");
    assert!(renderer.cancel_draw(draw));
    assert!(!renderer.is_draw_pending(draw));
    assert!(
        renderer.flush_uploads().expect("the flush").is_none(),
        "nothing is left to submit"
    );

    let shm = upload(&mut renderer, &argb_gradient(W as u32, H as u32, 1));
    let refused = |r: Result<_, RenderError>| match r {
        Err(RenderError::Gpu(GpuError::Contract(e))) => e,
        other => panic!("{other:?}"),
    };
    assert!(matches!(
        refused(renderer.draw_layer(&shm, vec![solid])),
        ContractError::MissingUsage { .. }
    ));
    assert!(matches!(
        refused(renderer.draw_layer(&layer, vec![write(&layer, W, H)])),
        ContractError::TargetIsInput
    ));
    assert_eq!(renderer.pending_draw(&layer), None);
    wait(
        &renderer
            .flush_uploads()
            .expect("the flush")
            .expect("the upload"),
    );
    drop((shm, layer, renderer));
    env.finish();
}

/// The pool's images are counted by who holds them (ADR-005's M4 addendum): leased as a
/// layer or a snapshot, returning, idle. An idle image of the size class is reused instead
/// of a new one; an image idle for two seconds is let go, and `trim` lets go of the idle
/// ones at once. At the end, none is left.
#[test]
fn pool_images_are_counted_by_who_holds_them() {
    let env = GpuTestEnv::new("pool_images_are_counted_by_who_holds_them");
    let device = env.device().clone();
    let mut renderer = Renderer::new(&device).expect("a renderer");
    let stats = |returning, idle| OffscreenStats { returning, idle };
    let secs = |s: f64| {
        MonoTime::ORIGIN
            .checked_add(Duration::from_secs_f64(s))
            .expect("a time")
    };

    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(100, 60))
        .expect("a layer");
    assert_eq!(layer.size(), buffer_size(128, 64));
    let snapshot = renderer
        .lease_offscreen(OffscreenKind::Snapshot, buffer_size(30, 30))
        .expect("a snapshot");
    assert_eq!(pool_counts(&device), [1, 1, 0, 0]);
    let (_, bytes) = images(&device, MemoryCategory::Layer);
    assert!(
        bytes >= 128 * 64 * 8,
        "the real size of its memory: {bytes}"
    );

    renderer.return_offscreen(layer);
    assert_eq!(pool_counts(&device), [0, 1, 1, 0]);
    renderer.maintain_offscreen(secs(10.0)).expect("maintain");
    assert_eq!(renderer.offscreen_stats(), stats(0, 1));
    assert_eq!(pool_counts(&device), [0, 1, 0, 1]);

    let again = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(120, 50))
        .expect("a layer of the same class");
    assert_eq!(pool_counts(&device), [1, 1, 0, 0], "the idle image, reused");
    renderer.return_offscreen(again);
    renderer.return_offscreen(snapshot);
    renderer.maintain_offscreen(secs(10.0)).expect("maintain");
    assert_eq!(pool_counts(&device), [0, 0, 0, 2]);
    renderer.maintain_offscreen(secs(11.9)).expect("maintain");
    assert_eq!(pool_counts(&device), [0, 0, 0, 2], "idle for less than 2 s");
    renderer.maintain_offscreen(secs(12.0)).expect("maintain");
    assert_eq!(renderer.offscreen_stats(), stats(0, 0));
    assert_eq!(pool_counts(&device), [0, 0, 0, 0], "let go");

    let trimmed = renderer
        .lease_offscreen(OffscreenKind::Snapshot, buffer_size(8, 8))
        .expect("a snapshot");
    renderer.return_offscreen(trimmed);
    renderer.maintain_offscreen(secs(20.0)).expect("maintain");
    assert_eq!(renderer.offscreen_stats(), stats(0, 1));
    renderer.trim_offscreen(TrimReason::DpmsOff);
    assert_eq!(pool_counts(&device), [0, 0, 0, 0], "trimmed");
    drop((renderer, device));
    env.finish();
}

/// ADR-005's M4 addendum, 7: a layer given back while a running submission still samples
/// it stays returning until that submission completes, and only then is reused for the
/// next layer, whose new contents its next draw writes (synchronization validation
/// watching the reuse).
#[test]
fn a_returned_layer_waits_for_the_submission_that_samples_it() {
    let env = GpuTestEnv::new("a_returned_layer_waits_for_the_submission_that_samples_it");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let first = argb_gradient(W as u32, H as u32, 5);
    let shm = upload(&mut renderer, &first);
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
        .expect("a layer");
    renderer
        .draw_layer(&layer, vec![write(&shm, W, H)])
        .expect("queued");
    wait(
        &renderer
            .flush_uploads()
            .expect("the flush")
            .expect("the layer"),
    );

    // A slow frame samples the layer; the layer is given back while it runs.
    let buffer = env.buffers().allocate(
        64,
        64,
        Fourcc::ARGB8888,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(64, 64)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame
        .delay(20 * FrameRecorder::DELAY_ITERATIONS_PER_MS)
        .expect("a delay");
    frame.record(write(&layer, 64, 64));
    let fence = frame.finish(EncodeDamage::Full, &sdr()).expect("a frame");
    renderer.return_offscreen(layer);
    renderer
        .maintain_offscreen(MonoTime::ORIGIN)
        .expect("maintain");
    assert!(
        env.device().completed().expect("the timeline") < fence.point(),
        "the 20 ms frame still runs"
    );
    assert_eq!(
        renderer.offscreen_stats(),
        OffscreenStats {
            returning: 1,
            idle: 0
        },
        "not idle while the frame samples it"
    );
    wait(&fence);
    renderer
        .maintain_offscreen(MonoTime::ORIGIN)
        .expect("maintain");
    assert_eq!(
        renderer.offscreen_stats(),
        OffscreenStats {
            returning: 0,
            idle: 1
        }
    );

    let reused = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
        .expect("the same image");
    assert_eq!(renderer.offscreen_stats(), OffscreenStats::default());
    let second_contents = argb_gradient(W as u32, H as u32, 41);
    let shm2 = upload(&mut renderer, &second_contents);
    renderer
        .draw_layer(&reused, vec![write(&shm2, W, H)])
        .expect("queued");
    let (shown, _) = show(&env, &second, &mut renderer, &reused, (W, H));
    check_within(
        &env,
        "reused",
        &one_to_one_reference(&second_contents, false),
        &shown,
        PLUS_MINUS_1,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    drop((scene, target, buffer, shm, shm2, reused, renderer, second));
    env.finish();
}
