// SPDX-License-Identifier: GPL-3.0-or-later
//! A node of a decoration's tree, as declared (m6-plan 3.29, 4.3a; ADR-031 decision 6).

use crate::motion::{Animation, Binding, Motion, PropertyAnimation};
use crate::state::{Case, Mask, WindowFacts};
use crate::style::Style;

/// A node's id: unique in its tree; 0 names no node. kokeWM reads nothing in it (the SDK's
/// structural id, the same across hot reloads).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(pub u32);

/// What kokeWM does with a node on its own (m6-plan 3.32).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// Closes the window.
    Close,
    /// Maximizes the window, or restores a maximized one.
    Maximize,
    /// Minimizes the window.
    Minimize,
    /// A drag moves the window.
    Move,
    /// Its edges' bands resize the window ([`Node::edges`], [`Node::edge_band`]).
    ResizeEdge,
    /// The title's text; a drag moves the window.
    Title,
    /// A click goes to the policy.
    Custom,
}

/// The edges of a resize edge node.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Edges {
    /// The top edge.
    pub top: bool,
    /// The bottom edge.
    pub bottom: bool,
    /// The left edge.
    pub left: bool,
    /// The right edge.
    pub right: bool,
}

impl Edges {
    /// Every edge.
    pub const ALL: Self = Self {
        top: true,
        bottom: true,
        left: true,
        right: true,
    };

    /// Whether it names no edge.
    pub fn is_empty(self) -> bool {
        self == Self::default()
    }
}

/// What a node is.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Content {
    /// A box, the only node with children (the default).
    #[default]
    Box,
    /// A text.
    Text(Text),
    /// A declared image, by its key.
    Image(Vec<u8>),
    /// Where the window goes: exactly one in a decoration's tree.
    ClientArea,
    /// A built-in glyph, in the text's color.
    Icon(Icon),
    /// The window's app icon. The leaf has no intrinsic size.
    WindowAppIcon,
}

/// The built-in glyphs.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    /// ✕.
    Close,
    /// □.
    Maximize,
    /// ❐.
    Restore,
    /// _.
    Minimize,
}

/// A text node's text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Text {
    /// Its own, at most [`crate::limits::MAX_LITERAL`] bytes.
    Literal(String),
    /// The window's title (cut to [`crate::limits::TITLE_BYTES`]); kokeWM puts it in.
    WindowTitle,
    /// The window's app id.
    WindowAppId,
}

impl Text {
    /// The text a window of `facts` shows: its own, the title (cut to
    /// [`crate::limits::TITLE_BYTES`]) or the app id.
    pub fn resolve<'a>(&'a self, facts: &WindowFacts<'a>) -> &'a str {
        match self {
            Self::Literal(text) => text,
            Self::WindowTitle => facts.title(),
            Self::WindowAppId => facts.app_id,
        }
    }
}

/// A node and its subtree.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    /// Its id.
    pub id: NodeId,
    /// `None`: no role; its press and drag go to the nearest role on its way to the root.
    pub role: Option<Role>,
    /// A resize edge's edges; `None` or none: every edge.
    pub edges: Option<Edges>,
    /// A box's children, in order (later ones are drawn over earlier ones).
    pub children: Vec<Node>,
    /// What it is.
    pub content: Content,
    /// The base style.
    pub style: Style,
    /// Over the cases while the pointer is on the node.
    pub hover: Style,
    /// Over hover while a button is held on it.
    pub pressed: Style,
    /// A resize edge's band, logical px; `None`: [`crate::limits::DEFAULT_EDGE_BAND`].
    pub edge_band: Option<u32>,
    /// Draw-only tracks.
    pub motion: Option<Motion>,
    /// Overrides by state, the first that holds; at most 16.
    pub cases: Vec<Case>,
    /// The combinations it is in; `None`: every one.
    pub present: Option<Mask>,
    /// Its and its subtree's implicit animation.
    pub animation: Option<Animation>,
    /// Per property, one each.
    pub animations: Vec<PropertyAnimation>,
    /// Interaction-driven values, at most 4.
    pub bindings: Vec<Binding>,
}

impl Node {
    /// A node of `id` and `content`, with nothing else.
    pub fn new(id: u32, content: Content) -> Self {
        Self {
            id: NodeId(id),
            content,
            ..Self::default()
        }
    }

    /// A box of `id` with `children`.
    pub fn boxed(id: u32, children: Vec<Node>) -> Self {
        Self {
            children,
            ..Self::new(id, Content::Box)
        }
    }

    /// `self` with `role`.
    pub fn with_role(mut self, role: Role) -> Self {
        self.role = Some(role);
        self
    }

    /// `self` with the base `style`.
    pub fn with_style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }
}
