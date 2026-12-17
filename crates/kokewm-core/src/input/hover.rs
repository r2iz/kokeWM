// SPDX-License-Identifier: GPL-3.0-or-later
//! The window under the pointer as the policy hears of it (judgment-log 147): which
//! observations of that window are told, and why. Pure: the app hands over each observation
//! (the window under the pointer after device motion, a scene change or a policy warp),
//! whether the pointer is held then (a button down, a move or resize, a popup grab), and for
//! a motion the window that has the focus; it tells the policy what [`HoverEdge`] returns.
//!
//! - A motion onto another window than the last one told (or off every window) is told as
//!   [`HoverCause::Motion`].
//! - A look that finds another window after a scene change or policy warp is
//!   told as [`HoverCause::Scene`], and so is the first observation after a hold that finds
//!   another window, and each retell (a welcome, a hand-back), even of the same window.
//! - After a change of the focus or a [`HoverCause::Scene`] notice, the first motion within
//!   the window told, if that window does not have the focus, is told as
//!   [`HoverCause::MotionUnfocused`] (Sway's `focus_follows_mouse always`); any motion ends
//!   that.
//! - Nothing is told while the pointer is held.

/// Why the policy is told of the window under the pointer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum HoverCause {
    /// The pointer moved onto another window than the last one told, or off every window.
    Motion,
    /// Another window is under the pointer without a motion onto it (the scene changed under
    /// a still pointer, a warp moved it, or a hold ended over it), or it is told again.
    Scene,
    /// The pointer moved within the window last told, which does not have the focus, for the
    /// first time since the focus changed or a [`HoverCause::Scene`] notice.
    MotionUnfocused,
}

/// What the policy is told: the window under the pointer (`None`: no window) and why.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct HoverNotice<W> {
    pub(crate) window: Option<W>,
    pub(crate) cause: HoverCause,
}

/// The edges of the window under the pointer that the policy is told of (see the module
/// documentation), of windows identified by `W`.
#[derive(Clone, Debug)]
pub(crate) struct HoverEdge<W> {
    /// The window last told (`None` at the start: no window).
    told: Option<W>,
    /// The next motion within the window told tells it if it does not have the focus.
    armed: bool,
    /// A hold was seen since the last observation without one.
    held: bool,
    /// A retell waits for the hold to end.
    retell: bool,
}

impl<W> Default for HoverEdge<W> {
    /// No window told yet.
    fn default() -> Self {
        Self {
            told: None,
            armed: false,
            held: false,
            retell: false,
        }
    }
}

impl<W: Copy + PartialEq> HoverEdge<W> {
    /// The pointer moved, and `under` is under it now (`None`: no window, or it left every
    /// output); `focus` has the focus. While `held`, nothing is told. The first motion after
    /// a hold, or with a retell waiting, is told as a scene change if the window is another
    /// (or the retell forces it); otherwise a motion onto another window is told, and a
    /// motion within an unfocused window once after a change of the focus or a scene notice.
    pub(crate) fn moved(
        &mut self,
        under: Option<W>,
        focus: Option<W>,
        held: bool,
    ) -> Option<HoverNotice<W>> {
        if held {
            self.held = true;
            return None;
        }
        if (self.held || self.retell)
            && let Some(notice) = self.look(under)
        {
            return Some(notice);
        }
        if under != self.told {
            self.told = under;
            self.armed = false;
            return Some(HoverNotice {
                window: under,
                cause: HoverCause::Motion,
            });
        }
        let armed = std::mem::take(&mut self.armed);
        (armed && under.is_some() && under != focus).then_some(HoverNotice {
            window: under,
            cause: HoverCause::MotionUnfocused,
        })
    }

    /// The pointer did not move, and `under` is under it now (the scene may have changed
    /// under it, or a hold ended). While `held`, nothing is told; otherwise another window
    /// than the last one told (or a waiting retell) is told as a scene change.
    pub(crate) fn looked(&mut self, under: Option<W>, held: bool) -> Option<HoverNotice<W>> {
        if held {
            self.held = true;
            return None;
        }
        self.look(under)
    }

    /// The focus changed: the next motion within the window told tells it if it does not
    /// have the focus.
    pub(crate) fn focus_changed(&mut self) {
        self.armed = true;
    }

    /// The policy is to be told of `under` again, the same window or none included (a new
    /// session was welcomed, or the user gave the policy back): told as a scene change now,
    /// or at the end of the hold if `held`.
    pub(crate) fn retell(&mut self, under: Option<W>, held: bool) -> Option<HoverNotice<W>> {
        self.retell = true;
        if held {
            self.held = true;
            return None;
        }
        self.look(under)
    }

    /// An observation without a hold: another window than the last one told, or a waiting
    /// retell, is told as a scene change, which arms the next motion.
    fn look(&mut self, under: Option<W>) -> Option<HoverNotice<W>> {
        self.held = false;
        let forced = std::mem::take(&mut self.retell);
        if under == self.told && !forced {
            return None;
        }
        self.told = under;
        self.armed = true;
        Some(HoverNotice {
            window: under,
            cause: HoverCause::Scene,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Option<u32> = Some(1);
    const TWO: Option<u32> = Some(2);

    fn told(window: Option<u32>, cause: HoverCause) -> Option<HoverNotice<u32>> {
        Some(HoverNotice { window, cause })
    }

    fn motion(window: Option<u32>) -> Option<HoverNotice<u32>> {
        told(window, HoverCause::Motion)
    }

    fn scene(window: Option<u32>) -> Option<HoverNotice<u32>> {
        told(window, HoverCause::Scene)
    }

    fn unfocused(window: Option<u32>) -> Option<HoverNotice<u32>> {
        told(window, HoverCause::MotionUnfocused)
    }

    #[test]
    fn motion_onto_another_window_or_none_is_told_and_motion_within_one_is_not() {
        let mut edge = HoverEdge::default();
        assert_eq!(edge.moved(None, TWO, false), None, "none at the start");
        assert_eq!(edge.moved(ONE, TWO, false), motion(ONE));
        assert_eq!(edge.moved(ONE, TWO, false), None);
        assert_eq!(edge.moved(TWO, TWO, false), motion(TWO));
        assert_eq!(edge.moved(None, TWO, false), motion(None));
        assert_eq!(edge.moved(None, TWO, false), None);
    }

    #[test]
    fn a_scene_change_is_told_and_an_unchanged_scene_is_not() {
        let mut edge = HoverEdge::default();
        assert_eq!(edge.looked(None, false), None, "none at the start");
        assert_eq!(edge.looked(ONE, false), scene(ONE));
        assert_eq!(edge.looked(ONE, false), None);
        assert_eq!(edge.looked(TWO, false), scene(TWO));
        assert_eq!(edge.looked(None, false), scene(None));
        assert_eq!(edge.looked(None, false), None);
    }

    /// The first observation after a hold is a scene change when the window is another; the
    /// next motion within it tells nothing while it has the focus, and tells it once when it
    /// does not. A hold that ends over the same window falls through to the motion rules.
    #[test]
    fn nothing_is_told_while_held_and_a_hold_ends_as_a_scene_change_if_any() {
        let mut edge = HoverEdge::default();
        assert_eq!(edge.moved(ONE, ONE, false), motion(ONE));
        assert_eq!(edge.moved(TWO, ONE, true), None);
        assert_eq!(edge.looked(None, true), None);
        assert_eq!(edge.moved(TWO, ONE, true), None);
        assert_eq!(edge.moved(TWO, TWO, false), scene(TWO));
        assert_eq!(edge.moved(TWO, TWO, false), None, "the focus is there");

        assert_eq!(edge.moved(ONE, TWO, true), None);
        assert_eq!(
            edge.looked(ONE, false),
            scene(ONE),
            "a look ends a hold too"
        );
        assert_eq!(edge.moved(ONE, TWO, false), unfocused(ONE));

        assert_eq!(edge.moved(ONE, TWO, true), None);
        assert_eq!(
            edge.moved(ONE, TWO, false),
            None,
            "the same window, disarmed"
        );
        assert_eq!(edge.looked(ONE, true), None);
        assert_eq!(edge.looked(ONE, false), None, "the same window");
    }

    #[test]
    fn a_scene_told_by_the_first_motion_after_a_hold_leaves_one_motion_unfocused_armed() {
        let mut edge = HoverEdge::default();
        assert_eq!(edge.moved(ONE, ONE, false), motion(ONE));
        assert_eq!(edge.moved(TWO, ONE, true), None);
        assert_eq!(edge.moved(TWO, ONE, false), scene(TWO));
        assert_eq!(edge.moved(TWO, ONE, false), unfocused(TWO));
        assert_eq!(edge.moved(TWO, ONE, false), None);
    }

    /// Not over the focused window, not over none; any motion disarms.
    #[test]
    fn a_focus_change_arms_one_motion_unfocused() {
        let mut edge = HoverEdge::default();
        assert_eq!(edge.moved(ONE, TWO, false), motion(ONE));
        assert_eq!(edge.moved(ONE, TWO, false), None, "not armed");
        edge.focus_changed();
        assert_eq!(edge.moved(ONE, ONE, false), None, "the focus is there");
        assert_eq!(edge.moved(ONE, TWO, false), None, "that motion disarmed");
        edge.focus_changed();
        assert_eq!(edge.moved(ONE, TWO, false), unfocused(ONE));
        assert_eq!(edge.moved(ONE, TWO, false), None);

        assert_eq!(edge.moved(None, TWO, false), motion(None));
        edge.focus_changed();
        assert_eq!(edge.moved(None, TWO, false), None, "no window");
        assert_eq!(edge.moved(ONE, TWO, false), motion(ONE), "another window");
        assert_eq!(edge.moved(ONE, TWO, false), None, "that motion disarmed");

        edge.focus_changed();
        assert_eq!(edge.moved(TWO, ONE, false), motion(TWO), "another window");
        assert_eq!(edge.moved(TWO, ONE, false), None, "that motion disarmed");
    }

    #[test]
    fn a_scene_notice_arms_one_motion_unfocused() {
        let mut edge = HoverEdge::default();
        assert_eq!(edge.looked(ONE, false), scene(ONE));
        assert_eq!(edge.moved(ONE, TWO, false), unfocused(ONE));
        assert_eq!(edge.moved(ONE, TWO, false), None);

        assert_eq!(edge.looked(TWO, false), scene(TWO));
        assert_eq!(edge.moved(TWO, TWO, false), None, "the focus is there");
        assert_eq!(edge.moved(TWO, ONE, false), None, "that motion disarmed");
    }

    #[test]
    fn a_retell_is_a_scene_notice_even_unchanged_or_none_and_waits_for_a_hold_to_end() {
        let mut edge = HoverEdge::default();
        assert_eq!(edge.retell(None, false), scene(None), "none, unchanged");
        assert_eq!(edge.moved(ONE, TWO, false), motion(ONE));
        assert_eq!(edge.retell(ONE, false), scene(ONE), "unchanged");
        assert_eq!(
            edge.moved(ONE, TWO, false),
            unfocused(ONE),
            "the retell armed"
        );

        assert_eq!(edge.retell(ONE, true), None);
        assert_eq!(edge.moved(ONE, TWO, true), None);
        assert_eq!(edge.looked(ONE, false), scene(ONE), "at the hold's end");
        assert_eq!(edge.looked(ONE, false), None, "told once");

        assert_eq!(edge.retell(ONE, true), None);
        assert_eq!(edge.moved(ONE, ONE, false), scene(ONE), "at the hold's end");
        assert_eq!(edge.moved(ONE, ONE, false), None, "told once");

        // HOVER#9: a motion off every window at the hold's end tells the retell as none.
        assert_eq!(edge.retell(ONE, true), None);
        assert_eq!(
            edge.moved(None, TWO, false),
            scene(None),
            "off every window, at the hold's end"
        );
    }
}
