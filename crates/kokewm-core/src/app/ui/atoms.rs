// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokeWM knows of one window that its decoration switches on (m6-plan 3.59, 4.3a, the
//! meaning of the atoms and the window state now and pending): its state atoms as they are
//! now and as its newest configure asks, its title and its app id.
//!
//! | Atom | Holds |
//! |---|---|
//! | `maximized`, `fullscreen`, the 4 snapped edges | as committed ([`WindowAtoms::now`]); a configure's values wait in [`WindowAtoms::configured`] until its commit or its timeout ([`WindowAtoms::commit`]); a newer configure replaces them |
//! | `hovered`, `pressed`, `focused`, `moving`, `resizing`, `xwayland` | at once, now and in what a configure waits with |
//! | `urgent` | from an activation kokeWM refused while the window had no focus, until it has focus |
//! | `captured` | from kokeWM's capture state (`app::capture`'s shared windows: a second after a share of the window started, until three after its last ended), at once, now and in what a configure waits with |
//!
//! A title or app id matcher's value is kept until the title or the app id changes
//! ([`MatchCache`]), so a window's matchers are not run again for its other atoms' changes.

use koke_ui::{Atom, Combination, Matcher, StateAtom, StateSet, StateSpace, WindowFacts};

/// The window states a configure asks for (the atoms that change a window's size).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct WindowStates {
    pub(crate) maximized: bool,
    pub(crate) fullscreen: bool,
    pub(crate) snapped_left: bool,
    pub(crate) snapped_right: bool,
    pub(crate) snapped_top: bool,
    pub(crate) snapped_bottom: bool,
}

impl WindowStates {
    /// `set` with its window-state atoms these.
    pub(crate) fn over(self, mut set: StateSet) -> StateSet {
        set.set(StateAtom::Maximized, self.maximized);
        set.set(StateAtom::Fullscreen, self.fullscreen);
        set.set(StateAtom::SnappedLeft, self.snapped_left);
        set.set(StateAtom::SnappedRight, self.snapped_right);
        set.set(StateAtom::SnappedTop, self.snapped_top);
        set.set(StateAtom::SnappedBottom, self.snapped_bottom);
        set
    }

    /// The window states of `set`.
    #[cfg(test)]
    pub(crate) fn of(set: StateSet) -> Self {
        Self {
            maximized: set.contains(StateAtom::Maximized),
            fullscreen: set.contains(StateAtom::Fullscreen),
            snapped_left: set.contains(StateAtom::SnappedLeft),
            snapped_right: set.contains(StateAtom::SnappedRight),
            snapped_top: set.contains(StateAtom::SnappedTop),
            snapped_bottom: set.contains(StateAtom::SnappedBottom),
        }
    }
}

/// One window's atoms, title and app id (the table of [`self`](crate::app::ui::atoms)).
#[derive(Clone, Debug, Default)]
pub(crate) struct WindowAtoms {
    now: StateSet,
    configured: Option<WindowStates>,
    title: String,
    app_id: String,
}

impl WindowAtoms {
    /// A window just mapped: no atom holds but `xwayland` for xwayland-satellite's windows.
    pub(crate) fn new(xwayland: bool) -> Self {
        let mut now = StateSet::default();
        now.set(StateAtom::Xwayland, xwayland);
        Self {
            now,
            ..Self::default()
        }
    }

    /// The atoms as the window shows now (what the draw and hit paths, the cases and the
    /// rebuild read).
    pub(crate) fn now(&self) -> StateSet {
        self.now
    }

    /// The atoms with the window states the newest configure asks for, while it waits for
    /// its commit.
    pub(crate) fn configured(&self) -> Option<StateSet> {
        self.configured.map(|states| states.over(self.now))
    }

    /// Sets an atom that no configure carries (`hovered`, `pressed`, `focused`, `moving`,
    /// `resizing`, `urgent`, `xwayland`, `captured`, `has_icon`); whether it changed. A window state is
    /// set by [`Self::configure`] alone.
    pub(crate) fn set(&mut self, atom: StateAtom, holds: bool) -> bool {
        debug_assert!(!atom.is_window_state(), "{atom:?} comes with a configure");
        if atom.is_window_state() || self.now.contains(atom) == holds {
            return false;
        }
        self.now.set(atom, holds);
        true
    }

    /// The window gained or lost the policy's focus; gaining it ends `urgent`. Whether an
    /// atom changed.
    pub(crate) fn focus(&mut self, focused: bool) -> bool {
        let changed = self.set(StateAtom::Focused, focused);
        let cleared = focused && self.set(StateAtom::Urgent, false);
        changed || cleared
    }

    /// kokeWM refused an activation of the window: it is urgent unless it has the focus.
    pub(crate) fn activation_refused(&mut self) -> bool {
        !self.now.contains(StateAtom::Focused) && self.set(StateAtom::Urgent, true)
    }

    /// A configure asks for `states` (in place of an older configure's).
    pub(crate) fn configure(&mut self, states: WindowStates) {
        self.configured = Some(states);
    }

    /// The configure's commit (or its timeout): its window states hold now. Whether any
    /// changed.
    pub(crate) fn commit(&mut self) -> bool {
        let Some(states) = self.configured.take() else {
            return false;
        };
        let now = states.over(self.now);
        let changed = now != self.now;
        self.now = now;
        changed
    }

    /// Sets the title; whether it changed.
    pub(crate) fn set_title(&mut self, title: &str) -> bool {
        if self.title == title {
            return false;
        }
        title.clone_into(&mut self.title);
        true
    }

    /// Sets the app id; whether it changed.
    pub(crate) fn set_app_id(&mut self, app_id: &str) -> bool {
        if self.app_id == app_id {
            return false;
        }
        app_id.clone_into(&mut self.app_id);
        true
    }

    /// The window's app id.
    pub(crate) fn app_id(&self) -> &str {
        &self.app_id
    }

    /// The facts of `states` with the window's title and app id.
    pub(crate) fn facts(&self, states: StateSet) -> WindowFacts<'_> {
        WindowFacts {
            states,
            title: &self.title,
            app_id: &self.app_id,
        }
    }
}

/// The most matchers' values a window keeps (two spaces' worth: a redeclared slot's new
/// matchers do not pile up).
const MAX_KEPT: usize = 2 * koke_ui::limits::MAX_ATOMS;

/// A window's matchers' values, kept until its title or app id changes (m6-plan 4.11: a
/// window's matchers run only when its title or app id changes).
#[derive(Clone, Debug, Default)]
pub(crate) struct MatchCache {
    values: Vec<(Matcher, bool)>,
    runs: u64,
}

impl MatchCache {
    /// The title or the app id changed: every value goes.
    pub(crate) fn forget(&mut self) {
        self.values.clear();
    }

    /// How many times a matcher was run.
    #[cfg(test)]
    pub(crate) fn runs(&self) -> u64 {
        self.runs
    }

    /// `facts`'s combination of `space`'s atoms, its matchers' values kept.
    pub(crate) fn combination(
        &mut self,
        space: &StateSpace,
        facts: &WindowFacts<'_>,
    ) -> Combination {
        let mut bits = 0u8;
        for (j, atom) in space
            .atoms
            .iter()
            .take(koke_ui::limits::MAX_ATOMS)
            .enumerate()
        {
            let holds = match atom {
                Atom::State(atom) => facts.states.contains(*atom),
                Atom::Matcher(matcher) => self.value(matcher, facts),
            };
            if holds {
                bits |= 1 << j;
            }
        }
        Combination(bits)
    }

    /// The value of `atom` for `facts` (a matcher's kept).
    pub(crate) fn holds(&mut self, atom: &Atom, facts: &WindowFacts<'_>) -> bool {
        match atom {
            Atom::State(atom) => facts.states.contains(*atom),
            Atom::Matcher(matcher) => self.value(matcher, facts),
        }
    }

    fn value(&mut self, matcher: &Matcher, facts: &WindowFacts<'_>) -> bool {
        if let Some((_, value)) = self.values.iter().find(|(m, _)| m == matcher) {
            return *value;
        }
        if self.values.len() >= MAX_KEPT {
            self.values.clear();
        }
        self.runs += 1;
        let value = matcher.holds(facts);
        self.values.push((matcher.clone(), value));
        value
    }
}

#[cfg(test)]
mod tests;
