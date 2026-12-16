// SPDX-License-Identifier: GPL-3.0-or-later
//! How often one output was asked for a frame, by cause, and what its present attempts
//! ended in, since its backend adopted it (`kokectl debug frames`; judgment-log 146.3).
//! Counts, never times: two readings of one output, subtracted, tell what came between them.
//!
//! The backend counts an iteration for every output it drives when it hands out the
//! iteration's redraw requests ([`State::take_redraw`](super::State::take_redraw)), once per
//! output with all that the requests asked of it ([`IterationAsks`]): damage and each of its
//! causes (an iteration counts once per cause present, so the causes may sum to more than the
//! damaged iterations), the next frame of an animation, and frame callbacks to answer. A
//! frame request the backend gives its own clock (after a frame latched a fifo barrier) is
//! not an ask. An attempt is one present of the output, told by its result
//! ([`Attempt::of`]); a commit without a buffer and the captures drawn on offscreens of their
//! own are not attempts.

use super::redraw::{DamageCause, DamageCauses, RedrawRequests};
use crate::input::OutputId;
use crate::output::render_state::FrameOutcome;

/// What a present attempt ended in.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Attempt {
    /// A frame was queued for display (with the captures it carried, or not).
    Submitted,
    /// Nothing was damaged: nothing was drawn.
    Skipped,
    /// Nothing was damaged, and the captures that waited were drawn without a frame.
    Captured,
    /// The present failed.
    Failed,
}

impl Attempt {
    /// Every outcome, in this order.
    pub(crate) const ALL: [Self; 4] =
        [Self::Submitted, Self::Skipped, Self::Captured, Self::Failed];

    /// The attempt a present's result tells.
    pub(crate) fn of<E>(result: &Result<FrameOutcome, E>) -> Self {
        match result {
            Ok(FrameOutcome::Queued { .. }) => Self::Submitted,
            Ok(FrameOutcome::Skipped) => Self::Skipped,
            Ok(FrameOutcome::Captured { .. }) => Self::Captured,
            Err(_) => Self::Failed,
        }
    }
}

/// What one iteration's redraw requests asked of one output.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct IterationAsks {
    /// What caused the damage; empty without damage.
    pub(crate) damage: DamageCauses,
    /// The output's last frame drew a window in motion: it draws its next one.
    pub(crate) animating: bool,
    /// The output has frame callbacks to answer.
    pub(crate) callbacks: bool,
}

impl IterationAsks {
    /// What `redraw` asks of output `id` (the damage asked of it, not of other outputs
    /// alone), with the damage the backend adds of its own (`own`: its device rebuilt, its
    /// debug scene moving).
    pub(crate) fn of(redraw: &RedrawRequests, own: DamageCauses, id: OutputId) -> Self {
        let asked = redraw
            .damage_of(id)
            .map_or_else(DamageCauses::default, |damage| damage.causes());
        Self {
            damage: asked.union(own),
            animating: redraw.animating.contains(&id),
            callbacks: redraw.frame_callbacks.contains(&id),
        }
    }
}

/// One output's counts since its backend adopted it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FrameCounts {
    iterations: u64,
    damaged: u64,
    by_cause: [u64; DamageCause::ALL.len()],
    animating: u64,
    callbacks: u64,
    attempts: [u64; Attempt::ALL.len()],
}

impl FrameCounts {
    /// One iteration handed out its requests, which asked `asks` of the output.
    pub(crate) fn asked(&mut self, asks: IterationAsks) {
        self.iterations += 1;
        if !asks.damage.is_empty() {
            self.damaged += 1;
        }
        for cause in DamageCause::ALL {
            if asks.damage.contains(cause) {
                self.by_cause[cause as usize] += 1;
            }
        }
        self.animating += u64::from(asks.animating);
        self.callbacks += u64::from(asks.callbacks);
    }

    /// One present attempt of the output ended in `attempt`.
    pub(crate) fn attempted(&mut self, attempt: Attempt) {
        self.attempts[attempt as usize] += 1;
    }

    /// The iterations counted.
    pub(crate) fn iterations(&self) -> u64 {
        self.iterations
    }

    /// The iterations whose requests carried damage.
    pub(crate) fn damaged(&self) -> u64 {
        self.damaged
    }

    /// The iterations whose damage `cause` caused (among others or alone).
    pub(crate) fn damaged_by(&self, cause: DamageCause) -> u64 {
        self.by_cause[cause as usize]
    }

    /// The iterations that asked the output for an animation's next frame.
    pub(crate) fn animating(&self) -> u64 {
        self.animating
    }

    /// The iterations that asked the output to answer frame callbacks.
    pub(crate) fn callbacks(&self) -> u64 {
        self.callbacks
    }

    /// The attempts that ended in `attempt`.
    pub(crate) fn attempts(&self, attempt: Attempt) -> u64 {
        self.attempts[attempt as usize]
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use koke_resource::retire::GpuPoint;
    use koke_time::MonoTime;

    use super::{Attempt, FrameCounts, IterationAsks};
    use crate::app::redraw::DamageCause::{self, Commit, Cursor, DebugScene, Rebuilt, Scene};
    use crate::app::redraw::{DamageCauses, RedrawRequests, Route};
    use crate::input::OutputId;
    use crate::output::render_state::FrameOutcome;
    use crate::output::{FrameId, PlaneOutcome, PresentedFrame};

    fn queued(captures: Option<GpuPoint>) -> FrameOutcome {
        FrameOutcome::Queued {
            frame: PresentedFrame {
                id: FrameId(1),
                gpu_work: Some(GpuPoint::new(2)),
            },
            client_buffers: Vec::new(),
            captures,
            planes: PlaneOutcome::default(),
            user_drawn: Vec::new(),
        }
    }

    /// Every result of a present is one attempt, told once: a queued frame (with captures or
    /// not) is submitted, a skip skipped, captures without a frame captured, an error failed.
    #[test]
    fn an_attempt_is_told_by_its_result() {
        let table: [(Result<FrameOutcome, ()>, Attempt); 5] = [
            (Ok(queued(None)), Attempt::Submitted),
            (Ok(queued(Some(GpuPoint::new(3)))), Attempt::Submitted),
            (Ok(FrameOutcome::Skipped), Attempt::Skipped),
            (
                Ok(FrameOutcome::Captured {
                    point: GpuPoint::new(4),
                }),
                Attempt::Captured,
            ),
            (Err(()), Attempt::Failed),
        ];
        for (result, attempt) in &table {
            assert_eq!(Attempt::of(result), *attempt, "{result:?}");
        }
    }

    /// Each attempt raises its own outcome by one, and nothing else.
    #[test]
    fn each_attempt_raises_its_outcome_alone() {
        for attempt in Attempt::ALL {
            let mut counts = FrameCounts::default();
            counts.attempted(attempt);
            let mut attempts = [0; Attempt::ALL.len()];
            attempts[attempt as usize] = 1;
            assert_eq!(
                counts,
                FrameCounts {
                    attempts,
                    ..FrameCounts::default()
                },
                "{attempt:?}"
            );
        }
        let mut counts = FrameCounts::default();
        for attempt in [
            Attempt::Skipped,
            Attempt::Submitted,
            Attempt::Skipped,
            Attempt::Failed,
        ] {
            counts.attempted(attempt);
        }
        let told = Attempt::ALL.map(|attempt| counts.attempts(attempt));
        assert_eq!(told, [1, 2, 0, 1]);
    }

    /// An iteration counts once, its damage once whatever its causes, each cause once, and
    /// the animation and the frame-callback asks once each when it carries them; one that asks
    /// nothing counts itself alone.
    #[test]
    fn an_iteration_counts_once_and_each_of_its_asks_once() {
        let table: [(IterationAsks, FrameCounts); 5] = [
            (IterationAsks::default(), counted(1, &[], 0, 0)),
            (
                IterationAsks {
                    damage: DamageCauses::from([Commit]),
                    ..IterationAsks::default()
                },
                counted(1, &[Commit], 0, 0),
            ),
            (
                IterationAsks {
                    damage: DamageCauses::from([Commit, Cursor, Scene]),
                    animating: true,
                    callbacks: true,
                },
                counted(1, &[Commit, Cursor, Scene], 1, 1),
            ),
            (
                IterationAsks {
                    animating: true,
                    ..IterationAsks::default()
                },
                counted(1, &[], 1, 0),
            ),
            (
                IterationAsks {
                    damage: DamageCauses::from([Rebuilt, DebugScene]),
                    callbacks: true,
                    ..IterationAsks::default()
                },
                counted(1, &[Rebuilt, DebugScene], 0, 1),
            ),
        ];
        for (asks, expected) in &table {
            let mut counts = FrameCounts::default();
            counts.asked(*asks);
            assert_eq!(counts, *expected, "{asks:?}");
        }
        let mut counts = FrameCounts::default();
        for (asks, _) in &table {
            counts.asked(*asks);
        }
        assert_eq!(
            (
                counts.iterations(),
                counts.damaged(),
                DamageCause::ALL.map(|cause| counts.damaged_by(cause)),
                counts.animating(),
                counts.callbacks(),
            ),
            (5, 3, [2, 0, 1, 0, 1, 0, 1, 1], 2, 2)
        );
    }

    /// One output's asks of an iteration: the causes of the damage asked of it (of every
    /// output, or of it alone) with the backend's own, and the animation and the frame
    /// callbacks of that output alone (P4: not the damage asked of another output alone).
    #[test]
    fn an_outputs_asks_are_its_own_and_the_damage_asked_of_it() {
        let (one, two) = (OutputId(1), OutputId(2));
        let at = MonoTime::from_since_origin(Duration::from_secs(1));
        let mut redraw = RedrawRequests::default();
        redraw.damaged(at, Scene, &Route::Outputs(BTreeSet::from([one])));
        redraw.animating.insert(one);
        redraw.frame_callbacks.insert(two);
        let mut with_commit = redraw.clone();
        with_commit.damaged(at, Commit, &Route::Everywhere);
        let own = DamageCauses::from([Rebuilt]);
        assert_eq!(
            IterationAsks::of(&with_commit, own, one),
            IterationAsks {
                damage: DamageCauses::from([Commit, Scene, Rebuilt]),
                animating: true,
                callbacks: false,
            }
        );
        assert_eq!(
            IterationAsks::of(&with_commit, DamageCauses::default(), two),
            IterationAsks {
                damage: DamageCauses::from([Commit]),
                animating: false,
                callbacks: true,
            }
        );
        assert_eq!(
            IterationAsks::of(&redraw, DamageCauses::default(), two),
            IterationAsks {
                damage: DamageCauses::default(),
                animating: false,
                callbacks: true,
            },
            "the damage asked of another output alone"
        );
        assert_eq!(
            IterationAsks::of(&RedrawRequests::default(), DamageCauses::default(), one),
            IterationAsks::default(),
            "taken: nothing"
        );
    }

    /// P4 (judgment-log 146.5): a commit routed to one output reaches that output's asks
    /// alone, on three outputs.
    #[test]
    fn a_routed_commit_reaches_its_outputs_asks_alone() {
        let outputs = [OutputId(1), OutputId(2), OutputId(3)];
        let at = MonoTime::from_since_origin(Duration::from_secs(1));
        let mut redraw = RedrawRequests::default();
        redraw.damaged(at, Commit, &Route::Outputs(BTreeSet::from([outputs[1]])));
        assert_eq!(
            outputs.map(|o| IterationAsks::of(&redraw, DamageCauses::default(), o).damage),
            [
                DamageCauses::default(),
                DamageCauses::from([Commit]),
                DamageCauses::default()
            ]
        );
    }

    /// The counts of one iteration that asked `causes`, `animating` and `callbacks` times.
    fn counted(
        iterations: u64,
        causes: &[DamageCause],
        animating: u64,
        callbacks: u64,
    ) -> FrameCounts {
        let mut by_cause = [0; DamageCause::ALL.len()];
        for &cause in causes {
            by_cause[cause as usize] = 1;
        }
        FrameCounts {
            iterations,
            damaged: u64::from(!causes.is_empty()),
            by_cause,
            animating,
            callbacks,
            ..FrameCounts::default()
        }
    }
}
