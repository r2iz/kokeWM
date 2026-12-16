// SPDX-License-Identifier: GPL-3.0-or-later
//! The missed vblanks of a head by cause (m3-plan 3 の 52, Z3; m5a-plan 3 の 20): a due flip
//! that missed is the client's (late-commit) when the frame's first damage came after the
//! time it was due less what a frame takes, so that no frame could have made it; otherwise
//! it is kokeWM's, through the CPU (its commit came at or after the time it was due) or the
//! GPU (the commit came in time, the frame's GPU work did not).
//!
//! The time it was due is the vblank after the flip before (its time from the flips' own
//! times: the flip before and this flip, a step of vblanks apart), or, for a frame planned
//! under applied VRR, its plan's target (the clock's, when its render started). What a frame
//! takes is the estimate its plan used (the CPU's time and the GPU's, with the margin;
//! ADR-006's M5a addendum, 10), noted as such. A frame without one (no plan, before M5a, or
//! a cold estimate) takes the GPU's window and a margin: the largest GPU time of the head's
//! [`WINDOW`] frames before; frames whose GPU time is unknown do not count, and a window
//! without one is zero (noted). A line without `t_damage` (a run before Z3, or a frame
//! without damage, such as an animation's) takes its render's start instead: kokeWM renders
//! a frame no earlier than its damage.

use crate::stats_log::{GpuPasses, Refresh, TtyFrameLine};

/// How many frames before a missed one the GPU's window spans.
pub(crate) const WINDOW: usize = 60;
/// The margin on top of the GPU's window: a damage within it of the vblank could not make
/// it either.
pub(crate) const MARGIN_NS: u64 = 1_000_000;

/// Why a due flip missed its vblank.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Cause {
    /// The frame's damage came too late for any frame to make the vblank: the client's.
    LateCommit,
    /// The damage came in time, but kokeWM's commit came after the vblank.
    CompositorCpu,
    /// The damage and the commit came in time, but the frame's GPU work did not.
    CompositorGpu,
}

/// The missed vblanks of a head by cause, each named by the frame's `seq`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MissCauses {
    pub(crate) late_commit: Vec<u64>,
    pub(crate) compositor_cpu: Vec<u64>,
    pub(crate) compositor_gpu: Vec<u64>,
    /// The misses whose GPU window had no known GPU time (it counted as zero).
    pub(crate) window_unknown: Vec<u64>,
    /// The misses split by the estimate of their plan, not by the window.
    pub(crate) by_estimate: Vec<u64>,
}

impl MissCauses {
    /// Adds the causes of `other`, another instance of the same head.
    pub(crate) fn absorb(&mut self, other: MissCauses) {
        self.late_commit.extend(other.late_commit);
        self.compositor_cpu.extend(other.compositor_cpu);
        self.compositor_gpu.extend(other.compositor_gpu);
        self.window_unknown.extend(other.window_unknown);
        self.by_estimate.extend(other.by_estimate);
    }
}

/// The cause of each of `missed` (seqs of `lines`, one instance of a head in `seq` order, as
/// [`flips`](super::flips::flips) found them). A missed seq without the flip before it or
/// its own flip times is left out.
pub(crate) fn causes(lines: &[TtyFrameLine], missed: &[u64]) -> MissCauses {
    let mut c = MissCauses::default();
    for &seq in missed {
        let Some(i) = lines.iter().position(|l| l.frame.seq == seq) else {
            continue;
        };
        let Some(cause) = cause(lines, i, &mut c) else {
            continue;
        };
        match cause {
            Cause::LateCommit => c.late_commit.push(seq),
            Cause::CompositorCpu => c.compositor_cpu.push(seq),
            Cause::CompositorGpu => c.compositor_gpu.push(seq),
        }
    }
    c
}

/// The cause of the miss of `lines[i]`, whose flip and the flip before carry their times and
/// vblank sequences; a miss split by its plan's estimate is added to `noted.by_estimate`, one
/// whose window has no GPU time to `noted.window_unknown`.
fn cause(lines: &[TtyFrameLine], i: usize, noted: &mut MissCauses) -> Option<Cause> {
    let line = &lines[i];
    let before = lines[..i]
        .iter()
        .rev()
        .find(|l| l.frame.t_frame_done.is_some())?;
    let (flip, before_flip) = (line.frame.t_frame_done?, before.frame.t_frame_done?);
    let step = line.flip.vblank_seq?.checked_sub(before.flip.vblank_seq?)?;
    if step == 0 {
        return None;
    }
    let due = match line.flip.plan {
        Some(plan) if matches!(plan.refresh, Refresh::Variable(_)) => plan.target,
        _ => before_flip + flip.checked_sub(before_flip)? / u64::from(step),
    };
    let takes = match line.flip.plan.and_then(|plan| plan.estimate) {
        Some(estimate) => {
            noted.by_estimate.push(line.frame.seq);
            estimate
        }
        None => {
            let window = lines[i.saturating_sub(WINDOW)..i]
                .iter()
                .filter_map(|l| l.flip.gpu.map(GpuPasses::total))
                .max();
            if window.is_none() {
                noted.window_unknown.push(line.frame.seq);
            }
            window.unwrap_or(0) + MARGIN_NS
        }
    };
    let deadline = due.saturating_sub(takes);
    let arrival = line.flip.t_damage.unwrap_or(line.frame.t_render);
    Some(if arrival > deadline {
        Cause::LateCommit
    } else if line.frame.t_commit.is_none_or(|commit| commit >= due) {
        Cause::CompositorCpu
    } else {
        Cause::CompositorGpu
    })
}

#[cfg(test)]
mod tests {
    use super::{MARGIN_NS, MissCauses, WINDOW, causes};
    use crate::stats_log::{
        Flip, FrameLine, GpuPasses, InFence, Outcome, Plan, Refresh, TtyFrameLine,
    };

    const MS: u64 = 1_000_000;
    /// The flip before the missed one: at 1000 ms, vblank 100. The missed flip comes two
    /// vblanks later, at 1032 ms: a refresh of 16 ms, and the due vblank at 1016 ms.
    const BEFORE_FLIP: u64 = 1000 * MS;
    const DUE: u64 = 1016 * MS;

    /// A submitted frame `seq` that flipped at `vblank_seq` at `flip`, rendered from
    /// `render`, committed at `commit`, its damage at `damage`, `gpu` ns of GPU time.
    fn line(
        seq: u64,
        vblank_seq: u32,
        flip: u64,
        render: u64,
        commit: u64,
        damage: Option<u64>,
        gpu: Option<u64>,
    ) -> TtyFrameLine {
        TtyFrameLine {
            frame: FrameLine {
                seq,
                t_render: render,
                t_commit: Some(commit),
                t_frame_done: Some(flip),
                outcome: Outcome::Submitted,
                ack: None,
                work_at_done: Some(true),
                in_flight: Some(1),
                wakeups: 1,
            },
            flip: Flip {
                vblank_seq: Some(vblank_seq),
                in_fence: Some(InFence::Pending),
                modeset: false,
                gpu_done: Some(true),
                t_damage: damage,
                gpu: gpu.map(|scene| GpuPasses {
                    scene,
                    ..GpuPasses::default()
                }),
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

    /// `history` frames before (each 16 ms and one vblank apart, with `gpu` ns of GPU time,
    /// the last one the flip before at [`BEFORE_FLIP`]), then the missed frame 2 vblanks
    /// later: its render at `render`, its commit at `commit`, its damage at `damage`.
    fn session(
        history: &[Option<u64>],
        render: u64,
        commit: u64,
        damage: Option<u64>,
    ) -> (Vec<TtyFrameLine>, u64) {
        let n = history.len() as u64;
        let mut lines: Vec<TtyFrameLine> = history
            .iter()
            .enumerate()
            .map(|(i, &gpu)| {
                let i = i as u64;
                let flip = BEFORE_FLIP - (n - 1 - i) * 16 * MS;
                let vblank = 100 - (n - 1 - i) as u32;
                line(
                    i + 1,
                    vblank,
                    flip,
                    flip - 10 * MS,
                    flip - 9 * MS,
                    None,
                    gpu,
                )
            })
            .collect();
        lines.push(line(
            n + 1,
            102,
            BEFORE_FLIP + 32 * MS,
            render,
            commit,
            damage,
            Some(MS),
        ));
        (lines, n + 1)
    }

    /// The table of m3-plan 3 の 52 (L0): with a GPU window of 2 ms and the 1 ms margin, the
    /// deadline of the damage is 1013 ms (the due vblank at 1016 ms less 3 ms). Each row is
    /// the missed frame's render, commit and damage (ms) and the cause expected.
    #[test]
    fn misses_split_by_the_damage_the_commit_and_the_gpu_window() {
        assert_eq!(MARGIN_NS, MS);
        let two_ms = [Some(2 * MS); 5];
        let ms = |v: f64| (v * MS as f64) as u64;
        let table = [
            ("in time, GPU late", 1001.0, 1003.0, Some(1000.5), "gpu"),
            ("in time, commit late", 1001.0, 1017.0, Some(1000.5), "cpu"),
            (
                "damage before the flip before",
                1000.2,
                1001.0,
                Some(990.0),
                "gpu",
            ),
            ("damage just in time", 1013.0, 1014.0, Some(1012.9), "gpu"),
            (
                "damage 1 ms before the vblank",
                1015.2,
                1015.6,
                Some(1015.0),
                "late",
            ),
            (
                "damage after the vblank",
                1020.0,
                1021.0,
                Some(1019.0),
                "late",
            ),
            (
                "no damage: the render's start",
                1014.5,
                1015.0,
                None,
                "late",
            ),
            ("no damage, render in time", 1005.0, 1006.0, None, "gpu"),
        ];
        for (what, render, commit, damage, expected) in table {
            let (lines, seq) = session(&two_ms, ms(render), ms(commit), damage.map(ms));
            let c = causes(&lines, &[seq]);
            assert_eq!(cause_of(&c, seq), expected, "{what}: {c:?}");
            assert!(c.window_unknown.is_empty(), "{what}");
        }
    }

    /// The window is the largest GPU time of the [`WINDOW`] frames before: a 5 ms frame
    /// inside it moves the deadline to 1010 ms, one older than it does not; without a known
    /// GPU time the window is zero (the deadline 1015 ms) and the miss is noted.
    #[test]
    fn the_gpu_window_is_the_largest_of_the_frames_before() {
        let damage = Some(1011 * MS);
        let (render, commit) = (1012 * MS, 1013 * MS);
        let mut inside = vec![Some(2 * MS); WINDOW];
        inside[3] = Some(5 * MS);
        let (lines, seq) = session(&inside, render, commit, damage);
        assert_eq!(cause_of(&causes(&lines, &[seq]), seq), "late");

        let mut older = vec![Some(2 * MS); WINDOW + 1];
        older[0] = Some(5 * MS);
        let (lines, seq) = session(&older, render, commit, damage);
        assert_eq!(cause_of(&causes(&lines, &[seq]), seq), "gpu");

        let unknown = vec![None; 4];
        let (lines, seq) = session(&unknown, 1014 * MS + MS / 2, 1015 * MS, Some(1014 * MS));
        let c = causes(&lines, &[seq]);
        assert_eq!(cause_of(&c, seq), "gpu");
        assert_eq!(c.window_unknown, [seq]);
    }

    /// A missed seq that is no line, or the first line (no flip before), has no cause.
    #[test]
    fn a_miss_without_the_flip_before_has_no_cause() {
        let (lines, _) = session(&[Some(MS)], 1001 * MS, 1002 * MS, None);
        assert_eq!(causes(&lines, &[1, 99]), MissCauses::default());
        let _ = DUE;
    }

    /// The missed frame (the last of `lines`) planned for `target` with `estimate` (ms) on
    /// `refresh`.
    fn plan_last(lines: &mut [TtyFrameLine], target: f64, estimate: Option<f64>, refresh: Refresh) {
        let ms = |v: f64| (v * MS as f64) as u64;
        let last = lines.last_mut().unwrap();
        last.flip.plan = Some(Plan {
            target: ms(target),
            class: "composite",
            estimate: estimate.map(ms),
            start_reason: "planned",
            start_offset: None,
            overload: false,
            refresh,
        });
    }

    /// M5a T3 (m5a-plan 3 の 20; ADR-006's M5a addendum, 10): a planned frame's miss is split
    /// by the estimate its plan used (the CPU's time and the GPU's with the margin), not by
    /// the report's own window: with an estimate of 5 ms the deadline of the damage is 1011
    /// ms (the window's would be 1013 ms). A plan without an estimate (a cold window) leaves
    /// the window's rule.
    #[test]
    fn misses_split_by_the_production_estimate() {
        let two_ms = [Some(2 * MS); 5];
        let ms = |v: f64| (v * MS as f64) as u64;
        let fixed = Refresh::Fixed(16 * MS);
        let rows = [
            (
                "damage after the estimate's deadline",
                Some(5.0),
                1012.5,
                1013.0,
                1012.0,
                "late",
            ),
            ("damage within it", Some(5.0), 1011.0, 1013.0, 1010.5, "gpu"),
            (
                "commit after the vblank",
                Some(5.0),
                1001.0,
                1017.0,
                1000.5,
                "cpu",
            ),
            (
                "cold: the window's rule",
                None,
                1012.5,
                1013.0,
                1012.0,
                "gpu",
            ),
        ];
        for (what, estimate, render, commit, damage, expected) in rows {
            let (mut lines, seq) = session(&two_ms, ms(render), ms(commit), Some(ms(damage)));
            plan_last(&mut lines, 1016.0, estimate, fixed);
            let c = causes(&lines, &[seq]);
            assert_eq!(cause_of(&c, seq), expected, "{what}: {c:?}");
            let by_estimate: &[u64] = if estimate.is_some() { &[seq] } else { &[] };
            assert_eq!(c.by_estimate, by_estimate, "{what}");
        }
        let (mut lines, seq) = session(&[None; 4], ms(1011.0), ms(1013.0), Some(ms(1010.5)));
        plan_last(&mut lines, 1016.0, Some(5.0), fixed);
        let c = causes(&lines, &[seq]);
        assert_eq!(cause_of(&c, seq), "gpu");
        assert!(c.window_unknown.is_empty(), "the estimate needs no window");
    }

    /// M5a T3 (m5a-plan 3 の 20): under applied VRR the frame was due at its target (the
    /// clock's, when its render started), not at a vblank: with a target of 1020 ms and an
    /// estimate of 4 ms the deadline of the damage is 1016 ms, and a commit at or after 1020
    /// ms is kokeWM's CPU's. Without an estimate the window's rule holds, from the target.
    #[test]
    fn misses_split_by_the_clock_target_under_vrr() {
        let two_ms = [Some(2 * MS); 5];
        let ms = |v: f64| (v * MS as f64) as u64;
        let vrr = Refresh::Variable(7 * MS);
        let rows = [
            (
                "damage after the deadline",
                Some(4.0),
                1017.5,
                1019.0,
                1017.0,
                "late",
            ),
            (
                "in time, the GPU late",
                Some(4.0),
                1015.5,
                1019.0,
                1015.0,
                "gpu",
            ),
            (
                "commit at the target",
                Some(4.0),
                1015.5,
                1020.0,
                1015.0,
                "cpu",
            ),
            (
                "no estimate: 2 ms and 1 ms",
                None,
                1016.6,
                1018.0,
                1016.5,
                "gpu",
            ),
            ("no estimate, late", None, 1017.5, 1018.0, 1017.2, "late"),
        ];
        for (what, estimate, render, commit, damage, expected) in rows {
            let (mut lines, seq) = session(&two_ms, ms(render), ms(commit), Some(ms(damage)));
            plan_last(&mut lines, 1020.0, estimate, vrr);
            let c = causes(&lines, &[seq]);
            assert_eq!(cause_of(&c, seq), expected, "{what}: {c:?}");
        }
    }

    fn cause_of(c: &MissCauses, seq: u64) -> &'static str {
        match (
            c.late_commit.contains(&seq),
            c.compositor_cpu.contains(&seq),
            c.compositor_gpu.contains(&seq),
        ) {
            (true, false, false) => "late",
            (false, true, false) => "cpu",
            (false, false, true) => "gpu",
            _ => "none or several",
        }
    }
}
