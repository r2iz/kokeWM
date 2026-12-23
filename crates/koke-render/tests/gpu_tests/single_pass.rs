// SPDX-License-Identifier: GPL-3.0-or-later
//! The frames that go to their target in a single pass (`FrameRecorder::allow_single_pass`)
//! against the same frames in two: byte for byte the same targets, on every layout and
//! modifier, through partial frames and back to two passes; the scene stale meanwhile, its
//! readers refused; and the times of its one pass.

use std::time::Duration;

use koke_geom::{Framebuffer, Rect};
use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice, TestBuffer};
use koke_gpu::{ContractError, Fourcc, GpuError, Modifier};
use koke_render::ops::{BackdropEffect, DrawOp, Filter, Premultiplied, TextureDraw};
use koke_render::{
    Backdrops, EncodeDamage, EncodeDest, EncodeTarget, FrameTimes, RenderError, RenderTarget,
    Renderer, SceneBuffer, ShmFormat, Texture,
};

use super::support::{
    BLEND, CLEAR_8BIT, DG2_MODIFIERS, SOLID_8BIT, buffer_size, frame_size, full, one_to_one, sdr,
    target_image, wait,
};
use super::{FrameFixture, import_target, rect};

const W: i32 = 96;
const H: i32 = 64;

/// A texture of `format` that holds every 8-bit code in every channel, the alpha at its
/// largest code or, for an A format, premultiplied ones over every code.
fn every_code(renderer: &mut Renderer, format: ShmFormat) -> Texture {
    let translucent = matches!(format, ShmFormat::Argb8888 | ShmFormat::Abgr8888);
    let pixels: Vec<u8> = (0..W * H)
        .flat_map(|i| {
            let k = (i % 256) as u8;
            let alpha = match translucent && i / 256 % 2 == 1 {
                true => k,
                false => 255,
            };
            let under = |v: u8| v.min(alpha);
            [
                under(k),
                under(255 - k),
                under(k.wrapping_mul(37).wrapping_add(i.wrapping_div(256) as u8)),
                alpha,
            ]
        })
        .collect();
    renderer
        .texture_from_pixels(format, buffer_size(W, H), (W * 4) as u32, &pixels)
        .expect("a texture")
}

fn texture(tex: &Texture, draw: TextureDraw, damage: &[Rect<i32, Framebuffer>]) -> DrawOp<Texture> {
    DrawOp::Texture {
        tex: tex.clone(),
        draw,
        damage: damage.to_vec(),
        blend: false,
    }
}

/// An output of its own: its scene, its target and the target's buffer.
struct Output {
    scene: SceneBuffer,
    backdrops: Backdrops,
    target: RenderTarget,
    buffer: TestBuffer,
}

impl Output {
    fn new(env: &GpuTestEnv, renderer: &Renderer, format: Fourcc, modifier: Modifier) -> Self {
        let buffer = env.buffers().allocate(
            W as u32,
            H as u32,
            format,
            modifier,
            GbmUsage::ScanoutRendering,
        );
        Self {
            scene: renderer.create_scene(frame_size(W, H)).expect("a scene"),
            backdrops: Backdrops::new(),
            target: import_target(renderer, &buffer),
            buffer,
        }
    }

    fn draw(
        &mut self,
        renderer: &mut Renderer,
        single: bool,
        ops: Vec<DrawOp<Texture>>,
        damage: EncodeDamage,
    ) -> Result<koke_gpu::RenderFence, RenderError> {
        let mut frame = renderer.frame(&mut self.scene, &mut self.backdrops, &self.target);
        frame.allow_single_pass(single);
        for op in ops {
            frame.record(op);
        }
        let fence = frame.finish(damage, &sdr())?;
        wait(&fence);
        Ok(fence)
    }
}

/// The frames of the comparison: what each draws, what it encodes, and whether it goes in a
/// single pass where allowed.
fn frames(
    codes: &Texture,
    client: &Texture,
) -> Vec<(&'static str, Vec<DrawOp<Texture>>, EncodeDamage, bool)> {
    let all = [full(W, H)];
    let background = |damage: &[Rect<i32, Framebuffer>]| {
        texture(
            codes,
            TextureDraw {
                filter: Filter::Linear,
                ..one_to_one(W, H, full(W, H))
            },
            damage,
        )
    };
    // A part of the texture at another place, hanging off the output.
    let window = |damage: &[Rect<i32, Framebuffer>]| {
        let draw = TextureDraw {
            src: Rect::from_edges(11.0, 7.0, 51.0, 47.0).expect("a source"),
            filter: Filter::Linear,
            ..one_to_one(40, 40, rect(70, 30, 110, 70))
        };
        texture(codes, draw, damage)
    };
    let client = |damage: &[Rect<i32, Framebuffer>]| {
        texture(client, one_to_one(32, 32, rect(5, 20, 37, 52)), damage)
    };
    let clear = |at: Vec<Rect<i32, Framebuffer>>| DrawOp::Clear {
        color: CLEAR_8BIT,
        at,
    };
    let solid = |dst, color, damage: &[Rect<i32, Framebuffer>]| DrawOp::Solid {
        dst,
        damage: damage.to_vec(),
        color,
    };
    let parts = [rect(0, 0, 20, 30), rect(60, 25, 96, 64)];
    vec![
        (
            "every code",
            vec![background(&all)],
            EncodeDamage::Full,
            true,
        ),
        (
            "colors and windows",
            vec![
                clear(all.to_vec()),
                solid(rect(0, 0, W, 10), SOLID_8BIT, &all),
                window(&all),
                client(&all),
            ],
            EncodeDamage::Full,
            true,
        ),
        (
            "a part of the output",
            vec![background(&parts), window(&parts), client(&parts)],
            EncodeDamage::Partial(parts.to_vec()),
            true,
        ),
        (
            "a blend",
            vec![
                background(&parts),
                window(&parts),
                client(&parts),
                solid(rect(10, 10, 80, 50), BLEND, &parts),
            ],
            EncodeDamage::Partial(parts.to_vec()),
            false,
        ),
        (
            "one pass after two",
            vec![background(&parts[..1])],
            EncodeDamage::Partial(parts[..1].to_vec()),
            true,
        ),
        (
            "everything again, blended",
            vec![
                clear(all.to_vec()),
                background(&all),
                window(&all),
                solid(rect(10, 10, 80, 50), BLEND, &all),
            ],
            EncodeDamage::Full,
            false,
        ),
    ]
}

/// The bytes of `output`'s target.
fn bytes(second: &SecondDevice, output: &Output) -> Vec<u8> {
    target_image(second, &output.buffer).bytes
}

/// Every frame of [`frames`], in one pass where it may and in two, writes the same bytes, in
/// every layout and modifier, from textures of the same and of the other channel order.
#[test]
fn a_single_pass_writes_the_bytes_of_two() {
    let env = GpuTestEnv::new("a_single_pass_writes_the_bytes_of_two");
    let second = env.second_device();
    let mut fx = FrameFixture::new(&env, &second);
    let written = fx.client_written.take();
    let client = fx.client.clone();
    let renderer = &mut fx.renderer;
    let layouts = [
        (Fourcc::XRGB8888, ShmFormat::Argb8888),
        (Fourcc::ARGB8888, ShmFormat::Argb8888),
        (Fourcc::ARGB8888, ShmFormat::Xrgb8888),
        (Fourcc::XBGR8888, ShmFormat::Xrgb8888),
        (Fourcc::ABGR8888, ShmFormat::Abgr8888),
    ];
    // The client's buffer is written before any frame samples it.
    let mut first = Output::new(&env, renderer, Fourcc::XRGB8888, Modifier::LINEAR);
    let mut frame = renderer.frame(&mut first.scene, &mut first.backdrops, &first.target);
    frame.wait_for(written.expect("the client's fence"));
    frame.record(texture(
        &client,
        one_to_one(32, 32, rect(0, 0, 32, 32)),
        &[rect(0, 0, 32, 32)],
    ));
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("a frame"));

    let mut failures = Vec::new();
    for (name, modifier) in DG2_MODIFIERS {
        for (format, shm) in layouts {
            let codes = every_code(renderer, shm);
            let mut two = Output::new(&env, renderer, format, modifier);
            let mut one = Output::new(&env, renderer, format, modifier);
            for (what, ops, damage, single) in frames(&codes, &client) {
                let case = format!("{name}/{format:?} from {shm:?}: {what}");
                two.draw(renderer, false, ops.clone(), damage.clone())
                    .expect("a frame in two passes");
                one.draw(renderer, true, ops, damage.clone())
                    .expect("a frame that may go in one");
                assert!(!two.scene.is_stale(), "{case}: two passes keep the scene");
                if single {
                    assert!(one.scene.is_stale(), "{case}: it went in one pass");
                } else if damage == EncodeDamage::Full {
                    assert!(!one.scene.is_stale(), "{case}: the scene is whole again");
                }
                let (want, got) = (bytes(&second, &two), bytes(&second, &one));
                let differ = want.iter().zip(&got).filter(|(a, b)| a != b).count();
                if differ > 0 {
                    let most = want.iter().zip(&got).map(|(a, b)| a.abs_diff(*b)).max();
                    failures.push(format!(
                        "{case}: {differ} bytes differ, by {most:?} at most"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop((first, client, fx, second));
    env.finish();
}

fn is_refused<T>(result: Result<T, RenderError>) -> bool {
    matches!(
        result,
        Err(RenderError::Gpu(GpuError::Contract(
            ContractError::OutOfBounds { .. }
        )))
    )
}

/// While the scene is stale, a capture without a frame and a frame that reads the stale part
/// are refused, and the target stays as it is; a frame that draws the whole scene first is
/// not, and the capture then shows it.
#[test]
fn a_stale_scene_is_not_read_until_it_is_drawn_again() {
    let env = GpuTestEnv::new("a_stale_scene_is_not_read_until_it_is_drawn_again");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let codes = every_code(&mut renderer, ShmFormat::Xrgb8888);
    let mut output = Output::new(&env, &renderer, Fourcc::XRGB8888, Modifier::LINEAR);
    let image = renderer
        .create_capture_image(frame_size(W, H), Fourcc::XRGB8888)
        .expect("a capture image");
    let capture = || EncodeTarget {
        dest: EncodeDest::Image(&image),
        damage: EncodeDamage::Full,
        color: sdr(),
        cursor: None,
        readback: Some(full(W, H)),
    };
    let whole = || vec![texture(&codes, one_to_one(W, H, full(W, H)), &[full(W, H)])];

    output
        .draw(&mut renderer, true, whole(), EncodeDamage::Full)
        .expect("a frame in one pass");
    assert!(output.scene.is_stale());
    let shown = bytes(&second, &output);
    assert!(is_refused(
        renderer.encode_scene(&mut output.scene, &[capture()])
    ));

    let small = rect(0, 0, 8, 8);
    let mut frame = renderer.frame(&mut output.scene, &mut output.backdrops, &output.target);
    frame.allow_single_pass(true);
    frame.record(DrawOp::Solid {
        dst: small,
        damage: vec![small],
        color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
    });
    frame.capture(rect(20, 20, 40, 40), BackdropEffect::Copy);
    assert!(is_refused(
        frame.finish(EncodeDamage::Partial(vec![small]), &sdr())
    ));
    assert_eq!(bytes(&second, &output), shown, "nothing was drawn");

    let mut frame = renderer.frame(&mut output.scene, &mut output.backdrops, &output.target);
    frame.allow_single_pass(true);
    for op in whole() {
        frame.record(op);
    }
    frame.capture(rect(20, 20, 40, 40), BackdropEffect::Copy);
    wait(
        &frame
            .finish(EncodeDamage::Full, &sdr())
            .expect("a frame that draws what it reads"),
    );
    assert!(!output.scene.is_stale());
    let encoded = renderer
        .encode_scene(&mut output.scene, &[capture()])
        .expect("a capture of the whole scene");
    wait(&encoded.fence);
    let readback = encoded.readbacks[0].as_ref().expect("its pixels");
    assert_eq!(readback.stride(), (W * 4) as u32);
    assert_eq!(readback.bytes().expect("completed").to_vec(), shown);
    drop(encoded);
    drop((image, codes, output, renderer, second));
    env.finish();
}

/// The one pass is timed as the encode; the frame's scene and backdrop times are zero, and
/// known.
#[test]
fn a_single_pass_is_timed_as_the_encode() {
    let env = GpuTestEnv::new("a_single_pass_is_timed_as_the_encode");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let codes = every_code(&mut renderer, ShmFormat::Xrgb8888);
    let mut output = Output::new(&env, &renderer, Fourcc::XRGB8888, Modifier::LINEAR);
    let ops = vec![texture(&codes, one_to_one(W, H, full(W, H)), &[full(W, H)])];
    let fence = output
        .draw(&mut renderer, true, ops, EncodeDamage::Full)
        .expect("a frame in one pass");
    let FrameTimes::Measured(times) = renderer.frame_times(fence.point()) else {
        panic!("{:?}", renderer.frame_times(fence.point()));
    };
    assert!(times.encode > Duration::ZERO, "{times:?}");
    assert_eq!(
        (times.scene, times.backdrop),
        (Duration::ZERO, Duration::ZERO),
        "{times:?}"
    );
    drop((fence, codes, output, renderer));
    env.finish();
}
