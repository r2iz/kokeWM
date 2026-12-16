// SPDX-License-Identifier: GPL-3.0-or-later
//! G0's measurement (m7-plan 6 章 G0; J-5409, J-5508): the GPU time of user-shader-like
//! fragment work at DP-2's 3840x2160 FP16 scene (scale 1.5), to propose the common budget of
//! G5 and G6 (draws, physical area, an instruction × area × sample weight and the concurrent
//! cap). The shaders are koke-gpu's `measure/alu<N>_s<S>.frag.spv` (written by
//! `crates/koke-gpu/shaders/measure/user_cost.sh`): straight-line SPIR-V of N module
//! instructions (P0-3's alu mix on vec4) with S texture samples of a 3840x2160 FP16 layer
//! read 1:1, drawn premultiplied-over the scene with quad.vert over the whole screen, a
//! quarter of it and 8 windows of 1280x800 at 1.5 (1929x1242 with WF's frame, as U8's).
//!
//! Each draw is timed by the submission's marks (`Submission::mark_time`, which ends the
//! scene's render pass: the marks inside the scene pass that the renderer's `PassTimes` use).
//! J-5409 compares that with the whole pass under one mark and with v0's own offscreen pass
//! (the effect drawn into its layer, then composited).
//!
//! The bounds of the orchestrator's choice (e), as the user's desktop shares the GPU: every
//! shader is probed on 256x256 first; each submission is planned from that estimate to stay
//! within [`SUBMISSION_TARGET`] (a draw that would not is drawn in bands, each its own
//! submission, and its time is their sum), and two at most are in flight, so that the GPU
//! clock does not fall between them (the first run measured the small cases at a lower
//! clock); a submission over [`STOP_AT`] or GPU work past
//! [`SWEEP_GPU_CAP`] stops the sweep, which records it and fails. `#[ignore]`d: run it alone
//! through scripts/check-gpu.sh (`-p koke-render --run-ignored only -E
//! 'test(=user_shader_cost::g0_user_shader_cost_at_4k)'`); it writes
//! `g0_user_shader_cost.txt` to `KOKE_G0_OUT` or the test's artifacts.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use koke_gpu::testing::{GpuTestEnv, committed_shader};
use koke_gpu::{
    Blend, Filter, Geometry, GpuDevice, Image, ImageDesc, ImageFormat, ImageUsage, Input, Load,
    MemoryCategory, Pipeline, PipelineDesc, PxRect, RenderFence, SubmissionTimes, Target,
};

use super::support::wait;
use super::timing::{Spread, describe_build};

const W: u32 = 3840;
const H: u32 = 2160;

/// How long one submission is planned to take at most, under choice (e)'s about 50 ms.
const SUBMISSION_TARGET: Duration = Duration::from_millis(45);
/// A submission that took longer is recorded as over choice (e)'s about 50 ms.
const OVER_AT: Duration = Duration::from_millis(50);
/// A submission that took longer stops the sweep (choice (e)).
const STOP_AT: Duration = Duration::from_millis(200);
/// The sweep's GPU work at most (choice (e): about 5 minutes).
const SWEEP_GPU_CAP: Duration = Duration::from_secs(300);
/// The marks of one submission at most (koke-gpu's submissions hold 31).
const MARKS: usize = 30;
/// The estimate's margin over the probe's time per pixel.
const MARGIN: f64 = 1.5;
/// The repetitions measured after a warm-up.
const REPETITIONS: usize = 5;
/// The repetitions of a case's warm-up.
const WARM_UP: usize = 2;
/// How long the heater keeps the GPU busy before the sweep.
const HEAT: Duration = Duration::from_millis(300);
/// The side of the probe square.
const PROBE: u32 = 256;

/// One measured shader: N module instructions (as the checker counts them after R2S) and S
/// texture samples.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Shader {
    instructions: u32,
    samples: u32,
}

impl Shader {
    const fn new(instructions: u32, samples: u32) -> Self {
        Self {
            instructions,
            samples,
        }
    }

    fn module(self) -> String {
        format!(
            "measure/alu{}_s{}.frag.spv",
            self.instructions, self.samples
        )
    }
}

/// The sweep's shaders, cheapest first by instructions, then samples.
const SHADERS: [Shader; 9] = [
    Shader::new(256, 1),
    Shader::new(256, 4),
    Shader::new(256, 16),
    Shader::new(1024, 1),
    Shader::new(1024, 4),
    Shader::new(1024, 16),
    Shader::new(4096, 1),
    Shader::new(4096, 4),
    Shader::new(4096, 16),
];

/// The areas a shader is drawn over.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Area {
    Quarter,
    Full,
    Windows,
}

impl Area {
    /// Smallest first.
    const ALL: [Area; 3] = [Area::Quarter, Area::Full, Area::Windows];

    fn name(self) -> &'static str {
        match self {
            Area::Quarter => "quarter",
            Area::Full => "full",
            Area::Windows => "8 windows",
        }
    }

    /// The rectangles drawn, one draw each: the whole screen, its centered quarter, or 8
    /// windows of 1929x1242 cascaded over it.
    fn rects(self) -> Vec<PxRect> {
        match self {
            Area::Full => vec![px(0, 0, W, H)],
            Area::Quarter => vec![px(960, 540, W / 2, H / 2)],
            Area::Windows => (0..8)
                .map(|i| px(120 + i * 240, 60 + i * 110, WINDOW.0, WINDOW.1))
                .collect(),
        }
    }
}

/// A 1280x800 logical client at 1.5 with WF's frame (U8's window).
const WINDOW: (u32, u32) = (1929, 1242);

fn px(x: i32, y: i32, width: u32, height: u32) -> PxRect {
    PxRect {
        x,
        y,
        width,
        height,
    }
}

fn pixels(r: &PxRect) -> u64 {
    u64::from(r.width) * u64::from(r.height)
}

/// A piece of draw `draw` of a case: the whole draw, or a band of its rows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Part {
    draw: usize,
    rect: PxRect,
}

/// The submissions that draw `draws` at an estimated `ns_per_px`, each estimated within
/// `target` and holding at most [`MARKS`] parts: the draws in order, consecutive ones packed
/// together, and a draw estimated over `target` cut into bands of whole rows (at least one).
fn plan(draws: &[PxRect], ns_per_px: f64, target: Duration) -> Vec<Vec<Part>> {
    let budget = target.as_secs_f64() * 1e9;
    let mut submissions = Vec::new();
    let mut current: Vec<Part> = Vec::new();
    let mut estimate = 0.0;
    for (draw, r) in draws.iter().enumerate() {
        let row = f64::from(r.width) * ns_per_px;
        let rows = ((budget / row).floor() as u32).clamp(1, r.height.max(1));
        let mut top = 0;
        while top < r.height {
            let height = rows.min(r.height - top);
            let part = Part {
                draw,
                rect: px(r.x, r.y + top as i32, r.width, height),
            };
            let ns = row * f64::from(height);
            if !current.is_empty() && (estimate + ns > budget || current.len() == MARKS) {
                submissions.push(std::mem::take(&mut current));
                estimate = 0.0;
            }
            current.push(part);
            estimate += ns;
            top += height;
        }
    }
    if !current.is_empty() {
        submissions.push(current);
    }
    submissions
}

/// What a submission's GPU time means for the sweep (choice (e)).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Verdict {
    /// At or under [`OVER_AT`].
    Within,
    /// Over [`OVER_AT`], at or under [`STOP_AT`]: recorded, the sweep goes on.
    Over,
    /// Over [`STOP_AT`]: the sweep stops.
    Stop,
}

fn judge(took: Duration) -> Verdict {
    if took > STOP_AT {
        Verdict::Stop
    } else if took > OVER_AT {
        Verdict::Over
    } else {
        Verdict::Within
    }
}

/// The `fma` factor of the alu mix (quad.vert's `color`).
const K: [f32; 4] = [0.5; 4];

/// The push constants of quad.vert: `dst` and `uv` as `[left, top, right, bottom]` in
/// normalized coordinates of the target and of the texture, and `color`.
fn quad(dst: [f32; 4], uv: [f32; 4], color: [f32; 4]) -> Vec<u8> {
    dst.iter()
        .chain(&uv)
        .chain(&color)
        .flat_map(|v| v.to_le_bytes())
        .collect()
}

/// `r` in normalized coordinates of an image of `size`.
fn normalized(r: &PxRect, size: (u32, u32)) -> [f32; 4] {
    let (w, h) = (size.0 as f32, size.1 as f32);
    [
        r.x as f32 / w,
        r.y as f32 / h,
        (r.x as f32 + r.width as f32) / w,
        (r.y as f32 + r.height as f32) / h,
    ]
}

/// How a submission records its draws.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Method {
    /// Each draw in its own stretch of the scene pass, ended by a mark (the sweep's way, as
    /// the renderer's `PassTimes` mark the scene pass).
    Marked,
    /// The submission's draws in one scene pass under one mark.
    OnePass,
    /// v0's own offscreen pass: each draw into its layer, marked, then the layer composited
    /// over the scene, marked.
    Offscreen,
}

impl Method {
    fn name(self) -> &'static str {
        match self {
            Method::Marked => "marks in the scene pass",
            Method::OnePass => "one scene pass, one mark",
            Method::Offscreen => "own offscreen pass + composite",
        }
    }
}

/// One shader's pipelines: over the scene, and (for J-5409's points) into a layer.
struct Effect {
    shader: Shader,
    over: Pipeline,
    replace: Option<Pipeline>,
}

/// The GPU times of one submission: its sections in the order marked, and its total.
struct Measured {
    sections: Vec<Duration>,
    total: Duration,
}

/// The images and fixed pipelines of the measurement on one device: the FP16 scene, the FP16
/// layer the effects read (1:1 over the scene), and v0's offscreen layer of a window's size.
struct Bench {
    device: GpuDevice,
    size: (u32, u32),
    scene: Image,
    source: Image,
    layer: Image,
    layer_size: (u32, u32),
    composite: Pipeline,
}

impl Bench {
    /// The bench of a `size` scene and a `layer_size` offscreen layer, the scene and the
    /// source filled with noise (no fast-cleared image to sample or blend over).
    fn new(device: &GpuDevice, size: (u32, u32), layer_size: (u32, u32)) -> Self {
        let image = |(width, height): (u32, u32), sampled| {
            device
                .create_image(&ImageDesc {
                    width,
                    height,
                    format: ImageFormat::Rgba16Float,
                    usage: ImageUsage {
                        sampled,
                        render_target: true,
                        ..ImageUsage::default()
                    },
                    opaque: false,
                    category: MemoryCategory::SceneBuffer,
                    mip_levels: 1,
                })
                .expect("an FP16 image")
        };
        let pipeline = |vertex, fragment, blend, geometry| {
            device
                .create_pipeline(&PipelineDesc {
                    vertex,
                    fragment,
                    target: ImageFormat::Rgba16Float,
                    blend,
                    geometry,
                })
                .expect("a pipeline")
        };
        let bench = Self {
            device: device.clone(),
            size,
            scene: image(size, false),
            source: image(size, true),
            layer: image(layer_size, true),
            layer_size,
            composite: pipeline(
                committed_shader("quad.vert.spv"),
                committed_shader("texture.frag.spv"),
                Blend::PremultipliedOver,
                Geometry::Quad,
            ),
        };
        let noise = pipeline(
            committed_shader("fullscreen.vert.spv"),
            committed_shader("heavy.frag.spv"),
            Blend::Replace,
            Geometry::FullscreenTriangle,
        );
        let mut submission = device.begin_submission().expect("a submission");
        for target in [&bench.scene, &bench.source] {
            let mut pass = submission
                .render(Target::Image(target), Load::Discard, bench.full(), &[])
                .expect("the noise pass");
            pass.draw(&noise, &2u32.to_le_bytes(), None)
                .expect("the noise");
        }
        wait(&submission.submit().expect("the noise submitted"));
        bench
    }

    fn full(&self) -> PxRect {
        px(0, 0, self.size.0, self.size.1)
    }

    /// The pipelines of `shader`; with `offscreen`, also the one that draws into a layer.
    fn effect(&self, shader: Shader, offscreen: bool) -> Effect {
        let module = shader.module();
        let pipeline = |blend| {
            self.device
                .create_pipeline(&PipelineDesc {
                    vertex: committed_shader("quad.vert.spv"),
                    fragment: committed_shader(&module),
                    target: ImageFormat::Rgba16Float,
                    blend,
                    geometry: Geometry::Quad,
                })
                .unwrap_or_else(|e| panic!("the pipeline of {module}: {e}"))
        };
        Effect {
            shader,
            over: pipeline(Blend::PremultipliedOver),
            replace: offscreen.then(|| pipeline(Blend::Replace)),
        }
    }

    /// Records `parts` with `effect` as `method` in one submission, waits for it and reads
    /// its times.
    fn submit(&self, effect: &Effect, parts: &[Part], method: Method) -> Measured {
        self.times(&self.record(effect, parts, method))
    }

    /// Records `parts` with `effect` as `method` in one submission and submits it.
    fn record(&self, effect: &Effect, parts: &[Part], method: Method) -> RenderFence {
        let mut submission = self.device.begin_submission().expect("a submission");
        let source = [Input::Image(&self.source)];
        let scene = Target::Image(&self.scene);
        let effect_push = |r: &PxRect| quad(normalized(r, self.size), normalized(r, self.size), K);
        match method {
            Method::Marked => {
                for (i, part) in parts.iter().enumerate() {
                    let mut pass = submission
                        .render(scene, Load::Preserve, self.full(), &source)
                        .expect("a scene pass");
                    pass.draw(
                        &effect.over,
                        &effect_push(&part.rect),
                        Some((0, Filter::Linear)),
                    )
                    .expect("a draw");
                    drop(pass);
                    submission.mark_time(i as u16);
                }
            }
            Method::OnePass => {
                let mut pass = submission
                    .render(scene, Load::Preserve, self.full(), &source)
                    .expect("a scene pass");
                for part in parts {
                    pass.draw(
                        &effect.over,
                        &effect_push(&part.rect),
                        Some((0, Filter::Linear)),
                    )
                    .expect("a draw");
                }
                drop(pass);
                submission.mark_time(0);
            }
            Method::Offscreen => {
                let replace = effect.replace.as_ref().expect("the offscreen pipeline");
                assert!(2 * parts.len() < 32, "two marks a draw");
                for (i, part) in parts.iter().enumerate() {
                    let r = part.rect;
                    let local = px(0, 0, r.width, r.height);
                    let in_layer = normalized(&local, self.layer_size);
                    let mut pass = submission
                        .render(Target::Image(&self.layer), Load::Discard, local, &source)
                        .expect("a layer pass");
                    pass.draw(
                        replace,
                        &quad(in_layer, normalized(&r, self.size), K),
                        Some((0, Filter::Linear)),
                    )
                    .expect("a draw into the layer");
                    drop(pass);
                    submission.mark_time(2 * i as u16);
                    let mut pass = submission
                        .render(
                            scene,
                            Load::Preserve,
                            self.full(),
                            &[Input::Image(&self.layer)],
                        )
                        .expect("the composite pass");
                    pass.draw(
                        &self.composite,
                        &quad(normalized(&r, self.size), in_layer, [1.0; 4]),
                        Some((0, Filter::Linear)),
                    )
                    .expect("the composite");
                    drop(pass);
                    submission.mark_time(2 * i as u16 + 1);
                }
            }
        }
        submission.submit().expect("submitted")
    }

    /// Waits for the submission of `fence` and reads its times.
    fn times(&self, fence: &RenderFence) -> Measured {
        wait(fence);
        match self.device.submission_times(fence.point()) {
            SubmissionTimes::Measured(sections) => Measured {
                total: sections.last().map_or(Duration::ZERO, |s| s.end),
                sections: sections.iter().map(|s| s.duration()).collect(),
            },
            other => panic!("the submission's times: {other:?}"),
        }
    }
}

/// The times of one case over its repetitions.
struct CaseTimes {
    submissions: usize,
    banded: bool,
    /// Each draw's time (its bands' sum): the marked draw or the draw into the layer.
    per_draw: Option<Spread>,
    /// Each composite of v0's layer.
    composite: Option<Spread>,
    /// A repetition's sections in all.
    total: Spread,
    /// The time per pixel at the median total.
    ns_per_px: f64,
}

/// The sweep's bookkeeping: the GPU work so far, and the submissions over choice (e)'s
/// about 50 ms.
#[derive(Default)]
struct Ledger {
    gpu: Duration,
    submissions: usize,
    largest: Duration,
    over: Vec<String>,
}

impl Ledger {
    /// Books one submission's `total` of `label`; an error, with what happened, when the
    /// sweep must stop.
    fn book(&mut self, label: &str, total: Duration) -> Result<(), String> {
        self.gpu += total;
        self.submissions += 1;
        self.largest = self.largest.max(total);
        match judge(total) {
            Verdict::Within => {}
            Verdict::Over => self.over.push(format!("{label}: {:.1} ms", ms(total))),
            Verdict::Stop => {
                return Err(format!(
                    "{label}: a submission took {:.1} ms (over {} ms)",
                    ms(total),
                    STOP_AT.as_millis()
                ));
            }
        }
        if self.gpu > SWEEP_GPU_CAP {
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

fn nanos(d: Duration) -> f64 {
    d.as_secs_f64() * 1e9
}

/// Probes `effect` on a centered square of [`PROBE`] px: its time per pixel, after a
/// warm-up.
fn probe(bench: &Bench, ledger: &mut Ledger, effect: &Effect) -> Result<f64, String> {
    let (w, h) = bench.size;
    let side = PROBE.min(w).min(h);
    let rect = px(((w - side) / 2) as i32, ((h - side) / 2) as i32, side, side);
    let parts = [Part { draw: 0, rect }];
    let label = format!("probe {:?}", effect.shader);
    let mut last = Duration::ZERO;
    for _ in 0..2 {
        let m = bench.submit(effect, &parts, Method::Marked);
        ledger.book(&label, m.total)?;
        last = m.total;
    }
    Ok(nanos(last) / pixels(&rect) as f64)
}

/// Runs `submissions` of `effect` as `method` with at most two in flight, so that the GPU
/// does not idle between them (its clock falls in the gaps), booking each in `ledger` as it
/// completes: their times in order. At most one more submission runs after one that stops
/// the sweep.
fn pipelined(
    bench: &Bench,
    ledger: &mut Ledger,
    effect: &Effect,
    submissions: &[Vec<Part>],
    method: Method,
    label: &str,
) -> Result<Vec<Measured>, String> {
    let mut in_flight = VecDeque::with_capacity(2);
    let mut measured = Vec::with_capacity(submissions.len());
    let mut settle = |fence: RenderFence, ledger: &mut Ledger| -> Result<(), String> {
        let m = bench.times(&fence);
        ledger.book(label, m.total)?;
        measured.push(m);
        Ok(())
    };
    for parts in submissions {
        if in_flight.len() == 2 {
            settle(in_flight.pop_front().expect("two in flight"), ledger)?;
        }
        in_flight.push_back(bench.record(effect, parts, method));
    }
    while let Some(fence) = in_flight.pop_front() {
        settle(fence, ledger)?;
    }
    Ok(measured)
}

/// Keeps the GPU busy for about `duration` with `effect` over the quarter screen, planned
/// from a probe: the clock up before the sweep (choice (e)'s bounds hold as in a case).
fn heat(
    bench: &Bench,
    ledger: &mut Ledger,
    effect: &Effect,
    duration: Duration,
) -> Result<(), String> {
    let ns_per_px = probe(bench, ledger, effect)?;
    let quarter = Area::Quarter.rects()[0];
    let copies = (nanos(duration) / (ns_per_px * pixels(&quarter) as f64)).ceil() as usize;
    let rects = vec![quarter; copies.clamp(1, 400)];
    let submissions = plan(&rects, ns_per_px * MARGIN, SUBMISSION_TARGET);
    pipelined(
        bench,
        ledger,
        effect,
        &submissions,
        Method::Marked,
        "heater",
    )
    .map(drop)
}

/// Runs a case: the draws of `rects` with `effect` as `method`, planned from `ns_per_px`
/// (raised to what the warm-up measured), [`WARM_UP`] times to warm up and then
/// [`REPETITIONS`] times, each run of submissions [`pipelined`].
fn case(
    bench: &Bench,
    ledger: &mut Ledger,
    effect: &Effect,
    rects: &[PxRect],
    method: Method,
    ns_per_px: &mut f64,
    label: &str,
) -> Result<CaseTimes, String> {
    let warm_up = plan(rects, *ns_per_px * MARGIN, SUBMISSION_TARGET);
    let warm_up: Vec<Vec<Part>> = (0..WARM_UP).flat_map(|_| warm_up.clone()).collect();
    for (parts, m) in warm_up
        .iter()
        .zip(pipelined(bench, ledger, effect, &warm_up, method, label)?)
    {
        let area: u64 = parts.iter().map(|p| pixels(&p.rect)).sum();
        *ns_per_px = ns_per_px.max(nanos(m.total) / area as f64);
    }
    let submissions = plan(rects, *ns_per_px * MARGIN, SUBMISSION_TARGET);
    let all: Vec<Vec<Part>> = (0..REPETITIONS).flat_map(|_| submissions.clone()).collect();
    let measured = pipelined(bench, ledger, effect, &all, method, label)?;
    let mut per_draw = Vec::new();
    let mut composite = Vec::new();
    let mut totals = Vec::new();
    for (rep_parts, rep) in all
        .chunks(submissions.len())
        .zip(measured.chunks(submissions.len()))
    {
        let mut draws = vec![Duration::ZERO; rects.len()];
        let mut composites = vec![Duration::ZERO; rects.len()];
        let mut total = Duration::ZERO;
        for (parts, m) in rep_parts.iter().zip(rep) {
            total += m.sections.iter().sum::<Duration>();
            match method {
                Method::Marked => {
                    for (part, t) in parts.iter().zip(&m.sections) {
                        draws[part.draw] += *t;
                    }
                }
                Method::Offscreen => {
                    for (part, pair) in parts.iter().zip(m.sections.chunks(2)) {
                        draws[part.draw] += pair[0];
                        composites[part.draw] += pair[1];
                    }
                }
                Method::OnePass => {}
            }
        }
        totals.push(total);
        if method != Method::OnePass {
            per_draw.extend(draws);
        }
        if method == Method::Offscreen {
            composite.extend(composites);
        }
    }
    let total = Spread::of(&totals).expect("repetitions");
    let area: u64 = rects.iter().map(pixels).sum();
    Ok(CaseTimes {
        submissions: submissions.len(),
        banded: submissions.iter().map(Vec::len).sum::<usize>() > rects.len(),
        per_draw: Spread::of(&per_draw),
        composite: Spread::of(&composite),
        ns_per_px: nanos(total.p50) / area as f64,
        total,
    })
}

/// J-5409's points: shaders whose window draws fit a submission each, so that every method
/// draws them whole.
const J5409_POINTS: [Shader; 4] = [
    Shader::new(256, 1),
    Shader::new(256, 16),
    Shader::new(1024, 4),
    Shader::new(4096, 1),
];

fn p50_max(s: &Spread) -> String {
    format!("{:.3} / {:.3}", ms(s.p50), ms(s.max))
}

fn out_dir(env: &GpuTestEnv) -> PathBuf {
    let dir = std::env::var_os("KOKE_G0_OUT").map_or_else(|| env.artifact_dir(), PathBuf::from);
    std::fs::create_dir_all(&dir).expect("the output directory");
    dir
}

/// What the sweep found: the sweep's rows, J-5409's rows and each shader's estimates (the
/// probe's time per pixel and the largest the cases raised it to).
#[derive(Default)]
struct Report {
    table: String,
    j5409: String,
    estimates: Vec<(Shader, f64, f64)>,
}

/// Runs the sweep over `effects`, then J-5409's comparison, into `report`; an error when
/// choice (e)'s bounds stopped it.
fn sweep(
    bench: &Bench,
    effects: &[Effect],
    ledger: &mut Ledger,
    report: &mut Report,
) -> Result<(), String> {
    let heater = effects
        .iter()
        .find(|e| e.shader == Shader::new(4096, 1))
        .expect("the heater's shader");
    heat(bench, ledger, heater, HEAT)?;
    for effect in effects {
        let mut ns_per_px = probe(bench, ledger, effect)?;
        let probed = ns_per_px;
        for area in Area::ALL {
            let label = format!("{:?} {}", effect.shader, area.name());
            let c = case(
                bench,
                ledger,
                effect,
                &area.rects(),
                Method::Marked,
                &mut ns_per_px,
                &label,
            )?;
            let Shader {
                instructions: n,
                samples: s,
            } = effect.shader;
            let per_draw = c.per_draw.as_ref().expect("marked draws");
            writeln!(
                report.table,
                "{n}\t{s}\t{}\t{}\t{}{}\t{}\t{}\t{:.3}\t{:.3}",
                area.name(),
                area.rects().len(),
                c.submissions,
                if c.banded { " (bands)" } else { "" },
                p50_max(per_draw),
                p50_max(&c.total),
                c.ns_per_px,
                c.ns_per_px * 1e3 / f64::from(n),
            )
            .unwrap();
        }
        report.estimates.push((effect.shader, probed, ns_per_px));
    }
    let windows = Area::Windows.rects();
    for effect in effects.iter().filter(|e| e.replace.is_some()) {
        let estimate = report
            .estimates
            .iter()
            .find(|(s, ..)| *s == effect.shader)
            .map_or(f64::INFINITY, |e| e.2);
        let window = nanos(SUBMISSION_TARGET) / (estimate * MARGIN);
        if (pixels(&windows[0]) as f64) > window {
            writeln!(
                report.j5409,
                "{:?}: left out (a window needs bands)",
                effect.shader
            )
            .unwrap();
            continue;
        }
        for method in [Method::Marked, Method::OnePass, Method::Offscreen] {
            let mut ns_per_px = estimate;
            let label = format!("J-5409 {:?} {}", effect.shader, method.name());
            let c = case(
                bench,
                ledger,
                effect,
                &windows,
                method,
                &mut ns_per_px,
                &label,
            )?;
            writeln!(
                report.j5409,
                "{:?}\t{}\t{}\t{}\t{}\t{}",
                effect.shader,
                method.name(),
                c.submissions,
                c.per_draw.as_ref().map_or("-".to_owned(), p50_max),
                c.composite.as_ref().map_or("-".to_owned(), p50_max),
                p50_max(&c.total),
            )
            .unwrap();
        }
    }
    Ok(())
}

/// The measurement: see the module documentation.
#[test]
#[ignore = "a measurement: G0's user-shader cost at 4K (run by its owner under choice (e))"]
fn g0_user_shader_cost_at_4k() {
    let mut env = GpuTestEnv::for_timing("g0_user_shader_cost_at_4k");
    let bench = Bench::new(env.device(), (W, H), WINDOW);
    let effects: Vec<Effect> = SHADERS
        .iter()
        .map(|&s| bench.effect(s, J5409_POINTS.contains(&s)))
        .collect();
    let baseline = env.baseline();
    let mut ledger = Ledger::default();
    let mut report = Report::default();
    let outcome = sweep(&bench, &effects, &mut ledger, &mut report);
    let Report {
        table,
        j5409,
        estimates,
    } = report;

    let info = env.device().info();
    let (major, minor, patch) = info.api_version;
    let build = describe_build(
        &std::env::current_exe().unwrap_or_default(),
        cfg!(debug_assertions),
    );
    let mut result = format!(
        "g0_user_shader_cost_at_4k (m7-plan G0; J-5409, J-5508)\n\
         device: {} ({}, Vulkan {major}.{minor}.{patch}); validation off\n\
         build: {build}\n\
         scene: {W}x{H} Rgba16Float filled with noise; the shaders sample a {W}x{H} \
         Rgba16Float noise layer 1:1 (linear) and draw premultiplied-over with quad.vert\n\
         areas: full {W}x{H}, quarter {}x{} centered, 8 windows of {}x{} cascaded\n\
         first a heater of about {} ms; per case: {WARM_UP} warm-up repetitions, then \
         {REPETITIONS} repetitions, two submissions in flight; submissions planned within \
         {} ms from a {PROBE}x{PROBE} probe (x{MARGIN}); a draw's time is its bands' sum\n\n\
         sweep (marks in the scene pass; ms p50 / max)\n\
         N\tS\tarea\tdraws\tsubmissions\tper draw\tcase total\tns/px\tps/(px*instr)\n\
         {table}\n\
         J-5409 on the 8 windows (ms p50 / max)\n\
         shader\tmethod\tsubmissions\tper draw (effect)\tcomposite\ttotal\n\
         {j5409}\n\
         probes (ns/px: the probe's, then the largest the cases raised it to)\n",
        info.name,
        info.driver,
        W / 2,
        H / 2,
        WINDOW.0,
        WINDOW.1,
        HEAT.as_millis(),
        SUBMISSION_TARGET.as_millis(),
    );
    for (shader, probed, raised) in &estimates {
        writeln!(result, "{shader:?}\t{probed:.3}\t{raised:.3}").unwrap();
    }
    writeln!(
        result,
        "\nGPU work: {:.3} s in {} submissions; the largest {:.3} ms; over {} ms: {}",
        ledger.gpu.as_secs_f64(),
        ledger.submissions,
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
    let path = out_dir(&env).join("g0_user_shader_cost.txt");
    std::fs::write(&path, &result)
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
    println!("{result}");
    if let Err(stop) = outcome {
        panic!("the sweep stopped: {stop}");
    }

    env.assert_back_to(&baseline);
    drop((effects, bench));
    env.finish();
}

/// Every measurement shader draws each way the measurement records it with no validation
/// message (the measurement's own device has no validation).
#[test]
fn the_measurement_shaders_draw_without_validation_messages() {
    let env = GpuTestEnv::new("the_measurement_shaders_draw_without_validation_messages");
    let bench = Bench::new(env.device(), (64, 64), (32, 32));
    let parts = [
        Part {
            draw: 0,
            rect: px(4, 4, 32, 32),
        },
        Part {
            draw: 1,
            rect: px(20, 24, 24, 16),
        },
    ];
    for shader in SHADERS {
        let effect = bench.effect(shader, true);
        for method in [Method::Marked, Method::OnePass, Method::Offscreen] {
            let m = bench.submit(&effect, &parts, method);
            let marks = match method {
                Method::Marked => 2,
                Method::OnePass => 1,
                Method::Offscreen => 4,
            };
            assert_eq!(m.sections.len(), marks, "{shader:?} {method:?}");
        }
    }
    drop(bench);
    env.finish();
}

/// The committed measurement modules are what `shaders/measure/user_cost.sh` writes (it
/// validates them with spirv-val), and `committed_shader` serves those bytes.
#[test]
fn the_measurement_shaders_are_their_generators_output() {
    let missing = ["spirv-as", "spirv-val", "spirv-dis"]
        .into_iter()
        .find(|tool| Command::new(tool).arg("--version").output().is_err());
    if let Some(tool) = missing {
        eprintln!("skipped: {tool} is not installed, the measurement shaders are not rebuilt");
        return;
    }
    let shaders = Path::new(env!("CARGO_MANIFEST_DIR")).join("../koke-gpu/shaders");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("g0-user-cost");
    let _ = std::fs::remove_dir_all(&out);
    let script = shaders.join("measure/user_cost.sh");
    let status = Command::new(&script)
        .arg(&out)
        .status()
        .unwrap_or_else(|e| panic!("running {}: {e}", script.display()));
    assert!(status.success(), "{} failed", script.display());
    for shader in SHADERS {
        let name = shader.module();
        let fresh = std::fs::read(out.join(name.trim_start_matches("measure/"))).expect(&name);
        let committed = std::fs::read(shaders.join("spv").join(&name)).expect(&name);
        assert!(
            fresh == committed,
            "{name} differs from its generator's output"
        );
        let served: Vec<u8> = committed_shader(&name)
            .words()
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        assert!(
            served == committed,
            "{name} is not what committed_shader serves"
        );
    }
}

mod tests {
    use std::time::Duration;

    use koke_gpu::PxRect;

    use super::{Area, MARKS, Part, Verdict, judge, pixels, plan, px};

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn cheap_draws_are_packed_into_one_submission() {
        let draws = Area::Windows.rects();
        let subs = plan(&draws, 0.001, 45 * MS);
        assert_eq!(subs.len(), 1);
        assert_eq!(
            subs[0],
            draws
                .iter()
                .enumerate()
                .map(|(draw, &rect)| Part { draw, rect })
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn draws_are_packed_while_their_estimate_fits() {
        // 2.4 MP a window at 5 ns/px: 12 ms each; 3 fit in 45 ms.
        let subs = plan(&Area::Windows.rects(), 5.0, 45 * MS);
        let draws: Vec<Vec<usize>> = subs
            .iter()
            .map(|s| s.iter().map(|p| p.draw).collect())
            .collect();
        assert_eq!(draws, [vec![0, 1, 2], vec![3, 4, 5], vec![6, 7]]);
    }

    #[test]
    fn a_draw_over_the_target_is_cut_into_bands_of_whole_rows() {
        let full = px(0, 0, 3840, 2160);
        // 8.29 MP at 20 ns/px: 166 ms; a row is 76.8 µs, so 585 rows fit in 45 ms.
        let subs = plan(&[full], 20.0, 45 * MS);
        assert!(subs.iter().all(|s| s.len() == 1), "{subs:?}");
        let bands: Vec<PxRect> = subs.iter().map(|s| s[0].rect).collect();
        assert_eq!(bands.len(), 4);
        assert_eq!(bands[0], px(0, 0, 3840, 585));
        assert_eq!(bands[3], px(0, 1755, 3840, 405));
        assert_eq!(bands.iter().map(pixels).sum::<u64>(), pixels(&full));
        for b in &bands {
            assert!(pixels(b) as f64 * 20.0 <= 45e6, "{b:?}");
        }
    }

    #[test]
    fn bands_of_several_draws_keep_their_draw() {
        let subs = plan(&Area::Windows.rects(), 30.0, 45 * MS);
        let parts: Vec<Part> = subs.concat();
        for (draw, rect) in Area::Windows.rects().iter().enumerate() {
            let covered: u64 = parts
                .iter()
                .filter(|p| p.draw == draw)
                .map(|p| pixels(&p.rect))
                .sum();
            assert_eq!(covered, pixels(rect), "draw {draw}");
        }
    }

    #[test]
    fn a_single_row_over_the_target_is_still_drawn_one_row_at_a_time() {
        let subs = plan(&[px(0, 0, 4, 3)], 1e9, MS);
        assert_eq!(subs.len(), 3);
        assert!(subs.iter().all(|s| s.len() == 1 && s[0].rect.height == 1));
    }

    #[test]
    fn a_submission_holds_at_most_the_marks_koke_gpu_keeps() {
        let draws: Vec<PxRect> = (0..70).map(|i| px(i, 0, 1, 1)).collect();
        let subs = plan(&draws, 1.0, 45 * MS);
        assert_eq!(
            subs.iter().map(Vec::len).collect::<Vec<_>>(),
            [MARKS, MARKS, 10]
        );
    }

    #[test]
    fn a_submission_over_200_ms_stops_the_sweep() {
        assert_eq!(judge(50 * MS), Verdict::Within);
        assert_eq!(judge(51 * MS), Verdict::Over);
        assert_eq!(judge(200 * MS), Verdict::Over);
        assert_eq!(judge(201 * MS), Verdict::Stop);
    }
}
