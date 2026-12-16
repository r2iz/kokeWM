// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame's scanout shapes (m6-plan 4.6 and 3 の 41, X5: the capture indicator): drawn on
//! the output's own target after its encode, absent from a capture that rides on the frame,
//! never blended twice over themselves when a later frame encodes elsewhere, gone once a
//! frame without them encodes their place, and written in the target's encoding on a PQ
//! output.

use koke_geom::{Framebuffer, Homography, Rect};
use koke_gpu::testing::{GbmUsage, GpuTestEnv, TestBuffer};
use koke_gpu::{Fourcc, Modifier};
use koke_render::ops::{CornerRadii, DrawOp, Premultiplied, RoundedRect, SdfShape};
use koke_render::reference::Image8;
use koke_render::{Backdrops, EncodeDamage, EncodeDest, EncodeTarget, Renderer, Texture};

use super::support::{
    CLEAR_8BIT, frame_size, full, hdr10, sdr, target_image, target_image10, wait,
};
use super::{import_target, rect};

const W: i32 = 64;
const H: i32 = 48;

/// The badge's box: a red circle at the target's top-right.
fn badge_at() -> Rect<i32, Framebuffer> {
    rect(40, 4, 60, 24)
}

/// The badge, opaque red in the blend space, its damage `damage`.
fn badge(damage: Vec<Rect<i32, Framebuffer>>) -> DrawOp<Texture> {
    DrawOp::Sdf {
        shape: SdfShape::Fill {
            shape: RoundedRect {
                rect: badge_at().to_f64(),
                radii: CornerRadii::uniform(10.0),
            },
            color: Premultiplied([1.0, 0.0, 0.0, 1.0]),
        },
        map: Homography::identity(),
        clip: None,
        damage,
    }
}

/// The scene: a clear and a blue block under the badge.
fn scene_ops() -> Vec<DrawOp<Texture>> {
    vec![
        DrawOp::Clear {
            color: CLEAR_8BIT,
            at: vec![full(W, H)],
        },
        DrawOp::Solid {
            dst: rect(30, 0, 64, 30),
            damage: vec![full(W, H)],
            color: Premultiplied([
                0x30 as f32 / 255.0,
                0x60 as f32 / 255.0,
                0x90 as f32 / 255.0,
                1.0,
            ]),
        },
    ]
}

fn allocate(env: &GpuTestEnv, format: Fourcc) -> TestBuffer {
    env.buffers().allocate(
        W as u32,
        H as u32,
        format,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    )
}

fn bgr(img: &Image8, x: i32, y: i32) -> [u8; 3] {
    let at = (y as u32 * img.stride + x as u32 * 4) as usize;
    [img.bytes[at], img.bytes[at + 1], img.bytes[at + 2]]
}

/// L3: a frame that draws the badge on its scanout and carries a capture of the output (the
/// compositor's image, read back): the scanout shows the badge, the capture the scene under
/// it, every other pixel the same. A later frame that encodes elsewhere and draws the badge
/// again leaves the scanout as it was (its edge is not blended twice); one without the badge
/// that encodes its place shows the scene there.
#[test]
fn the_scanout_shows_its_shapes_and_a_riding_capture_does_not() {
    let env = GpuTestEnv::new("the_scanout_shows_its_shapes_and_a_riding_capture_does_not");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let buffer = allocate(&env, Fourcc::XRGB8888);
    let scanout = import_target(&renderer, &buffer);
    let image = renderer
        .create_capture_image(frame_size(W, H), Fourcc::XRGB8888)
        .expect("a capture image");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();

    let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
    for op in scene_ops() {
        frame.record(op);
    }
    frame.draw_on_scanout(badge(vec![full(W, H)]));
    let captures = [EncodeTarget {
        dest: EncodeDest::Image(&image),
        damage: EncodeDamage::Full,
        color: sdr(),
        cursor: None,
        readback: Some(full(W, H)),
    }];
    let encoded = frame
        .finish_with(EncodeDamage::Full, &sdr(), &captures)
        .expect("the frame");
    wait(&encoded.fence);
    let readback = encoded.readbacks[0]
        .as_ref()
        .expect("the capture's readback");
    let captured = Image8 {
        width: W as u32,
        height: H as u32,
        stride: readback.stride(),
        format: Fourcc::XRGB8888,
        bytes: readback.bytes().expect("completed").to_vec(),
    };
    let shown = target_image(&second, &buffer);
    assert_eq!(
        bgr(&shown, 50, 14),
        [0, 0, 255],
        "the scanout shows the badge"
    );
    assert_eq!(
        bgr(&captured, 50, 14),
        [0x90, 0x60, 0x30],
        "the capture shows the scene under the badge"
    );
    let inside = |x: i32, y: i32| {
        let at = badge_at();
        (at.left()..at.right()).contains(&x) && (at.top()..at.bottom()).contains(&y)
    };
    let mut differ = Vec::new();
    for y in 0..H {
        for x in 0..W {
            if !inside(x, y) && bgr(&shown, x, y) != bgr(&captured, x, y) {
                differ.push((x, y));
            }
        }
    }
    assert!(
        differ.is_empty(),
        "outside the badge they differ at {differ:?}"
    );
    drop(encoded);
    drop(captures);

    // The badge again, the encode elsewhere: nothing of the badge is drawn over itself.
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
    frame.record(DrawOp::Solid {
        dst: rect(0, 40, 8, 48),
        damage: vec![rect(0, 40, 8, 48)],
        color: Premultiplied([0.0, 1.0, 0.0, 1.0]),
    });
    frame.draw_on_scanout(badge(vec![full(W, H)]));
    wait(
        &frame
            .finish(EncodeDamage::Partial(vec![rect(0, 40, 8, 48)]), &sdr())
            .expect("the frame that encodes elsewhere"),
    );
    let again = target_image(&second, &buffer);
    let mut changed = Vec::new();
    for y in 0..H {
        for x in 0..W {
            if (y < 40 || x >= 8) && bgr(&again, x, y) != bgr(&shown, x, y) {
                changed.push((x, y));
            }
        }
    }
    assert!(
        changed.is_empty(),
        "outside the encode, changed at {changed:?}"
    );

    // Without the badge, its place encoded: the scene.
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
    for op in scene_ops() {
        frame.record(op);
    }
    wait(
        &frame
            .finish(EncodeDamage::Partial(vec![badge_at()]), &sdr())
            .expect("the frame without the badge"),
    );
    let shown = target_image(&second, &buffer);
    assert_eq!(bgr(&shown, 50, 14), [0x90, 0x60, 0x30], "the badge is gone");
    drop((image, scanout, scene, backdrops, renderer, second));
    env.finish();
}

/// L3: on a PQ output's 10-bit scanout, the badge is written in PQ's code values (the plan's
/// encode of its blend-space color), as the encode writes the scene's.
#[test]
fn the_scanout_shapes_are_written_in_the_targets_encoding() {
    let env = GpuTestEnv::new("the_scanout_shapes_are_written_in_the_targets_encoding");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let buffer = allocate(&env, Fourcc::XRGB2101010);
    let scanout = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let plan = hdr10();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
    for op in scene_ops() {
        frame.record(op);
    }
    frame.draw_on_scanout(badge(vec![full(W, H)]));
    wait(&frame.finish(EncodeDamage::Full, &plan).expect("the frame"));
    let shown = target_image10(&second, &buffer);
    let expected = plan
        .apply([1.0, 0.0, 0.0])
        .map(|v| (v * 1023.0).round() as i32);
    let [r, g, b, _] = shown.rgba(50, 14).map(i32::from);
    for (got, want) in [r, g, b].into_iter().zip(expected) {
        assert!((got - want).abs() <= 1, "{:?} for {expected:?}", [r, g, b]);
    }
    drop((scanout, scene, backdrops, renderer, second));
    env.finish();
}

/// L3, CP-M6-4 H2-2: a frame whose encode's rectangles overlap (the public
/// `EncodeDamage::Partial` allows it) draws its scanout shapes once over each pixel all the
/// same: the cover's dim (black at α 0.4 over the whole target) and the badge show as they do
/// with one rectangle of their union, not darker where the rectangles overlap.
#[test]
fn overlapping_encode_rectangles_draw_the_scanout_shapes_once() {
    let env = GpuTestEnv::new("overlapping_encode_rectangles_draw_the_scanout_shapes_once");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let buffer = allocate(&env, Fourcc::XRGB8888);
    let scanout = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let dim = DrawOp::Sdf {
        shape: SdfShape::Fill {
            shape: RoundedRect {
                rect: full(W, H).to_f64(),
                radii: CornerRadii::uniform(0.0),
            },
            color: Premultiplied([0.0, 0.0, 0.0, 0.4]),
        },
        map: Homography::identity(),
        clip: None,
        damage: vec![full(W, H)],
    };
    let encoded = rect(20, 0, 64, 30);
    let mut shown = |rects: Vec<Rect<i32, Framebuffer>>| {
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
        for op in scene_ops() {
            frame.record(op);
        }
        wait(
            &frame
                .finish(EncodeDamage::Full, &sdr())
                .expect("the plain frame"),
        );
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
        for op in scene_ops() {
            frame.record(op);
        }
        frame.draw_on_scanout(dim.clone());
        frame.draw_on_scanout(badge(vec![full(W, H)]));
        wait(
            &frame
                .finish(EncodeDamage::Partial(rects), &sdr())
                .expect("the frame with the shapes"),
        );
        target_image(&second, &buffer)
    };
    let once = shown(vec![encoded]);
    assert_ne!(
        bgr(&once, 30, 28),
        [0x90, 0x60, 0x30],
        "the dim shows where the encode wrote"
    );
    for overlapping in [
        vec![encoded, encoded],
        vec![rect(20, 0, 50, 30), rect(35, 0, 64, 30)],
        vec![rect(20, 0, 64, 20), rect(20, 10, 64, 30)],
    ] {
        let again = shown(overlapping.clone());
        let mut differ = Vec::new();
        for y in 0..H {
            for x in 0..W {
                if bgr(&again, x, y) != bgr(&once, x, y) {
                    differ.push((x, y));
                }
            }
        }
        assert!(
            differ.is_empty(),
            "{overlapping:?}: unlike one rectangle at {differ:?}"
        );
    }
    drop((scanout, scene, backdrops, renderer, second));
    env.finish();
}
