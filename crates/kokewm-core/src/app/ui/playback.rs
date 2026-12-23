// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows' decorations as they move, over `koke_ui::animate` (m6-plan 3.57, 3.61, 4.2
//! step 5, 4.3a the implicit animations, FLIP, the interaction values, the tracks and the
//! redeclaration, 4.11 the moving values' rows; ADR-031 decisions 14–16, 34–37): what the
//! draw path draws a window's revision with at a frame's target presentation time, never
//! changing the revision (hits, layout and insets stay its own).
//!
//! | When | Moves |
//! |---|---|
//! | a revision is published | what it moves worked out over the revision shown ([`Prepared`]: by the layout worker with the revision of a tree too large for the loop, else here), its springs started and retargeted from the values and velocities drawn now: each present node's changed property from the value and velocity it is drawn with to its new one, as its animation has it (its own for the property, else its or its nearest ancestor's `animation`; none: at once); its box between the two layouts (FLIP), a new node fading in, a left one fading out in its last box, drawn from the revision it left, within the room the app's budget of nodes has for it (past it, it goes at once); nothing of the boxes when the window's size changed (the earlier fades end). A redeclaration's nodes of the same id move on from where they are |
//! | a trigger (appear, hover in and out, press, release, focus, click; in that order for one input) | the node's tracks of it, from the value and velocity its property has (a changed `motion` stops the running ones where they are) |
//! | an input on (the pointer on the node, its press, the window's move or resize) | the node's bindings follow it; off, each goes back to its declared value with its rate through its stages (a cancel, or a redeclaration that took the binding away: still), on its property's spring or SMOOTH; an angle's with a chase or a spin back draws the chase (if any) of each value it drives, goes back from the value drawn (with a spin back: with all its turns, timed), and its source coming on again lets its way back go on until the source reads its first angle (judgment-log 132.3) |
//! | the budget ([`PlayLimits`]) | past the moving springs, boxes and bindings going back, a new motion jumps to its target; past the tracks, a new track to its end; past the active bindings, a binding stays declared (each warned once and counted) |
//! | a spring that lands only by its 10 s cap | warned once |
//! | a frame | asked for while anything moves (a chase until it lands): after a frame, at the target its scene sampled (`app::windows::visual`), and a backend's watch, now; and for a bound velocity until its input's last move leaves the velocity's window (a move held still asks for none, however often the loop reads it: judgment-log 145.6's GR-02); never for a window not shown |
//!
//! Every drawn value is clamped to its property's range (J-4173).
//!
//! A node's target is the shown revision's look at rest and what it declares its tree's
//! (`UiSceneRevision::looks`, `UiSceneRevision::motion`): a publication walks only the nodes
//! whose looks or tracks changed and the boxes FLIP moves, never every node of the tree; a
//! pointer, a focus or an appearance walks only the nodes that declare bindings or tracks.

mod channel;
mod prepared;
mod window;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use koke_time::MonoTime;
use koke_ui::{PointerState, UiPoint};

use crate::app::ui::budget::Holding;
use crate::app::ui::revision::UiSceneRevision;
use crate::wm::WindowId;
pub(crate) use prepared::{Prepared, publication_work};
pub(crate) use window::{Animated, PlayRule, WindowMotion};

/// The moving values' budget (m6-plan 4.11; inferred).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlayLimits {
    /// Springs and FLIP boxes moving, in all windows.
    pub(crate) motions: usize,
    /// Tracks running, in all windows.
    pub(crate) tracks: usize,
    /// Bindings following an input, in all windows.
    pub(crate) bindings: usize,
}

impl PlayLimits {
    /// 4.11's: 8,192 moving springs and FLIP properties, 4,096 tracks, 1,024 active
    /// bindings.
    pub(crate) const PLAN: Self = Self {
        motions: 8192,
        tracks: 4096,
        bindings: 1024,
    };
}

/// What the budget refused, for `kokectl debug ui`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PlayCounts {
    /// Values that move now.
    pub(crate) moving: usize,
    /// Tracks that run now.
    pub(crate) tracks: usize,
    /// Bindings that follow an input now.
    pub(crate) bindings: usize,
    /// Nodes fading out.
    pub(crate) fading: usize,
    /// Motions that jumped for the budget.
    pub(crate) jumped: u64,
    /// Tracks that jumped to their ends for the budget.
    pub(crate) tracks_jumped: u64,
    /// Bindings that stayed declared for the budget.
    pub(crate) bindings_held: u64,
}

/// The budget as a loop spends it (the windows' all together; a live cursor's its own:
/// `app::cursor::live`).
#[derive(Clone, Debug)]
pub(crate) struct Budget {
    limits: PlayLimits,
    moving: usize,
    tracks: usize,
    bindings: usize,
    refused: PlayCounts,
    warned: [bool; 4],
}

impl Budget {
    /// Nothing taken of `limits`.
    pub(crate) fn new(limits: PlayLimits) -> Self {
        Self {
            limits,
            moving: 0,
            tracks: 0,
            bindings: 0,
            refused: PlayCounts::default(),
            warned: [false; 4],
        }
    }

    /// What moves now counted anew, as a loop settles (`moving` values and `tracks` tracks of
    /// the motions' census, and `bindings` active bindings): what came to rest is free again.
    pub(crate) fn recount(&mut self, moving: usize, tracks: usize, bindings: usize) {
        self.moving = moving;
        self.tracks = tracks;
        self.bindings = bindings;
    }

    /// One more value moves, if the budget has room.
    pub(super) fn take_motion(&mut self) -> bool {
        if self.moving >= self.limits.motions {
            self.refused.jumped += 1;
            self.warn(
                0,
                "the decorations' moving values are past kokeWM's budget: new ones jump",
            );
            return false;
        }
        self.moving += 1;
        true
    }

    /// One more track runs, if the budget has room.
    pub(super) fn take_track(&mut self) -> bool {
        if self.tracks >= self.limits.tracks {
            self.refused.tracks_jumped += 1;
            self.warn(
                1,
                "the decorations' tracks are past kokeWM's budget: new ones jump to their ends",
            );
            return false;
        }
        self.tracks += 1;
        true
    }

    /// One more binding follows an input, if the budget has room.
    pub(super) fn take_binding(&mut self) -> bool {
        if self.bindings >= self.limits.bindings {
            self.refused.bindings_held += 1;
            self.warn(
                2,
                "the decorations' active bindings are past kokeWM's budget: new ones stay declared",
            );
            return false;
        }
        self.bindings += 1;
        true
    }

    /// A binding stopped following its input.
    pub(super) fn release_binding(&mut self) {
        self.bindings = self.bindings.saturating_sub(1);
    }

    /// A spring started that lands only by its cap (if `capped`).
    pub(super) fn capped(&mut self, capped: bool) {
        if capped {
            self.warn(
                3,
                "a decoration's spring does not land within 10 s: it jumps to its end then",
            );
        }
    }

    fn warn(&mut self, which: usize, what: &'static str) {
        if !std::mem::replace(&mut self.warned[which], true) {
            tracing::warn!("{what}");
        }
    }
}

/// Every window's draw-only motion (the table of [`self`](crate::app::ui::playback)).
#[derive(Debug)]
pub(crate) struct Playback {
    windows: BTreeMap<WindowId, WindowMotion>,
    budget: Budget,
}

impl Default for Playback {
    fn default() -> Self {
        Self::new(PlayLimits::PLAN)
    }
}

impl Playback {
    /// No motion, within `limits`.
    pub(crate) fn new(limits: PlayLimits) -> Self {
        Self {
            windows: BTreeMap::new(),
            budget: Budget::new(limits),
        }
    }

    /// `window` shows `revision` from `now` on (none: no decoration of a tree, bare or the
    /// emergency frame); its fades hold at most `fading_room` of the app's budget
    /// (`UiWindows::fading_room`; each fade the revision it left whole): a left node past it
    /// goes at once. What it moves is worked out here over what the window shows.
    #[cfg(test)]
    pub(crate) fn published(
        &mut self,
        window: WindowId,
        revision: Option<&UiSceneRevision>,
        now: MonoTime,
        fading_room: Holding,
    ) {
        self.published_prepared(window, revision, None, now, fading_room);
    }

    /// [`Self::published`] with what it moves `prepared` (by the layout worker), of use if
    /// it was prepared over the revision the window shows (else worked out here); whether it
    /// was.
    pub(crate) fn published_prepared(
        &mut self,
        window: WindowId,
        revision: Option<&UiSceneRevision>,
        prepared: Option<Prepared>,
        now: MonoTime,
        fading_room: Holding,
    ) -> bool {
        let motion = self.windows.entry(window).or_default();
        match revision {
            Some(revision) => {
                motion.published(revision, prepared, now, fading_room, &mut self.budget)
            }
            None => {
                motion.cleared();
                false
            }
        }
    }

    /// The pointer is at `at` (none: off) on `window`'s decoration, on `state`'s nodes, at
    /// `now`.
    pub(crate) fn pointer(
        &mut self,
        window: WindowId,
        at: Option<UiPoint>,
        state: &PointerState,
        now: MonoTime,
    ) {
        if let Some(m) = self.windows.get_mut(&window) {
            m.pointer(at, state, now, &mut self.budget);
        }
    }

    /// `window` gained or lost the focus at `now`.
    pub(crate) fn focus(&mut self, window: WindowId, focused: bool, now: MonoTime) {
        if let Some(m) = self.windows.get_mut(&window) {
            m.focus(focused, now, &mut self.budget);
        }
    }

    /// `window`'s interactive move is at `at` (logical px; none: it ended) at `now`.
    pub(crate) fn dragged(&mut self, window: WindowId, at: Option<[f64; 2]>, now: MonoTime) {
        if let Some(m) = self.windows.get_mut(&window) {
            m.dragged(at, now, &mut self.budget);
        }
    }

    /// `window`'s interactive resize is at `size` (logical px; none: it ended) at `now`.
    pub(crate) fn resized(&mut self, window: WindowId, size: Option<[f64; 2]>, now: MonoTime) {
        if let Some(m) = self.windows.get_mut(&window) {
            m.resized(size, now, &mut self.budget);
        }
    }

    /// The interactions on every window are cancelled at `now` (a lock, the VT left, a
    /// grab cancelled): the bindings go back still.
    pub(crate) fn cancelled(&mut self, now: MonoTime) {
        for m in self.windows.values_mut() {
            m.cancelled(now, &mut self.budget);
        }
    }

    /// `window` unmapped: its motion goes.
    pub(crate) fn unmapped(&mut self, window: WindowId) {
        if let Some(m) = self.windows.remove(&window) {
            for _ in 0..m.bindings() {
                self.budget.release_binding();
            }
        }
    }

    /// What `window`'s shown revision is drawn with at `t`; `None`: at rest.
    pub(crate) fn animator(&self, window: WindowId, t: MonoTime) -> Option<Animated<'_>> {
        self.windows.get(&window)?.animator(t)
    }

    /// The scene of `revision` with `window`'s motion applied at `t`, reusing a cached
    /// settled scene when all motions and held tracks are at rest.
    pub(crate) fn scene(
        &self,
        window: WindowId,
        revision: &UiSceneRevision,
        t: MonoTime,
    ) -> Option<std::sync::Arc<koke_ui::UiScene>> {
        self.windows.get(&window)?.scene(revision, t)
    }

    /// The revisions `window`'s fading nodes left, each with what draws them alone at `t`
    /// (over the shown revision).
    pub(crate) fn fading(
        &self,
        window: WindowId,
        t: MonoTime,
    ) -> Vec<(&UiSceneRevision, Animated<'_>)> {
        self.windows
            .get(&window)
            .map(|m| m.fading(t))
            .unwrap_or_default()
    }

    /// Whether `window`'s decoration moves at simulation time `now` (its output asks for a
    /// frame while it is shown).
    pub(crate) fn moves(&self, window: WindowId, now: MonoTime) -> bool {
        self.windows.get(&window).is_some_and(|m| m.moves(now))
    }

    /// Whether a binding of `window` follows an input (each input redraws it).
    pub(crate) fn follows_input(&self, window: WindowId) -> bool {
        self.windows
            .get(&window)
            .is_some_and(WindowMotion::follows_input)
    }

    /// How many of `window`'s nodes fade out.
    #[cfg(test)]
    pub(crate) fn fading_nodes(&self, window: WindowId) -> usize {
        self.windows
            .get(&window)
            .map_or(0, WindowMotion::fading_nodes)
    }

    /// What `window`'s fades hold of the budget: the revisions they left, whole (CP-M6-4
    /// H5-P1).
    pub(crate) fn fading_holding(&self, window: WindowId) -> Holding {
        self.windows
            .get(&window)
            .map_or_else(Holding::default, WindowMotion::fading_holding)
    }

    /// Once a loop: drops what came to rest by `now`, and counts what moves for the budget.
    /// The windows whose nodes faded out (what they hold of the budget, their images' pins
    /// and the draw path's holdings of those nodes are the app's to let go of: G2-05, G3-4).
    pub(crate) fn settle(&mut self, now: MonoTime) -> Vec<WindowId> {
        let (mut moving, mut tracks, mut bindings) = (0, 0, 0);
        let mut faded = Vec::new();
        for (id, m) in &mut self.windows {
            if m.settle(now) {
                faded.push(*id);
            }
            let (v, t) = m.census(now);
            moving += v;
            tracks += t;
            bindings += m.bindings();
        }
        self.budget.recount(moving, tracks, bindings);
        faded
    }

    /// What moves and what the budget refused, for `kokectl debug ui`.
    pub(crate) fn counts(&self) -> PlayCounts {
        PlayCounts {
            moving: self.budget.moving,
            tracks: self.budget.tracks,
            bindings: self.budget.bindings,
            fading: self.windows.values().map(WindowMotion::fading_nodes).sum(),
            ..self.budget.refused
        }
    }
}
