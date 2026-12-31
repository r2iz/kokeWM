// SPDX-License-Identifier: GPL-3.0-or-later
//! A decoration tree and the names it goes by (ADR-045 decision 5), one value: what the policy
//! made for a window may hold a title or an app id as it read them, and is hidden by them
//! wherever it is drawn, however it came there.

use std::ops::Deref;
use std::sync::Arc;

use super::revision::HeldTree;
use crate::capture::SharedNames;

/// A tree with the names it may have been made under.
#[derive(Clone, Debug)]
pub(crate) struct WindowTree {
    tree: HeldTree,
    under: SharedNames,
}

impl WindowTree {
    /// `tree`, made for one window while it was called each of `under`.
    pub(crate) fn made_under(tree: HeldTree, under: SharedNames) -> Self {
        Self { tree, under }
    }

    /// `tree`, made for no window: it holds no name of one.
    pub(crate) fn of_every_window(tree: HeldTree) -> Self {
        Self::made_under(tree, Arc::default())
    }

    /// The names its window was called as it may have been made.
    pub(crate) fn under(&self) -> &SharedNames {
        &self.under
    }

    /// The tree alone, for a holder that keeps its names otherwise (a revision).
    pub(crate) fn into_tree(self) -> HeldTree {
        self.tree
    }
}

impl Deref for WindowTree {
    type Target = HeldTree;

    fn deref(&self) -> &HeldTree {
        &self.tree
    }
}
