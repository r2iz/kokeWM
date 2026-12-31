// SPDX-License-Identifier: GPL-3.0-or-later
//! The window under the pointer as the policy hears of it (judgment-log 147): the input
//! path's observations of that window go through `input::hover`'s edges, and each edge is
//! told to the policy as `Event::PointerHover` (`app::policy::bridge`).
//!
//! - A motion (`pointer::motion`) and the pointer's leaving every output (`pointer::left`)
//!   are motions; a look under a still pointer (`State::refresh_pointer`, `State::repoint`),
//!   a policy warp and the end of a hold are looks.
//! - The pointer is held while a button is down or a tablet's tool touches something, while a
//!   move or resize goes on, and while a popup's grab holds; nothing is told then. The
//!   release of the last button and a reset settle the hold explicitly; the end of a move or
//!   of a popup's grab looks through `refresh_pointer`.
//! - A policy batch makes one look, at its end (`State::one_hover_look`).
//! - Each welcome of a policy host and each hand-back tell the window again
//!   (`State::retell_hover`), at the end of the hold if the pointer is held; one asked inside
//!   a policy batch is told at the batch's end (HOVER#7 of chapter 151).
//! - With no output left the pointer is on no window, as outside the outputs (HOVER#5).
//! - A change of the window focus arms the next motion (`State::hover_focus_changed`).

use super::State;
use super::pointer::window_of;
use crate::app::policy::bridge::Change;
use crate::input::hover::{HoverEdge, HoverNotice};
use crate::wm::WindowId;

/// What the policy was told of the window under the pointer, and the policy batches under
/// way, whose looks tell nothing.
#[derive(Default)]
pub(super) struct Hover {
    edge: HoverEdge<WindowId>,
    batch: u32,
    /// A retell was asked inside the batches under way: told at their end.
    retell_after_batch: bool,
    /// A motion was seen inside a batch (no known path makes one), and its WARN written.
    warned_motion_in_batch: bool,
}

impl State {
    /// The pointer moved, and `under` is the window under it now (`None`: none, or it left
    /// every output).
    pub(super) fn hover_moved(&mut self, under: Option<WindowId>) {
        if self.input.hover.batch > 0 && !self.input.hover.warned_motion_in_batch {
            // No device moves the pointer inside a batch; told as outside one (no assert in
            // the session's code: HOVER#7 of chapter 151).
            self.input.hover.warned_motion_in_batch = true;
            tracing::warn!("a motion of the pointer was observed inside a policy batch");
        }
        let held = self.hover_held();
        let focus = self.windows.focus();
        let notice = self.input.hover.edge.moved(under, focus, held);
        self.tell_hover(notice);
    }

    /// The scene changed or a policy warped the pointer, and `under` is the window under it now. Nothing while a
    /// policy batch goes on ([`Self::one_hover_look`]).
    pub(super) fn hover_looked(&mut self, under: Option<WindowId>) {
        if self.input.hover.batch > 0 {
            return;
        }
        let under = self.on_outputs(under);
        let held = self.hover_held();
        let notice = self.input.hover.edge.looked(under, held);
        self.tell_hover(notice);
    }

    /// Looks at the window under the pointer: a hold may have ended.
    pub(super) fn hover_settle(&mut self) {
        let under = self.hovered_now();
        self.hover_looked(under);
    }

    /// The window focus changed: the next motion within the window under the pointer is
    /// told if that window does not have the focus.
    pub(crate) fn hover_focus_changed(&mut self) {
        self.input.hover.edge.focus_changed();
    }

    /// Tells the policy of the window under the pointer again, the same one or none
    /// included (a policy host was welcomed, or the user gave the policy back), at the end of
    /// the hold if the pointer is held, and at the end of the policy batches under way if any
    /// ([`Self::one_hover_look`]).
    pub(crate) fn retell_hover(&mut self) {
        if self.input.hover.batch > 0 {
            self.input.hover.retell_after_batch = true;
            return;
        }
        let under = self.hovered_now();
        let held = self.hover_held();
        let notice = self.input.hover.edge.retell(under, held);
        self.tell_hover(notice);
    }

    /// Runs `f`, a policy batch, whose looks at the window under the pointer tell the policy
    /// nothing: the caller's look after `f` is the one told. A retell asked in `f` is told
    /// as `f` ends, outside every batch.
    pub(crate) fn one_hover_look<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.input.hover.batch += 1;
        let r = f(self);
        self.input.hover.batch -= 1;
        if self.input.hover.batch == 0 && std::mem::take(&mut self.input.hover.retell_after_batch) {
            self.retell_hover();
        }
        r
    }

    /// Whether the pointer is held: a button is down, a move or resize goes on, or a popup's
    /// grab holds.
    pub(super) fn hover_held(&self) -> bool {
        !self.input.buttons.is_empty()
            || self.input.tablets.touches()
            || self.input.touches.hold_pointer()
            || self.interactive.is_active()
            || self.popup_grab_focus().is_some()
    }

    /// The window under the pointer now (`None` while the pointer is outside the outputs, or
    /// where a finger left it).
    fn hovered_now(&self) -> Option<WindowId> {
        if !self.input.pointer_inside || self.input.touches.pointer_rests() {
            return None;
        }
        self.on_outputs(self.hit(self.pointer_location()).and_then(window_of))
    }

    /// `under`, the window a look found under the pointer, unless no output is left: then the
    /// pointer is on no window, as outside the outputs (the windows stay where they were).
    fn on_outputs(&self, under: Option<WindowId>) -> Option<WindowId> {
        under.filter(|_| self.outputs.first().is_some())
    }

    fn tell_hover(&mut self, notice: Option<HoverNotice<WindowId>>) {
        if let Some(HoverNotice { window, cause }) = notice {
            self.tell_policy(Change::Hover(window, cause));
        }
    }
}
