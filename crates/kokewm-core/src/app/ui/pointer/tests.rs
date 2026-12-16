// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: `app::ui::pointer` (m6-plan 3.32, 3.34, 4.3a; E2-2): hover follows the hit path, a
//! press starts a move or a resize at once, a release on the pressed node clicks its role,
//! and a `Custom` click carries the declaration the node was pressed on.

use koke_policy::contract::UiSlotId;
use koke_ui::{
    Combination, Content, Decoration, Direction, Edges, FixedAdvance, HitTable, Insets,
    LayoutInput, Length, Node, NodeId, PointerState, Role, Selection, Sides, Style, Text, Tree,
    UiPoint, WindowFacts, WindowSize, layout,
};

use super::{BTN_LEFT, Clicked, CustomClick, Declared, DecorationPointer, Drag, HitPoint};
use crate::decor::DecorationButton;

const BTN_RIGHT: u32 = 0x111;
const BTN_SIDE: u32 = 0x113;

/// A frame of 4 px that resizes (node 1), a bar of 28 (node 2, a title) holding the title
/// (3), a custom button (5) and a close button (6) at its right end, over a window of
/// 200 × 100 (node 4): the bar is (4, 4)–(204, 32), close (184, 4)–(204, 32), custom
/// (164, 4)–(184, 32).
pub(crate) fn hits() -> HitTable {
    let button = |id, role| {
        Node::new(id, Content::Box)
            .with_role(role)
            .with_style(Style {
                width: Some(Length::Px(20.0)),
                ..Style::default()
            })
    };
    let title = Node::new(3, Content::Text(Text::WindowTitle)).with_style(Style {
        grow: Some(1.0),
        ..Style::default()
    });
    let bar = Node::boxed(
        2,
        vec![title, button(5, Role::Custom), button(6, Role::Close)],
    )
    .with_role(Role::Title)
    .with_style(Style {
        height: Some(Length::Px(28.0)),
        ..Style::default()
    });
    let root = Node::boxed(1, vec![bar, Node::new(4, Content::ClientArea)])
        .with_role(Role::ResizeEdge)
        .with_style(Style {
            direction: Some(Direction::Column),
            padding: Some(Sides::all(4.0)),
            ..Style::default()
        });
    let tree = Tree::new(Decoration {
        insets: Insets {
            top: 32,
            right: 4,
            bottom: 4,
            left: 4,
        },
        root,
        ..Decoration::default()
    })
    .expect("a valid tree");
    let selection = Selection::new(&tree, Combination(0), &PointerState::default());
    let facts = WindowFacts::default();
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts,
        WindowSize {
            width: 200,
            height: 100,
        },
        &FixedAdvance::default(),
    );
    HitTable::new(&tree, &selection, &layout(&input))
}

fn at(x: f64, y: f64) -> HitPoint {
    UiPoint::new(x, y).into()
}

const CLOSE: (f64, f64) = (194.0, 18.0);
const CUSTOM: (f64, f64) = (174.0, 18.0);
const TITLE: (f64, f64) = (50.0, 18.0);
const TOP_BAND: (f64, f64) = (100.0, 1.0);
const CLIENT: (f64, f64) = (100.0, 80.0);

fn declared(revision: u32) -> Option<Declared> {
    Some(Declared {
        slot: UiSlotId(7),
        revision,
    })
}

#[test]
fn hover_follows_the_hit_path() {
    let hits = hits();
    let mut pointer = DecorationPointer::default();
    assert!(pointer.moved(&hits, Some(at(CLOSE.0, CLOSE.1))));
    assert!(pointer.hovered());
    assert_eq!(pointer.state().hovered, [NodeId(1), NodeId(2), NodeId(6)]);
    assert!(
        !pointer.moved(&hits, Some(at(CLOSE.0 + 1.0, CLOSE.1))),
        "the same nodes"
    );
    assert!(pointer.moved(&hits, Some(at(CLIENT.0, CLIENT.1))));
    assert!(!pointer.hovered(), "the client area is not the decoration");
    assert!(pointer.moved(&hits, Some(at(TITLE.0, TITLE.1))));
    assert!(pointer.moved(&hits, None));
    assert!(!pointer.hovered());
}

#[test]
fn a_release_on_the_pressed_node_clicks_its_role() {
    let hits = hits();
    let mut pointer = DecorationPointer::default();
    assert_eq!(
        pointer.press(&hits, at(CLOSE.0, CLOSE.1), BTN_LEFT, None),
        None
    );
    assert!(pointer.pressed());
    assert_eq!(pointer.state().pressed, [NodeId(1), NodeId(2), NodeId(6)]);
    assert_eq!(
        pointer.release(&hits, Some(at(CLOSE.0, CLOSE.1)), BTN_LEFT),
        Some(Clicked::Button(DecorationButton::Close))
    );
    assert!(!pointer.pressed());

    pointer.press(&hits, at(CLOSE.0, CLOSE.1), BTN_LEFT, None);
    assert_eq!(
        pointer.release(&hits, Some(at(TITLE.0, TITLE.1)), BTN_LEFT),
        None,
        "released off the node"
    );
    pointer.press(&hits, at(CLOSE.0, CLOSE.1), BTN_RIGHT, None);
    assert_eq!(
        pointer.release(&hits, Some(at(CLOSE.0, CLOSE.1)), BTN_RIGHT),
        None,
        "the roles are the left button's"
    );
}

#[test]
fn a_press_starts_a_move_or_a_resize_at_once() {
    let hits = hits();
    let mut pointer = DecorationPointer::default();
    assert_eq!(
        pointer.press(&hits, at(TITLE.0, TITLE.1), BTN_LEFT, None),
        Some(Drag::Move)
    );
    assert_eq!(
        pointer.release(&hits, Some(at(TITLE.0, TITLE.1)), BTN_LEFT),
        None
    );
    assert_eq!(
        pointer.press(&hits, at(TOP_BAND.0, TOP_BAND.1), BTN_LEFT, None),
        Some(Drag::Resize(Edges {
            top: true,
            ..Edges::default()
        }))
    );
    pointer.release(&hits, None, BTN_LEFT);
    assert_eq!(
        pointer.press(&hits, at(TITLE.0, TITLE.1), BTN_RIGHT, None),
        None,
        "the right button moves nothing"
    );
}

/// E2-2 (cp-m6-2-review 10.3): declared (revision 1) → press → the slot declared again with
/// the same id (revision 2) → release: the click carries revision 1, never 2.
#[test]
fn a_custom_click_carries_the_declaration_it_was_pressed_on() {
    let first = hits();
    let mut pointer = DecorationPointer::default();
    assert_eq!(
        pointer.press(&first, at(CUSTOM.0, CUSTOM.1), BTN_RIGHT, declared(1)),
        None
    );
    let redeclared = hits();
    assert_eq!(
        pointer.release(&redeclared, Some(at(CUSTOM.0, CUSTOM.1)), BTN_RIGHT),
        Some(Clicked::Custom(CustomClick {
            declared: Declared {
                slot: UiSlotId(7),
                revision: 1,
            },
            node: NodeId(5),
            button: BTN_RIGHT,
        }))
    );
    pointer.press(&first, at(CUSTOM.0, CUSTOM.1), BTN_SIDE, declared(1));
    assert_eq!(
        pointer.release(&first, Some(at(CUSTOM.0, CUSTOM.1)), BTN_SIDE),
        None,
        "a side button's click is not told"
    );
    pointer.press(&first, at(CUSTOM.0, CUSTOM.1), BTN_LEFT, None);
    assert_eq!(
        pointer.release(&first, Some(at(CUSTOM.0, CUSTOM.1)), BTN_LEFT),
        None,
        "kokeWM's own decoration has no policy to tell"
    );
}

#[test]
fn one_button_at_a_time() {
    let hits = hits();
    let mut pointer = DecorationPointer::default();
    pointer.press(&hits, at(CLOSE.0, CLOSE.1), BTN_LEFT, None);
    assert_eq!(
        pointer.press(&hits, at(TITLE.0, TITLE.1), BTN_LEFT, None),
        None,
        "no second press"
    );
    assert_eq!(
        pointer.release(&hits, Some(at(CLOSE.0, CLOSE.1)), BTN_RIGHT),
        None,
        "not the button held"
    );
    assert!(pointer.pressed());
    assert_eq!(
        pointer.release(&hits, Some(at(CLOSE.0, CLOSE.1)), BTN_LEFT),
        Some(Clicked::Button(DecorationButton::Close))
    );
    assert_eq!(
        pointer.press(&hits, at(CLIENT.0, CLIENT.1), BTN_LEFT, None),
        None
    );
    assert!(!pointer.pressed(), "the client area is not pressed");
    pointer.press(&hits, at(CLOSE.0, CLOSE.1), BTN_LEFT, None);
    assert!(pointer.clear());
    assert!(!pointer.pressed());
}

/// W8 B5: a point the window's drawn client leaves out although the tree's client area has
/// it (a corner cut while its radius springs) is the decoration's, as the seat hits it: what
/// is behind the client area there (here the frame, which acts on nothing there), for the
/// hover and a press alike.
#[test]
fn a_point_the_drawn_client_leaves_out_is_hovered_and_pressed_as_the_seat_hits_it() {
    let hits = hits();
    let mut pointer = DecorationPointer::default();
    assert!(!pointer.moved(&hits, Some(at(CLIENT.0, CLIENT.1))));
    let cut = HitPoint {
        at: UiPoint::new(CLIENT.0, CLIENT.1),
        client_cut: true,
    };
    assert!(pointer.moved(&hits, Some(cut)));
    assert_eq!(pointer.state().hovered, [NodeId(1)]);
    assert_eq!(pointer.press(&hits, cut, BTN_LEFT, None), None);
    assert!(pointer.pressed(), "the frame took the press");
    assert_eq!(pointer.state().pressed, [NodeId(1)]);
}
