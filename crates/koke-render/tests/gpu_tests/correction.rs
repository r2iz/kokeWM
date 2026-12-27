// SPDX-License-Identifier: GPL-3.0-or-later
//! The 3D LUT of the frame's own target (ADR-048), against koke-color's `Lut3::apply`: every
//! path that writes the target shows it, wherever the frame encodes and nowhere else, and a
//! capture that rides on the frame has none of it.

use std::sync::Arc;
use std::time::Duration;

use koke_color::Lut3;
use koke_geom::{Framebuffer, Homography, Point, Rect, Transform};
use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice, TestBuffer};
use koke_gpu::{Fourcc, Modifier};
use koke_render::ops::{
    CornerRadii, DrawOp, Filter, Premultiplied, RoundedRect, ScanoutOp, SdfShape,
};
use koke_render::reference::Image8;
use koke_render::{
    Backdrops, EncodeDamage, EncodeDest, EncodeTarget, FrameTimes, Renderer, ShmFormat, Texture,
    Warp,
};

use super::support::{
    buffer_size, frame_size, full, hdr10, one_to_one, sdr, target_image, target_image10, wait,
};
use super::{import_target, rect};

const W: i32 = 64;
const H: i32 = 48;

/// A LUT that nothing passes through by chance: the channels exchanged, each on a curve.
fn strong(size: usize) -> Arc<Lut3> {
    let lut = Lut3::bake(size, |[r, g, b]| {
        [0.9 * b.powf(1.4) + 0.05 * r, r.sqrt(), 1.0 - 0.8 * g]
    });
    Arc::new(lut.expect("a size within the range"))
}

/// The pixel of the picture under the LUT at (`x`, `y`), R, G, B: the corners of the cube,
/// its grays, and scattered colors.
fn color_at(x: i32, y: i32) -> [u8; 3] {
    match y {
        0 => [x & 1, x & 2, x & 4].map(|bit| if bit == 0 { 0 } else { 255 }),
        1..8 => [(x + W * (y - 1)) as u8; 3],
        _ => {
            let seed = (x + W * y) as u32;
            [0x9e37_79b1u32, 0x85eb_ca77, 0xc2b2_ae3d]
                .map(|k| (seed.wrapping_mul(k) ^ (seed.wrapping_mul(k) >> 13)) as u8)
        }
    }
}

fn picture(renderer: &mut Renderer) -> Texture {
    let image = Image8::from_fn(W as u32, H as u32, Fourcc::XRGB8888, |x, y| {
        let [r, g, b] = color_at(x as i32, y as i32);
        [r, g, b, 255]
    });
    renderer
        .texture_from_pixels(
            ShmFormat::Xrgb8888,
            buffer_size(W, H),
            image.stride,
            &image.bytes,
        )
        .expect("the picture")
}

fn draw(tex: &Texture, damage: Vec<Rect<i32, Framebuffer>>) -> DrawOp<Texture> {
    DrawOp::Texture {
        tex: tex.clone(),
        draw: one_to_one(W, H, full(W, H)),
        damage,
        blend: false,
    }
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

/// The R, G, B codes of a target of 8 or 10 bits, and their greatest.
fn codes(second: &SecondDevice, buffer: &TestBuffer, ten: bool) -> (Vec<[u16; 3]>, f64) {
    let at = |x: i32, y: i32| (x as u32, y as u32);
    let all = (0..H).flat_map(|y| (0..W).map(move |x| at(x, y)));
    if ten {
        let image = target_image10(second, buffer);
        let rgb = |(x, y)| {
            let [r, g, b, _] = image.rgba(x, y);
            [r, g, b]
        };
        (all.map(rgb).collect(), 1023.0)
    } else {
        let image = target_image(second, buffer);
        (all.map(|(x, y)| rgb8(&image, x, y)).collect(), 255.0)
    }
}

fn rgb8(image: &Image8, x: u32, y: u32) -> [u16; 3] {
    let at = (y * image.stride + x * 4) as usize;
    [2, 1, 0].map(|channel| u16::from(image.bytes[at + channel]))
}

/// The colors of `shown` further than `within` codes from `expected`.
fn differing(
    shown: &[[u16; 3]],
    max: f64,
    within: f64,
    expected: impl Fn(i32, i32) -> [f64; 3],
) -> Vec<String> {
    let mut wrong = Vec::new();
    for (i, got) in shown.iter().enumerate() {
        let (x, y) = (i as i32 % W, i as i32 / W);
        let want = expected(x, y).map(|v| v * max);
        if got
            .iter()
            .zip(want)
            .any(|(&got, want)| (f64::from(got) - want).abs() > within)
        {
            wrong.push(format!("({x}, {y}): {got:?} for {want:.2?}"));
        }
    }
    wrong
}

fn straight(rgb: [u8; 3]) -> [f64; 3] {
    rgb.map(|v| f64::from(v) / 255.0)
}

/// Half a code of rounding, and what FP16 loses of the scene's values: an eighth of an 8-bit
/// code, half of a 10-bit one, and the slope of the LUT's curves.
fn tolerance(ten: bool) -> f64 {
    if ten { 1.6 } else { 0.8 }
}

/// On 8 and 10 bits, with a LUT of the least size, a common one and the greatest: the target
/// shows the LUT's colors, a capture that rides on the frame the picture itself; and a frame
/// without the LUT shows the picture again.
#[test]
fn a_corrected_target_shows_the_luts_colors_and_its_capture_does_not() {
    let env = GpuTestEnv::new("a_corrected_target_shows_the_luts_colors_and_its_capture_does_not");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let tex = picture(&mut renderer);
    let image = renderer
        .create_capture_image(frame_size(W, H), Fourcc::XRGB8888)
        .expect("a capture image");
    for (format, ten) in [
        (Fourcc::XRGB8888, false),
        (Fourcc::XBGR8888, false),
        (Fourcc::XRGB2101010, true),
    ] {
        let buffer = allocate(&env, format);
        let target = import_target(&renderer, &buffer);
        let shown = |buffer: &TestBuffer| {
            if format == Fourcc::XBGR8888 {
                let image = target_image(&second, buffer);
                let all = (0..H as u32).flat_map(|y| (0..W as u32).map(move |x| (x, y)));
                let swap = |[r, g, b]: [u16; 3]| [b, g, r];
                (all.map(|(x, y)| swap(rgb8(&image, x, y))).collect(), 255.0)
            } else {
                codes(&second, buffer, ten)
            }
        };
        for size in [2, 33, 65] {
            let lut = strong(size);
            let correction = renderer.scanout_lut(lut.clone()).expect("the LUT's image");
            let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
            frame.correct_scanout(&correction).expect("its pipelines");
            frame.record(draw(&tex, vec![full(W, H)]));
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
            let (pixels, max) = shown(&buffer);
            let wrong = differing(&pixels, max, tolerance(ten), |x, y| {
                lut.apply(straight(color_at(x, y)))
            });
            assert!(wrong.is_empty(), "{format:?}, {size}: {wrong:#?}");

            let readback = encoded.readbacks[0].as_ref().expect("a readback");
            let captured = Image8 {
                width: W as u32,
                height: H as u32,
                stride: readback.stride(),
                format: Fourcc::XRGB8888,
                bytes: readback.bytes().expect("completed").to_vec(),
            };
            for y in 0..H {
                for x in 0..W {
                    assert_eq!(
                        rgb8(&captured, x as u32, y as u32),
                        color_at(x, y).map(u16::from),
                        "the capture at ({x}, {y})"
                    );
                }
            }
        }
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        frame.record(draw(&tex, vec![full(W, H)]));
        wait(
            &frame
                .finish(EncodeDamage::Full, &sdr())
                .expect("the frame without it"),
        );
        let (pixels, max) = shown(&buffer);
        // The scene's FP16 steps are half a 10-bit code from 0.5 up, and the GPU may cut them.
        let within = if ten { 1.01 } else { 0.51 };
        let wrong = differing(&pixels, max, within, |x, y| straight(color_at(x, y)));
        assert!(wrong.is_empty(), "{format:?}, without: {wrong:#?}");
    }
    drop((image, tex, scene, backdrops, renderer, second));
    env.finish();
}

/// A LUT that changes nothing leaves the bytes of the plain encode, also where the frame could
/// have gone to its target in a single pass. On 10 bits a scene's value may lie on the edge
/// between two codes, where the nodes' 16 bits take it to the other: at most one code.
#[test]
fn an_identity_leaves_the_targets_bytes() {
    let env = GpuTestEnv::new("an_identity_leaves_the_targets_bytes");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let tex = picture(&mut renderer);
    for (format, ten) in [(Fourcc::XRGB8888, false), (Fourcc::XRGB2101010, true)] {
        let buffer = allocate(&env, format);
        let target = import_target(&renderer, &buffer);
        let mut plain = None;
        for size in [None, Some(2), Some(17), Some(65)] {
            let correction = size.map(|size| {
                let identity = Lut3::bake(size, |rgb| rgb).expect("a size within the range");
                renderer
                    .scanout_lut(Arc::new(identity))
                    .expect("the LUT's image")
            });
            let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
            if let Some(correction) = &correction {
                frame.correct_scanout(correction).expect("its pipelines");
            }
            frame.allow_single_pass(true);
            frame.record(draw(&tex, vec![full(W, H)]));
            wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
            let shown = codes(&second, &buffer, ten).0;
            let plain = plain.get_or_insert_with(|| shown.clone());
            let within = if ten { 1 } else { 0 };
            for (i, (shown, plain)) in shown.iter().zip(&*plain).enumerate() {
                assert!(
                    shown
                        .iter()
                        .zip(plain)
                        .all(|(a, b)| a.abs_diff(*b) <= within),
                    "{format:?}, {size:?}, pixel {i}: {shown:?} for {plain:?}"
                );
            }
        }
    }
    drop((tex, scene, backdrops, renderer, second));
    env.finish();
}

/// A frame corrects what it encodes, the cursor it draws among it, and leaves the rest of the
/// target as it was.
#[test]
fn a_partial_frame_corrects_its_damage_and_its_cursor_alone() {
    let env = GpuTestEnv::new("a_partial_frame_corrects_its_damage_and_its_cursor_alone");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let tex = picture(&mut renderer);
    let buffer = allocate(&env, Fourcc::XRGB8888);
    let target = import_target(&renderer, &buffer);
    let lut = strong(33);
    let correction = renderer.scanout_lut(lut.clone()).expect("the LUT's image");

    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.record(draw(&tex, vec![full(W, H)]));
    wait(
        &frame
            .finish(EncodeDamage::Full, &sdr())
            .expect("the plain frame"),
    );

    let (damage, cursor) = (rect(8, 8, 40, 32), rect(12, 12, 20, 20));
    let color = [200, 40, 120];
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.correct_scanout(&correction).expect("its pipelines");
    let [r, g, b] = straight(color).map(|v| v as f32);
    frame.draw_cursor(
        cursor,
        vec![DrawOp::Solid {
            dst: cursor,
            damage: vec![cursor],
            color: Premultiplied([r, g, b, 1.0]),
        }],
    );
    wait(
        &frame
            .finish(EncodeDamage::Partial(vec![damage]), &sdr())
            .expect("the partial frame"),
    );
    let within = |r: Rect<i32, Framebuffer>, x: i32, y: i32| {
        (r.left()..r.right()).contains(&x) && (r.top()..r.bottom()).contains(&y)
    };
    let (pixels, max) = codes(&second, &buffer, false);
    let wrong = differing(&pixels, max, tolerance(false), |x, y| {
        if within(cursor, x, y) {
            lut.apply(straight(color))
        } else if within(damage, x, y) {
            lut.apply(straight(color_at(x, y)))
        } else {
            straight(color_at(x, y))
        }
    });
    assert!(wrong.is_empty(), "{wrong:#?}");
    drop((target, correction, tex, scene, backdrops, renderer, second));
    env.finish();
}

/// What is drawn over the encode, a shape's color and a texture's texels, goes through the LUT
/// as the scene under them does; a magnified scene does too.
#[test]
fn the_scanouts_operations_and_a_zoom_are_corrected() {
    let env = GpuTestEnv::new("the_scanouts_operations_and_a_zoom_are_corrected");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let tex = picture(&mut renderer);
    let buffer = allocate(&env, Fourcc::XRGB8888);
    let target = import_target(&renderer, &buffer);
    let lut = strong(33);
    let correction = renderer.scanout_lut(lut.clone()).expect("the LUT's image");
    let (shape, text) = (rect(4, 4, 12, 12), rect(20, 4, 28, 12));
    let color = [30, 90, 220];
    let [r, g, b] = straight(color).map(|v| v as f32);
    let white = renderer
        .texture_from_pixels(ShmFormat::Abgr8888, buffer_size(8, 8), 32, &[255; 256])
        .expect("a raster");

    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.correct_scanout(&correction).expect("its pipelines");
    frame.post_process(Warp::Zoom {
        center: Point::new(0.0, 0.0),
        factor: 2.0,
        filter: Filter::Nearest,
    });
    frame.record(draw(&tex, vec![full(W, H)]));
    frame.draw_on_scanout(ScanoutOp::Shape {
        shape: SdfShape::Fill {
            shape: RoundedRect {
                rect: shape.to_f64(),
                radii: CornerRadii::uniform(0.0),
            },
            color: Premultiplied([r, g, b, 1.0]),
        },
        map: Homography::identity(),
        clip: None,
        damage: vec![full(W, H)],
    });
    frame.draw_on_scanout(ScanoutOp::Texture {
        tex: white,
        dst: text,
        uv_transform: Transform::Normal,
        tint: Premultiplied([r, g, b, 1.0]),
        damage: vec![full(W, H)],
    });
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
    let within = |r: Rect<i32, Framebuffer>, x: i32, y: i32| {
        (r.left()..r.right()).contains(&x) && (r.top()..r.bottom()).contains(&y)
    };
    let (pixels, max) = codes(&second, &buffer, false);
    let wrong = differing(&pixels, max, tolerance(false), |x, y| {
        if within(shape, x, y) || within(text, x, y) {
            lut.apply(straight(color))
        } else {
            lut.apply(straight(color_at(x / 2, y / 2)))
        }
    });
    assert!(wrong.is_empty(), "{wrong:#?}");
    drop((target, correction, tex, scene, backdrops, renderer, second));
    env.finish();
}

/// A cursor over what the scanout alone shows is drawn apart from the encode, and looks there
/// as it does beside it: its colors through the LUT once, and its light (alpha 0 with a color)
/// what the LUT makes of it on what is under it, here black. A color over an alpha between adds
/// its light to its color, each through the LUT, over the operations. A capture that embeds the
/// cursor has none of the LUT.
#[test]
fn a_cursor_over_the_scanouts_operations_is_corrected_as_beside_them() {
    let env = GpuTestEnv::new("a_cursor_over_the_scanouts_operations_is_corrected_as_beside_them");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let buffer = allocate(&env, Fourcc::XRGB8888);
    let target = import_target(&renderer, &buffer);
    // More light stays more light under it, in each channel.
    let lut = Lut3::bake(33, |[r, g, b]| {
        [0.05 + 0.9 * b.powf(1.4), r.sqrt(), 0.1 + 0.8 * g]
    });
    let lut = Arc::new(lut.expect("a LUT"));
    let correction = renderer.scanout_lut(lut.clone()).expect("the LUT's image");
    let (overlay, cursor) = (rect(0, 0, 32, H), rect(16, 8, 48, 40));
    // Opaque rows, rows of light, and rows of both.
    let texel = |y: i32| match y {
        ..16 => [40, 200, 90, 255],
        16..24 => [60, 20, 140, 0],
        _ => [200, 100, 40, 100],
    };
    let texels: Vec<u8> = (0..32).flat_map(|y| [texel(y); 32]).flatten().collect();
    let tex = renderer
        .texture_from_pixels(ShmFormat::Abgr8888, buffer_size(32, 32), 128, &texels)
        .expect("the cursor");
    let embedded = renderer
        .create_capture_image(frame_size(W, H), Fourcc::XRGB8888)
        .expect("a capture image");

    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.correct_scanout(&correction).expect("its pipelines");
    frame.record(DrawOp::Clear {
        color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
        at: vec![full(W, H)],
    });
    frame.draw_on_scanout(ScanoutOp::Shape {
        shape: SdfShape::Fill {
            shape: RoundedRect {
                rect: overlay.to_f64(),
                radii: CornerRadii::uniform(0.0),
            },
            color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
        },
        map: Homography::identity(),
        clip: None,
        damage: vec![overlay],
    });
    frame.draw_cursor(
        cursor,
        vec![DrawOp::Texture {
            tex: tex.clone(),
            draw: one_to_one(32, 32, cursor),
            damage: vec![cursor],
            blend: true,
        }],
    );
    let captures = [EncodeTarget {
        dest: EncodeDest::Image(&embedded),
        damage: EncodeDamage::Full,
        color: sdr(),
        cursor: frame.cursor(),
        readback: Some(full(W, H)),
    }];
    let encoded = frame
        .finish_with(EncodeDamage::Full, &sdr(), &captures)
        .expect("the frame");
    wait(&encoded.fence);
    let drawn = |x: i32, y: i32| {
        if (16..48).contains(&x) && (8..40).contains(&y) {
            let [r, g, b, _] = texel(y - 8);
            [r, g, b]
        } else {
            [0; 3]
        }
    };
    let (pixels, max) = codes(&second, &buffer, false);
    let wrong = differing(&pixels, max, tolerance(false), |x, y| {
        let color = straight(drawn(x, y));
        let on_overlay = x < 32 && (32..40).contains(&y) && x >= 16;
        if !on_overlay {
            return lut.apply(color);
        }
        let alpha = 100.0 / 255.0;
        let (light, black) = (color.map(|c| (c - alpha).max(0.0)), lut.apply([0.0; 3]));
        let (under, light) = (
            lut.apply(color.map(|c| c.min(alpha) / alpha)),
            lut.apply(light),
        );
        std::array::from_fn(|i| {
            let sum = under[i] * alpha + (light[i] - black[i]).max(0.0) + black[i] * (1.0 - alpha);
            sum.min(1.0)
        })
    });
    assert!(wrong.is_empty(), "{wrong:#?}");

    let readback = encoded.readbacks[0].as_ref().expect("a readback");
    let captured = Image8 {
        width: W as u32,
        height: H as u32,
        stride: readback.stride(),
        format: Fourcc::XRGB8888,
        bytes: readback.bytes().expect("completed").to_vec(),
    };
    for (x, y) in (0..H).flat_map(|y| (0..W).map(move |x| (x, y))) {
        assert_eq!(
            rgb8(&captured, x as u32, y as u32),
            drawn(x, y).map(u16::from),
            "the capture at ({x}, {y})"
        );
    }
    drop((encoded, tex, embedded, target, correction));
    drop((scene, backdrops, renderer, second));
    env.finish();
}

/// The dither quantizes what the LUT gives: each tile of the noise averages to the LUT's value
/// between two codes, which a dither before the LUT would not.
#[test]
fn the_dither_comes_after_the_lut() {
    let env = GpuTestEnv::new("the_dither_comes_after_the_lut");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let buffer = allocate(&env, Fourcc::XRGB8888);
    let target = import_target(&renderer, &buffer);
    // Any gray becomes codes 100.25, 40.5 and 199.75.
    let wanted = [100.25, 40.5, 199.75];
    let lut = Lut3::bake(2, |_| wanted.map(|v| v / 255.0)).expect("a LUT");
    let correction = renderer.scanout_lut(Arc::new(lut)).expect("its image");
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.correct_scanout(&correction).expect("its pipelines");
    frame.dither_scanout(true);
    frame.record(DrawOp::Clear {
        color: Premultiplied([0.5, 0.5, 0.5, 1.0]),
        at: vec![full(W, H)],
    });
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
    let (pixels, _) = codes(&second, &buffer, false);
    for (channel, wanted) in wanted.into_iter().enumerate() {
        let sum: u32 = pixels.iter().map(|rgb| u32::from(rgb[channel])).sum();
        let mean = f64::from(sum) / f64::from(W * H);
        assert!((mean - wanted).abs() < 0.02, "{mean} for {wanted}");
    }
    drop((target, correction, scene, backdrops, renderer, second));
    env.finish();
}

/// An HDR target shows the bytes it shows without the LUT (ADR-048 decision 7).
#[test]
fn an_hdr_target_shows_no_lut() {
    let env = GpuTestEnv::new("an_hdr_target_shows_no_lut");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let tex = picture(&mut renderer);
    let buffer = allocate(&env, Fourcc::XRGB2101010);
    let target = import_target(&renderer, &buffer);
    let correction = renderer.scanout_lut(strong(17)).expect("the LUT's image");
    let mut shown = Vec::new();
    for corrected in [false, true] {
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        if corrected {
            frame.correct_scanout(&correction).expect("its pipelines");
        }
        frame.record(draw(&tex, vec![full(W, H)]));
        wait(
            &frame
                .finish(EncodeDamage::Full, &hdr10())
                .expect("the frame"),
        );
        shown.push(codes(&second, &buffer, true).0);
    }
    assert!(shown[0] == shown[1]);
    drop((target, correction, tex, scene, backdrops, renderer, second));
    env.finish();
}

/// What the LUT costs at 4K, without validation: the encode's GPU time without it, and with
/// the greatest one, in turn, over a picture whose colors lie all over the cube. Reports the
/// medians; bounds only what would be a mistake (a tenth of a 60 Hz frame).
#[test]
fn the_luts_gpu_time_at_4k() {
    const EDGE: (i32, i32) = (3840, 2160);
    let env = GpuTestEnv::for_timing("the_luts_gpu_time_at_4k");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut scene = renderer
        .create_scene(frame_size(EDGE.0, EDGE.1))
        .expect("a scene");
    let mut backdrops = Backdrops::new();
    let buffer = env.buffers().allocate(
        EDGE.0 as u32,
        EDGE.1 as u32,
        Fourcc::XRGB8888,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = import_target(&renderer, &buffer);
    let noise = Image8::from_fn(EDGE.0 as u32, EDGE.1 as u32, Fourcc::XRGB8888, |x, y| {
        // Smooth gradients with a grain, as a photograph has.
        let grain = (x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77)) >> 28;
        [x * 239 / 3840, y * 239 / 2160, (x + y) * 239 / 6000]
            .map(|v| (v + grain) as u8)
            .into_iter()
            .chain([255])
            .collect::<Vec<_>>()
            .try_into()
            .expect("four channels")
    });
    let tex = renderer
        .texture_from_pixels(
            ShmFormat::Xrgb8888,
            buffer_size(EDGE.0, EDGE.1),
            noise.stride,
            &noise.bytes,
        )
        .expect("the picture");
    let luts = [17, 33, 65].map(|size| {
        let lut = renderer.scanout_lut(strong(size)).expect("its image");
        (size, lut)
    });
    let mut times: Vec<Vec<Duration>> = vec![Vec::new(); 4];
    for round in 0..33 {
        for (which, times) in times.iter_mut().enumerate() {
            let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
            if let Some((_, lut)) = which.checked_sub(1).map(|i| &luts[i]) {
                frame.correct_scanout(lut).expect("its pipelines");
            }
            frame.record(DrawOp::Texture {
                tex: tex.clone(),
                draw: one_to_one(EDGE.0, EDGE.1, full(EDGE.0, EDGE.1)),
                damage: vec![full(EDGE.0, EDGE.1)],
                blend: false,
            });
            let fence = frame.finish(EncodeDamage::Full, &sdr()).expect("the frame");
            wait(&fence);
            let FrameTimes::Measured(measured) = renderer.frame_times(fence.point()) else {
                panic!("the device writes no timestamps");
            };
            // The first frames upload, and warm the clocks up.
            if round >= 3 {
                times.push(measured.encode);
            }
        }
    }
    let median = |times: &mut Vec<Duration>| {
        times.sort_unstable();
        (times[times.len() / 2], times[0], times[times.len() - 1])
    };
    for (which, times) in times.iter_mut().enumerate() {
        let what = which
            .checked_sub(1)
            .map_or("no LUT".to_owned(), |i| format!("{0}x{0}x{0}", luts[i].0));
        let (median, least, most) = median(times);
        println!("4K encode, {what}: median {median:?} ({least:?} to {most:?})");
        assert!(median < Duration::from_micros(1666), "{what}: {median:?}");
    }
    drop((target, luts, tex, scene, backdrops, renderer));
    env.finish();
}
