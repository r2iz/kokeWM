// SPDX-License-Identifier: GPL-3.0-or-later
//! A patch's operations on a tree (m6-plan 4.3, 4.3a): in order, all or none. An operation
//! that names an id the tree does not have is passed over, what it brings too (ADR-022
//! decision 17). Each other one is checked as it applies (ADR-031 decision 8): after it, the
//! tree is at most [`MAX_DEPTH`] deep and of at most [`MAX_NODES`] nodes, and what it brings
//! passes `check::Parts`' checks. What only the whole tree shows is [`super::check::decoration`]'s,
//! after the last operation.
//!
//! | Operation | Refused when | Else |
//! |---|---|---|
//! | any | over [`MAX_OPS`] operations; the tree before it past [`MAX_DEPTH`] or [`MAX_NODES`] | |
//! | `Replace` | the tree after it past [`MAX_DEPTH`] or [`MAX_NODES`]; its subtree against `check::Parts::subtree` | the subtree whose root has its id (the root's too) |
//! | `Insert` | its parent is no box; as `Replace` | among the parent's children, at its index or last |
//! | `Remove` | it names the root | the subtree goes |
//! | `SetStyle` | the style against `check::Parts::style` | the state's style, whole (`None`: none) |
//! | `SetText` | the node is no text; the text against `check::Parts::text` | its text |
//! | `SetInsets` | a window's patch; the cases against `check::Parts::insets_cases` | the insets and their cases, both |
//! | `SetMotion` | the motion against `check::Parts::motion` | the node's tracks, whole |
//! | `UpdateNode` | it has children; it is no box and the node has children; the node against `check::Parts::subtree` | the node's own fields; its children stay |

use super::InvalidUi;
use super::check::Parts;
use super::limits::{MAX_DEPTH, MAX_NODES, MAX_OPS};
use crate::contract::ui::{
    UiContent, UiDecoration, UiInsert, UiNode, UiNodeId, UiOp, UiSetInsets, UiSetMotion,
    UiSetStyle, UiSetText, UiStyleState,
};

/// Whose tree a patch changes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The slot's.
    Slot,
    /// A window's, as a diff from the slot's.
    Window,
}

/// `decoration` after `ops` (the whole tree not checked yet: [`super::check::decoration`]
/// checks it after them).
pub fn apply(
    decoration: &UiDecoration,
    ops: &[UiOp],
    target: Target,
) -> Result<UiDecoration, InvalidUi> {
    if ops.len() > MAX_OPS {
        return Err(InvalidUi::TooManyOps(ops.len()));
    }
    let size = size(&decoration.root);
    if size.depth > MAX_DEPTH {
        return Err(InvalidUi::TooDeep);
    }
    if size.nodes > MAX_NODES {
        return Err(InvalidUi::TooManyNodes(size.nodes));
    }
    let mut patched = Patched {
        parts: Parts::of(decoration)?,
        decoration: decoration.clone(),
        nodes: size.nodes,
    };
    for op in ops {
        patched.operate(op, target)?;
    }
    Ok(patched.decoration)
}

/// A tree on the way through a patch.
struct Patched {
    decoration: UiDecoration,
    /// Its nodes.
    nodes: usize,
    parts: Parts,
}

impl Patched {
    fn operate(&mut self, op: &UiOp, target: Target) -> Result<(), InvalidUi> {
        let Self {
            decoration,
            nodes,
            parts,
        } = self;
        let root = &mut decoration.root;
        match op {
            UiOp::Replace(node) => {
                if let Some((found, depth)) = find(root, node.id, 1) {
                    *nodes = placed(node, depth, *nodes - size(found).nodes)?;
                    *found = parts.subtree(node.clone(), depth)?;
                }
            }
            UiOp::Insert(UiInsert {
                parent,
                index,
                node,
            }) => {
                if let Some((found, depth)) = find(root, *parent, 1) {
                    if found.content != UiContent::Box {
                        return Err(InvalidUi::ChildrenOfLeaf(*parent));
                    }
                    *nodes = placed(node, depth + 1, *nodes)?;
                    let node = parts.subtree(node.clone(), depth + 1)?;
                    let at = usize::try_from(*index)
                        .unwrap_or(usize::MAX)
                        .min(found.children.len());
                    found.children.insert(at, node);
                }
            }
            UiOp::Remove(id) => {
                if root.id == *id {
                    return Err(InvalidUi::RootRemoved);
                }
                if let Some(gone) = remove(root, *id) {
                    *nodes -= size(&gone).nodes;
                }
            }
            UiOp::SetStyle(UiSetStyle { id, state, style }) => {
                if let Some((found, _)) = find(root, *id, 1) {
                    *match state {
                        UiStyleState::Base => &mut found.style,
                        UiStyleState::Hover => &mut found.hover,
                        UiStyleState::Pressed => &mut found.pressed,
                    } = style.clone().map(|s| parts.style(s)).transpose()?;
                }
            }
            UiOp::SetText(UiSetText { id, text }) => {
                if let Some((found, _)) = find(root, *id, 1) {
                    if !matches!(found.content, UiContent::Text(_)) {
                        return Err(InvalidUi::TextOfAnotherNode(*id));
                    }
                    found.content = UiContent::Text(parts.text(text.clone())?);
                }
            }
            UiOp::SetInsets(UiSetInsets { insets, cases }) => {
                if target == Target::Window {
                    return Err(InvalidUi::InsetsOfWindow);
                }
                decoration.insets_cases = parts.insets_cases(cases.clone())?;
                decoration.insets = Some(*insets);
            }
            UiOp::SetMotion(UiSetMotion { id, motion }) => {
                if let Some((found, _)) = find(root, *id, 1) {
                    found.motion = motion.clone().map(|m| parts.motion(m)).transpose()?;
                }
            }
            UiOp::UpdateNode(node) => {
                if !node.children.is_empty() {
                    return Err(InvalidUi::UpdateWithChildren);
                }
                if let Some((found, depth)) = find(root, node.id, 1) {
                    if !found.children.is_empty() && node.content != UiContent::Box {
                        return Err(InvalidUi::ChildrenOfLeaf(node.id));
                    }
                    let node = parts.subtree(node.clone(), depth)?;
                    let children = std::mem::take(&mut found.children);
                    *found = UiNode { children, ..node };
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

/// The size of `node`'s subtree, walked without recursion: a subtree of the wire may be
/// deeper than the tree's cap.
fn size(node: &UiNode) -> Size {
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
fn placed(node: &UiNode, depth: usize, others: usize) -> Result<usize, InvalidUi> {
    let size = size(node);
    if depth - 1 + size.depth > MAX_DEPTH {
        return Err(InvalidUi::TooDeep);
    }
    let nodes = others + size.nodes;
    if nodes > MAX_NODES {
        return Err(InvalidUi::TooManyNodes(nodes));
    }
    Ok(nodes)
}

/// The first node of `id` in the subtree of `node`, which is at `depth`, depth first, and
/// its depth.
fn find(node: &mut UiNode, id: UiNodeId, depth: usize) -> Option<(&mut UiNode, usize)> {
    if node.id == id {
        return Some((node, depth));
    }
    node.children
        .iter_mut()
        .find_map(|child| find(child, id, depth + 1))
}

/// Takes the first node of `id` under `node` away (depth first), with its subtree.
fn remove(node: &mut UiNode, id: UiNodeId) -> Option<UiNode> {
    for at in 0..node.children.len() {
        if node.children[at].id == id {
            return Some(node.children.remove(at));
        }
        if let Some(gone) = remove(&mut node.children[at], id) {
            return Some(gone);
        }
    }
    None
}
