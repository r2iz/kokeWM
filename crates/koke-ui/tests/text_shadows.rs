// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m8-plan 3.1's table, koke-ui): text shadows inherit (set over, present and empty is
//! none, the shared plain styles keep them), are checked and clamped, draw after the border
//! and before the text, back to front, under a text node's text that is not empty alone,
//! take the opacity and not the text's alpha, and move no layout, hit or inset. The golden
//! is `tests/golden.rs`'s `text-shadows.txt`.

mod common;

use common::{BAR, CLOSE, FOCUSED, OUTER, TITLE};
use koke_ui::{
    Animator, AtRest, Blend, Color, Combination, Content, Fill, FixedAdvance, HitTable, Layout,
    LayoutInput, Look, Node, NodeId, Paint, Part, PointerState, Selection, Style, Text, TextShadow,
    Tree, TreeError, UiScene, WindowFacts, WindowSize, layout,
};

fn shadow(color: u32, radius: f32) -> TextShadow {
    TextShadow {
        color: Color(color),
        radius,
        offset_x: 0.0,
        offset_y: 1.0,
        spread: 0.0,
        blend: None,
    }
}

/// `shadow` as a resolved style holds it (its blend said).
fn resolved(s: TextShadow) -> TextShadow {
    TextShadow {
        blend: Some(s.blend.unwrap_or_default()),
        ..s
    }
}

fn shadows(items: Vec<TextShadow>) -> Style {
    Style {
        text_shadows: Some(items),
        ..Style::default()
    }
}

fn facts() -> WindowFacts<'static> {
    WindowFacts {
        title: "kokeWM",
        ..WindowFacts::default()
    }
}

fn select(tree: &Tree, pointer: &PointerState) -> Selection {
    Selection::new(tree, Combination(FOCUSED), pointer)
}

fn text_shadows_of(selection: &Selection, id: NodeId) -> Vec<TextShadow> {
    selection.get(id).unwrap().style.text_shadows.clone()
}

/// The WF tree with `edit` applied to its decoration.
fn wf_with(edit: impl FnOnce(&mut koke_ui::Decoration)) -> Tree {
    let mut d = common::wf_decoration();
    edit(&mut d);
    Tree::new(d).unwrap()
}

fn laid(tree: &Tree, selection: &Selection) -> Layout {
    layout(&LayoutInput::new(
        tree,
        selection,
        &facts(),
        WindowSize {
            width: 640,
            height: 400,
        },
        &FixedAdvance::default(),
    ))
}

fn scene(tree: &Tree, animator: &dyn Animator) -> UiScene {
    let selection = select(tree, &PointerState::default());
    let layout = laid(tree, &selection);
    UiScene::new(tree, &selection, &layout, &facts(), animator)
}

/// m8-plan 3.1: a text field: absent, the parent's resolved text shadows; present, its own
/// over them; present and empty, none (and none for its children that set nothing); a hover
/// layer's over the base.
#[test]
fn text_shadows_inherit_and_present_and_empty_is_none() {
    let glow = shadow(0xFFFF_FF80, 8.0);
    let drop = shadow(0x0000_0066, 3.0);
    let tree = wf_with(|d| {
        d.root.style.text_shadows = Some(vec![glow]);
        let bar = &mut d.root.children[0];
        bar.children[1].style.text_shadows = Some(Vec::new());
        bar.children[0].hover = shadows(vec![drop, glow]);
    });
    let rest = select(&tree, &PointerState::default());
    assert_eq!(text_shadows_of(&rest, OUTER), [resolved(glow)]);
    assert_eq!(text_shadows_of(&rest, BAR), [resolved(glow)]);
    assert_eq!(text_shadows_of(&rest, TITLE), [resolved(glow)]);
    assert_eq!(text_shadows_of(&rest, NodeId(4)), []);
    assert_eq!(text_shadows_of(&rest, CLOSE), [resolved(glow)]);
    let hovered = select(
        &tree,
        &PointerState {
            hovered: vec![OUTER, BAR, TITLE],
            pressed: Vec::new(),
        },
    );
    assert_eq!(
        text_shadows_of(&hovered, TITLE),
        [resolved(drop), resolved(glow)]
    );
    assert!(koke_ui::Resolved::default().text_shadows.is_empty());
}

/// m8-plan 3.1 (C-16's sharing): the nodes that set nothing share one style per parent; a
/// node that sets text shadows alone hands them to its children that set nothing, and a node
/// that sets none keeps its parent's for its own.
#[test]
fn shared_plain_styles_keep_the_text_shadows() {
    let glow = shadow(0xFFFF_FF80, 8.0);
    let label = |id| Node::new(id, Content::Text(Text::Literal("label".into())));
    let tree = Tree::new(common::decoration(common::around_client(
        1,
        vec![
            Node::boxed(10, vec![label(11), label(12)]).with_style(shadows(vec![glow])),
            Node::boxed(20, vec![label(21)]),
            Node::boxed(30, vec![label(31)]).with_style(Style {
                opacity: Some(0.5),
                ..Style::default()
            }),
        ],
    )))
    .unwrap();
    let selection = select(&tree, &PointerState::default());
    for id in [10, 11, 12] {
        assert_eq!(
            text_shadows_of(&selection, NodeId(id)),
            [resolved(glow)],
            "{id}"
        );
    }
    for id in [1, 20, 21, 30, 31] {
        assert_eq!(text_shadows_of(&selection, NodeId(id)), [], "{id}");
    }
}

/// m8-plan 3.1, m8-stage5-freeze 1.2, 1.5, 1.6: at most 4 a style (a fifth refuses the tree),
/// a number that is not finite refuses it, and the values are clamped as the contract's
/// (radius 0..=64, spread 0..=16, offsets ±64), a blend unsaid normal.
#[test]
fn text_shadows_are_checked_and_clamped() {
    let five = common::decoration(common::around_client(
        1,
        vec![
            Node::new(2, Content::Text(Text::WindowTitle)).with_style(shadows(vec![
                shadow(
                    0xFF, 1.0
                );
                5
            ])),
        ],
    ));
    assert_eq!(
        Tree::new(five).err(),
        Some(TreeError::TooManyTextShadows(5))
    );
    let mut infinite = shadow(0xFF, 1.0);
    infinite.offset_x = f32::INFINITY;
    let refused = common::decoration(common::around_client(
        1,
        vec![Node::new(2, Content::Text(Text::WindowTitle)).with_style(shadows(vec![infinite]))],
    ));
    assert_eq!(
        Tree::new(refused).err(),
        Some(TreeError::NotFinite("text_shadows"))
    );
    let wide = TextShadow {
        color: Color(0xFF),
        radius: 64.5,
        offset_x: -64.5,
        offset_y: 70.0,
        spread: 16.5,
        blend: Some(Blend::Add),
    };
    let low = TextShadow {
        radius: -1.0,
        spread: -1.0,
        ..shadow(0xFF, 1.0)
    };
    let tree = Tree::new(common::decoration(common::around_client(
        1,
        vec![Node::new(2, Content::Text(Text::WindowTitle)).with_style(shadows(vec![wide, low]))],
    )))
    .unwrap();
    assert_eq!(
        text_shadows_of(&select(&tree, &PointerState::default()), NodeId(2)),
        [
            TextShadow {
                radius: 64.0,
                offset_x: -64.0,
                offset_y: 64.0,
                spread: 16.0,
                ..wide
            },
            TextShadow {
                radius: 0.0,
                spread: 0.0,
                blend: Some(Blend::Normal),
                ..low
            },
        ]
    );
}

fn parts(scene: &UiScene, node: NodeId) -> Vec<(Part, Blend)> {
    scene
        .items()
        .iter()
        .filter(|i| i.node == node)
        .map(|i| (i.part, i.blend))
        .collect()
}

/// m8-plan 3.1: a text node's text shadows draw after its border and before its text, back
/// to front, each of its index (one of no alpha not drawn), in its own blend, where the text
/// is (its run and box).
#[test]
fn text_shadows_draw_after_the_border_and_before_the_text() {
    let back = TextShadow {
        blend: Some(Blend::Add),
        ..shadow(0xFFFF_FF80, 8.0)
    };
    let clear = shadow(0x0000_0000, 2.0);
    let front = TextShadow {
        spread: 1.0,
        ..shadow(0x0000_00FF, 0.0)
    };
    let tree = wf_with(|d| {
        let title = &mut d.root.children[0].children[0];
        title.style.fill = Some(Fill::Solid(Color(0x2222_22FF)));
        title.style.border_width = Some(1.0);
        title.style.border_color = Some(Color(0xFFFF_FFFF));
        title.style.text_shadows = Some(vec![back, clear, front]);
    });
    let scene = scene(&tree, &AtRest);
    assert_eq!(
        parts(&scene, TITLE),
        [
            (Part::Fill, Blend::Normal),
            (Part::Border, Blend::Normal),
            (Part::TextShadow(0), Blend::Add),
            (Part::TextShadow(2), Blend::Normal),
            (Part::Content, Blend::Normal),
        ]
    );
    let of = |part| {
        scene
            .items()
            .iter()
            .find(|i| i.node == TITLE && i.part == part)
            .unwrap()
    };
    let text = of(Part::Content);
    let Paint::Text(paint) = &text.paint else {
        panic!("a text")
    };
    for (part, want) in [(Part::TextShadow(0), back), (Part::TextShadow(2), front)] {
        let item = of(part);
        assert_eq!(
            item.paint,
            Paint::TextShadow {
                shadow: resolved(want),
                text: paint.clone(),
            }
        );
        assert_eq!(
            (item.frame, item.transform, item.opacity, item.tint),
            (text.frame, text.transform, text.opacity, text.tint)
        );
    }
}

/// m8-plan 3.1: inherited by every node, text shadows draw under a text that is not empty
/// alone: no icon, image, box, client area or empty text has one.
#[test]
fn text_shadows_draw_under_a_text_alone() {
    let tree = Tree::new(common::decoration(
        common::around_client(
            1,
            vec![
                Node::new(2, Content::Text(Text::WindowTitle)),
                Node::new(3, Content::Text(Text::Literal(String::new()))),
                Node::new(4, Content::Icon(koke_ui::Icon::Close)),
                Node::new(5, Content::Image(b"key".to_vec())),
                Node::boxed(6, Vec::new()).with_style(Style {
                    fill: Some(Fill::Solid(Color(0xFF))),
                    ..Style::default()
                }),
            ],
        )
        .with_style(shadows(vec![shadow(0x0000_00FF, 3.0)])),
    ))
    .unwrap();
    let scene = scene(&tree, &AtRest);
    let shadowed: Vec<NodeId> = scene
        .items()
        .iter()
        .filter(|i| matches!(i.part, Part::TextShadow(_)))
        .map(|i| i.node)
        .collect();
    assert_eq!(shadowed, [NodeId(2)]);
    assert!(
        scene
            .items()
            .iter()
            .any(|i| i.node == NodeId(4) && i.part == Part::Content)
    );
}

/// J-8404: the text's color's alpha is not applied to its shadows (their own color), the
/// node's opacity and tint are, as to the text.
#[test]
fn a_text_shadow_takes_the_opacity_and_not_the_text_s_alpha() {
    let tree = wf_with(|d| {
        let title = &mut d.root.children[0].children[0];
        title.style.color = Some(Color(0xFFFF_FF40));
        title.style.opacity = Some(0.5);
        title.style.text_shadows = Some(vec![shadow(0x0000_00FF, 3.0)]);
    });
    let scene = scene(&tree, &AtRest);
    let item = |part| {
        scene
            .items()
            .iter()
            .find(|i| i.node == TITLE && i.part == part)
            .unwrap()
    };
    let (shadowed, text) = (item(Part::TextShadow(0)), item(Part::Content));
    let Paint::TextShadow { shadow: s, .. } = &shadowed.paint else {
        panic!("a text shadow")
    };
    assert_eq!(s.color, Color(0x0000_00FF));
    assert_eq!(shadowed.opacity, 0.5);
    assert_eq!(shadowed.opacity, text.opacity);
    let Paint::Text(paint) = &text.paint else {
        panic!("a text")
    };
    assert_eq!(paint.color, Color(0xFFFF_FF40));
}

/// m8-plan 3.1: text shadows take no layout room, hit or inset: the WF tree lays out and hits
/// the same with a glow of radius 64 grown by 16 on every node.
#[test]
fn text_shadows_take_no_layout_room_hit_or_inset() {
    let plain = common::wf_tree();
    let shadowed = wf_with(|d| {
        d.root.style.text_shadows = Some(vec![TextShadow {
            spread: 16.0,
            offset_x: 64.0,
            ..shadow(0xFFFF_FFFF, 64.0)
        }]);
    });
    let (a, b) = (
        select(&plain, &PointerState::default()),
        select(&shadowed, &PointerState::default()),
    );
    let (la, lb) = (laid(&plain, &a), laid(&shadowed, &b));
    assert_eq!(la, lb);
    assert_eq!(
        HitTable::new(&plain, &a, &la).describe(),
        HitTable::new(&shadowed, &b, &lb).describe()
    );
    assert_eq!(la.insets(), lb.insets());
}

struct Many;

impl Animator for Many {
    fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
        (node == TITLE).then(|| Look {
            text_shadows: vec![shadow(0x0000_00FF, 1.0); 6],
            ..target.clone()
        })
    }
}

/// m8-plan 3.1: an animator's look draws its first 4 text shadows (as a style's bound).
#[test]
fn an_animator_s_look_draws_its_first_four_text_shadows() {
    let scene = scene(&common::wf_tree(), &Many);
    let drawn: Vec<Part> = scene
        .items()
        .iter()
        .filter(|i| matches!(i.part, Part::TextShadow(_)))
        .map(|i| i.part)
        .collect();
    assert_eq!(
        drawn,
        [0, 1, 2, 3].map(Part::TextShadow),
        "the first MAX_TEXT_SHADOWS"
    );
    assert_eq!(koke_ui::limits::MAX_TEXT_SHADOWS, 4);
}
