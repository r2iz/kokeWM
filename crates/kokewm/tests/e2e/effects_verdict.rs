// SPDX-License-Identifier: GPL-3.0-or-later
//! The verdicts of the effects' heavy runs (`headless_effects`; m4-plan 2.1 の 5 and 9, 6.3),
//! from what the runs recorded:
//!
//! - **The load** (`headless_effects_budget_3out`): the frames of the output that stands for
//!   DP-2, drawn once with the effects at their defaults and once with none, under the same
//!   load. With the effects, the 99th percentile of a frame's GPU time is at most 4.5 ms, and
//!   kokeWM's GPU misses no more vblanks than without them plus one, per 10,000 due flips
//!   (the misses split by cause as the TTY report splits them, m3-plan 3 の 52). Only a
//!   load that did its plan is judged (CP-M4-R1 S3-4): each phase ran at least 95 % of its
//!   ticks and captures, and the two phases' counts (video frames, windows opened,
//!   minimized and closed, captures) are within 5 % (at least 2) of each other; any other
//!   load is no measurement, neither passed nor failed.
//! - **The soak** (`headless_effects_soak`): the samples taken in the quiets of the run (every
//!   30 minutes, after 5 s without a change). At each, the offscreen pool holds no idle image;
//!   no kind of the census holds more after the first two hours than its most in them; and
//!   the resident memory grows by at most 1 MiB an hour after the first hour (the slope of
//!   its least-squares line). A soak with nothing to judge fails: no sample after the first
//!   two hours, or fewer than two of the resident memory after the first hour (CP-M4-4's
//!   R5-3). Its verdict names its length, and one shorter than S8's 8 hours as not the
//!   gate's soak.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::stats_log::TtyFrameLine;
use crate::tty_report::flips::{Modesets, flips};
use crate::tty_report::misses::causes;

/// The most GPU time the 99th percentile of DP-2's frames may take with the effects.
pub(crate) const P99_BUDGET_NS: u64 = 4_500_000;
/// How many more of kokeWM's GPU misses per 10,000 due flips the effects may add.
pub(crate) const EXTRA_MISSES_PER_10K: f64 = 1.0;
/// The census kind of the offscreen pool's idle images.
pub(crate) const POOL_IDLE: &str = "gpu.image.pool_idle";
/// How long the census may grow before its kinds' maxima are the soak's bounds.
pub(crate) const SETTLING: Duration = Duration::from_secs(2 * 3600);
/// How long the resident memory may settle before its slope counts.
pub(crate) const RSS_SETTLING: Duration = Duration::from_secs(3600);
/// The most the resident memory may grow per hour after it settled.
pub(crate) const RSS_SLOPE_KIB_PER_HOUR: f64 = 1024.0;
/// The least share of its plan (ticks, captures) a phase of the load must do to be a
/// measurement, in percent.
pub(crate) const PLAN_SHARE_PERCENT: u64 = 95;
/// How far apart the two phases' counts (video frames, opens, minimizes, closes, captures)
/// may be: this percent of the larger, and at least [`PHASE_SPREAD_LEAST`].
pub(crate) const PHASE_SPREAD_PERCENT: u64 = 5;
pub(crate) const PHASE_SPREAD_LEAST: u64 = 2;
/// How many hours the soak of S8's gate runs (m4-plan 7.0).
pub(crate) const GATE_SOAK_HOURS: u64 = 8;

/// What one phase of the load recorded of one head: its frames' GPU times, its due flips and
/// the misses of kokeWM's GPU among them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LoadPhase {
    pub(crate) gpu_ns: Vec<u64>,
    pub(crate) due: usize,
    pub(crate) gpu_misses: usize,
}

impl LoadPhase {
    /// The phase of `lines`, one head's frame lines in `seq` order.
    pub(crate) fn of(lines: &[TtyFrameLine]) -> Self {
        let f = flips(lines, &[], Modesets::AtResumes);
        let c = causes(lines, &f.missed);
        Self {
            gpu_ns: lines
                .iter()
                .filter_map(|l| l.flip.gpu.map(|g| g.total()))
                .collect(),
            due: f.due.len(),
            gpu_misses: c.compositor_gpu.len(),
        }
    }

    /// The 99th percentile of the frames' GPU time (nearest rank), if any was measured.
    pub(crate) fn p99_ns(&self) -> Option<u64> {
        let mut sorted = self.gpu_ns.clone();
        sorted.sort_unstable();
        let rank = (sorted.len() * 99).div_ceil(100);
        rank.checked_sub(1).and_then(|i| sorted.get(i).copied())
    }

    /// kokeWM's GPU misses per 10,000 due flips (0 without due flips).
    pub(crate) fn misses_per_10k(&self) -> f64 {
        if self.due == 0 {
            0.0
        } else {
            self.gpu_misses as f64 * 10_000.0 / self.due as f64
        }
    }
}

/// What a phase of the load is planned to do: a tick (and a frame of the video) every 16 ms,
/// and a capture of DP-2 every 2 s, over the phase's length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LoadPlan {
    pub(crate) ticks: u64,
    pub(crate) captures: u64,
}

/// What a phase of the load did, as the test client counted it: its ticks, the video's
/// frames, the churn's windows opened, minimized and closed, and grim's captures of DP-2 that
/// completed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LoadDone {
    pub(crate) ticks: u64,
    pub(crate) video_frames: u64,
    pub(crate) opened: u64,
    pub(crate) minimized: u64,
    pub(crate) closed: u64,
    pub(crate) captures: u64,
}

impl LoadDone {
    /// The counts two phases of the same load are compared by, named.
    fn compared(&self) -> [(&'static str, u64); 5] {
        [
            ("video frames", self.video_frames),
            ("opened", self.opened),
            ("minimized", self.minimized),
            ("closed", self.closed),
            ("captures", self.captures),
        ]
    }

    /// What was done since `earlier`, a count of the same load taken before.
    pub(crate) fn since(&self, earlier: &Self) -> Self {
        Self {
            ticks: self.ticks - earlier.ticks,
            video_frames: self.video_frames - earlier.video_frames,
            opened: self.opened - earlier.opened,
            minimized: self.minimized - earlier.minimized,
            closed: self.closed - earlier.closed,
            captures: self.captures - earlier.captures,
        }
    }
}

/// Whether the two phases of the load are a measurement: each did its plan, and they did the
/// same load (see [`load_outcome`]). The reasons they are not, if not.
pub(crate) fn load_valid(
    plan: &LoadPlan,
    effects: &LoadDone,
    still: &LoadDone,
) -> Result<(), Vec<String>> {
    let mut invalid = Vec::new();
    for (name, done) in [("with the effects", effects), ("without", still)] {
        if !within_share(done.ticks, plan.ticks) {
            invalid.push(format!(
                "the phase {name} ran {} ticks, fewer than {}% of the {} planned",
                done.ticks, PLAN_SHARE_PERCENT, plan.ticks
            ));
        }
        if !within_share(done.captures, plan.captures) {
            invalid.push(format!(
                "the phase {name} made {} captures, fewer than {}% of the {} planned",
                done.captures, PLAN_SHARE_PERCENT, plan.captures
            ));
        }
    }
    for ((kind, with), (_, without)) in effects.compared().into_iter().zip(still.compared()) {
        let allowed = (with.max(without) * PHASE_SPREAD_PERCENT / 100).max(PHASE_SPREAD_LEAST);
        if with.abs_diff(without) > allowed {
            invalid.push(format!(
                "the phases' {kind} differ: {with} with the effects, {without} without (at \
                 most {allowed} apart)"
            ));
        }
    }
    if invalid.is_empty() {
        Ok(())
    } else {
        Err(invalid)
    }
}

/// Whether `done` is at least [`PLAN_SHARE_PERCENT`] of `planned`.
fn within_share(done: u64, planned: u64) -> bool {
    done * 100 >= planned * PLAN_SHARE_PERCENT
}

/// The load's outcome: [`LoadOutcome::Invalid`] when [`load_valid`] finds the load short of
/// its plan or unlike in its two phases (the GPU's numbers are then not judged), else
/// [`load_verdict`]'s.
pub(crate) fn load_outcome(
    plan: &LoadPlan,
    done: (&LoadDone, &LoadDone),
    phases: (&LoadPhase, &LoadPhase),
) -> LoadOutcome {
    if let Err(invalid) = load_valid(plan, done.0, done.1) {
        return LoadOutcome::Invalid(invalid);
    }
    match load_verdict(phases.0, phases.1) {
        Ok(()) => LoadOutcome::Passed,
        Err(failed) => LoadOutcome::Failed(failed),
    }
}

/// How the load ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LoadOutcome {
    /// Within the budget, on a valid load.
    Passed,
    /// Over the budget, on a valid load: the reasons.
    Failed(Vec<String>),
    /// No measurement: the load fell short of its plan, or its phases differ (the reasons).
    Invalid(Vec<String>),
}

/// The load's verdict: the phase with the effects against the phase without them.
pub(crate) fn load_verdict(effects: &LoadPhase, still: &LoadPhase) -> Result<(), Vec<String>> {
    let mut failed = Vec::new();
    match effects.p99_ns() {
        Some(p99) if p99 <= P99_BUDGET_NS => {}
        Some(p99) => failed.push(format!(
            "the GPU time's p99 with the effects is {p99} ns, over {P99_BUDGET_NS} ns"
        )),
        None => failed.push("no frame's GPU time was measured with the effects".into()),
    }
    if effects.due == 0 || still.due == 0 {
        failed.push(format!(
            "a phase had no due flip (with the effects {}, without {})",
            effects.due, still.due
        ));
    }
    let (with, without) = (effects.misses_per_10k(), still.misses_per_10k());
    if with > without + EXTRA_MISSES_PER_10K {
        failed.push(format!(
            "kokeWM's GPU missed {with:.2} vblanks per 10,000 with the effects, {without:.2} \
             without: more than {EXTRA_MISSES_PER_10K} more"
        ));
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed)
    }
}

/// One sample of the soak, taken in a quiet.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SoakSample {
    /// Since the run began.
    pub(crate) at: Duration,
    /// kokewm's resident memory.
    pub(crate) rss_kib: u64,
    /// Each census kind's count.
    pub(crate) census: BTreeMap<String, u64>,
}

/// The soak's verdict on `samples` (in the order they were taken).
pub(crate) fn soak_verdict(samples: &[SoakSample]) -> Result<(), Vec<String>> {
    let mut failed = Vec::new();
    for s in samples {
        let idle = s.census.get(POOL_IDLE).copied().unwrap_or(0);
        if idle != 0 {
            failed.push(format!("at {:?} the pool held {idle} idle images", s.at));
        }
    }
    let (early, late): (Vec<&SoakSample>, Vec<&SoakSample>) =
        samples.iter().partition(|s| s.at < SETTLING);
    if late.is_empty() {
        failed.push("no sample after the first two hours: the census was not judged".into());
    }
    if !early.is_empty() {
        let bound = |kind: &str| early.iter().map(|s| count(s, kind)).max().unwrap_or(0);
        for s in &late {
            for (kind, &n) in &s.census {
                if n > bound(kind) {
                    failed.push(format!(
                        "at {:?} {kind} held {n}, more than the first two hours' {}",
                        s.at,
                        bound(kind)
                    ));
                }
            }
        }
    }
    let settled: Vec<(f64, f64)> = samples
        .iter()
        .filter(|s| s.at >= RSS_SETTLING)
        .map(|s| (s.at.as_secs_f64() / 3600.0, s.rss_kib as f64))
        .collect();
    match slope(&settled) {
        Some(slope) if slope > RSS_SLOPE_KIB_PER_HOUR => failed.push(format!(
            "the resident memory grew {slope:.0} KiB an hour after the first hour, over \
             {RSS_SLOPE_KIB_PER_HOUR}"
        )),
        Some(_) => {}
        None => failed.push(format!(
            "{} sample(s) of the resident memory after the first hour: its growth was not \
             judged",
            settled.len()
        )),
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed)
    }
}

/// The soak's length as its verdict names it: one shorter than S8's gate asks is a trial,
/// not the gate's soak (CP-M4-4's R5-3).
pub(crate) fn soak_length(hours: u64) -> String {
    if hours < GATE_SOAK_HOURS {
        format!(
            "the soak ran {hours} h, shorter than the {GATE_SOAK_HOURS} hours of S8's gate: not \
             the gate's soak"
        )
    } else {
        format!("the soak ran {hours} h")
    }
}

fn count(s: &SoakSample, kind: &str) -> u64 {
    s.census.get(kind).copied().unwrap_or(0)
}

/// The slope of the least-squares line through `points` (none for fewer than two distinct
/// x).
fn slope(points: &[(f64, f64)]) -> Option<f64> {
    let n = points.len() as f64;
    let mean_x = points.iter().map(|p| p.0).sum::<f64>() / n;
    let mean_y = points.iter().map(|p| p.1).sum::<f64>() / n;
    let sxx: f64 = points.iter().map(|p| (p.0 - mean_x).powi(2)).sum();
    let sxy: f64 = points.iter().map(|p| (p.0 - mean_x) * (p.1 - mean_y)).sum();
    (points.len() >= 2 && sxx > 0.0).then(|| sxy / sxx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phase(gpu_ns: Vec<u64>, due: usize, gpu_misses: usize) -> LoadPhase {
        LoadPhase {
            gpu_ns,
            due,
            gpu_misses,
        }
    }

    #[test]
    fn the_p99_is_the_nearest_rank() {
        let gpu: Vec<u64> = (1..=200).collect();
        assert_eq!(phase(gpu, 1, 0).p99_ns(), Some(198));
        assert_eq!(phase(vec![7], 1, 0).p99_ns(), Some(7));
        assert_eq!(phase(Vec::new(), 1, 0).p99_ns(), None);
    }

    #[test]
    fn the_load_passes_within_the_budget_and_one_more_miss_per_10k() {
        let still = phase(vec![1_000_000; 100], 20_000, 2);
        let within = phase(vec![P99_BUDGET_NS; 100], 20_000, 4);
        assert_eq!(load_verdict(&within, &still), Ok(()));

        let slow = phase(vec![P99_BUDGET_NS + 1; 100], 20_000, 4);
        assert_eq!(load_verdict(&slow, &still).map_err(|e| e.len()), Err(1));
        let missing = phase(vec![1_000_000; 100], 20_000, 5);
        assert_eq!(load_verdict(&missing, &still).map_err(|e| e.len()), Err(1));
        let unmeasured = phase(Vec::new(), 0, 0);
        assert_eq!(
            load_verdict(&unmeasured, &still).map_err(|e| e.len()),
            Err(2)
        );
    }

    /// A phase of 120 s as planned: 7500 ticks, 60 captures; the churn's windows of 7500
    /// ticks (one opens every 31, a fourth of them is minimized).
    const PLAN: LoadPlan = LoadPlan {
        ticks: 7500,
        captures: 60,
    };
    const DONE: LoadDone = LoadDone {
        ticks: 7500,
        video_frames: 7500,
        opened: 242,
        minimized: 60,
        closed: 240,
        captures: 60,
    };

    /// S3-4: two phases that each did their plan, and the same load, are a measurement; the
    /// churn of the first phase starts with no window to close, so its closes may be a few
    /// fewer.
    #[test]
    fn a_load_that_did_its_plan_in_both_phases_is_valid() {
        let first = LoadDone {
            closed: 238,
            minimized: 59,
            ..DONE
        };
        assert_eq!(load_valid(&PLAN, &first, &DONE), Ok(()));
        let at_the_edge = LoadDone {
            ticks: 7125,
            video_frames: 7125,
            opened: 230,
            minimized: 57,
            closed: 228,
            captures: 57,
        };
        assert_eq!(load_valid(&PLAN, &at_the_edge, &at_the_edge), Ok(()));
    }

    /// S3-4 (1): a phase whose ticks are fewer than 95 % of its plan (the test client fell
    /// behind its pace), or whose captures are, is no measurement, whichever phase it is.
    #[test]
    fn a_phase_short_of_its_plan_is_invalid() {
        let behind = LoadDone {
            ticks: 7124,
            video_frames: 7124,
            ..DONE
        };
        let reasons = load_valid(&PLAN, &behind, &behind).expect_err("short of its ticks");
        assert_eq!(reasons.len(), 2, "both phases: {reasons:?}");
        assert!(reasons[0].contains("7124 ticks"), "{reasons:?}");
        let few = LoadDone {
            captures: 56,
            ..DONE
        };
        let reasons = load_valid(&PLAN, &few, &few).expect_err("short of its captures");
        assert_eq!(reasons.len(), 2, "both phases: {reasons:?}");
        assert!(reasons[1].contains("56 captures"), "{reasons:?}");
    }

    /// S3-4 (2): two phases whose video frames, opens, minimizes, closes or captures differ
    /// by more than 5 % (at least 2) did not carry the same load, though each did its plan.
    #[test]
    fn phases_of_unlike_loads_are_invalid() {
        for (kind, unlike) in [
            (
                "video frames",
                LoadDone {
                    video_frames: 7900,
                    ..DONE
                },
            ),
            (
                "opened",
                LoadDone {
                    opened: 229,
                    ..DONE
                },
            ),
            (
                "minimized",
                LoadDone {
                    minimized: 56,
                    ..DONE
                },
            ),
            (
                "closed",
                LoadDone {
                    closed: 227,
                    ..DONE
                },
            ),
            (
                "captures",
                LoadDone {
                    captures: 64,
                    ..DONE
                },
            ),
        ] {
            let reasons = load_valid(&PLAN, &DONE, &unlike).expect_err(kind);
            assert_eq!(reasons.len(), 1, "{kind}: {reasons:?}");
            assert!(reasons[0].contains(kind), "{kind}: {reasons:?}");
        }
        let short = LoadPlan {
            ticks: 600,
            captures: 5,
        };
        let few = LoadDone {
            ticks: 600,
            video_frames: 600,
            opened: 20,
            minimized: 5,
            closed: 18,
            captures: 5,
        };
        let two_fewer = LoadDone { closed: 16, ..few };
        assert_eq!(load_valid(&short, &few, &two_fewer), Ok(()), "2 is within");
        let three_fewer = LoadDone { closed: 15, ..few };
        assert!(load_valid(&short, &few, &three_fewer).is_err(), "3 is not");
    }

    /// S3-4 (3): the GPU's numbers are judged only on a valid load: an invalid one is neither
    /// passed nor failed, though its frames are within the budget or over it.
    #[test]
    fn only_a_valid_load_is_judged() {
        let still = phase(vec![1_000_000; 100], 20_000, 2);
        let within = phase(vec![P99_BUDGET_NS; 100], 20_000, 2);
        let slow = phase(vec![P99_BUDGET_NS + 1; 100], 20_000, 2);
        let behind = LoadDone {
            ticks: 5000,
            video_frames: 5000,
            ..DONE
        };
        assert_eq!(
            load_outcome(&PLAN, (&DONE, &DONE), (&within, &still)),
            LoadOutcome::Passed
        );
        assert!(matches!(
            load_outcome(&PLAN, (&DONE, &DONE), (&slow, &still)),
            LoadOutcome::Failed(_)
        ));
        for gpu in [&within, &slow] {
            assert!(
                matches!(
                    load_outcome(&PLAN, (&behind, &DONE), (gpu, &still)),
                    LoadOutcome::Invalid(_)
                ),
                "{gpu:?}"
            );
        }
    }

    fn sample(hours: f64, rss_kib: u64, census: &[(&str, u64)]) -> SoakSample {
        SoakSample {
            at: Duration::from_secs_f64(hours * 3600.0),
            rss_kib,
            census: census.iter().map(|&(k, n)| (k.to_owned(), n)).collect(),
        }
    }

    #[test]
    fn a_steady_soak_passes() {
        let samples: Vec<SoakSample> = (0..=16u32)
            .map(|i| {
                let hours = f64::from(i) * 0.5;
                // Warm-up for an hour, then a wobble of 100 KiB without a trend.
                let rss = if hours < 1.0 {
                    100_000 + i * 10_000
                } else {
                    140_000 + (i % 2) * 100
                };
                sample(
                    hours,
                    u64::from(rss),
                    &[("surfaces", u64::from(i % 3)), (POOL_IDLE, 0)],
                )
            })
            .collect();
        assert_eq!(soak_verdict(&samples), Ok(()));
    }

    /// Eight hours of samples every half hour, at a steady 140 MiB.
    fn steady(census: &[(&str, u64)]) -> Vec<SoakSample> {
        (1..=16u32)
            .map(|i| sample(f64::from(i) * 0.5, 140_000, census))
            .collect()
    }

    /// CP-M4-4's R5-3: a soak that judged nothing does not pass: no sample, none after the
    /// first two hours (a 1-hour soak), or fewer than two samples of the resident memory after
    /// the first hour.
    #[test]
    fn a_soak_without_samples_to_judge_fails() {
        assert_eq!(soak_verdict(&[]).map_err(|e| e.len()), Err(2));
        let one_hour = [sample(0.5, 1, &[]), sample(1.0, 1, &[])];
        assert_eq!(soak_verdict(&one_hour).map_err(|e| e.len()), Err(2));
        let one_rss_point = [sample(0.5, 1, &[]), sample(2.5, 1, &[])];
        assert_eq!(soak_verdict(&one_rss_point).map_err(|e| e.len()), Err(1));
        assert_eq!(soak_verdict(&steady(&[])), Ok(()));
    }

    /// CP-M4-4's R5-3: the soak's verdict names its length, and one shorter than S8's 8 hours
    /// as not the gate's.
    #[test]
    fn a_short_soak_is_recorded_as_shorter_than_the_gates() {
        assert_eq!(
            soak_length(1),
            "the soak ran 1 h, shorter than the 8 hours of S8's gate: not the gate's soak"
        );
        assert!(
            soak_length(7).contains("shorter than"),
            "{}",
            soak_length(7)
        );
        assert_eq!(soak_length(8), "the soak ran 8 h");
        assert_eq!(soak_length(12), "the soak ran 12 h");
    }

    /// CP-M4-4 R5-3: a soak that holds nothing to judge fails: no sample at all, none after
    /// the first two hours (a run of an hour), or fewer than two samples of the resident
    /// memory after the first hour; eight steady hours pass.
    #[test]
    fn a_soak_without_what_it_judges_fails() {
        assert_eq!(soak_verdict(&[]).map_err(|e| e.len()), Err(2), "empty");
        let hour: Vec<SoakSample> = (1..=2u32)
            .map(|i| sample(f64::from(i) * 0.5, 100_000, &[(POOL_IDLE, 0)]))
            .collect();
        assert_eq!(
            soak_verdict(&hour).map_err(|e| e.len()),
            Err(2),
            "an hour: nothing after two hours, one point of memory"
        );
        let one_point = [
            sample(0.5, 100_000, &[("surfaces", 1)]),
            sample(2.5, 100_000, &[("surfaces", 1)]),
        ];
        assert_eq!(
            soak_verdict(&one_point).map_err(|e| e.len()),
            Err(1),
            "a single point of memory has no slope"
        );
        let eight: Vec<SoakSample> = (1..=16u32)
            .map(|i| {
                sample(
                    f64::from(i) * 0.5,
                    140_000,
                    &[("surfaces", 1), (POOL_IDLE, 0)],
                )
            })
            .collect();
        assert_eq!(soak_verdict(&eight), Ok(()));
    }

    #[test]
    fn a_soak_fails_on_idle_pool_images_growth_and_a_leak() {
        let mut idle = steady(&[]);
        idle[0] = sample(0.5, 140_000, &[(POOL_IDLE, 2)]);
        let failed = soak_verdict(&idle).expect_err("idle images");
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(
            failed.iter().any(|f| f.contains("idle images")),
            "{failed:?}"
        );

        let grown = [
            sample(1.0, 1, &[("gpu.image.layer", 4)]),
            sample(2.5, 1, &[("gpu.image.layer", 5)]),
        ];
        assert_eq!(soak_verdict(&grown).map_err(|e| e.len()), Err(1));

        let leak: Vec<SoakSample> = (2..=16u32)
            .map(|i| sample(f64::from(i) * 0.5, 100_000 + u64::from(i) * 1_100, &[]))
            .collect();
        assert_eq!(soak_verdict(&leak).map_err(|e| e.len()), Err(1));
    }
}
