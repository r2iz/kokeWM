// SPDX-License-Identifier: GPL-3.0-or-later
//! The cursor tile (m3-plan C0, ADR-010 decision 7): a frame composites its cursor over a
//! copy of the scene in the cursor tile, and the encode reads the tile there. What reaches
//! the target is within one code of M2's cursor, drawn into the scene (the CPU reference),
//! in SDR and in HDR; the scene itself never holds the cursor.

use koke_color::EncodePlan;
use koke_geom::{Framebuffer, Rect};
use koke_gpu::testing::{GbmUsage, GpuTestEnv};
use koke_gpu::{Fourcc, MemoryCategory, Modifier};
use koke_render::ops::DrawOp;
use koke_render::reference::{Image8, Image10, RefFrame, RefTexture};
use koke_render::{Backdrops, EncodeDamage, Renderer, ShmFormat};

use super::support::{
    PLUS_MINUS_1, buffer_size, check_within, check10, one_to_one, target_image, target_image10,
};
use super::{
    BLEND, CLEAR_8BIT, SOLID_8BIT, assert_matches, frame_size, hdr10, import_target, rect, sdr,
    wait,
};

const W: i32 = 64;
const H: i32 = 48;
/// The cursor image's edge.
const C: i32 = 12;

/// The background of the scene within `damage`: a clear, an opaque and a blended solid.
fn background<T>(damage: &[Rect<i32, Framebuffer>]) -> Vec<DrawOp<T>> {
    vec![
        DrawOp::Clear {
            color: CLEAR_8BIT,
            at: damage.to_vec(),
        },
        DrawOp::Solid {
            dst: rect(0, 0, 32, 24),
            damage: damage.to_vec(),
            color: SOLID_8BIT,
        },
        DrawOp::Solid {
            dst: rect(16, 12, 48, 36),
            damage: damage.to_vec(),
            color: BLEND,
        },
    ]
}

/// A 12x12 premultiplied ARGB8888 cursor: a black outline, a white inside, and a
/// half-transparent white right column and bottom row (its anti-aliased edge).
fn cursor_image() -> Image8 {
    cursor_image_of(C as u32)
}

/// [`cursor_image`] of `edge` pixels square.
fn cursor_image_of(edge: u32) -> Image8 {
    Image8::from_fn(edge, edge, Fourcc::ARGB8888, |x, y| {
        let last = edge - 1;
        if x == last || y == last {
            [128, 128, 128, 128]
        } else if x == 0 || y == 0 || x == last - 1 || y == last - 1 {
            [0, 0, 0, 255]
        } else {
            [255, 255, 255, 255]
        }
    })
}

/// The cursor drawn 1:1 with its top-left corner at (`x`, `y`), and its region.
fn cursor_at<T>(tex: T, x: i32, y: i32) -> (Rect<i32, Framebuffer>, Vec<DrawOp<T>>) {
    let at = rect(x, y, x + C, y + C);
    let op = DrawOp::Texture {
        tex,
        draw: one_to_one(C, C, at),
        damage: vec![at],
        blend: true,
    };
    (at, vec![op])
}

/// The cursor's places: inside the opaque solid and the blended one, then across the
/// blended solid's edge, then across the scene's bottom-right corner.
const PLACES: [(i32, i32); 3] = [(10, 8), (40, 30), (58, 40)];

/// One frame of the sequence: the background redrawn in `damage`, then the cursor at
/// `place` (none if `None`), encoded in `damage` (whole at first).
struct Step {
    damage: Vec<Rect<i32, Framebuffer>>,
    place: Option<(i32, i32)>,
    full: bool,
}

/// The frames: the cursor at each of [`PLACES`] in turn (the background redrawn and the
/// target encoded where it was and where it goes, as Smithay's damage tracker does), then
/// a frame without the cursor that only encodes where it was last, without drawing: what
/// the scene holds there.
fn steps() -> Vec<Step> {
    let region = |(x, y): (i32, i32)| rect(x, y, x + C, y + C);
    let mut steps = vec![Step {
        damage: vec![rect(0, 0, W, H)],
        place: Some(PLACES[0]),
        full: true,
    }];
    for pair in PLACES.windows(2) {
        steps.push(Step {
            damage: vec![region(pair[0]), region(pair[1])],
            place: Some(pair[1]),
            full: false,
        });
    }
    steps.push(Step {
        damage: vec![region(PLACES[2])],
        place: None,
        full: false,
    });
    steps
}

impl Step {
    fn encode(&self) -> EncodeDamage {
        if self.full {
            EncodeDamage::Full
        } else {
            EncodeDamage::Partial(self.damage.clone())
        }
    }

    /// Whether the frame draws on the scene: the last frame only encodes.
    fn draws(&self) -> bool {
        self.place.is_some()
    }
}

/// Draws [`steps`] on the GPU into a new `format` buffer with `plan`, the cursor through
/// the tile, and reads the target back after each frame. Also returns the device's
/// SceneBuffer and CompositorTexture images after each frame.
fn gpu_frames<I>(
    env: &GpuTestEnv,
    renderer: &mut Renderer,
    format: Fourcc,
    plan: &EncodePlan,
    read: impl Fn(&koke_gpu::testing::TestBuffer) -> I,
) -> (Vec<I>, Vec<(u64, u64)>) {
    let image = cursor_image();
    let texture = renderer
        .compositor_texture(
            ShmFormat::Argb8888,
            buffer_size(C, C),
            image.stride,
            &image.bytes,
        )
        .expect("the cursor's texture");
    let buffer = env.buffers().allocate(
        W as u32,
        H as u32,
        format,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = import_target(renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut images = Vec::new();
    let mut scene_images = Vec::new();
    for step in steps() {
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        if step.draws() {
            for op in background(&step.damage) {
                frame.record(op);
            }
        }
        if let Some((x, y)) = step.place {
            let (region, ops) = cursor_at(texture.clone(), x, y);
            frame.draw_cursor(region, ops);
        }
        wait(&frame.finish(step.encode(), plan).expect("the frame"));
        images.push(read(&buffer));
        let report = env.device().memory_report().by_category;
        let count = |category| {
            report
                .iter()
                .find(|(c, _, _)| *c == category)
                .map_or(0, |(_, count, _)| *count)
        };
        scene_images.push((
            count(MemoryCategory::SceneBuffer),
            count(MemoryCategory::CompositorTexture),
        ));
    }
    (images, scene_images)
}

/// M2's frames on the CPU: the cursor drawn into the scene after the background. The
/// frame without the cursor shows the background alone where it encodes, as a scene that
/// never held the cursor does.
fn reference_frames<I>(
    format: Fourcc,
    finish: impl Fn(RefFrame, &EncodeDamage, Option<&I>) -> I,
) -> Vec<I> {
    let texture = RefTexture {
        image: cursor_image(),
    };
    let mut images: Vec<I> = Vec::new();
    for step in steps() {
        let mut frame = RefFrame::new(W as u32, H as u32, format);
        for op in background(&[rect(0, 0, W, H)]) {
            frame.record(op);
        }
        if let Some((x, y)) = step.place {
            for op in cursor_at(texture.clone(), x, y).1 {
                frame.record(op);
            }
        }
        let image = finish(frame, &step.encode(), images.last());
        images.push(image);
    }
    images
}

/// SDR into XRGB8888 and ARGB8888: every frame within one code of M2's cursor drawn into
/// the scene, and the scene holds no cursor where it was.
#[test]
fn the_cursor_tile_matches_the_cursor_drawn_in_the_scene_in_sdr() {
    let env = GpuTestEnv::new("the_cursor_tile_matches_the_cursor_drawn_in_the_scene_in_sdr");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut failures = Vec::new();
    for format in [Fourcc::XRGB8888, Fourcc::ARGB8888] {
        let (actual, _) = gpu_frames(&env, &mut renderer, format, &sdr(), |b| {
            target_image(&second, b)
        });
        let expected = reference_frames(format, |frame, encode, previous: Option<&Image8>| {
            frame.finish(encode, previous)
        });
        for (index, (e, a)) in expected.iter().zip(&actual).enumerate() {
            let name = format!("{format:?} frame {index}");
            failures.extend(check_within(&env, &name, e, a, PLUS_MINUS_1).err());
        }
    }
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}

/// HDR10 (PQ, SDR white at 203 cd/m²) into XRGB2101010: every frame within one code of
/// M2's cursor drawn into the scene; the cursor's white is the SDR white. The tile is one
/// CompositorTexture image beside the cursor's texture, made once for a cursor that keeps
/// its size; the scene is one SceneBuffer image.
#[test]
fn the_cursor_tile_matches_the_cursor_drawn_in_the_scene_in_hdr() {
    let env = GpuTestEnv::new("the_cursor_tile_matches_the_cursor_drawn_in_the_scene_in_hdr");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let plan = hdr10();
    let format = Fourcc::XRGB2101010;
    let (actual, scene_images) = gpu_frames(&env, &mut renderer, format, &plan, |b| {
        target_image10(&second, b)
    });
    assert_eq!(
        scene_images,
        [(1, 2); 4],
        "the scene; the cursor's texture and its tile"
    );
    let expected = reference_frames(format, |frame, encode, previous: Option<&Image10>| {
        frame.finish_10bit(&plan, encode, previous)
    });
    let mut failures = Vec::new();
    for (index, (e, a)) in expected.iter().zip(&actual).enumerate() {
        let name = format!("PQ frame {index}");
        failures.extend(check10(&env, &name, e, a, |x, y| format!("{x},{y}")).err());
    }
    let (x, y) = PLACES[0];
    let white = actual[0].rgba((x + 2) as u32, (y + 2) as u32);
    assert_eq!(white[..3], [594; 3], "the cursor's white is PQ(203 cd/m²)");
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}

/// ADR-010's 結果 (the tile's cost is measured in C0): cursor-only moves of a 48x48 cursor on
/// DP-2's 3840x2160 PQ output, the background redrawn and encoded in the cursor's old and new
/// rectangles, alternately with the cursor in its tile and drawn into the scene as M2 did.
/// The GPU time of each frame's scene passes (the cursor pass counts with them) and encode
/// goes to `cursor-cost.txt` in the test's artifact directory; the test asserts only that
/// every frame was measured.
#[test]
fn the_cost_of_the_cursor_tile_is_measured() {
    const FRAMES: usize = 40;
    const EDGE: i32 = 48;
    let env = GpuTestEnv::new("the_cost_of_the_cursor_tile_is_measured");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let (w, h) = (3840, 2160);
    let image = cursor_image_of(EDGE as u32);
    let texture = renderer
        .compositor_texture(
            ShmFormat::Argb8888,
            buffer_size(EDGE, EDGE),
            image.stride,
            &image.bytes,
        )
        .expect("the cursor's texture");
    let buffer = env.buffers().allocate(
        w as u32,
        h as u32,
        Fourcc::XRGB2101010,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(w, h)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let plan = hdr10();
    let place = |i: usize| {
        let x = 100 + (i as i32 * 7) % 400;
        rect(x, 300, x + EDGE, 300 + EDGE)
    };
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    for op in background(&[rect(0, 0, w, h)]) {
        frame.record(op);
    }
    wait(
        &frame
            .finish(EncodeDamage::Full, &plan)
            .expect("the first frame"),
    );
    let mut times: [Vec<std::time::Duration>; 4] = Default::default();
    for i in 1..=2 * FRAMES {
        let (old, new) = (place(i - 1), place(i));
        let tile = i % 2 == 0;
        let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
        for op in background(&[old, new]) {
            frame.record(op);
        }
        let ops = vec![DrawOp::Texture {
            tex: texture.clone(),
            draw: one_to_one(EDGE, EDGE, new),
            damage: vec![new],
            blend: true,
        }];
        if tile {
            frame.draw_cursor(new, ops);
        } else {
            for op in ops {
                frame.record(op);
            }
        }
        let fence = frame
            .finish(EncodeDamage::Partial(vec![old, new]), &plan)
            .expect("a frame");
        wait(&fence);
        let koke_render::FrameTimes::Measured(t) = renderer.frame_times(fence.point()) else {
            panic!("frame {i}: {:?}", renderer.frame_times(fence.point()));
        };
        let k = if tile { 0 } else { 2 };
        times[k].push(t.scene);
        times[k + 1].push(t.encode);
    }
    let names = [
        "tile: scene and cursor passes",
        "tile: encode",
        "M2 (cursor in the scene): scene passes",
        "M2 (cursor in the scene): encode",
    ];
    let report: String = names
        .iter()
        .zip(&times)
        .map(|(name, t)| {
            let spread = super::timing::Spread::of(t).expect("measured frames");
            format!("{name}: {spread}\n")
        })
        .collect();
    print!("{report}");
    let path = env.artifact_dir().join("cursor-cost.txt");
    std::fs::write(&path, &report).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    drop((texture, scene, backdrops, target, buffer, renderer));
    env.finish();
}
