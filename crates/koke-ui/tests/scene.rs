// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the table of `koke_ui::scene` (m6-plan 4.3a: the paint order, composing transforms,
//! opacity and tint down the tree, the client area untouched, the app's looks through the
//! animator hook).

mod common;

use common::{BAR, CLOSE, FOCUSED, MAXIMIZE, MINIMIZE, OUTER, TITLE};
use koke_ui::{
    Animator, AtRest, Backdrop, Color, Combination, Content, Fill, FixedAdvance, Gradient, Icon,
    Layout, LayoutInput, Look, NodeId, Paint, Part, PointerState, Selection, Shadow, Stop, Tree,
    UiPoint, UiScene, Vec2, WindowFacts, WindowSize, layout,
};

struct Scene {
    tree: Tree,
    selection: Selection,
    layout: Layout,
}

fn scene_of(tree: Tree) -> Scene {
    let selection = Selection::new(&tree, Combination(FOCUSED), &PointerState::default());
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts(),
        WindowSize {
            width: 640,
            height: 400,
        },
        &FixedAdvance::default(),
    );
    let layout = layout(&input);
    Scene {
        tree,
        selection,
        layout,
    }
}

fn facts() -> WindowFacts<'static> {
    WindowFacts {
        title: "kokeWM",
        ..WindowFacts::default()
    }
}

impl Scene {
    fn draw(&self, animator: &dyn Animator) -> UiScene {
        UiScene::new(
            &self.tree,
            &self.selection,
            &self.layout,
            &facts(),
            animator,
        )
    }
}

type LookOf = Box<dyn Fn(&Look) -> Look>;

struct Looks(Vec<(NodeId, LookOf)>);

impl Animator for Looks {
    fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
        self.0
            .iter()
            .find(|(id, _)| *id == node)
            .map(|(_, f)| f(target))
    }
}

#[test]
fn the_wf_scene_at_rest() {
    let s = scene_of(common::wf_tree());
    let scene = s.draw(&AtRest);
    let parts: Vec<(u32, Part)> = scene.items().iter().map(|i| (i.node.0, i.part)).collect();
    assert_eq!(
        parts,
        [
            (1, Part::Fill),
            (3, Part::Content),
            (4, Part::Content),
            (5, Part::Content),
            (7, Part::Content),
        ]
    );
    let fill = &scene.items()[0];
    assert_eq!(fill.paint, Paint::Fill(Fill::Solid(Color(0x2222_22AA))));
    assert!(fill.is_still());
    assert_eq!((fill.opacity, fill.tint), (1.0, Color::WHITE));
    let Paint::Text(title) = &scene.items()[1].paint else {
        panic!("the title");
    };
    assert_eq!(title.text, "kokeWM");
    assert_eq!((title.size, title.color), (20.0, Color::WHITE));
    assert_eq!(title.measured.width, 60.0);
    assert_eq!(scene.client(), s.layout.client());
    assert_eq!(scene.outer(), s.layout.outer());
}

#[test]
fn a_nodes_paints_go_shadows_backdrop_fill_border_content() {
    let mut d = common::wf_decoration();
    let close = &mut d.root.children[0].children[4].style;
    close.shadows = Some(vec![
        Shadow {
            color: Color::TRANSPARENT,
            radius: 3.0,
            offset_x: 0.0,
            offset_y: 0.0,
            spread: 0.0,
            blend: None,
        },
        Shadow {
            color: Color(0x0000_0080),
            radius: 3.0,
            offset_x: 0.0,
            offset_y: 1.0,
            spread: 0.0,
            blend: Some(koke_ui::Blend::Multiply),
        },
    ]);
    close.backdrop = Some(Backdrop {
        blur_radius: 8.0,
        saturation: None,
        tint: Color(0xFFFF_FF20),
        under_client: None,
    });
    close.fill = Some(Fill::Solid(Color(0xFF00_00FF)));
    close.border_width = Some(1.0);
    close.border_color = Some(Color(0xFFFF_FFFF));
    let scene = scene_of(Tree::new(d).unwrap()).draw(&AtRest);
    let close: Vec<(Part, koke_ui::Blend)> = scene
        .items()
        .iter()
        .filter(|i| i.node == CLOSE)
        .map(|i| (i.part, i.blend))
        .collect();
    use koke_ui::Blend::{Multiply, Normal};
    assert_eq!(
        close,
        [
            (Part::Shadow(1), Multiply),
            (Part::Backdrop, Normal),
            (Part::Fill, Normal),
            (Part::Border, Normal),
            (Part::Content, Normal),
        ]
    );
}

#[test]
fn opacity_and_tint_multiply_down_the_tree() {
    let s = scene_of(common::wf_tree());
    let looks = Looks(vec![
        (
            OUTER,
            Box::new(|t: &Look| Look {
                opacity: 0.5,
                tint: Color(0x8080_80FF),
                ..t.clone()
            }),
        ),
        (
            TITLE,
            Box::new(|t: &Look| Look {
                opacity: 0.5,
                tint: Color(0xFF00_00FF),
                ..t.clone()
            }),
        ),
    ]);
    let scene = s.draw(&looks);
    let of = |id| scene.items().iter().find(|i| i.node == id).unwrap();
    assert_eq!(
        (of(OUTER).opacity, of(OUTER).tint),
        (0.5, Color(0x8080_80FF))
    );
    assert_eq!(
        (of(CLOSE).opacity, of(CLOSE).tint),
        (0.5, Color(0x8080_80FF))
    );
    assert_eq!(
        (of(TITLE).opacity, of(TITLE).tint),
        (0.25, Color(0x8000_00FF))
    );
}

#[test]
fn transforms_compose_parent_after_child() {
    let s = scene_of(common::wf_tree());
    // The bar doubles about its middle; the close button moves 10 px right within it.
    let looks = Looks(vec![
        (
            BAR,
            Box::new(|t: &Look| Look {
                scale: Vec2 { x: 2.0, y: 2.0 },
                ..t.clone()
            }),
        ),
        (
            CLOSE,
            Box::new(|t: &Look| Look {
                offset: Vec2 { x: 10.0, y: 0.0 },
                ..t.clone()
            }),
        ),
    ]);
    let scene = s.draw(&looks);
    let close = scene.items().iter().find(|i| i.node == CLOSE).unwrap();
    let bar = s.layout.get(BAR).unwrap().frame;
    let middle = UiPoint::new(
        bar.left() + bar.width() / 2.0,
        bar.top() + bar.height() / 2.0,
    );
    let map = close.transform();
    // The close button's corner (621.5, 6.75) goes 10 right, then away from the bar's middle
    // (323, 15.5) twice as far.
    let corner = map.map(UiPoint::new(621.5, 6.75));
    assert_eq!(
        (corner.x(), corner.y()),
        (2.0 * (631.5 - 323.0) + 323.0, 2.0 * (6.75 - 15.5) + 15.5)
    );
    let m = map.map(middle);
    assert_eq!((m.x(), m.y()), (343.0, 15.5));
    // The outer box is not under the bar: it stays.
    assert!(scene.items()[0].is_still());
}

#[test]
fn rotation_turns_clockwise_about_the_origin() {
    let s = scene_of(common::wf_tree());
    let looks = Looks(vec![(
        CLOSE,
        Box::new(|t: &Look| Look {
            rotation: 90.0,
            ..t.clone()
        }),
    )]);
    let scene = s.draw(&looks);
    let close = scene.items().iter().find(|i| i.node == CLOSE).unwrap();
    let f = close.frame;
    let (cx, cy) = (f.left() + f.width() / 2.0, f.top() + f.height() / 2.0);
    let p = close.transform().map(UiPoint::new(cx + 5.0, cy));
    assert!((p.x() - cx).abs() < 1e-9 && (p.y() - (cy + 5.0)).abs() < 1e-9);
}

#[test]
fn a_scale_of_zero_draws_no_subtree() {
    let s = scene_of(common::wf_tree());
    let looks = Looks(vec![(
        BAR,
        Box::new(|t: &Look| Look {
            scale: Vec2 { x: 0.0, y: 1.0 },
            ..t.clone()
        }),
    )]);
    let scene = s.draw(&looks);
    assert!(scene.items().iter().all(|i| i.node == OUTER));
}

#[test]
fn the_animator_moves_the_flip_box_and_the_values() {
    let s = scene_of(common::wf_tree());
    let moved = koke_ui::UiRect::new(
        UiPoint::new(500.0, 6.75),
        s.layout.get(MAXIMIZE).unwrap().frame.size(),
    )
    .unwrap();
    let looks = Looks(vec![(
        MAXIMIZE,
        Box::new(move |t: &Look| Look {
            frame: moved,
            color: Color(0x00FF_00FF),
            ..t.clone()
        }),
    )]);
    let scene = s.draw(&looks);
    let item = scene.items().iter().find(|i| i.node == MAXIMIZE).unwrap();
    assert_eq!(item.frame, moved);
    assert_eq!(
        item.paint,
        Paint::Icon {
            icon: koke_ui::Icon::Maximize,
            color: Color(0x00FF_00FF)
        }
    );
    // The rest are at rest.
    let minimize = scene.items().iter().find(|i| i.node == MINIMIZE).unwrap();
    assert_eq!(minimize.frame, s.layout.get(MINIMIZE).unwrap().frame);
}

#[test]
fn an_empty_title_draws_no_text() {
    let tree = common::wf_tree();
    let selection = Selection::new(&tree, Combination(FOCUSED), &PointerState::default());
    let facts = WindowFacts::default();
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts,
        WindowSize {
            width: 64,
            height: 40,
        },
        &FixedAdvance::default(),
    );
    let scene = UiScene::new(&tree, &selection, &layout(&input), &facts, &AtRest);
    assert!(scene.items().iter().all(|i| i.node != TITLE));
}

#[test]
fn every_item_has_its_own_element_id() {
    // A tree holds at most MAX_SHADOWS shadows a style; an animator's look may hold more,
    // and the ones past the cap are not drawn (an element id each, the 4.11 budget).
    let shadow = Shadow {
        color: Color(0x0000_0080),
        radius: 3.0,
        offset_x: 0.0,
        offset_y: 1.0,
        spread: 0.0,
        blend: None,
    };
    let many: LookOf = Box::new(move |target| Look {
        shadows: vec![shadow; 300],
        ..target.clone()
    });
    let s = scene_of(common::wf_tree());
    let scene = s.draw(&Looks(vec![(CLOSE, many)]));
    let mut ids = std::collections::HashSet::new();
    for item in scene.items() {
        assert!(ids.insert((item.node, item.part)), "{:?} twice", item.part);
    }
    let close_shadows = scene
        .items()
        .iter()
        .filter(|i| i.node == CLOSE && matches!(i.part, Part::Shadow(_)))
        .count();
    assert_eq!(close_shadows, koke_ui::limits::MAX_SHADOWS);
}

fn gradient(stops: usize) -> Fill {
    Fill::Gradient(Gradient {
        shape: None,
        stops: (0..stops)
            .map(|i| Stop {
                offset: i as f32 / stops.max(2) as f32,
                color: Color(0x1000_00FF + i as u32 * 0x0100_0000),
            })
            .collect(),
    })
}

fn fill_of(scene: &UiScene, node: NodeId) -> Fill {
    match &scene
        .items()
        .iter()
        .find(|i| i.node == node && i.part == Part::Fill)
        .unwrap()
        .paint
    {
        Paint::Fill(fill) => fill.clone(),
        other => panic!("{other:?}"),
    }
}

/// J-3792: an animator's gradient of more stops than `STOPS` is drawn with its first 8; one
/// of fewer than 2 draws the target's fill.
#[test]
fn an_animators_gradient_is_bounded_by_the_stops() {
    let s = scene_of(common::wf_tree());
    let many = Looks(vec![(
        OUTER,
        Box::new(|t: &Look| Look {
            fill: Some(gradient(10)),
            ..t.clone()
        }),
    )]);
    let Fill::Gradient(drawn) = fill_of(&s.draw(&many), OUTER) else {
        panic!("a gradient")
    };
    let Some(Fill::Gradient(all)) = Some(gradient(10)) else {
        unreachable!()
    };
    assert_eq!(drawn.stops, all.stops[..8].to_vec());
    let target = fill_of(&s.draw(&AtRest), OUTER);
    for few in [0, 1] {
        let one = Looks(vec![(
            OUTER,
            Box::new(move |t: &Look| Look {
                fill: Some(gradient(few)),
                ..t.clone()
            }),
        )]);
        assert_eq!(fill_of(&s.draw(&one), OUTER), target);
    }
}

/// FLIP (m6-plan 4.3a): the SDF paints fill the box between, an icon keeps its laid-out size
/// at the box's center, a text is placed in the box between (by its alignment).
#[test]
fn a_flip_box_moves_content_without_scaling_it() {
    for content in [Content::Icon(Icon::Maximize), Content::WindowAppIcon] {
        check_content_in_a_flip_box(content);
    }
}

fn check_content_in_a_flip_box(content: Content) {
    let mut decoration = common::wf_decoration();
    let window_app_icon = content == Content::WindowAppIcon;
    decoration.root.children[0]
        .children
        .iter_mut()
        .find(|node| node.id == MAXIMIZE)
        .unwrap()
        .content = content;
    let s = scene_of(Tree::new(decoration).unwrap());
    let laid = s.layout.get(MAXIMIZE).unwrap().frame;
    let between = koke_ui::UiRect::new(
        UiPoint::new(400.0, 2.0),
        koke_geom::Size::new(40.0, 25.0).unwrap(),
    )
    .unwrap();
    let title_between = koke_ui::UiRect::new(
        UiPoint::new(20.0, 3.0),
        koke_geom::Size::new(200.0, 25.0).unwrap(),
    )
    .unwrap();
    let looks = Looks(vec![
        (
            MAXIMIZE,
            Box::new(move |t: &Look| Look {
                frame: between,
                fill: Some(Fill::Solid(Color(0xFFFF_FFFF))),
                ..t.clone()
            }),
        ),
        (
            TITLE,
            Box::new(move |t: &Look| Look {
                frame: title_between,
                ..t.clone()
            }),
        ),
    ]);
    let scene = s.draw(&looks);
    let part = |node, part| {
        scene
            .items()
            .iter()
            .find(|i| i.node == node && i.part == part)
            .unwrap()
    };
    assert_eq!(part(MAXIMIZE, Part::Fill).frame, between);
    let item = part(MAXIMIZE, Part::Content);
    assert_eq!(item.paint == Paint::WindowAppIcon, window_app_icon);
    let icon = item.frame;
    assert_eq!(icon.size(), laid.size());
    assert_eq!(
        (
            icon.left() + icon.width() / 2.0,
            icon.top() + icon.height() / 2.0
        ),
        (420.0, 14.5)
    );
    assert_eq!(part(TITLE, Part::Content).frame, title_between);
}
