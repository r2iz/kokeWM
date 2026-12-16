// SPDX-License-Identifier: GPL-3.0-or-later
//! The trees the tests share: m6-plan 4.5's (WF's values), as the default package writes it
//! (the inactive background a FOCUSED case, maximize and restore two icons by `present`).
#![allow(dead_code)]

use koke_ui::{
    Align, Atom, Case, Color, Content, Decoration, Direction, Fill, Icon, Insets, Length, Mask,
    Node, NodeId, Role, Sides, StateAtom, StateSpace, Style, Text, Tree,
};

pub const OUTER: NodeId = NodeId(1);
pub const BAR: NodeId = NodeId(2);
pub const TITLE: NodeId = NodeId(3);
pub const MINIMIZE: NodeId = NodeId(4);
pub const MAXIMIZE: NodeId = NodeId(5);
pub const RESTORE: NodeId = NodeId(6);
pub const CLOSE: NodeId = NodeId(7);
pub const CLIENT: NodeId = NodeId(8);

/// Combinations of the WF space: bit 0 FOCUSED, bit 1 MAXIMIZED.
pub const UNFOCUSED: u8 = 0;
pub const FOCUSED: u8 = 1;
pub const FOCUSED_MAXIMIZED: u8 = 3;

pub fn icon(id: u32, icon: Icon, role: Role) -> Node {
    Node::new(id, Content::Icon(icon))
        .with_role(role)
        .with_style(Style {
            width: Some(Length::Px(17.5)),
            height: Some(Length::Px(17.5)),
            margin: Some(Sides {
                left: 4.0,
                ..Sides::default()
            }),
            shrink: Some(0.0),
            ..Style::default()
        })
}

pub fn wf_decoration() -> Decoration {
    let title = Node::new(3, Content::Text(Text::WindowTitle)).with_style(Style {
        font_size: Some(20.0),
        grow: Some(1.0),
        ..Style::default()
    });
    let mut maximize = icon(5, Icon::Maximize, Role::Maximize);
    maximize.present = Some(Mask::of([0, 1]));
    let mut restore = icon(6, Icon::Restore, Role::Maximize);
    restore.present = Some(Mask::of([2, 3]));
    let bar = Node::boxed(
        2,
        vec![
            title,
            icon(4, Icon::Minimize, Role::Minimize),
            maximize,
            restore,
            icon(7, Icon::Close, Role::Close),
        ],
    )
    .with_role(Role::Title)
    .with_style(Style {
        direction: Some(Direction::Row),
        height: Some(Length::Px(25.0)),
        margin: Some(Sides {
            top: 3.0,
            right: 3.0,
            bottom: 0.0,
            left: 3.0,
        }),
        padding: Some(Sides {
            top: 0.0,
            right: 4.0,
            bottom: 0.0,
            left: 4.0,
        }),
        align_items: Some(Align::Center),
        shrink: Some(0.0),
        ..Style::default()
    });
    let mut outer = Node::boxed(1, vec![bar, Node::new(8, Content::ClientArea)])
        .with_role(Role::ResizeEdge)
        .with_style(Style {
            direction: Some(Direction::Column),
            fill: Some(Fill::Solid(Color(0x2222_22AA))),
            ..Style::default()
        });
    outer.cases = vec![Case {
        when: Mask::of([0, 2]),
        style: Style {
            fill: Some(Fill::Solid(Color(0x3333_33DD))),
            ..Style::default()
        },
    }];
    Decoration {
        insets: Insets {
            top: 28,
            right: 3,
            bottom: 3,
            left: 3,
        },
        insets_cases: Vec::new(),
        space: StateSpace {
            atoms: vec![
                Atom::State(StateAtom::Focused),
                Atom::State(StateAtom::Maximized),
            ],
        },
        root: outer,
    }
}

pub fn wf_tree() -> Tree {
    Tree::new(wf_decoration()).expect("the WF tree is valid")
}

/// A decoration of `root` with no space and no insets.
pub fn decoration(root: Node) -> Decoration {
    Decoration {
        root,
        ..Decoration::default()
    }
}

/// The client area's id in [`around_client`].
pub const AROUND: NodeId = NodeId(100_000);

/// A box of `id` around the client area ([`AROUND`]).
pub fn around_client(id: u32, mut children: Vec<Node>) -> Node {
    children.push(Node::new(AROUND.0, Content::ClientArea));
    Node::boxed(id, children)
}
