// SPDX-License-Identifier: GPL-3.0-or-later
//! The cursor plane's rest (m5a-tables 2.1 row 7, P1, J-1506): an output whose cursor plane
//! failed to take the cursor twice within its last [`WINDOW`] queued frames does not offer
//! the cursor to the plane for its next [`REST`] queued frames. Each move between the plane
//! and the primary plane redraws the output in full (Smithay's damage tracker sees the
//! cursor join or leave the primary plane's elements), so a plane that takes and refuses by
//! turns would cost a full frame each time; the rest bounds that.
//!
//! It counts queued frames only (a present with nothing to show is no frame), whatever they
//! offered: a frame composited without an offer is a frame without a refusal.

use std::collections::VecDeque;

use crate::output::{CursorOutcome, NotTakenAt};

/// How many of the last queued frames are looked at.
pub(crate) const WINDOW: usize = 10;
/// How many refusals among them start a rest.
pub(crate) const REFUSALS: usize = 2;
/// How many queued frames a rest lasts.
pub(crate) const REST: u32 = 10;

/// The rest of one output's cursor plane.
#[derive(Debug, Default)]
pub(crate) struct CursorRest {
    /// The refusals of the last queued frames, oldest first (`None`: no refusal); at most
    /// [`WINDOW`].
    recent: VecDeque<Option<NotTakenAt>>,
    /// While resting: the point of the refusal that started it, and the frames left.
    resting: Option<(NotTakenAt, u32)>,
}

impl CursorRest {
    /// The point of the last refusal while the output rests from the cursor plane, `None`
    /// while it may offer the cursor (the plane policy's `OutputFacts::cursor_rest`).
    pub(crate) fn resting(&self) -> Option<NotTakenAt> {
        self.resting.map(|(at, _)| at)
    }

    /// A frame was queued, and its cursor showed as `cursor` says.
    pub(crate) fn queued(&mut self, cursor: CursorOutcome) {
        if let Some((at, left)) = self.resting {
            self.resting = (left > 1).then_some((at, left - 1));
            return;
        }
        let refused = match cursor {
            CursorOutcome::NotTaken(at) => Some(at),
            CursorOutcome::NotOffered
            | CursorOutcome::Composited
            | CursorOutcome::OnPlane
            | CursorOutcome::OnOverlay => None,
        };
        if self.recent.len() == WINDOW {
            self.recent.pop_front();
        }
        self.recent.push_back(refused);
        if let Some(at) = refused
            && self.recent.iter().flatten().count() >= REFUSALS
        {
            self.resting = Some((at, REST));
            self.recent.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAKEN: CursorOutcome = CursorOutcome::OnPlane;
    const REFUSED: CursorOutcome = CursorOutcome::NotTaken(NotTakenAt::Unknown);

    /// Feeds `frames` and returns the rest after each.
    fn run(rest: &mut CursorRest, frames: &[CursorOutcome]) -> Vec<Option<NotTakenAt>> {
        frames
            .iter()
            .map(|&f| {
                rest.queued(f);
                rest.resting()
            })
            .collect()
    }

    /// m5a-tables 2.1 row 7 as CP-M5a-P chose it: two refusals within ten queued frames rest
    /// the plane for the ten frames after; one refusal alone, or two that far apart, do not.
    #[test]
    fn two_refusals_within_ten_frames_rest_the_plane_for_ten_frames() {
        let mut rest = CursorRest::default();
        assert_eq!(rest.resting(), None, "a new output offers the cursor");

        let mut frames = vec![REFUSED];
        frames.extend([TAKEN; 9]);
        assert!(
            run(&mut rest, &frames).iter().all(Option::is_none),
            "one refusal"
        );
        // The first refusal is out of the window now: another one alone does not rest.
        assert_eq!(run(&mut rest, &[REFUSED]), [None], "ten frames apart");

        // A second refusal within ten frames of it does.
        let after = run(
            &mut rest,
            &[TAKEN, TAKEN, CursorOutcome::NotTaken(NotTakenAt::Test)],
        );
        assert_eq!(
            after,
            [None, None, Some(NotTakenAt::Test)],
            "the last point"
        );

        // Ten frames of rest, which offer nothing; then the plane is offered again, with an
        // empty window: one refusal right after does not rest it again.
        let resting = run(&mut rest, &[CursorOutcome::NotOffered; 10]);
        assert_eq!(&resting[..9], &[Some(NotTakenAt::Test); 9]);
        assert_eq!(resting[9], None, "after ten frames");
        assert_eq!(run(&mut rest, &[REFUSED]), [None]);
        assert_eq!(run(&mut rest, &[REFUSED]), [Some(NotTakenAt::Unknown)]);
    }

    /// Taken and refused by turns (P1's costly case) rests at the second refusal; frames that
    /// offer nothing, a composited frame after a device rebuild and a cursor on an overlay
    /// are frames without a refusal.
    #[test]
    fn only_a_refusal_counts_towards_the_rest() {
        let mut rest = CursorRest::default();
        assert_eq!(
            run(&mut rest, &[REFUSED, TAKEN, REFUSED]),
            [None, None, Some(NotTakenAt::Unknown)]
        );

        let mut rest = CursorRest::default();
        let others = [
            CursorOutcome::NotOffered,
            CursorOutcome::Composited,
            CursorOutcome::OnOverlay,
            TAKEN,
        ];
        for other in others {
            assert_eq!(run(&mut rest, &[other; 20]), [None; 20], "{other:?}");
        }
        assert_eq!(run(&mut rest, &[REFUSED]), [None]);
    }

    /// A refusal while resting (a caller that offered the plane anyway) neither lengthens
    /// nor restarts the rest.
    #[test]
    fn a_rest_lasts_ten_frames_whatever_they_show() {
        let mut rest = CursorRest::default();
        run(&mut rest, &[REFUSED, REFUSED]);
        let resting = run(&mut rest, &[REFUSED; 10]);
        assert!(resting[..9].iter().all(Option::is_some));
        assert_eq!(resting[9], None);
    }
}
