// SPDX-License-Identifier: GPL-3.0-or-later
//! A live cursor (version 5; m8-plan 3.2, m8-stage5-freeze 1.4): plays a live cursor's tree's
//! motion against the global pointer and the presses, and gives its look at a time.
//!
//! | Input | What its tree plays |
//! |---|---|
//! | it starts to show (its scope, the plain cursor shown again after a client hid it), at a point | APPEAR, from the press state then (a press held then shows pressed, with no PRESS) |
//! | the pointer moved, global logical px at a time | the pointer's source (its velocity, its angle) and a held press's (its offset from the press point, across outputs of any scale) |
//! | the buttons held went from none of its [`LiveButtons`] to one (a press anywhere: on a client, a decoration, the desktop, an overview, a pick, a Mod+drag) | every node pressed (the pressed scene, PRESS, the press's source from that point; an angle's binding with a chase or a spin back lets its way back go on until the press's first angle) |
//! | from one of them to none | RELEASE and CLICK, the press's bindings back from the values drawn with their rate (an angle's with a spin back: with all its turns, timed) |
//! | a cancel (the VT left, the pointer off the outputs, the lock) | RELEASE alone, the bindings back from the values drawn, still (or by their spin backs) |
//! | it stops showing | nothing (no motion is kept or played) until it shows again; its press state follows the buttons all the same |
//!
//! Its two scenes ([`LiveScenes`]: at rest, and with every node pressed) are laid out once,
//! when it is declared, at the tree's size; the motion runs under the cursor's rule of the
//! playback ([`PlayRule::Cursor`]) within a budget of its own. What it holds is bounded by
//! its tree (koke-policy's cursor caps) and goes with its declaration. What an output draws of
//! it is its scene at the frame's target time ([`LiveCursor::drawn`]), rasterized off the loop
//! (`super::pictures`).

use std::sync::Arc;

use koke_policy::cursor::LIVE_BUTTONS;
use koke_policy::ui::limits::MAX_CURSOR_NODES;
use koke_time::MonoTime;
use koke_ui::{
    Combination, FixedAdvance, LayoutInput, PointerState, Selection, Tree, UiPoint, UiScene,
    WindowFacts, WindowSize, layout,
};

use crate::app::ui::budget::Holding;
use crate::app::ui::playback::{Animated, Budget, PlayLimits, PlayRule, WindowMotion};
use crate::app::ui::revision::UiSceneRevision;

/// `BTN_LEFT`, the button of bit 0 (the others follow it: `BTN_RIGHT`, `BTN_MIDDLE`,
/// `BTN_SIDE`, `BTN_EXTRA`).
const FIRST_BUTTON: u32 = 0x110;

/// The buttons a live cursor's press counts (m8-stage5-freeze 1.2): bits 0 `BTN_LEFT` to 4
/// `BTN_EXTRA`; the contract's 0 is all five.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct LiveButtons(u32);

impl LiveButtons {
    /// The set of the contract's bits (checked: at most [`LIVE_BUTTONS`]); 0 is all five.
    pub(crate) fn of(bits: u32) -> Self {
        Self(if bits == 0 {
            LIVE_BUTTONS
        } else {
            bits & LIVE_BUTTONS
        })
    }

    /// Whether one of the buttons `held` (input event codes) is of the set.
    pub(crate) fn held(self, held: &[u32]) -> bool {
        held.iter().any(|code| {
            code.checked_sub(FIRST_BUTTON)
                .is_some_and(|bit| bit < u32::BITS && self.0 & (1 << bit) != 0)
        })
    }
}

/// A live tree laid out at its size: at rest, and with every node pressed (J-8434).
#[derive(Clone, Debug)]
pub(crate) struct LiveScenes {
    rest: UiSceneRevision,
    pressed: UiSceneRevision,
    /// Every node: the pressed revision's pointer state.
    every: PointerState,
}

impl LiveScenes {
    /// `tree` (a cursor's, laid out alone) at `size`, logical px, at rest and pressed.
    pub(crate) fn of(tree: Arc<Tree>, size: (u32, u32)) -> Self {
        let every = PointerState {
            hovered: Vec::new(),
            pressed: tree.walk().map(|visit| visit.node.id).collect(),
        };
        let laid = |pointer: &PointerState| {
            let selection = Selection::new(&tree, Combination(0), pointer);
            let facts = WindowFacts::default();
            let laid = layout(&LayoutInput::new(
                &tree,
                &selection,
                &facts,
                WindowSize {
                    width: size.0,
                    height: size.1,
                },
                &FixedAdvance::default(),
            ));
            UiSceneRevision::new(Arc::clone(&tree), selection, laid, &facts)
        };
        Self {
            rest: laid(&PointerState::default()),
            pressed: laid(&every),
            every,
        }
    }

    /// Its scenes at rest and pressed (what pins its images and whether it draws).
    pub(crate) fn scenes(&self) -> [&UiScene; 2] {
        [self.rest.scene(), self.pressed.scene()]
    }

    /// The revision of the press state `pressing`, with the pointer state it plays.
    fn of_press(&self, pressing: bool) -> (&UiSceneRevision, PointerState) {
        if pressing {
            (&self.pressed, self.every.clone())
        } else {
            (&self.rest, PointerState::default())
        }
    }
}

/// A live cursor's tree as it plays (the table of [`self`](self)).
#[derive(Debug)]
pub(crate) struct LiveCursor {
    scenes: LiveScenes,
    buttons: LiveButtons,
    /// Whether one of its buttons is held.
    pressing: bool,
    budget: Budget,
    /// While it shows: its motion and where the pointer is.
    play: Option<Playing>,
}

#[derive(Debug)]
struct Playing {
    motion: WindowMotion,
    at: UiPoint,
}

impl LiveCursor {
    /// `scenes` played as `buttons` press it, not shown yet.
    pub(crate) fn new(scenes: LiveScenes, buttons: LiveButtons) -> Self {
        Self {
            scenes,
            buttons,
            pressing: false,
            budget: Budget::new(PlayLimits::PLAN),
            play: None,
        }
    }

    /// Whether it shows (it plays).
    pub(crate) fn shows(&self) -> bool {
        self.play.is_some()
    }

    /// Whether one of its buttons is held (its press state, shown or not).
    #[cfg(test)]
    pub(crate) fn pressing(&self) -> bool {
        self.pressing
    }

    /// It starts to show at `now`, the pointer at `at` (global logical px), `held` the buttons
    /// down then: its tree APPEARs from that press state, with no PRESS.
    pub(crate) fn appear(&mut self, at: [f64; 2], held: &[u32], now: MonoTime) {
        self.pressing = self.buttons.held(held);
        let (revision, state) = self.scenes.of_press(self.pressing);
        let at = UiPoint::new(at[0], at[1]);
        let mut motion = WindowMotion::playing(PlayRule::Cursor);
        self.budget.recount(0, 0, 0);
        motion.published(revision, None, now, ROOM, &mut self.budget);
        motion.resume(Some(at), &state, now, &mut self.budget);
        self.play = Some(Playing { motion, at });
    }

    /// It stops showing: its motion goes (no evaluation while hidden).
    pub(crate) fn hide(&mut self) {
        if self.play.take().is_some() {
            self.budget.recount(0, 0, 0);
        }
    }

    /// The pointer moved to `at` (global logical px) at `now`.
    pub(crate) fn moved(&mut self, at: [f64; 2], now: MonoTime) {
        let state = self.scenes.of_press(self.pressing).1;
        let Some(play) = self.play.as_mut() else {
            return;
        };
        play.settle(&mut self.budget, now);
        play.at = UiPoint::new(at[0], at[1]);
        play.motion
            .pointer(Some(play.at), &state, now, &mut self.budget);
    }

    /// The buttons held went from `before` to `after` (input event codes) at `now`: a press
    /// or a release when the first of its buttons goes down or the last goes up (a second
    /// button presses nothing again).
    pub(crate) fn buttons(&mut self, before: &[u32], after: &[u32], now: MonoTime) {
        let (was, is) = (self.buttons.held(before), self.buttons.held(after));
        if was == is || self.pressing == is {
            return;
        }
        self.pressing = is;
        let (revision, state) = self.scenes.of_press(is);
        let Some(play) = self.play.as_mut() else {
            return;
        };
        play.settle(&mut self.budget, now);
        play.motion
            .published(revision, None, now, ROOM, &mut self.budget);
        play.motion
            .pointer(Some(play.at), &state, now, &mut self.budget);
    }

    /// Its press, if any, is cancelled at `now` (the VT left, the pointer off the outputs,
    /// the lock): RELEASE alone, the bindings back still.
    pub(crate) fn cancelled(&mut self, now: MonoTime) {
        let pressed = std::mem::replace(&mut self.pressing, false);
        let Some(play) = self.play.as_mut() else {
            return;
        };
        play.settle(&mut self.budget, now);
        if pressed {
            play.motion
                .published(&self.scenes.rest, None, now, ROOM, &mut self.budget);
        }
        play.motion.cancelled(now, &mut self.budget);
    }

    /// Whether its tree moves at `now` (a frame is asked for while it shows).
    pub(crate) fn moves(&self, now: MonoTime) -> bool {
        self.play.as_ref().is_some_and(|p| p.motion.moves(now))
    }

    /// What it draws at `t` (a frame's target time) while it shows: the revision of its press
    /// state and its draw-only values then (none: at rest). It changes nothing: each output
    /// reads it at its own time, in any order.
    pub(crate) fn drawn(&self, t: MonoTime) -> Option<(&UiSceneRevision, Option<Animated<'_>>)> {
        let play = self.play.as_ref()?;
        Some((
            self.scenes.of_press(self.pressing).0,
            play.motion.animator(t),
        ))
    }
}

impl Playing {
    /// What came to rest by `now` let go of, `budget` counted anew (before an input plays).
    fn settle(&mut self, budget: &mut Budget, now: MonoTime) {
        self.motion.settle(now);
        let (moving, tracks) = self.motion.census(now);
        budget.recount(moving, tracks, self.motion.bindings());
    }
}

/// The room a live tree's fades have: its whole tree (no node leaves between its two scenes,
/// whose presence does not hang on the pointer).
const ROOM: Holding = Holding {
    nodes: MAX_CURSOR_NODES,
    regions: MAX_CURSOR_NODES,
};

#[cfg(test)]
mod tests;
