// SPDX-License-Identifier: GPL-3.0-or-later
//! A window's last selections, kept for its next relayouts (m6-plan C-16; J-4922's (1)): a
//! relayout whose tree, combination and pointer (as the tree's layers read it) are those of
//! a kept selection takes it instead of selecting the tree anew ([`Selection::is_of`]), so
//! that a resize, a remeasure or a configure's lane costs the snapshot alone. Two are kept.
//! The main loop keeps a window's for the trees it lays out itself (its now lane's and its
//! configured lane's, which a configure may hold in two combinations: a configure's insets are
//! the tree's in its combination, asking for them selects nothing); the layout worker keeps
//! one of these for each of a window's lanes it builds (m7-plan C16-4: `layouts::job`). None
//! is kept while neither lane draws a tree (bare, the emergency frame) or once the budget
//! refused one: the now lane keeps its selection while a configure to a bare state waits.

use koke_ui::{Combination, PointerState, Selection, Tree};

#[cfg(test)]
thread_local! {
    /// How many selections were made on this thread, a window's copy's too.
    static MADE_ON_THREAD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many selections were made on this thread, by any window or copy of one.
#[cfg(test)]
pub(crate) fn made_on_this_thread() -> usize {
    MADE_ON_THREAD.with(std::cell::Cell::get)
}

/// The selections kept, the newest first.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeptSelections {
    kept: [Option<Selection>; 2],
    /// How many selections it made.
    #[cfg(test)]
    made: usize,
}

impl KeptSelections {
    /// `tree` in `combination` with the pointer on `pointer`'s nodes: a kept selection that
    /// is of them, else a new one, kept with the newer kept selection of `tree` (a selection
    /// of another tree is let go).
    pub(crate) fn select(
        &mut self,
        tree: &Tree,
        combination: Combination,
        pointer: &PointerState,
    ) -> Selection {
        let found = self.kept.iter().position(|kept| {
            kept.as_ref()
                .is_some_and(|s| s.is_of(tree, combination, pointer))
        });
        if let Some(found) = found {
            self.kept[..=found].rotate_right(1);
            return self.kept[0].clone().expect("found");
        }
        let selection = Selection::new(tree, combination, pointer);
        #[cfg(test)]
        {
            self.made += 1;
            MADE_ON_THREAD.with(|made| made.set(made.get() + 1));
        }
        let older = self
            .kept
            .iter_mut()
            .find_map(|kept| kept.take().filter(|s| s.is_of_tree(tree)));
        self.kept = [Some(selection.clone()), older];
        selection
    }

    /// Lets every kept selection go, while the window draws none of a tree (bare, the
    /// emergency frame, a tree the budget refused): nothing the budget does not count is held
    /// for it (ADR-031 decision 25), and its next relayout of a tree selects anew.
    pub(crate) fn let_go(&mut self) {
        self.kept = [None, None];
    }

    /// How many selections it made.
    #[cfg(test)]
    pub(crate) fn made(&self) -> usize {
        self.made
    }

    /// How many selections it keeps.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> usize {
        self.kept.iter().flatten().count()
    }

    /// How many of its kept selections are of `tree`, and of another tree.
    #[cfg(test)]
    fn trees(&self, tree: &Tree) -> (usize, usize) {
        let kept = self.kept.iter().flatten();
        let of = kept.clone().filter(|s| s.is_of_tree(tree)).count();
        (of, kept.count() - of)
    }
}

#[cfg(test)]
mod tests;
