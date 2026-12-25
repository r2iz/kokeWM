// SPDX-License-Identifier: GPL-3.0-or-later
//! Split frames (M1b G2): captures processed by their effect into backdrops, drawn back,
//! in one submission; backdrops in later frames and their images (EffectCache).

use koke_geom::{Framebuffer, Rect};
use koke_gpu::testing::{GbmUsage, GpuTestEnv};
use koke_gpu::{Fourcc, SyncFile};
use koke_render::ops::{BackdropEffect, DrawOp, Premultiplied};
use koke_render::reference::{RefFrame, RefTexture};
use koke_render::{Backdrops, EncodeDamage, Renderer};

use super::support::{
    Canvas, check, check10, effect_cache, fp16_color, target_image, target_image10,
};
use super::{
    BLEND, FrameFixture, SOLID_8BIT, assert_matches, device_modifiers, frame_blended, frame_ops,
    frame_size, full, hdr10, import_target, rect, sdr, wait,
};

/// Pixels of `[r, g, b]` that are not opaque, from (`x`, `y`) to the right: alpha 64/255
/// (an exact 8-bit code, from FP16 too), NaN, 2 and -1. Inside an inverted capture drawn
/// back, they show that the inversion keeps alpha, which the encode scrubs of NaN and
/// clamps.
fn alpha_probes<T>([r, g, b]: [f32; 3], x: i32, y: i32) -> Vec<DrawOp<T>> {
    [64.0 / 255.0, f32::NAN, 2.0, -1.0]
        .into_iter()
        .zip(x..)
        .map(|(a, x)| DrawOp::Clear {
            color: Premultiplied([r, g, b, a]),
            at: vec![rect(x, y, x + 1, y + 1)],
        })
        .collect()
}

/// The 64x64 split scene: [`frame_ops`]' clear and solids and [`alpha_probes`] of
/// [`SOLID_8BIT`]'s exact codes; an inverted capture of most of the scene; the textures,
/// whose operations come after the split; the inverted backdrop drawn back over part of its
/// area (the probes included), limited by damage; a copy of the bottom-left (the textures)
/// that is cleared and drawn back; an inverted corner that the capture clips to the scene,
/// drawn back; and a capture outside the scene, which draws nothing.
fn split_scene<T: Clone>(c: &mut impl Canvas<T>, client: &T, shm: &T) {
    let ops = frame_ops(client, shm);
    let (before, after) = ops.split_at(3);
    let [r, g, b, _] = SOLID_8BIT.0;
    let probes = alpha_probes([r, g, b], 10, 10);
    for op in before.iter().cloned().chain(probes) {
        c.record(op);
    }
    let inverted = c.capture(rect(8, 8, 56, 56), BackdropEffect::Invert);
    for op in after {
        c.record(op.clone());
    }
    c.record(DrawOp::Backdrop {
        key: inverted,
        dst: rect(4, 4, 40, 40),
        damage: vec![rect(0, 0, 30, 64)],
    });
    let copied = c.capture(rect(0, 40, 24, 64), BackdropEffect::Copy);
    c.record(DrawOp::Clear {
        color: Premultiplied([0.0, 1.0, 0.0, 1.0]),
        at: vec![rect(0, 36, 32, 64)],
    });
    c.record(backdrop(copied));
    let corner = c.capture(rect(48, 48, 80, 80), BackdropEffect::Invert);
    c.record(backdrop(corner));
    let outside = c.capture(rect(64, 0, 80, 16), BackdropEffect::Invert);
    c.record(backdrop(outside));
}

/// Draws `key` wherever it was captured.
fn backdrop<T>(key: koke_render::BackdropKey) -> DrawOp<T> {
    DrawOp::Backdrop {
        key,
        dst: full(64, 64),
        damage: vec![full(64, 64)],
    }
}

/// The split scene on the GPU equals the CPU reference, alpha included (the pixels that do
/// not blend exactly, blended ones within one code), in one submission, for linear and
/// compressed targets.
#[test]
fn invert_split_pass_matches_the_reference_in_one_submit() {
    let env = GpuTestEnv::new("invert_split_pass_matches_the_reference_in_one_submit");
    let second = env.second_device();
    let mut fx = FrameFixture::new(&env, &second);
    let mut failures = Vec::new();
    let mods = device_modifiers(env.device(), Fourcc::ARGB8888);
    let split_mods = if mods.len() >= 2 {
        vec![mods[0].clone(), mods[mods.len() - 1].clone()]
    } else {
        mods
    };
    for (name, modifier) in split_mods {
        let buffer = env.buffers().allocate_with_fallback(
            64,
            64,
            Fourcc::ARGB8888,
            modifier,
            GbmUsage::Rendering,
        );
        let target = import_target(&fx.renderer, &buffer);
        let mut scene = fx
            .renderer
            .create_scene(frame_size(64, 64))
            .expect("a scene");
        let (client, shm) = (fx.client.clone(), fx.shm.clone());
        let before = env.device().last_submitted();
        let mut frame = fx.frame(&mut scene, &target);
        split_scene(&mut frame, &client, &shm);
        let fence = frame.finish(EncodeDamage::Full, &sdr()).expect("the frame");
        assert_eq!(
            env.device().last_submitted(),
            before.next(),
            "{name}: one submission"
        );
        wait(&fence);
        let actual = target_image(&second, &buffer);
        let mut reference = RefFrame::new(64, 64, Fourcc::ARGB8888);
        split_scene(&mut reference, &fx.client_ref, &fx.shm_ref);
        let expected = reference.finish(&EncodeDamage::Full, None);
        failures.extend(check(&env, &name, &expected, &actual, &frame_blended()).err());
    }
    assert_matches(failures);
    drop((fx, second));
    env.finish();
}

/// An HDR scene split by captures: values above 1, below 0 and NaN next to SDR ones, an
/// inverted capture (which scrubs and clamps them and keeps the alpha of [`alpha_probes`])
/// drawn back, and a copy restored after a clear. All values but the probes' alpha 64/255
/// are exact in FP16, so the reference sees what the scene stores (64/255 is the alpha code
/// 1 either way).
fn hdr_split_scene<T>(c: &mut impl Canvas<T>) {
    c.record(DrawOp::Clear {
        color: Premultiplied([0.25, 0.5, 0.75, 1.0]),
        at: vec![full(64, 64)],
    });
    c.record(DrawOp::Solid {
        dst: rect(4, 4, 28, 28),
        damage: vec![full(64, 64)],
        color: Premultiplied([2.0, 0.5, -0.25, 1.0]),
    });
    c.record(DrawOp::Clear {
        color: Premultiplied([f32::NAN, 0.5, f32::NAN, 1.0]),
        at: vec![rect(8, 8, 12, 12), rect(0, 60, 4, 64)],
    });
    c.record(DrawOp::Solid {
        dst: rect(12, 12, 40, 40),
        damage: vec![full(64, 64)],
        color: BLEND,
    });
    for op in alpha_probes([0.75, 0.25, 1.5], 16, 20) {
        c.record(op);
    }
    let inverted = c.capture(rect(8, 8, 24, 24), BackdropEffect::Invert);
    c.record(DrawOp::Solid {
        dst: rect(32, 0, 64, 32),
        damage: vec![full(64, 64)],
        color: Premultiplied([4.0, 4.0, 4.0, 1.0]),
    });
    c.record(backdrop(inverted));
    let copied = c.capture(rect(24, 16, 48, 48), BackdropEffect::Copy);
    c.record(DrawOp::Clear {
        color: fp16_color([0.0, 0.0, 0.0]),
        at: vec![rect(24, 16, 48, 48)],
    });
    c.record(backdrop(copied));
}

/// The HDR split scene encoded with PQ into XR30, XB30 and AR30: every color code within
/// one of the reference (plan 6.2: the inversion within one PQ code), alpha equal.
#[test]
fn pq_invert_split_pass_within_one_code() {
    let env = GpuTestEnv::new("pq_invert_split_pass_within_one_code");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut failures = Vec::new();
    for format in [
        Fourcc::XRGB2101010,
        Fourcc::XBGR2101010,
        Fourcc::ARGB2101010,
    ] {
        let buffer =
            env.buffers()
                .allocate_default(env.device(), 64, 64, format, GbmUsage::Rendering);
        let target = import_target(&renderer, &buffer);
        let mut scene = renderer.create_scene(frame_size(64, 64)).expect("a scene");
        let mut backdrops = Backdrops::new();
        let before = env.device().last_submitted();
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        hdr_split_scene(&mut frame);
        let fence = frame
            .finish(EncodeDamage::Full, &hdr10())
            .expect("the frame");
        assert_eq!(
            env.device().last_submitted(),
            before.next(),
            "one submission"
        );
        wait(&fence);
        let actual = target_image10(&second, &buffer);
        let mut reference = RefFrame::new(64, 64, format);
        hdr_split_scene::<RefTexture>(&mut reference);
        let expected = reference.finish_10bit(&hdr10(), &EncodeDamage::Full, None);
        let name = format!("{format:?}");
        failures.extend(check10(&env, &name, &expected, &actual, |_, _| String::new()).err());
    }
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}

/// A blue scene with a red square, and an inverted capture of `region`.
fn red_square<T>(
    c: &mut impl Canvas<T>,
    region: Rect<i32, Framebuffer>,
) -> koke_render::BackdropKey {
    c.record(DrawOp::Clear {
        color: Premultiplied([0.0, 0.0, 1.0, 1.0]),
        at: vec![full(32, 32)],
    });
    c.record(DrawOp::Solid {
        dst: rect(8, 8, 24, 24),
        damage: vec![full(32, 32)],
        color: Premultiplied([1.0, 0.0, 0.0, 1.0]),
    });
    c.capture(region, BackdropEffect::Invert)
}

/// Green over the whole scene, then `key` drawn wherever it was captured.
fn green_then<T>(c: &mut impl Canvas<T>, key: koke_render::BackdropKey) {
    c.record(DrawOp::Clear {
        color: Premultiplied([0.0, 1.0, 0.0, 1.0]),
        at: vec![full(32, 32)],
    });
    c.record(DrawOp::Backdrop {
        key,
        dst: full(32, 32),
        damage: vec![full(32, 32)],
    });
}

/// The CPU image of a frame that draws, after the `capturing` frame's operations, the
/// `drawing` frame's (the reference draws a backdrop only in the frame that captured it).
fn later_frame_reference(region: Rect<i32, Framebuffer>) -> koke_render::reference::Image8 {
    let mut r = RefFrame::new(32, 32, Fourcc::ARGB8888);
    let key = red_square(&mut r, region);
    green_then(&mut r, key);
    r.finish(&EncodeDamage::Full, None)
}

/// A backdrop draws in later frames once its frame was submitted. A new capture of the
/// same size takes the image of a backdrop whose keys were all dropped (no new image is
/// allocated: the census counts one image before any maintenance), one of another size
/// does not, and once no key is left the next frame frees every image.
#[test]
fn backdrops_draw_in_later_frames_and_reuse_their_images() {
    let mut env = GpuTestEnv::new("backdrops_draw_in_later_frames_and_reuse_their_images");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let buffer =
        env.buffers()
            .allocate_default(env.device(), 32, 32, Fourcc::ARGB8888, GbmUsage::Rendering);
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(32, 32)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let first = rect(4, 4, 20, 20);
    let same_size = rect(12, 12, 28, 28);

    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    let key = red_square(&mut frame, first);
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("frame 1"));
    let (count, bytes) = effect_cache(env.device());
    assert_eq!(count, 1, "one backdrop image");
    assert!(bytes >= 16 * 16 * 8, "an FP16 image of the area: {bytes} B");

    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    green_then(&mut frame, key.clone());
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("frame 2"));
    let mut failures = Vec::new();
    failures.extend(
        check(
            &env,
            "drawn in a later frame",
            &later_frame_reference(first),
            &target_image(&second, &buffer),
            &[],
        )
        .err(),
    );

    // The same scene captured again at another place of the same size; the old key goes.
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    let reused = red_square(&mut frame, same_size);
    drop(key);
    green_then(&mut frame, reused.clone());
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("frame 3"));
    assert_eq!(
        effect_cache(env.device()).0,
        1,
        "the retired backdrop's image was reused, not reallocated"
    );
    failures.extend(
        check(
            &env,
            "drawn into a reused image",
            &later_frame_reference(same_size),
            &target_image(&second, &buffer),
            &[],
        )
        .err(),
    );

    // Another size cannot reuse it.
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    let other = red_square(&mut frame, rect(0, 0, 32, 8));
    drop(reused);
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("frame 4"));
    assert_eq!(
        effect_cache(env.device()).0,
        2,
        "a new image; the old one waits for maintenance"
    );
    env.settle();
    assert_eq!(effect_cache(env.device()).0, 1);

    drop(other);
    let frame = renderer.frame(&mut scene, &mut backdrops, &target);
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("frame 5"));
    env.settle();
    assert_eq!(effect_cache(env.device()), (0, 0), "no backdrop is left");
    assert_matches(failures);
    drop((scene, target, renderer, second));
    env.finish();
}

/// The captures of a frame that failed before the queue saw it, and of a frame that was
/// dropped without finish, never draw; the images they took are freed by later frames.
#[test]
fn captures_of_failed_and_dropped_frames_never_draw() {
    let mut env = GpuTestEnv::new("captures_of_failed_and_dropped_frames_never_draw");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let buffer =
        env.buffers()
            .allocate_default(env.device(), 32, 32, Fourcc::ARGB8888, GbmUsage::Rendering);
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(32, 32)).expect("a scene");
    let mut backdrops = Backdrops::new();
    fn blue<T>() -> DrawOp<T> {
        DrawOp::Clear {
            color: Premultiplied([0.0, 0.0, 1.0, 1.0]),
            at: vec![full(32, 32)],
        }
    }
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.record(blue());
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("frame 1"));

    // Fails at submit: it waits for a fence that cannot be imported (a pipe).
    let (read, write) = std::io::pipe().expect("a pipe");
    let before = env.device().last_submitted();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.record(DrawOp::Clear {
        color: Premultiplied([1.0, 0.0, 0.0, 1.0]),
        at: vec![full(32, 32)],
    });
    let failed = frame.capture(full(32, 32), BackdropEffect::Invert);
    frame.wait_for(SyncFile::from_fd(read.into()));
    assert!(frame.finish(EncodeDamage::Full, &sdr()).is_err());
    drop(write);
    assert_eq!(env.device().last_submitted(), before, "nothing was queued");

    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    let dropped = frame.capture(full(32, 32), BackdropEffect::Copy);
    drop(frame);

    fn green_square<T>() -> DrawOp<T> {
        DrawOp::Solid {
            dst: rect(8, 8, 16, 16),
            damage: vec![full(32, 32)],
            color: Premultiplied([0.0, 1.0, 0.0, 1.0]),
        }
    }
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    for key in [&failed, &dropped] {
        frame.record(DrawOp::Backdrop {
            key: key.clone(),
            dst: full(32, 32),
            damage: vec![full(32, 32)],
        });
    }
    frame.record(green_square());
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("frame 4"));
    let mut reference = RefFrame::new(32, 32, Fourcc::ARGB8888);
    reference.record(blue());
    reference.record(green_square());
    check(
        &env,
        "failed and dropped captures",
        &reference.finish(&EncodeDamage::Full, None),
        &target_image(&second, &buffer),
        &[],
    )
    .unwrap_or_else(|e| panic!("{e}"));
    env.settle();
    assert_eq!(
        effect_cache(env.device()),
        (0, 0),
        "the failed frame's image is freed although its key lives"
    );
    drop((failed, dropped, scene, target, renderer, second));
    env.finish();
}
