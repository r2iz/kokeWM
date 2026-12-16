// SPDX-License-Identifier: GPL-3.0-or-later
//! A window's last pre-counts of its trees (`koke_ui::presence`: a walk of every node's
//! `present` marker), kept for its next relayouts: a relayout of the same tree in the same
//! combination (a resize, the pointer, a remeasure, a lane that waits for the layout worker's
//! result and is planned again each loop: CX1-2) counts nothing anew. Two are kept, as a
//! configure's two lanes may draw the tree in two combinations. A kept pre-count holds no tree
//! (a weak reference names it).

use std::sync::{Arc, Weak};

use koke_ui::{Combination, Presence, Tree, presence};

/// The pre-counts kept, the newest first.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeptPresences {
    kept: [Option<(Weak<Tree>, Combination, Presence)>; 2],
    /// How many pre-counts it made.
    #[cfg(test)]
    counted: usize,
}

impl KeptPresences {
    /// [`presence`] of `tree` in `combination`: a kept one of that very tree (not an equal tree
    /// made apart) and combination, else counted and kept with the newer kept one.
    pub(crate) fn of(&mut self, tree: &Arc<Tree>, combination: Combination) -> Presence {
        let found = self.kept.iter().position(|kept| {
            kept.as_ref().is_some_and(|(of, c, _)| {
                *c == combination && std::ptr::eq(of.as_ptr(), Arc::as_ptr(tree))
            })
        });
        if let Some(found) = found {
            self.kept[..=found].rotate_right(1);
            return self.kept[0].as_ref().expect("found").2;
        }
        let counted = presence(tree, combination);
        #[cfg(test)]
        {
            self.counted += 1;
        }
        self.kept.rotate_right(1);
        self.kept[0] = Some((Arc::downgrade(tree), combination, counted));
        counted
    }

    /// How many pre-counts it made.
    #[cfg(test)]
    pub(crate) fn counted(&self) -> usize {
        self.counted
    }
}

#[cfg(test)]
mod tests;
