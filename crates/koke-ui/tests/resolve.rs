// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the table of style resolution (m6-plan 4.3a: presence, the layers' order,
//! inheritance, defaults, ranges) and of the masks' choice (the first case that holds, a
//! node absent from a combination).

mod common;

use common::{BAR, CLOSE, FOCUSED, FOCUSED_MAXIMIZED, MAXIMIZE, OUTER, RESTORE, TITLE, UNFOCUSED};
use koke_ui::{
    Align, Backdrop, Blend, Case, Color, Combination, Direction, Fill, FontFamily, GenericFamily,
    Justify, Length, Mask, Node, NodeId, Origin, Overflow, PointerState, Resolved, Selection,
    Shadow, Sides, Style, TextAlign, Tree, Vec2,
};

fn select(tree: &Tree, combination: u8, pointer: &PointerState) -> Selection {
    Selection::new(tree, Combination(combination), pointer)
}

fn fill(selection: &Selection, id: NodeId) -> Option<Fill> {
    selection.get(id).unwrap().style.fill.clone()
}

#[test]
fn the_defaults_of_43a() {
    let d = Resolved::default();
    assert_eq!(d.direction, Direction::Row);
    assert_eq!(d.align_items, Align::Stretch);
    assert_eq!(d.justify_content, Justify::Start);
    assert_eq!((d.gap, d.grow, d.shrink), (0.0, 0.0, 1.0));
    assert_eq!(d.max_width, Length::Auto);
    assert_eq!((d.border_width, d.border_color), (0.0, Color::TRANSPARENT));
    assert_eq!((d.corner_radius, d.opacity), (0.0, 1.0));
    assert_eq!(d.font_family, FontFamily::Generic(GenericFamily::SansSerif));
    assert_eq!(
        (d.font_size, d.font_weight, d.color),
        (13.0, 400, Color::WHITE)
    );
    assert_eq!(
        (d.text_align, d.overflow),
        (TextAlign::Start, Overflow::Ellipsis)
    );
    assert_eq!(d.offset, Vec2 { x: 0.0, y: 0.0 });
    assert_eq!(d.scale, Vec2 { x: 1.0, y: 1.0 });
    assert_eq!((d.rotation, d.origin), (0.0, Origin { x: 0.5, y: 0.5 }));
    assert_eq!(
        (d.fill, d.backdrop, d.shadows, d.blend),
        (None, None, vec![], Blend::Normal)
    );
}

#[test]
fn layers_go_base_then_the_first_case_then_hover_then_pressed() {
    let color = |c: u32| Style {
        fill: Some(Fill::Solid(Color(c))),
        ..Style::default()
    };
    let mut node = common::around_client(1, Vec::new());
    node.style = Style {
        border_width: Some(2.0),
        ..color(0x1)
    };
    node.cases = vec![
        Case {
            when: Mask::of([0]),
            style: color(0x2),
        },
        Case {
            when: Mask::of([0]),
            style: color(0x3),
        },
    ];
    node.hover = color(0x4);
    node.pressed = color(0x5);
    let mut d = common::decoration(node);
    d.space.atoms = vec![koke_ui::Atom::State(koke_ui::StateAtom::Focused)];
    let tree = Tree::new(d).unwrap();
    let id = NodeId(1);
    let none = PointerState::default();
    let hover = PointerState {
        hovered: vec![id],
        pressed: vec![],
    };
    let both = PointerState {
        hovered: vec![id],
        pressed: vec![id],
    };
    let pressed_only = PointerState {
        hovered: vec![],
        pressed: vec![id],
    };
    let solid = |c| Some(Fill::Solid(Color(c)));
    assert_eq!(fill(&select(&tree, 1, &none), id), solid(0x1));
    assert_eq!(
        fill(&select(&tree, 0, &none), id),
        solid(0x2),
        "the first case that holds"
    );
    assert_eq!(fill(&select(&tree, 0, &hover), id), solid(0x4));
    assert_eq!(fill(&select(&tree, 0, &both), id), solid(0x5));
    assert_eq!(fill(&select(&tree, 1, &pressed_only), id), solid(0x5));
    // Every layer sets only its fields: the base's border stays under all of them.
    assert_eq!(
        select(&tree, 0, &both).get(id).unwrap().style.border_width,
        2.0
    );
}

#[test]
fn the_wf_tree_switches_its_background_on_focus() {
    let tree = common::wf_tree();
    let none = PointerState::default();
    let active = Some(Fill::Solid(Color(0x2222_22AA)));
    let inactive = Some(Fill::Solid(Color(0x3333_33DD)));
    assert_eq!(fill(&select(&tree, FOCUSED, &none), OUTER), active);
    assert_eq!(fill(&select(&tree, UNFOCUSED, &none), OUTER), inactive);
}

#[test]
fn presence_follows_the_mask_and_the_parent() {
    let tree = common::wf_tree();
    let none = PointerState::default();
    let normal = select(&tree, FOCUSED, &none);
    assert!(normal.get(MAXIMIZE).unwrap().present);
    assert!(!normal.get(RESTORE).unwrap().present);
    assert_eq!(normal.present(), 7);
    let maximized = select(&tree, FOCUSED_MAXIMIZED, &none);
    assert!(!maximized.get(MAXIMIZE).unwrap().present);
    assert!(maximized.get(RESTORE).unwrap().present);
    // An absent box takes its subtree with it.
    let mut d = common::wf_decoration();
    d.root.children[0].present = Some(Mask::of([1]));
    let tree = Tree::new(d).unwrap();
    let unfocused = select(&tree, UNFOCUSED, &none);
    assert!(!unfocused.get(BAR).unwrap().present);
    assert!(!unfocused.get(CLOSE).unwrap().present);
    assert_eq!(unfocused.present(), 2);
}

#[test]
fn text_fields_inherit_and_the_rest_do_not() {
    let mut d = common::wf_decoration();
    d.root.style.font_size = Some(30.0);
    d.root.style.color = Some(Color(0x00FF_00FF));
    d.root.style.opacity = Some(0.5);
    d.root.style.padding = Some(Sides::all(9.0));
    d.root.children[0].style.font_family = Some(FontFamily::Name("Noto Sans".into()));
    let tree = Tree::new(d).unwrap();
    let s = select(&tree, FOCUSED, &PointerState::default());
    let title = &s.get(TITLE).unwrap().style;
    assert_eq!(title.font_size, 20.0, "its own");
    assert_eq!(title.color, Color(0x00FF_00FF), "the root's");
    assert_eq!(
        title.font_family,
        FontFamily::Name("Noto Sans".into()),
        "the bar's"
    );
    let bar = &s.get(BAR).unwrap().style;
    assert_eq!(bar.opacity, 1.0, "the look is not inherited");
    assert_eq!(bar.padding.top, 0.0, "nor the layout");
}

#[test]
fn numbers_are_clamped_to_their_ranges() {
    let style = Style {
        gap: Some(-3.0),
        padding: Some(Sides::all(5000.0)),
        width: Some(Length::Fraction(2.0)),
        grow: Some(100.0),
        border_width: Some(2000.0),
        opacity: Some(1.5),
        font_size: Some(1.0),
        font_weight: Some(1000),
        offset: Some(Vec2 {
            x: 300.0,
            y: -300.0,
        }),
        scale: Some(Vec2 { x: -1.0, y: 5.0 }),
        rotation: Some(4000.0),
        origin: Some(Origin { x: -1.0, y: 2.0 }),
        backdrop: Some(Backdrop {
            blur_radius: 100.0,
            saturation: Some(3.0),
            tint: Color(0),
            under_client: None,
        }),
        shadows: Some(vec![Shadow {
            color: Color(0xFF),
            radius: 300.0,
            offset_x: 300.0,
            offset_y: -300.0,
            spread: -1.0,
            blend: None,
        }]),
        ..Style::default()
    };
    let r = Resolved::of(&style, &Resolved::default());
    assert_eq!(
        (r.gap, r.padding.top, r.width),
        (0.0, 4096.0, Length::Fraction(1.0))
    );
    assert_eq!((r.grow, r.border_width, r.opacity), (64.0, 1024.0, 1.0));
    assert_eq!((r.font_size, r.font_weight), (4.0, 900));
    assert_eq!(
        r.offset,
        Vec2 {
            x: 256.0,
            y: -256.0
        }
    );
    assert_eq!(r.scale, Vec2 { x: 0.0, y: 4.0 });
    assert_eq!(r.rotation, 3600.0);
    assert_eq!(r.origin, Origin { x: 0.0, y: 1.0 });
    let b = r.backdrop.unwrap();
    assert_eq!(
        (b.blur_radius, b.saturation, b.under_client),
        (64.0, Some(2.0), Some(true))
    );
    let s = r.shadows[0];
    assert_eq!(
        (s.radius, s.offset_x, s.offset_y, s.spread),
        (256.0, 256.0, -256.0, 0.0)
    );
    assert_eq!(s.blend, Some(Blend::Normal));
}

#[test]
fn shadows_of_none_over_a_lower_layers() {
    let shadow = Shadow {
        color: Color(0xFF),
        radius: 4.0,
        offset_x: 0.0,
        offset_y: 2.0,
        spread: 0.0,
        blend: None,
    };
    let base = Style {
        shadows: Some(vec![shadow]),
        ..Style::default()
    };
    let none = Style {
        shadows: Some(Vec::new()),
        ..Style::default()
    };
    assert_eq!(
        Resolved::of(&base.overlaid(&Style::default()), &Resolved::default())
            .shadows
            .len(),
        1
    );
    assert!(
        Resolved::of(&base.overlaid(&none), &Resolved::default())
            .shadows
            .is_empty()
    );
}

#[test]
fn an_absent_node_still_resolves() {
    let tree = common::wf_tree();
    let s = select(&tree, FOCUSED_MAXIMIZED, &PointerState::default());
    let maximize = s.get(MAXIMIZE).unwrap();
    assert!(!maximize.present);
    assert_eq!(maximize.style.width, Length::Px(17.5));
    assert_eq!(s.combination(), Combination(FOCUSED_MAXIMIZED));
    assert_eq!(s.at(0).map(|n| n.id), Some(OUTER));
    let _ = Node::default();
}

/// Each node's style is its layers over its parent's resolved style, wherever it sits: under
/// a parent of its own layout or look, of its own text fields, of a case, under the pointer,
/// absent (C-16: a selection shares the styles of nodes that set nothing; J-4994).
#[test]
fn every_node_resolves_its_layers_over_its_parent_s() {
    let empty = |id: u32, children: Vec<Node>| Node::boxed(id, children);
    let styled = |id: u32, children: Vec<Node>, style: Style| empty(id, children).with_style(style);
    let mut hovered = empty(16, vec![empty(23, vec![])]);
    hovered.hover = Style {
        font_weight: Some(700),
        ..Style::default()
    };
    hovered.pressed = Style {
        padding: Some(Sides::all(2.0)),
        ..Style::default()
    };
    let mut cased = empty(17, vec![empty(18, vec![])]);
    cased.cases = vec![Case {
        when: Mask::of([FOCUSED, FOCUSED_MAXIMIZED]),
        style: Style {
            font_family: Some(FontFamily::Name("Noto Sans Mono".into())),
            ..Style::default()
        },
    }];
    let mut sometimes = empty(19, vec![empty(20, vec![])]);
    sometimes.present = Some(Mask::of([FOCUSED, FOCUSED_MAXIMIZED]));
    let column = Style {
        direction: Some(Direction::Column),
        ..Style::default()
    };
    let colored = Style {
        color: Some(Color(0x1122_33FF)),
        ..Style::default()
    };
    let default_valued = Style {
        opacity: Some(1.0),
        ..Style::default()
    };
    let mut same_hover = empty(26, vec![]);
    same_hover.hover = default_valued.clone();
    let a = empty(
        10,
        vec![
            styled(
                11,
                vec![empty(12, vec![]), empty(13, vec![])],
                column.clone(),
            ),
            styled(14, vec![empty(15, vec![]), hovered, cased], colored),
            sometimes,
            styled(21, vec![empty(22, vec![])], default_valued),
            styled(24, vec![styled(25, vec![], column)], Style::default()),
            same_hover,
        ],
    );
    let mut d = common::wf_decoration();
    d.root = common::around_client(1, vec![a]);
    d.root.style = Style {
        font_size: Some(30.0),
        opacity: Some(0.5),
        ..Style::default()
    };
    let tree = Tree::new(d).unwrap();
    let pointers = [
        PointerState::default(),
        PointerState {
            hovered: vec![NodeId(16), NodeId(11), NodeId(1)],
            pressed: vec![],
        },
        PointerState {
            hovered: vec![NodeId(16)],
            pressed: vec![NodeId(16), NodeId(22)],
        },
    ];
    let same = |a: &Resolved, b: &Resolved| a == b;
    for combination in [UNFOCUSED, FOCUSED, 2, FOCUSED_MAXIMIZED] {
        for pointer in &pointers {
            let s = select(&tree, combination, pointer);
            let mut expected: Vec<(bool, Resolved)> = Vec::new();
            for visit in tree.walk() {
                let node = visit.node;
                let mut style = node.style.clone();
                if let Some(case) = node
                    .cases
                    .iter()
                    .find(|c| c.when.holds(Combination(combination)))
                {
                    style = style.overlaid(&case.style);
                }
                if pointer.hovered.contains(&node.id) {
                    style = style.overlaid(&node.hover);
                }
                if pointer.pressed.contains(&node.id) {
                    style = style.overlaid(&node.pressed);
                }
                let parent = visit.parent.map(|p| &expected[p]);
                let present = parent.is_none_or(|p| p.0)
                    && node
                        .present
                        .is_none_or(|m| m.holds(Combination(combination)));
                let root = Resolved::default();
                let resolved = Resolved::of(&style, parent.map_or(&root, |p| &p.1));
                let at = s.at(visit.index).expect("every node");
                let by_id = s.get(node.id).expect("every node");
                assert_eq!((at.id, at.present), (node.id, present), "{:?}", node.id);
                assert_eq!(
                    (by_id.id, by_id.present),
                    (node.id, present),
                    "{:?}",
                    node.id
                );
                assert!(same(at.style, &resolved), "{:?} in {combination}", node.id);
                assert!(
                    same(by_id.style, &resolved),
                    "{:?} in {combination}",
                    node.id
                );
                expected.push((present, resolved));
            }
            assert_eq!(s.present(), expected.iter().filter(|e| e.0).count());
            assert!(s.at(tree.len()).is_none());
            assert!(s.get(NodeId(999)).is_none());
            assert_eq!(s, select(&tree, combination, pointer));
        }
        let unchanged = PointerState {
            hovered: vec![NodeId(26)],
            pressed: vec![],
        };
        assert_eq!(
            select(&tree, combination, &unchanged),
            select(&tree, combination, &PointerState::default()),
            "a layer that changes nothing changes no selection"
        );
    }
}

/// The WF tree whose close button has a hover and a pressed layer.
fn wf_with_a_live_close() -> Tree {
    let mut d = common::wf_decoration();
    let close = &mut d.root.children[0].children[4];
    assert_eq!(close.id, CLOSE);
    close.hover = Style {
        fill: Some(Fill::Solid(Color(0x7))),
        ..Style::default()
    };
    close.pressed = Style {
        color: Some(Color(0x8)),
        ..Style::default()
    };
    Tree::new(d).expect("valid")
}

#[test]
fn a_selection_is_of_its_tree_its_combination_and_the_pointer_its_layers_read() {
    let tree = wf_with_a_live_close();
    let hovering = |ids: &[NodeId]| PointerState {
        hovered: ids.to_vec(),
        pressed: vec![],
    };
    let on_close = hovering(&[CLOSE, BAR, OUTER]);
    let s = select(&tree, FOCUSED, &on_close);
    assert!(s.is_of(&tree, Combination(FOCUSED), &on_close));
    assert!(
        s.is_of(&tree.clone(), Combination(FOCUSED), &on_close),
        "a clone of the tree is that tree"
    );
    assert!(
        !s.is_of(&tree, Combination(UNFOCUSED), &on_close),
        "another state"
    );
    assert!(
        !s.is_of(&tree, Combination(FOCUSED), &PointerState::default()),
        "the pointer left the close button"
    );
    assert!(
        !s.is_of(
            &tree,
            Combination(FOCUSED),
            &hovering(&[MAXIMIZE, BAR, OUTER])
        ),
        "the pointer went from the close button to another"
    );
    assert!(
        s.is_of(&tree, Combination(FOCUSED), &hovering(&[CLOSE])),
        "the bar and the outer box have no hover layer"
    );
    let pressed = |ids: &[NodeId]| PointerState {
        hovered: on_close.hovered.clone(),
        pressed: ids.to_vec(),
    };
    assert!(
        !s.is_of(&tree, Combination(FOCUSED), &pressed(&[CLOSE])),
        "a press"
    );
    assert!(
        s.is_of(&tree, Combination(FOCUSED), &pressed(&[BAR])),
        "the bar has no pressed layer"
    );
    let equal = wf_with_a_live_close();
    assert_eq!(equal, tree);
    assert!(
        !s.is_of(&equal, Combination(FOCUSED), &on_close),
        "another tree, however equal, is selected anew"
    );
    let unhovered = select(&tree, FOCUSED, &PointerState::default());
    assert!(
        unhovered.is_of(
            &tree,
            Combination(FOCUSED),
            &hovering(&[MAXIMIZE, BAR, OUTER])
        ),
        "onto nodes of no hover layer"
    );
}

#[test]
fn a_selection_that_is_of_a_tree_combination_and_pointer_is_the_one_they_select() {
    let tree = wf_with_a_live_close();
    let pointers: Vec<PointerState> = [
        (vec![], vec![]),
        (vec![CLOSE, BAR, OUTER], vec![]),
        (vec![CLOSE, BAR, OUTER], vec![CLOSE]),
        (vec![CLOSE], vec![BAR]),
        (vec![MAXIMIZE, BAR, OUTER], vec![]),
        (vec![MAXIMIZE, BAR, OUTER], vec![MAXIMIZE]),
        (vec![TITLE, BAR, OUTER], vec![TITLE]),
        (vec![OUTER], vec![CLOSE]),
    ]
    .into_iter()
    .map(|(hovered, pressed)| PointerState { hovered, pressed })
    .collect();
    let combinations = [UNFOCUSED, FOCUSED, FOCUSED_MAXIMIZED];
    let mut kept = 0;
    for &c1 in &combinations {
        for p1 in &pointers {
            let s = select(&tree, c1, p1);
            for &c2 in &combinations {
                for p2 in &pointers {
                    if s.is_of(&tree, Combination(c2), p2) {
                        kept += 1;
                        assert_eq!(s, select(&tree, c2, p2), "{c1} {p1:?} kept for {c2} {p2:?}");
                    }
                }
            }
        }
    }
    assert!(
        kept > combinations.len() * pointers.len(),
        "some are kept for others"
    );
}
