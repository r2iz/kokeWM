// SPDX-License-Identifier: GPL-3.0-or-later
//! The flips of a TTY run's frame lines (plan 8.3): the IN_FENCE of each commit, whether the
//! GPU had completed the frame at its flip, the flips that never came, and the vblanks
//! missed where a flip was due.
//!
//! A flip is due at the vblank after the flip of the line before it when that flip found
//! work (`work_at_done=1`), unless the frame starts anew: a modeset (the session's first
//! frame, and the first frame after each resume), or the first flip after a resume. A due
//! flip planned under applied VRR (M5a) is due at its plan's target instead, and missed when
//! it came after the target and the shortest interval (m5a-plan 3 の 20). The
//! vblank counter runs on while the session is paused, so a step across a pause is no
//! miss. A flip still pending when the pause is handled is due as any other: its commit is
//! in the kernel already, and it completes at its vblank while kokewm is paused (S3's
//! round trip had two, each one vblank after the flip before it).

use super::session::Resume;
use crate::stats_log::{InFence, Outcome, TtyFrameLine};

/// What the flips of a run show. The frames are named by their `seq`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Flips {
    pub(crate) submitted: usize,
    /// Commits whose IN_FENCE_FD was a sync_file of a frame the GPU had not completed.
    pub(crate) pending: usize,
    /// Commits whose frame the GPU had completed.
    pub(crate) signaled: usize,
    /// Commits whose IN_FENCE_FD was -1 while the GPU had not completed the frame.
    pub(crate) implicit: Vec<u64>,
    /// Submitted frames without `in_fence`.
    pub(crate) without_in_fence: Vec<u64>,
    /// Flips reported before the GPU had completed the frame (`gpu_done=0`).
    pub(crate) gpu_not_done: Vec<u64>,
    /// Submitted frames whose commit re-applied the whole state.
    pub(crate) modesets: Vec<u64>,
    /// The modesets whose flip came.
    pub(crate) modesets_flipped: usize,
    /// Submitted frames whose flip never came, the last one left out (the session may end
    /// before its vblank).
    pub(crate) missing: Vec<u64>,
    /// Flips without `vblank_seq`.
    pub(crate) without_vblank_seq: Vec<u64>,
    /// Flips whose `vblank_seq` is not above the previous flip's.
    pub(crate) not_increasing: Vec<u64>,
    /// Flips of commits other than modesets reported before the commit returned (a modeset
    /// commit blocks, and its flip event comes before it returns).
    pub(crate) before_commit: Vec<u64>,
    /// The flips that were due at the vblank after the previous one (their frames).
    pub(crate) due: Vec<u64>,
    /// The due flips that came two or more vblanks after the previous one (under VRR: after
    /// their target and the shortest interval).
    pub(crate) missed: Vec<u64>,
    /// The largest vblank step of a due flip: the flip's seq and the step.
    pub(crate) largest_due_step: Option<(u64, u32)>,
    /// The longest time from a commit (not a modeset) to its flip: the frame's seq and the
    /// time in nanoseconds.
    pub(crate) slowest_flip: Option<(u64, u64)>,
    /// Each modeset that flipped, with the time from its render to its flip in nanoseconds:
    /// how long a head took to show its first frame after its start, a resume, a power-on
    /// or a wake.
    pub(crate) modeset_flips: Vec<(u64, u64)>,
}

impl Flips {
    /// Adds the flips of `other`, another instance of the same head (driven again after its
    /// monitor went and came), to these.
    pub(crate) fn absorb(&mut self, other: Flips) {
        self.submitted += other.submitted;
        self.pending += other.pending;
        self.signaled += other.signaled;
        self.implicit.extend(other.implicit);
        self.without_in_fence.extend(other.without_in_fence);
        self.gpu_not_done.extend(other.gpu_not_done);
        self.modesets.extend(other.modesets);
        self.modesets_flipped += other.modesets_flipped;
        self.missing.extend(other.missing);
        self.without_vblank_seq.extend(other.without_vblank_seq);
        self.not_increasing.extend(other.not_increasing);
        self.before_commit.extend(other.before_commit);
        self.due.extend(other.due);
        self.missed.extend(other.missed);
        self.largest_due_step = largest(self.largest_due_step, other.largest_due_step);
        self.slowest_flip = largest(self.slowest_flip, other.slowest_flip);
        self.modeset_flips.extend(other.modeset_flips);
    }

    /// The share of the due flips that were missed (0 without due flips).
    pub(crate) fn missed_share(&self) -> f64 {
        if self.due.is_empty() {
            0.0
        } else {
            self.missed.len() as f64 / self.due.len() as f64
        }
    }
}

/// What makes a run's heads modeset, which [`flips`] takes into account.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Modesets {
    /// The start and each resume: the CRTC's vblank counter runs on across them.
    AtResumes,
    /// Also each power-on, wake and monitor that came (S6a's DPMS, suspends and hotplug):
    /// the counter may start anew at each, as a CRTC turned on again or another CRTC may.
    AtEvents,
}

/// The flips of `lines` (in `seq` order) of a session that resumed as `resumes` says,
/// whose modesets come as `modesets` says.
pub(crate) fn flips(lines: &[TtyFrameLine], resumes: &[Resume], modesets: Modesets) -> Flips {
    let submitted: Vec<&TtyFrameLine> = lines
        .iter()
        .filter(|l| l.frame.outcome == Outcome::Submitted)
        .collect();
    let mut f = Flips {
        submitted: submitted.len(),
        ..Flips::default()
    };
    for (i, line) in submitted.iter().enumerate() {
        let seq = line.frame.seq;
        match line.flip.in_fence {
            Some(InFence::Pending) => f.pending += 1,
            Some(InFence::Signaled) => f.signaled += 1,
            Some(InFence::Implicit) => f.implicit.push(seq),
            None => f.without_in_fence.push(seq),
        }
        if line.flip.modeset {
            f.modesets.push(seq);
        }
        let Some(flip) = line.frame.t_frame_done else {
            if i + 1 < submitted.len() {
                f.missing.push(seq);
            }
            continue;
        };
        f.modesets_flipped += usize::from(line.flip.modeset);
        if line.flip.modeset {
            f.modeset_flips
                .push((seq, flip.saturating_sub(line.frame.t_render)));
        }
        if line.flip.gpu_done == Some(false) {
            f.gpu_not_done.push(seq);
        }
        if line.flip.vblank_seq.is_none() {
            f.without_vblank_seq.push(seq);
        }
        if let Some(commit) = line.frame.t_commit.filter(|_| !line.flip.modeset) {
            match flip.checked_sub(commit) {
                None => f.before_commit.push(seq),
                Some(time) if f.slowest_flip.is_none_or(|(_, slowest)| time > slowest) => {
                    f.slowest_flip = Some((seq, time));
                }
                Some(_) => {}
            }
        }
    }
    let starts = new_starts(lines, resumes);
    let mut last_vblank = lines.first().and_then(|l| l.flip.vblank_seq);
    for (before, line) in lines.iter().zip(lines.iter().skip(1)) {
        let Some(vblank) = line.flip.vblank_seq else {
            continue;
        };
        if modesets == Modesets::AtEvents && line.flip.modeset {
            last_vblank = None;
        }
        let increasing = last_vblank.is_none_or(|last| vblank > last);
        last_vblank = Some(vblank);
        if !increasing {
            f.not_increasing.push(line.frame.seq);
            continue;
        }
        // When the line before has a vblank_seq, it is `last_vblank`, below `vblank`.
        let Some(before_vblank) = before.flip.vblank_seq else {
            continue;
        };
        if before.frame.work_at_done != Some(true) || starts.contains(&line.frame.seq) {
            continue;
        }
        f.due.push(line.frame.seq);
        let step = vblank - before_vblank;
        let missed = match line.flip.plan.and_then(|plan| plan.vrr_miss_after()) {
            Some(limit) => line.frame.t_frame_done.is_some_and(|flip| flip > limit),
            None => step >= 2,
        };
        if missed {
            f.missed.push(line.frame.seq);
        }
        if f.largest_due_step.is_none_or(|(_, largest)| step > largest) {
            f.largest_due_step = Some((line.frame.seq, step));
        }
    }
    f
}

/// The larger by its second value of two `(seq, value)`, the first on a tie.
fn largest<T: Ord + Copy>(a: Option<(u64, T)>, b: Option<(u64, T)>) -> Option<(u64, T)> {
    match (a, b) {
        (Some(a), Some(b)) if b.1 > a.1 => Some(b),
        (a, b) => a.or(b),
    }
}

/// The frames of `lines` that start anew, so that no flip is due for them: the modesets,
/// and the flip pending at each resume that `resumes` says had one (the last flip before
/// that resume's modeset). Every modeset but the session's first frame is a resume's.
fn new_starts(lines: &[TtyFrameLine], resumes: &[Resume]) -> Vec<u64> {
    let modesets: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.flip.modeset)
        .map(|(i, _)| i)
        .collect();
    let mut starts: Vec<u64> = modesets.iter().map(|&i| lines[i].frame.seq).collect();
    let first_frame = lines
        .iter()
        .position(|l| l.frame.outcome == Outcome::Submitted);
    let resume_modesets = modesets.iter().filter(|&&i| Some(i) != first_frame);
    for (&modeset, resume) in resume_modesets.zip(resumes) {
        let pending_flip = lines[..modeset]
            .iter()
            .rev()
            .find(|l| l.frame.t_frame_done.is_some());
        if let (true, Some(flip)) = (resume.flip_pending, pending_flip) {
            starts.push(flip.frame.seq);
        }
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::{Flips, Modesets, flips};
    use crate::stats_log::{Flip, FrameLine, InFence, Outcome, Plan, Refresh, TtyFrameLine};
    use crate::tty_report::session::Resume;

    const MS: u64 = 1_000_000;

    /// A submitted frame `seq` that flipped at `vblank_seq`, 16 ms per vblank, committed 5 ms
    /// before its flip, finding `work` at the flip.
    fn flipped(seq: u64, vblank_seq: u32, work: bool) -> TtyFrameLine {
        let t_frame_done = u64::from(vblank_seq) * 16 * MS;
        TtyFrameLine {
            frame: FrameLine {
                seq,
                t_render: t_frame_done - 6 * MS,
                t_commit: Some(t_frame_done - 5 * MS),
                t_frame_done: Some(t_frame_done),
                outcome: Outcome::Submitted,
                ack: None,
                work_at_done: Some(work),
                in_flight: Some(1),
                wakeups: 1,
            },
            flip: Flip {
                vblank_seq: Some(vblank_seq),
                in_fence: Some(InFence::Pending),
                modeset: false,
                gpu_done: Some(true),
                t_damage: None,
                gpu: None,
                plan: None,
                t_client_commit: None,
                t_input: None,
                t_gpu_done: None,
                client_fence_wait: None,
            },
            output: None,
            instance: 0,
        }
    }

    fn modeset(line: TtyFrameLine) -> TtyFrameLine {
        TtyFrameLine {
            flip: Flip {
                modeset: true,
                ..line.flip
            },
            ..line
        }
    }

    /// `line` planned for `target` (ms) on a refresh of `refresh`.
    fn planned(line: TtyFrameLine, target: u64, refresh: Refresh) -> TtyFrameLine {
        TtyFrameLine {
            flip: Flip {
                plan: Some(Plan {
                    target: target * MS,
                    class: "composite",
                    estimate: None,
                    start_reason: "vrr",
                    start_offset: None,
                    overload: false,
                    refresh,
                }),
                ..line.flip
            },
            ..line
        }
    }

    /// M5a T3 (m5a-plan 3 の 20): under applied VRR a due flip missed when it came later
    /// than its target and the shortest interval, whatever the vblanks between it and the
    /// flip before; a frame planned at a fixed refresh keeps the vblanks' rule.
    #[test]
    fn under_vrr_a_due_flip_misses_by_its_target() {
        let vrr = Refresh::Variable(7 * MS);
        let lines = [
            flipped(1, 100, true),
            planned(flipped(2, 101, true), 1609, vrr),
            planned(flipped(3, 102, true), 1624, vrr),
            planned(flipped(4, 104, true), 1648, Refresh::Fixed(16 * MS)),
            planned(flipped(5, 106, true), 1690, vrr),
        ];
        let f = flips(&lines, &[], Modesets::AtResumes);
        assert_eq!(f.due, [2, 3, 4, 5]);
        assert_eq!(
            f.missed,
            [3, 4],
            "2 at its limit, 5 within it two vblanks on"
        );
    }

    /// A session of 12 frames with two resumes, the second with a flip still pending.
    fn session() -> Vec<TtyFrameLine> {
        vec![
            modeset(flipped(1, 100, true)),
            flipped(2, 101, true),
            flipped(3, 103, true),
            flipped(4, 104, false),
            flipped(5, 110, true),
            flipped(6, 111, true),
            modeset(flipped(7, 5000, true)),
            flipped(8, 5001, true),
            flipped(9, 5003, true),
            flipped(10, 9000, true),
            modeset(flipped(11, 9001, true)),
            flipped(12, 9002, true),
        ]
    }

    #[test]
    fn tty_report_counts_missed_vblanks_excluding_modesets_and_the_first_flip_after_a_resume() {
        let resumes = [
            Resume {
                flip_pending: false,
                activation_us: None,
            },
            Resume {
                flip_pending: true,
                activation_us: None,
            },
        ];
        let f = flips(&session(), &resumes, Modesets::AtResumes);
        assert_eq!(f.submitted, 12);
        assert_eq!(f.modesets, [1, 7, 11]);
        assert_eq!(f.modesets_flipped, 3);
        assert_eq!(
            f.due,
            [2, 3, 4, 6, 8, 9, 12],
            "2, 3, 4, 6, 8, 9 and 12 (6 whether or not it was pending at the first pause): \
             not 5 (idle before it), not 1, 7 and 11 (modesets), not 10 (the flip pending at \
             the second resume)"
        );
        assert_eq!(f.missed, [3, 9]);
        assert_eq!(f.largest_due_step, Some((3, 2)));
        assert!((f.missed_share() - 2.0 / 7.0).abs() < 1e-12);
        assert!(f.not_increasing.is_empty());
        assert!(f.missing.is_empty() && f.before_commit.is_empty());
        assert_eq!(f.slowest_flip, Some((2, 5 * MS)));
        assert_eq!(
            f.modeset_flips,
            [(1, 6 * MS), (7, 6 * MS), (11, 6 * MS)],
            "from each modeset's render to its flip"
        );

        let unknown = flips(&session(), &resumes[..1], Modesets::AtResumes);
        assert_eq!(
            unknown.missed,
            [3, 9, 10],
            "without the WARN of the pending flip, the step across the pause is a miss"
        );
        assert_eq!(flips(&[], &[], Modesets::AtResumes).missed_share(), 0.0);
    }

    #[test]
    fn tty_report_flags_implicit_fences_gpu_not_done_and_missing_flips() {
        let mut lines = vec![
            modeset(flipped(1, 100, true)),
            flipped(2, 101, true),
            flipped(3, 102, true),
            flipped(4, 103, true),
            flipped(5, 102, true),
            flipped(6, 103, true),
            flipped(7, 104, true),
            flipped(8, 105, true),
            flipped(9, 106, true),
        ];
        lines[1].flip.in_fence = Some(InFence::Implicit);
        lines[2].flip.gpu_done = Some(false);
        lines[3].frame.t_frame_done = None;
        lines[3].frame.work_at_done = None;
        lines[3].flip.vblank_seq = None;
        lines[3].flip.gpu_done = None;
        lines[5].frame.t_commit = Some(lines[5].frame.t_frame_done.unwrap() + MS);
        lines[6].flip.vblank_seq = None;
        lines[7].flip.in_fence = Some(InFence::Signaled);
        lines[8].flip.in_fence = None;
        let mut last = flipped(10, 107, true);
        last.frame.t_frame_done = None;
        last.flip.vblank_seq = None;
        lines.push(last);
        lines.push(TtyFrameLine {
            frame: FrameLine {
                outcome: Outcome::Skipped,
                t_commit: None,
                t_frame_done: None,
                work_at_done: None,
                in_flight: None,
                ..flipped(11, 108, true).frame
            },
            flip: Flip::default(),
            output: None,
            instance: 0,
        });
        let f = flips(&lines, &[], Modesets::AtResumes);
        assert_eq!(f.submitted, 10);
        assert_eq!(f.implicit, [2]);
        assert_eq!(f.without_in_fence, [9]);
        assert_eq!(
            (f.pending, f.signaled),
            (7, 1),
            "1, 3, 4, 5, 6, 7 and 10 are pending, 8 signaled"
        );
        assert_eq!(f.gpu_not_done, [3]);
        assert_eq!(f.missing, [4], "10 is the last submitted frame");
        assert_eq!(f.without_vblank_seq, [7]);
        assert_eq!(f.not_increasing, [5]);
        assert_eq!(f.before_commit, [6]);
        assert_eq!(
            f.due,
            [2, 3, 6, 9],
            "2, 3, 6 and 9: each follows a flip with work and has a vblank_seq, as does \
             the flip before it"
        );
        assert!(f.missed.is_empty(), "{f:?}");
    }

    /// A power-on, a wake or a monitor that came drives a head anew, maybe on another CRTC
    /// or one turned on again: its vblank counter may restart there, which is no flip out of
    /// order. Across a resume, the counter runs on.
    #[test]
    fn the_vblank_counter_may_restart_at_a_modeset_of_an_event() {
        let lines = [
            modeset(flipped(1, 100, true)),
            flipped(2, 101, true),
            modeset(flipped(3, 50, true)),
            flipped(4, 51, true),
            flipped(5, 49, true),
        ];
        let f = flips(&lines, &[], Modesets::AtResumes);
        assert_eq!(f.not_increasing, [3, 5]);
        let f = flips(&lines, &[], Modesets::AtEvents);
        assert_eq!(
            f.not_increasing,
            [5],
            "only within a modeset's run of flips"
        );
        assert_eq!(
            f.due,
            [2, 4],
            "2 and 4: not the modesets, not 5 (out of order)"
        );
        assert!(f.missed.is_empty(), "{f:?}");
    }

    /// A head driven again after its monitor went and came is counted with its earlier
    /// instances: the numbers add, the frames named join.
    #[test]
    fn the_flips_of_a_heads_instances_add_up() {
        let first = [modeset(flipped(1, 100, true)), flipped(2, 102, true)];
        let second = [modeset(flipped(1, 40, true)), flipped(2, 41, true)];
        let mut f = flips(&first, &[], Modesets::AtEvents);
        f.absorb(flips(&second, &[], Modesets::AtEvents));
        assert_eq!(f.submitted, 4);
        assert_eq!(f.pending, 4);
        assert_eq!(f.modesets, [1, 1]);
        assert_eq!(f.modesets_flipped, 2);
        assert_eq!((f.due.clone(), f.missed.clone()), (vec![2, 2], vec![2]));
        assert_eq!(f.largest_due_step, Some((2, 2)));
        assert_eq!(f.modeset_flips, [(1, 6 * MS), (1, 6 * MS)]);
        assert_eq!(f.slowest_flip, Some((2, 5 * MS)));
    }

    #[test]
    fn an_idle_session_has_nothing_due() {
        let lines = [
            modeset(flipped(1, 100, false)),
            flipped(2, 400, false),
            flipped(3, 900, false),
        ];
        let f = flips(&lines, &[], Modesets::AtResumes);
        assert_eq!(
            f,
            Flips {
                submitted: 3,
                pending: 3,
                modesets: vec![1],
                modesets_flipped: 1,
                slowest_flip: Some((2, 5 * MS)),
                modeset_flips: vec![(1, 6 * MS)],
                ..Flips::default()
            }
        );
    }
}
