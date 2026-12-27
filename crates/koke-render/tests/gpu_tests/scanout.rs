// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame's scanout shapes (m6-plan 4.6 and 3 の 41, X5: the capture indicator): drawn on
//! the output's own target after its encode, absent from a capture that rides on the frame,
//! never blended twice over themselves when a later frame encodes elsewhere, gone once a
//! frame without them encodes their place, and written in the target's encoding on a PQ
//! output.

use koke_geom::{Framebuffer, Homography, Rect, Size, Transform};
use koke_gpu::testing::{GbmUsage, GpuTestEnv, TestBuffer};
use koke_gpu::{Fourcc, Modifier};
use koke_render::ops::{CornerRadii, DrawOp, Premultiplied, RoundedRect, ScanoutOp, SdfShape};
use koke_render::reference::Image8;
use koke_render::{
    Backdrops, EncodeDamage, EncodeDest, EncodeTarget, Renderer, ShmFormat, Texture,
};

use super::support::{
    CLEAR_8BIT, frame_size, full, hdr10, one_to_one, sdr, target_image, target_image10, wait,
};
use super::{import_target, rect};

const W: i32 = 64;
const H: i32 = 48;

/// The badge's box: a red circle at the target's top-right.
fn badge_at() -> Rect<i32, Framebuffer> {
    rect(40, 4, 60, 24)
}

/// The badge, opaque red in the blend space, its damage `damage`.
fn badge(damage: Vec<Rect<i32, Framebuffer>>) -> ScanoutOp<Texture> {
    ScanoutOp::Shape {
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
    let dim = ScanoutOp::Shape {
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

/// A raster of a text: white, premultiplied; its left half opaque, its right half at α
/// 128/255, its last row transparent.
fn raster(renderer: &mut Renderer, w: i32, h: i32) -> Texture {
    let pixels: Vec<u8> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .flat_map(|(x, y)| match (x, y) {
            (_, y) if y == h - 1 => [0; 4],
            (x, _) if x < w / 2 => [255; 4],
            _ => [128; 4],
        })
        .collect();
    renderer
        .texture_from_pixels(
            ShmFormat::Abgr8888,
            Size::new(w, h).expect("a size"),
            w as u32 * 4,
            &pixels,
        )
        .expect("the raster")
}

fn text_op(tex: Texture, at: Rect<i32, Framebuffer>, tint: Premultiplied) -> ScanoutOp<Texture> {
    ScanoutOp::Texture {
        tex,
        dst: at,
        uv_transform: Transform::Normal,
        tint,
        damage: vec![full(W, H)],
    }
}

fn fill_op(at: Rect<i32, Framebuffer>, color: Premultiplied) -> ScanoutOp<Texture> {
    ScanoutOp::Shape {
        shape: SdfShape::Fill {
            shape: RoundedRect {
                rect: at.to_f64(),
                radii: CornerRadii::uniform(0.0),
            },
            color,
        },
        map: Homography::identity(),
        clip: None,
        damage: vec![full(W, H)],
    }
}

/// L3: a white raster times a tint shows the pixels that shapes of that color show, opaque
/// and at a part of its alpha, on an SDR and on a PQ target; its transparent texels leave the
/// scene. Uploaded in the same submission.
#[test]
fn a_tinted_raster_shows_the_color_of_a_shape() {
    let env = GpuTestEnv::new("a_tinted_raster_shows_the_color_of_a_shape");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let tint = Premultiplied([0.17, 0.83, 0.75, 1.0]);
    let part = Premultiplied(tint.0.map(|v| v * 128.0 / 255.0));
    let (text, shape) = (rect(4, 4, 20, 13), rect(4, 24, 20, 32));
    for (format, plan) in [(Fourcc::XRGB8888, sdr()), (Fourcc::XRGB2101010, hdr10())] {
        let buffer = allocate(&env, format);
        let scanout = import_target(&renderer, &buffer);
        let tex = raster(&mut renderer, 16, 9);
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
        // One color under both: the parts blend with the same codes.
        frame.record(DrawOp::Clear {
            color: CLEAR_8BIT,
            at: vec![full(W, H)],
        });
        frame.draw_on_scanout(text_op(tex, text, tint));
        frame.draw_on_scanout(fill_op(rect(4, 24, 12, 32), tint));
        frame.draw_on_scanout(fill_op(rect(12, 24, 20, 32), part));
        wait(&frame.finish(EncodeDamage::Full, &plan).expect("the frame"));
        let ten = (format == Fourcc::XRGB2101010).then(|| target_image10(&second, &buffer));
        let eight = ten.is_none().then(|| target_image(&second, &buffer));
        let at = |x: i32, y: i32| -> [i32; 3] {
            match (&ten, &eight) {
                (Some(img), _) => {
                    let [r, g, b, _] = img.rgba(x as u32, y as u32).map(i32::from);
                    [r, g, b]
                }
                (_, Some(img)) => bgr(img, x, y).map(i32::from),
                _ => unreachable!(),
            }
        };
        for y in 0..8 {
            for x in 0..16 {
                let a = at(text.left() + x, text.top() + y);
                let b = at(shape.left() + x, shape.top() + y);
                assert!(
                    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1),
                    "{format:?} ({x}, {y}): {a:?}, the shape {b:?}"
                );
            }
        }
        assert_ne!(at(5, 5), at(40, 5), "{format:?}: the raster shows");
        assert_eq!(at(5, 12), at(40, 5), "{format:?}: a transparent texel");
        drop(scanout);
    }
    drop((scene, backdrops, renderer, second));
    env.finish();
}

/// L3: a raster is shown texel for pixel, turned with the output, over a shape and under the
/// next; a riding capture has none of it; and a frame that encodes elsewhere, or by
/// overlapping rectangles, blends no pixel of it twice.
#[test]
fn a_scanout_raster_turns_and_blends_once_and_no_capture_has_it() {
    let env = GpuTestEnv::new("a_scanout_raster_turns_and_blends_once_and_no_capture_has_it");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let buffer = allocate(&env, Fourcc::XRGB8888);
    let scanout = import_target(&renderer, &buffer);
    let image = renderer
        .create_capture_image(frame_size(W, H), Fourcc::XRGB8888)
        .expect("a capture image");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let tex = raster(&mut renderer, 16, 9);
    let half = Premultiplied([0.5; 4]);
    let black = Premultiplied([0.0, 0.0, 0.0, 1.0]);
    let ops = || {
        [
            fill_op(rect(4, 4, 20, 13), black),
            text_op(tex.clone(), rect(4, 4, 20, 13), half),
            fill_op(rect(4, 4, 6, 6), black),
            // Half a turn: the opaque half on the right, the transparent row on top.
            ScanoutOp::Texture {
                tex: tex.clone(),
                dst: rect(4, 20, 20, 29),
                uv_transform: Transform::_180,
                tint: Premultiplied([1.0; 4]),
                damage: vec![full(W, H)],
            },
        ]
    };
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
    for op in scene_ops() {
        frame.record(op);
    }
    ops().into_iter().for_each(|op| frame.draw_on_scanout(op));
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
    let readback = encoded.readbacks[0].as_ref().expect("the readback");
    let captured = Image8 {
        width: W as u32,
        height: H as u32,
        stride: readback.stride(),
        format: Fourcc::XRGB8888,
        bytes: readback.bytes().expect("completed").to_vec(),
    };
    let shown = target_image(&second, &buffer);
    let clear = bgr(&shown, 1, 1);
    for y in 0..H {
        for x in 0..29 {
            assert_eq!(bgr(&captured, x, y), clear, "the capture at ({x}, {y})");
        }
    }
    let close = |got: [u8; 3], want: u8, what: &str| {
        assert!(got.iter().all(|v| v.abs_diff(want) <= 1), "{what}: {got:?}");
    };
    close(bgr(&shown, 4, 4), 0, "the shape in front");
    close(bgr(&shown, 11, 8), 128, "the opaque half at half the tint");
    close(bgr(&shown, 12, 8), 64, "the other half");
    close(bgr(&shown, 8, 12), 0, "the shape behind");
    assert_eq!(bgr(&shown, 19, 20), clear, "turned: the transparent row");
    close(bgr(&shown, 12, 21), 255, "turned: the opaque half");
    assert_ne!(bgr(&shown, 11, 21), [255; 3], "turned: the other half");
    drop(encoded);
    drop(captures);

    for rects in [
        vec![rect(0, 40, 8, 48)],
        vec![rect(0, 0, 14, 30), rect(8, 2, 24, 30)],
    ] {
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
        ops().into_iter().for_each(|op| frame.draw_on_scanout(op));
        wait(
            &frame
                .finish(EncodeDamage::Partial(rects.clone()), &sdr())
                .expect("the partial frame"),
        );
        let again = target_image(&second, &buffer);
        for y in 0..H {
            for x in 0..W {
                assert_eq!(bgr(&again, x, y), bgr(&shown, x, y), "{rects:?} ({x}, {y})");
            }
        }
    }
    drop((tex, image, scanout, scene, backdrops, renderer, second));
    env.finish();
}

/// The cursor of the tests below: its place, and its texels (R, G, B, A, premultiplied): from
/// the left opaque green, a light (alpha 0, which adds to what is under it), and a
/// half-transparent white half.
const CURSOR: (i32, i32, i32, i32) = (34, 6, 46, 18);

fn cursor_texel(x: i32) -> [u8; 4] {
    match x {
        ..4 => [0, 200, 0, 255],
        4..6 => [60, 20, 40, 0],
        _ => [128; 4],
    }
}

fn cursor_op(tex: &Texture) -> DrawOp<Texture> {
    let (l, t, r, b) = CURSOR;
    DrawOp::Texture {
        tex: tex.clone(),
        draw: one_to_one(r - l, b - t, rect(l, t, r, b)),
        damage: vec![rect(l, t, r, b)],
        blend: true,
    }
}

/// L3, ADR-047: a cursor recorded after a scanout operation shows in front of it, and one
/// recorded after the cursor in front of the cursor. A translucent texel shows the drawing
/// under it once, on an SDR and on a PQ target, and a light adds to it on an SDR one (a PQ
/// one has no code values of a light alone); where no such drawing is, the cursor is what it
/// is without one; a capture that embeds the cursor is the same with and without them; and
/// a frame that encodes only a part there leaves the rest as it was.
#[test]
fn a_cursor_shows_in_front_of_the_scanout_operations_before_it() {
    let env = GpuTestEnv::new("a_cursor_shows_in_front_of_the_scanout_operations_before_it");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let image = renderer
        .create_capture_image(frame_size(W, H), Fourcc::XRGB8888)
        .expect("a capture image");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let (l, t, r, b) = CURSOR;
    let pixels: Vec<u8> = (t..b)
        .flat_map(|_| (0..r - l).flat_map(cursor_texel))
        .collect();
    let cursor = renderer
        .texture_from_pixels(
            ShmFormat::Abgr8888,
            Size::new(r - l, b - t).expect("a size"),
            (r - l) as u32 * 4,
            &pixels,
        )
        .expect("the cursor");
    // Its right edge is within the cursor's translucent half.
    let under_at = rect(8, 2, 43, 14);
    let under = || {
        let mut op = fill_op(under_at, Premultiplied([0.35, 0.0, 0.0, 0.7]));
        if let ScanoutOp::Shape { damage, .. } = &mut op {
            *damage = vec![under_at];
        }
        op
    };
    let over_at = rect(36, 8, 42, 10);
    let over = || fill_op(over_at, Premultiplied([0.0, 0.0, 0.0, 1.0]));
    let within = |at: Rect<i32, Framebuffer>, x: i32, y: i32| {
        (at.left()..at.right()).contains(&x) && (at.top()..at.bottom()).contains(&y)
    };

    for (format, plan) in [(Fourcc::XRGB8888, sdr()), (Fourcc::XRGB2101010, hdr10())] {
        let buffer = allocate(&env, format);
        let scanout = import_target(&renderer, &buffer);
        let max = if format == Fourcc::XRGB8888 {
            255.0
        } else {
            1023.0
        };
        // What the frame shows, and what a capture of it with the cursor holds.
        let mut frame_of = |encode: EncodeDamage, below: bool, cursor_shows: bool, above: bool| {
            let mut frame = renderer.frame(&mut scene, &mut backdrops, &scanout);
            for op in scene_ops() {
                frame.record(op);
            }
            if below {
                frame.draw_on_scanout(under());
            }
            if cursor_shows {
                frame.draw_cursor(rect(l, t, r, b), vec![cursor_op(&cursor)]);
            }
            if above {
                frame.draw_on_scanout(over());
            }
            let captures = [EncodeTarget {
                dest: EncodeDest::Image(&image),
                damage: EncodeDamage::Full,
                color: sdr(),
                cursor: frame.cursor(),
                readback: Some(full(W, H)),
            }];
            let encoded = (frame.finish_with(encode, &plan, &captures)).expect("the frame");
            wait(&encoded.fence);
            let readback = encoded.readbacks[0].as_ref().expect("the readback");
            let captured = readback.bytes().expect("completed").to_vec();
            let shown: Vec<[i32; 3]> = if format == Fourcc::XRGB8888 {
                let img = target_image(&second, &buffer);
                (0..W * H)
                    .map(|i| bgr(&img, i % W, i / W).map(i32::from))
                    .map(|[b, g, r]| [r, g, b])
                    .collect()
            } else {
                let img = target_image10(&second, &buffer);
                (0..W * H)
                    .map(|i| img.rgba((i % W) as u32, (i / W) as u32).map(i32::from))
                    .map(|[r, g, b, _]| [r, g, b])
                    .collect()
            };
            (shown, captured)
        };
        let (plain, alone) = frame_of(EncodeDamage::Full, false, true, false);
        let (base, _) = frame_of(EncodeDamage::Full, true, false, false);
        let (shown, captured) = frame_of(EncodeDamage::Full, true, true, true);
        assert_eq!(captured, alone, "{format:?}: the capture with the cursor");
        for y in 0..H {
            for x in 0..W {
                let i = (y * W + x) as usize;
                let expected = if within(over_at, x, y) {
                    let black = plan.apply([0.0; 3]);
                    black.map(|v| (v * max).round() as i32)
                } else if !within(rect(l, t, r, b), x, y) {
                    base[i]
                } else if !within(under_at, x, y) {
                    plain[i]
                } else {
                    let [red, green, blue, a] = cursor_texel(x - l).map(|v| f64::from(v) / 255.0);
                    let drawn = if format == Fourcc::XRGB8888 {
                        [red, green, blue]
                    } else if a > 0.0 {
                        plan.apply([red / a, green / a, blue / a])
                            .map(|code| code * a)
                    } else {
                        [0.0; 3]
                    };
                    std::array::from_fn(|c| {
                        let shown = drawn[c] * max + (1.0 - a) * f64::from(base[i][c]);
                        shown.min(max).round() as i32
                    })
                };
                let near =
                    (shown[i].iter().zip(expected)).all(|(got, want)| (got - want).abs() <= 1);
                assert!(
                    near,
                    "{format:?} ({x}, {y}): {:?} for {expected:?}",
                    shown[i]
                );
            }
        }
        // A part of both, as when only the drawing under a resting cursor changes.
        let part = EncodeDamage::Partial(vec![rect(20, 0, 45, 9), rect(30, 5, 45, 12)]);
        let (again, _) = frame_of(part, true, true, true);
        assert_eq!(again, shown, "{format:?}: a part encoded again");
        drop(scanout);
    }
    drop((cursor, image, scene, backdrops, renderer, second));
    env.finish();
}
