// SPDX-License-Identifier: GPL-3.0-or-later
//! U8's measurement of the backdrop blur (m6-plan 5 U8's CP-M6-1 notes C3-2, C3-7, C3-8;
//! P0's (6) re-measured with the blur the user chose): the GPU time of the blur passes and
//! of the frame with and without the glasses, on DP-2's 3840x2160 scene at scale 1.5, in the
//! cases P0 measured, with each case's read and visible areas and its batches; the frames
//! that reuse the blurs (nothing changed under the glasses); and the candidates of the filter
//! (taps, halvings, grain) with their distance from a Gaussian of the same deviation.
//! `#[ignore]`d: run it alone through scripts/check-gpu.sh (`--run-ignored only -E
//! 'test(=blur_time::u8_blur_time_at_4k)'`); it writes `u8_blur_time.txt` to `KOKE_U8_OUT` or
//! the test's artifacts.
//!
//! Its sibling `blur_time_by_area` (judgment-log 133) measures the blur passes against the
//! read area and the batches, for the per-output blur-area cap (m6-plan 4.11): 1 to 8
//! whole-window glasses on DP-2's 4K scene and on a 1080p one, each case's glasses blurred
//! a batch a window (staggered windows) and in one batch (disjoint ones), beside the frames
//! that reuse the blurs, draw the kept blurs as glasses past the area do and draw the tint
//! alone. Run it alone the same way (`-E 'test(=blur_time::blur_time_by_area)'`);
//! `KOKE_BLUR_AREA_ROUNDS` sets its rounds (120 by default), and it writes
//! `blur_time_by_area.txt` and `.tsv` to `KOKE_BLUR_AREA_OUT` or the test's artifacts.
//!
//! Each frame of both is checked as it is drawn (judgment-log 145, C5-3 of the M8 review): one
//! that blurs times its blur passes and runs each glass in the batches its case blurs in, one
//! that does not times none and runs nothing, and the glasses' counts move as its draw says
//! ([`Draw::adds`]).

use std::path::PathBuf;
use std::time::Duration;

use koke_geom::{Framebuffer, Homography, Rect, Size};
use koke_gpu::Fourcc;
use koke_gpu::testing::GpuTestEnv;
use koke_render::ops::{
    BackdropEffect, BlurFilter, CornerRadii, DrawOp, Glass, GlassId, Premultiplied, RoundedRect,
};
use koke_render::reference::RefFrame;
use koke_render::{
    BackdropKey, Backdrops, EncodeDamage, FrameRecorder, FrameTimes, GlassStats, PassTimes,
    Renderer, SceneBuffer, Texture,
};

use super::support::{frame_size, full, rect, sdr, wait};

const W: i32 = 3840;
const H: i32 = 2160;
/// 24 logical px at 1.5.
const RADIUS: f64 = 36.0;

fn premultiplied(r: u8, g: u8, b: u8, a: u8) -> Premultiplied {
    let a = f32::from(a) / 255.0;
    let c = |v: u8| f32::from(v) / 255.0 * a;
    Premultiplied([c(r), c(g), c(b), a])
}

/// P0's busy scene: stripes 4 px wide every 8 px, and a translucent block.
fn busy_scene<T>(w: i32, h: i32) -> Vec<DrawOp<T>> {
    let all = full(w, h);
    let mut ops = vec![DrawOp::Clear {
        color: premultiplied(40, 60, 90, 255),
        at: vec![all],
    }];
    let colors = [
        premultiplied(0xF0, 0x30, 0x20, 0xFF),
        premultiplied(0x20, 0xD0, 0x40, 0xFF),
        premultiplied(0x30, 0x40, 0xE0, 0xFF),
        premultiplied(0xFF, 0xFF, 0xFF, 0x80),
    ];
    for i in 0..(w / 8) {
        ops.push(DrawOp::Solid {
            dst: rect(i * 8, 0, i * 8 + 4, h),
            damage: vec![all],
            color: colors[i as usize % colors.len()],
        });
    }
    ops.push(DrawOp::Solid {
        dst: rect(w / 3, h / 4, w / 2, h * 3 / 4),
        damage: vec![all],
        color: colors[3],
    });
    ops
}

/// One window of a case: its glasses (each a region), drawn back to back, then the window's
/// tint over them and its client over the content.
struct Window {
    glasses: Vec<Rect<i32, Framebuffer>>,
    frame: Rect<i32, Framebuffer>,
    client: Rect<i32, Framebuffer>,
}

/// A 1280x800 logical client at 1.5 with WF's frame (3 px, a 28 px title bar): 1929x1242
/// physical px, its title bar 42 px and its border 5.
fn window(x: i32, y: i32) -> (Rect<i32, Framebuffer>, Rect<i32, Framebuffer>) {
    let frame = rect(x, y, x + 1929, y + 1242);
    let client = rect(x + 5, y + 42, x + 1929 - 5, y + 1242 - 5);
    (frame, client)
}

fn bar(f: Rect<i32, Framebuffer>) -> Rect<i32, Framebuffer> {
    rect(f.left(), f.top(), f.right(), f.top() + 42)
}

fn band(f: Rect<i32, Framebuffer>) -> Vec<Rect<i32, Framebuffer>> {
    vec![
        bar(f),
        rect(f.left(), f.top() + 42, f.left() + 5, f.bottom() - 5),
        rect(f.right() - 5, f.top() + 42, f.right(), f.bottom() - 5),
        rect(f.left(), f.bottom() - 5, f.right(), f.bottom()),
    ]
}

/// The cases P0 measured: each a list of windows and their glasses.
fn cases() -> Vec<(&'static str, Vec<Window>)> {
    let places = [(200, 150), (900, 500), (1700, 800)];
    let of = |n: usize, glasses: &dyn Fn(Rect<i32, Framebuffer>) -> Vec<Rect<i32, Framebuffer>>| {
        places[..n]
            .iter()
            .map(|&(x, y)| {
                let (frame, client) = window(x, y);
                Window {
                    glasses: glasses(frame),
                    frame,
                    client,
                }
            })
            .collect::<Vec<_>>()
    };
    vec![
        ("1 title bar", of(1, &|f| vec![bar(f)])),
        ("1 frame band (4 strips)", of(1, &band)),
        ("1 window", of(1, &|f| vec![f])),
        ("3 title bars", of(3, &|f| vec![bar(f)])),
        ("3 frame bands (12 strips)", of(3, &band)),
        ("3 windows (the plan's case)", of(3, &|f| vec![f])),
        (
            "whole output",
            vec![Window {
                glasses: vec![full(W, H)],
                frame: full(W, H),
                client: rect(0, 0, 0, 0),
            }],
        ),
    ]
}

/// How a frame of a case draws its glasses.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Draw {
    /// Each glass blurred anew (what changed under it covers its read region), each window's
    /// captured just before its draws: a window's glasses that read where a window under it
    /// drew blur in a batch of their own.
    Blurred,
    /// Each glass blurred anew, every window's captured before any window draws: one batch,
    /// as windows whose reads meet nothing the others draw have.
    BlurredInOneBatch,
    /// Each glass's previous blur reused: nothing changed under it ([`FrameRecorder::glass`]
    /// with nothing below).
    Reused,
    /// Each glass's kept blur as a glass past the output's blur area draws it (judgment-log
    /// 134): served whatever changed under it ([`FrameRecorder::glass_kept`], something
    /// changed: drawn stale), then told drawn ([`FrameRecorder::glass_drawn`]). The frames
    /// before blurred every glass.
    KeptStale,
    /// No glass: the tint alone (the Fallback, and the frame to compare with).
    TintOnly,
}

impl Draw {
    /// Whether a frame drawn so blurs its glasses anew.
    fn blurs(self) -> bool {
        matches!(self, Draw::Blurred | Draw::BlurredInOneBatch)
    }

    /// What a frame of `glasses` glasses drawn so adds to its output's glass counts, a frame
    /// that blurs them running them in `batches` batches.
    fn adds(self, glasses: u64, batches: u64) -> GlassStats {
        match self {
            Draw::Blurred | Draw::BlurredInOneBatch => GlassStats {
                runs: glasses,
                batches,
                ..GlassStats::default()
            },
            Draw::Reused => GlassStats {
                reuses: glasses,
                ..GlassStats::default()
            },
            Draw::KeptStale => GlassStats {
                kept: glasses,
                ..GlassStats::default()
            },
            Draw::TintOnly => GlassStats::default(),
        }
    }
}

/// What a frame added to its output's glass counts: from `before` to `after`.
fn added(before: GlassStats, after: GlassStats) -> GlassStats {
    GlassStats {
        runs: after.runs - before.runs,
        reuses: after.reuses - before.reuses,
        batches: after.batches - before.batches,
        kept: after.kept - before.kept,
    }
}

/// The frames a measurement lists that were not drawn as they were to be; it counts the others.
const UNLIKE_LISTED: usize = 16;

/// Whether a frame drawn as `draw` was one, its times `t` and what it added to its output's
/// glass counts `added`: its blur passes timed if and only if it blurs, and `added` as
/// `expected`; else what it was.
fn drawn_as(
    draw: Draw,
    t: &PassTimes,
    added: GlassStats,
    expected: GlassStats,
) -> Result<(), String> {
    if t.blur.is_some() != draw.blurs() || added != expected {
        return Err(format!(
            "{draw:?}: blur passes {:?}, counts added {added:?} where {expected:?}",
            t.blur
        ));
    }
    Ok(())
}

/// One offscreen 4K frame of `windows` drawn as `draw` with `filter`, after `delay`
/// iterations of the delay pass (which keeps the GPU's clock up, as a busy desktop does):
/// its passes' times.
fn frame(
    renderer: &mut Renderer,
    scene: &mut SceneBuffer,
    backdrops: &mut Backdrops,
    windows: &[Window],
    filter: BlurFilter,
    draw: Draw,
    delay: u32,
) -> PassTimes {
    let size = scene.size();
    let mut f = renderer.offscreen_frame(scene, backdrops);
    if delay > 0 {
        f.delay(delay).expect("a delay");
    }
    record(&mut f, size, windows, filter, draw);
    let encoded = f
        .finish_with(EncodeDamage::Full, &sdr(), &[])
        .expect("a frame");
    wait(&encoded.fence);
    renderer.gpu().maintain().expect("the device lives");
    match renderer.frame_times(encoded.fence.point()) {
        FrameTimes::Measured(t) => t,
        other => panic!("the frame's times: {other:?}"),
    }
}

fn record(
    f: &mut FrameRecorder<'_>,
    size: Size<i32, Framebuffer>,
    windows: &[Window],
    filter: BlurFilter,
    draw: Draw,
) {
    let (width, height) = (size.w(), size.h());
    for op in busy_scene::<Texture>(width, height) {
        f.record(op);
    }
    let below: Vec<Rect<i32, Framebuffer>> = match draw {
        Draw::Blurred | Draw::BlurredInOneBatch => vec![full(width, height)],
        Draw::Reused | Draw::KeptStale | Draw::TintOnly => Vec::new(),
    };
    // The glasses of window i are ids from first[i], in its order.
    let mut first = Vec::with_capacity(windows.len());
    let mut id = 0;
    for w in windows {
        first.push(id + 1);
        id += w.glasses.len() as u64;
    }
    let glasses = |i: usize| {
        (first[i]..)
            .zip(&windows[i].glasses)
            .map(move |(id, &region)| Glass {
                id: GlassId(id),
                context: 0,
                region,
                filter,
            })
    };
    let capture =
        |f: &mut FrameRecorder<'_>, i: usize| -> Vec<(BackdropKey, Rect<i32, Framebuffer>)> {
            glasses(i)
                .map(|glass| (f.glass(&glass, &below), glass.region))
                .collect()
        };
    let kept =
        |f: &mut FrameRecorder<'_>, i: usize| -> Vec<(BackdropKey, Rect<i32, Framebuffer>)> {
            glasses(i)
                .map(|glass| {
                    let key = f
                        .glass_kept(&glass, true)
                        .expect("a kept blur: the frames before blurred every glass");
                    f.glass_drawn(&key);
                    (key, glass.region)
                })
                .collect()
        };
    let mut early: Vec<Vec<_>> = match draw {
        Draw::BlurredInOneBatch => (0..windows.len()).map(|i| capture(f, i)).collect(),
        Draw::Blurred | Draw::Reused | Draw::KeptStale | Draw::TintOnly => Vec::new(),
    };
    for (i, w) in windows.iter().enumerate() {
        let keys = match draw {
            Draw::BlurredInOneBatch => std::mem::take(&mut early[i]),
            Draw::Blurred | Draw::Reused => capture(f, i),
            Draw::KeptStale => kept(f, i),
            Draw::TintOnly => Vec::new(),
        };
        for (key, region) in keys {
            f.record(DrawOp::Glass {
                key,
                shape: RoundedRect {
                    rect: region.to_f64(),
                    radii: CornerRadii::SQUARE,
                },
                map: Homography::identity(),
                clip: None,
                damage: vec![region],
            });
        }
        f.record(DrawOp::Solid {
            dst: w.frame,
            damage: vec![w.frame],
            color: premultiplied(0x22, 0x22, 0x22, 0x55),
        });
        if !w.client.is_empty() {
            f.record(DrawOp::Solid {
                dst: w.client,
                damage: vec![w.client],
                color: premultiplied(200, 200, 190, 255),
            });
        }
    }
}

fn area(rs: impl IntoIterator<Item = Rect<i32, Framebuffer>>) -> f64 {
    rs.into_iter()
        .map(|r| f64::from(r.width()) * f64::from(r.height()))
        .sum::<f64>()
        / 1e6
}

/// The median and the 90th percentile of `v`.
fn median_p90(mut v: Vec<Duration>) -> (Duration, Duration) {
    v.sort();
    (v[v.len() / 2], v[(v.len() * 9 / 10).min(v.len() - 1)])
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

/// A 256x160 busy scene and its Gaussian blur of deviation `sigma` over its middle (CPU,
/// separable, truncated at 4 deviations, the edge repeated), in 8-bit codes.
struct GaussianScene {
    sigma: f64,
    region: Rect<i32, Framebuffer>,
    /// The Gaussian's red, green and blue over `region`, row by row.
    gaussian: Vec<[f64; 3]>,
}

impl GaussianScene {
    const W: i32 = 256;
    const H: i32 = 160;

    fn new(sigma: f64) -> Self {
        let (w, h) = (Self::W, Self::H);
        let mut plain = RefFrame::new(w as u32, h as u32, Fourcc::ARGB8888);
        for op in busy_scene(w, h) {
            plain.record(op);
        }
        let scene = plain.finish(&EncodeDamage::Full, None);
        let region = rect(64, 40, 192, 120);
        let reach = (4.0 * sigma).ceil() as i32;
        let kernel: Vec<f64> = (-reach..=reach)
            .map(|i| (-(f64::from(i) * f64::from(i)) / (2.0 * sigma * sigma)).exp())
            .collect();
        let total: f64 = kernel.iter().sum();
        let px = |x: i32, y: i32| {
            let [r, g, b, _] = scene.rgba(x.clamp(0, w - 1) as u32, y.clamp(0, h - 1) as u32);
            [f64::from(r), f64::from(g), f64::from(b)]
        };
        let (top, bottom) = (region.top() - reach, region.bottom() + reach);
        let rows: Vec<Vec<[f64; 3]>> = (top..bottom)
            .map(|y| {
                (region.left()..region.right())
                    .map(|x| {
                        let mut v = [0.0; 3];
                        for (i, k) in (-reach..=reach).zip(&kernel) {
                            let p = px(x + i, y);
                            for c in 0..3 {
                                v[c] += k * p[c] / total;
                            }
                        }
                        v
                    })
                    .collect()
            })
            .collect();
        let mut gaussian = Vec::new();
        for y in region.top()..region.bottom() {
            let near = &rows[(y - reach - top) as usize..=(y + reach - top) as usize];
            for x in 0..region.width() as usize {
                let mut v = [0.0; 3];
                for (row, k) in near.iter().zip(&kernel) {
                    for c in 0..3 {
                        v[c] += k * row[x][c] / total;
                    }
                }
                gaussian.push(v);
            }
        }
        Self {
            sigma,
            region,
            gaussian,
        }
    }

    /// The distance of `filter`'s blur (of this deviation) from the Gaussian: the mean and
    /// the largest absolute difference over the color channels, in 8-bit codes.
    fn distance(&self, filter: BlurFilter) -> (f64, f64) {
        assert_eq!(filter.radius(), self.sigma);
        let mut cpu = RefFrame::new(Self::W as u32, Self::H as u32, Fourcc::ARGB8888);
        for op in busy_scene(Self::W, Self::H) {
            cpu.record(op);
        }
        let key = cpu.capture(self.region, BackdropEffect::Blur(filter));
        cpu.record(DrawOp::Backdrop {
            key,
            dst: self.region,
            damage: vec![self.region],
        });
        let blurred = cpu.finish(&EncodeDamage::Full, None);
        let (mut sum, mut max, mut n) = (0.0, 0.0f64, 0.0);
        let mut at = self.gaussian.iter();
        for y in self.region.top()..self.region.bottom() {
            for x in self.region.left()..self.region.right() {
                let g = at.next().expect("a pixel");
                let b = blurred.rgba(x as u32, y as u32);
                for c in 0..3 {
                    let d = (f64::from(b[c]) - g[c]).abs();
                    sum += d;
                    max = max.max(d);
                    n += 1.0;
                }
            }
        }
        (sum / n, max)
    }
}

/// Where a measurement writes: the directory the environment variable `var` names, else the
/// test's artifacts.
fn out_dir(env: &GpuTestEnv, var: &str) -> PathBuf {
    let dir = std::env::var_os(var).map_or_else(|| env.artifact_dir(), PathBuf::from);
    std::fs::create_dir_all(&dir).expect("the output directory");
    dir
}

/// The measurement: see the module documentation. The cases take turns over 60 rounds
/// (after 10), each frame once with the GPU idle before it and once after a 2 ms delay pass;
/// the times are the medians and 90th percentiles of each.
#[test]
#[ignore = "a measurement: U8's re-measure of P0's (6)"]
fn u8_blur_time_at_4k() {
    let env = GpuTestEnv::for_timing("u8_blur_time_at_4k");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let mut scene = renderer.create_scene(frame_size(W, H)).expect("a scene");
    let (rounds, warm_up) = (60, 10);
    let filter = BlurFilter::new(RADIUS);
    let delay = 2 * FrameRecorder::DELAY_ITERATIONS_PER_MS;
    let cases = cases();
    let mut report = format!(
        "U8 backdrop blur, 3840x2160 FP16 scene, validation off, {rounds} rounds after {warm_up}, cases interleaved\n\
         radius {RADIUS} px (24 logical at 1.5): {} halvings, disc {:.2} texels, {} taps, grain {:.4}\n\
         columns: median / p90 with the GPU idle before the frame; median / p90 after a 2 ms delay pass\n",
        filter.level(),
        filter.disc(),
        filter.taps(),
        filter.grain()
    );
    // Each case keeps its backdrops: its chain's images and its glasses' are reused.
    let mut backdrops: Vec<Backdrops> = cases.iter().map(|_| Backdrops::new()).collect();
    let draws = [Draw::Blurred, Draw::Reused, Draw::TintOnly];
    // [case][draw][idle, clocked] -> (blur pass times, frame times)
    let mut samples =
        vec![vec![[(Vec::new(), Vec::new()), (Vec::new(), Vec::new())]; 3]; cases.len()];
    // Each case's batches, as its first frame that blurs runs them (every one runs as many).
    let mut batches: Vec<Option<u64>> = vec![None; cases.len()];
    let (mut unlike, mut unlike_frames) = (Vec::new(), 0usize);
    for round in 0..rounds + warm_up {
        for (i, (name, windows)) in cases.iter().enumerate() {
            let glasses: u64 = windows.iter().map(|w| w.glasses.len() as u64).sum();
            for (d, &draw) in draws.iter().enumerate() {
                for (c, &delay) in [0, delay].iter().enumerate() {
                    let before = backdrops[i].glass_stats();
                    let t = frame(
                        &mut renderer,
                        &mut scene,
                        &mut backdrops[i],
                        windows,
                        filter,
                        draw,
                        delay,
                    );
                    let added = added(before, backdrops[i].glass_stats());
                    let ran = if draw.blurs() {
                        *batches[i].get_or_insert(added.batches)
                    } else {
                        0
                    };
                    if let Err(e) = drawn_as(draw, &t, added, draw.adds(glasses, ran)) {
                        unlike_frames += 1;
                        if unlike.len() < UNLIKE_LISTED {
                            unlike.push(format!("{name}, round {round}: {e}"));
                        }
                    }
                    if round >= warm_up {
                        let (blur, total) = &mut samples[i][d][c];
                        blur.push(t.blur.unwrap_or_default());
                        total.push(t.total());
                    }
                }
            }
        }
    }
    let mut plan_case = (Duration::ZERO, Duration::ZERO);
    for (i, (name, windows)) in cases.iter().enumerate() {
        let read = area(windows.iter().flat_map(|w| {
            w.glasses
                .iter()
                .filter_map(|&g| filter.read_region(g, frame_size(W, H)))
                .collect::<Vec<_>>()
        }));
        let visible = area(windows.iter().flat_map(|w| w.glasses.clone()));
        let glasses: usize = windows.iter().map(|w| w.glasses.len()).sum();
        report += &format!(
            "{name}: {glasses} glasses, {} batches, read {read:.2} Mpx, visible {visible:.2} Mpx\n",
            batches[i].unwrap_or_default()
        );
        let mut line = |what: &str, d: usize, of_blur: bool| {
            let pick = |c: usize| {
                let (blur, total) = &samples[i][d][c];
                median_p90(if of_blur { blur.clone() } else { total.clone() })
            };
            let ((im, ip), (cm, cp)) = (pick(0), pick(1));
            report += &format!(
                "  {what}: {:.3} / {:.3} ms; {:.3} / {:.3} ms\n",
                ms(im),
                ms(ip),
                ms(cm),
                ms(cp)
            );
            (im.max(cm), ip.max(cp))
        };
        let blur = line("blur passes, blurred anew", 0, true);
        line("frame, blurred anew", 0, false);
        line("frame, the reused blurs", 1, false);
        line("frame, the tint alone", 2, false);
        if *name == "3 windows (the plan's case)" {
            plan_case = blur;
        }
        let diff = |d: usize, c: usize| {
            let (a, b) = (
                median_p90(samples[i][d][c].1.clone()).0,
                median_p90(samples[i][2][c].1.clone()).0,
            );
            ms(a) - ms(b)
        };
        report += &format!(
            "  frame with blur − tint alone (medians): {:.3} ms idle, {:.3} ms clocked; reused − tint alone: {:.3}, {:.3}\n",
            diff(0, 0),
            diff(0, 1),
            diff(1, 0),
            diff(1, 1)
        );
    }
    report += &format!(
        "the plan's case (3 windows, blurred anew every frame): blur passes median {:.3} ms, p90 {:.3} ms (the worse of the two clocks) against the stop point 1 ms: {}\n",
        ms(plan_case.0),
        ms(plan_case.1),
        if plan_case.0 <= Duration::from_millis(1) {
            "within"
        } else {
            "OVER"
        }
    );

    // C3-7: the candidates of the filter in the plan's case (the taps cost in the glass's
    // draw, a scene pass; the halvings in the blur passes), the GPU idle before each frame,
    // and their distance from a Gaussian (CPU, at 12 px, the same taps and halvings shifted
    // alike).
    report += "candidates (the plan's case, blurred anew, the GPU idle before the frame; blur passes and frame medians / p90; \
               Gaussian distance at radius 12 px, mean / max codes):\n";
    let plan_windows = &cases[5].1;
    let gaussian = GaussianScene::new(12.0);
    let mut candidates = Vec::new();
    for taps in [8, 12, 16] {
        for shift in [-1i8, 0, 1] {
            for grain in [0.0, BlurFilter::GRAIN] {
                candidates.push((taps, shift, grain));
            }
        }
    }
    for (taps, shift, grain) in candidates {
        let candidate = BlurFilter::new(RADIUS)
            .with_taps(taps)
            .with_level_shift(shift)
            .with_grain(grain);
        let mut b = Backdrops::new();
        let (mut blur, mut total) = (Vec::new(), Vec::new());
        for n in 0..(20 + warm_up) {
            let t = frame(
                &mut renderer,
                &mut scene,
                &mut b,
                plan_windows,
                candidate,
                Draw::Blurred,
                0,
            );
            if n >= warm_up {
                blur.push(t.blur.unwrap_or_default());
                total.push(t.total());
            }
        }
        let ((bm, bp), (tm, tp)) = (median_p90(blur), median_p90(total));
        let small = BlurFilter::new(12.0)
            .with_taps(taps)
            .with_level_shift(shift)
            .with_grain(grain);
        let (mean, max) = gaussian.distance(small);
        report += &format!(
            "  {taps} taps, {} halvings (shift {shift:+}), grain {:.4}: blur {:.3} / {:.3} ms, frame {:.3} / {:.3} ms; Gaussian {mean:.2} / {max:.1}\n",
            candidate.level(),
            candidate.grain(),
            ms(bm),
            ms(bp),
            ms(tm),
            ms(tp)
        );
    }
    let path = out_dir(&env, "KOKE_U8_OUT").join("u8_blur_time.txt");
    std::fs::write(&path, &report).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    println!("{report}");
    assert_eq!(
        unlike_frames, 0,
        "each frame blurs, reuses or draws the tint alone as it is drawn (the first: {unlike:?})"
    );
    assert!(ms(plan_case.1) < 30.0, "a gross overrun: {report}");
    drop((scene, backdrops, renderer));
    env.finish();
}

/// One output of the area sweep (judgment-log 133): its scene and scale, the frame of its
/// windows (a title bar and a border, physical px), and the boxes of the windows it may show
/// in the order the cases add them (each case shows the first N, the first added lowest),
/// staggered from `first` by `step` each.
struct Sweep {
    name: &'static str,
    w: i32,
    h: i32,
    scale: f64,
    bar: i32,
    border: i32,
    boxes: [(i32, i32); MAX_WINDOWS],
    first: (i32, i32),
    step: (i32, i32),
}

/// The glasses' radius, logical px: U8's ([`RADIUS`] is it at 1.5).
const LOGICAL_RADIUS: f64 = 24.0;

/// DP-2 (3840x2160 at 1.5) with the window boxes of the user's log there (five sizes, a
/// maximized window, two sizes again), and the 1080p outputs (at 1) with the same logical
/// windows.
fn sweeps() -> [Sweep; 2] {
    [
        Sweep {
            name: "3840x2160 at 1.5",
            w: 3840,
            h: 2160,
            scale: 1.5,
            bar: 42,
            border: 5,
            boxes: [
                (2283, 1386),
                (1808, 1266),
                (2501, 1398),
                (1209, 947),
                (2316, 1314),
                (3840, 2160),
                (2283, 1386),
                (2501, 1398),
            ],
            first: (100, 60),
            step: (160, 100),
        },
        Sweep {
            name: "1920x1080 at 1",
            w: 1920,
            h: 1080,
            scale: 1.0,
            bar: 28,
            border: 3,
            boxes: [
                (1522, 924),
                (1205, 844),
                (1667, 932),
                (806, 631),
                (1544, 876),
                (1920, 1080),
                (1522, 924),
                (1667, 932),
            ],
            first: (50, 30),
            step: (80, 50),
        },
    ]
}

impl Sweep {
    fn size(&self) -> Size<i32, Framebuffer> {
        frame_size(self.w, self.h)
    }

    fn filter(&self) -> BlurFilter {
        BlurFilter::new(LOGICAL_RADIUS * self.scale)
    }

    /// The blur area of the output's frame: twice its pixels (m6-plan 4.11), Mpx.
    fn cap(&self) -> f64 {
        2.0 * f64::from(self.w) * f64::from(self.h) / 1e6
    }

    /// The first `n` windows, each a glass over all of it, each lying over the one before.
    fn windows(&self, n: usize) -> Vec<Window> {
        self.boxes[..n]
            .iter()
            .zip(0..)
            .map(|(&(bw, bh), k)| {
                let x = (self.first.0 + k * self.step.0).min(self.w - bw).max(0);
                let y = (self.first.1 + k * self.step.1).min(self.h - bh).max(0);
                let frame = rect(x, y, x + bw, y + bh);
                let client = rect(
                    x + self.border,
                    y + self.bar,
                    x + bw - self.border,
                    y + bh - self.border,
                );
                Window {
                    glasses: vec![frame],
                    frame,
                    client,
                }
            })
            .collect()
    }
}

/// The median, 90th and 99th percentiles of `v` (nearest rank).
fn percentiles(mut v: Vec<Duration>) -> [Duration; 3] {
    v.sort();
    [50, 90, 99].map(|p| v[(v.len() * p / 100).min(v.len() - 1)])
}

/// The least squares fit of `t ≈ a × batches + b × Mpx` (no constant) over `points` of
/// (batches, read Mpx, t ms): a, b and each point's residual.
fn fit(points: &[(f64, f64, f64)]) -> (f64, f64, Vec<f64>) {
    let (mut s11, mut s12, mut s22, mut s1t, mut s2t) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &(x1, x2, t) in points {
        s11 += x1 * x1;
        s12 += x1 * x2;
        s22 += x2 * x2;
        s1t += x1 * t;
        s2t += x2 * t;
    }
    let det = s11 * s22 - s12 * s12;
    let a = (s1t * s22 - s2t * s12) / det;
    let b = (s11 * s2t - s12 * s1t) / det;
    let residuals = points
        .iter()
        .map(|&(x1, x2, t)| t - a * x1 - b * x2)
        .collect();
    (a, b, residuals)
}

/// The longest frame the sweep submits: it stops before the GPU's watchdogs come near.
const MAX_FRAME: Duration = Duration::from_millis(100);
/// The most windows a case shows.
const MAX_WINDOWS: usize = 8;

/// The cap measurement (judgment-log 133): the GPU time of the blur passes against what the
/// glasses read and in how many batches, every glass blurred anew each frame (the worst case,
/// as with a video behind every window), a batch a window (staggered windows, the usual case)
/// and in one batch (disjoint ones); the frames that reuse the blurs, that draw the kept blurs
/// as glasses past the area draw them (stale) and that draw the tint alone, to compare. The
/// cases take turns over the rounds (after up to 10), each frame once with the GPU idle before
/// it and once after a 2 ms delay pass; then the fit of the blur passes' time over batches and
/// Mpx on each output.
#[test]
#[ignore = "a measurement: the blur's GPU time by read area and batches (judgment-log 133)"]
fn blur_time_by_area() {
    let env = GpuTestEnv::for_timing("blur_time_by_area");
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let rounds: usize = std::env::var("KOKE_BLUR_AREA_ROUNDS").map_or(120, |v| {
        v.parse().expect("KOKE_BLUR_AREA_ROUNDS: a count of rounds")
    });
    assert!(rounds > 0, "KOKE_BLUR_AREA_ROUNDS: at least one round");
    let warm_up = rounds.min(10);
    let delay = 2 * FrameRecorder::DELAY_ITERATIONS_PER_MS;
    let draws = [
        (Draw::Blurred, "blurred anew, a batch a window"),
        (Draw::BlurredInOneBatch, "blurred anew, one batch"),
        (Draw::Reused, "the reused blurs"),
        (Draw::KeptStale, "the kept blurs, drawn stale"),
        (Draw::TintOnly, "the tint alone"),
    ];
    let sweeps = sweeps();
    let mut scenes: Vec<SceneBuffer> = sweeps
        .iter()
        .map(|s| renderer.create_scene(s.size()).expect("a scene"))
        .collect();
    // [sweep][n - 1]: each case keeps its backdrops, so that its kept blurs are reused.
    let cases: Vec<Vec<Vec<Window>>> = sweeps
        .iter()
        .map(|s| (1..=MAX_WINDOWS).map(|n| s.windows(n)).collect())
        .collect();
    let mut backdrops: Vec<Vec<Backdrops>> = cases
        .iter()
        .map(|c| c.iter().map(|_| Backdrops::new()).collect())
        .collect();
    // [sweep][n - 1][draw][idle, clocked] -> (blur pass times, frame times)
    let none = || (Vec::<Duration>::new(), Vec::<Duration>::new());
    let mut samples = vec![vec![vec![[none(), none()]; draws.len()]; MAX_WINDOWS]; sweeps.len()];
    let mut batches = vec![vec![[0u64; 2]; MAX_WINDOWS]; sweeps.len()];
    let (mut unlike, mut unlike_frames) = (Vec::new(), 0usize);
    for round in 0..rounds + warm_up {
        for (s, sweep) in sweeps.iter().enumerate() {
            for (n, windows) in cases[s].iter().enumerate() {
                // One glass a window; staggered windows blur a batch each, and in one batch
                // when captured first.
                let glasses = n as u64 + 1;
                for (d, &(draw, _)) in draws.iter().enumerate() {
                    let ran = match draw {
                        Draw::Blurred => glasses,
                        Draw::BlurredInOneBatch => 1,
                        Draw::Reused | Draw::KeptStale | Draw::TintOnly => 0,
                    };
                    for (c, &delay) in [0, delay].iter().enumerate() {
                        let before = backdrops[s][n].glass_stats();
                        let t = frame(
                            &mut renderer,
                            &mut scenes[s],
                            &mut backdrops[s][n],
                            windows,
                            sweep.filter(),
                            draw,
                            delay,
                        );
                        assert!(
                            t.total() < MAX_FRAME,
                            "{} with {} windows, {draw:?}: a frame of {:.3} ms",
                            sweep.name,
                            n + 1,
                            ms(t.total())
                        );
                        let added = added(before, backdrops[s][n].glass_stats());
                        if d < 2 {
                            batches[s][n][d] = added.batches;
                        }
                        if let Err(e) = drawn_as(draw, &t, added, draw.adds(glasses, ran)) {
                            unlike_frames += 1;
                            if unlike.len() < UNLIKE_LISTED {
                                unlike.push(format!(
                                    "{} with {} windows, round {round}: {e}",
                                    sweep.name,
                                    n + 1
                                ));
                            }
                        }
                        if round >= warm_up {
                            let (blur, total) = &mut samples[s][n][d][c];
                            blur.push(t.blur.unwrap_or_default());
                            total.push(t.total());
                        }
                    }
                }
            }
        }
    }
    let mut report = format!(
        "blur time by area (judgment-log 133): FP16 scenes, validation off, {rounds} rounds after {warm_up}, cases interleaved\n\
         every glass a whole window's, blurred anew each frame (the worst case) or drawn as kept or as the tint alone\n\
         columns: median / p90 / p99 ms with the GPU idle before the frame; the same after a 2 ms delay pass (clocked)\n"
    );
    let mut tsv = String::from(
        "output\tn\tdraw\tglasses\tbatches\tread_mpx\tvisible_mpx\tcap_mpx\tclock\t\
         blur_median_ms\tblur_p90_ms\tblur_p99_ms\tframe_median_ms\tframe_p90_ms\tframe_p99_ms\n",
    );
    let mut worst = Duration::ZERO;
    for (s, sweep) in sweeps.iter().enumerate() {
        let filter = sweep.filter();
        report += &format!(
            "{}: radius {} px ({LOGICAL_RADIUS} logical at {}): {} halvings, {} taps; the cap {:.2} Mpx\n",
            sweep.name,
            filter.radius(),
            sweep.scale,
            filter.level(),
            filter.taps(),
            sweep.cap()
        );
        // [blurred anew a batch a window, in one batch][idle, clocked][median, p90]
        let mut points = vec![[[Vec::new(), Vec::new()], [Vec::new(), Vec::new()]]; 2];
        for (n, windows) in cases[s].iter().enumerate() {
            let read = area(windows.iter().flat_map(|w| {
                w.glasses
                    .iter()
                    .filter_map(|&g| filter.read_region(g, sweep.size()))
                    .collect::<Vec<_>>()
            }));
            let visible = area(windows.iter().flat_map(|w| w.glasses.clone()));
            let glasses: usize = windows.iter().map(|w| w.glasses.len()).sum();
            let (bw, bh) = sweep.boxes[n];
            report += &format!(
                "  {} windows (the last {bw}x{bh}): read {read:.2} Mpx ({:.2}x the cap), visible {visible:.2} Mpx\n",
                n + 1,
                read / sweep.cap()
            );
            for (d, &(draw, what)) in draws.iter().enumerate() {
                let batch_count = match draw {
                    Draw::Blurred | Draw::BlurredInOneBatch => batches[s][n][d],
                    Draw::Reused | Draw::KeptStale | Draw::TintOnly => 0,
                };
                let mut line = match draw {
                    Draw::Blurred | Draw::BlurredInOneBatch => {
                        format!("    {what}, {batch_count} batches:")
                    }
                    Draw::Reused | Draw::KeptStale | Draw::TintOnly => format!("    {what}:"),
                };
                for (c, clock) in ["idle", "clocked"].into_iter().enumerate() {
                    let (blur, total) = &samples[s][n][d][c];
                    let b = percentiles(blur.clone());
                    let f = percentiles(total.clone());
                    if d < 2 {
                        worst = worst.max(b[1]);
                        points[d][c][0].push((batch_count as f64, read, ms(b[0])));
                        points[d][c][1].push((batch_count as f64, read, ms(b[1])));
                        line +=
                            &format!(" blur {:.3} / {:.3} / {:.3},", ms(b[0]), ms(b[1]), ms(b[2]));
                    }
                    line += &format!(
                        " frame {:.3} / {:.3} / {:.3} ms {clock};",
                        ms(f[0]),
                        ms(f[1]),
                        ms(f[2])
                    );
                    tsv += &format!(
                        "{}\t{}\t{what}\t{glasses}\t{batch_count}\t{read:.3}\t{visible:.3}\t{:.3}\t{clock}\t\
                         {:.4}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\t{:.4}\n",
                        sweep.name,
                        n + 1,
                        sweep.cap(),
                        ms(b[0]),
                        ms(b[1]),
                        ms(b[2]),
                        ms(f[0]),
                        ms(f[1]),
                        ms(f[2])
                    );
                }
                report += line.trim_end_matches(';');
                report.push('\n');
            }
        }
        for (c, clock) in ["idle", "clocked"].into_iter().enumerate() {
            for (q, stat) in ["median", "p90"].into_iter().enumerate() {
                let all: Vec<(f64, f64, f64)> =
                    points.iter().flat_map(|p| p[c][q].clone()).collect();
                let (a, b, residuals) = fit(&all);
                let rms =
                    (residuals.iter().map(|r| r * r).sum::<f64>() / residuals.len() as f64).sqrt();
                let shown: Vec<String> = residuals.iter().map(|r| format!("{r:+.3}")).collect();
                report += &format!(
                    "  fit of the blur passes ({clock}, {stat}): t = {a:.4} ms x batches + {b:.4} ms x Mpx; \
                     residuals ms (a batch a window for 1..8 windows, then one batch for 1..8): {}; rms {rms:.3}\n",
                    shown.join(" ")
                );
            }
        }
    }
    let dir = out_dir(&env, "KOKE_BLUR_AREA_OUT");
    for (name, text) in [
        ("blur_time_by_area.txt", &report),
        ("blur_time_by_area.tsv", &tsv),
    ] {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }
    println!("{report}");
    assert_eq!(
        unlike_frames, 0,
        "each frame blurs (staggered windows a batch each, in one batch when captured first), \
         reuses, draws the kept blurs or the tint alone as it is drawn (the first: {unlike:?})"
    );
    assert!(ms(worst) < 30.0, "a gross overrun: {report}");
    drop((scenes, backdrops, renderer));
    env.finish();
}
