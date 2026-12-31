// SPDX-License-Identifier: GPL-3.0-or-later
//! A move whose pointer a client's drag holds, not kokeWM's grab: the window attached to the
//! drag goes with it (`app::toplevel_drag`), as a move of the user's: out of a maximize, a
//! snap or a fullscreen, across the outputs, into a snap zone at the drop, and told to the
//! policy.
//!
//! It differs from one in three ways: the pointer goes on to the surfaces under the window
//! (the drag's targets), a window at its own size goes where the client says the pointer
//! holds it, and the window never wobbles (it may map under the pointer in the middle of the
//! move, and its client may take it away and give it back at any time).

use koke_geom::{GlobalLogical, Point, Rect};
use smithay::utils::{Logical, Point as SmithayPoint};

use super::{Dragging, HeldBy, Interaction, InteractiveState, Stage};
use crate::app::State;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// How the drag that carried a window ended.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(in crate::app) enum CarryEnd {
    /// The user let the window go: as a move's drop, also where a client takes the drag.
    Dropped,
    /// The drag was cancelled.
    Cancelled,
}

impl InteractiveState {
    /// The window a client's drag carries.
    pub(in crate::app) fn carried(&self) -> Option<WindowId> {
        self.drag
            .filter(|d| d.held_by == HeldBy::Drag)
            .map(|d| d.window)
    }

    /// Whether kokeWM's grab has the pointer for a move or resize: no surface is under the
    /// pointer then.
    pub(in crate::app) fn grabs_pointer(&self) -> bool {
        self.is_active() && self.carried().is_none()
    }

    /// The drag that carries a window, if one does, ended at input time `time_us`. Inside the
    /// pointer: the move ends in [`State::finish_interactive`].
    pub(in crate::app) fn let_carried_go(&mut self, end: CarryEnd, time_us: u64) {
        if self.carried().is_none() {
            return;
        }
        self.released = true;
        self.released_at = Some(time_us);
        match end {
            CarryEnd::Dropped => {}
            CarryEnd::Cancelled => self.forget_snap(),
        }
    }

    /// Whether a move or resize ended inside a pointer call and nothing finished it yet.
    pub(in crate::app) fn awaits_finish(&self) -> bool {
        self.released
    }
}

impl State {
    /// Whether a drag may carry window `id`: it is shown, no agent has it, and it
    /// [may go](Self::may_go_along) where the pointer is.
    pub(in crate::app) fn may_carry(&self, id: WindowId) -> bool {
        self.windows.shown_at(id).is_some()
            && !self.agent_blocked(id)
            && self.may_go_along(id, self.pointer_desk())
    }

    /// The drag in progress carries window `id` from now on, which [may be](Self::may_carry)
    /// and the pointer holds `offset` into its window geometry.
    pub(in crate::app) fn carry(&mut self, id: WindowId, offset: SmithayPoint<i32, Logical>) {
        if !self.start_interactive(id, Interaction::Move, HeldBy::Drag) {
            return;
        }
        let Some(dragging) = self.interactive.drag else {
            // The policy, told of the move, ended it.
            return;
        };
        // A turned window stays where it is under the pointer: the client's offset is one
        // into the window as it knows it, not as it shows.
        if self.fx.window_turn(id) == Default::default()
            && let Some(rect) = self.held_at(id, offset, dragging.pointer)
        {
            self.hold_at(dragging, rect);
        }
    }

    /// The move `dragging`, which started, goes on with its window at `rect` under the pointer,
    /// unless that is to take its own size first.
    pub(super) fn hold_at(&mut self, dragging: Dragging, rect: Rect<f64, GlobalLogical>) {
        let id = dragging.window;
        let desk = self.pointer_desk();
        let place = WmOp::PlaceOn(id, rect, desk);
        if dragging.stage == Stage::Following && self.windows.apply(place).is_ok() {
            self.held_places_go_to(id, rect.origin(), desk);
            self.interactive.drag = Some(Dragging {
                drag: dragging.drag.rebased(rect, dragging.pointer),
                ..dragging
            });
            self.reconstrain_popups(id);
            self.show_on_outputs(id);
            self.redraw_scene();
        }
    }

    /// The pointer went to where it is now at input time `time_us`, and the window the drag
    /// carries goes with it, unless this very motion ended the drag. Outside the pointer.
    pub(in crate::app) fn carried_to_pointer(&mut self, time_us: u64) {
        if let Some(id) = self.interactive.carried()
            && !self.interactive.awaits_finish()
        {
            self.drag_to(id, self.pointer_location(), time_us);
        }
    }

    /// The frame of window `id` at the size it has, with the pointer at `at` holding it
    /// `offset` into its window geometry, or the nearest point of the frame: a client's
    /// offset may be any number, and a window away from the pointer could not be dropped
    /// where the user sees it.
    pub(in crate::app) fn held_at(
        &self,
        id: WindowId,
        offset: SmithayPoint<i32, Logical>,
        at: Point<f64, GlobalLogical>,
    ) -> Option<Rect<f64, GlobalLogical>> {
        let window = self.windows.get(id)?.window();
        let size = self.frame_size(window);
        let insets = self.shown_insets(window);
        let across = (insets.left + f64::from(offset.x)).clamp(0.0, size.w());
        let down = (insets.top + f64::from(offset.y)).clamp(0.0, size.h());
        Rect::new(Point::new(at.x() - across, at.y() - down), size).ok()
    }
}
