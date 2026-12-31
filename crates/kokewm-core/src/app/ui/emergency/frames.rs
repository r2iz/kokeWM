// SPDX-License-Identifier: GPL-3.0-or-later
//! Each window's emergency frame laid out (m6-plan 4.5, 4.11, U6; ADR-031 decision 43): the
//! revision the draw and hit paths read of a window that shows the emergency frame, made from
//! [`super::tree`] in the loop at once (its few nodes never wait for the layout worker, and
//! hold nothing of the budget), and made again only when what it is laid out for changed (a
//! new revision is new damage).
//!
//! | Input | Does |
//! |---|---|
//! | [`EmergencyFrames::follow`] | the windows that show it now, with their [`FrameFacts`]: a new window or one whose facts or pointer changed is laid out (the windows returned); a window left out goes |
//! | [`EmergencyFrames::pointer_motion`], [`EmergencyFrames::pointer_button`] | the pointer on a window's frame, as on any tree's (`app::ui::pointer`): what it hovers and presses (laid out at the next follow), the drag or the click |
//! | [`EmergencyFrames::remeasure`] | the texts were measured anew: every frame is laid out again |

use std::collections::BTreeMap;

use koke_ui::{LayoutInput, PointerState, Selection, TextMeasure, WindowFacts, WindowSize, layout};

use crate::app::ui::pointer::{DecorationPointer, HitPoint};
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::windows::PointerAction;
use crate::wm::WindowId;

/// What a window's emergency frame is laid out for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FrameFacts {
    /// The window's size (inside the frame).
    pub(crate) size: WindowSize,
    /// It has the focus.
    pub(crate) focused: bool,
    /// It is maximized.
    pub(crate) maximized: bool,
    /// Its title.
    pub(crate) title: String,
    /// Its app ID, which the frame does not show: a rule may name both (ADR-045).
    pub(crate) app_id: String,
}

#[derive(Debug)]
struct Frame {
    facts: FrameFacts,
    pointer: DecorationPointer,
    laid: Option<(PointerState, UiSceneRevision)>,
    /// Laid out with texts measured since anew.
    stale: bool,
}

/// The emergency frames of the windows that show one (the table of
/// [`self`](crate::app::ui::emergency::frames)).
#[derive(Debug, Default)]
pub(crate) struct EmergencyFrames {
    frames: BTreeMap<WindowId, Frame>,
}

impl EmergencyFrames {
    /// Whether any window currently holds an emergency frame.
    pub(crate) fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Number of windows currently holding an emergency frame.
    pub(crate) fn len(&self) -> usize {
        self.frames.len()
    }

    /// Whether `window`'s cached emergency frame is already laid out for these exact facts
    /// and current pointer state.
    pub(crate) fn is_fresh(
        &self,
        window: WindowId,
        size: WindowSize,
        focused: bool,
        maximized: bool,
        title: &str,
    ) -> bool {
        let Some(frame) = self.frames.get(&window) else {
            return false;
        };
        let pointer = frame.pointer.state();
        !frame.stale
            && frame.facts.size == size
            && frame.facts.focused == focused
            && frame.facts.maximized == maximized
            && frame.facts.title == title
            && frame.laid.as_ref().is_some_and(|(p, _)| *p == pointer)
    }

    /// The windows of `shown` show the emergency frame, as their facts say (no other does):
    /// the frames to lay out are laid out, their texts measured by `measure`. The windows
    /// whose revision is new, in `shown`'s order.
    pub(crate) fn follow(
        &mut self,
        shown: Vec<(WindowId, FrameFacts)>,
        measure: &dyn TextMeasure,
    ) -> Vec<WindowId> {
        if shown.is_empty() {
            self.frames.clear();
            return Vec::new();
        }
        self.frames
            .retain(|id, _| shown.iter().any(|(window, _)| window == id));
        let mut laid = Vec::new();
        for (window, facts) in shown {
            let frame = self.frames.entry(window).or_insert_with(|| Frame {
                facts: facts.clone(),
                pointer: DecorationPointer::default(),
                laid: None,
                stale: false,
            });
            let pointer = frame.pointer.state();
            let fresh = !frame.stale
                && frame.facts == facts
                && frame.laid.as_ref().is_some_and(|(p, _)| *p == pointer);
            if fresh {
                continue;
            }
            let revision = lay(&facts, &pointer, measure);
            frame.facts = facts;
            frame.laid = Some((pointer, revision));
            frame.stale = false;
            laid.push(window);
        }
        laid
    }

    /// The revision `window`'s emergency frame shows, if it shows one.
    pub(crate) fn revision(&self, window: WindowId) -> Option<&UiSceneRevision> {
        self.frames
            .get(&window)
            .and_then(|f| f.laid.as_ref())
            .map(|(_, r)| r)
    }

    /// The pointer is at `at` on `window`'s frame (none: off it); whether the nodes it is on
    /// changed (then the frame is laid out again at the next [`Self::follow`]).
    pub(crate) fn pointer_motion(&mut self, window: WindowId, at: Option<HitPoint>) -> bool {
        let Some(frame) = self.frames.get_mut(&window) else {
            return false;
        };
        match &frame.laid {
            Some((_, revision)) => frame.pointer.moved(revision.hits(), at),
            None => frame.pointer.clear(),
        }
    }

    /// `button` went down or up at `at` on `window`'s frame (none: off it): the drag or the
    /// click it makes (a click is of the title bar's buttons alone: the frame is kokeWM's).
    pub(crate) fn pointer_button(
        &mut self,
        window: WindowId,
        at: Option<HitPoint>,
        button: u32,
        pressed: bool,
    ) -> Option<PointerAction> {
        let frame = self.frames.get_mut(&window)?;
        let (_, revision) = frame.laid.as_ref()?;
        if pressed {
            at.and_then(|at| frame.pointer.press(revision.hits(), at, button, None))
                .map(PointerAction::Drag)
        } else {
            frame
                .pointer
                .release(revision.hits(), at, button)
                .map(PointerAction::Click)
        }
    }

    /// Whether a button is held on `window`'s frame.
    pub(crate) fn pressed(&self, window: WindowId) -> bool {
        self.frames
            .get(&window)
            .is_some_and(|f| f.pointer.pressed())
    }

    /// The texts were measured anew: every frame is laid out again at the next
    /// [`Self::follow`].
    pub(crate) fn remeasure(&mut self) {
        for frame in self.frames.values_mut() {
            frame.stale = true;
        }
    }
}

/// The emergency frame of a window of `facts` with the pointer on `pointer`'s nodes.
fn lay(facts: &FrameFacts, pointer: &PointerState, measure: &dyn TextMeasure) -> UiSceneRevision {
    let tree = super::tree();
    let selection = Selection::new(
        &tree,
        super::combination(facts.focused, facts.maximized),
        pointer,
    );
    let window = WindowFacts {
        states: super::states(facts.focused, facts.maximized),
        title: &facts.title,
        app_id: &facts.app_id,
    };
    let laid = layout(&LayoutInput::new(
        &tree, &selection, &window, facts.size, measure,
    ));
    #[cfg(test)]
    if let Some(audit) = crate::app::ui::revision::audit::current() {
        use crate::app::ui::revision::audit::Work;
        for work in [Work::Selection, Work::Layout] {
            audit.did(work, &tree, selection.combination());
        }
    }
    let revision = UiSceneRevision::new(tree, selection, laid, &window);
    debug_assert!(
        revision.scene().items().len() <= super::DRAW_OPS,
        "an emergency frame draws within its reserve"
    );
    revision
}

#[cfg(test)]
mod tests;
