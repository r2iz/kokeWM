// SPDX-License-Identifier: GPL-3.0-or-later
//! The pacing rules of m1a-plan ("ペーシング"), checked over `--stats` frame lines.
//!
//! - P1: between two frame dones, at most one commit that answers no configure.
//! - P2': a frame done that finds work (damage, or clients waiting for a frame callback,
//!   whose drawing the frame done starts) is followed by a buffer commit in time for the
//!   host's next frame: within one host period of the frame done, the host period being
//!   what the frame dones' own timestamps show (their median interval), not the 1/60 s of
//!   the host's mode (headless sway's frames come from a 16 ms timer). The next frame
//!   done cannot be the bound itself: a commit's frame done always comes after it, and a
//!   late commit finds the headless host idle and gets its frame done at once.
//! - P3: an idle stretch has no present attempt and few loop wakeups.
//! - P4: in steady state, no swapchain exhaustion and at most two frames in flight.
//!
//! P2 itself is measured, not checked: the delay from a frame done that finds work to the
//! buffer commit after it, and its split where that attempt starts.

use crate::stats_log::{FrameLine, Outcome};

/// P1: the commits (with or without a buffer) that followed another commit since the last
/// frame done, neither of them answering a configure.
pub(crate) fn p1_violations(lines: &[FrameLine]) -> Vec<String> {
    // (time, is a frame done, the line); a frame done sorts before a commit at the same time.
    let mut events: Vec<(u64, bool, &FrameLine)> = Vec::new();
    for line in lines {
        if let Some(t) = line.t_commit {
            events.push((t, false, line));
        }
        if let Some(t) = line.t_frame_done {
            events.push((t, true, line));
        }
    }
    events.sort_by_key(|&(t, done, _)| (t, !done));
    let mut unanswered_since_done: Vec<u64> = Vec::new();
    let mut violations = Vec::new();
    for (_, done, line) in events {
        if done {
            unanswered_since_done.clear();
        } else if line.ack.is_none() {
            unanswered_since_done.push(line.seq);
            if unanswered_since_done.len() > 1 {
                violations.push(format!(
                    "seq {}: commits {unanswered_since_done:?} between two frame dones",
                    line.seq
                ));
            }
        }
    }
    violations
}

/// The result of the P2' check.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct P2Report {
    /// The host period the check used (nanoseconds; see [`host_period`]).
    pub(crate) host_period: Option<u64>,
    /// Frame dones that found work.
    pub(crate) considered: usize,
    pub(crate) violations: Vec<String>,
}

impl P2Report {
    /// The share of considered frame dones that were followed in time.
    pub(crate) fn kept(&self) -> f64 {
        if self.considered == 0 {
            return 0.0;
        }
        (self.considered - self.violations.len()) as f64 / self.considered as f64
    }
}

/// The intervals (nanoseconds) between consecutive frame dones at `from..=to`, sorted.
pub(crate) fn frame_done_intervals(lines: &[FrameLine], from: u64, to: u64) -> Vec<u64> {
    let mut dones: Vec<u64> = lines
        .iter()
        .filter_map(|l| l.t_frame_done)
        .filter(|t| (from..=to).contains(t))
        .collect();
    dones.sort_unstable();
    let mut intervals: Vec<u64> = dones.windows(2).map(|w| w[1] - w[0]).collect();
    intervals.sort_unstable();
    intervals
}

/// The host's refresh period as its frame dones at `from..=to` show it: the median interval
/// between consecutive ones; `None` with fewer than two.
pub(crate) fn host_period(lines: &[FrameLine], from: u64, to: u64) -> Option<u64> {
    let intervals = frame_done_intervals(lines, from, to);
    intervals.get(intervals.len().checked_sub(1)? / 2).copied()
}

/// P2' over the frame dones at `from..=to`: each one that found work must be followed by a
/// buffer commit within one [`host_period`] of the same frame dones.
pub(crate) fn p2_prime(lines: &[FrameLine], from: u64, to: u64) -> P2Report {
    let period = host_period(lines, from, to);
    let mut report = P2Report {
        host_period: period,
        ..P2Report::default()
    };
    for (i, line) in lines.iter().enumerate() {
        let Some(done) = line.t_frame_done else {
            continue;
        };
        if line.work_at_done != Some(true) || done < from || done > to {
            continue;
        }
        report.considered += 1;
        let Some(period) = period else {
            report.violations.push(format!(
                "the frame done of seq {} (with work): too few frame dones to measure the \
                 host period",
                line.seq
            ));
            continue;
        };
        let next = lines[i + 1..].iter().find(|l| l.t_commit.is_some());
        let late = match next {
            Some(next) if next.outcome == Outcome::Submitted => next
                .t_commit
                .map(|t| t.saturating_sub(done))
                .filter(|&after| after > period)
                .map(|after| {
                    format!(
                        "the frame done of seq {} (with work) was followed by seq {} after \
                         {:.2} ms, beyond the host period of {:.2} ms",
                        line.seq,
                        next.seq,
                        after as f64 / 1e6,
                        period as f64 / 1e6
                    )
                }),
            Some(next) => Some(format!(
                "the frame done of seq {} (with work) was followed by a {:?} commit (seq {})",
                line.seq, next.outcome, next.seq
            )),
            None => Some(format!(
                "the frame done of seq {} (with work) was followed by no commit",
                line.seq
            )),
        };
        report.violations.extend(late);
    }
    report
}

/// The frame dones at `from..=to` that found work, each with the attempt after it (none
/// after the last line).
fn frame_dones_with_work(
    lines: &[FrameLine],
    from: u64,
    to: u64,
) -> impl Iterator<Item = (&FrameLine, Option<&FrameLine>)> + '_ {
    lines
        .iter()
        .enumerate()
        .filter(move |(_, l)| {
            l.work_at_done == Some(true) && l.t_frame_done.is_some_and(|t| (from..=to).contains(&t))
        })
        .map(|(i, l)| (l, lines.get(i + 1)))
}

/// The attempt after a frame done if P2 measures it: a submitted one, which committed.
fn measured(next: Option<&FrameLine>) -> Option<&FrameLine> {
    next.filter(|n| n.outcome == Outcome::Submitted && n.t_commit.is_some())
}

/// The frames P2 measures at `from..=to`: a frame done that found work, followed by a
/// submitted attempt; as the times of the frame done, of the attempt's start (`t_render`)
/// and of its commit.
fn p2_frames(lines: &[FrameLine], from: u64, to: u64) -> impl Iterator<Item = [u64; 3]> + '_ {
    frame_dones_with_work(lines, from, to).filter_map(|(line, next)| {
        let next = measured(next)?;
        Some([line.t_frame_done?, next.t_render, next.t_commit?])
    })
}

/// The frame dones with work at `from..=to` that P2 leaves out, as the outcome of the
/// attempt after each (`None`: no attempt followed), in order.
pub(crate) fn p2_left_out(lines: &[FrameLine], from: u64, to: u64) -> Vec<Option<Outcome>> {
    frame_dones_with_work(lines, from, to)
        .filter(|(_, next)| measured(*next).is_none())
        .map(|(_, next)| next.map(|n| n.outcome))
        .collect()
}

/// The delays (nanoseconds) from a frame done that found work to the buffer commit after
/// it (P2's measure) at `from..=to`, sorted.
pub(crate) fn done_to_commit_delays(lines: &[FrameLine], from: u64, to: u64) -> Vec<u64> {
    let mut delays: Vec<u64> = p2_frames(lines, from, to)
        .map(|[done, _, commit]| commit.saturating_sub(done))
        .collect();
    delays.sort_unstable();
    delays
}

/// P2's delays split where the attempt starts (nanoseconds, each part sorted), over the
/// frames of [`done_to_commit_delays`].
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct P2Split {
    /// From the frame done to the attempt's start: the pacing's wait and the event loop.
    pub(crate) to_render: Vec<u64>,
    /// From the attempt's start to its commit: the present itself.
    pub(crate) to_commit: Vec<u64>,
}

/// [`P2Split`] at `from..=to`.
pub(crate) fn p2_split(lines: &[FrameLine], from: u64, to: u64) -> P2Split {
    let (mut to_render, mut to_commit): (Vec<u64>, Vec<u64>) = p2_frames(lines, from, to)
        .map(|[done, render, commit]| (render.saturating_sub(done), commit.saturating_sub(render)))
        .unzip();
    to_render.sort_unstable();
    to_commit.sort_unstable();
    P2Split {
        to_render,
        to_commit,
    }
}

/// The longest stretch between two consecutive present attempts.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Idle {
    /// The attempt before and the one after.
    pub(crate) between: (u64, u64),
    pub(crate) nanos: u64,
    /// Loop wakeups during it.
    pub(crate) wakeups: u64,
}

impl Idle {
    /// Loop wakeups per second.
    pub(crate) fn wakeup_rate(&self) -> f64 {
        self.wakeups as f64 / (self.nanos as f64 / 1e9)
    }
}

/// P3's measure: the longest stretch without a present attempt.
pub(crate) fn longest_idle(lines: &[FrameLine]) -> Option<Idle> {
    lines
        .windows(2)
        .map(|w| Idle {
            between: (w[0].seq, w[1].seq),
            nanos: w[1].t_render.saturating_sub(w[0].t_render),
            wakeups: w[1].wakeups,
        })
        .max_by_key(|idle| idle.nanos)
}

/// P4 over the attempts rendered at `from..=to`: no exhaustion, and every submitted frame
/// reports at most `max_in_flight` frames in flight.
pub(crate) fn p4_violations(
    lines: &[FrameLine],
    from: u64,
    to: u64,
    max_in_flight: u32,
) -> Vec<String> {
    lines
        .iter()
        .filter(|l| (from..=to).contains(&l.t_render))
        .filter_map(|l| match (l.outcome, l.in_flight) {
            (Outcome::Exhausted, _) => Some(format!("seq {}: the swapchain was exhausted", l.seq)),
            (Outcome::Submitted, None) => Some(format!("seq {}: no in_flight", l.seq)),
            (Outcome::Submitted, Some(n)) if n > max_in_flight => {
                Some(format!("seq {}: {n} frames in flight", l.seq))
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    fn line(seq: u64, t_commit: Option<u64>, t_frame_done: Option<u64>) -> FrameLine {
        FrameLine {
            seq,
            t_render: t_commit.unwrap_or(seq * MS),
            t_commit,
            t_frame_done,
            outcome: if t_commit.is_some() {
                Outcome::Submitted
            } else {
                Outcome::Skipped
            },
            ack: None,
            work_at_done: t_frame_done.map(|_| true),
            in_flight: t_commit.map(|_| 1),
            wakeups: 1,
        }
    }

    /// A host whose frames come every `period`, and a commit `delay` after each frame done.
    fn stream(frames: u64, period: u64, delay: u64) -> Vec<FrameLine> {
        (0..frames)
            .map(|i| line(i + 1, Some(i * period + delay), Some((i + 1) * period)))
            .collect()
    }

    /// The headless host (a 16 ms timer): commit 1 ms after each frame done.
    fn steady(frames: u64) -> Vec<FrameLine> {
        stream(frames, 16 * MS, MS)
    }

    #[test]
    fn p1_allows_one_commit_per_frame_done_and_configure_answers() {
        assert!(p1_violations(&steady(10)).is_empty());

        let mut doubled = steady(3);
        doubled[1].t_frame_done = None;
        assert_eq!(p1_violations(&doubled).len(), 1, "{doubled:?}");

        doubled[2].ack = Some(7);
        assert!(
            p1_violations(&doubled).is_empty(),
            "the second answers a configure"
        );
    }

    #[test]
    fn host_period_is_the_median_interval_between_frame_dones() {
        assert_eq!(host_period(&steady(10), 0, u64::MAX), Some(16 * MS));
        let mut uneven = stream(9, 20 * MS, MS);
        uneven[4].t_frame_done = Some(uneven[4].t_frame_done.unwrap() + 30 * MS);
        assert_eq!(host_period(&uneven, 0, u64::MAX), Some(20 * MS));
        assert_eq!(host_period(&steady(10), 0, 20 * MS), None, "one frame done");
    }

    /// A commit 16.5 ms after a frame done misses the next frame of a 16 ms host, though
    /// it is within 1/60 s; the late commit finds the host idle and gets its frame done at
    /// once.
    #[test]
    fn p2_prime_judges_against_the_host_period_of_the_frame_dones() {
        let mut late = steady(10);
        let done = late[3].t_frame_done.unwrap();
        late[4].t_commit = Some(done + 16 * MS + MS / 2);
        late[4].t_frame_done = Some(done + 16 * MS + MS / 2 + MS / 4);
        let report = p2_prime(&late, 0, 90 * MS);
        assert_eq!(report.host_period, Some(16 * MS));
        assert_eq!(report.violations.len(), 1, "{report:?}");
        assert!(
            report.violations[0].contains("seq 4") && report.violations[0].contains("16.50 ms"),
            "{report:?}"
        );

        let slow_host = p2_prime(&stream(10, 20 * MS, 17 * MS), 0, 180 * MS);
        assert_eq!(slow_host.host_period, Some(20 * MS));
        assert!(slow_host.violations.is_empty(), "{slow_host:?}");
    }

    #[test]
    fn p2_prime_flags_late_and_missing_commits_after_damage() {
        let lines = steady(10);
        let report = p2_prime(&lines, 0, u64::MAX);
        assert_eq!(report.considered, 10);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        assert!(
            report.violations[0].contains("seq 10") && report.violations[0].contains("no commit"),
            "nothing follows the last frame done: {:?}",
            report.violations
        );

        let mut late = steady(4);
        late[2].t_commit = Some(late[1].t_frame_done.unwrap() + 20 * MS);
        late[2].t_render = late[2].t_commit.unwrap();
        let report = p2_prime(&late[..3], 0, u64::MAX);
        assert!(
            report.violations[0].contains("after 20.00 ms"),
            "{report:?}"
        );

        let mut quiet = steady(4);
        for l in &mut quiet {
            l.work_at_done = Some(false);
        }
        let report = p2_prime(&quiet, 0, u64::MAX);
        assert_eq!((report.considered, report.violations.len()), (0, 0));
    }

    #[test]
    fn p2_prime_counts_only_the_window() {
        let lines = steady(10);
        let report = p2_prime(&lines, 32 * MS, 64 * MS);
        assert_eq!(report.considered, 3);
        assert!(report.violations.is_empty());
        assert_eq!(
            done_to_commit_delays(&lines, 32 * MS, 64 * MS),
            [MS, MS, MS]
        );
    }

    /// Each attempt starts a quarter millisecond and `seq` microseconds before its commit;
    /// the skipped attempt of seq 4 leaves out the frame done of seq 3, as it does from the
    /// delays.
    #[test]
    fn p2_split_divides_the_delays_of_the_same_frames_where_the_drawing_starts() {
        let mut lines = steady(10);
        for l in &mut lines {
            l.t_render = l.t_commit.unwrap() - MS / 4 - l.seq * 1000;
        }
        lines[3].outcome = Outcome::Skipped;
        let (from, to) = (32 * MS, 64 * MS);

        let split = p2_split(&lines, from, to);

        assert_eq!(done_to_commit_delays(&lines, from, to), [MS, MS]);
        assert_eq!(
            split.to_commit,
            [MS / 4 + 3000, MS / 4 + 5000],
            "seq 3 and 5"
        );
        assert_eq!(split.to_render, [3 * MS / 4 - 5000, 3 * MS / 4 - 3000]);
    }

    /// The frame dones with work of seq 3 and 5 are followed by an exhausted and a skipped
    /// attempt, and that of seq 7, the last line, by none.
    #[test]
    fn p2_leaves_out_the_frame_dones_with_work_not_followed_by_a_submitted_attempt() {
        let mut lines = steady(7);
        for (i, outcome) in [(3, Outcome::Exhausted), (5, Outcome::Skipped)] {
            lines[i] = FrameLine {
                outcome,
                in_flight: None,
                ..line(i as u64 + 1, None, None)
            };
        }
        let (from, to) = (0, 200 * MS);

        let left_out = p2_left_out(&lines, from, to);

        assert_eq!(
            left_out,
            [Some(Outcome::Exhausted), Some(Outcome::Skipped), None]
        );
        assert_eq!(
            done_to_commit_delays(&lines, from, to),
            [MS, MS],
            "seq 1 and 2"
        );
    }

    #[test]
    fn longest_idle_measures_the_gap_and_its_wakeups() {
        let mut lines = steady(3);
        lines.push(FrameLine {
            wakeups: 7,
            ..line(4, Some(3_048 * MS), None)
        });
        let idle = longest_idle(&lines).unwrap();
        assert_eq!(idle.between, (3, 4));
        assert_eq!(idle.nanos, 3_015 * MS);
        assert!((idle.wakeup_rate() - 7.0 / 3.015).abs() < 1e-9);
    }

    #[test]
    fn p4_flags_exhaustion_and_too_many_frames_in_flight() {
        let mut lines = steady(5);
        assert!(p4_violations(&lines, 0, u64::MAX, 2).is_empty());
        lines[1].outcome = Outcome::Exhausted;
        lines[2].in_flight = Some(3);
        lines[3].in_flight = None;
        let violations = p4_violations(&lines, 0, u64::MAX, 2);
        assert_eq!(violations.len(), 3, "{violations:?}");
        assert!(p4_violations(&lines, 60 * MS, u64::MAX, 2).is_empty());
    }
}
