// SPDX-License-Identifier: GPL-3.0-or-later
use koke_geom::{OutputPhysical, Rect};

use super::Repair;

/// Proof that a frame was begun, identifying that frame.
///
/// Only the ticket of the most recently begun frame can be committed; dropping it
/// without [`commit_drawn`](SceneHistory::commit_drawn) leaves the scene buffer's
/// contents unknown.
#[derive(Debug)]
#[must_use = "pass the ticket to `SceneHistory::commit_drawn` once the frame is drawn"]
pub struct FrameTicket {
    epoch: u64,
    serial: u64,
}

/// Whether the scene buffer holds the previously committed frame when a frame begins.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SceneContents {
    /// The buffer holds the frame of the last committed ticket.
    Known,
    /// The buffer's contents are unknown: the frame must redraw the whole scene.
    Unknown,
}

/// Damage history of one output's persistent scene buffer.
///
/// Beginning a frame marks the scene buffer's contents as unknown until that
/// frame's ticket is committed with [`commit_drawn`](Self::commit_drawn). So a
/// frame repairs only its element damage when the frame begun just before it was
/// committed, and is full otherwise: after creation, after
/// [`invalidate`](Self::invalidate), and after a frame whose ticket was dropped.
///
/// `element_damage` passed to [`begin_frame`](Self::begin_frame) must cover
/// everything that changed since the previous `begin_frame`. Output size or
/// transform changes must be reported with `invalidate`.
///
/// Begin a frame only when the renderer actually starts one (in `Renderer::render`).
/// When the damage tracker skips an output because nothing changed, no frame
/// begins and the history keeps its state.
///
/// The type is deliberately not `Clone`: two copies would issue tickets that the
/// other copy accepts.
#[derive(Debug)]
pub struct SceneHistory {
    epoch: u64,
    /// Serial of the most recently begun frame.
    serial: u64,
    /// Whether the most recently begun frame was committed, so the buffer holds a known frame.
    committed: bool,
}

impl SceneHistory {
    /// A history whose first frame is full.
    pub fn new() -> Self {
        Self {
            epoch: 0,
            serial: 0,
            committed: false,
        }
    }

    /// Marks the scene buffer's contents as unknown: the next frame is full, and
    /// frames begun before this call are no longer committed.
    pub fn invalidate(&mut self) {
        self.epoch = self
            .epoch
            .checked_add(1)
            .expect("scene history epoch exhausted");
        self.committed = false;
    }

    /// Whether the scene buffer holds the frame of the last committed ticket.
    pub fn contents(&self) -> SceneContents {
        if self.committed {
            SceneContents::Known
        } else {
            SceneContents::Unknown
        }
    }

    /// Starts a frame and reports whether the scene buffer's contents are known.
    ///
    /// For renderers that are not given the element damage (Smithay's
    /// `Renderer::render`): with [`SceneContents::Unknown`] the frame must redraw the
    /// whole scene. The ticket rules are those of [`begin_frame`](Self::begin_frame).
    pub fn begin(&mut self) -> (FrameTicket, SceneContents) {
        let contents = if self.committed {
            SceneContents::Known
        } else {
            SceneContents::Unknown
        };
        self.serial = self
            .serial
            .checked_add(1)
            .expect("scene history serial exhausted");
        self.committed = false;
        let ticket = FrameTicket {
            epoch: self.epoch,
            serial: self.serial,
        };
        (ticket, contents)
    }

    /// Starts a frame and returns the region of the scene buffer to redraw.
    ///
    /// The scene buffer counts as unknown until the returned ticket is committed,
    /// and tickets of earlier frames can no longer be committed.
    pub fn begin_frame(
        &mut self,
        element_damage: &[Rect<i32, OutputPhysical>],
        full: Rect<i32, OutputPhysical>,
    ) -> (FrameTicket, Repair) {
        let (ticket, contents) = self.begin();
        let repair = match contents {
            SceneContents::Known => Repair::clipped(element_damage.iter().copied(), full),
            SceneContents::Unknown => Repair::Full(full),
        };
        (ticket, repair)
    }

    /// Records that the ticket's frame was drawn into the scene buffer.
    ///
    /// Call this only when the frame finished successfully. The ticket is ignored
    /// unless it belongs to the most recently begun frame ([`begin`](Self::begin) or
    /// [`begin_frame`](Self::begin_frame)) and no [`invalidate`](Self::invalidate)
    /// happened since.
    pub fn commit_drawn(&mut self, ticket: FrameTicket) {
        if ticket.epoch == self.epoch && ticket.serial == self.serial {
            self.committed = true;
        }
    }
}

impl Default for SceneHistory {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, OutputPhysical> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    fn full() -> Rect<i32, OutputPhysical> {
        rect(0, 0, 100, 50)
    }

    fn damage() -> Vec<Rect<i32, OutputPhysical>> {
        vec![rect(10, 10, 20, 20)]
    }

    fn drawn_history() -> SceneHistory {
        let mut history = SceneHistory::new();
        let (ticket, _) = history.begin_frame(&damage(), full());
        history.commit_drawn(ticket);
        history
    }

    #[test]
    fn first_frame_is_full() {
        let mut history = SceneHistory::new();
        let (_, repair) = history.begin_frame(&damage(), full());
        assert_eq!(repair, Repair::Full(full()));
    }

    #[test]
    fn frame_after_a_committed_frame_repairs_the_element_damage() {
        let mut history = drawn_history();
        let (_, repair) = history.begin_frame(&damage(), full());
        assert_eq!(repair, Repair::Partial(damage()));
    }

    #[test]
    fn frame_without_damage_after_a_committed_frame_is_empty() {
        let mut history = drawn_history();
        let (_, repair) = history.begin_frame(&[], full());
        assert_eq!(repair, Repair::Partial(Vec::new()));
    }

    #[test]
    fn element_damage_is_clipped_to_the_output() {
        let mut history = drawn_history();
        let (_, repair) = history.begin_frame(&[rect(90, 40, 110, 60)], full());
        assert_eq!(repair, Repair::Partial(vec![rect(90, 40, 100, 50)]));
    }

    #[test]
    fn dropped_ticket_makes_the_next_frame_full() {
        let mut history = drawn_history();
        let (ticket, repair) = history.begin_frame(&damage(), full());
        assert_eq!(repair, Repair::Partial(damage()));
        drop(ticket);
        let (_, repair) = history.begin_frame(&damage(), full());
        assert_eq!(repair, Repair::Full(full()));
    }

    #[test]
    fn stale_ticket_after_a_newer_begin_frame_is_ignored() {
        let mut history = SceneHistory::new();
        let (stale, _) = history.begin_frame(&damage(), full());
        let (newer, _) = history.begin_frame(&damage(), full());
        history.commit_drawn(stale);
        let (_, repair) = history.begin_frame(&damage(), full());
        assert_eq!(repair, Repair::Full(full()));
        drop(newer);
    }

    #[test]
    fn newest_ticket_is_committed_after_an_abandoned_one() {
        let mut history = drawn_history();
        let (abandoned, _) = history.begin_frame(&damage(), full());
        drop(abandoned);
        let (newest, repair) = history.begin_frame(&damage(), full());
        assert_eq!(repair, Repair::Full(full()));
        history.commit_drawn(newest);
        let (_, repair) = history.begin_frame(&damage(), full());
        assert_eq!(repair, Repair::Partial(damage()));
    }

    #[test]
    fn begin_reports_unknown_after_invalidate_and_dropped_ticket() {
        let mut history = SceneHistory::new();
        let (ticket, contents) = history.begin();
        assert_eq!(contents, SceneContents::Unknown, "first frame");
        history.commit_drawn(ticket);

        let (ticket, contents) = history.begin();
        assert_eq!(contents, SceneContents::Known, "after a committed frame");
        drop(ticket);
        let (ticket, contents) = history.begin();
        assert_eq!(contents, SceneContents::Unknown, "after a dropped ticket");
        history.commit_drawn(ticket);

        history.invalidate();
        let (ticket, contents) = history.begin();
        assert_eq!(contents, SceneContents::Unknown, "after invalidate");
        history.commit_drawn(ticket);
        assert_eq!(history.begin().1, SceneContents::Known);
    }

    #[test]
    fn begin_and_begin_frame_share_tickets() {
        let mut history = SceneHistory::new();
        let (ticket, _) = history.begin();
        history.commit_drawn(ticket);
        let (_, repair) = history.begin_frame(&damage(), full());
        assert_eq!(
            repair,
            Repair::Partial(damage()),
            "begin_frame after a committed begin"
        );

        let (stale, _) = history.begin_frame(&damage(), full());
        let (newer, _) = history.begin();
        history.commit_drawn(stale);
        assert_eq!(history.begin().1, SceneContents::Unknown);
        drop(newer);
    }

    #[test]
    fn invalidate_makes_the_next_frame_full() {
        let mut history = drawn_history();
        history.invalidate();
        let (_, repair) = history.begin_frame(&damage(), full());
        assert_eq!(repair, Repair::Full(full()));
    }

    #[test]
    fn commit_of_a_ticket_from_before_invalidate_is_ignored() {
        let mut history = drawn_history();
        let (ticket, _) = history.begin_frame(&damage(), full());
        history.invalidate();
        history.commit_drawn(ticket);
        let (_, repair) = history.begin_frame(&damage(), full());
        assert_eq!(repair, Repair::Full(full()));
    }

    #[test]
    fn commit_after_invalidate_in_the_same_epoch_is_kept() {
        let mut history = drawn_history();
        history.invalidate();
        let (ticket, repair) = history.begin_frame(&damage(), full());
        assert_eq!(repair, Repair::Full(full()));
        history.commit_drawn(ticket);
        let (_, repair) = history.begin_frame(&damage(), full());
        assert_eq!(repair, Repair::Partial(damage()));
    }
}
