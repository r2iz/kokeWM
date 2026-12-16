// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's emergency frame (m6-plan 4.5, 4.11, U10, U6; ADR-031 decision 43): the minimal
//! decoration Rust keeps for when nothing else is there to draw a window with, the default
//! package's shape, insets and look without its transitions. The draw and hit paths read it
//! as they read any tree ([`frames`]: each window's frame laid out).
//!
//! | When | |
//! |---|---|
//! | it is drawn | no stage of the last good copy is there (the first start, a copy kokeWM cannot read or of another format) until a host declares, and a new window past the whole budget of nodes (4.11) |
//! | its shape | 4.5's: a resize frame (every edge, the default band) filled `#222222AA` focused and `#333333DD` not, around a title row of 25 (margin 3 3 0 3, padding 0 4) of the title (sans-serif 20, white, ellipsis, grow 1, shrink 64: it gives its room up first) and the minimize, maximize or restore (by `maximized`) and close buttons (17.5, margin 4), over the client area |
//! | its look | Wayfire's (m4-plan E6, E7, as the theme drew it until U6): square corners; each button a grey disc `#9999A15C` in a black ring of a logical px at 0.27 (`#00000045`), its glyph black at 0.135 (`#00000022`), the disc lighter hovered (`#BBBBC27A`) and darker pressed (`#66666C7A`; inferred); the frame casts winshadows' shadow (`#00000070`, radius 60, 5 down) unless maximized |
//! | its insets | [`INSETS`] in every combination: the default package's, so a switch between the two asks for no configure |
//! | what it has not | transitions, motion, bindings, backdrops, gradients, images, blends: every change shows at once |
//! | what it needs | no text: the title shrinks to nothing, so its moves, closes and resizes hit where they do with any measure; it draws within [`DRAW_OPS`] (the reserve of a frame's draw operations, 4.11) |
//!
//! No command forces it (m6-plan 12.30, the user's answer): the default stage's condition keeps
//! the close, move and resize hits of whatever kokeWM falls back to.

use std::sync::{Arc, LazyLock};

use koke_ui::{
    Align, Atom, Case, Color, Combination, Content, Decoration, Direction, Fill, FontFamily,
    GenericFamily, Icon, Insets, Length, Mask, Node, NodeId, Overflow, Role, Shadow, Sides,
    StateAtom, StateSet, StateSpace, Style, Text, Tree,
};

pub(crate) mod frames;

/// The emergency frame's insets (m6-plan 4.5: the frame's 3 and the title bar's 25 on top).
pub(crate) const INSETS: Insets = Insets {
    top: 28,
    right: 3,
    bottom: 3,
    left: 3,
};

/// The draw operations of one frame an output keeps for the emergency frames (m6-plan 4.11,
/// inferred: `elements::ui::UiOps`' share); one emergency frame draws far fewer.
pub(crate) const DRAW_OPS: usize = crate::elements::ui::UiOps::EMERGENCY;

/// Its nodes, by their ids.
pub(crate) mod nodes {
    use koke_ui::NodeId;

    /// The resize frame around everything.
    pub(crate) const FRAME: NodeId = NodeId(1);
    /// The title row (a drag moves the window).
    pub(crate) const TITLE: NodeId = NodeId(2);
    /// The title's text.
    pub(crate) const TEXT: NodeId = NodeId(3);
    /// The minimize icon.
    pub(crate) const MINIMIZE: NodeId = NodeId(4);
    /// The maximize icon (not maximized).
    pub(crate) const MAXIMIZE: NodeId = NodeId(5);
    /// The restore icon (maximized).
    pub(crate) const RESTORE: NodeId = NodeId(6);
    /// The close icon.
    pub(crate) const CLOSE: NodeId = NodeId(7);
    /// The client area.
    pub(crate) const CLIENT_AREA: NodeId = NodeId(8);
}

/// The atoms of its space: bit 0 `focused`, bit 1 `maximized`.
const FOCUSED: u8 = 1;
const MAXIMIZED: u8 = 2;

const BAR: f32 = 25.0;
const TITLE_SHRINK: f32 = 64.0;
const BUTTON: f32 = BAR * 0.7;
const ACTIVE: Color = Color(0x2222_22AA);
const INACTIVE: Color = Color(0x3333_33DD);
const DISC: Color = Color(0x9999_A15C);
const DISC_LIT: Color = Color(0xBBBB_C27A);
const DISC_HELD: Color = Color(0x6666_6C7A);
const RING: Color = Color(0x0000_0045);
const GLYPH: Color = Color(0x0000_0022);
/// Wayfire's winshadows in the user's configuration (m4-plan E6).
const WINSHADOW: Shadow = Shadow {
    color: Color(0x0000_0070),
    radius: 60.0,
    offset_x: 0.0,
    offset_y: 5.0,
    spread: 0.0,
    blend: None,
};

/// The emergency frame's tree, made once and shared.
pub(crate) fn tree() -> Arc<Tree> {
    static TREE: LazyLock<Arc<Tree>> =
        LazyLock::new(|| Arc::new(Tree::new(decoration()).expect("the emergency frame is a tree")));
    Arc::clone(&TREE)
}

/// The combination of [`tree`]'s space of a window `focused` or not, `maximized` or not.
pub(crate) fn combination(focused: bool, maximized: bool) -> Combination {
    Combination(u8::from(focused) * FOCUSED + u8::from(maximized) * MAXIMIZED)
}

/// The atoms of a window `focused` or not, `maximized` or not, as [`tree`]'s space reads them.
pub(crate) fn states(focused: bool, maximized: bool) -> StateSet {
    StateSet::of(
        [
            focused.then_some(StateAtom::Focused),
            maximized.then_some(StateAtom::Maximized),
        ]
        .into_iter()
        .flatten(),
    )
}

/// The combinations (of [`tree`]'s space) where `bit` holds, or does not.
fn combinations(bit: u8, holds: bool) -> Mask {
    Mask::of((0..4u8).filter(|c| (c & bit != 0) == holds))
}

fn button(id: NodeId, role: Role, icon: Icon, present: Option<Mask>) -> Node {
    Node {
        role: Some(role),
        present,
        style: Style {
            width: Some(Length::Px(BUTTON)),
            height: Some(Length::Px(BUTTON)),
            margin: Some(Sides {
                top: 4.0,
                right: 4.0,
                bottom: 4.0,
                left: 4.0,
            }),
            fill: Some(Fill::Solid(DISC)),
            corner_radius: Some(BUTTON / 2.0),
            border_width: Some(1.0),
            border_color: Some(RING),
            color: Some(GLYPH),
            ..Style::default()
        },
        hover: Style {
            fill: Some(Fill::Solid(DISC_LIT)),
            ..Style::default()
        },
        pressed: Style {
            fill: Some(Fill::Solid(DISC_HELD)),
            ..Style::default()
        },
        ..Node::new(id.0, Content::Icon(icon))
    }
}

fn decoration() -> Decoration {
    let text = Node {
        style: Style {
            grow: Some(1.0),
            // A long title gives its room up before the buttons do (by its width, 64 times a
            // button's share: the contract's most): it is cut, the buttons keep their size
            // (but for a fraction of a px) while the bar has room for them.
            shrink: Some(TITLE_SHRINK),
            font_family: Some(FontFamily::Generic(GenericFamily::SansSerif)),
            font_size: Some(BAR * 0.8),
            color: Some(Color::WHITE),
            overflow: Some(Overflow::Ellipsis),
            ..Style::default()
        },
        ..Node::new(nodes::TEXT.0, Content::Text(Text::WindowTitle))
    };
    let title = Node {
        role: Some(Role::Title),
        style: Style {
            direction: Some(Direction::Row),
            height: Some(Length::Px(BAR)),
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
            ..Style::default()
        },
        ..Node::boxed(
            nodes::TITLE.0,
            vec![
                text,
                button(nodes::MINIMIZE, Role::Minimize, Icon::Minimize, None),
                button(
                    nodes::MAXIMIZE,
                    Role::Maximize,
                    Icon::Maximize,
                    Some(combinations(MAXIMIZED, false)),
                ),
                button(
                    nodes::RESTORE,
                    Role::Maximize,
                    Icon::Restore,
                    Some(combinations(MAXIMIZED, true)),
                ),
                button(nodes::CLOSE, Role::Close, Icon::Close, None),
            ],
        )
    };
    let frame = Node {
        role: Some(Role::ResizeEdge),
        style: Style {
            direction: Some(Direction::Column),
            fill: Some(Fill::Solid(ACTIVE)),
            shadows: Some(vec![WINSHADOW]),
            ..Style::default()
        },
        // The first case that holds applies: one a combination but the focused floating
        // window's. A maximized window floats no more (winshadows' `floating is true`).
        cases: vec![
            Case {
                when: Mask::of([combination(false, false).0]),
                style: Style {
                    fill: Some(Fill::Solid(INACTIVE)),
                    ..Style::default()
                },
            },
            Case {
                when: Mask::of([combination(false, true).0]),
                style: Style {
                    fill: Some(Fill::Solid(INACTIVE)),
                    shadows: Some(Vec::new()),
                    ..Style::default()
                },
            },
            Case {
                when: Mask::of([combination(true, true).0]),
                style: Style {
                    shadows: Some(Vec::new()),
                    ..Style::default()
                },
            },
        ],
        ..Node::boxed(
            nodes::FRAME.0,
            vec![title, Node::new(nodes::CLIENT_AREA.0, Content::ClientArea)],
        )
    };
    Decoration {
        insets: INSETS,
        insets_cases: Vec::new(),
        space: StateSpace {
            atoms: vec![
                Atom::State(StateAtom::Focused),
                Atom::State(StateAtom::Maximized),
            ],
        },
        root: frame,
    }
}

#[cfg(test)]
pub(crate) mod tests;
