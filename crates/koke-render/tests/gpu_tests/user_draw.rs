// SPDX-License-Identifier: GPL-3.0-or-later
//! G3's user draw (m7-plan 4.7, ABI v1): a tiny user shader (`user/mix.frag`, glslc -O0)
//! checked into a `ValidatedSpirv` and made into a pipeline as the renderer makes its own
//! (the key's vertex stage, the scene's format, premultiplied over, the vertex stage's
//! geometry), looked up by the frame through `FrameRecorder::user_pipelines`: it draws the
//! window times `p[0]`, plus binding 1 (the old content's texture, or the transparent 1×1
//! image), plus `p[1]` times the effect's time; without a ready pipeline the frame draws the
//! window's built-in plane. Each submission is a few draws on 48×32 pixels (far under 200 ms).

use std::sync::Arc;

use koke_geom::{Affine2, Rect};
use koke_gpu::spirv_bounds::Allowance;
use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice};
use koke_gpu::{Fourcc, Pipeline, PipelineDesc};
use koke_render::ops::{
    CornerRadii, DrawOp, Filter, PlaneDraw, PlanePlace, Premultiplied, Sampling, UserDraw,
    UserSecond, UserSurface, UserValues,
};
use koke_render::reference::Image8;
use koke_render::{
    Backdrops, EncodeDamage, Renderer, ShmFormat, Texture, UserDrawKey, UserPipeline,
    UserPipelineLookup, UserVertex, ValidatedSpirv,
};

use super::support::{CLEAR_8BIT, buffer_size, frame_size, full, sdr, target_image, wait};

const SCENE: (i32, i32) = (48, 32);
/// The window: 16×16 at (16, 8), a logical 16×16 at scale 1.
const WINDOW: (f64, f64, f64) = (16.0, 8.0, 16.0);

fn words() -> Arc<[u32]> {
    words_of(include_bytes!("user/mix.frag.spv"))
}

fn words_of(spv: &[u8]) -> Arc<[u32]> {
    spv.as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect()
}

/// The test's table: one pipeline.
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
            // The common budget's cost; JOIN's table carries the checker's (G5).
            cost: koke_render::UserShaderCost {
                instructions: 16,
                samples: 2,
            },
        })
    }
}

fn table(env: &GpuTestEnv) -> Table {
    table_of(env, words())
}

fn table_of(env: &GpuTestEnv, words: Arc<[u32]>) -> Table {
    let shader = ValidatedSpirv::new(words, UserVertex::Plane, Allowance { demote: false }, true)
        .expect("mix.frag is within the bounds of a window plane");
    let key = UserDrawKey {
        shader: [7; 32],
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

fn solid(renderer: &mut Renderer, [r, g, b, a]: [u8; 4]) -> Texture {
    let image = Image8::from_fn(16, 16, Fourcc::ARGB8888, |_, _| [r, g, b, a]);
    renderer
        .texture_from_pixels(
            ShmFormat::Argb8888,
            buffer_size(16, 16),
            image.stride,
            &image.bytes,
        )
        .expect("a texture")
}

/// The window's plane: its units are its logical px, mapped onto the scene.
fn plane() -> PlaneDraw {
    let (x, y, side) = WINDOW;
    PlaneDraw {
        sampling: Sampling {
            src: Rect::from_edges(0.0, 0.0, 16.0, 16.0).unwrap(),
            uv_transform: koke_geom::Transform::Normal,
            y_invert: false,
        },
        place: PlanePlace {
            plane: Rect::from_edges(0.0, 0.0, side, side).unwrap(),
            transform: Affine2::translation(x, y).homography(),
            radii: CornerRadii([0.0; 4]),
        },
        tint: Premultiplied([1.0; 4]),
        filter: Filter::Nearest,
        color: Default::default(),
    }
}

fn user(key: UserDrawKey, tex: Texture, second: UserSecond<Texture>) -> DrawOp<Texture> {
    DrawOp::User {
        tex,
        second,
        draw: UserDraw {
            pipeline: key,
            surface: UserSurface::Plane(plane()),
            time: 0.5,
            scale: 1.0,
            size: [16.0, 16.0, 16.0, 16.0],
            values: UserValues::packed(
                &[0.5, 0.5, 0.5, 0.5],
                &[0.2, 0.2, 0.2, 0.0],
                UserVertex::Plane,
            )
            .expect("8 values"),
        },
        damage: vec![full(SCENE.0, SCENE.1)],
    }
}

/// The image of `ops` over the background, through `users` if given.
fn draw(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    users: Option<&dyn UserPipelineLookup>,
    ops: Vec<DrawOp<Texture>>,
) -> Image8 {
    let (w, h) = SCENE;
    let buffer = env.buffers().allocate_default(
        env.device(),
        w.unsigned_abs(),
        h.unsigned_abs(),
        Fourcc::ARGB8888,
        GbmUsage::Rendering,
    );
    let target = super::import_target(renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(w, h)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    if let Some(users) = users {
        frame.user_pipelines(users);
    }
    frame.record(DrawOp::Clear {
        color: CLEAR_8BIT,
        at: vec![full(w, h)],
    });
    for op in ops {
        frame.record(op);
    }
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
    target_image(second, &buffer)
}

/// The window's pixels well inside its plane (the user's shader covers no edge).
fn inside(image: &Image8) -> Vec<[u8; 4]> {
    let mut pixels = Vec::new();
    for y in 10..22 {
        for x in 18..30 {
            pixels.push(image.rgba(x, y));
        }
    }
    pixels
}

fn within(actual: &[[u8; 4]], expected: &[[u8; 4]], codes: u8) -> Result<(), String> {
    for (n, (a, e)) in actual.iter().zip(expected).enumerate() {
        if a.iter().zip(e).any(|(a, e)| a.abs_diff(*e) > codes) {
            return Err(format!("pixel {n}: {a:?}, expected {e:?} within {codes}"));
        }
    }
    Ok(())
}

/// The user's shader draws `window · p[0] + binding 1 + p[1] · time`: with the old content at
/// binding 1, and with nothing there (the transparent 1×1 image), each within ±2 codes of
/// the same color drawn as a solid (m7-plan 7's tolerance of a sample shader).
#[test]
fn a_user_shader_draws_the_window_with_its_values_and_binding_1() {
    let env = GpuTestEnv::new("a_user_shader_draws_the_window_with_its_values_and_binding_1");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let window = solid(&mut renderer, [64, 128, 192, 255]);
    let old = solid(&mut renderer, [32, 16, 8, 128]);
    renderer.flush_uploads().expect("the uploads");
    let table = table(&env);
    assert_eq!(
        table.samples,
        [true, true],
        "mix.frag samples both bindings"
    );
    let solid_of = |rgba: [f32; 4]| DrawOp::Solid {
        dst: full(SCENE.0, SCENE.1),
        damage: vec![full(SCENE.0, SCENE.1)],
        color: Premultiplied(rgba),
    };
    let code = |c: u8| f32::from(c) / 255.0;
    let mix = |w: [u8; 4], o: Option<[u8; 4]>| -> [f32; 4] {
        let added = [0.1, 0.1, 0.1, 0.0];
        std::array::from_fn(|i| code(w[i]) * 0.5 + o.map_or(0.0, |o| code(o[i])) + added[i])
    };
    for (what, binding_1, expected) in [
        (
            "the old content",
            UserSecond::Texture(old.clone()),
            mix([64, 128, 192, 255], Some([32, 16, 8, 128])),
        ),
        ("nothing", UserSecond::Clear, mix([64, 128, 192, 255], None)),
    ] {
        let drawn = draw(
            &env,
            &second,
            &mut renderer,
            Some(&table),
            vec![user(table.key, window.clone(), binding_1)],
        );
        let reference = draw(&env, &second, &mut renderer, None, vec![solid_of(expected)]);
        if let Err(e) = within(&inside(&drawn), &inside(&reference), 2) {
            panic!("binding 1 of {what}: {e}");
        }
    }
    drop((window, old, table, renderer));
    env.finish();
}

/// Without a ready pipeline (no lookup, or one that does not hold the key) the frame draws
/// the window's built-in plane: the same image as the plane drawn alone.
#[test]
fn without_a_ready_pipeline_a_user_draw_draws_the_windows_plane() {
    let env = GpuTestEnv::new("without_a_ready_pipeline_a_user_draw_draws_the_windows_plane");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let window = solid(&mut renderer, [64, 128, 192, 255]);
    renderer.flush_uploads().expect("the uploads");
    let table = table(&env);
    let plain = draw(
        &env,
        &second,
        &mut renderer,
        None,
        vec![DrawOp::Plane {
            tex: window.clone(),
            draw: plane(),
            damage: vec![full(SCENE.0, SCENE.1)],
        }],
    );
    let other = UserDrawKey {
        shader: [8; 32],
        ..table.key
    };
    for (what, users, key) in [
        ("no lookup", None, table.key),
        (
            "another key",
            Some(&table as &dyn UserPipelineLookup),
            other,
        ),
    ] {
        let drawn = draw(
            &env,
            &second,
            &mut renderer,
            users,
            vec![user(key, window.clone(), UserSecond::Clear)],
        );
        assert!(drawn.bytes == plain.bytes, "{what}: not the plane");
    }
    drop((window, table, renderer));
    env.finish();
}

/// CX15-1: a user's pipeline, built as kokeWM builds it (compiled into a blob, then built
/// from the blob off the device's thread and adopted), bounds its image accesses: texel
/// fetches far past the window's size, at negative coordinates and at a level it does not
/// have read transparent 0 (`user/fetch.frag`, glslc -O0), so the draw is `p[0]` alone, the
/// same image as `p[0]` drawn as a solid.
#[test]
fn a_user_pipelines_texel_fetches_out_of_bounds_read_transparent_0() {
    let env = GpuTestEnv::new("a_user_pipelines_texel_fetches_out_of_bounds_read_transparent_0");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let window = solid(&mut renderer, [64, 128, 192, 255]);
    renderer.flush_uploads().expect("the uploads");
    let shader = ValidatedSpirv::new(
        words_of(include_bytes!("user/fetch.frag.spv")),
        UserVertex::Plane,
        Allowance { demote: false },
        true,
    )
    .expect("fetch.frag is within the bounds of a window plane");
    let key = UserDrawKey {
        shader: [9; 32],
        vertex: UserVertex::Plane,
    };
    let (vertex, fragment) = shader.shaders();
    let desc = PipelineDesc {
        vertex,
        fragment,
        target: UserDrawKey::TARGET,
        blend: UserDrawKey::BLEND,
        geometry: key.geometry(),
    };
    let builder = env.device().pipeline_builder();
    let built = std::thread::scope(|s| {
        s.spawn(|| {
            let blob = builder.compile(&desc).expect("a cold compile");
            builder.build(&desc, &blob).expect("built from its blob")
        })
        .join()
    })
    .expect("the building thread");
    let table = Table {
        key,
        pipeline: env.device().adopt(built).expect("adopted"),
        samples: shader.checked().samples_bindings,
    };
    let p0 = [0.0, 0.5, 0.0, 0.5];
    let far = 536_870_912.0;
    let DrawOp::User {
        tex,
        damage,
        draw: mut fetch,
        ..
    } = user(key, window.clone(), UserSecond::Clear)
    else {
        unreachable!("a user draw");
    };
    fetch.values = UserValues::packed(
        &[p0[0], p0[1], p0[2], p0[3], far, far, -5.0, -9.0],
        &[7.0, 0.0, 0.0, 0.0],
        UserVertex::Plane,
    )
    .expect("12 values");
    let fetched = draw(
        &env,
        &second,
        &mut renderer,
        Some(&table),
        vec![DrawOp::User {
            tex,
            second: UserSecond::Clear,
            draw: fetch,
            damage,
        }],
    );
    let reference = draw(
        &env,
        &second,
        &mut renderer,
        None,
        vec![DrawOp::Solid {
            dst: full(SCENE.0, SCENE.1),
            damage: vec![full(SCENE.0, SCENE.1)],
            color: Premultiplied(p0),
        }],
    );
    if let Err(e) = within(&inside(&fetched), &inside(&reference), 2) {
        panic!("out-of-bounds fetches: {e}");
    }
    drop((window, table, renderer));
    env.finish();
}

/// Wave G's JOIN (found by its end-to-end test): a user's shader that declares no push block,
/// or a shorter one than ABI v1's 256 bytes, draws: the frame pushes no more than its
/// pipeline takes (`user/solid.frag`: one opaque magenta, no push block).
#[test]
fn a_user_shader_without_the_whole_push_block_draws() {
    let env = GpuTestEnv::new("a_user_shader_without_the_whole_push_block_draws");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let window = solid(&mut renderer, [64, 128, 192, 255]);
    renderer.flush_uploads().expect("the uploads");
    let table = table_of(&env, words_of(include_bytes!("user/solid.frag.spv")));
    let drawn = draw(
        &env,
        &second,
        &mut renderer,
        Some(&table),
        vec![user(table.key, window.clone(), UserSecond::Clear)],
    );
    let magenta = [[255, 0, 255, 255]; 144];
    if let Err(e) = within(&inside(&drawn), &magenta, 2) {
        panic!("{e}");
    }
    drop((window, table, renderer));
    env.finish();
}

/// G5's marks (J-7198) around each run of user draws must leave a frame of many glasses and
/// the common budget's 8 user draws timed: the submission's timestamp range is not to
/// overflow (an overflowed submission has no times at all, and the user watch, the effects'
/// monitor and the scheduler see nothing of it). Each window here: a glass of its own batch,
/// its glass draw, a user draw and a solid over it (48×32 pixels).
#[test]
fn a_frame_of_eight_user_draws_between_glasses_stays_timed() {
    use koke_geom::Homography;
    use koke_render::FrameTimes;
    use koke_render::ops::{BlurFilter, Glass, GlassId, RoundedRect};

    let env = GpuTestEnv::new("a_frame_of_eight_user_draws_between_glasses_stays_timed");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let window = solid(&mut renderer, [64, 128, 192, 255]);
    renderer.flush_uploads().expect("the uploads");
    let table = table(&env);
    let (w, h) = SCENE;
    let mut scene = renderer.create_scene(frame_size(w, h)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.offscreen_frame(&mut scene, &mut backdrops);
    frame.user_pipelines(&table);
    frame.record(DrawOp::Clear {
        color: CLEAR_8BIT,
        at: vec![full(w, h)],
    });
    let region = Rect::from_edges(12, 4, 36, 28).unwrap();
    for i in 0..8 {
        let glass = Glass {
            id: GlassId(i + 1),
            context: 0,
            region,
            filter: BlurFilter::new(4.0),
        };
        let key = frame.glass(&glass, &[full(w, h)]);
        frame.record(DrawOp::Glass {
            key,
            shape: RoundedRect {
                rect: region.to_f64(),
                radii: CornerRadii([0.0; 4]),
            },
            map: Homography::identity(),
            clip: None,
            damage: vec![region],
        });
        frame.record(user(table.key, window.clone(), UserSecond::Clear));
        frame.record(DrawOp::Solid {
            dst: region,
            damage: vec![region],
            color: Premultiplied([0.1, 0.1, 0.1, 0.1]),
        });
    }
    let encoded = frame
        .finish_with(EncodeDamage::Full, &sdr(), &[])
        .expect("the frame");
    wait(&encoded.fence);
    renderer.gpu().maintain().expect("the device lives");
    let times = renderer.frame_times(encoded.fence.point());
    let FrameTimes::Measured(times) = times else {
        panic!("the frame's times: {times:?}");
    };
    assert!(times.user.is_some(), "{times:?}");
    assert!(times.blur.is_some(), "{times:?}");
    drop((window, table, scene, backdrops, renderer));
    env.finish();
}

/// CX15-3: a frame of more glass batches than the submission has marks for keeps its user
/// draws timed: the marks of the glass passes fold into fewer sections once only the user
/// draws' reserved queries are left, and the frame's times (the user time among them) are
/// still measured. 40 glasses of their own batches (2 marks or more each), then a user draw.
#[test]
fn a_frame_of_more_glass_batches_than_marks_keeps_its_user_time() {
    use koke_geom::Homography;
    use koke_render::FrameTimes;
    use koke_render::ops::{BlurFilter, Glass, GlassId, RoundedRect};

    let env = GpuTestEnv::new("a_frame_of_more_glass_batches_than_marks_keeps_its_user_time");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let window = solid(&mut renderer, [64, 128, 192, 255]);
    renderer.flush_uploads().expect("the uploads");
    let table = table(&env);
    let (w, h) = SCENE;
    let mut scene = renderer.create_scene(frame_size(w, h)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.offscreen_frame(&mut scene, &mut backdrops);
    frame.user_pipelines(&table);
    frame.record(DrawOp::Clear {
        color: CLEAR_8BIT,
        at: vec![full(w, h)],
    });
    let region = Rect::from_edges(12, 4, 36, 28).unwrap();
    for i in 0..40 {
        let glass = Glass {
            id: GlassId(i + 1),
            context: 0,
            region,
            filter: BlurFilter::new(4.0),
        };
        let key = frame.glass(&glass, &[full(w, h)]);
        frame.record(DrawOp::Glass {
            key,
            shape: RoundedRect {
                rect: region.to_f64(),
                radii: CornerRadii([0.0; 4]),
            },
            map: Homography::identity(),
            clip: None,
            damage: vec![region],
        });
        frame.record(DrawOp::Solid {
            dst: region,
            damage: vec![region],
            color: Premultiplied([0.1, 0.1, 0.1, 0.1]),
        });
    }
    frame.record(user(table.key, window.clone(), UserSecond::Clear));
    let encoded = frame
        .finish_with(EncodeDamage::Full, &sdr(), &[])
        .expect("the frame");
    wait(&encoded.fence);
    renderer.gpu().maintain().expect("the device lives");
    let times = renderer.frame_times(encoded.fence.point());
    let FrameTimes::Measured(times) = times else {
        panic!("the frame's times: {times:?}");
    };
    assert!(times.user.is_some(), "{times:?}");
    assert!(times.blur.is_some(), "{times:?}");
    drop((window, table, scene, backdrops, renderer));
    env.finish();
}

/// The test's table of `solid.frag` (one opaque magenta) whose shader costs `cost`.
struct Costed(Table, koke_render::UserShaderCost);

impl UserPipelineLookup for Costed {
    fn pipeline(&self, key: &UserDrawKey) -> Option<UserPipeline<'_>> {
        self.0.pipeline(key).map(|user| UserPipeline {
            cost: self.1,
            ..user
        })
    }
}

/// A user draw of `solid.frag` on a window of `side` px at (`x`, `y`), damaged in full over a
/// scene of `w`×`h`.
fn solid_at(
    key: UserDrawKey,
    tex: Texture,
    (x, y, side): (f64, f64, f64),
    (w, h): (i32, i32),
) -> DrawOp<Texture> {
    let DrawOp::User { mut draw, .. } = user(key, tex.clone(), UserSecond::Clear) else {
        unreachable!("a user draw");
    };
    let UserSurface::Plane(plane) = &mut draw.surface else {
        unreachable!("a plane");
    };
    plane.place.plane = Rect::from_edges(0.0, 0.0, side, side).unwrap();
    plane.place.transform = Affine2::translation(x, y).homography();
    plane.sampling.src = Rect::from_edges(0.0, 0.0, 16.0, 16.0).unwrap();
    DrawOp::User {
        tex,
        second: UserSecond::Clear,
        draw,
        damage: vec![full(w, h)],
    }
}

/// The image of `ops` on an output of `size` through `users`: one output's frame, with its own
/// common budget.
fn output_frame(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    users: &dyn UserPipelineLookup,
    (w, h): (i32, i32),
    ops: Vec<DrawOp<Texture>>,
) -> Image8 {
    let buffer = env.buffers().allocate_default(
        env.device(),
        w.unsigned_abs(),
        h.unsigned_abs(),
        Fourcc::ARGB8888,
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
    for op in ops {
        frame.record(op);
    }
    wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
    target_image(second, &buffer)
}

fn is_magenta([r, g, b, _]: [u8; 4]) -> bool {
    r > 250 && g < 5 && b > 250
}

/// G5's gate (m7-plan 4.7's common budget, choice (c)): each output's frame keeps its own
/// ledger. On two outputs of different sizes the same nine small user draws each draw their
/// shader eight times and their fallback (the window's plane) the ninth time; on one output
/// the draws past three times its area fall back, and on the other the draws past the weight of
/// 6×10⁹ (area × (N + 16·S), N and S as the lookup gives them). Tiny frames (at most 64×40).
#[test]
fn the_common_budget_holds_each_output_frame_to_its_own_ledger() {
    let env = GpuTestEnv::new("the_common_budget_holds_each_output_frame_to_its_own_ledger");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let window = solid(&mut renderer, [64, 128, 192, 255]);
    renderer.flush_uploads().expect("the uploads");
    let small = koke_render::UserShaderCost {
        instructions: 16,
        samples: 1,
    };
    let table = Costed(
        table_of(&env, words_of(include_bytes!("user/solid.frag.spv"))),
        small,
    );
    let key = table.0.key;
    // Nine windows of 4×4 px, 8 px apart: their middles.
    let spots: Vec<(f64, f64)> = (0..9)
        .map(|i| (2.0 + 8.0 * f64::from(i % 6), 2.0 + 16.0 * f64::from(i / 6)))
        .collect();
    for size in [(48, 32), (64, 40)] {
        let ops = spots
            .iter()
            .map(|&(x, y)| solid_at(key, window.clone(), (x, y, 4.0), size))
            .collect();
        let image = output_frame(&env, &second, &mut renderer, &table, size, ops);
        let drawn: Vec<bool> = spots
            .iter()
            .map(|&(x, y)| is_magenta(image.rgba(x as u32 + 2, y as u32 + 2)))
            .collect();
        assert_eq!(
            drawn,
            [true, true, true, true, true, true, true, true, false],
            "the output of {size:?}: eight draws, the ninth its fallback"
        );
        let (x, y) = spots[8];
        let fallback = image.rgba(x as u32 + 2, y as u32 + 2);
        assert!(
            within(&[fallback], &[[64, 128, 192, 255]], 2).is_ok(),
            "{fallback:?}"
        );
    }

    // The area: three draws over the whole 48×32 output (each counted within the output) fill
    // three times its area; a small one past it falls back.
    let size = (48, 32);
    let whole = (0.0, 0.0, 48.0);
    let ops = vec![
        solid_at(key, window.clone(), whole, size),
        solid_at(key, window.clone(), whole, size),
        solid_at(key, window.clone(), whole, size),
        solid_at(key, window.clone(), (40.0, 20.0, 4.0), size),
    ];
    let image = output_frame(&env, &second, &mut renderer, &table, size, ops);
    assert!(is_magenta(image.rgba(4, 4)), "the three whole draws");
    assert!(!is_magenta(image.rgba(42, 22)), "past three times the area");

    // The weight: a shader of N = 10⁸ on a draw of 6×6 px counted weighs 3.6×10⁹: one draws,
    // the second (7.2×10⁹ in all) falls back, on another output's frame of its own.
    let heavy = Costed(
        table_of(&env, words_of(include_bytes!("user/solid.frag.spv"))),
        koke_render::UserShaderCost {
            instructions: 100_000_000,
            samples: 0,
        },
    );
    let size = (64, 40);
    let ops = vec![
        solid_at(key, window.clone(), (2.0, 2.0, 4.0), size),
        solid_at(key, window.clone(), (10.0, 2.0, 4.0), size),
    ];
    let image = output_frame(&env, &second, &mut renderer, &heavy, size, ops);
    assert!(is_magenta(image.rgba(4, 4)), "the first within the weight");
    assert!(!is_magenta(image.rgba(12, 4)), "the second past the weight");
    drop((window, table, heavy, renderer));
    env.finish();
}

/// The whole 48×32 layer `layer` drawn 1:1 over the scene.
fn layer_shown(layer: &Texture) -> DrawOp<Texture> {
    let whole = full(SCENE.0, SCENE.1);
    DrawOp::Texture {
        tex: layer.clone(),
        draw: koke_render::ops::TextureDraw {
            src: Rect::from_edges(0.0, 0.0, 48.0, 32.0).unwrap(),
            dst: whole,
            uv_transform: koke_geom::Transform::Normal,
            y_invert: false,
            alpha: 1.0,
            filter: Filter::Nearest,
            color: Default::default(),
            added_rows: 0,
        },
        damage: vec![whole],
        blend: true,
    }
}

/// J-7313 (choice (d) of J-7251): a window effect's user draw on an offscreen layer (a bent
/// window, an offscreen layer) draws with the user's pipeline, binding 1 the transparent image,
/// when the frame whose submission records the layer holds its pipeline: the layer shows the
/// same as the user draw on the scene. A submission without a frame (a flush of the uploads)
/// draws its fallback (the window's plane), and the user draws on the layer are timed apart.
#[test]
fn a_user_draw_on_a_layer_draws_its_shader_in_a_frame() {
    use koke_render::{FrameTimes, OffscreenKind};

    let env = GpuTestEnv::new("a_user_draw_on_a_layer_draws_its_shader_in_a_frame");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let window = solid(&mut renderer, [64, 128, 192, 255]);
    renderer.flush_uploads().expect("the uploads");
    let table = table(&env);
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(SCENE.0, SCENE.1))
        .expect("a layer");
    let on_scene = draw(
        &env,
        &second,
        &mut renderer,
        Some(&table),
        vec![user(table.key, window.clone(), UserSecond::Clear)],
    );

    renderer
        .draw_layer(
            &layer,
            vec![user(table.key, window.clone(), UserSecond::Clear)],
        )
        .expect("the layer");
    let (w, h) = SCENE;
    let buffer = env.buffers().allocate_default(
        env.device(),
        w.unsigned_abs(),
        h.unsigned_abs(),
        Fourcc::ARGB8888,
        GbmUsage::Rendering,
    );
    let target = super::import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(w, h)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.user_pipelines(&table);
    frame.record(DrawOp::Clear {
        color: CLEAR_8BIT,
        at: vec![full(w, h)],
    });
    frame.record(layer_shown(&layer));
    let encoded = frame.finish(EncodeDamage::Full, &sdr()).expect("the frame");
    wait(&encoded);
    renderer.gpu().maintain().expect("the device lives");
    if let FrameTimes::Measured(times) = renderer.frame_times(encoded.point()) {
        assert!(
            times.user.is_some(),
            "the layer's user draw is timed apart: {times:?}"
        );
    }
    let on_layer = target_image(&second, &buffer);
    if let Err(e) = within(&inside(&on_layer), &inside(&on_scene), 2) {
        panic!("the layer draws the user's shader: {e}");
    }

    let plain = draw(
        &env,
        &second,
        &mut renderer,
        None,
        vec![DrawOp::Plane {
            tex: window.clone(),
            draw: plane(),
            damage: vec![full(SCENE.0, SCENE.1)],
        }],
    );
    renderer
        .draw_layer(
            &layer,
            vec![user(table.key, window.clone(), UserSecond::Clear)],
        )
        .expect("the layer again");
    wait(
        &renderer
            .flush_uploads()
            .expect("the flush")
            .expect("the layer"),
    );
    let flushed = draw(
        &env,
        &second,
        &mut renderer,
        Some(&table),
        vec![layer_shown(&layer)],
    );
    if let Err(e) = within(&inside(&flushed), &inside(&plain), 2) {
        panic!("without a frame the layer draws the plane: {e}");
    }
    drop((window, table, layer, scene, backdrops, target, renderer));
    env.finish();
}

/// CP-M7-5, the seam of J-7397 and J-7313: a user draw on a layer that the frame's budget
/// lets through comes back in `Encoded::user_drawn`, as the scene's do, so that the app's
/// trials and watch see a shader the frame drew on a layer alone.
#[test]
fn a_layer_user_draw_the_budget_lets_through_comes_back_as_drawn() {
    use koke_render::OffscreenKind;

    let env = GpuTestEnv::new("a_layer_user_draw_the_budget_lets_through_comes_back_as_drawn");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let window = solid(&mut renderer, [64, 128, 192, 255]);
    renderer.flush_uploads().expect("the uploads");
    let table = table(&env);
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(SCENE.0, SCENE.1))
        .expect("a layer");
    renderer
        .draw_layer(
            &layer,
            vec![user(table.key, window.clone(), UserSecond::Clear)],
        )
        .expect("the layer");
    let (w, h) = SCENE;
    let buffer = env.buffers().allocate_default(
        env.device(),
        w.unsigned_abs(),
        h.unsigned_abs(),
        Fourcc::ARGB8888,
        GbmUsage::Rendering,
    );
    let target = super::import_target(&renderer, &buffer);
    let mut scene = renderer.create_scene(frame_size(w, h)).expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    frame.user_pipelines(&table);
    frame.record(DrawOp::Clear {
        color: CLEAR_8BIT,
        at: vec![full(w, h)],
    });
    frame.record(layer_shown(&layer));
    let encoded = frame
        .finish_with(EncodeDamage::Full, &sdr(), &[])
        .expect("the frame");
    wait(&encoded.fence);
    assert_eq!(
        encoded.user_drawn,
        [table.key],
        "the shader drawn on the layer alone is drawn"
    );
    drop((window, table, layer, scene, backdrops, target, renderer));
    env.finish();
}

/// J-7313: the user draws on a layer that a frame's submission records count in that frame's
/// common budget, before the frame's own user draws: eight on the layer leave the frame's
/// ninth (on the scene) its fallback.
#[test]
fn user_draws_on_a_layer_count_in_the_frames_common_budget() {
    use koke_render::OffscreenKind;

    let env = GpuTestEnv::new("user_draws_on_a_layer_count_in_the_frames_common_budget");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let window = solid(&mut renderer, [64, 128, 192, 255]);
    renderer.flush_uploads().expect("the uploads");
    let table = Costed(
        table_of(&env, words_of(include_bytes!("user/solid.frag.spv"))),
        koke_render::UserShaderCost {
            instructions: 16,
            samples: 1,
        },
    );
    let key = table.0.key;
    let size = SCENE;
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(size.0, size.1))
        .expect("a layer");
    // Eight windows of 4×4 px on the layer's top row, one on the scene's bottom row.
    let on_layer: Vec<DrawOp<Texture>> = (0..8)
        .map(|i| {
            solid_at(
                key,
                window.clone(),
                (2.0 + 6.0 * f64::from(i), 2.0, 4.0),
                size,
            )
        })
        .collect();
    renderer.draw_layer(&layer, on_layer).expect("the layer");
    let ninth = solid_at(key, window.clone(), (2.0, 20.0, 4.0), size);
    let image = output_frame(
        &env,
        &second,
        &mut renderer,
        &table,
        size,
        vec![layer_shown(&layer), ninth],
    );
    let drawn: Vec<bool> = (0..8)
        .map(|i| is_magenta(image.rgba(4 + 6 * i, 4)))
        .collect();
    assert_eq!(drawn, [true; 8], "the layer's eight draw their shader");
    let fallback = image.rgba(4, 22);
    assert!(
        !is_magenta(fallback) && within(&[fallback], &[[64, 128, 192, 255]], 2).is_ok(),
        "the frame's ninth draws its fallback: {fallback:?}"
    );
    drop((window, table, layer, renderer));
    env.finish();
}

/// CP-M7-5 verify (J-7313, J-7431): a layer's user draw that the frame recording the layer
/// cannot draw (its lookup holds no pipeline of the draw's key) draws its fallback, the
/// window's plane, rather than nothing; and one that a failed frame resolved (its pipeline
/// held, its budget admitting it) draws its fallback when a submission without a frame (a
/// flush of the uploads) records the layer next.
#[test]
fn a_layer_user_draw_its_frame_cannot_draw_draws_its_fallback() {
    use koke_render::{EncodeDest, EncodeTarget, OffscreenKind};

    let env = GpuTestEnv::new("a_layer_user_draw_its_frame_cannot_draw_draws_its_fallback");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let window = solid(&mut renderer, [64, 128, 192, 255]);
    renderer.flush_uploads().expect("the uploads");
    let table = table(&env);
    let mut other = table_of(&env, words());
    other.key.shader = [8; 32];
    let (w, h) = SCENE;
    let layer = renderer
        .lease_offscreen(OffscreenKind::Layer, buffer_size(w, h))
        .expect("a layer");
    let plain = draw(
        &env,
        &second,
        &mut renderer,
        None,
        vec![DrawOp::Plane {
            tex: window.clone(),
            draw: plane(),
            damage: vec![full(w, h)],
        }],
    );

    renderer
        .draw_layer(
            &layer,
            vec![user(table.key, window.clone(), UserSecond::Clear)],
        )
        .expect("the layer");
    let without = draw(
        &env,
        &second,
        &mut renderer,
        Some(&other),
        vec![layer_shown(&layer)],
    );
    if let Err(e) = within(&inside(&without), &inside(&plain), 2) {
        panic!("a frame without the pipeline: {e}");
    }

    renderer
        .draw_layer(
            &layer,
            vec![user(table.key, window.clone(), UserSecond::Clear)],
        )
        .expect("the layer again");
    let mut scene = renderer.create_scene(frame_size(w, h)).expect("a scene");
    let smaller = renderer
        .create_capture_image(frame_size(w / 2, h), Fourcc::XRGB8888)
        .expect("an image of another size");
    let mut backdrops = Backdrops::new();
    let mut failed = renderer.offscreen_frame(&mut scene, &mut backdrops);
    failed.user_pipelines(&table);
    failed.record(layer_shown(&layer));
    let refused = failed.finish_with(
        EncodeDamage::Full,
        &sdr(),
        &[EncodeTarget {
            dest: EncodeDest::Image(&smaller),
            damage: EncodeDamage::Full,
            color: sdr(),
            cursor: None,
            readback: None,
        }],
    );
    assert!(refused.is_err(), "the frame is refused");
    wait(
        &renderer
            .flush_uploads()
            .expect("the flush")
            .expect("the layer"),
    );
    let flushed = draw(
        &env,
        &second,
        &mut renderer,
        Some(&table),
        vec![layer_shown(&layer)],
    );
    if let Err(e) = within(&inside(&flushed), &inside(&plain), 2) {
        panic!("a flush after a failed frame: {e}");
    }
    drop((
        window, table, other, layer, scene, smaller, backdrops, renderer,
    ));
    env.finish();
}
