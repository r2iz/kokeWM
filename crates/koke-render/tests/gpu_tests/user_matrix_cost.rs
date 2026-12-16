// SPDX-License-Identifier: GPL-3.0-or-later
//! J-7205 (G5; m7-plan 4.7's 予算): whether G0's envelope, 0.65 ps per physical pixel and
//! weight unit with the weight `N + 16·S` (J-7199), covers the expanding instructions that G1
//! weighs, whose first weights (`MatrixInverse` 16, `Determinant` 4, matrix × matrix 8, outer
//! product 4, matrix × vector 2; J-7158) came from cold compile times, not GPU time. J-7205
//! found the envelope short of three of them; J-7355 raised those to `Determinant` 6, matrix ×
//! matrix 12 and matrix × vector 4 (the matrix × matrix chain went from 380 to 280 products to
//! stay within the weighted 4,096).
//!
//! The shaders are `user/matrix/*.frag.spv` (written by `user/matrix/gen.sh`: glslc -O0, the
//! checker's R2S, spirv-val): straight-line chains of one expanding instruction each, and a
//! control of G0's alu mix, on a plane as a user's window effect (ABI v1). Each is checked as
//! kokeWM checks a user's shader ([`ValidatedSpirv`]: its weighted count `N` and samples `S`)
//! and drawn through the product's frame path, so that its time is the frame's
//! `PassTimes::user` (the marks around the user draws, J-7198) and the common budget lets it
//! draw (the area is planned within the budget's weight).
//!
//! The measurement keeps the bounds of choice (f) of G's round 2 (round 1's): every shader is
//! probed on a small square first, each frame is planned from that to stay within
//! [`SUBMISSION_TARGET`] (rows of a 1929-wide window, at most its 1242), a frame over
//! [`STOP_AT`] or GPU work past [`GPU_CAP`] stops it, and it records the frames over
//! [`OVER_AT`]. `#[ignore]`d: run it alone through scripts/check-gpu.sh (`-p koke-render
//! --run-ignored only -E 'test(=user_matrix_cost::j7205_matrix_cost_at_window_area)'`); it
//! writes `j7205_matrix_cost.txt` to `KOKE_J7205_OUT` or the test's artifacts.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use koke_geom::{Affine2, Rect};
use koke_gpu::spirv_bounds::Allowance;
use koke_gpu::testing::GpuTestEnv;
use koke_gpu::{Pipeline, PipelineDesc, RenderFence};
use koke_render::ops::{
    CornerRadii, DrawOp, Filter, PlaneDraw, PlanePlace, Premultiplied, Sampling, UserDraw,
    UserSecond, UserSurface, UserValues,
};
use koke_render::{
    Backdrops, EncodeDamage, FrameTimes, Renderer, SceneBuffer, ShmFormat, Texture,
    UserBudgetLimits, UserDrawKey, UserPipeline, UserPipelineLookup, UserShaderCost, UserVertex,
    ValidatedSpirv,
};

use super::support::{buffer_size, frame_size, full, sdr, wait};
use super::timing::{Spread, describe_build};

/// DP-2's scene (3840x2160 at 1.5) and U8's window (1280x800 at 1.5 with WF's frame).
const SCENE: (i32, i32) = (3840, 2160);
const WINDOW: (u32, u32) = (1929, 1242);
/// G0's envelope: picoseconds per physical pixel and weight unit (J-7199).
const ENVELOPE_PS: f64 = 0.65;
/// What a sample weighs (J-7199).
const SAMPLE_WEIGHT: u32 = 16;

/// How long one frame is planned to take at most, under choice (f)'s about 50 ms.
const SUBMISSION_TARGET: Duration = Duration::from_millis(40);
const OVER_AT: Duration = Duration::from_millis(50);
const STOP_AT: Duration = Duration::from_millis(200);
/// The measurement's GPU work at most (choice (f): about 5 minutes).
const GPU_CAP: Duration = Duration::from_secs(300);
const MARGIN: f64 = 1.5;
const WARM_UP: usize = 2;
const REPETITIONS: usize = 5;
const PROBE: u32 = 128;
const HEAT: Duration = Duration::from_millis(300);

/// The expanding instruction a shader chains.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Expanding {
    Inverse,
    Determinant,
    MatrixTimesMatrix,
    OuterProduct,
    MatrixTimesVector,
}

impl Expanding {
    /// G1's weight of it (`spirv_bounds::ExpandingWeight`).
    fn weight(self) -> u32 {
        use koke_gpu::spirv_bounds::ExpandingWeight as W;
        match self {
            Self::Inverse => W::MatrixInverse,
            Self::Determinant => W::Determinant,
            Self::MatrixTimesMatrix => W::MatrixTimesMatrix,
            Self::OuterProduct => W::OuterProduct,
            Self::MatrixTimesVector => W::MatrixTimesVector,
        }
        .weight()
    }

    /// Whether the instruction `opcode` with `operands` is one.
    fn is(self, opcode: u16, operands: &[u32]) -> bool {
        const EXT_INST: u16 = 12;
        let glsl = |n| opcode == EXT_INST && operands.get(3) == Some(&n);
        match self {
            Self::Inverse => glsl(34),
            Self::Determinant => glsl(33),
            Self::MatrixTimesMatrix => opcode == 146,
            Self::OuterProduct => opcode == 147,
            Self::MatrixTimesVector => opcode == 145 || opcode == 144,
        }
    }
}

/// One measured shader: its module and the expanding instruction it chains (none: the control).
struct Shader {
    name: &'static str,
    bytes: &'static [u8],
    expanding: Option<Expanding>,
}

const SHADERS: [Shader; 6] = [
    Shader {
        name: "alu (control)",
        bytes: include_bytes!("user/matrix/alu.frag.spv"),
        expanding: None,
    },
    Shader {
        name: "inverse",
        bytes: include_bytes!("user/matrix/inverse.frag.spv"),
        expanding: Some(Expanding::Inverse),
    },
    Shader {
        name: "determinant",
        bytes: include_bytes!("user/matrix/determinant.frag.spv"),
        expanding: Some(Expanding::Determinant),
    },
    Shader {
        name: "matrix x matrix",
        bytes: include_bytes!("user/matrix/matmul.frag.spv"),
        expanding: Some(Expanding::MatrixTimesMatrix),
    },
    Shader {
        name: "outer product",
        bytes: include_bytes!("user/matrix/outer.frag.spv"),
        expanding: Some(Expanding::OuterProduct),
    },
    Shader {
        name: "matrix x vector",
        bytes: include_bytes!("user/matrix/matvec.frag.spv"),
        expanding: Some(Expanding::MatrixTimesVector),
    },
];

fn words(bytes: &[u8]) -> Arc<[u32]> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect()
}

/// How many instructions of `words` after the header are `expanding`.
fn count(words: &[u32], expanding: Expanding) -> u32 {
    let mut n = 0;
    let mut at = 5;
    while at < words.len() {
        let length = (words[at] >> 16) as usize;
        let opcode = (words[at] & 0xffff) as u16;
        if length == 0 || at + length > words.len() {
            break;
        }
        n += u32::from(expanding.is(opcode, &words[at + 1..at + length]));
        at += length;
    }
    n
}

/// A shader as kokeWM checked it, its pipeline and its cost.
struct Checked {
    instructions: u32,
    samples: u32,
    expanding: u32,
    pipeline: Pipeline,
}

impl Checked {
    fn new(renderer: &Renderer, shader: &Shader) -> Self {
        let words = words(shader.bytes);
        let expanding = shader.expanding.map_or(0, |e| count(&words, e));
        let checked =
            ValidatedSpirv::new(words, UserVertex::Plane, Allowance { demote: false }, true)
                .unwrap_or_else(|e| {
                    panic!(
                        "{} is within the bounds of a window plane: {e}",
                        shader.name
                    )
                });
        let (vertex, fragment) = checked.shaders();
        let pipeline = renderer
            .gpu()
            .create_pipeline(&PipelineDesc {
                vertex,
                fragment,
                target: UserDrawKey::TARGET,
                blend: UserDrawKey::BLEND,
                geometry: KEY.geometry(),
            })
            .unwrap_or_else(|e| panic!("the pipeline of {}: {e}", shader.name));
        Self {
            instructions: checked.checked().instructions,
            samples: checked.checked().samples,
            expanding,
            pipeline,
        }
    }

    fn cost(&self) -> UserShaderCost {
        UserShaderCost {
            instructions: self.instructions,
            samples: self.samples,
        }
    }

    /// `N + 16·S`.
    fn units(&self) -> u64 {
        u64::from(self.instructions) + u64::from(SAMPLE_WEIGHT * self.samples)
    }
}

const KEY: UserDrawKey = UserDrawKey {
    shader: [0x72; 32],
    vertex: UserVertex::Plane,
};

/// The frame's lookup: the one shader measured now.
struct One<'a>(&'a Checked);

impl UserPipelineLookup for One<'_> {
    fn pipeline(&self, key: &UserDrawKey) -> Option<UserPipeline<'_>> {
        (*key == KEY).then_some(UserPipeline {
            pipeline: &self.0.pipeline,
            samples: [true, false],
            cost: self.0.cost(),
        })
    }
}

/// The user draw of a `width`×`height` plane at (`x`, `y`) of `window`, at scale 1.
fn user(window: &Texture, x: u32, y: u32, width: u32, height: u32) -> DrawOp<Texture> {
    let (w, h) = (f64::from(width), f64::from(height));
    DrawOp::User {
        tex: window.clone(),
        second: UserSecond::Clear,
        draw: UserDraw {
            pipeline: KEY,
            surface: UserSurface::Plane(PlaneDraw {
                sampling: Sampling {
                    src: Rect::from_edges(0.0, 0.0, 256.0, 256.0).unwrap(),
                    uv_transform: koke_geom::Transform::Normal,
                    y_invert: false,
                },
                place: PlanePlace {
                    plane: Rect::from_edges(0.0, 0.0, w, h).unwrap(),
                    transform: Affine2::translation(f64::from(x), f64::from(y)).homography(),
                    radii: CornerRadii([0.0; 4]),
                },
                tint: Premultiplied([1.0; 4]),
                filter: Filter::Linear,
                color: Default::default(),
            }),
            time: 0.5,
            scale: 1.0,
            size: [w as f32, h as f32, w as f32, h as f32],
            values: UserValues::packed(
                &[
                    0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 0.95, 0.85, 0.75, 0.65,
                ],
                &[0.55, 0.45],
                UserVertex::Plane,
            )
            .expect("16 values"),
        },
        damage: vec![full(SCENE.0, SCENE.1)],
    }
}

/// A 256×256 window of noise.
fn window(renderer: &mut Renderer) -> Texture {
    let mut bytes = Vec::with_capacity(256 * 256 * 4);
    let mut x: u32 = 0x1234_5678;
    for _ in 0..256 * 256 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        bytes.extend_from_slice(&[x as u8, (x >> 8) as u8, (x >> 16) as u8, 255]);
    }
    let texture = renderer
        .texture_from_pixels(ShmFormat::Argb8888, buffer_size(256, 256), 256 * 4, &bytes)
        .expect("a texture");
    renderer.flush_uploads().expect("the upload");
    texture
}

/// `n` frames of the user draw of `rect` with `checked`, two in flight so that the GPU does
/// not idle between them (its clock falls in the gaps), each booked in `ledger` as `label`
/// as it completes: each frame's user time, `None` where the draw drew its fallback. At most
/// one more frame runs after one that stops the measurement.
#[allow(clippy::too_many_arguments)]
fn frames(
    renderer: &mut Renderer,
    scene: &mut SceneBuffer,
    checked: &Checked,
    window: &Texture,
    (x, y, width, height): (u32, u32, u32, u32),
    n: usize,
    ledger: &mut Ledger,
    label: &str,
) -> Result<Vec<Option<Duration>>, String> {
    let lookup = One(checked);
    let mut in_flight = VecDeque::with_capacity(2);
    let mut users = Vec::with_capacity(n);
    let mut settle = |renderer: &mut Renderer, fence: RenderFence| -> Result<(), String> {
        wait(&fence);
        renderer.gpu().maintain().expect("the device lives");
        match renderer.frame_times(fence.point()) {
            FrameTimes::Measured(t) => {
                ledger.book(label, t.total())?;
                users.push(t.user);
                Ok(())
            }
            other => panic!("the frame's times: {other:?}"),
        }
    };
    for _ in 0..n {
        if in_flight.len() == 2 {
            settle(renderer, in_flight.pop_front().expect("two in flight"))?;
        }
        let mut backdrops = Backdrops::new();
        let mut f = renderer.offscreen_frame(scene, &mut backdrops);
        f.user_pipelines(&lookup);
        f.record(user(window, x, y, width, height));
        let encoded = f
            .finish_with(EncodeDamage::Full, &sdr(), &[])
            .expect("a frame");
        in_flight.push_back(encoded.fence);
    }
    while let Some(fence) = in_flight.pop_front() {
        settle(renderer, fence)?;
    }
    Ok(users)
}

/// The measurement's bookkeeping (choice (f)).
#[derive(Default)]
struct Ledger {
    gpu: Duration,
    frames: usize,
    largest: Duration,
    over: Vec<String>,
}

impl Ledger {
    fn book(&mut self, label: &str, total: Duration) -> Result<(), String> {
        self.gpu += total;
        self.frames += 1;
        self.largest = self.largest.max(total);
        if total > STOP_AT {
            return Err(format!("{label}: a frame took {:.1} ms", ms(total)));
        }
        if total > OVER_AT {
            self.over.push(format!("{label}: {:.1} ms", ms(total)));
        }
        if self.gpu > GPU_CAP {
            return Err(format!(
                "{label}: the GPU work reached {:.1} s",
                self.gpu.as_secs_f64()
            ));
        }
        Ok(())
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

/// One shader's result.
struct Row {
    name: &'static str,
    instructions: u32,
    samples: u32,
    expanding: u32,
    weight: u32,
    rows: u32,
    user: Spread,
    /// Picoseconds per pixel at the median.
    ps_per_px: f64,
}

/// Measures `shader`: a probe, then frames of rows of a window planned within the target and
/// the common budget's weight.
fn measure(
    renderer: &mut Renderer,
    scene: &mut SceneBuffer,
    window: &Texture,
    ledger: &mut Ledger,
    shader: &Shader,
) -> Result<Row, String> {
    let checked = Checked::new(renderer, shader);
    let (sw, sh) = (SCENE.0 as u32, SCENE.1 as u32);
    let probe = ((sw - PROBE) / 2, (sh - PROBE) / 2, PROBE, PROBE);
    let label = format!("probe {}", shader.name);
    let probed = frames(renderer, scene, &checked, window, probe, 2, ledger, &label)?;
    let user =
        probed[1].ok_or_else(|| format!("{}: the probe drew no user shader", shader.name))?;
    let ns_per_px = user.as_secs_f64() * 1e9 / f64::from(PROBE * PROBE);
    // The budget counts the plane's bounds, a pixel around it: (width + 2) × (rows + 2).
    let budget_px = UserBudgetLimits::PRODUCT.weight / checked.units();
    let budget_rows = (budget_px / u64::from(WINDOW.0 + 2)).saturating_sub(2);
    let target_px = SUBMISSION_TARGET.as_secs_f64() * 1e9 / (ns_per_px * MARGIN);
    let target_rows = target_px as u64 / u64::from(WINDOW.0);
    let rows = u32::try_from(budget_rows.min(target_rows))
        .unwrap_or(u32::MAX)
        .clamp(1, WINDOW.1);
    let rect = (120, 60, WINDOW.0, rows);
    let label = format!("{} x{rows}", shader.name);
    let all = frames(
        renderer,
        scene,
        &checked,
        window,
        rect,
        WARM_UP + REPETITIONS,
        ledger,
        &label,
    )?;
    let times: Vec<Duration> = all[WARM_UP..]
        .iter()
        .map(|user| user.ok_or_else(|| format!("{}: drew its fallback", shader.name)))
        .collect::<Result<_, _>>()?;
    let user = Spread::of(&times).expect("repetitions");
    Ok(Row {
        name: shader.name,
        instructions: checked.instructions,
        samples: checked.samples,
        expanding: checked.expanding,
        weight: shader.expanding.map_or(1, Expanding::weight),
        rows,
        ps_per_px: user.p50.as_secs_f64() * 1e12 / f64::from(WINDOW.0 * rows),
        user,
    })
}

fn out_dir(env: &GpuTestEnv) -> PathBuf {
    let dir = std::env::var_os("KOKE_J7205_OUT").map_or_else(|| env.artifact_dir(), PathBuf::from);
    std::fs::create_dir_all(&dir).expect("the output directory");
    dir
}

/// The measurement: see the module documentation.
#[test]
#[ignore = "a measurement: J-7205's matrix-heavy shaders at a window's area (choice (f))"]
fn j7205_matrix_cost_at_window_area() {
    let mut env = GpuTestEnv::for_timing("j7205_matrix_cost_at_window_area");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut scene = renderer
        .create_scene(frame_size(SCENE.0, SCENE.1))
        .expect("a scene");
    let window = window(&mut renderer);
    // After the renderer's first frame (gpu-allocator and the staging pool keep their first
    // blocks): what the measurement must come back to.
    let mut ledger = Ledger::default();
    let control = Checked::new(&renderer, &SHADERS[0]);
    let probe = (0, 0, PROBE, PROBE);
    frames(
        &mut renderer,
        &mut scene,
        &control,
        &window,
        probe,
        1,
        &mut ledger,
        "first",
    )
    .expect("a first frame");
    drop(control);
    let baseline = env.baseline();
    let mut rows = Vec::new();
    let outcome = (|| -> Result<(), String> {
        // The heater: the control over the window, until the GPU clock is up.
        let control = Checked::new(&renderer, &SHADERS[0]);
        // Frames of about 3 ms (600 rows of the control).
        let heat = (HEAT.as_millis() / 3).max(1) as usize;
        frames(
            &mut renderer,
            &mut scene,
            &control,
            &window,
            (120, 60, WINDOW.0, 600),
            heat,
            &mut ledger,
            "heater",
        )?;
        drop(control);
        for shader in &SHADERS {
            rows.push(measure(
                &mut renderer,
                &mut scene,
                &window,
                &mut ledger,
                shader,
            )?);
        }
        Ok(())
    })();

    let base = rows
        .first()
        .filter(|r| r.expanding == 0)
        .map(|r| r.ps_per_px / f64::from(r.instructions));
    let mut table = String::new();
    for r in &rows {
        let units = f64::from(r.instructions) + f64::from(SAMPLE_WEIGHT * r.samples);
        let per_unit = r.ps_per_px / units;
        // The expanding instruction's weight the time says: its share of the time over the
        // control's time per instruction.
        let implied = match (base, r.expanding) {
            (Some(base), k) if k > 0 => {
                let raw = f64::from(r.instructions) - f64::from(k * (r.weight - 1));
                let rest = raw - f64::from(k);
                format!("{:.1}", (r.ps_per_px / base - rest) / f64::from(k))
            }
            _ => "-".into(),
        };
        writeln!(
            table,
            "{}\t{}\t{}\t{}\t{}\t{}x{}\t{:.3} / {:.3}\t{:.4}\t{:.2}\t{}",
            r.name,
            r.instructions,
            r.samples,
            r.expanding,
            r.weight,
            WINDOW.0,
            r.rows,
            ms(r.user.p50),
            ms(r.user.max),
            per_unit,
            per_unit / ENVELOPE_PS,
            implied,
        )
        .unwrap();
    }
    let info = env.device().info();
    let (major, minor, patch) = info.api_version;
    let build = describe_build(
        &std::env::current_exe().unwrap_or_default(),
        cfg!(debug_assertions),
    );
    let mut result = format!(
        "j7205_matrix_cost_at_window_area (G5; J-7205, J-7158, J-7199)\n\
         device: {} ({}, Vulkan {major}.{minor}.{patch}); validation off\n\
         build: {build}\n\
         scene: {}x{} Rgba16Float, the product's frame path (offscreen frame, the user draw \
         timed by PassTimes::user); the shaders sample a 256x256 noise window (linear)\n\
         per shader: 2 probes of {PROBE}x{PROBE}, then {WARM_UP} warm-up and {REPETITIONS} \
         measured frames of rows of a {}-wide window, planned within {} ms (x{MARGIN}) and the \
         common budget's weight; a heater of about {} ms first\n\n\
         shader\tN (weighted)\tS\texpanding\tweight\tarea\tuser ms p50 / max\t\
         ps/(px*(N+16S))\tof 0.65\timplied weight\n\
         {table}",
        info.name,
        info.driver,
        SCENE.0,
        SCENE.1,
        WINDOW.0,
        SUBMISSION_TARGET.as_millis(),
        HEAT.as_millis(),
    );
    writeln!(
        result,
        "\nGPU work: {:.3} s in {} frames; the largest {:.3} ms; over {} ms: {}",
        ledger.gpu.as_secs_f64(),
        ledger.frames,
        ms(ledger.largest),
        OVER_AT.as_millis(),
        if ledger.over.is_empty() {
            "none".to_owned()
        } else {
            ledger.over.join(", ")
        }
    )
    .unwrap();
    if let Err(stop) = &outcome {
        writeln!(result, "STOPPED: {stop}").unwrap();
    }
    let path = out_dir(&env).join("j7205_matrix_cost.txt");
    std::fs::write(&path, &result)
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
    println!("{result}");
    if let Err(stop) = outcome {
        panic!("the measurement stopped: {stop}");
    }
    env.assert_back_to(&baseline);
    drop((window, scene, renderer));
    env.finish();
}

/// The measurement's shaders are within a window plane's bounds as kokeWM checks them, their
/// expanding instructions are there, and each draws through the frame path as a user's
/// shader with no validation message: its frame times it apart (`PassTimes::user`).
#[test]
fn the_matrix_shaders_draw_as_user_shaders_timed_apart() {
    let env = GpuTestEnv::new("the_matrix_shaders_draw_as_user_shaders_timed_apart");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut scene = renderer.create_scene(frame_size(64, 64)).expect("a scene");
    let window = window(&mut renderer);
    for shader in &SHADERS {
        let checked = Checked::new(&renderer, shader);
        assert!(checked.instructions <= 4096, "{}", shader.name);
        assert_eq!(checked.samples, 1, "{}", shader.name);
        assert_eq!(
            checked.expanding > 0,
            shader.expanding.is_some(),
            "{}",
            shader.name
        );
        let mut backdrops = Backdrops::new();
        let lookup = One(&checked);
        let mut f = renderer.offscreen_frame(&mut scene, &mut backdrops);
        f.user_pipelines(&lookup);
        f.record(DrawOp::Clear {
            color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
            at: vec![full(64, 64)],
        });
        let mut op = user(&window, 8, 8, 16, 16);
        if let DrawOp::User { damage, .. } = &mut op {
            *damage = vec![full(64, 64)];
        }
        f.record(op);
        let encoded = f
            .finish_with(EncodeDamage::Full, &sdr(), &[])
            .expect("a frame");
        wait(&encoded.fence);
        renderer.gpu().maintain().expect("the device lives");
        if let FrameTimes::Measured(t) = renderer.frame_times(encoded.fence.point()) {
            assert!(
                t.user.is_some(),
                "{}: the user draw is timed apart",
                shader.name
            );
        }
        drop(checked);
    }
    drop((window, scene, renderer));
    env.finish();
}
