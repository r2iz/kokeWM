// SPDX-License-Identifier: GPL-3.0-or-later
//! The scheduler's A/B (m5a-plan 2.1 の 8, 6.3; m5a-s9 3.2 (c)): a head's frames in the
//! sections with kokeWM's predictive start on and in those with it off, the latency from a
//! client's commit (and from an input) to the flip that showed it first, and kokeWM's own
//! misses; and the plan's verdicts on the two halves. The latency starts at the client's
//! commit (`t_client_commit=`), never at kokeWM's: a prediction that only delays kokeWM's
//! commit would shorten kokeWM's commit to shown and nothing a client sees (J-1801).
//!
//! S9-2's s9-sched (`tty_report::s9`) and the headless A/B
//! (`headless_scheduler::headless_scheduler_ab`) judge by it.

use std::collections::HashSet;

use super::baseline::head_flips;
use super::flips::Modesets;
use crate::stats_log::{Outcome, Refresh, TtyFrameLine};

/// The part of each section left out: the plan's switch settles (m5a-s9 3.2 (c)).
pub(crate) const EDGE_NS: u64 = 2_000_000_000;
/// The flips each setting needs on each head before the head is judged (m5a-s9 4's 2).
pub(crate) const MIN_FLIPS: usize = 10_000;
/// The share of those flips whose frames must carry a client commit's latency
/// (`t_client_commit=`) before the head is judged (m5a-s9 4's 2): the latency of a few
/// frames, or of the frames a writer happened to stamp, is no distribution of the setting.
/// Only the due flips' own frames count: a commit on a frame that was not due (the first
/// after an idle one) stands in for no due flip (cp-m5a-4-review G4-2).
pub(crate) const MIN_COMMIT_SHARE: f64 = 0.9;
/// A head whose refresh is longer than this (the 60 Hz ones) must gain at p50.
const SLOW_REFRESH_NS: i64 = 10_000_000;
/// The slow heads' gain of commit to shown at p50 (2.1 の 8 (i)).
const SLOW_HEAD_GAIN_NS: i64 = 5_000_000;
/// The least allowance of kokeWM's miss rate over the predictionless one (2.1 の 8 (iii)).
const MISS_ALLOWANCE: f64 = 0.001;

/// Whether the predictive start was on.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Setting {
    On,
    Off,
}

/// A section of the A/B: CLOCK_MONOTONIC ns from its switch to the next, and its setting.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Section {
    pub(crate) from: i128,
    pub(crate) to: i128,
    pub(crate) setting: Setting,
}

/// One verdict of the plan, and what it compared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Verdict {
    pub(crate) passed: bool,
    pub(crate) text: String,
}

/// The p-th percentile of `sorted` (nearest rank), if any.
pub(crate) fn rank<T: Copy>(sorted: &[T], p: usize) -> Option<T> {
    let last = sorted.len().checked_sub(1)?;
    Some(sorted[(p * last + 50) / 100])
}

/// `ns` in milliseconds, two decimals.
pub(crate) fn ms(ns: i64) -> String {
    format!("{:.2}", ns as f64 / 1e6)
}

/// `p50 … p95 … p99 … ms` of `values`, or `-` without any.
pub(crate) fn distribution(values: &[i64]) -> String {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    match (rank(&sorted, 50), rank(&sorted, 95), rank(&sorted, 99)) {
        (Some(a), Some(b), Some(c)) => format!("p50 {} p95 {} p99 {} ms", ms(a), ms(b), ms(c)),
        _ => "-".to_owned(),
    }
}

/// One setting of a head: its sections' latency distributions and kokeWM's misses.
#[derive(Clone, Debug, Default)]
pub(crate) struct Half {
    pub(crate) sections: usize,
    pub(crate) seconds: f64,
    /// A client's commit to the flip that showed it first, ns, a frame (`t_client_commit=`).
    pub(crate) commit_to_shown: Vec<i64>,
    /// An input to the flip that showed it first, ns, a frame (`t_input=`).
    pub(crate) input_to_shown: Vec<i64>,
    /// The plan's target to the flip, ns, a planned frame.
    pub(crate) target_to_shown: Vec<i64>,
    /// The flips that were due.
    pub(crate) flips: usize,
    /// The flips due whose frames carry a client commit's latency (some of
    /// `commit_to_shown`).
    pub(crate) covered_due: usize,
    pub(crate) late_commit: usize,
    pub(crate) cpu: usize,
    pub(crate) gpu: usize,
    /// kokeWM's miss rate of each section.
    pub(crate) rates: Vec<f64>,
}

impl Half {
    /// Adds a section of `seconds` whose frame lines (of one head) are `lines`.
    pub(crate) fn add(&mut self, lines: &[TtyFrameLine], seconds: f64) {
        self.sections += 1;
        self.seconds += seconds;
        let (mut due, mut ours) = (0, 0);
        // A frame's seq names it within its instance only.
        for instance in lines.chunk_by(|a, b| a.instance == b.instance) {
            let f = head_flips(instance, &[], Modesets::AtResumes);
            let due_frames: HashSet<u64> = f.flips.due.iter().copied().collect();
            for l in instance
                .iter()
                .filter(|l| l.frame.outcome == Outcome::Submitted && !l.flip.modeset)
            {
                let Some(shown) = l.frame.t_frame_done else {
                    continue;
                };
                let since = |t: u64| shown as i64 - t as i64;
                if let Some(commit) = l.flip.t_client_commit {
                    self.commit_to_shown.push(since(commit));
                    self.covered_due += usize::from(due_frames.contains(&l.frame.seq));
                }
                self.input_to_shown.extend(l.flip.t_input.map(since));
                self.target_to_shown
                    .extend(l.flip.plan.map(|plan| since(plan.target)));
            }
            due += f.flips.due.len();
            ours += f.causes.compositor_cpu.len() + f.causes.compositor_gpu.len();
            self.late_commit += f.causes.late_commit.len();
            self.cpu += f.causes.compositor_cpu.len();
            self.gpu += f.causes.compositor_gpu.len();
        }
        self.flips += due;
        self.rates.push(if due == 0 {
            0.0
        } else {
            ours as f64 / due as f64
        });
    }

    /// The share of its flips due whose own frames carry a client commit's latency (0
    /// without flips).
    pub(crate) fn commit_share(&self) -> f64 {
        if self.flips == 0 {
            0.0
        } else {
            self.covered_due as f64 / self.flips as f64
        }
    }

    /// Whether it has [`MIN_FLIPS`] flips due and a client commit's latency on
    /// [`MIN_COMMIT_SHARE`] of them.
    fn judgeable(&self) -> bool {
        self.flips >= MIN_FLIPS && self.commit_share() >= MIN_COMMIT_SHARE
    }

    /// kokeWM's misses (its CPU's and its GPU's) by the flips due.
    pub(crate) fn rate(&self) -> f64 {
        if self.flips == 0 {
            0.0
        } else {
            (self.cpu + self.gpu) as f64 / self.flips as f64
        }
    }

    /// Twice the spread of its sections' rates (6.3's calibration).
    pub(crate) fn spread(&self) -> f64 {
        let max = self.rates.iter().copied().fold(f64::MIN, f64::max);
        let min = self.rates.iter().copied().fold(f64::MAX, f64::min);
        if self.rates.is_empty() {
            0.0
        } else {
            2.0 * (max - min)
        }
    }

    /// `scheduler DP-2 predictive=on  (4 x 118 s): commit->shown p50 4.10 p95 6.80 p99 7.40
    /// ms (68900 frames; on 68850 of 69120 flips due) | input->shown … | target->shown … |
    /// misses 0.040 % (kokeWM cpu 3, gpu 1; late-commit 12; of 69120 flips)`.
    pub(crate) fn line(&self, head: &str, setting: Setting) -> String {
        format!(
            "scheduler {head} predictive={} ({} x {:.0} s): commit->shown {} ({} frames; on \
             {} of {} flips due) | input->shown {} | target->shown {} | misses {:.3} % \
             (kokeWM cpu {}, gpu {}; late-commit {}; of {} flips)",
            match setting {
                Setting::On => "on ",
                Setting::Off => "off",
            },
            self.sections,
            if self.sections == 0 {
                0.0
            } else {
                self.seconds / self.sections as f64
            },
            distribution(&self.commit_to_shown),
            self.commit_to_shown.len(),
            self.covered_due,
            self.flips,
            distribution(&self.input_to_shown),
            distribution(&self.target_to_shown),
            self.rate() * 100.0,
            self.cpu,
            self.gpu,
            self.late_commit,
            self.flips
        )
    }
}

/// A head's A/B: its two halves, and its refresh (the longest wait a p99 may add).
#[derive(Clone, Debug)]
pub(crate) struct HeadAb {
    pub(crate) head: String,
    pub(crate) refresh_ns: i64,
    pub(crate) on: Half,
    pub(crate) off: Half,
}

impl HeadAb {
    /// The A/B of `head` from its frame `lines` in `sections`, each less its first
    /// [`EDGE_NS`]; its refresh from its plans, else `refresh_ns`.
    pub(crate) fn of(
        head: &str,
        lines: &[TtyFrameLine],
        sections: &[Section],
        refresh_ns: i64,
    ) -> Self {
        let mut ab = Self {
            head: head.to_owned(),
            refresh_ns: lines
                .iter()
                .find_map(|l| l.flip.plan)
                .map_or(refresh_ns, |p| match p.refresh {
                    Refresh::Fixed(ns) | Refresh::Variable(ns) => ns as i64,
                }),
            on: Half::default(),
            off: Half::default(),
        };
        for s in sections {
            let from = s.from + i128::from(EDGE_NS);
            if s.to <= from {
                continue;
            }
            let part: Vec<TtyFrameLine> = lines
                .iter()
                .filter(|l| (from..s.to).contains(&i128::from(l.frame.t_render)))
                .cloned()
                .collect();
            let half = match s.setting {
                Setting::On => &mut ab.on,
                Setting::Off => &mut ab.off,
            };
            half.add(&part, (s.to - from) as f64 / 1e9);
        }
        ab
    }

    /// Whether each setting had [`MIN_FLIPS`] flips due and a client commit's latency on the
    /// frames of [`MIN_COMMIT_SHARE`] of them: else the head has no verdict.
    pub(crate) fn enough_samples(&self) -> bool {
        self.on.judgeable() && self.off.judgeable()
    }

    /// Why the head has no verdict for too few flips or client commits, if so.
    pub(crate) fn too_few_samples(&self) -> Option<String> {
        let half = |name: &str, half: &Half| {
            format!(
                "{name} {} flips due, {} with a client commit ({:.1} %), {} in all",
                half.flips,
                half.covered_due,
                half.commit_share() * 100.0,
                half.commit_to_shown.len()
            )
        };
        (!self.enough_samples()).then(|| {
            format!(
                "{}: too few samples to judge: {}, {} (each setting needs {MIN_FLIPS} flips on \
                 each head and a client commit on {:.0} % of them: a client drawing on each \
                 head all along)",
                self.head,
                half("on", &self.on),
                half("off", &self.off),
                MIN_COMMIT_SHARE * 100.0
            )
        })
    }

    /// The plan's verdicts on the head: the commit-to-shown latencies of the clients' commits
    /// in the stats (2.1 の 8 (i), (ii)) and kokeWM's misses (iii).
    pub(crate) fn verdicts(&self) -> Vec<Verdict> {
        let mut verdicts = latency_verdicts(
            &self.head,
            "commit->shown",
            self.refresh_ns,
            &self.on.commit_to_shown,
            &self.off.commit_to_shown,
        );
        verdicts.push(self.miss_verdict());
        verdicts
    }

    /// 2.1 の 8 (iii): kokeWM's misses with the prediction at most those without plus the
    /// larger of 0.1 % and twice the spread of the sections without (6.3's calibration).
    pub(crate) fn miss_verdict(&self) -> Verdict {
        let allowance = MISS_ALLOWANCE.max(self.off.spread());
        Verdict {
            passed: self.on.rate() <= self.off.rate() + allowance,
            text: format!(
                "{}: kokeWM's misses on {:.3} %, off {:.3} % (needs at most off + {:.3} %)",
                self.head,
                self.on.rate() * 100.0,
                self.off.rate() * 100.0,
                allowance * 100.0
            ),
        }
    }
}

/// 2.1 の 8 (i) and (ii) on latencies `what` of `head` with the prediction `on` and `off`
/// (ns): p50 no longer on a head of a short refresh and 5 ms shorter on one of a long refresh
/// (60 Hz); p99 no more than a `refresh_ns` longer. One failed verdict names a setting
/// without latencies. It compares the distributions only: whether they hold enough of the
/// setting's frames is the caller's verdict ([`HeadAb::too_few_samples`] for the stats').
pub(crate) fn latency_verdicts(
    head: &str,
    what: &str,
    refresh_ns: i64,
    on: &[i64],
    off: &[i64],
) -> Vec<Verdict> {
    let sorted = |v: &[i64]| {
        let mut v = v.to_vec();
        v.sort_unstable();
        v
    };
    let (on, off) = (sorted(on), sorted(off));
    let (Some(on50), Some(off50), Some(on99), Some(off99)) =
        (rank(&on, 50), rank(&off, 50), rank(&on, 99), rank(&off, 99))
    else {
        return vec![Verdict {
            passed: false,
            text: format!(
                "{head}: no client commit to shown in a setting ({what}: on {}, off {} frames)",
                on.len(),
                off.len()
            ),
        }];
    };
    let slow = refresh_ns > SLOW_REFRESH_NS;
    vec![
        Verdict {
            passed: if slow {
                on50 <= off50 - SLOW_HEAD_GAIN_NS
            } else {
                on50 <= off50
            },
            text: format!(
                "{head}: {what} p50 on {} ms, off {} ms (needs {})",
                ms(on50),
                ms(off50),
                if slow { "5 ms shorter" } else { "no longer" }
            ),
        },
        Verdict {
            passed: on99 <= off99 + refresh_ns,
            text: format!(
                "{head}: {what} p99 on {} ms, off {} ms (needs no more than a refresh, {} ms, \
                 longer)",
                ms(on99),
                ms(off99),
                ms(refresh_ns)
            ),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::{EDGE_NS, Half, HeadAb, Section, Setting, latency_verdicts};
    use crate::stats_log::{Flip, FrameLine, Outcome, TtyFrameLine};

    const MS: i64 = 1_000_000;

    /// A head of a long refresh (60 Hz) must gain 5 ms at p50; one of a short refresh (144 Hz)
    /// must only not lose; p99 may lose a refresh at most; no latencies fail. (The
    /// distributions alone: one latency a setting is too few for [`HeadAb`].)
    #[test]
    fn the_latency_verdicts_ask_the_slow_heads_for_a_gain() {
        let passed = |refresh: i64, on: &[i64], off: &[i64]| -> Vec<bool> {
            latency_verdicts("H", "commit->shown", refresh, on, off)
                .iter()
                .map(|v| v.passed)
                .collect()
        };
        assert_eq!(passed(16 * MS, &[3 * MS], &[9 * MS]), [true, true]);
        assert_eq!(passed(16 * MS, &[5 * MS], &[9 * MS]), [false, true]);
        assert_eq!(passed(7 * MS, &[9 * MS], &[9 * MS]), [true, true]);
        assert_eq!(passed(7 * MS, &[10 * MS], &[9 * MS]), [false, true]);
        assert_eq!(
            passed(7 * MS, &[MS, MS, MS, 30 * MS], &[MS, MS, MS, 20 * MS]),
            [true, false]
        );
        let none = latency_verdicts("H", "commit->shown", 7 * MS, &[], &[MS]);
        assert_eq!(none.len(), 1);
        assert!(!none[0].passed && none[0].text.contains("no client commit"));
    }

    /// A head's A/B whose halves had `flips` flips due and these latencies.
    fn ab(flips: usize, on: &[i64], off: &[i64]) -> HeadAb {
        let half = |latencies: &[i64]| Half {
            flips,
            covered_due: latencies.len().min(flips),
            commit_to_shown: latencies.to_vec(),
            ..Half::default()
        };
        HeadAb {
            head: "H".to_owned(),
            refresh_ns: 16 * MS,
            on: half(on),
            off: half(off),
        }
    }

    /// The flips due are not the samples: a setting whose flips carry a client commit's
    /// latency on too few of them (one, or less than 90 %) has no verdict.
    #[test]
    fn a_head_needs_a_client_commit_on_most_flips_of_each_setting() {
        let thin = ab(10_000, &[3 * MS], &[9 * MS]);
        assert!(thin.too_few_samples().is_some(), "{thin:?}");

        let off_short = ab(20_000, &vec![3 * MS; 20_000], &vec![9 * MS; 17_999]);
        let why = off_short
            .too_few_samples()
            .expect("off's 89.995 % is too few");
        assert!(
            why.contains("off 20000 flips due, 17999 with a client commit"),
            "{why}"
        );

        let full = ab(20_000, &vec![3 * MS; 20_000], &vec![9 * MS; 18_000]);
        assert_eq!(full.too_few_samples(), None, "{full:?}");
    }

    /// One frame a millisecond after `from`, flipped 3 ms later at the next vblank, with a
    /// client commit's time when `with_commit(frame)`.
    fn frames(from: u64, count: u64, with_commit: impl Fn(u64) -> bool) -> Vec<TtyFrameLine> {
        let ms = MS as u64;
        (0..count)
            .map(|i| {
                let t = from + i * ms;
                TtyFrameLine {
                    frame: FrameLine {
                        seq: i + 1,
                        t_render: t,
                        t_commit: Some(t + ms),
                        t_frame_done: Some(t + 3 * ms),
                        outcome: Outcome::Submitted,
                        ack: None,
                        work_at_done: Some(true),
                        in_flight: Some(1),
                        wakeups: 1,
                    },
                    flip: Flip {
                        vblank_seq: Some(u32::try_from(i + 1).unwrap()),
                        t_client_commit: with_commit(i).then_some(t),
                        ..Flip::default()
                    },
                    output: Some("H".to_owned()),
                    instance: 0,
                }
            })
            .collect()
    }

    /// From the stats: the share is of the flips due in each setting's measured part.
    #[test]
    fn the_client_commits_share_is_of_the_flips_due_after_each_edge() {
        let ms = MS as u64;
        let edge = EDGE_NS;
        let count = 12_000;
        let length = edge + count * ms;
        let sections = [
            Section {
                from: 0,
                to: i128::from(length),
                setting: Setting::On,
            },
            Section {
                from: i128::from(length),
                to: i128::from(2 * length),
                setting: Setting::Off,
            },
        ];
        let lines = |off_share: u64| -> Vec<TtyFrameLine> {
            let mut lines = frames(edge, count, |_| true);
            let mut off = frames(length + edge, count, |i| i % 100 < off_share);
            for l in &mut off {
                l.frame.seq += count;
                l.flip.vblank_seq = l.flip.vblank_seq.map(|v| v + u32::try_from(count).unwrap());
            }
            lines.extend(off);
            lines
        };
        let ab = HeadAb::of("H", &lines(95), &sections, 16 * MS);
        assert_eq!(ab.too_few_samples(), None, "{ab:?}");
        let ab = HeadAb::of("H", &lines(85), &sections, 16 * MS);
        assert!(ab.too_few_samples().is_some(), "{ab:?}");
    }

    /// The client commits counted are those of the flips due (cp-m5a-4-review G4-2): commits
    /// on frames that were not due (after an idle frame) do not stand in for due flips without
    /// one (frames drawn for kokeWM's own damage).
    #[test]
    fn the_client_commits_counted_are_on_the_flips_due() {
        let ms = MS as u64;
        let edge = EDGE_NS;
        let count = 20_000;
        let length = edge + count * ms;
        let sections = [
            Section {
                from: 0,
                to: i128::from(length),
                setting: Setting::On,
            },
            Section {
                from: i128::from(length),
                to: i128::from(2 * length),
                setting: Setting::Off,
            },
        ];
        // Every other frame found work at its flip, so the frame after it is due: 10,000 of
        // each section's 20,000 (the odd ones).
        let lines = |stamped: &dyn Fn(u64) -> bool| -> Vec<TtyFrameLine> {
            let mut lines = frames(edge, count, |_| true);
            let mut off = frames(length + edge, count, stamped);
            for l in &mut off {
                l.frame.seq += count;
                l.flip.vblank_seq = l.flip.vblank_seq.map(|v| v + u32::try_from(count).unwrap());
            }
            lines.extend(off);
            for l in &mut lines {
                l.frame.work_at_done = Some(!l.frame.seq.is_multiple_of(2));
            }
            lines
        };

        let not_due = |i: u64| i.is_multiple_of(2) && i < 18_000;
        let ab = HeadAb::of("H", &lines(&not_due), &sections, 16 * MS);
        assert_eq!(ab.off.flips, 10_000, "{}", ab.off.line("H", Setting::Off));
        let why = ab
            .too_few_samples()
            .expect("9,000 commits on frames not due cover none of the 10,000 due");
        assert!(
            why.contains("off 10000 flips due, 0 with a client commit (0.0 %), 9000 in all"),
            "{why}"
        );
        assert!(
            ab.off
                .line("H", Setting::Off)
                .contains("(9000 frames; on 0 of 10000 flips due)"),
            "{}",
            ab.off.line("H", Setting::Off)
        );

        let due = |i: u64| !i.is_multiple_of(2);
        let ab = HeadAb::of("H", &lines(&due), &sections, 16 * MS);
        assert_eq!(ab.too_few_samples(), None, "{ab:?}");
        assert_eq!(ab.off.commit_share(), 1.0);
    }

    /// A frame's seq names it within its instance only (a head driven again counts from 1):
    /// the second instance's commits on frames not due cover none of the first's due flips.
    #[test]
    fn the_due_flips_are_matched_within_their_instance() {
        let mut lines = frames(0, 4, |_| false);
        let mut again = frames(10 * MS as u64, 4, |_| true);
        for l in &mut again {
            l.instance = 1;
            l.frame.work_at_done = Some(false);
        }
        lines.extend(again);
        let mut half = Half::default();
        half.add(&lines, 1.0);
        assert_eq!((half.flips, half.covered_due), (3, 0), "{half:?}");
        assert_eq!(half.commit_to_shown.len(), 4);
    }
}
