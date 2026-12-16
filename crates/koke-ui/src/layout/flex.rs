// SPDX-License-Identifier: GPL-3.0-or-later
//! A tree of flex boxes and leaves that taffy's flexbox lays out, with a cache that keeps
//! every size a layout asks of a node (the user's answer J-4253; m6-plan 5 U5's C3-4 note).
//!
//! taffy's own tree keeps one size per kind of request (nine slots a node): a column asks its
//! child for sizes with its parent's width known and not, which share a slot, so each level
//! computed its child about twice as often as the level above (67 ms for 16 nested columns).
//! Here a node keeps every size asked of it in the one layout, keyed by what its layout reads:
//!
//! | Part of a request | Read when |
//! |---|---|
//! | the known sizes, the run mode | always |
//! | the room in an axis | the size in that axis is not known, and the node is a box or a leaf whose measure reads its room in that axis ([`Leaf::reads_room`]) |
//! | min- or max-content room in an axis | the room is read and its subtree has a leaf that reads its room in that axis, a child with a min or max size, or wraps |
//! | the axis asked for | a box whose width is known or may come from its style (a size, a min and a max, an aspect ratio) |
//! | the parent's size | the node's own style has a percentage (size, min, max, margin, padding, border) |
//! | the sizing mode | the node has a size (or, a leaf, a min or max size or an aspect ratio) |
//!
//! Each row is read off taffy 0.12.1's flexbox and leaf algorithms (pinned with `=`): a known
//! size replaces the room in its axis (`determine_available_space`; the leaf's room), a leaf's
//! room reaches only its measure, a box reads the axis asked for only to answer a width it
//! knows at once, and a box's min- and max-content passes take the same path but for wrapping
//! and the bounds its children clamp their room by (J-5993). The tests lay random trees
//! out with and without the cache and compare every box. (taffy's own cache does change some:
//! it shares a size between requests that differ in the parent's height, the axis or the
//! sizing mode.) A final layout (which places the children) keeps only its newest, as taffy's
//! does.

use taffy::prelude::{
    AvailableSpace, Display, FlexWrap, Layout as Placed, NodeId as FlexId, Size, Style,
};
use taffy::{
    CacheTree, LayoutFlexboxContainer, LayoutInput, LayoutOutput, LayoutPartialTree, RequestedAxis,
    RunMode, SizingMode, TraversePartialTree, compute_cached_layout, compute_flexbox_layout,
    compute_hidden_layout, compute_leaf_layout, compute_root_layout,
};

/// What a node with no children holds: it measures itself.
pub(crate) trait Leaf {
    /// Its size, `known` where it is known, in `room`.
    fn measure(&self, known: Size<Option<f32>>, room: Size<AvailableSpace>) -> Size<f32>;
    /// In which axes its measure reads `room` at all (a text that may shrink: across), and so
    /// may differ between min- and max-content room there.
    fn reads_room(&self) -> Size<bool>;
}

/// What a node's layout reads besides its known sizes and its run mode.
#[derive(Copy, Clone, Debug)]
struct Reads {
    parent_size: bool,
    sizing_mode: bool,
    /// The room in each axis (where the size is not known).
    room: Size<bool>,
    /// Whether min- and max-content room differ in each axis (where the room is read).
    content_room: Size<bool>,
    /// Whether the axis asked for is read even with no width known (a width of its style).
    axis: bool,
}

impl Default for Reads {
    fn default() -> Self {
        Self {
            parent_size: false,
            sizing_mode: false,
            room: Size {
                width: true,
                height: true,
            },
            content_room: Size {
                width: true,
                height: true,
            },
            axis: true,
        }
    }
}

struct FlexNode<L> {
    style: Style,
    leaf: L,
    children: Vec<usize>,
    reads: Reads,
    placed: Placed,
    sizes: Vec<(LayoutInput, Size<f32>)>,
    last: Option<(LayoutInput, LayoutOutput)>,
}

/// A tree laid out once: nodes added parent first, then [`FlexTree::compute`].
pub(crate) struct FlexTree<L> {
    nodes: Vec<FlexNode<L>>,
    #[cfg(test)]
    computed: usize,
    /// Takes nothing from the cache: what the cache must not change.
    #[cfg(test)]
    uncached: bool,
}

impl<L: Leaf> FlexTree<L> {
    /// An empty tree with room for `nodes`.
    pub(crate) fn with_capacity(nodes: usize) -> Self {
        Self {
            nodes: Vec::with_capacity(nodes),
            #[cfg(test)]
            computed: 0,
            #[cfg(test)]
            uncached: false,
        }
    }

    /// Adds a node of `style` (a flex container, or a leaf of `leaf` while it has no
    /// children) under `parent`, a node added before; the first node is the root. Its index.
    pub(crate) fn add(&mut self, style: Style, leaf: L, parent: Option<usize>) -> usize {
        let index = self.nodes.len();
        debug_assert!(parent.is_none_or(|p| p < index), "a parent comes first");
        debug_assert_eq!(style.display, Display::Flex, "flex boxes only");
        self.nodes.push(FlexNode {
            style,
            leaf,
            children: Vec::new(),
            reads: Reads::default(),
            placed: Placed::new(),
            sizes: Vec::new(),
            last: None,
        });
        if let Some(parent) = parent {
            self.nodes[parent].children.push(index);
        }
        index
    }

    /// Lays the tree out from its root in `room`.
    pub(crate) fn compute(&mut self, room: Size<AvailableSpace>) {
        if self.nodes.is_empty() {
            return;
        }
        self.find_reads();
        compute_root_layout(self, FlexId::from(0usize), room);
    }

    /// Where the node of `index` was placed in its parent, and its size.
    pub(crate) fn placed(&self, index: usize) -> &Placed {
        &self.nodes[index].placed
    }

    /// How many times a node's layout was computed (not taken from the cache).
    #[cfg(test)]
    pub(crate) fn computed(&self) -> usize {
        self.computed
    }

    /// The same tree that takes nothing from its cache.
    #[cfg(test)]
    pub(crate) fn uncached(nodes: usize) -> Self {
        Self {
            uncached: true,
            ..Self::with_capacity(nodes)
        }
    }

    /// The table of [`crate::layout::flex`], children before their parents.
    fn find_reads(&mut self) {
        for index in (0..self.nodes.len()).rev() {
            let node = &self.nodes[index];
            let style = &node.style;
            let leaf = node.children.is_empty();
            let sized = !style.size.width.is_auto() || !style.size.height.is_auto();
            let bounded = |s: &Style| {
                !(s.min_size.width.is_auto()
                    && s.min_size.height.is_auto()
                    && s.max_size.width.is_auto()
                    && s.max_size.height.is_auto())
            };
            let (room, content_room) = if leaf {
                let room = node.leaf.reads_room();
                (room, room)
            } else {
                let wraps = style.flex_wrap != FlexWrap::NoWrap;
                let in_axis = |axis: fn(Size<bool>) -> bool| {
                    wraps
                        || node.children.iter().any(|&c| {
                            let child = &self.nodes[c];
                            axis(child.reads.content_room) || bounded(&child.style)
                        })
                };
                let room = Size {
                    width: true,
                    height: true,
                };
                let content_room = Size {
                    width: in_axis(|r| r.width),
                    height: in_axis(|r| r.height),
                };
                (room, content_room)
            };
            let styled_width = !style.size.width.is_auto()
                || !(style.min_size.width.is_auto() || style.max_size.width.is_auto())
                || style.aspect_ratio.is_some();
            let reads = Reads {
                parent_size: has_percentage(style),
                sizing_mode: sized || (leaf && (bounded(style) || style.aspect_ratio.is_some())),
                room,
                content_room,
                axis: !leaf && styled_width,
            };
            self.nodes[index].reads = reads;
        }
    }
}

fn has_percentage(s: &Style) -> bool {
    let dimensions = [
        s.size.width,
        s.size.height,
        s.min_size.width,
        s.min_size.height,
        s.max_size.width,
        s.max_size.height,
    ];
    let margins = [s.margin.left, s.margin.right, s.margin.top, s.margin.bottom];
    let insides = [
        s.padding.left,
        s.padding.right,
        s.padding.top,
        s.padding.bottom,
        s.border.left,
        s.border.right,
        s.border.top,
        s.border.bottom,
    ];
    dimensions.iter().any(|d| d.into_raw().uses_percentage())
        || margins.iter().any(|m| m.into_raw().uses_percentage())
        || insides.iter().any(|p| p.into_raw().uses_percentage())
}

/// `input` as a node that reads only `reads` sees it (a leaf reads no axis).
fn key(input: &LayoutInput, reads: Reads, leaf: bool) -> LayoutInput {
    let mut key = *input;
    if !reads.parent_size {
        key.parent_size = Size::NONE;
    }
    if !reads.sizing_mode {
        key.sizing_mode = SizingMode::InherentSize;
    }
    if leaf || !(reads.axis || input.known_dimensions.width.is_some()) {
        key.axis = RequestedAxis::Both;
    }
    let room = |room, known: Option<f32>, read: bool, content: bool| match room {
        _ if known.is_some() || !read => AvailableSpace::MaxContent,
        AvailableSpace::MinContent if !content => AvailableSpace::MaxContent,
        room => room,
    };
    key.available_space = Size {
        width: room(
            input.available_space.width,
            input.known_dimensions.width,
            reads.room.width,
            reads.content_room.width,
        ),
        height: room(
            input.available_space.height,
            input.known_dimensions.height,
            reads.room.height,
            reads.content_room.height,
        ),
    };
    key
}

/// The children of a node, as taffy names them.
pub(crate) struct Children<'a>(std::slice::Iter<'a, usize>);

impl Iterator for Children<'_> {
    type Item = FlexId;

    fn next(&mut self) -> Option<FlexId> {
        self.0.next().map(|&c| FlexId::from(c))
    }
}

impl<L> TraversePartialTree for FlexTree<L> {
    type ChildIter<'a>
        = Children<'a>
    where
        Self: 'a;

    fn child_ids(&self, parent: FlexId) -> Children<'_> {
        Children(self.nodes[usize::from(parent)].children.iter())
    }

    fn child_count(&self, parent: FlexId) -> usize {
        self.nodes[usize::from(parent)].children.len()
    }

    fn get_child_id(&self, parent: FlexId, index: usize) -> FlexId {
        FlexId::from(self.nodes[usize::from(parent)].children[index])
    }
}

impl<L: Leaf> LayoutPartialTree for FlexTree<L> {
    type CoreContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type CustomIdent = String;

    fn get_core_container_style(&self, node: FlexId) -> &Style {
        &self.nodes[usize::from(node)].style
    }

    fn set_unrounded_layout(&mut self, node: FlexId, layout: &Placed) {
        self.nodes[usize::from(node)].placed = *layout;
    }

    fn compute_child_layout(&mut self, node: FlexId, inputs: LayoutInput) -> LayoutOutput {
        if inputs.run_mode == RunMode::PerformHiddenLayout {
            return compute_hidden_layout(self, node);
        }
        compute_cached_layout(self, node, inputs, |tree, node, inputs| {
            #[cfg(test)]
            {
                tree.computed += 1;
            }
            let n = &tree.nodes[usize::from(node)];
            if n.children.is_empty() {
                compute_leaf_layout(
                    inputs,
                    &n.style,
                    |_, _| 0.0,
                    |known, room| n.leaf.measure(known, room),
                )
            } else {
                compute_flexbox_layout(tree, node, inputs)
            }
        })
    }
}

impl<L: Leaf> LayoutFlexboxContainer for FlexTree<L> {
    type FlexboxContainerStyle<'a>
        = &'a Style
    where
        Self: 'a;
    type FlexboxItemStyle<'a>
        = &'a Style
    where
        Self: 'a;

    fn get_flexbox_container_style(&self, node: FlexId) -> &Style {
        &self.nodes[usize::from(node)].style
    }

    fn get_flexbox_child_style(&self, child: FlexId) -> &Style {
        &self.nodes[usize::from(child)].style
    }
}

impl<L> CacheTree for FlexTree<L> {
    fn cache_get(&self, node: FlexId, input: &LayoutInput) -> Option<LayoutOutput> {
        #[cfg(test)]
        if self.uncached {
            return None;
        }
        let n = &self.nodes[usize::from(node)];
        match input.run_mode {
            RunMode::PerformLayout => n.last.filter(|(k, _)| k == input).map(|(_, out)| out),
            RunMode::ComputeSize => {
                let key = key(input, n.reads, n.children.is_empty());
                n.sizes
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, size)| LayoutOutput::from_outer_size(*size))
            }
            RunMode::PerformHiddenLayout => None,
        }
    }

    fn cache_store(&mut self, node: FlexId, input: &LayoutInput, output: LayoutOutput) {
        let n = &mut self.nodes[usize::from(node)];
        match input.run_mode {
            RunMode::PerformLayout => n.last = Some((*input, output)),
            RunMode::ComputeSize => {
                let key = key(input, n.reads, n.children.is_empty());
                n.sizes.push((key, output.size));
            }
            RunMode::PerformHiddenLayout => {}
        }
    }

    fn cache_clear(&mut self, node: FlexId) {
        let n = &mut self.nodes[usize::from(node)];
        n.sizes.clear();
        n.last = None;
    }
}

#[cfg(test)]
mod tests;
