// SPDX-License-Identifier: GPL-3.0-or-later
//! Layers and snapshots in their submissions (M4 G6; ADR-003's M4 addendum, 2 and 4): a
//! snapshot recorded before the uploads of its submission copies what the textures showed
//! until then, and leaves out a texture without contents; two dependent layers (a composite
//! one sampling a raw one) drawn in one submission; an offscreen image encoded into
//! captures from a texel of its own, and past it, transparent there (judgment-log 144.3), and
//! never one that shows nothing drawn (144.7); a thumbnail of a layer with its mip chain (M4
//! E9).

use std::time::Duration;

use koke_geom::{Point, Rect, Transform};
use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice};
use koke_gpu::{ContractError, Fourcc, GpuError, Modifier};
use koke_render::ops::{DrawOp, Filter, Premultiplied, TextureDraw};
use koke_render::reference::Image8;
use koke_render::{
    Backdrops, EncodeDamage, EncodeDest, EncodeTarget, FrameTimes, OffscreenKind, RenderError,
    Renderer, ShmFormat, Texture,
};

use super::import_target;
use super::support::{
    PLUS_MINUS_1, buffer_size, check_within, frame_size, full, one_to_one, sdr, target_image, wait,
};

/// The size of the contents: smaller than the images' size class (64x64).
const W: i32 = 24;
const H: i32 = 20;

/// A premultiplied ARGB8888 image of `w`x`h` whose pixels differ by `seed`.
fn gradient(w: u32, h: u32, seed: u32) -> Image8 {
    super::argb_gradient(w, h, seed)
}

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

/// Writes `tex` (`w`x`h` of it) 1:1 at the origin, replacing what is there.
fn write(tex: &Texture, w: i32, h: i32) -> DrawOp<Texture> {
    DrawOp::Texture {
        tex: tex.clone(),
        draw: one_to_one(w, h, full(w, h)),
        damage: vec![full(w, h)],
        blend: false,
    }
}

/// Opaque green over all of a `w`x`h` image.
fn green(w: i32, h: i32) -> DrawOp<Texture> {
    DrawOp::Solid {
        dst: full(w, h),
        damage: vec![full(w, h)],
        color: Premultiplied([0.0, 1.0, 0.0, 1.0]),
    }
}

/// Shows `w`x`h` of `tex` 1:1 (written) on a LINEAR ARGB8888 target in a frame of its own.
fn show(env: &GpuTestEnv, second: &SecondDevice, renderer: &mut Renderer, tex: &Texture) -> Image8 {
    let buffer = env.buffers().allocate(
        W.unsigned_abs(),
        H.unsigned_abs(),
        Fourcc::ARGB8888,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = import_target(renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.record(write(tex, W, H));
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("a frame"));
    target_image(second, &buffer)
}

/// `image` as an ARGB8888 target shows it: the same bytes.
fn same(env: &GpuTestEnv, name: &str, expected: &Image8, actual: &Image8) -> Result<(), String> {
    check_within(env, name, expected, actual, PLUS_MINUS_1)
}

/// ADR-003's M4 addendum, 4: a snapshot is recorded before the uploads of its submission.
/// A window's shm texture shows A; a snapshot of it is queued, then the client's next
/// commit of the same size stages B into the same texture. The next submission (a flush
/// here, as any) copies A into the snapshot, then uploads B: the snapshot shows A, the
/// texture B, and the submission times the snapshot pass apart.
#[test]
fn a_snapshot_is_drawn_before_the_uploads_of_its_submission() {
    let env = GpuTestEnv::new("a_snapshot_is_drawn_before_the_uploads_of_its_submission");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let (a, b) = (
        gradient(W as u32, H as u32, 7),
        gradient(W as u32, H as u32, 90),
    );
    let window = upload(&mut renderer, &a);
    wait(
        &renderer
            .flush_uploads()
            .expect("the flush")
            .expect("the upload"),
    );
    assert!(window.has_contents());

    let snapshot = renderer
        .lease_offscreen(OffscreenKind::Snapshot, buffer_size(W, H))
        .expect("a snapshot");
    let draw = renderer
        .draw_snapshot(&snapshot, vec![write(&window, W, H)])
        .expect("queued");
    renderer
        .update_texture(
            &window,
            &[Rect::from_size(buffer_size(W, H))],
            a.stride,
            &b.bytes,
        )
        .expect("B staged into the same texture");
    let fence = renderer
        .flush_uploads()
        .expect("the flush")
        .expect("the snapshot and the upload");
    wait(&fence);
    assert!(!renderer.is_draw_pending(draw));
    if let FrameTimes::Measured(times) = renderer.frame_times(fence.point()) {
        assert!(
            times.snapshot.is_some_and(|t| t > Duration::ZERO),
            "{times:?}"
        );
        assert_eq!(times.layer, None, "{times:?}");
    }
    let failures: Vec<String> = [
        same(
            &env,
            "snapshot",
            &a,
            &show(&env, &second, &mut renderer, &snapshot),
        ),
        same(
            &env,
            "window",
            &b,
            &show(&env, &second, &mut renderer, &window),
        ),
    ]
    .into_iter()
    .filter_map(Result::err)
    .collect();
    assert!(failures.is_empty(), "{failures:?}");
    drop((window, snapshot, renderer, second));
    env.finish();
}

/// A snapshot copies only textures with contents: one whose first upload is still pending
/// has no earlier pixels, and the same submission would upload them only after the
/// snapshot. Its operations are left out. A snapshot of an offscreen image is refused.
#[test]
fn a_snapshot_leaves_out_textures_without_contents() {
    let env = GpuTestEnv::new("a_snapshot_leaves_out_textures_without_contents");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let fresh = upload(&mut renderer, &gradient(W as u32, H as u32, 3));
    assert!(!fresh.has_contents(), "its first upload is pending");
    let snapshot = renderer
        .lease_offscreen(OffscreenKind::Snapshot, buffer_size(W, H))
        .expect("a snapshot");
    renderer
        .draw_snapshot(&snapshot, vec![green(W, H), write(&fresh, W, H)])
        .expect("queued");
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
        .expect("a layer");
    let other = renderer
        .lease_offscreen(OffscreenKind::Snapshot, buffer_size(W, H))
        .expect("a snapshot");
    assert!(matches!(
        renderer.draw_snapshot(&other, vec![write(&layer, W, H)]),
        Err(RenderError::SnapshotOfOffscreen)
    ));
    assert_eq!(renderer.pending_draw(&other), None);
    wait(
        &renderer
            .flush_uploads()
            .expect("the flush")
            .expect("the snapshot"),
    );
    assert!(fresh.has_contents(), "uploaded now");
    let all_green = Image8::from_fn(W as u32, H as u32, Fourcc::ARGB8888, |_, _| {
        [0, 255, 0, 255]
    });
    same(
        &env,
        "snapshot",
        &all_green,
        &show(&env, &second, &mut renderer, &snapshot),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    drop((fresh, snapshot, layer, other, renderer, second));
    env.finish();
}

/// Two dependent layers in one submission (L3): a composite layer that samples a raw one,
/// queued before it, is recorded after it, and shows what the raw layer's draw of the same
/// submission put there. Drawing both again (the raw one with new contents) does the same.
#[test]
fn two_dependent_layers_are_drawn_in_one_submission() {
    let env = GpuTestEnv::new("two_dependent_layers_are_drawn_in_one_submission");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let raw = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
        .expect("a raw layer");
    let composite = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
        .expect("a composite layer");
    for seed in [5, 77] {
        let contents = gradient(W as u32, H as u32, seed);
        let shm = upload(&mut renderer, &contents);
        let on_composite = renderer
            .draw_layer(&composite, vec![green(W, H), write(&raw, W, H)])
            .expect("the composite layer samples the raw one");
        let on_raw = renderer
            .draw_layer(&raw, vec![write(&shm, W, H)])
            .expect("the raw layer");
        let fence = renderer
            .flush_uploads()
            .expect("one submission")
            .expect("both layers");
        wait(&fence);
        assert!(!renderer.is_draw_pending(on_composite));
        assert!(!renderer.is_draw_pending(on_raw));
        assert!(renderer.take_dropped_draws().is_empty());
        if let FrameTimes::Measured(times) = renderer.frame_times(fence.point()) {
            assert!(times.layer.is_some_and(|t| t > Duration::ZERO), "{times:?}");
        }
        same(
            &env,
            &format!("composite {seed}"),
            &contents,
            &show(&env, &second, &mut renderer, &composite),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    }
    drop((raw, composite, renderer, second));
    env.finish();
}

/// ADR-010's M4 addendum: an offscreen image (a window's layer) encoded into a capture,
/// the capture's pixel (0, 0) showing the image's texel `from`, in the submission that also
/// records the layer's pending draw.
#[test]
fn an_offscreen_image_is_encoded_into_captures_from_a_texel() {
    let env = GpuTestEnv::new("an_offscreen_image_is_encoded_into_captures_from_a_texel");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let contents = gradient(W as u32, H as u32, 21);
    let shm = upload(&mut renderer, &contents);
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
        .expect("a layer");
    renderer
        .draw_layer(&layer, vec![write(&shm, W, H)])
        .expect("queued");
    let (cw, ch, from) = (16, 10, (4, 6));
    let got = encoded(&mut renderer, &layer, (cw, ch), from);
    let want = Image8::from_fn(cw as u32, ch as u32, Fourcc::ARGB8888, |x, y| {
        contents.rgba(x + from.0 as u32, y + from.1 as u32)
    });
    same(&env, "capture", &want, &got).unwrap_or_else(|e| panic!("{e}"));
    drop((shm, layer, renderer));
    env.finish();
}

/// The capture of `cw`x`ch` of `layer` from its texel `from` (ARGB8888, a submission of its
/// own: the layer's pending draw with it), read back.
fn encoded(
    renderer: &mut Renderer,
    layer: &Texture,
    (cw, ch): (i32, i32),
    from: (i32, i32),
) -> Image8 {
    let image = renderer
        .create_capture_image(frame_size(cw, ch), Fourcc::ARGB8888)
        .expect("a capture image");
    let capture = EncodeTarget {
        dest: EncodeDest::Image(&image),
        damage: EncodeDamage::Full,
        color: sdr(),
        cursor: None,
        readback: Some(full(cw, ch)),
    };
    let encoded = renderer
        .encode_offscreen(layer, Point::new(from.0, from.1), &[capture])
        .expect("the encode");
    wait(&encoded.fence);
    assert_eq!(encoded.refused, [false]);
    let readback = encoded.readbacks[0].as_ref().expect("its readback");
    Image8 {
        width: cw as u32,
        height: ch as u32,
        stride: readback.stride(),
        format: Fourcc::ARGB8888,
        bytes: readback.bytes().expect("completed").to_vec(),
    }
}

/// Judgment-log 144.3 (ADR-010's G6 addendum 1 as amended): a capture placed partly or
/// wholly past its layer (a window share's frame past what the layer covers) is encoded,
/// transparent where no texel of the layer's contents lies: left of and above the image, past
/// the size its contents were drawn at inside its size class (cleared by the layer's draw: an
/// earlier opaque draw of the whole image leaves nothing there), and past the image itself (no
/// fetch outside it). A capture whose far edge is past the coordinates is refused.
#[test]
fn an_offscreen_encode_past_the_layer_writes_transparent_there() {
    let env = GpuTestEnv::new("an_offscreen_encode_past_the_layer_writes_transparent_there");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let contents = gradient(W as u32, H as u32, 22);
    let shm = upload(&mut renderer, &contents);
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
        .expect("a layer");
    // The whole image (its size class, 64x64) opaque first, then the contents alone.
    renderer
        .draw_layer(&layer, vec![green(64, 64)])
        .expect("queued");
    wait(
        &renderer
            .flush_uploads()
            .expect("a submission")
            .expect("the draw"),
    );
    renderer
        .draw_layer(&layer, vec![write(&shm, W, H)])
        .expect("queued");
    let (cw, ch) = (16, 10);
    for from in [(-4, -6), (W - 8, H - 4), (64 - cw + 1, 0), (-cw, 0)] {
        let got = encoded(&mut renderer, &layer, (cw, ch), from);
        let want = Image8::from_fn(cw as u32, ch as u32, Fourcc::ARGB8888, |x, y| {
            let (tx, ty) = (x as i32 + from.0, y as i32 + from.1);
            if (0..W).contains(&tx) && (0..H).contains(&ty) {
                contents.rgba(tx as u32, ty as u32)
            } else {
                [0; 4]
            }
        });
        same(&env, &format!("from {from:?}"), &want, &got).unwrap_or_else(|e| panic!("{e}"));
    }

    let image = renderer
        .create_capture_image(frame_size(cw, ch), Fourcc::ARGB8888)
        .expect("a capture image");
    let past = EncodeTarget {
        dest: EncodeDest::Image(&image),
        damage: EncodeDamage::Full,
        color: sdr(),
        cursor: None,
        readback: None,
    };
    assert!(matches!(
        renderer.encode_offscreen(&layer, Point::new(i32::MAX - cw + 1, 0), &[past]),
        Err(RenderError::Gpu(GpuError::Contract(
            ContractError::OutOfBounds { .. }
        )))
    ));
    drop((image, shm, layer, renderer));
    env.finish();
}

/// Judgment-log 144.7 (Codex's review of the capdeco step, 1): an offscreen image that shows
/// nothing drawn is not encoded (`UndrawnOffscreen`): a fresh lease, and the lease of the one
/// idle image an earlier lessee drew (its pixels are that lessee's, undefined to the new one).
/// Once its draw is queued it is, the draw recorded first (red, not the earlier green).
#[test]
fn an_offscreen_image_with_nothing_drawn_is_not_encoded() {
    let env = GpuTestEnv::new("an_offscreen_image_with_nothing_drawn_is_not_encoded");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let (cw, ch) = (16, 10);
    let image = renderer
        .create_capture_image(frame_size(cw, ch), Fourcc::ARGB8888)
        .expect("a capture image");
    let target = || EncodeTarget {
        dest: EncodeDest::Image(&image),
        damage: EncodeDamage::Full,
        color: sdr(),
        cursor: None,
        readback: None,
    };
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
        .expect("a layer");
    assert!(matches!(
        renderer.encode_offscreen(&layer, Point::new(0, 0), &[target()]),
        Err(RenderError::UndrawnOffscreen)
    ));
    renderer
        .draw_layer(&layer, vec![green(W, H)])
        .expect("queued");
    wait(
        &renderer
            .flush_uploads()
            .expect("a submission")
            .expect("the draw"),
    );
    renderer.return_offscreen(layer);
    renderer
        .maintain_offscreen(koke_time::MonoTime::ORIGIN)
        .expect("maintain");
    assert_eq!(renderer.offscreen_stats().idle, 1, "the drawn image, idle");
    let again = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(W, H))
        .expect("a layer again");
    assert_eq!(
        renderer.offscreen_stats().idle,
        0,
        "the same image, leased again"
    );
    assert!(
        matches!(
            renderer.encode_offscreen(&again, Point::new(0, 0), &[target()]),
            Err(RenderError::UndrawnOffscreen)
        ),
        "an earlier lessee's pixels"
    );
    let red = DrawOp::Solid {
        dst: full(W, H),
        damage: vec![full(W, H)],
        color: Premultiplied([1.0, 0.0, 0.0, 1.0]),
    };
    renderer.draw_layer(&again, vec![red]).expect("queued");
    let got = encoded(&mut renderer, &again, (cw, ch), (0, 0));
    let want = Image8::from_fn(cw as u32, ch as u32, Fourcc::ARGB8888, |_, _| {
        [255, 0, 0, 255]
    });
    same(&env, "drawn", &want, &got).unwrap_or_else(|e| panic!("{e}"));
    drop((image, again, renderer));
    env.finish();
}

/// Deterministic noise (xorshift32), premultiplied ARGB8888 with alpha 255.
fn noise(w: u32, h: u32, mut seed: u32) -> Image8 {
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 24) as u8
    };
    Image8::from_fn(w, h, Fourcc::ARGB8888, |_, _| [next(), next(), next(), 255])
}

/// Draws `tex` (`src`x`src` of it) into a `dst`x`dst` LINEAR ARGB8888 target with `filter`,
/// in a frame of its own.
fn shrunk(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    tex: &Texture,
    (src, dst): (i32, i32),
    filter: Filter,
) -> Image8 {
    let buffer = env.buffers().allocate(
        dst.unsigned_abs(),
        dst.unsigned_abs(),
        Fourcc::ARGB8888,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = import_target(renderer, &buffer);
    let mut scene = renderer
        .create_scene(frame_size(dst, dst))
        .expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.record(DrawOp::Texture {
        tex: tex.clone(),
        draw: TextureDraw {
            src: Rect::from_edges(0.0, 0.0, f64::from(src), f64::from(src)).expect("a rect"),
            dst: full(dst, dst),
            uv_transform: Transform::Normal,
            y_invert: false,
            alpha: 1.0,
            filter,
            color: Default::default(),
            added_rows: 0,
        },
        damage: vec![full(dst, dst)],
        blend: false,
    });
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("a frame"));
    target_image(second, &buffer)
}

/// The mean channel difference of two images of the same size.
fn mean_difference(a: &Image8, b: &Image8) -> f64 {
    let (w, h) = (a.width, a.height);
    let mut sum = 0.0;
    for y in 0..h {
        for x in 0..w {
            let (p, q) = (a.rgba(x, y), b.rgba(x, y));
            sum += (0..3).map(|c| f64::from(p[c].abs_diff(q[c]))).sum::<f64>();
        }
    }
    sum / f64::from(w * h * 3)
}

/// m4-plan E9, E13: a thumbnail of a layer, queued before the layer's own draw, is recorded
/// after it in the same submission, then its mip chain is filled (the MipGen pass is timed).
/// Its first level shows the layer; drawn four times smaller with the mip filter it shows
/// the 4x4 box average of the noise (its level 2), which the bilinear filter misses.
#[test]
fn a_thumbnail_copies_a_layer_into_a_mip_chain() {
    let env = GpuTestEnv::new("a_thumbnail_copies_a_layer_into_a_mip_chain");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    const S: i32 = 64;
    let contents = noise(S as u32, S as u32, 4242);
    let shm = upload(&mut renderer, &contents);
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(S, S))
        .expect("a layer");
    let thumbnail = renderer
        .lease_offscreen(OffscreenKind::Thumbnail, buffer_size(S, S))
        .expect("a thumbnail");
    assert_eq!(thumbnail.mip_levels(), 4);
    assert!(
        matches!(
            renderer.draw_thumbnail(&layer, vec![green(S, S)]),
            Err(RenderError::Gpu(GpuError::Contract(
                ContractError::MissingUsage { .. }
            )))
        ),
        "a layer has no mip chain to fill"
    );
    let on_thumbnail = renderer
        .draw_thumbnail(&thumbnail, vec![write(&layer, S, S)])
        .expect("the thumbnail samples the layer");
    let on_layer = renderer
        .draw_layer(&layer, vec![write(&shm, S, S)])
        .expect("the layer");
    let fence = renderer
        .flush_uploads()
        .expect("one submission")
        .expect("the layer and the thumbnail");
    wait(&fence);
    assert!(!renderer.is_draw_pending(on_thumbnail));
    assert!(!renderer.is_draw_pending(on_layer));
    assert!(renderer.take_dropped_draws().is_empty());
    if let FrameTimes::Measured(times) = renderer.frame_times(fence.point()) {
        assert!(times.layer.is_some_and(|t| t > Duration::ZERO), "{times:?}");
        assert!(
            times.mip_gen.is_some_and(|t| t > Duration::ZERO),
            "{times:?}"
        );
    }
    let level0 = shrunk(
        &env,
        &second,
        &mut renderer,
        &thumbnail,
        (S, S),
        Filter::Nearest,
    );
    check_within(&env, "level 0", &contents, &level0, PLUS_MINUS_1)
        .unwrap_or_else(|e| panic!("{e}"));

    let small = S / 4;
    let level2 = Image8::from_fn(small as u32, small as u32, Fourcc::ARGB8888, |x, y| {
        let mut sum = [0u32; 4];
        for dy in 0..4 {
            for dx in 0..4 {
                let p = contents.rgba(x * 4 + dx, y * 4 + dy);
                for c in 0..4 {
                    sum[c] += u32::from(p[c]);
                }
            }
        }
        sum.map(|v| ((v + 8) / 16) as u8)
    });
    let mipmapped = shrunk(
        &env,
        &second,
        &mut renderer,
        &thumbnail,
        (S, small),
        Filter::LinearMipmap,
    );
    let bilinear = shrunk(
        &env,
        &second,
        &mut renderer,
        &thumbnail,
        (S, small),
        Filter::Linear,
    );
    let (near, far) = (
        mean_difference(&level2, &mipmapped),
        mean_difference(&level2, &bilinear),
    );
    assert!(near <= 1.5, "LinearMipmap is {near} codes from level 2");
    assert!(far >= 8.0, "Linear is only {far} codes from level 2");
    drop((shm, layer, thumbnail, renderer, second));
    env.finish();
}
