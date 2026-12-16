// SPDX-License-Identifier: GPL-3.0-or-later
//! What a point of a decoration does, by the role of its tree that `koke_ui` hits there
//! (m6-plan 3.34, 4.3a the roles): the hit path's names for the cursor, and the title bar's
//! buttons that the app works.
//!
//! | The hit | [`Part`] |
//! |---|---|
//! | a `ResizeEdge` band (an edge, or a corner's two) | [`Part::Edge`] |
//! | a `Close`, `Maximize` or `Minimize` role | [`Part::Button`] |
//! | a `Title` or `Move` role, another role, or a node of none | [`Part::TitleBar`] |
//! | the client area | none: the window's |

use koke_ui::{Action, Edges, Hit, Role};

/// A part of a window's decoration, by what kokeWM does there.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    /// An edge or a corner, which resizes the window.
    Edge(Edge),
    /// The title bar (it moves the window), or a part of no role kokeWM acts on.
    TitleBar,
    Button(DecorationButton),
}

impl Part {
    /// The part `hit` is on (none: the client area).
    pub(crate) fn of(hit: Hit) -> Option<Self> {
        let Hit::Decoration { action, .. } = hit else {
            return None;
        };
        Some(match action {
            Action::Resize { edges, .. } => Self::Edge(Edge::of(edges)),
            Action::Role {
                role: Role::Close, ..
            } => Self::Button(DecorationButton::Close),
            Action::Role {
                role: Role::Maximize,
                ..
            } => Self::Button(DecorationButton::Maximize),
            Action::Role {
                role: Role::Minimize,
                ..
            } => Self::Button(DecorationButton::Minimize),
            Action::Role { .. } | Action::None => Self::TitleBar,
        })
    }
}

/// An edge or corner of a window.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Edge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Edge {
    /// The edge or corner a resize of `edges` is on (no edge: the bottom right, which a band
    /// never is).
    fn of(edges: Edges) -> Self {
        match (edges.top, edges.bottom, edges.left, edges.right) {
            (true, _, true, _) => Self::TopLeft,
            (true, _, _, true) => Self::TopRight,
            (_, true, true, _) => Self::BottomLeft,
            (_, true, _, true) => Self::BottomRight,
            (true, _, _, _) => Self::Top,
            (_, true, _, _) => Self::Bottom,
            (_, _, true, _) => Self::Left,
            (_, _, _, true) => Self::Right,
            _ => Self::BottomRight,
        }
    }
}

/// A button of the title bar.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DecorationButton {
    Close,
    Maximize,
    Minimize,
}
