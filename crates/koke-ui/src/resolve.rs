// SPDX-License-Identifier: GPL-3.0-or-later
//! What a window's tree is in one combination (m6-plan 3.59, 4.3a): which nodes are present
//! and their resolved styles.
//!
//! | Rule | |
//! |---|---|
//! | presence | a node is present when its `present` (none: every combination) holds the combination and its parent is present; an absent node's subtree is absent |
//! | layers | base, then the first case that holds, then hover (the pointer on the node), then pressed (a button held on it): each sets only the fields it has |
//! | inheritance | the text fields (family, size, weight, color, align, overflow, text shadows) come from the parent's resolved style when no layer sets them (text shadows set to none are none); the root's parent is [`Resolved::default`] |
//! | defaults | every other field unset takes m6-plan 4.3a's default |
//! | ranges | numbers are clamped to m6-plan 4.3's ranges |

use std::sync::Arc;

use crate::node::NodeId;
use crate::resolved::{Layer, LayoutStyle, Resolved};
use crate::state::Combination;
use crate::tree::Tree;
use crate::walked::{Layers, Walked};

/// The nodes the pointer is on and a button is held on (the app's, from the
/// [`HitTable`](crate::HitTable) before).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PointerState {
    /// The nodes whose hit shape the pointer is on.
    pub hovered: Vec<NodeId>,
    /// The nodes a button is held on.
    pub pressed: Vec<NodeId>,
}

/// One node of a [`Selection`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Selected<'a> {
    /// Its id.
    pub id: NodeId,
    /// Whether it is present in the combination.
    pub present: bool,
    /// Its resolved style (an absent node's too, as if it were present).
    pub style: &'a Resolved,
}

/// A node of a selection: its style is one of the selection's [`Styles`].
#[derive(Copy, Clone, Debug)]
struct Entry {
    id: NodeId,
    present: bool,
    style: u32,
}

/// A tree in one combination, with one pointer state: by node, in the tree's walk order.
/// A clone is the same selection, shared.
#[derive(Clone, Debug)]
pub struct Selection {
    chosen: Arc<Chosen>,
}

#[derive(Debug)]
struct Chosen {
    combination: Combination,
    pointer: PointerState,
    nodes: Vec<Entry>,
    styles: Styles,
    present: usize,
    walked: Arc<Walked>,
}

impl Selection {
    /// `tree` in `combination` (the table of [`crate::resolve`]).
    pub fn new(tree: &Tree, combination: Combination, pointer: &PointerState) -> Self {
        let walked = tree.walked();
        let holds: Vec<bool> = walked
            .masks()
            .iter()
            .map(|mask| mask.holds(combination))
            .collect();
        let first: Vec<Option<u8>> = walked
            .lists()
            .map(|whens| {
                let first = whens.iter().position(|&when| holds[when as usize])?;
                Some(u8::try_from(first).expect("a node has at most MAX_CASES cases"))
            })
            .collect();
        let mut nodes: Vec<Entry> = Vec::with_capacity(walked.nodes().len());
        let mut styles = Styles::with_capacity(walked.layered() + 1);
        let mut present_count = 0;
        for node in walked.nodes() {
            let parent = node.parent.map(|p| nodes[p as usize]);
            let overlay = walked.layers(node).map_or_else(Overlay::default, |layers| {
                let on = |nodes: &[NodeId]| nodes.contains(&node.id);
                Overlay([
                    layers.base(),
                    walked.case(layers, &first),
                    layers.hover().filter(|_| on(&pointer.hovered)),
                    layers.pressed().filter(|_| on(&pointer.pressed)),
                ])
            });
            let style = styles.resolve(&overlay, parent.map(|p| p.style));
            let present =
                parent.is_none_or(|p| p.present) && node.present.is_none_or(|m| holds[m as usize]);
            present_count += usize::from(present);
            nodes.push(Entry {
                id: node.id,
                present,
                style,
            });
        }
        Self {
            chosen: Arc::new(Chosen {
                combination,
                pointer: pointer.clone(),
                nodes,
                styles,
                present: present_count,
                walked: Arc::clone(walked),
            }),
        }
    }

    /// Whether it is what [`Self::new`] makes of `tree` in `combination` with `pointer`, so
    /// that it can be kept instead of made again: of that very tree (or a clone of it; an
    /// equal tree made apart is selected anew), in that combination, and with the pointer on
    /// the same nodes as far as their layers tell (the hovered nodes but those that have no
    /// hover layer, the pressed ones but those that have no pressed layer).
    pub fn is_of(&self, tree: &Tree, combination: Combination, pointer: &PointerState) -> bool {
        let chosen = &*self.chosen;
        let walked = &*chosen.walked;
        self.is_of_tree(tree)
            && chosen.combination == combination
            && reads_alike(
                walked,
                &chosen.pointer.hovered,
                &pointer.hovered,
                Layers::hover,
            )
            && reads_alike(
                walked,
                &chosen.pointer.pressed,
                &pointer.pressed,
                Layers::pressed,
            )
    }

    /// Whether it is of that very `tree` (or a clone of it).
    pub fn is_of_tree(&self, tree: &Tree) -> bool {
        Arc::ptr_eq(&self.chosen.walked, tree.walked())
    }

    /// The combination.
    pub fn combination(&self) -> Combination {
        self.chosen.combination
    }

    /// The node at `index` of the tree's walk.
    pub fn at(&self, index: usize) -> Option<Selected<'_>> {
        let chosen = &*self.chosen;
        chosen.nodes.get(index).map(|entry| Selected {
            id: entry.id,
            present: entry.present,
            style: chosen.styles.get(entry.style),
        })
    }

    /// The node of `id`.
    pub fn get(&self, id: NodeId) -> Option<Selected<'_>> {
        self.chosen
            .walked
            .index()
            .get(&id)
            .and_then(|&i| self.at(i))
    }

    /// How many nodes are present.
    pub fn present(&self) -> usize {
        self.chosen.present
    }

    /// Which of the selection's distinct styles ([`Self::layout_style`]) the node at `index`
    /// of the tree's walk has: nodes of one index have one style, so that what is made of
    /// each node's style can be shared.
    pub(crate) fn style_index(&self, index: usize) -> Option<usize> {
        self.chosen
            .nodes
            .get(index)
            .map(|entry| entry.style as usize)
    }

    /// The layout fields of the distinct style `index` (of [`Self::style_index`]).
    pub(crate) fn layout_style(&self, index: usize) -> &LayoutStyle {
        &self.chosen.styles.layout[index]
    }
}

/// Whether nodes `a` and nodes `b` differ only in nodes whose `layer` sets nothing.
fn reads_alike(
    walked: &Walked,
    a: &[NodeId],
    b: &[NodeId],
    layer: impl Fn(&Layers) -> Option<&Layer>,
) -> bool {
    let only = |of: &[NodeId], not: &[NodeId]| {
        of.iter()
            .filter(|id| !not.contains(id))
            .all(|&id| walked.layers_of(id).and_then(&layer).is_none())
    };
    only(a, b) && only(b, a)
}

/// Two selections are equal when they select the same nodes of the same styles, however
/// they share the styles.
impl PartialEq for Selection {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (&*self.chosen, &*other.chosen);
        a.combination == b.combination
            && a.nodes.len() == b.nodes.len()
            && (0..a.nodes.len()).all(|i| self.at(i) == other.at(i))
    }
}

/// The layers of a node that apply in a selection's combination and pointer state, each
/// setting something: of the base, the first case that holds, hover and pressed, the lowest
/// first.
#[derive(Default)]
struct Overlay<'a>([Option<&'a Layer>; 4]);

impl<'a> Overlay<'a> {
    fn layers(&self) -> impl Iterator<Item = &'a Layer> + '_ {
        self.0.iter().flatten().copied()
    }

    fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }

    fn sets_text(&self) -> bool {
        self.layers().any(Layer::sets_text)
    }
}

/// The distinct styles of a selection (C-16: the largest tree's are mostly nodes that set
/// nothing). A node whose layers set nothing resolves to its parent's text fields over the
/// defaults, which is the same for each parent of the same text fields: such styles are made
/// once per parent and shared by its children, and further down by every node that sets
/// nothing (that style's own text fields are its parent's), and by the children of a node
/// that sets no text field (its text fields are its parent's too).
#[derive(Clone, Debug)]
struct Styles {
    all: Vec<Resolved>,
    /// Of each of `all`: its layout fields.
    layout: Vec<LayoutStyle>,
    /// Of each of `all`: the style a child that sets nothing resolves to, once known.
    plain: Vec<Option<u32>>,
    /// The style a root that sets nothing resolves to, once known.
    root_plain: Option<u32>,
    /// The root's parent's.
    root: Resolved,
}

impl Styles {
    fn with_capacity(styles: usize) -> Self {
        Self {
            all: Vec::with_capacity(styles),
            layout: Vec::with_capacity(styles),
            plain: Vec::with_capacity(styles),
            root_plain: None,
            root: Resolved::default(),
        }
    }

    fn get(&self, index: u32) -> &Resolved {
        &self.all[index as usize]
    }

    /// The style of a node whose layers that apply are `overlay`, its parent's style
    /// `parent` (`None`: the root, whose parent is [`Resolved::default`]).
    fn resolve(&mut self, overlay: &Overlay<'_>, parent: Option<u32>) -> u32 {
        if overlay.is_empty() {
            return self.plain(parent);
        }
        let plain = self.plain_of(parent).filter(|_| !overlay.sets_text());
        let resolved = Resolved::over(overlay.layers(), self.parent(parent));
        self.push(resolved, plain)
    }

    /// The style of a node whose layers set nothing, under `parent` (as [`Self::resolve`]).
    fn plain(&mut self, parent: Option<u32>) -> u32 {
        if let Some(plain) = self.plain_of(parent) {
            return plain;
        }
        let resolved = Resolved::over(std::iter::empty(), self.parent(parent));
        let index = self.push(resolved, None);
        self.plain[index as usize] = Some(index);
        match parent {
            Some(p) => self.plain[p as usize] = Some(index),
            None => self.root_plain = Some(index),
        }
        index
    }

    fn plain_of(&self, parent: Option<u32>) -> Option<u32> {
        match parent {
            Some(p) => self.plain[p as usize],
            None => self.root_plain,
        }
    }

    fn parent(&self, parent: Option<u32>) -> &Resolved {
        parent.map_or(&self.root, |p| self.get(p))
    }

    fn push(&mut self, resolved: Resolved, plain: Option<u32>) -> u32 {
        let index = u32::try_from(self.all.len()).expect("a style per node at most");
        self.layout.push(LayoutStyle::of(&resolved));
        self.all.push(resolved);
        self.plain.push(plain);
        index
    }
}
