// SPDX-License-Identifier: GPL-3.0-or-later
//! The window the policy focused, and the windows it focused before (m2-plan 3.15): when
//! the focused window can no longer have the focus, it goes back to the window focused
//! before, so that the focus never stays on a window that is gone or not shown.
//!
//! Which surface gets the keys is not decided here: `app::focus::effective` puts the lock,
//! the panels and a popup's grab before this focus.

use std::collections::BTreeSet;

use super::WindowId;

/// The window the policy focused, and the ones it focused before.
#[derive(Debug, Default)]
pub(crate) struct Focus {
    current: Option<WindowId>,
    /// The windows focused, least recent first, each once; the focused one last.
    history: Vec<WindowId>,
}

impl Focus {
    /// The focused window.
    pub(crate) fn current(&self) -> Option<WindowId> {
        self.current
    }

    /// The windows focused, least recent first.
    #[cfg(test)]
    pub(crate) fn history(&self) -> &[WindowId] {
        &self.history
    }

    /// Focuses `id`, which becomes the most recent focus, or no window.
    pub(crate) fn set(&mut self, id: Option<WindowId>) {
        if let Some(id) = id {
            self.history.retain(|&w| w != id);
            self.history.push(id);
        }
        self.current = id;
    }

    /// Focuses the last of `chain`, the others before it in the order given: the focus goes
    /// back along them. One pass, however long a client makes the chain.
    pub(crate) fn set_last_of(&mut self, chain: &[WindowId]) {
        let mut seen = BTreeSet::new();
        let latest_first: Vec<WindowId> = (chain.iter().rev().copied())
            .filter(|&id| seen.insert(id))
            .collect();
        self.history.retain(|id| !seen.contains(id));
        self.history.extend(latest_first.into_iter().rev());
        self.current = chain.last().copied();
    }

    /// The focus does not go back to window `id` until it is focused again.
    pub(crate) fn pass_over(&mut self, id: WindowId) {
        if self.current != Some(id) {
            self.history.retain(|&w| w != id);
        }
    }

    /// Window `id` cannot have the focus for now (it was minimized or hidden): if it has
    /// it, the most recent other window that `can_focus` gets it, or none does.
    pub(crate) fn step_aside(&mut self, id: WindowId, can_focus: impl Fn(WindowId) -> bool) {
        if self.current != Some(id) {
            return;
        }
        let next = self
            .history
            .iter()
            .rev()
            .copied()
            .find(|&w| w != id && can_focus(w));
        self.set(next);
    }

    /// The most recent window focused that `can_focus`, the focused one first.
    pub(crate) fn recent(&self, can_focus: impl Fn(WindowId) -> bool) -> Option<WindowId> {
        self.history.iter().rev().copied().find(|&w| can_focus(w))
    }

    /// Window `id` went (it unmapped or closed): as [`step_aside`](Self::step_aside), and
    /// it leaves the history.
    pub(crate) fn forget(&mut self, id: WindowId, can_focus: impl Fn(WindowId) -> bool) {
        self.step_aside(id, can_focus);
        self.history.retain(|&w| w != id);
    }
}

#[cfg(test)]
mod tests {
    use super::Focus;
    use crate::wm::{WindowId, WindowRegistry};

    fn ids(n: usize) -> Vec<WindowId> {
        let mut registry = WindowRegistry::new();
        (0..n).map(|_| registry.insert(())).collect()
    }

    #[test]
    fn the_focus_goes_back_to_the_most_recent_window_that_can_have_it() {
        let [a, b, c] = ids(3)[..] else {
            unreachable!()
        };
        let mut focus = Focus::default();
        for id in [a, b, c, b] {
            focus.set(Some(id));
        }
        assert_eq!(focus.history(), [a, c, b]);

        focus.step_aside(b, |w| w != c);
        assert_eq!(focus.current(), Some(a), "c cannot have it");
        assert_eq!(focus.history(), [c, b, a], "b stays in the history");

        focus.forget(a, |_| true);
        assert_eq!(focus.current(), Some(b));
        assert_eq!(focus.history(), [c, b]);

        focus.forget(c, |_| true);
        assert_eq!(focus.current(), Some(b), "c did not have the focus");
        focus.forget(b, |_| true);
        assert_eq!(focus.current(), None);
        assert!(focus.history().is_empty());
    }

    #[test]
    fn the_focus_goes_back_along_a_chain() {
        let [a, b, c, d] = ids(4)[..] else {
            unreachable!()
        };
        let mut focus = Focus::default();
        for id in [c, a, d] {
            focus.set(Some(id));
        }
        focus.set_last_of(&[a, b, c]);
        assert_eq!(focus.current(), Some(c));
        assert_eq!(focus.history(), [d, a, b, c]);
        focus.set_last_of(&[b, a, b]);
        assert_eq!(focus.history(), [d, c, a, b], "each once");
    }

    #[test]
    fn no_focus_keeps_the_history() {
        let [a] = ids(1)[..] else { unreachable!() };
        let mut focus = Focus::default();
        focus.set(Some(a));
        focus.set(None);
        assert_eq!(focus.current(), None);
        assert_eq!(focus.history(), [a]);
    }

    #[test]
    fn the_most_recent_window_that_can_have_the_focus_is_found_without_taking_it() {
        let [a, b, c] = ids(3)[..] else {
            unreachable!()
        };
        let mut focus = Focus::default();
        for id in [a, b, c] {
            focus.set(Some(id));
        }
        focus.step_aside(c, |_| false);
        assert_eq!(focus.current(), None);
        assert_eq!(focus.recent(|w| w != b), Some(c), "the one that had it");
        assert_eq!(focus.recent(|w| w == a), Some(a));
        assert_eq!(focus.recent(|_| false), None);
        assert_eq!(focus.current(), None, "found, not taken");
    }
}
