// SPDX-License-Identifier: GPL-3.0-or-later
//! A checked tree's nodes in its walk's order, flattened once when the tree is made, for the
//! steps every relayout takes ([`crate::Selection`], [`crate::LayoutInput`]): so that they read
//! a few compact rows instead of walking the nodes (m6-plan C-16: the largest tree's relayout
//! within a loop's budget).
//!
//! | Of each node | |
//! |---|---|
//! | its id, its parent's place, its depth (the root's is 1) | the walk's |
//! | the combinations it is in | its `present`, one of the tree's distinct masks |
//! | its layers (style, hover, pressed, cases), when any sets something | `None`: nothing to overlay in any combination or pointer state |
//! | what it is, a text's [`Text`] | its content |
//!
//! A layer that sets nothing is kept as none, a case's `when` is one of the tree's distinct
//! masks, and a node's whens, in order, are one of the tree's distinct lists of whens: so that
//! a selection tells which masks hold and which case of each list holds first once, and then
//! reads only the layers it overlays (C-16, J-5007: trees whose every node sets its own style
//! and has cases).

use std::collections::HashMap;

use crate::node::{Content, Node, NodeId, Text};
use crate::resolved::Layer;
use crate::state::Mask;
use crate::tree::walk;

/// A tree's nodes, flattened.
#[derive(Clone, Debug)]
pub(crate) struct Walked {
    nodes: Vec<WalkedNode>,
    layers: Vec<Layers>,
    masks: Vec<Mask>,
    whens: Vec<u32>,
    lists: Vec<(u32, u32)>,
    cases: Vec<Option<Layer>>,
    texts: Vec<Text>,
    index: HashMap<NodeId, usize>,
}

/// One node of [`Walked`].
#[derive(Copy, Clone, Debug)]
pub(crate) struct WalkedNode {
    /// Its id.
    pub(crate) id: NodeId,
    /// Its parent's place in the walk; `None`: the root.
    pub(crate) parent: Option<u32>,
    /// 1 for the root.
    pub(crate) depth: u32,
    /// The combinations it is in, of [`Walked::masks`]; `None`: every one.
    pub(crate) present: Option<u32>,
    layers: Option<u32>,
    /// What it is.
    pub(crate) content: WalkedContent,
}

/// What a node is, as a layout reads it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum WalkedContent {
    /// A box.
    Box,
    /// A text, of [`Walked::text`].
    Text(u32),
    /// A declared image.
    Image,
    /// The client area.
    ClientArea,
    /// A built-in glyph.
    Icon,
    /// The window's app icon.
    WindowAppIcon,
}

/// A node's layers, each `None` when it sets nothing.
#[derive(Clone, Debug)]
pub(crate) struct Layers {
    base: Option<Layer>,
    hover: Option<Layer>,
    pressed: Option<Layer>,
    /// Where its cases' layers start in [`Walked`]'s cases.
    cases: u32,
    /// Its cases' whens, of [`Walked::lists`]; `None`: it has no case.
    list: Option<u32>,
}

impl Layers {
    /// The base layer, if it sets something.
    pub(crate) fn base(&self) -> Option<&Layer> {
        self.base.as_ref()
    }

    /// The hover layer, if it sets something.
    pub(crate) fn hover(&self) -> Option<&Layer> {
        self.hover.as_ref()
    }

    /// The pressed layer, if it sets something.
    pub(crate) fn pressed(&self) -> Option<&Layer> {
        self.pressed.as_ref()
    }
}

impl Walked {
    /// The nodes of the tree of `root`, whose ids are those of the tree's check.
    pub(crate) fn of(root: &Node) -> Self {
        let mut walked = Self {
            nodes: Vec::new(),
            layers: Vec::new(),
            masks: Vec::new(),
            whens: Vec::new(),
            lists: Vec::new(),
            cases: Vec::new(),
            texts: Vec::new(),
            index: HashMap::new(),
        };
        let mut masks = HashMap::new();
        let mut lists = HashMap::new();
        for visit in walk(root) {
            let node = visit.node;
            let present = node.present.map(|mask| walked.mask(&mut masks, mask));
            let layers = has_layers(node).then(|| {
                let cases = count(walked.cases.len());
                let whens: Vec<u32> = node
                    .cases
                    .iter()
                    .map(|case| walked.mask(&mut masks, case.when))
                    .collect();
                let list = (!whens.is_empty()).then(|| walked.list(&mut lists, whens));
                walked
                    .cases
                    .extend(node.cases.iter().map(|case| Layer::of(&case.style)));
                let layers = Layers {
                    base: Layer::of(&node.style),
                    hover: Layer::of(&node.hover),
                    pressed: Layer::of(&node.pressed),
                    cases,
                    list,
                };
                walked.layers.push(layers);
                index(walked.layers.len())
            });
            let content = match &node.content {
                Content::Box => WalkedContent::Box,
                Content::Text(text) => {
                    walked.texts.push(text.clone());
                    WalkedContent::Text(index(walked.texts.len()))
                }
                Content::Image(_) => WalkedContent::Image,
                Content::ClientArea => WalkedContent::ClientArea,
                Content::Icon(_) => WalkedContent::Icon,
                Content::WindowAppIcon => WalkedContent::WindowAppIcon,
            };
            walked.index.insert(node.id, visit.index);
            walked.nodes.push(WalkedNode {
                id: node.id,
                parent: visit.parent.map(|p| index(p + 1)),
                depth: u32::try_from(visit.depth).unwrap_or(u32::MAX),
                present,
                layers,
                content,
            });
        }
        walked
    }

    /// `mask`'s place among the tree's distinct masks.
    fn mask(&mut self, places: &mut HashMap<Mask, u32>, mask: Mask) -> u32 {
        *places.entry(mask).or_insert_with(|| {
            self.masks.push(mask);
            index(self.masks.len())
        })
    }

    /// `whens`' place among the tree's distinct lists of whens.
    fn list(&mut self, places: &mut HashMap<Vec<u32>, u32>, whens: Vec<u32>) -> u32 {
        if let Some(&place) = places.get(&whens) {
            return place;
        }
        let from = count(self.whens.len());
        self.whens.extend(&whens);
        self.lists.push((from, count(self.whens.len())));
        let place = index(self.lists.len());
        places.insert(whens, place);
        place
    }

    /// The nodes, in the walk's order.
    pub(crate) fn nodes(&self) -> &[WalkedNode] {
        &self.nodes
    }

    /// How many nodes have layers that set something.
    pub(crate) fn layered(&self) -> usize {
        self.layers.len()
    }

    /// The tree's distinct masks (of nodes' `present` and cases' `when`).
    pub(crate) fn masks(&self) -> &[Mask] {
        &self.masks
    }

    /// Each node's place in the walk, by its id.
    pub(crate) fn index(&self) -> &HashMap<NodeId, usize> {
        &self.index
    }

    /// The layers of `node`; `None`: none sets anything.
    pub(crate) fn layers(&self, node: &WalkedNode) -> Option<&Layers> {
        node.layers.map(|i| &self.layers[i as usize])
    }

    /// The layers of the node of `id`; `None`: none sets anything, or no node is of `id`.
    pub(crate) fn layers_of(&self, id: NodeId) -> Option<&Layers> {
        self.index
            .get(&id)
            .and_then(|&i| self.layers(&self.nodes[i]))
    }

    /// The tree's distinct lists of whens (of [`Self::masks`]): a node's cases' whens, in
    /// order.
    pub(crate) fn lists(&self) -> impl Iterator<Item = &[u32]> {
        self.lists
            .iter()
            .map(|&(from, to)| &self.whens[from as usize..to as usize])
    }

    /// The layer of the case of `layers` that holds first, if it sets something: `first`
    /// tells, of each of [`Self::lists`], which case of it holds first.
    pub(crate) fn case(&self, layers: &Layers, first: &[Option<u8>]) -> Option<&Layer> {
        let first = first[layers.list? as usize]?;
        self.cases[layers.cases as usize + usize::from(first)].as_ref()
    }

    /// The text of [`WalkedContent::Text`] `index`.
    pub(crate) fn text(&self, index: u32) -> &Text {
        &self.texts[index as usize]
    }
}

/// Whether any of the node's layers sets something.
fn has_layers(node: &Node) -> bool {
    !node.cases.is_empty()
        || !node.style.sets_nothing()
        || !node.hover.sets_nothing()
        || !node.pressed.sets_nothing()
}

/// The place of the last of `len` rows (a tree has at most [`crate::limits::MAX_NODES`]
/// nodes, each of at most [`crate::limits::MAX_CASES`] cases).
fn index(len: usize) -> u32 {
    count(len - 1)
}

fn count(len: usize) -> u32 {
    u32::try_from(len).expect("a tree's rows fit a u32")
}
