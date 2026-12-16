// SPDX-License-Identifier: GPL-3.0-or-later
//! What a tree holds in a combination before it is selected (m7-plan C16-2): a walk of its
//! `present` markers alone, no style resolved, so that the main loop counts a decoration
//! against its budget and knows where its layout runs while the layout worker builds it.

use crate::layout::Place;
use crate::limits::LAYOUT_COST_DEPTH;
use crate::state::Combination;
use crate::tree::Tree;

/// How many nodes of a tree are present in a combination, what their layout costs and where
/// the tree is built: the [`Selection::present`](crate::Selection::present) and the
/// [`LayoutInput::cost`](crate::LayoutInput::cost) of the tree in that combination, whatever
/// the pointer, and its [`LayoutInput::place`](crate::LayoutInput::place), but the worker for a
/// tree of more than [`SYNC_LAYOUT_NODES`](crate::limits::SYNC_LAYOUT_NODES) nodes (its
/// selection resolves every node, present or not: CX1-4).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Presence {
    /// The present nodes.
    pub present: usize,
    /// Their layout's cost (each node its depth up to
    /// [`LAYOUT_COST_DEPTH`](crate::limits::LAYOUT_COST_DEPTH)), which
    /// [`SYNC_LAYOUT_COST`](crate::limits::SYNC_LAYOUT_COST) bounds in the frame.
    pub cost: usize,
    /// Where the tree is built (selected, laid out, its declared motion read).
    pub place: Place,
}

/// [`Presence`] of `tree` in `combination`.
pub fn presence(tree: &Tree, combination: Combination) -> Presence {
    let walked = tree.walked();
    let holds: Vec<bool> = walked
        .masks()
        .iter()
        .map(|mask| mask.holds(combination))
        .collect();
    let mut present_at: Vec<bool> = Vec::with_capacity(walked.nodes().len());
    let (mut present, mut cost) = (0, 0);
    for node in walked.nodes() {
        let here = node.parent.is_none_or(|p| present_at[p as usize])
            && node.present.is_none_or(|m| holds[m as usize]);
        present_at.push(here);
        if here {
            present += 1;
            cost += (node.depth as usize).min(LAYOUT_COST_DEPTH);
        }
    }
    Presence {
        present,
        cost,
        place: Place::of_tree(tree.len(), present, cost),
    }
}
