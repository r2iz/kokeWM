// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows each output's frames drew, from the scene its present attempt built to the
//! frame on its screen, so that a window's change asks the outputs that show it or will show
//! it (judgment-log 146.5).
//!
//! An attempt builds a scene ([`DrawnRoots::built`]); the redraw that follows queues a frame
//! that holds what the scene drew until the frame shows, and then it is what the screen shows
//! ([`DrawnRoots::shown`]). An output's screen is not known (any window may be on it) until a
//! frame whose scene was recorded shows, and again after a frame that never showed, after
//! its frames were dropped, and after a frame told shown without a record. A redraw that
//! changed nothing leaves what the screen and the queued frames hold as it was. Windows
//! only: layer and lock surfaces are drawn on their own output alone, and the rest of a
//! scene (the cursor, a drag's icon, the input method's popups) asks every output.

#[cfg(all(test, feature = "testkit"))]
mod wiring_tests;

use std::collections::{BTreeMap, BTreeSet};

use super::presentation::Redraw;
use crate::input::OutputId;
use crate::output::FrameId;
use crate::wm::WindowId;

/// What a frame of an output drew of the windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DrawnWindows {
    /// These windows and no other (the lock's scene: none).
    Only(BTreeSet<WindowId>),
    /// Any window may be in it: a mode, the cube or a declared mode drew windows away from
    /// where they rest, or what the frame drew is not known.
    Any,
}

/// The windows each output's frames drew: an entry per output whose attempt built a scene
/// (an output without one is not known).
#[derive(Debug, Default)]
pub(crate) struct DrawnRoots {
    outputs: BTreeMap<OutputId, OutputRoots>,
}

/// What one output's scene, queued frames and screen drew.
#[derive(Debug)]
struct OutputRoots {
    /// The scene its latest attempt built, until its redraw takes it.
    built: Option<DrawnWindows>,
    /// What its screen shows.
    screen: DrawnWindows,
    /// The newest of its frames that showed.
    last_shown: Option<FrameId>,
    /// The frames it queued that did not show or go yet.
    pending: BTreeMap<FrameId, DrawnWindows>,
}

impl DrawnRoots {
    /// Output `id`'s present attempt built a scene that draws `drawn` (the only word that
    /// makes an output's entry).
    pub(crate) fn built(&mut self, id: OutputId, drawn: DrawnWindows) {
        self.outputs
            .entry(id)
            .or_insert_with(|| OutputRoots {
                built: None,
                screen: DrawnWindows::Any,
                last_shown: None,
                pending: BTreeMap::new(),
            })
            .built = Some(drawn);
    }

    /// Output `id` redrew as `redraw` after its attempt: a queued frame holds what the scene
    /// drew (any window without a scene built since the last redraw) until it shows; a redraw
    /// that changed nothing drops the scene and leaves the rest as it was.
    pub(crate) fn redrawn(&mut self, id: OutputId, redraw: Redraw) {
        let Some(output) = self.outputs.get_mut(&id) else {
            return;
        };
        let built = output.built.take();
        if let Redraw::Submitted(frame) = redraw {
            output
                .pending
                .insert(frame, built.unwrap_or(DrawnWindows::Any));
        }
    }

    /// Frame `frame` of output `id` showed (`older_gone`: its older frames never will): what
    /// it drew is what the screen shows, unless a newer frame showed already.
    pub(crate) fn shown(&mut self, id: OutputId, frame: FrameId, older_gone: bool) {
        let Some(output) = self.outputs.get_mut(&id) else {
            return;
        };
        let newer = output.last_shown.is_none_or(|last| frame > last);
        let drawn = output.pending.remove(&frame);
        if older_gone {
            output.pending.retain(|&queued, _| queued > frame);
        }
        if newer {
            output.last_shown = Some(frame);
            output.screen = drawn.unwrap_or(DrawnWindows::Any);
        }
    }

    /// Frame `frame` of output `id` never showed (`older_too`: nor did its older ones): its
    /// screen is not known, unless a newer frame showed.
    pub(crate) fn discarded(&mut self, id: OutputId, frame: FrameId, older_too: bool) {
        let Some(output) = self.outputs.get_mut(&id) else {
            return;
        };
        if older_too {
            output.pending.retain(|&queued, _| queued > frame);
        } else {
            output.pending.remove(&frame);
        }
        if output.last_shown.is_none_or(|last| last < frame) {
            output.screen = DrawnWindows::Any;
        }
    }

    /// Output `id` dropped every frame it queued: its screen is not known.
    pub(crate) fn dropped(&mut self, id: OutputId) {
        if let Some(output) = self.outputs.get_mut(&id) {
            output.pending.clear();
            output.screen = DrawnWindows::Any;
        }
    }

    /// Output `id` went.
    pub(crate) fn gone(&mut self, id: OutputId) {
        self.outputs.remove(&id);
    }

    /// Whether output `id`'s screen or one of its queued frames is known to hold window `w`
    /// (a screen or frame not known, or an output without an entry, is not).
    pub(crate) fn drew(&self, id: OutputId, w: WindowId) -> bool {
        let holds = |drawn: &DrawnWindows| matches!(drawn, DrawnWindows::Only(windows) if windows.contains(&w));
        self.outputs
            .get(&id)
            .is_some_and(|output| holds(&output.screen) || output.pending.values().any(holds))
    }

    /// Whether output `id`'s screen or one of its queued frames may hold window `w`: an
    /// output without an entry, or whose screen is not known, may.
    pub(crate) fn may_show(&self, id: OutputId, w: WindowId) -> bool {
        let holds = |drawn: &DrawnWindows| match drawn {
            DrawnWindows::Only(windows) => windows.contains(&w),
            DrawnWindows::Any => true,
        };
        self.outputs
            .get(&id)
            .is_none_or(|output| holds(&output.screen) || output.pending.values().any(holds))
    }

    /// Of `outputs`, those that [`Self::may_show`] window `w`.
    #[cfg(test)]
    pub(crate) fn outputs_showing(
        &self,
        w: WindowId,
        outputs: impl IntoIterator<Item = OutputId>,
    ) -> BTreeSet<OutputId> {
        outputs
            .into_iter()
            .filter(|&id| self.may_show(id, w))
            .collect()
    }

    /// The windows output `id`'s screen shows; `None` while it is not known.
    #[cfg(test)]
    pub(crate) fn screen(&self, id: OutputId) -> Option<&BTreeSet<WindowId>> {
        match &self.outputs.get(&id)?.screen {
            DrawnWindows::Only(windows) => Some(windows),
            DrawnWindows::Any => None,
        }
    }

    /// The windows output `id`'s queued frames drew; `None` if one of them may hold any.
    #[cfg(test)]
    pub(crate) fn waiting(&self, id: OutputId) -> Option<BTreeSet<WindowId>> {
        let Some(output) = self.outputs.get(&id) else {
            return Some(BTreeSet::new());
        };
        output
            .pending
            .values()
            .try_fold(BTreeSet::new(), |mut all, drawn| match drawn {
                DrawnWindows::Only(windows) => {
                    all.extend(windows.iter().copied());
                    Some(all)
                }
                DrawnWindows::Any => None,
            })
    }

    /// Whether output `id` has an entry (its attempt built a scene, and it did not go since).
    #[cfg(test)]
    pub(crate) fn knows(&self, id: OutputId) -> bool {
        self.outputs.contains_key(&id)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{DrawnRoots, DrawnWindows};
    use crate::app::presentation::Redraw;
    use crate::input::OutputId;
    use crate::output::FrameId;
    use crate::wm::WindowId;

    const OUT: OutputId = OutputId(1);

    fn windows() -> [WindowId; 3] {
        [1, 2, 3].map(|index| WindowId::from_parts(index, 0))
    }

    fn only(windows: &[WindowId]) -> DrawnWindows {
        DrawnWindows::Only(windows.iter().copied().collect())
    }

    fn set(windows: &[WindowId]) -> BTreeSet<WindowId> {
        windows.iter().copied().collect()
    }

    /// `roots` after a scene of `drawn` was built and redrawn as frame `frame`.
    fn submit(roots: &mut DrawnRoots, frame: u64, drawn: DrawnWindows) {
        roots.built(OUT, drawn);
        roots.redrawn(OUT, Redraw::Submitted(FrameId(frame)));
    }

    #[test]
    fn a_queued_frame_holds_its_scenes_windows_until_it_shows() {
        let [w1, ..] = windows();
        let mut roots = DrawnRoots::default();
        submit(&mut roots, 1, only(&[w1]));
        assert_eq!(roots.screen(OUT), None, "not known yet");
        assert_eq!(roots.waiting(OUT), Some(set(&[w1])));
        roots.shown(OUT, FrameId(1), true);
        assert_eq!(roots.screen(OUT), Some(&set(&[w1])));
        assert_eq!(roots.waiting(OUT), Some(set(&[])));
    }

    /// P4-03: an attempt that changed nothing changes nothing of the record.
    #[test]
    fn an_unchanged_attempt_keeps_what_the_screen_shows() {
        let [w1, w2, w] = windows();
        let mut roots = DrawnRoots::default();
        submit(&mut roots, 1, only(&[w1]));
        roots.shown(OUT, FrameId(1), true);
        roots.built(OUT, only(&[w2]));
        roots.redrawn(OUT, Redraw::Unchanged);
        assert_eq!(
            roots.screen(OUT),
            Some(&set(&[w1])),
            "still the shown frame's"
        );
        assert_eq!(roots.waiting(OUT), Some(set(&[])));

        let mut roots = DrawnRoots::default();
        submit(&mut roots, 1, only(&[w]));
        roots.shown(OUT, FrameId(1), true);
        submit(&mut roots, 2, only(&[]));
        roots.built(OUT, only(&[]));
        roots.redrawn(OUT, Redraw::Unchanged);
        assert_eq!(roots.screen(OUT), Some(&set(&[w])));
        assert_eq!(roots.waiting(OUT), Some(set(&[])));
        roots.discarded(OUT, FrameId(2), true);
        assert_eq!(roots.screen(OUT), None, "the erasing frame never showed");

        roots.built(OUT, only(&[w]));
        roots.redrawn(OUT, Redraw::Unchanged);
        assert_eq!(roots.screen(OUT), None, "not known stays not known");
    }

    #[test]
    fn a_frame_that_never_shows_leaves_the_screen_unknown() {
        let [w1, w2, _] = windows();
        let mut roots = DrawnRoots::default();
        submit(&mut roots, 1, only(&[w1]));
        roots.shown(OUT, FrameId(1), true);
        submit(&mut roots, 2, only(&[w2]));
        roots.discarded(OUT, FrameId(2), true);
        assert_eq!(roots.screen(OUT), None);
        assert_eq!(roots.waiting(OUT), Some(set(&[])));
        submit(&mut roots, 3, only(&[w2]));
        roots.shown(OUT, FrameId(3), true);
        assert_eq!(roots.screen(OUT), Some(&set(&[w2])), "known again");
    }

    #[test]
    fn frames_shown_out_of_order_keep_the_newest() {
        let [a, b, _] = windows();
        let mut roots = DrawnRoots::default();
        submit(&mut roots, 1, only(&[a]));
        submit(&mut roots, 2, only(&[b]));
        roots.shown(OUT, FrameId(2), false);
        assert_eq!(roots.screen(OUT), Some(&set(&[b])));
        assert_eq!(roots.waiting(OUT), Some(set(&[a])));
        roots.shown(OUT, FrameId(1), false);
        assert_eq!(
            roots.screen(OUT),
            Some(&set(&[b])),
            "an older frame told late"
        );
        assert_eq!(roots.waiting(OUT), Some(set(&[])));
        roots.discarded(OUT, FrameId(1), false);
        assert_eq!(roots.screen(OUT), Some(&set(&[b])), "a newer frame showed");
    }

    /// P4-03b: a newer frame told shown without a record makes the screen not known, and an
    /// older frame told after it does not make it known again.
    #[test]
    fn an_unrecorded_newer_frame_leaves_the_screen_unknown() {
        let [w, ..] = windows();
        let mut roots = DrawnRoots::default();
        submit(&mut roots, 3, only(&[w]));
        roots.shown(OUT, FrameId(4), false);
        assert_eq!(roots.screen(OUT), None);
        roots.shown(OUT, FrameId(3), false);
        assert_eq!(roots.screen(OUT), None, "frame 4 is newer");
        assert_eq!(roots.waiting(OUT), Some(set(&[])));
    }

    #[test]
    fn a_frame_shown_lets_the_older_ones_go() {
        let [a, b, c] = windows();
        let mut roots = DrawnRoots::default();
        submit(&mut roots, 1, only(&[a]));
        submit(&mut roots, 2, only(&[b]));
        submit(&mut roots, 3, only(&[c]));
        roots.shown(OUT, FrameId(2), true);
        assert_eq!(roots.screen(OUT), Some(&set(&[b])));
        assert_eq!(roots.waiting(OUT), Some(set(&[c])), "frame 1 went");
    }

    #[test]
    fn a_scene_of_a_mode_draws_any_window() {
        let [a, ..] = windows();
        let mut roots = DrawnRoots::default();
        submit(&mut roots, 1, only(&[a]));
        roots.shown(OUT, FrameId(1), true);
        submit(&mut roots, 2, DrawnWindows::Any);
        assert_eq!(roots.waiting(OUT), None);
        roots.shown(OUT, FrameId(2), true);
        assert_eq!(roots.screen(OUT), None);
    }

    #[test]
    fn a_redraw_without_a_scene_holds_any_window() {
        let [a, ..] = windows();
        let mut roots = DrawnRoots::default();
        submit(&mut roots, 1, only(&[a]));
        roots.redrawn(OUT, Redraw::Submitted(FrameId(2)));
        assert_eq!(roots.waiting(OUT), None, "frame 2 had no scene");
        roots.shown(OUT, FrameId(2), true);
        assert_eq!(roots.screen(OUT), None);
    }

    #[test]
    fn dropped_frames_and_a_gone_output_are_not_known() {
        let [a, b, _] = windows();
        let mut roots = DrawnRoots::default();
        submit(&mut roots, 1, only(&[a]));
        roots.shown(OUT, FrameId(1), true);
        submit(&mut roots, 2, only(&[b]));
        roots.dropped(OUT);
        assert_eq!(roots.screen(OUT), None);
        assert_eq!(roots.waiting(OUT), Some(set(&[])));
        submit(&mut roots, 3, only(&[b]));
        roots.shown(OUT, FrameId(3), true);
        roots.gone(OUT);
        assert_eq!(roots.screen(OUT), None);
        assert!(!roots.knows(OUT));
    }

    /// P4-04c: words of an output that has no entry (it went, or never built a scene) make
    /// none; only a built scene does.
    #[test]
    fn a_late_word_of_a_gone_output_makes_no_entry() {
        let [a, ..] = windows();
        let mut roots = DrawnRoots::default();
        submit(&mut roots, 1, only(&[a]));
        roots.gone(OUT);
        roots.dropped(OUT);
        roots.shown(OUT, FrameId(1), true);
        roots.discarded(OUT, FrameId(1), true);
        roots.redrawn(OUT, Redraw::Submitted(FrameId(2)));
        assert!(!roots.knows(OUT));
        roots.built(OUT, only(&[a]));
        assert!(roots.knows(OUT));
    }

    /// PC-04: an output whose queued frame alone holds a window shows it (the frame may show
    /// next), until a newer frame shows without it and lets the older ones go.
    #[test]
    fn a_window_in_a_queued_frame_alone_is_shown_there() {
        let [w, other, _] = windows();
        let mut roots = DrawnRoots::default();
        submit(&mut roots, 1, only(&[]));
        roots.shown(OUT, FrameId(1), true);
        submit(&mut roots, 2, only(&[w]));
        assert_eq!(roots.outputs_showing(w, [OUT]), BTreeSet::from([OUT]));
        assert_eq!(roots.outputs_showing(other, [OUT]), BTreeSet::new());
        submit(&mut roots, 3, only(&[]));
        roots.shown(OUT, FrameId(3), true);
        assert_eq!(roots.outputs_showing(w, [OUT]), BTreeSet::new());
    }

    #[test]
    fn a_failed_attempt_changes_nothing() {
        let [a, b, _] = windows();
        let mut roots = DrawnRoots::default();
        roots.built(OUT, only(&[a]));
        // The attempt failed: no redraw; the next attempt builds again.
        roots.built(OUT, only(&[b]));
        roots.redrawn(OUT, Redraw::Submitted(FrameId(1)));
        assert_eq!(roots.waiting(OUT), Some(set(&[b])));
    }

    /// GR-01 (judgment-log 145.6): an output is known to draw a window while its screen or a
    /// frame it queued holds it; not where any window may be (unknown, or a mode's frame).
    #[test]
    fn an_output_is_known_to_draw_the_windows_its_frames_hold() {
        let [w, other, _] = windows();
        let mut roots = DrawnRoots::default();
        assert!(!roots.drew(OUT, w), "no entry");
        submit(&mut roots, 1, only(&[w]));
        assert!(roots.drew(OUT, w), "its queued frame");
        assert!(!roots.drew(OUT, other));
        roots.shown(OUT, FrameId(1), true);
        assert!(roots.drew(OUT, w), "its screen");
        submit(&mut roots, 2, only(&[]));
        roots.shown(OUT, FrameId(2), true);
        assert!(!roots.drew(OUT, w), "a frame without it showed");
        submit(&mut roots, 3, DrawnWindows::Any);
        roots.shown(OUT, FrameId(3), true);
        assert!(!roots.drew(OUT, w), "not known");
    }
}
