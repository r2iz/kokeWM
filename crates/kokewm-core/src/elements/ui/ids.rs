// SPDX-License-Identifier: GPL-3.0-or-later
//! The decorations' element ids (m6-plan 4.12): one per `(window, node, part, piece)`, the
//! same across revisions, outputs and frames while its node is in the window's tree.

use std::collections::HashMap;

use koke_ui::{NodeId, Part};
use smithay::backend::renderer::element::Id;

use crate::wm::WindowId;

/// What one element of a decoration draws: a node's part, and which piece of it (a text's
/// row band, an icon's stroke; 0 for the others).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct UiElementKey {
    /// The window.
    pub(crate) window: WindowId,
    /// The node.
    pub(crate) node: NodeId,
    /// Its part.
    pub(crate) part: Part,
    /// The piece of the part.
    pub(crate) piece: u16,
}

/// The ids of the decorations' elements: an element keeps its id until its node or its
/// window goes, so a change of revision damages only what changed, also on an output that
/// drew nothing for a while (no damage, no frame). They go only by explicit calls, not by
/// what was drawn lately (as the text cache's references: J-4126).
#[derive(Debug, Default)]
pub(crate) struct UiElementIds {
    ids: HashMap<UiElementKey, Id>,
}

impl UiElementIds {
    /// The id of `key`'s element (a new one the first time).
    pub(crate) fn id(&mut self, key: UiElementKey) -> Id {
        self.ids.entry(key).or_insert_with(Id::new).clone()
    }

    /// Keeps the ids that `keep` says (the others' nodes are gone from their window's
    /// current revision): a node that comes back gets new ids, whose geometry is damaged.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&UiElementKey) -> bool) {
        self.ids.retain(|key, _| keep(key));
    }

    /// Drops the ids of `window`'s elements (unmapped).
    pub(crate) fn forget_window(&mut self, window: WindowId) {
        self.retain(|key| key.window != window);
    }

    /// How many ids are kept.
    pub(crate) fn len(&self) -> usize {
        self.ids.len()
    }
}
