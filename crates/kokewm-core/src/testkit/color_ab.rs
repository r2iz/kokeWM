// SPDX-License-Identifier: GPL-3.0-or-later
//! The A/B rule of the color paths' time (m5b-plan 6.4, E3): an output's frames under the
//! same load with the color paths on and off, read from kokeWM's stats lines, compared by the
//! GPU's time, by the M5a prediction against the actual presentation, and by the misses of
//! each cause. The color paths pass when kokeWM's own misses do not grow with them and the
//! GPU's p99 keeps to the budget; the rest is recorded beside the verdicts. A run's misses are
//! few (a sample of the plan's size has some tens at most), so their growth is judged as a
//! count against the rate the allowance permits: the color paths fail when the allowed rate
//! gives as many misses as they had in fewer than [`SIGNIFICANCE`] of runs. The rule thus
//! fails only on that evidence that the rate with them exceeds the rate without and the
//! allowance; it does not prove the difference within the allowance. Its samples
//! ([`MIN_FRAMES`]) are long enough that twice the allowance fails in most runs.
//!
//! A frame is missed when its flip came later than its plan's target by half its interval or
//! more (the headless backend flips on its grid, so a flip is on time or a vblank late). Its
//! cause is m3-plan 3 の 52's, as `tty_report::misses` splits a TTY head's: the client's
//! (late-commit) when the frame's first damage (`t_damage=`, else its render's start) came
//! after the target less what a frame takes (its plan's estimate, else the GPU's largest time
//! of the 60 frames before and a millisecond), otherwise kokeWM's, through the CPU (its commit
//! came at or after the target) or the GPU.

use std::collections::HashMap;
use std::time::Duration;

/// The part of each section left out: the switch of the color paths settles.
pub(crate) const EDGE: Duration = Duration::from_secs(2);
/// How many frames before a missed one the GPU's window spans.
const WINDOW: usize = 60;
/// What the window adds to its largest GPU time.
const MARGIN: Duration = Duration::from_millis(1);
/// The budget of the GPU's time of a frame at p99 (m5b-plan 2.1 の 15, 6.4).
pub(crate) const GPU_P99_BUDGET: Duration = Duration::from_micros(4500);
/// The least allowance of kokeWM's miss rate with the color paths over the rate without:
/// m5b-plan 2.1 の 15's "no more misses" on a sample of the plan's size, as the scheduler's
/// A/B allows (m5a-plan 2.1 の 8 (iii)).
pub(crate) const MISS_ALLOWANCE: f64 = 0.001;
/// How rarely the allowed rate must give a run's count of misses with the color paths for
/// the rule to fail them (one-sided, against the binomial of that rate and their frames).
pub(crate) const SIGNIFICANCE: f64 = 0.05;
/// The frames each half of a run needs (m5b-plan 6.4: at least 3600): enough that the rule
/// fails a rate twice the allowance in most runs, not only three times it.
pub(crate) const MIN_FRAMES: usize = 14400;
/// How long each section of one setting runs (its first [`EDGE`] left out).
pub(crate) const SECTION: Duration = Duration::from_secs(34);
/// The refresh of the A/B's output, in mHz: 59.940 Hz, 60 Hz's class with no whole number
/// of frames to the second, so that the phase at which a timer of whole seconds elsewhere on
/// the machine (another process's GPU work) meets kokeWM's frames crosses a whole frame
/// within each section ([`phase_sweep`]), and both settings meet it at every phase. At 60 Hz
/// it stayed where the run's start put it, and whether that phase fell in kokeWM's GPU work
/// decided how many frames such work cost the run (J-4272).
pub(crate) const REFRESH_MHZ: u32 = 59_940;

/// One frame line of an output, as the A/B reads it (CLOCK_MONOTONIC ns).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FrameLine {
    pub(crate) output: Option<String>,
    pub(crate) submitted: bool,
    pub(crate) t_render: u64,
    pub(crate) t_commit: Option<u64>,
    pub(crate) t_flip: Option<u64>,
    pub(crate) t_damage: Option<u64>,
    pub(crate) t_client_commit: Option<u64>,
    pub(crate) client_fence_wait: Option<u64>,
    pub(crate) target: Option<u64>,
    pub(crate) estimate: Option<u64>,
    pub(crate) interval: Option<u64>,
    /// The GPU's time of the passes together, when measured, and of the scene and the
    /// encode passes.
    pub(crate) gpu: Option<u64>,
    pub(crate) gpu_scene: Option<u64>,
    pub(crate) gpu_encode: Option<u64>,
    /// The line said `gpu=unknown`.
    pub(crate) gpu_unknown: bool,
    /// The color paths the line names (`gpu_color=`), or none.
    pub(crate) color: String,
}

impl FrameLine {
    /// The line `text` of kokeWM's stats file; `None` if it is no frame line.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let fields: HashMap<&str, &str> = text
            .split_whitespace()
            .filter_map(|pair| pair.split_once('='))
            .collect();
        let number = |key: &str| fields.get(key).and_then(|v| v.parse::<u64>().ok());
        let gpu = fields
            .iter()
            .filter(|(key, _)| {
                key.starts_with("gpu_") && **key != "gpu_done" && **key != "gpu_color"
            })
            .map(|(_, value)| value.parse::<u64>().ok())
            .sum::<Option<u64>>()
            .filter(|_| fields.contains_key("gpu_scene"));
        Some(Self {
            output: fields.get("output").map(|v| (*v).to_owned()),
            submitted: fields.get("outcome") == Some(&"submitted"),
            t_render: number("t_render")?,
            t_commit: number("t_commit"),
            t_flip: number("t_frame_done"),
            t_damage: number("t_damage"),
            t_client_commit: number("t_client_commit"),
            client_fence_wait: number("client_fence_wait"),
            target: number("target"),
            estimate: number("estimate"),
            interval: number("interval"),
            gpu,
            gpu_scene: number("gpu_scene"),
            gpu_encode: number("gpu_encode"),
            gpu_unknown: fields.get("gpu") == Some(&"unknown"),
            color: fields
                .get("gpu_color")
                .map_or_else(String::new, |v| (*v).to_owned()),
        })
    }
}

/// Why a frame missed its target.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Cause {
    /// What it shows came too late for any frame to make the target: the client's.
    LateCommit,
    /// kokeWM's commit came at or after the target.
    CompositorCpu,
    /// The commit came in time, the GPU's work did not.
    CompositorGpu,
}

/// The cause of the miss of `lines[i]`, if it missed (see the module documentation).
pub(crate) fn miss(lines: &[FrameLine], i: usize) -> Option<Cause> {
    let line = &lines[i];
    let (target, flip) = (line.target?, line.t_flip?);
    let half = line.interval.unwrap_or(0) / 2;
    if !line.submitted || flip < target + half.max(1) {
        return None;
    }
    let takes = line.estimate.unwrap_or_else(|| {
        let window = lines[i.saturating_sub(WINDOW)..i]
            .iter()
            .filter_map(|l| l.gpu)
            .max()
            .unwrap_or(0);
        window + MARGIN.as_nanos() as u64
    });
    let arrival = line.t_damage.unwrap_or(line.t_render);
    Some(if arrival > target.saturating_sub(takes) {
        Cause::LateCommit
    } else if line.t_commit.is_none_or(|commit| commit >= target) {
        Cause::CompositorCpu
    } else {
        Cause::CompositorGpu
    })
}

/// One setting of the A/B: the frames of its sections after their first [`EDGE`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Half {
    /// The submitted frames that carry a plan and a flip.
    pub(crate) frames: usize,
    /// The submitted frames whose GPU time is unknown (left out of the GPU's distribution).
    pub(crate) gpu_unknown: usize,
    /// The GPU's time of each measured frame, and of its scene and encode passes, ns.
    pub(crate) gpu: Vec<u64>,
    pub(crate) scene: Vec<u64>,
    pub(crate) encode: Vec<u64>,
    /// The flip less the plan's target of each frame, ns.
    pub(crate) presented_after_target: Vec<i64>,
    /// The client's fence waits the frames told, ns.
    pub(crate) fence_waits: Vec<u64>,
    pub(crate) late_commit: usize,
    pub(crate) compositor_cpu: usize,
    pub(crate) compositor_gpu: usize,
    /// The frames that named each set of color paths (`gpu_color=`, empty for none).
    pub(crate) colors: Vec<(String, usize)>,
}

impl Half {
    /// The frames of `lines` (one output's, in order) whose render started in one of the
    /// `sections` (CLOCK_MONOTONIC ns, from and to), after its first [`EDGE`].
    pub(crate) fn of(lines: &[FrameLine], sections: &[(u64, u64)]) -> Self {
        let edge = EDGE.as_nanos() as u64;
        let mut half = Self::default();
        for (i, line) in lines.iter().enumerate() {
            let inside = sections
                .iter()
                .any(|&(from, to)| (from + edge..to).contains(&line.t_render));
            let (Some(target), Some(flip)) = (line.target, line.t_flip) else {
                continue;
            };
            if !inside || !line.submitted {
                continue;
            }
            half.frames += 1;
            match line.gpu {
                Some(gpu) => half.gpu.push(gpu),
                None => half.gpu_unknown += usize::from(line.gpu_unknown),
            }
            half.scene.extend(line.gpu_scene);
            half.encode.extend(line.gpu_encode);
            half.presented_after_target
                .push(flip as i64 - target as i64);
            half.fence_waits.extend(line.client_fence_wait);
            match half.colors.iter_mut().find(|(c, _)| *c == line.color) {
                Some((_, n)) => *n += 1,
                None => half.colors.push((line.color.clone(), 1)),
            }
            match miss(lines, i) {
                Some(Cause::LateCommit) => half.late_commit += 1,
                Some(Cause::CompositorCpu) => half.compositor_cpu += 1,
                Some(Cause::CompositorGpu) => half.compositor_gpu += 1,
                None => {}
            }
        }
        half
    }

    /// kokeWM's misses (the CPU's and the GPU's).
    pub(crate) fn compositor_misses(&self) -> usize {
        self.compositor_cpu + self.compositor_gpu
    }

    /// kokeWM's misses (the CPU's and the GPU's) over its frames; 0 without frames.
    pub(crate) fn compositor_miss_rate(&self) -> f64 {
        if self.frames == 0 {
            return 0.0;
        }
        self.compositor_misses() as f64 / self.frames as f64
    }

    /// The GPU's time at p99, if any was measured.
    pub(crate) fn gpu_p99(&self) -> Option<Duration> {
        percentile(&self.gpu, 99).map(Duration::from_nanos)
    }

    /// A line of its counts and distributions, for the record.
    pub(crate) fn line(&self, name: &str) -> String {
        let ms = |ns: u64| format!("{:.3}", ns as f64 / 1e6);
        let dist = |v: &[u64]| match (percentile(v, 50), percentile(v, 99), v.iter().max()) {
            (Some(a), Some(b), Some(&c)) => {
                format!("p50 {} p99 {} max {} ms", ms(a), ms(b), ms(c))
            }
            _ => "-".to_owned(),
        };
        let after: Vec<u64> = self
            .presented_after_target
            .iter()
            .map(|&d| d.max(0) as u64)
            .collect();
        let unknown_share = if self.frames == 0 {
            0.0
        } else {
            self.gpu_unknown as f64 / self.frames as f64 * 100.0
        };
        format!(
            "{name}: {} frames; GPU {} (unknown {} = {unknown_share:.2} %; scene {}, encode \
             {}); flip after the target {}; client fence waits {} on {} frames; misses \
             kokeWM cpu {} gpu {} ({:.3} %), late-commit {}; color paths {:?}",
            self.frames,
            dist(&self.gpu),
            self.gpu_unknown,
            dist(&self.scene),
            dist(&self.encode),
            dist(&after),
            dist(&self.fence_waits),
            self.fence_waits.len(),
            self.compositor_cpu,
            self.compositor_gpu,
            self.compositor_miss_rate() * 100.0,
            self.late_commit,
            self.colors,
        )
    }
}

/// How long the phase that a timer of `period` falls at in the frames of a refresh of
/// `refresh_mhz` (the headless backend's frame: `1e12 / mHz` ns) takes to go across a whole
/// frame; `None` if `period` is a whole number of frames, where the phase stays.
pub(crate) fn phase_sweep(refresh_mhz: u32, period: Duration) -> Option<Duration> {
    let frame = 1_000_000_000_000 / u128::from(refresh_mhz.max(1));
    let rest = period.as_nanos() % frame;
    let drift = rest.min(frame - rest);
    if drift == 0 {
        return None;
    }
    period.checked_mul(u32::try_from(frame.div_ceil(drift)).ok()?)
}

/// The p-th percentile of `values` (nearest rank), if any.
pub(crate) fn percentile(values: &[u64], p: usize) -> Option<u64> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let last = sorted.len().checked_sub(1)?;
    Some(sorted[(p * last + 50) / 100])
}

/// The chance that `n` frames, each missed with probability `p`, miss `k` or more.
fn at_least(n: usize, p: f64, k: usize) -> f64 {
    if k == 0 {
        return 1.0;
    }
    if k > n || p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return 1.0;
    }
    // P(X < k), term by term from P(X = 0) = (1 - p)^n.
    let mut term = (n as f64 * (1.0 - p).ln()).exp();
    let mut below = 0.0;
    for i in 0..k {
        below += term;
        term *= (n - i) as f64 / (i + 1) as f64 * p / (1.0 - p);
    }
    (1.0 - below).max(0.0)
}

/// One verdict of the rule, and what it compared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Verdict {
    pub(crate) passed: bool,
    pub(crate) text: String,
}

/// The rule's verdicts on the halves `on` (the color paths taken) and `off`, each of at least
/// `min_frames` frames: enough frames in each; kokeWM's misses with the color paths no more
/// than the rate without and [`MISS_ALLOWANCE`] gives in [`SIGNIFICANCE`] of runs; the GPU's
/// p99 with them within [`GPU_P99_BUDGET`].
pub(crate) fn verdicts(on: &Half, off: &Half, min_frames: usize) -> Vec<Verdict> {
    let mut verdicts = Vec::new();
    for (name, half) in [("on", on), ("off", off)] {
        verdicts.push(Verdict {
            passed: half.frames >= min_frames,
            text: format!("{name}: {} frames (at least {min_frames})", half.frames),
        });
    }
    let allowed = off.compositor_miss_rate() + MISS_ALLOWANCE;
    let chance = at_least(on.frames, allowed, on.compositor_misses());
    verdicts.push(Verdict {
        passed: chance >= SIGNIFICANCE,
        text: format!(
            "kokeWM's misses with the color paths {} of {} ({:.3} %) against without {:.3} % \
             + {:.1} %: that rate gives as many in {:.1} % of runs (at least {:.0} %)",
            on.compositor_misses(),
            on.frames,
            on.compositor_miss_rate() * 100.0,
            off.compositor_miss_rate() * 100.0,
            MISS_ALLOWANCE * 100.0,
            chance * 100.0,
            SIGNIFICANCE * 100.0
        ),
    });
    let p99 = on.gpu_p99();
    verdicts.push(Verdict {
        passed: p99.is_some_and(|p| p <= GPU_P99_BUDGET),
        text: format!("the GPU's p99 with the color paths {p99:?} <= {GPU_P99_BUDGET:?}"),
    });
    verdicts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Another process's GPU work on a timer of whole seconds (every 5 s, about 1.4 ms, at the
    /// same phase of CLOCK_MONOTONIC in runs hours apart: J-4272) meets kokeWM's frames at a
    /// phase that crosses a whole frame within each section's measured part, so both settings
    /// meet it at every phase of their frames. Where a run's start put it at a whole number of
    /// frames to the second, it stayed at one phase, and whether that phase fell in kokeWM's
    /// GPU work decided how many frames it cost the run.
    #[test]
    fn a_timer_of_whole_seconds_crosses_the_frame_within_each_section() {
        for seconds in 1..=10 {
            let sweep = phase_sweep(REFRESH_MHZ, Duration::from_secs(seconds));
            assert!(
                sweep.is_some_and(|sweep| sweep <= SECTION - EDGE),
                "a timer of {seconds} s: its phase crosses a frame in {sweep:?}"
            );
        }
        assert_eq!(
            phase_sweep(60_000, Duration::from_secs(5)),
            Some(Duration::from_secs(5 * 83_334)),
            "at 60 Hz a frame is 16666666 ns: 200 ns a period"
        );
        assert_eq!(phase_sweep(50_000, Duration::from_secs(1)), None);
    }

    const MS: u64 = 1_000_000;

    fn line(t_render: u64, target: u64, flip: u64) -> FrameLine {
        FrameLine {
            submitted: true,
            t_render,
            t_commit: Some(t_render + MS),
            t_flip: Some(flip),
            t_damage: Some(t_render),
            target: Some(target),
            interval: Some(16 * MS),
            gpu: Some(2 * MS),
            ..FrameLine::default()
        }
    }

    /// A stats line reads as the A/B reads it: its times, its plan, its GPU's passes
    /// together, its color paths; a line without `t_render` is none.
    #[test]
    fn a_stats_line_parses() {
        let text = "output=HEADLESS-1 seq=3 t_render=100 t_commit=150 t_frame_done=900 \
                    t_damage=80 t_client_commit=90 client_fence_wait=7 outcome=submitted target=900 \
                    class=composite estimate=300 start_reason=planned start_offset=10 \
                    refresh=fixed interval=16666667 gpu_done=1 gpu_upload=1 gpu_scene=20 \
                    gpu_backdrop=0 gpu_encode=300 gpu_capture=0 gpu_tone_map=4000 \
                    gpu_color=decode+yuv wakeups=2";
        let line = FrameLine::parse(text).expect("a frame line");
        assert_eq!(
            line,
            FrameLine {
                output: Some("HEADLESS-1".to_owned()),
                submitted: true,
                t_render: 100,
                t_commit: Some(150),
                t_flip: Some(900),
                t_damage: Some(80),
                t_client_commit: Some(90),
                client_fence_wait: Some(7),
                target: Some(900),
                estimate: Some(300),
                interval: Some(16_666_667),
                gpu: Some(4321),
                gpu_scene: Some(20),
                gpu_encode: Some(300),
                gpu_unknown: false,
                color: "decode+yuv".to_owned(),
            }
        );
        let unknown = FrameLine::parse("seq=1 t_render=5 outcome=submitted gpu=unknown wakeups=0")
            .expect("a frame line");
        assert_eq!((unknown.gpu, unknown.gpu_unknown), (None, true));
        assert_eq!(FrameLine::parse("seq=1 outcome=skipped"), None);
    }

    /// m3-plan 3 の 52's causes: a flip on its target is no miss; one a vblank late is the
    /// client's when its first damage came after the target less the estimate, kokeWM's CPU's
    /// when its commit came at or after the target, else the GPU's.
    #[test]
    fn a_miss_has_its_cause() {
        let target = 100 * MS;
        let on_time = line(80 * MS, target, target);
        let late = target + 16 * MS;
        let mut client = line(80 * MS, target, late);
        client.t_damage = Some(97 * MS);
        client.estimate = Some(5 * MS);
        let mut cpu = line(80 * MS, target, late);
        cpu.t_commit = Some(target);
        let gpu = line(80 * MS, target, late);
        let lines = [on_time, client, cpu, gpu];
        assert_eq!(
            (0..4).map(|i| miss(&lines, i)).collect::<Vec<_>>(),
            [
                None,
                Some(Cause::LateCommit),
                Some(Cause::CompositorCpu),
                Some(Cause::CompositorGpu)
            ]
        );
        // Without an estimate the window of the GPU's times before (2 ms) and a margin.
        let mut window = lines.to_vec();
        window[1].estimate = None;
        window[1].t_damage = Some(target - 3 * MS - MS / 2);
        assert_eq!(
            miss(&window, 1),
            Some(Cause::CompositorGpu),
            "before the 3 ms"
        );
        window[1].t_damage = Some(target - 2 * MS - MS / 2);
        assert_eq!(miss(&window, 1), Some(Cause::LateCommit), "within the 3 ms");
    }

    /// The rule judges a run's count of kokeWM's misses against the rate the allowance
    /// permits, not one run's rate against it: on samples of about 3840 frames the same tree
    /// gave 0 to 5 misses with the color paths (integration of M5b's wave 5), so a count that
    /// rate gives often passes and one it gives rarely fails. It is evidence of a rate over
    /// the allowance, not a bound under it: how often a rate over it passes is the samples'
    /// length (`the_rules_samples_catch_twice_the_allowance`).
    #[test]
    fn the_rule_judges_the_misses_by_the_allowed_rate_not_one_runs_count() {
        let half = |frames: usize, misses: usize| Half {
            frames,
            compositor_gpu: misses,
            gpu: vec![2 * MS; 10],
            ..Half::default()
        };
        let passed = |v: Vec<Verdict>| v.iter().all(|v| v.passed);
        assert!(
            passed(verdicts(&half(3835, 5), &half(3840, 0), 3600)),
            "5 of 3835: the allowed 0.1 % gives 5 or more in a third of the runs"
        );
        assert!(passed(verdicts(&half(3835, 5), &half(3840, 1), 3600)));
        assert!(
            !passed(verdicts(&half(3840, 12), &half(3840, 0), 3600)),
            "12 of 3840: three times the allowance"
        );
        assert!(!passed(verdicts(&half(3840, 20), &half(3840, 5), 3600)));
    }

    /// The binomial of `n` frames each missed with probability `p`: the chance of each count
    /// from 0, up to where the rest is below 1e-12.
    fn binomial(n: usize, p: f64) -> Vec<f64> {
        let mut chances = Vec::new();
        let mut term = (n as f64 * (1.0 - p).ln()).exp();
        let mut total = 0.0;
        for k in 0..=n {
            chances.push(term);
            total += term;
            if 1.0 - total < 1e-12 && k as f64 > n as f64 * p {
                break;
            }
            term *= (n - k) as f64 / (k + 1) as f64 * p / (1.0 - p);
        }
        chances
    }

    /// The chance that the rule passes a run of [`MIN_FRAMES`] frames in each half whose
    /// true rates of kokeWM's misses are `off` without the color paths and `on` with them.
    fn pass_chance(off: f64, on: f64) -> f64 {
        let half = |misses: usize| Half {
            frames: MIN_FRAMES,
            compositor_gpu: misses,
            gpu: vec![2 * MS; 10],
            ..Half::default()
        };
        let mut chance = 0.0;
        for (off_misses, p_off) in binomial(MIN_FRAMES, off).into_iter().enumerate() {
            for (on_misses, p_on) in binomial(MIN_FRAMES, on).into_iter().enumerate() {
                if !verdicts(&half(on_misses), &half(off_misses), MIN_FRAMES)
                    .iter()
                    .all(|v| v.passed)
                {
                    // More misses with the color paths fail too.
                    break;
                }
                chance += p_off * p_on;
            }
        }
        chance
    }

    /// The rule fails a run only on 5 % evidence that the misses with the color paths exceed
    /// the rate without and the allowance; it does not prove the difference is within it. Its
    /// samples must be long enough that a rate twice the allowance over the rate without
    /// fails in most runs (CP-M5b-5's L3-1: at 3840 frames it passed 58 % of them), while
    /// one at the allowance still passes in 90 % of runs or more.
    #[test]
    fn the_rules_samples_catch_twice_the_allowance() {
        let twice = pass_chance(0.0003, 0.0023);
        assert!(
            twice <= 0.2,
            "twice the allowance passes {:.1} % of runs of {MIN_FRAMES} frames",
            twice * 100.0
        );
        let at = pass_chance(0.0003, 0.0013);
        assert!(
            at >= 0.9,
            "the allowance passes {:.1} % of runs of {MIN_FRAMES} frames",
            at * 100.0
        );
    }

    /// A half counts its sections' frames after their first two seconds, and the rule
    /// passes the color paths while kokeWM's misses do not grow past the allowance and the
    /// GPU keeps to its budget.
    #[test]
    fn the_rule_compares_kokewms_misses_and_the_gpus_budget() {
        let s = 1_000 * MS;
        let mut lines = Vec::new();
        for n in 0..300u64 {
            let start = n * 16 * MS;
            lines.push(line(start, start + 10 * MS, start + 10 * MS));
        }
        let edge = 2 * s / (16 * MS);
        let all = Half::of(&lines, &[(0, 300 * 16 * MS)]);
        assert_eq!(all.frames as u64, 300 - edge);
        assert_eq!(all.compositor_miss_rate(), 0.0);
        assert_eq!(all.gpu_p99(), Some(Duration::from_millis(2)));

        let mut missing = lines.clone();
        for l in missing.iter_mut().skip(200).take(3) {
            l.t_flip = l.target.map(|t| t + 16 * MS);
        }
        let worse = Half::of(&missing, &[(0, 300 * 16 * MS)]);
        assert_eq!(worse.compositor_gpu, 3);
        let passed = |v: Vec<Verdict>| v.iter().all(|v| v.passed);
        assert!(passed(verdicts(&all, &all, 100)));
        assert!(!passed(verdicts(&worse, &all, 100)), "three more misses");
        assert!(passed(verdicts(&all, &worse, 100)), "fewer misses");
        assert!(!passed(verdicts(&all, &all, 1000)), "too few frames");
        let mut slow = all.clone();
        slow.gpu = vec![5 * MS; 10];
        assert!(!passed(verdicts(&slow, &all, 100)), "over the budget");

        let line = worse.line("on");
        assert!(
            line.starts_with("on: 175 frames; GPU p50 2.000 p99 2.000 max 2.000 ms")
                && line.contains("misses kokeWM cpu 0 gpu 3 (1.714 %), late-commit 0"),
            "{line}"
        );
    }
}
