// SPDX-License-Identifier: GPL-3.0-or-later
//! Changes to a tree (m6-plan 4.3, 4.3a): a patch's operations apply in order, all or none.
//! An operation that names an id the tree does not have is passed over, what it brings too
//! (ADR-022 decision 17). Each other one is checked as it applies (ADR-031 decision 8; the
//! rules of K1's `KP/ui/patch.rs`): after it, the tree is at most [`MAX_DEPTH`] deep and of
//! at most [`MAX_NODES`] nodes, and what it brings passes the checks of its parts alone
//! ([`Tree::new`]'s table, node by node). What only the whole tree shows (an id twice across
//! it, the client area and `present` over it, the tree's text, its backdrop nodes) is
//! checked of the tree after the last operation ([`Tree::new`]).
//!
//! | Operation | Refused ([`TreeError`]) when | Else |
//! |---|---|---|
//! | any | over [`MAX_OPS`] operations | |
//! | [`Op::Replace`] | the tree after it past [`MAX_DEPTH`] or [`MAX_NODES`]; its subtree's nodes (an id 0 or twice in it, children of no box, texts, cases, masks, styles) | the subtree whose root has its id (the root's too) |
//! | [`Op::Insert`] | its parent is no box; as [`Op::Replace`] | among the parent's children, at its index or last |
//! | [`Op::Remove`] | it names the root | the subtree goes |
//! | [`Op::SetStyle`] | the style (its numbers, font name, stops, shadows) | the state's style, whole |
//! | [`Op::SetText`] | the node is no text; a literal over [`MAX_LITERAL`](crate::limits::MAX_LITERAL) bytes | its text |
//! | [`Op::SetInsets`] | a window's patch; the cases (their count, masks, atoms) | the insets and their cases, both |
//! | [`Op::SetMotion`] | | the node's tracks, whole |
//! | [`Op::UpdateNode`] | it has children; it is no box and the node has children; the node's own fields | the node's own fields; its children stay |
//!
//! A window's tree is its slot's tree and the window's diff ([`Instance`]): the diff names
//! the slot tree's ids and replaces the window's diff before it whole.

use std::sync::Arc;

use crate::limits::{MAX_DEPTH, MAX_NODES, MAX_OPS};
use crate::motion::Motion;
use crate::node::{Content, Node, NodeId, Text};
use crate::style::Style;
use crate::tree::{Decoration, Insets, InsetsCase, Parts, Tree, TreeError};

/// Which of a node's styles an [`Op::SetStyle`] sets.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum StyleState {
    /// The base.
    Base,
    /// The hover override.
    Hover,
    /// The pressed override.
    Pressed,
}

/// One operation of a patch.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// The subtree whose root has this node's id.
    Replace(Node),
    /// A node among a box's children.
    Insert {
        /// The box.
        parent: NodeId,
        /// Among its children; past the end: last.
        index: u32,
        /// The node.
        node: Node,
    },
    /// A node and its subtree go.
    Remove(NodeId),
    /// One of a node's styles, whole (an empty style: none).
    SetStyle {
        /// The node.
        id: NodeId,
        /// Which.
        state: StyleState,
        /// The style.
        style: Style,
    },
    /// A text node's text.
    SetText {
        /// The node.
        id: NodeId,
        /// The text.
        text: Text,
    },
    /// The insets and their cases, both (a slot's patch only).
    SetInsets {
        /// The insets.
        insets: Insets,
        /// Their cases.
        cases: Vec<InsetsCase>,
    },
    /// A node's tracks, whole.
    SetMotion {
        /// The node.
        id: NodeId,
        /// `None`: none.
        motion: Option<Motion>,
    },
    /// A node's own fields, whole, by its id; its children stay.
    UpdateNode(Node),
}

/// Whose tree a patch changes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// A slot's.
    Slot,
    /// A window's, as a diff from its slot's.
    Window,
}

impl Tree {
    /// The tree after `ops` (the table of [`crate::patch`]); `self` does not change.
    pub fn patched(&self, ops: &[Op], target: Target) -> Result<Tree, TreeError> {
        if ops.len() > MAX_OPS {
            return Err(TreeError::TooManyOps(ops.len()));
        }
        let mut patched = Patched {
            decoration: self.decoration().clone(),
            nodes: self.len(),
            parts: Parts::of(self.space()),
        };
        for op in ops {
            patched.operate(op, target)?;
        }
        Tree::new(patched.decoration)
    }
}

/// A tree on the way through a patch: in its caps after every operation.
struct Patched<'a> {
    decoration: Decoration,
    /// Its nodes.
    nodes: usize,
    parts: Parts<'a>,
}

impl Patched<'_> {
    fn operate(&mut self, op: &Op, target: Target) -> Result<(), TreeError> {
        let Self {
            decoration,
            nodes,
            parts,
        } = self;
        let root = &mut decoration.root;
        match op {
            Op::Replace(node) => {
                if let Some((found, depth)) = find(root, node.id) {
                    *nodes = placed(node, depth, *nodes - size(found).nodes)?;
                    parts.subtree(node)?;
                    *found = node.clone();
                }
            }
            Op::Insert {
                parent,
                index,
                node,
            } => {
                if let Some((found, depth)) = find(root, *parent) {
                    if found.content != Content::Box {
                        return Err(TreeError::ChildrenOfLeaf(*parent));
                    }
                    *nodes = placed(node, depth + 1, *nodes)?;
                    parts.subtree(node)?;
                    let at = usize::try_from(*index)
                        .unwrap_or(usize::MAX)
                        .min(found.children.len());
                    found.children.insert(at, node.clone());
                }
            }
            Op::Remove(id) => {
                if root.id == *id {
                    return Err(TreeError::RootRemoved);
                }
                if let Some(gone) = remove(root, *id) {
                    *nodes -= size(&gone).nodes;
                }
            }
            Op::SetStyle { id, state, style } => {
                if let Some((found, _)) = find(root, *id) {
                    parts.style(style)?;
                    *match state {
                        StyleState::Base => &mut found.style,
                        StyleState::Hover => &mut found.hover,
                        StyleState::Pressed => &mut found.pressed,
                    } = style.clone();
                }
            }
            Op::SetText { id, text } => {
                if let Some((found, _)) = find(root, *id) {
                    if !matches!(found.content, Content::Text(_)) {
                        return Err(TreeError::TextOfAnotherNode(*id));
                    }
                    parts.text(text)?;
                    found.content = Content::Text(text.clone());
                }
            }
            Op::SetInsets { insets, cases } => {
                if target == Target::Window {
                    return Err(TreeError::InsetsOfWindow);
                }
                parts.insets_cases(cases)?;
                decoration.insets = *insets;
                decoration.insets_cases = cases.clone();
            }
            Op::SetMotion { id, motion } => {
                if let Some((found, _)) = find(root, *id) {
                    found.motion = motion.clone();
                }
            }
            Op::UpdateNode(node) => {
                if !node.children.is_empty() {
                    return Err(TreeError::UpdateWithChildren);
                }
                if let Some((found, _)) = find(root, node.id) {
                    if !found.children.is_empty() && node.content != Content::Box {
                        return Err(TreeError::ChildrenOfLeaf(node.id));
                    }
                    parts.node(node)?;
                    let children = std::mem::take(&mut found.children);
                    *found = Node {
                        children,
                        ..node.clone()
                    };
                }
            }
        }
        Ok(())
    }
}

/// How deep a subtree goes (its root at depth 1) and how many nodes it has, each counted
/// to one past its cap at most.
#[derive(Copy, Clone)]
struct Size {
    depth: usize,
    nodes: usize,
}

/// The size of `node`'s subtree, walked without recursion: a subtree an operation brings
/// may be deeper than the tree's cap.
fn size(node: &Node) -> Size {
    let mut size = Size { depth: 1, nodes: 1 };
    let mut path = vec![node.children.iter()];
    while size.depth <= MAX_DEPTH && size.nodes <= MAX_NODES {
        let Some(children) = path.last_mut() else {
            break;
        };
        match children.next() {
            Some(child) => {
                size.nodes += 1;
                path.push(child.children.iter());
                size.depth = size.depth.max(path.len());
            }
            None => {
                path.pop();
            }
        }
    }
    size
}

/// The nodes of the tree after `node`'s subtree goes in at `depth` beside `others` nodes,
/// if the tree stays in its caps.
fn placed(node: &Node, depth: usize, others: usize) -> Result<usize, TreeError> {
    let size = size(node);
    if depth - 1 + size.depth > MAX_DEPTH {
        return Err(TreeError::TooDeep);
    }
    let nodes = others + size.nodes;
    if nodes > MAX_NODES {
        return Err(TreeError::TooManyNodes(nodes));
    }
    Ok(nodes)
}

/// The way from `root` to the first node of `id` (depth first): the index of each child
/// taken.
fn path_to(root: &Node, id: NodeId) -> Option<Vec<usize>> {
    if root.id == id {
        return Some(Vec::new());
    }
    let mut path = Vec::new();
    let mut stack = vec![root.children.iter().enumerate()];
    while let Some(children) = stack.last_mut() {
        match children.next() {
            Some((at, child)) => {
                path.push(at);
                if child.id == id {
                    return Some(path);
                }
                stack.push(child.children.iter().enumerate());
            }
            None => {
                stack.pop();
                path.pop();
            }
        }
    }
    None
}

/// The node at the end of `path` from `root`.
fn at_path<'a>(root: &'a mut Node, path: &[usize]) -> &'a mut Node {
    let mut node = root;
    for &at in path {
        node = &mut node.children[at];
    }
    node
}

/// The first node of `id` under `root`, `root` included (depth first), and its depth (the
/// root's is 1).
fn find(root: &mut Node, id: NodeId) -> Option<(&mut Node, usize)> {
    let path = path_to(root, id)?;
    let depth = path.len() + 1;
    Some((at_path(root, &path), depth))
}

/// Takes the first node of `id` under `root` (depth first, as [`find`]; not `root`) away,
/// with its subtree.
fn remove(root: &mut Node, id: NodeId) -> Option<Node> {
    let path = path_to(root, id)?;
    let (&at, parent) = path.split_last()?;
    Some(at_path(root, parent).children.remove(at))
}

/// A window's tree: its slot's tree and the window's diff from it (m6-plan 3.59, 4.3a).
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    slot: Arc<Tree>,
    diff: Vec<Op>,
    tree: Arc<Tree>,
}

impl Instance {
    /// The slot's tree, with no diff.
    pub fn new(slot: Arc<Tree>) -> Self {
        Self {
            tree: Arc::clone(&slot),
            slot,
            diff: Vec::new(),
        }
    }

    /// The slot's tree with the window's `diff` (no operations: no diff).
    pub fn with_diff(slot: Arc<Tree>, diff: Vec<Op>) -> Result<Self, TreeError> {
        if diff.is_empty() {
            return Ok(Self::new(slot));
        }
        let tree = Arc::new(slot.patched(&diff, Target::Window)?);
        Ok(Self { slot, diff, tree })
    }

    /// The same diff on a new tree of the slot (after a slot's patch); an error: the diff no
    /// longer applies, and the window takes the slot's tree.
    pub fn rebased(&self, slot: Arc<Tree>) -> Result<Self, TreeError> {
        Self::with_diff(slot, self.diff.clone())
    }

    /// The window's tree.
    pub fn tree(&self) -> &Arc<Tree> {
        &self.tree
    }

    /// The slot's tree.
    pub fn slot(&self) -> &Arc<Tree> {
        &self.slot
    }

    /// The window's diff.
    pub fn diff(&self) -> &[Op] {
        &self.diff
    }
}
