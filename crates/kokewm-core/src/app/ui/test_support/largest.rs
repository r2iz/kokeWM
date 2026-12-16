// SPDX-License-Identifier: GPL-3.0-or-later
//! The largest tree a host may declare, in each [`Dress`] (`koke-ui`'s `largest_tree_budget`
//! and `tests/build.rs`): [`MAX_NODES`] nodes, a chain of [`CHAIN`] boxes over rows of texts
//! and box leaves, in a space of one atom (focus), the two leaves of [`HOVERED`] with a hover
//! style.

use koke_ui::limits::{MAX_CASES, MAX_NODES};
use koke_ui::{
    Atom, Case, Color, Combination, Content, Decoration, Direction, Insets, Mask, Node, Sides,
    StateAtom, StateSpace, Style, Text, Tree,
};

/// The chain's boxes (as `koke-ui`'s measurement).
pub(crate) const CHAIN: usize = 60;
/// The leaves of a row.
pub(crate) const ROW: usize = 16;

/// What every node of the largest tree sets of its own (`koke-ui`'s `largest_tree_budget`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Dress {
    /// Nothing (the rows their direction).
    Bare,
    /// Its own padding and border colour.
    Styled,
    /// Those and a case that holds in the combination drawn.
    Cased,
    /// Those and [`MAX_CASES`] cases, only the last holding in the combination drawn.
    Crowded,
}

impl Dress {
    pub(crate) const ALL: [Dress; 4] = [Dress::Bare, Dress::Styled, Dress::Cased, Dress::Crowded];

    /// `node` dressed, as the node of `id`.
    fn dress(self, mut node: Node, id: u32) -> Node {
        if HOVERED.contains(&id) {
            node.hover = Style {
                border_color: Some(Color(0xFF)),
                ..Style::default()
            };
        }
        let own = |id: u32| Style {
            padding: Some(Sides::all((id % 1024) as f32 / 1024.0)),
            border_color: Some(Color(id.wrapping_mul(0x9E37_79B9) | 0xFF)),
            ..Style::default()
        };
        let holds = Case {
            when: Mask::of([DRAWN.0, FOCUSED.0]),
            style: own(id ^ 0x5555),
        };
        let style = node.style.clone();
        let mut node = match self {
            Dress::Bare => return node,
            _ => node.with_style(Style {
                padding: own(id).padding,
                border_color: own(id).border_color,
                ..style
            }),
        };
        node.cases = match self {
            Dress::Bare | Dress::Styled => vec![],
            Dress::Cased => vec![holds],
            Dress::Crowded => (1..MAX_CASES as u32)
                .map(|n| Case {
                    when: Mask::of([FOCUSED.0]),
                    style: own(id ^ n),
                })
                .chain([holds])
                .collect(),
        };
        node
    }
}

/// The leaves with a hover style (texts of the first row).
pub(crate) const HOVERED: [u32; 2] = [4, 6];

/// The combination a window that never had the focus draws: of a space of one atom, focus.
pub(crate) const DRAWN: Combination = Combination(0);
/// The other combination of that space.
pub(crate) const FOCUSED: Combination = Combination(1);

/// The largest tree, as `koke-ui`'s measurement builds it.
pub(crate) fn largest(dress: Dress) -> Tree {
    let mut next = 3;
    let mut id = || {
        next += 1;
        next - 1
    };
    let mut rows = Vec::new();
    let mut nodes = 2 + CHAIN;
    while nodes < MAX_NODES {
        let row_id = id();
        nodes += 1;
        let mut leaves = Vec::new();
        while leaves.len() < ROW && nodes < MAX_NODES {
            let leaf_id = id();
            let leaf = if leaves.len() % 2 == 0 {
                Node::new(
                    leaf_id,
                    Content::Text(Text::Literal(format!("tab {nodes}"))),
                )
            } else {
                Node::boxed(leaf_id, vec![])
            };
            leaves.push(dress.dress(leaf, leaf_id));
            nodes += 1;
        }
        let row = Node::boxed(row_id, leaves).with_style(Style {
            direction: Some(Direction::Row),
            ..Style::default()
        });
        rows.push(dress.dress(row, row_id));
    }
    let chain_id = id();
    let mut chain = dress.dress(Node::boxed(chain_id, rows), chain_id);
    for _ in 1..CHAIN {
        let box_id = id();
        chain = dress.dress(Node::boxed(box_id, vec![chain]), box_id);
    }
    let client = dress.dress(Node::new(2, Content::ClientArea), 2);
    let root = dress.dress(Node::boxed(1, vec![chain, client]), 1);
    Tree::new(Decoration {
        root,
        space: StateSpace {
            atoms: vec![Atom::State(StateAtom::Focused)],
        },
        ..Decoration::default()
    })
    .expect("the largest tree a host may declare")
}

/// The rows of [`largest_loop_tree`].
const LOOP_ROWS: u32 = 16;

/// The largest tree the loop lays out itself, derived from the loop's bounds: rows of texts and
/// box leaves under the root (three deep), as many leaves as both
/// `koke_ui::limits::SYNC_LAYOUT_NODES` and `koke_ui::limits::SYNC_LAYOUT_COST` let in (one more
/// is laid out on the worker), the two leaves of [`HOVERED`] with a hover style, in the largest
/// tree's space of one atom.
pub(crate) fn largest_loop_tree() -> Tree {
    loop_tree(loop_leaves(
        koke_ui::limits::SYNC_LAYOUT_NODES,
        koke_ui::limits::SYNC_LAYOUT_COST,
    ))
}

/// [`largest_loop_tree`] of the bounds before J-5994 (256 nodes, a cost of 768, J-4260): 256
/// nodes at a cost of 749, laid out on the worker since (the tools' record row).
pub(crate) fn old_loop_tree() -> Tree {
    loop_tree(loop_leaves(256, 768))
}

/// The most leaves of [`loop_tree`] within `nodes` nodes and a cost of `cost` (each leaf costs
/// 3, a row 2, the root 1 and the client area 2).
pub(crate) fn loop_leaves(nodes: usize, cost: usize) -> u32 {
    let rows = LOOP_ROWS as usize;
    let by_nodes = nodes.saturating_sub(2 + rows);
    let by_cost = cost.saturating_sub(1 + 2 + 2 * rows) / 3;
    u32::try_from(by_nodes.min(by_cost)).expect("a few leaves")
}

/// [`largest_loop_tree`]'s shape of `leaves` leaves.
pub(crate) fn loop_tree(leaves: u32) -> Tree {
    let mut next = 3;
    let mut rows = Vec::new();
    for row in 0..LOOP_ROWS {
        let row_id = next;
        next += 1;
        let here = leaves / LOOP_ROWS + u32::from(row < leaves % LOOP_ROWS);
        let mut children = Vec::new();
        for k in 0..here {
            let id = next;
            next += 1;
            let mut leaf = if k % 2 == 0 {
                Node::new(id, Content::Text(Text::Literal(format!("tab {id}"))))
            } else {
                Node::boxed(id, vec![])
            };
            if HOVERED.contains(&id) {
                leaf.hover = Style {
                    border_color: Some(Color(0xFF)),
                    ..Style::default()
                };
            }
            children.push(leaf);
        }
        rows.push(Node::boxed(row_id, children).with_style(Style {
            direction: Some(Direction::Row),
            ..Style::default()
        }));
    }
    rows.push(Node::new(2, Content::ClientArea));
    Tree::new(Decoration {
        root: Node::boxed(1, rows),
        space: StateSpace {
            atoms: vec![Atom::State(StateAtom::Focused)],
        },
        ..Decoration::default()
    })
    .expect("the largest tree the loop lays out")
}

/// A box of `direction`, padding and margin 1, growing when `grow` (`loop_bound`'s shapes).
pub(crate) fn padded(direction: Direction, grow: bool) -> Style {
    Style {
        direction: Some(direction),
        padding: Some(Sides::all(1.0)),
        margin: Some(Sides::all(1.0)),
        grow: grow.then_some(1.0),
        ..Style::default()
    }
}

/// A root of `children` and the client area, in a column (ids from `next` up).
pub(crate) fn rooted(children: Vec<Node>, next: u32) -> Tree {
    let mut children = children;
    children.push(Node::new(next, Content::ClientArea));
    Tree::new(Decoration {
        insets: Insets::all(8),
        root: Node::boxed(1, children).with_style(Style {
            direction: Some(Direction::Column),
            ..Style::default()
        }),
        ..Decoration::default()
    })
    .expect("a valid tree")
}

/// `chains` chains of `per` padded boxes (each from `next` up), alternating rows and columns
/// when `alternate`, growing when `grow`, a text at each foot when `text`, and the ids after.
pub(crate) fn chains(chains: u32, per: u32, alternate: bool, grow: bool, text: bool) -> Tree {
    let mut next = 2;
    let mut id = || {
        next += 1;
        next - 1
    };
    let made = (0..chains)
        .map(|_| {
            let foot = text
                .then(|| Node::new(id(), Content::Text(Text::Literal("Title".into()))))
                .into_iter()
                .collect();
            let mut node = Node::boxed(id(), foot).with_style(padded(Direction::Column, grow));
            for depth in 1..per {
                let direction = if alternate && depth % 2 == 0 {
                    Direction::Row
                } else {
                    Direction::Column
                };
                node = Node::boxed(id(), vec![node]).with_style(padded(direction, grow));
            }
            node
        })
        .collect();
    rooted(made, id())
}

/// J-4260's costliest shape (`loop_bound`'s chains of 7) as large as the loop's bound lets in:
/// chains of 7 boxes that grow, rows and columns alternating, a text at each foot (L1-2: the
/// tools' configuration of it).
pub(crate) fn chains_of_seven_at_the_bound() -> Tree {
    (1..=64)
        .map(|n| chains(n, 7, true, true, true))
        .take_while(|tree| {
            tree.len() <= koke_ui::limits::SYNC_LAYOUT_NODES
                && koke_ui::presence(tree, DRAWN).cost <= koke_ui::limits::SYNC_LAYOUT_COST
        })
        .last()
        .expect("one chain within the bound")
}
