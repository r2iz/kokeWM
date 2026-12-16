// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the hit table (m6-plan 3.34, 4.5: children first, the resize edge's bands and
//! corners, rounded corners; 4.3a: a node absent from a combination is not hit).

mod common;

use common::{BAR, CLOSE, FOCUSED, FOCUSED_MAXIMIZED, OUTER, RESTORE, TITLE, around_client};
use koke_ui::{
    Action, Combination, Edges, FixedAdvance, Hit, HitTable, LayoutInput, Length, Node, NodeId,
    PointerState, Role, Selection, Style, Tree, UiPoint, WindowFacts, WindowSize, layout,
};

fn table(tree: &Tree, combination: u8, w: u32, h: u32) -> HitTable {
    let s = Selection::new(tree, Combination(combination), &PointerState::default());
    let input = LayoutInput::new(
        tree,
        &s,
        &WindowFacts {
            title: "kokeWM",
            ..WindowFacts::default()
        },
        WindowSize {
            width: w,
            height: h,
        },
        &FixedAdvance::default(),
    );
    HitTable::new(tree, &s, &layout(&input))
}

fn at(x: f64, y: f64) -> UiPoint {
    UiPoint::new(x, y)
}

fn resize(top: bool, right: bool, bottom: bool, left: bool) -> Option<Hit> {
    Some(Hit::Decoration {
        node: OUTER,
        action: Action::Resize {
            edges: Edges {
                top,
                bottom,
                left,
                right,
            },
            node: OUTER,
        },
    })
}

fn role(node: NodeId, role: Role, of: NodeId) -> Option<Hit> {
    Some(Hit::Decoration {
        node,
        action: Action::Role { role, node: of },
    })
}

#[test]
fn the_wf_hit_table() {
    let t = table(&common::wf_tree(), FOCUSED, 640, 400);
    let rows: &[((f64, f64), Option<Hit>)] = &[
        ((1.0, 1.0), resize(true, false, false, true)),
        ((100.0, 1.0), resize(true, false, false, false)),
        ((15.0, 2.0), resize(true, false, false, true)),
        ((17.0, 2.0), resize(true, false, false, false)),
        ((645.0, 1.0), resize(true, true, false, false)),
        ((1.0, 100.0), resize(false, false, false, true)),
        ((645.0, 100.0), resize(false, true, false, false)),
        ((1.0, 420.0), resize(false, false, true, true)),
        ((100.0, 429.0), resize(false, false, true, false)),
        // The bar's top pixel is in the band and the bar wins (children first).
        ((100.0, 3.5), role(TITLE, Role::Title, BAR)),
        ((5.0, 3.5), role(BAR, Role::Title, BAR)),
        ((50.0, 10.0), role(TITLE, Role::Title, BAR)),
        ((625.0, 10.0), role(CLOSE, Role::Close, CLOSE)),
        ((605.0, 10.0), role(NodeId(5), Role::Maximize, NodeId(5))),
        ((582.0, 10.0), role(NodeId(4), Role::Minimize, NodeId(4))),
        ((3.0, 28.0), Some(Hit::ClientArea)),
        ((100.0, 427.5), Some(Hit::ClientArea)),
        ((646.0, 10.0), None),
        ((-1.0, 10.0), None),
    ];
    for &((x, y), hit) in rows {
        assert_eq!(t.at(at(x, y)), hit, "at {x},{y}");
    }
}

#[test]
fn an_absent_node_is_not_hit_and_its_twin_is() {
    let t = table(&common::wf_tree(), FOCUSED_MAXIMIZED, 640, 400);
    assert_eq!(
        t.at(at(605.0, 10.0)),
        role(RESTORE, Role::Maximize, RESTORE)
    );
}

#[test]
fn rounded_corners_are_cut() {
    let child = Node::boxed(2, vec![])
        .with_role(Role::Custom)
        .with_style(Style {
            width: Some(Length::Px(100.0)),
            height: Some(Length::Px(100.0)),
            corner_radius: Some(10.0),
            shrink: Some(0.0),
            ..Style::default()
        });
    let mut d = common::decoration(around_client(1, vec![child]));
    d.insets.left = 100;
    let t = table(&Tree::new(d).unwrap(), 0, 10, 100);
    let outer = Some(Hit::Decoration {
        node: NodeId(1),
        action: Action::None,
    });
    let custom = role(NodeId(2), Role::Custom, NodeId(2));
    assert_eq!(t.at(at(1.0, 1.0)), outer);
    assert_eq!(t.at(at(4.0, 4.0)), custom);
    assert_eq!(t.at(at(50.0, 0.5)), custom);
    assert_eq!(t.at(at(99.0, 99.0)), outer);
    assert_eq!(t.at(at(95.0, 95.0)), custom);
}

#[test]
fn a_resize_edge_of_its_own_edges_and_band() {
    let mut edge = Node::boxed(2, vec![])
        .with_role(Role::ResizeEdge)
        .with_style(Style {
            width: Some(Length::Px(100.0)),
            shrink: Some(0.0),
            ..Style::default()
        });
    edge.edges = Some(Edges {
        right: true,
        bottom: true,
        ..Edges::default()
    });
    edge.edge_band = Some(10);
    let root = around_client(1, vec![edge]).with_role(Role::Move);
    let mut d = common::decoration(root);
    d.insets.left = 100;
    let t = table(&Tree::new(d).unwrap(), 0, 10, 100);
    let on = |edges| {
        Some(Hit::Decoration {
            node: NodeId(2),
            action: Action::Resize {
                edges,
                node: NodeId(2),
            },
        })
    };
    let right = Edges {
        right: true,
        ..Edges::default()
    };
    let corner = Edges {
        right: true,
        bottom: true,
        ..Edges::default()
    };
    assert_eq!(t.at(at(95.0, 50.0)), on(right));
    assert_eq!(t.at(at(95.0, 85.0)), on(corner));
    assert_eq!(
        t.at(at(86.0, 95.0)),
        on(corner),
        "16 px along the bottom from the corner"
    );
    let bottom = Edges {
        bottom: true,
        ..Edges::default()
    };
    assert_eq!(t.at(at(80.0, 95.0)), on(bottom));
    // Inside, off its bands: its ancestors' role (a resize edge's role acts in its bands).
    assert_eq!(t.at(at(50.0, 50.0)), role(NodeId(2), Role::Move, NodeId(1)));
    assert_eq!(t.at(at(5.0, 50.0)), role(NodeId(2), Role::Move, NodeId(1)));
}

#[test]
fn a_band_wider_than_32_is_clamped() {
    let mut d = common::wf_decoration();
    d.root.edge_band = Some(1000);
    let t = table(&Tree::new(d).unwrap(), FOCUSED, 640, 400);
    // 32 px in from the right; the client area covers x < 643.
    assert_eq!(t.at(at(644.0, 200.0)), resize(false, true, false, false));
    assert_eq!(t.at(at(642.0, 200.0)), Some(Hit::ClientArea));
}

#[test]
fn the_hovered_nodes_are_the_topmost_and_its_ancestors() {
    let t = table(&common::wf_tree(), FOCUSED, 640, 400);
    assert_eq!(t.hovered_at(at(50.0, 10.0)), [OUTER, BAR, TITLE]);
    assert_eq!(t.hovered_at(at(1.0, 100.0)), [OUTER]);
    assert!(t.hovered_at(at(100.0, 100.0)).is_empty(), "the client area");
    assert!(t.hovered_at(at(900.0, 100.0)).is_empty());
}

#[test]
fn hits_follow_the_layout_not_the_draw_only_transform() {
    let mut d = common::wf_decoration();
    d.root.children[0].children[4].style.offset = Some(koke_ui::Vec2 { x: -200.0, y: 0.0 });
    d.root.children[0].children[4].style.scale = Some(koke_ui::Vec2 { x: 3.0, y: 3.0 });
    let t = table(&Tree::new(d).unwrap(), FOCUSED, 640, 400);
    assert_eq!(t.at(at(625.0, 10.0)), role(CLOSE, Role::Close, CLOSE));
    assert_eq!(t.at(at(425.0, 10.0)), role(TITLE, Role::Title, BAR));
}

/// A resize edge node of every edge, `w` × `h` at the decoration's origin, its band `band`,
/// and its hit table.
fn small_edge(w: u32, h: u32, band: u32) -> HitTable {
    let mut edge = Node::boxed(2, vec![])
        .with_role(Role::ResizeEdge)
        .with_style(Style {
            width: Some(Length::Px(w as f32)),
            height: Some(Length::Px(h as f32)),
            shrink: Some(0.0),
            ..Style::default()
        });
    edge.edge_band = Some(band);
    let mut d = common::decoration(around_client(1, vec![edge]));
    d.insets.left = 100;
    let tree = Tree::new(d).unwrap();
    let s = Selection::new(&tree, Combination(0), &PointerState::default());
    let input = LayoutInput::new(
        &tree,
        &s,
        &WindowFacts::default(),
        WindowSize {
            width: 10,
            height: 100,
        },
        &FixedAdvance::default(),
    );
    let laid = layout(&input);
    let frame = laid.get(NodeId(2)).expect("laid out").frame;
    assert_eq!(
        (frame.left(), frame.top(), frame.width(), frame.height()),
        (0.0, 0.0, f64::from(w), f64::from(h)),
        "the edge's box"
    );
    HitTable::new(&tree, &s, &laid)
}

fn edges_at(t: &HitTable, x: f64, y: f64) -> Option<Edges> {
    match t.at(at(x, y)) {
        Some(Hit::Decoration {
            action: Action::Resize { edges, .. },
            ..
        }) => Some(edges),
        _ => None,
    }
}

fn edges(top: bool, right: bool, bottom: bool, left: bool) -> Option<Edges> {
    Some(Edges {
        top,
        bottom,
        left,
        right,
    })
}

#[test]
fn a_narrow_box_resolves_each_axis_to_its_nearer_side() {
    // 20 wide: both corner reaches (16) cover x = 10; the tie goes to the left.
    let t = small_edge(20, 100, 4);
    assert_eq!(edges_at(&t, 10.0, 1.0), edges(true, false, false, true));
    assert_eq!(edges_at(&t, 11.0, 1.0), edges(true, true, false, false));
    assert_eq!(edges_at(&t, 9.0, 99.0), edges(false, false, true, true));
    // 25 high: (1, 10) is 10 from the top and 15 from the bottom.
    let t = small_edge(100, 25, 4);
    assert_eq!(edges_at(&t, 1.0, 10.0), edges(true, false, false, true));
    assert_eq!(edges_at(&t, 1.0, 15.0), edges(false, false, true, true));
    assert_eq!(edges_at(&t, 1.0, 12.5), edges(true, false, false, true));
}

#[test]
fn a_band_wider_than_half_the_box_takes_the_nearer_edge() {
    // 40 high, band 32: the top band (y < 32) and the bottom one (y >= 8) overlap.
    let t = small_edge(100, 40, 32);
    assert_eq!(edges_at(&t, 50.0, 10.0), edges(true, false, false, false));
    assert_eq!(edges_at(&t, 50.0, 30.0), edges(false, false, true, false));
    assert_eq!(edges_at(&t, 50.0, 20.0), edges(true, false, false, false));
}

#[test]
fn opposite_edges_never_come_together() {
    for w in [1, 2, 3, 7, 8, 16, 20, 31, 32, 33, 40, 64] {
        for h in [1, 5, 8, 15, 16, 25, 32, 40, 64, 100] {
            for band in [0, 1, 4, 8, 16, 20, 32] {
                let t = small_edge(w, h, band);
                let (wf, hf, bf) = (f64::from(w), f64::from(h), f64::from(band));
                for i in 0..2 * w {
                    for j in 0..2 * h {
                        let (x, y) = (f64::from(i) / 2.0 + 0.25, f64::from(j) / 2.0 + 0.25);
                        let got = edges_at(&t, x, y);
                        let in_band = x < bf || wf - x <= bf || y < bf || hf - y <= bf;
                        let at = format!("{w}x{h} band {band} at {x},{y}: {got:?}");
                        assert_eq!(got.is_some(), in_band, "{at}");
                        if let Some(e) = got {
                            assert!(!(e.left && e.right) && !(e.top && e.bottom), "{at}");
                            assert!(!e.is_empty(), "{at}");
                        }
                    }
                }
            }
        }
    }
}
