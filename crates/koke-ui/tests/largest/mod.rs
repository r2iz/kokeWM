// SPDX-License-Identifier: GPL-3.0-or-later
//! The largest tree a host may declare, in each [`Dress`] (M6 P0 (2)'s worst tree; J-5007:
//! the bare chain is the one shape whose nodes mostly set nothing): a chain of boxes
//! [`CHAIN`] deep (within `MAX_DEPTH`) whose innermost box holds rows of text and box leaves.
//! Every node may set its own padding and border colour, and over them a case that holds, or
//! `MAX_CASES` cases of which only the last holds. In each, the two leaves the pointer moves
//! between ([`HOVERED`]) have a hover style (so that a move selects anew).
#![allow(dead_code)]

use koke_ui::limits::{MAX_CASES, MAX_NODES};
use koke_ui::{
    Atom, Case, Color, Combination, Content, Decoration, Direction, Mask, Node, Sides, StateAtom,
    StateSpace, Style, Text, Tree,
};

/// The chain's boxes, the root and the client area beside it: the leaves are at this depth
/// and one more.
pub const CHAIN: usize = 60;
/// The leaves of a row.
pub const ROW: usize = 16;

/// What every node of the largest tree sets of its own.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Dress {
    /// Nothing (the rows their direction).
    Bare,
    /// Its own padding and border colour.
    Styled,
    /// Those and a case that holds in the combination measured.
    Cased,
    /// Those and [`MAX_CASES`] cases, only the last holding in the combination measured.
    Crowded,
}

impl Dress {
    pub const ALL: [Dress; 4] = [Dress::Bare, Dress::Styled, Dress::Cased, Dress::Crowded];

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
            when: Mask::of([MEASURED.0, FOCUSED.0]),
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

/// The leaves the pointer moves between (texts of the first row).
pub const HOVERED: [u32; 2] = [4, 6];

/// The combination measured: of a space of one atom, focus, which does not hold.
pub const MEASURED: Combination = Combination(0);
/// The other combination of that space.
pub const FOCUSED: Combination = Combination(1);

/// The largest tree: [`MAX_NODES`] nodes, the root around the client area and a chain of
/// [`CHAIN`] boxes, the innermost one holding rows of [`ROW`] leaves, texts and boxes in turn;
/// each node as `dress` has it.
pub fn largest(dress: Dress) -> Tree {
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
