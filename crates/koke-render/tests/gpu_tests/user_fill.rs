// SPDX-License-Identifier: GPL-3.0-or-later
//! G6's UI fills (m7-plan 4.7's UI fill ABI v1): tiny user shaders (`user/fill.frag`,
//! `user/fill_backdrop.frag`, glslc -O0) fill a node's cache texture, which the frame then
//! draws 1:1 as a texture: queued (a cached fill: recorded before the frame's layers), drawn
//! in the frame's order with its backdrop's capture at binding 1, and many past the common
//! budget spread over frames. Each submission is a few draws on 48×32 pixels (far under
//! 200 ms).

use std::sync::Arc;

use koke_geom::{Rect, Transform};
use koke_gpu::spirv_bounds::Allowance;
use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice};
use koke_gpu::{Fourcc, Modifier, Pipeline, PipelineDesc};
use koke_render::ops::{BackdropEffect, DrawOp, Filter, Premultiplied, TextureDraw, UserValues};
use koke_render::reference::Image8;
use koke_render::{
    Backdrops, EncodeDamage, OffscreenKind, Renderer, Texture, UserDrawKey, UserFillDraw,
    UserPipeline, UserPipelineLookup, UserVertex, ValidatedSpirv,
};

use super::support::{CLEAR_8BIT, buffer_size, frame_size, full, sdr, target_image, wait};

const SCENE: (i32, i32) = (48, 32);
/// A node's cache: 16×16 physical px.
const NODE: i32 = 16;

fn words_of(spv: &[u8]) -> Arc<[u32]> {
    spv.as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect()
}

struct Table {
    key: UserDrawKey,
    pipeline: Pipeline,
    samples: [bool; 2],
}

impl UserPipelineLookup for Table {
    fn pipeline(&self, key: &UserDrawKey) -> Option<UserPipeline<'_>> {
        (*key == self.key).then_some(UserPipeline {
            pipeline: &self.pipeline,
            samples: self.samples,
            cost: koke_render::UserShaderCost {
                instructions: 16,
                samples: 1,
            },
        })
    }
}

fn table(env: &GpuTestEnv, spv: &[u8], n: u8) -> Table {
    let shader = ValidatedSpirv::new(
        words_of(spv),
        UserVertex::Plane,
        Allowance { demote: true },
        false,
    )
    .expect("a UI fill within its bounds");
    let key = UserDrawKey {
        shader: [n; 32],
        vertex: UserVertex::Plane,
    };
    let (vertex, fragment) = shader.shaders();
    let pipeline = env
        .device()
        .create_pipeline(&PipelineDesc {
            vertex,
            fragment,
            target: UserDrawKey::TARGET,
            blend: UserDrawKey::BLEND,
            geometry: key.geometry(),
        })
        .expect("the user pipeline");
    Table {
        key,
        pipeline,
        samples: shader.checked().samples_bindings,
    }
}

fn fill(key: UserDrawKey, state: u32, values: &[f32]) -> UserFillDraw {
    let side = NODE as f32;
    UserFillDraw {
        pipeline: key,
        size: [side, side, side, side],
        time: 0.0,
        scale: 1.0,
        state,
        values: UserValues::packed(values, &[], UserVertex::Plane).expect("16 values"),
    }
}

/// `tex`'s top-left node drawn 1:1 at (16, 8) of the scene.
fn shown(tex: &Texture) -> DrawOp<Texture> {
    let dst = Rect::from_edges(16, 8, 16 + NODE, 8 + NODE).unwrap();
    DrawOp::Texture {
        tex: tex.clone(),
        draw: TextureDraw {
            src: Rect::from_edges(0.0, 0.0, f64::from(NODE), f64::from(NODE)).unwrap(),
            dst,
            uv_transform: Transform::Normal,
            y_invert: false,
            alpha: 1.0,
            filter: Filter::Nearest,
            color: Default::default(),
            added_rows: 0,
        },
        damage: vec![dst],
        blend: true,
    }
}

/// A frame over the background: `before` (the frame's recorder, to record ops and fills),
/// through `users`.
fn frame(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    users: &dyn UserPipelineLookup,
    before: impl FnOnce(&mut koke_render::FrameRecorder<'_>),
) -> Image8 {
    let (w, h) = SCENE;
    let buffer = env.buffers().allocate(
        w.unsigned_abs(),
        h.unsigned_abs(),
        Fourcc::ARGB8888,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = super::import_target(renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(w, h)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.user_pipelines(users);
    frame.record(DrawOp::Clear {
        color: CLEAR_8BIT,
        at: vec![full(w, h)],
    });
    before(&mut frame);
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
    target_image(second, &buffer)
}

fn node_pixels(image: &Image8) -> Vec<[u8; 4]> {
    let mut pixels = Vec::new();
    for y in 10..22 {
        for x in 18..30 {
            pixels.push(image.rgba(x, y));
        }
    }
    pixels
}

fn all_near(pixels: &[[u8; 4]], expected: [u8; 4], codes: u8) -> Result<(), String> {
    for (n, p) in pixels.iter().enumerate() {
        if p.iter().zip(expected).any(|(a, e)| a.abs_diff(e) > codes) {
            return Err(format!(
                "pixel {n}: {p:?}, expected {expected:?} within {codes}"
            ));
        }
    }
    Ok(())
}

/// A queued fill is drawn by the next frame before what samples its target, and a state
/// change (hover: bit 0 of the state word) queued again draws the other color.
#[test]
fn a_queued_fill_draws_and_a_hover_draws_it_again() {
    let env = GpuTestEnv::new("a_queued_fill_draws_and_a_hover_draws_it_again");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let table = table(&env, include_bytes!("user/fill.frag.spv"), 1);
    let cache = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(NODE, NODE))
        .expect("a cache");
    let values = [0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 1.0];
    for (state, expected) in [(0, [0, 0, 255, 255]), (1, [255, 0, 0, 255])] {
        renderer
            .queue_user_fill(&cache, fill(table.key, state, &values))
            .expect("queued");
        assert!(renderer.is_user_fill_pending(&cache));
        let image = frame(&env, &second, &mut renderer, &table, |f| {
            f.record(shown(&cache))
        });
        assert!(!renderer.is_user_fill_pending(&cache), "the frame drew it");
        if let Err(e) = all_near(&node_pixels(&image), expected, 2) {
            panic!("state {state}: {e}");
        }
    }
    drop((cache, table, renderer));
    env.finish();
}

/// A fill that reads its backdrop, drawn in the frame's order right after its capture: it
/// shows the copy of what lies under its node (red for blue); one whose capture lies
/// outside the scene reads the transparent image.
#[test]
fn a_fill_reads_the_copy_of_what_lies_under_its_node() {
    let env = GpuTestEnv::new("a_fill_reads_the_copy_of_what_lies_under_its_node");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let table = table(&env, include_bytes!("user/fill_backdrop.frag.spv"), 2);
    assert_eq!(table.samples, [false, true]);
    let cache = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(NODE, NODE))
        .expect("a cache");
    let node = Rect::from_edges(16, 8, 16 + NODE, 8 + NODE).unwrap();
    let image = frame(&env, &second, &mut renderer, &table, |f| {
        f.record(DrawOp::Solid {
            dst: node,
            damage: vec![node],
            color: Premultiplied([1.0, 0.0, 0.0, 1.0]),
        });
        let key = f.capture(node, BackdropEffect::Copy);
        f.draw_user_fill(&cache, fill(table.key, 0, &[]), Some(key))
            .expect("drawn");
        f.record(shown(&cache));
    });
    if let Err(e) = all_near(&node_pixels(&image), [0, 0, 255, 255], 2) {
        panic!("the backdrop: {e}");
    }
    let outside = Rect::from_edges(300, 0, 316, 16).unwrap();
    let image = frame(&env, &second, &mut renderer, &table, |f| {
        let key = f.capture(outside, BackdropEffect::Copy);
        f.draw_user_fill(&cache, fill(table.key, 0, &[]), Some(key))
            .expect("drawn");
        f.record(shown(&cache));
    });
    let background = CLEAR_8BIT.0.map(|c| (c * 255.0).round() as u8);
    if let Err(e) = all_near(&node_pixels(&image), background, 2) {
        panic!("outside the scene, transparent: {e}");
    }
    drop((cache, table, renderer));
    env.finish();
}

/// Many nodes sharing one shader past the common budget's 8 draws: a frame draws 8 of the
/// queued fills (the others are cleared, never undefined, and stay queued) and the next frame
/// draws the rest (a first generation, or a rebuild after a device loss, spread over frames).
#[test]
fn many_fills_past_the_budget_spread_over_frames() {
    let env = GpuTestEnv::new("many_fills_past_the_budget_spread_over_frames");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let table = table(&env, include_bytes!("user/fill.frag.spv"), 3);
    let caches: Vec<Texture> = (0..10)
        .map(|_| {
            renderer
                .lease_offscreen(OffscreenKind::Layer, buffer_size(NODE, NODE))
                .expect("a cache")
        })
        .collect();
    let green = [0.0, 1.0, 0.0, 1.0];
    for cache in &caches {
        renderer
            .queue_user_fill(cache, fill(table.key, 0, &green))
            .expect("queued");
    }
    let last = caches[9].clone();
    let image = frame(&env, &second, &mut renderer, &table, |f| {
        f.record(shown(&last))
    });
    let pending: Vec<bool> = caches
        .iter()
        .map(|c| renderer.is_user_fill_pending(c))
        .collect();
    assert_eq!(pending.iter().filter(|p| **p).count(), 2, "{pending:?}");
    let background = CLEAR_8BIT.0.map(|c| (c * 255.0).round() as u8);
    if let Err(e) = all_near(&node_pixels(&image), background, 2) {
        panic!("the last one cleared, not drawn yet: {e}");
    }
    let image = frame(&env, &second, &mut renderer, &table, |f| {
        f.record(shown(&last))
    });
    assert!(caches.iter().all(|c| !renderer.is_user_fill_pending(c)));
    if let Err(e) = all_near(&node_pixels(&image), [0, 255, 0, 255], 2) {
        panic!("the next frame drew it: {e}");
    }
    drop((caches, last, table, renderer));
    env.finish();
}

/// A fill queued for a layer (a bent or offscreen layer has no backdrop: binding 1 reads the
/// transparent image) is drawn before the layer that samples its target, in the same
/// submission: the layer shows the fill; a fill that reads binding 1 there is transparent.
#[test]
fn a_queued_fill_is_drawn_before_the_layer_that_samples_it() {
    let env = GpuTestEnv::new("a_queued_fill_is_drawn_before_the_layer_that_samples_it");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let plain = table(&env, include_bytes!("user/fill.frag.spv"), 4);
    let reading = table(&env, include_bytes!("user/fill_backdrop.frag.spv"), 5);
    let users = Both(&plain, &reading);
    let size = buffer_size(NODE, NODE);
    let cache = renderer
        .lease_offscreen(OffscreenKind::Layer, size)
        .expect("a cache");
    let backdrop_cache = renderer
        .lease_offscreen(OffscreenKind::Layer, size)
        .expect("a cache");
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(48, 32))
        .expect("a layer");
    let yellow = [1.0, 1.0, 0.0, 1.0];
    renderer
        .queue_user_fill(&cache, fill(plain.key, 0, &yellow))
        .expect("queued");
    renderer
        .queue_user_fill(&backdrop_cache, fill(reading.key, 0, &[]))
        .expect("queued");
    let beside = |tex: &Texture, x: i32| {
        let dst = Rect::from_edges(x, 8, x + NODE, 8 + NODE).unwrap();
        DrawOp::Texture {
            tex: tex.clone(),
            draw: TextureDraw {
                src: Rect::from_edges(0.0, 0.0, f64::from(NODE), f64::from(NODE)).unwrap(),
                dst,
                uv_transform: Transform::Normal,
                y_invert: false,
                alpha: 1.0,
                filter: Filter::Nearest,
                color: Default::default(),
                added_rows: 0,
            },
            damage: vec![dst],
            blend: true,
        }
    };
    renderer
        .draw_layer(&layer, vec![beside(&cache, 16), beside(&backdrop_cache, 0)])
        .expect("the layer");
    let whole = Rect::from_edges(0, 0, 48, 32).unwrap();
    let image = frame(&env, &second, &mut renderer, &users, |f| {
        f.record(DrawOp::Texture {
            tex: layer.clone(),
            draw: TextureDraw {
                src: Rect::from_edges(0.0, 0.0, 48.0, 32.0).unwrap(),
                dst: whole,
                uv_transform: Transform::Normal,
                y_invert: false,
                alpha: 1.0,
                filter: Filter::Nearest,
                color: Default::default(),
                added_rows: 0,
            },
            damage: vec![whole],
            blend: true,
        });
    });
    if let Err(e) = all_near(&node_pixels(&image), [255, 255, 0, 255], 2) {
        panic!("the layer shows the fill: {e}");
    }
    let background = CLEAR_8BIT.0.map(|c| (c * 255.0).round() as u8);
    let left: Vec<[u8; 4]> = (10..22)
        .flat_map(|y| (2..14).map(move |x| (x, y)))
        .map(|(x, y)| image.rgba(x, y))
        .collect();
    if let Err(e) = all_near(&left, background, 2) {
        panic!("binding 1 on a layer is transparent: {e}");
    }
    drop((cache, backdrop_cache, layer, plain, reading, renderer));
    env.finish();
}

/// Two tables as one lookup.
struct Both<'a>(&'a Table, &'a Table);

impl UserPipelineLookup for Both<'_> {
    fn pipeline(&self, key: &UserDrawKey) -> Option<UserPipeline<'_>> {
        self.0.pipeline(key).or_else(|| self.1.pipeline(key))
    }
}

/// J-7431: a frame that fails after it decided its queued fills (here a capture of another
/// size than the scene, refused before anything is recorded) leaves them queued as they were.
/// A submission without a frame that follows it (a flush of the uploads, a capture-only
/// encode) neither draws nor clears them, nor takes them as drawn; the next frame draws them.
#[test]
fn a_failed_frame_leaves_its_queued_fill_to_the_next_frame() {
    use koke_gpu::Fourcc as F;
    use koke_render::{EncodeDest, EncodeTarget};

    let env = GpuTestEnv::new("a_failed_frame_leaves_its_queued_fill_to_the_next_frame");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let table = table(&env, include_bytes!("user/fill.frag.spv"), 6);
    let cache = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(NODE, NODE))
        .expect("a cache");
    let (w, h) = SCENE;
    let mut scene = renderer.create_scene(frame_size(w, h)).expect("a scene");
    let other = renderer
        .create_capture_image(frame_size(w / 2, h), F::XRGB8888)
        .expect("an image of another size");
    let same = renderer
        .create_capture_image(frame_size(w, h), F::XRGB8888)
        .expect("an image of the scene's size");
    let capture = |image| EncodeTarget {
        dest: EncodeDest::Image(image),
        damage: EncodeDamage::Full,
        color: sdr(),
        cursor: None,
        readback: None,
    };
    let blue = [0.0, 0.0, 1.0, 1.0];
    renderer
        .queue_user_fill(&cache, fill(table.key, 0, &blue))
        .expect("queued");
    for after in ["a flush of the uploads", "a capture-only encode"] {
        let mut backdrops = Backdrops::new();
        let mut failed = renderer.offscreen_frame(&mut scene, &mut backdrops);
        failed.user_pipelines(&table);
        failed.record(shown(&cache));
        let refused = failed.finish_with(EncodeDamage::Full, &sdr(), &[capture(&other)]);
        assert!(refused.is_err(), "{after}: the frame is refused");
        let encoded = match after {
            "a flush of the uploads" => {
                let pixels = [0u8; 4 * 4 * 4];
                let upload = renderer
                    .texture_from_pixels(
                        koke_render::ShmFormat::Argb8888,
                        buffer_size(4, 4),
                        16,
                        &pixels,
                    )
                    .expect("a texture to upload");
                let fence = renderer
                    .flush_uploads()
                    .expect("the flush")
                    .expect("an upload");
                drop(upload);
                fence
            }
            _ => {
                renderer
                    .encode_scene(&mut scene, &[capture(&same)])
                    .expect("the capture")
                    .fence
            }
        };
        wait(&encoded);
        assert!(
            renderer.is_user_fill_pending(&cache),
            "{after}: the fill is still queued"
        );
        assert!(!cache.has_contents(), "{after}: nothing filled the cache");
    }
    let image = frame(&env, &second, &mut renderer, &table, |f| {
        f.record(shown(&cache))
    });
    assert!(
        !renderer.is_user_fill_pending(&cache),
        "the next frame drew it"
    );
    if let Err(e) = all_near(&node_pixels(&image), [0, 0, 255, 255], 2) {
        panic!("the next frame: {e}");
    }
    drop((cache, other, same, scene, table, renderer));
    env.finish();
}
