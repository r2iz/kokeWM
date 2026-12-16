// SPDX-License-Identifier: GPL-3.0-or-later
//! One window's decoration at rest, built from its inputs in one pure call (m7-plan C16-2,
//! 4.1): the steps of [`crate`] from the selection to the hit table, and every present node's
//! [`Look`] at rest (what its motion moves to). It reads nothing but its inputs and is
//! `Send`, so that the layout worker builds what the main loop would.

use std::cell::RefCell;
use std::collections::BTreeMap;

use crate::hit::HitTable;
use crate::layout::{Layout, LayoutInput, TextMeasure, WindowSize, layout};
use crate::node::NodeId;
use crate::resolve::{PointerState, Selection};
use crate::scene::{Animator, Look, UiScene};
use crate::state::{Combination, WindowFacts};
use crate::tree::Tree;

/// A window's decoration at rest: what [`build`] makes.
#[derive(Clone, Debug)]
pub struct Built {
    /// The tree in its combination with the pointer's nodes.
    pub selection: Selection,
    /// Its boxes.
    pub layout: Layout,
    /// What to draw with no motion.
    pub scene: UiScene,
    /// Its hit shapes.
    pub hits: HitTable,
    /// Every node the scene composes (present, under a drawn parent, not the client area),
    /// its look at rest: what the node's motion moves to.
    pub looks: BTreeMap<NodeId, Look>,
}

/// `tree` in `combination` with the pointer on `pointer`'s nodes, for a window of `size`
/// whose facts are `facts`, its texts measured by `measure`, at rest.
pub fn build(
    tree: &Tree,
    combination: Combination,
    pointer: &PointerState,
    facts: &WindowFacts<'_>,
    size: WindowSize,
    measure: &dyn TextMeasure,
) -> Built {
    let selection = Selection::new(tree, combination, pointer);
    build_from(tree, selection, facts, size, measure)
}

/// [`build`] from a `selection` of `tree` made before (one that
/// [`is_of`](Selection::is_of) the inputs, kept instead of made again).
pub fn build_from(
    tree: &Tree,
    selection: Selection,
    facts: &WindowFacts<'_>,
    size: WindowSize,
    measure: &dyn TextMeasure,
) -> Built {
    debug_assert!(selection.is_of_tree(tree), "a selection of this tree");
    let input = LayoutInput::new(tree, &selection, facts, size, measure);
    let laid = layout(&input);
    drop(input);
    let recorder = Recorder::default();
    let scene = UiScene::new(tree, &selection, &laid, facts, &recorder);
    let hits = HitTable::new(tree, &selection, &laid);
    Built {
        selection,
        layout: laid,
        scene,
        hits,
        looks: recorder.looks.into_inner(),
    }
}

/// Leaves every node at rest and keeps the looks the scene asked for.
#[derive(Default)]
struct Recorder {
    looks: RefCell<BTreeMap<NodeId, Look>>,
}

impl Animator for Recorder {
    fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
        self.looks.borrow_mut().insert(node, target.clone());
        None
    }
}
