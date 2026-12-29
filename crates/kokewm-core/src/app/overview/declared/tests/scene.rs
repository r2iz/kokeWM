// SPDX-License-Identifier: GPL-3.0-or-later
//! One frame's evaluation: the order (depth, then declaration), the nodes neither drawn nor
//! hit, the tint and the clip, the hits near to far, the share's cut.

use koke_geom::Point;

use super::super::mode::{Input, Source, Symbol, View};
use super::super::scene::{Fault, Frame, Scene, Tint, Why};
use super::{
    Config, Out, Ticking, at, checked, close, free_node, group, parts, program, rect, state,
    template, window,
};

fn order(frame: &Frame) -> Vec<(usize, Option<usize>)> {
    frame
        .nodes
        .iter()
        .map(|n| (n.template, n.item.map(|(i, _)| i)))
        .collect()
}

fn p(x: f64, y: f64) -> Point<f64, koke_geom::OutputPhysical> {
    Point::new(x, y)
}

/// Far to near by depth; equal depths in declaration order (template, then item).
#[test]
fn nodes_go_far_to_near_and_ties_keep_the_declaration_order() {
    // Template 0 is once at depth 9 (the run of no item reads the output's rectangle: its
    // depth is a constant here); template 1 is for each item at its bottom edge's depth. Each
    // node's unit square goes to its left edge, as wide and high as its right edge.
    use Out::{Const, In};
    let frame_program = program(
        vec![
            Input::Symbol(Symbol::ItemLeft),
            Input::Symbol(Symbol::ItemBottom),
            Input::Symbol(Symbol::ItemRight),
        ],
        &[
            In(2),
            Const(0.0),
            In(0),
            Const(0.0),
            In(2),
            Const(0.0),
            Const(0.0),
            Const(0.0),
            Const(1.0),
            Const(1.0),
            Const(1.0),
            In(1),
            Const(9.0),
        ],
    );
    let mut once = super::template(View::Group, false);
    once.depth = Some(12);
    let mode = checked(parts(
        Source::OutputWindows,
        vec![once, template(View::Window, true)],
        frame_program,
    ));
    let mut scene = Scene::open(mode, &Config::default());
    let items = [
        window(1, [0.0, 0.0, 10.0, 5.0], rect(0.0, 0.0, 10.0, 10.0)),
        window(2, [20.0, 0.0, 10.0, 9.0], rect(20.0, 0.0, 10.0, 10.0)),
        window(3, [40.0, 0.0, 10.0, 5.0], rect(40.0, 0.0, 10.0, 10.0)),
        window(4, [60.0, 0.0, 10.0, -1.0], rect(60.0, 0.0, 10.0, 10.0)),
    ];
    let mut whole = state();
    whole.output_rect = [0.0, 0.0, 1000.0, 0.0];
    let frame = scene.evaluate(at(0), &whole, &items, &Ticking::new(0));
    assert_eq!(
        order(frame),
        [
            (0, None),
            (1, Some(1)),
            (1, Some(0)),
            (1, Some(2)),
            (1, Some(3))
        ]
    );
    // The hits are the same frame's, near to far: item 3 (nearest) where it is, the once node
    // (farthest, the output's) where nothing else is.
    assert_eq!(
        scene
            .last_frame()
            .hit(p(65.0, 5.0))
            .map(|h| h.item.map(|i| i.0)),
        Some(Some(3))
    );
    assert_eq!(
        scene.last_frame().hit(p(500.0, 300.0)).map(|h| h.template),
        Some(0)
    );
}

/// A node whose corner has `w ≤ ε` (koke-geom's NearPlane), whose depth or transform is not
/// finite, or which shows its back, is neither drawn nor hit that frame.
#[test]
fn nodes_behind_the_eye_not_finite_or_seen_from_behind_are_not_drawn_nor_hit() {
    let mode = checked(parts(
        Source::OutputWindows,
        vec![template(View::Window, true)],
        free_node(),
    ));
    let mut scene = Scene::open(mode, &Config::default());
    // Edges: x scale, x move, w, depth.
    let items = [
        window(1, [1.0, 0.0, 1.0, 0.0], rect(0.0, 0.0, 10.0, 10.0)),
        window(2, [1.0, 0.0, 0.0, 0.0], rect(20.0, 0.0, 10.0, 10.0)),
        window(3, [1.0, 0.0, 1e-7, 0.0], rect(40.0, 0.0, 10.0, 10.0)),
        window(4, [1.0, 0.0, 1.0, f64::NAN], rect(60.0, 0.0, 10.0, 10.0)),
        window(
            5,
            [1.0, f64::INFINITY, 1.0, 0.0],
            rect(80.0, 0.0, 10.0, 10.0),
        ),
        window(6, [-1.0, 210.0, 1.0, 0.0], rect(100.0, 0.0, 10.0, 10.0)),
        window(
            7,
            [1.0, 0.0, 1.0, f64::INFINITY],
            rect(120.0, 0.0, 10.0, 10.0),
        ),
    ];
    let frame = scene.evaluate(at(0), &state(), &items, &Ticking::new(0));
    assert_eq!(order(frame), [(0, Some(0))]);
    // Each node's unit square, moved by its x move: the first is drawn on (0..1)².
    let hits: Vec<_> = [0.5, 2.5, 4.5, 6.5, 8.5, 10.5, 12.5]
        .into_iter()
        .map(|x| frame.hit(p(x, 0.5)).map(|h| h.item.map(|i| i.0)))
        .collect();
    assert_eq!(hits, [Some(Some(0)), None, None, None, None, None, None]);
    // The mirrored one would have drawn over the item's own place had it faced front.
    let mirror =
        koke_geom::Homography::<koke_geom::OutputPhysical, koke_geom::OutputPhysical>::from_rows([
            [-1.0, 0.0, 210.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ]);
    let quad = mirror
        .project(rect(100.0, 0.0, 10.0, 10.0))
        .expect("it projects");
    assert!(!quad.faces_front(), "mirrored: its back");
}

/// The tint is the program's, within [0, 1]; none is 1 and 1. The clip: a GROUP node shows
/// the output, the others their item's content, and a hit outside it misses even where the
/// map reaches.
#[test]
fn the_tint_and_the_clip_are_the_nodes() {
    // The GROUP node: the output at half size moved by the item's left edge; the WINDOW node
    // (its own outputs from 12): its 100 px content at half size moved by the item's top
    // edge, 50 down.
    use Out::{Const, In};
    let frame_program = program(
        vec![
            Input::Symbol(Symbol::ItemLeft),
            Input::Symbol(Symbol::ItemTop),
        ],
        &[
            Const(500.0),
            Const(0.0),
            In(0),
            Const(0.0),
            Const(250.0),
            Const(0.0),
            Const(0.0),
            Const(0.0),
            Const(1.0),
            Const(0.25),
            Const(2.0),
            Const(0.0),
            Const(50.0),
            Const(0.0),
            In(1),
            Const(0.0),
            Const(50.0),
            Const(50.0),
            Const(0.0),
            Const(0.0),
            Const(1.0),
        ],
    );
    let mut plain = template(View::Window, true);
    plain.tint = None;
    plain.transform = 12;
    let mode = checked(parts(
        Source::GroupGrid,
        vec![template(View::Group, true), plain],
        frame_program,
    ));
    let mut scene = Scene::open(mode, &Config::default());
    let items = [group(1, [0.0; 4]), {
        let mut g = group(2, [500.0, 550.0, 0.0, 0.0]);
        g.content = rect(100.0, 100.0, 100.0, 100.0);
        g
    }];
    let frame = scene.evaluate(at(0), &state(), &items, &Ticking::new(0));
    let tints: Vec<Tint> = frame.nodes.iter().map(|n| n.tint).collect();
    assert_eq!(
        tints[..2],
        [Tint {
            brightness: 0.25,
            alpha: 1.0
        }; 2]
    );
    assert!(tints[2..].iter().all(|t| *t
        == Tint {
            brightness: 1.0,
            alpha: 1.0
        }));
    let group_node = &frame.nodes[0];
    assert_eq!(group_node.clip, rect(0.0, 0.0, 1000.0, 500.0));
    let corners = group_node.quad.corners();
    assert!(close(corners[2].x(), 500.0) && close(corners[2].y(), 250.0));
    // Its map takes its clip (the output) to where its unit square's homography puts it.
    let far = group_node.map.map(p(1000.0, 500.0)).expect("it maps");
    assert!(close(far.x(), 500.0) && close(far.y(), 250.0), "{far:?}");
    let window_node = &frame.nodes[3];
    assert_eq!(window_node.clip, rect(100.0, 100.0, 100.0, 100.0));
    // Item 1's window node: half size, moved 500 right: it shows (100..200)² at (550..600, 50..100).
    let hit = frame
        .hit_where(p(560.0, 60.0), |n| n.view == View::Window)
        .expect("a hit");
    assert_eq!(hit.item.map(|i| i.0), Some(1));
    assert!(
        close(hit.at.x(), 120.0) && close(hit.at.y(), 120.0),
        "{:?}",
        hit.at
    );
    assert!(
        frame
            .hit_where(p(520.0, 20.0), |n| n.view == View::Window)
            .is_none(),
        "outside its clip"
    );
    // The GROUP node of item 1 is under it there: the output's point (40, 40).
    let under = frame.hit(p(520.0, 20.0)).expect("the group's node");
    assert_eq!(
        (under.view, under.item.map(|i| i.0)),
        (View::Group, Some(1))
    );
    assert!(close(under.at.x(), 40.0) && close(under.at.y(), 40.0));
}

/// Once the frame's evaluations took more than the share (150 µs), each item left takes its
/// outputs of the frame before by its ID; an item with none is evaluated all the same.
#[test]
fn past_the_share_the_items_left_reuse_the_frame_before() {
    let mode = checked(parts(
        Source::OutputWindows,
        vec![template(View::Window, true)],
        free_node(),
    ));
    let mut scene = Scene::open(mode, &Config::default());
    let item = |n: u32, x: f64| window(n, [1.0, x, 1.0, 0.0], rect(0.0, 0.0, 10.0, 10.0));
    let moves = |frame: &Frame| -> Vec<(usize, f64)> {
        frame
            .nodes
            .iter()
            .map(|n| (n.item.expect("an item").0, n.transform.rows()[0][2]))
            .collect()
    };
    let first: Vec<_> = (0..5).map(|n| item(n, f64::from(n) * 100.0)).collect();
    let frame = scene.evaluate(at(0), &state(), &first[..4], &Ticking::new(0));
    assert_eq!(frame.measured.reused, 0);
    assert_eq!(frame.measured.evaluations, 5);

    // 40 µs a unit: the run of no item, items 0–2 (160 µs); 3 and 4 are past the share.
    let moved: Vec<_> = (0..5)
        .map(|n| item(n, f64::from(n) * 100.0 + 7.0))
        .collect();
    let frame = scene.evaluate(at(16), &state(), &moved, &Ticking::new(40));
    assert_eq!(
        moves(frame),
        [(0, 7.0), (1, 107.0), (2, 207.0), (3, 300.0), (4, 407.0)],
        "item 3 as it was; item 4 had no frame: evaluated"
    );
    assert_eq!(frame.measured.reused, 1);
    assert_eq!(frame.measured.evaluations, 5);
    assert_eq!(frame.measured.sum.as_micros(), 200);
    assert_eq!(frame.measured.longest.as_micros(), 40);

    // The next frame starts at item 3, the first left as it was.
    let frame = scene.evaluate(at(32), &state(), &moved, &Ticking::new(40));
    assert_eq!(
        moves(frame),
        [(0, 7.0), (1, 107.0), (2, 207.0), (3, 307.0), (4, 407.0)]
    );
    assert_eq!(
        frame.measured.reused, 2,
        "items 1 and 2 as they were (and already moved)"
    );

    // Under the share again: every item now.
    let frame = scene.evaluate(at(48), &state(), &moved, &Ticking::new(1));
    assert_eq!(moves(frame).len(), 5);
    assert_eq!(frame.measured.reused, 0);
}

/// The settings: each config path over its constant where the configuration has it; a config
/// input of a program is resolved when the mode opens.
#[test]
fn config_paths_resolve_over_the_constants_when_the_mode_opens() {
    use Out::{Const, In};
    let mut parts = parts(
        Source::GroupRow,
        vec![template(View::Group, false)],
        program(
            vec![Input::Config("effects.cube.zoom".into())],
            &[
                In(0),
                Const(0.0),
                Const(0.0),
                Const(0.0),
                Const(1.0),
                Const(0.0),
                Const(0.0),
                Const(0.0),
                Const(1.0),
                Const(1.0),
                Const(1.0),
                Const(0.0),
            ],
        ),
    );
    parts.background = super::Configured {
        value: 0x1a1a1aff,
        from_config: Some("effects.cube.background".into()),
    };
    let mode = checked(parts);
    let mut config = Config::default();
    config.numbers.insert("effects.cube.zoom".into(), 0.5);
    config
        .colors
        .insert("effects.cube.background".into(), 0x102030ff);
    let mut scene = Scene::open(mode.clone(), &config);
    assert_eq!(scene.settings().background, 0x102030ff);
    let frame = scene.evaluate(at(0), &state(), &[], &Ticking::new(0));
    assert_eq!(frame.nodes[0].transform.rows()[0][0], 0.5);
    let mut unset = Scene::open(mode, &Config::default());
    assert_eq!(unset.settings().background, 0x1a1a1aff);
    assert!(
        unset
            .evaluate(at(0), &state(), &[], &Ticking::new(0))
            .nodes
            .is_empty(),
        "an unknown path reads NaN: not drawn"
    );
}

/// Past the share with units under the line (the watch lets such a mode run: J-6180), an item
/// with no outputs of a frame before is evaluated all the same (it has nothing to reuse), and
/// the cut goes on from where the frame before stopped: no item is left out, and none stays
/// as it was while the mode is open.
#[test]
fn past_the_share_no_item_is_left_out_or_kept_as_it_was() {
    let mode = checked(parts(
        Source::OutputWindows,
        vec![template(View::Window, true)],
        free_node(),
    ));
    let mut scene = Scene::open(mode, &Config::default());
    let items = |moved: f64| -> Vec<_> {
        (0..24u32)
            .map(|n| {
                window(
                    n,
                    [1.0, f64::from(n) * 10.0 + moved, 1.0, 0.0],
                    rect(0.0, 0.0, 10.0, 10.0),
                )
            })
            .collect()
    };
    let moves = |frame: &Frame| -> Vec<f64> {
        frame
            .nodes
            .iter()
            .map(|n| n.transform.rows()[0][2] - n.item.expect("an item").0 as f64 * 10.0)
            .collect()
    };
    // 10 µs a unit: the share holds the run of no item and 15 items of the 24.
    let meter = Ticking::new(10);
    let frame = scene.evaluate(at(0), &state(), &items(0.0), &meter);
    assert_eq!(moves(frame), [0.0; 24], "every item from the first frame");
    let moved = items(1.0);
    scene.evaluate(at(16), &state(), &moved, &meter);
    let frame = scene.evaluate(at(32), &state(), &moved, &meter);
    assert!(frame.measured.reused > 0, "the share still cuts");
    assert_eq!(moves(frame), [1.0; 24], "two frames reach every item");
}

/// A homography is the same map at any scale: a node is hit where it is drawn whatever the
/// scale of the outputs (the map back's `w` is `1 / w`).
#[test]
fn a_node_is_hit_where_it_is_drawn_at_any_scale_of_its_homography() {
    use Out::Const;
    for s in [1e-3, 1.0, 1e7, 1e12] {
        // `s` times the 10 px content's own map: the unit square onto (0..10)².
        let frame_program = program(
            Vec::new(),
            &[
                Const(10.0 * s),
                Const(0.0),
                Const(0.0),
                Const(0.0),
                Const(10.0 * s),
                Const(0.0),
                Const(0.0),
                Const(0.0),
                Const(s),
                Const(1.0),
                Const(1.0),
                Const(0.0),
            ],
        );
        let mode = checked(parts(
            Source::OutputWindows,
            vec![template(View::Window, true)],
            frame_program,
        ));
        let mut scene = Scene::open(mode, &Config::default());
        let items = [window(1, [0.0; 4], rect(0.0, 0.0, 10.0, 10.0))];
        let frame = scene.evaluate(at(0), &state(), &items, &Ticking::new(0));
        assert_eq!(frame.nodes.len(), 1, "{s}: drawn");
        let hit = frame.hit(p(5.0, 4.0)).map(|h| h.at);
        assert!(
            hit.is_some_and(|at| close(at.x(), 5.0) && close(at.y(), 4.0)),
            "{s}: hit where it is drawn: {hit:?}"
        );
        assert!(frame.hit(p(15.0, 4.0)).is_none(), "{s}: not past it");
    }
}

/// F3-1 of the m8 R2 review: a WINDOW node whose item straddles the output's left edge, mapped
/// by finite outputs that put its top corners ±1e308 apart (their `w` just in front of the near
/// plane), is the mode's fault (not finite), as other values that do not project are, rather
/// than a node whose drawing cannot bound it.
#[test]
fn a_node_whose_corners_are_too_far_apart_to_bound_is_not_finite() {
    use Out::Const;
    let frame_program = program(
        Vec::new(),
        &[
            Const(4e302),
            Const(0.0),
            Const(-2e302),
            Const(0.0),
            Const(100.0),
            Const(0.0),
            Const(0.0),
            Const(100.0),
            Const(2e-6),
            Const(1.0),
            Const(1.0),
            Const(0.0),
        ],
    );
    let mode = checked(parts(
        Source::OutputWindows,
        vec![template(View::Window, true)],
        frame_program,
    ));
    let mut scene = Scene::open(mode, &Config::default());
    let items = [window(1, [0.0; 4], rect(-1000.0, 0.0, 2000.0, 100.0))];
    let frame = scene.evaluate(at(0), &state(), &items, &Ticking::new(0));
    assert_eq!(
        (frame.nodes.len(), frame.faults.as_slice()),
        (
            0,
            [Fault {
                template: 0,
                item: Some(0),
                why: Why::NotFinite,
            }]
            .as_slice()
        )
    );
}

/// J-6676 (the SDK's reading, J-6608, J-6633): the run of no item and the mode values'
/// targets read INDEX 0 and the output's logical rectangle as ITEM_*.
#[test]
fn the_run_of_no_item_reads_index_0_and_the_output_s_rectangle() {
    use super::super::mode::ValueParts;
    use Out::{Const, In};
    use koke_ui::Animation;
    use koke_ui::animate::Precision;
    let frame_program = program(
        vec![
            Input::Symbol(Symbol::Index),
            Input::Symbol(Symbol::ItemLeft),
            Input::Symbol(Symbol::ItemTop),
            Input::Symbol(Symbol::ItemRight),
            Input::Value(0),
        ],
        &[
            Const(1.0),
            In(0),
            In(1),
            Const(0.0),
            Const(1.0),
            In(2),
            Const(0.0),
            Const(0.0),
            Const(1.0),
            Const(1.0),
            Const(1.0),
            In(4),
        ],
    );
    let mut mode = parts(
        Source::OutputWindows,
        vec![super::template(View::Group, false)],
        frame_program,
    );
    mode.mode_values.push(ValueParts {
        target: super::target_program(vec![Input::Symbol(Symbol::ItemRight)], &[In(0)]),
        animation: Animation::None,
        precision: Precision::Px,
    });
    let mut scene = Scene::open(checked(mode), &Config::default());
    let mut open = state();
    open.output_rect = [3.0, 5.0, 700.0, 400.0];
    let frame = scene.evaluate(at(0), &open, &[], &Ticking::new(0));
    let node = frame.nodes.first().expect("the node of no item");
    let rows = node.transform.rows();
    assert_eq!((rows[0][1], rows[0][2], rows[1][2]), (0.0, 3.0, 5.0));
    assert_eq!(node.depth, 700.0, "the mode value's target read ITEM_RIGHT");
}

/// J-6687: each item's INDEX is the one the source gives it (a group grid's cell number row by
/// row, holes counted), here 0, 2 and 4 of three groups; the run of no item and a node's
/// place among the items stay the items' order.
#[test]
fn an_item_reads_the_index_its_source_gives_it() {
    use Out::{Const, In};
    let frame_program = program(
        vec![Input::Symbol(Symbol::Index)],
        &[
            Const(100.0),
            Const(0.0),
            In(0),
            Const(0.0),
            Const(50.0),
            Const(0.0),
            Const(0.0),
            Const(0.0),
            Const(1.0),
            Const(1.0),
            Const(1.0),
            Const(0.0),
        ],
    );
    let mode = checked(parts(
        Source::GroupGrid,
        vec![template(View::Group, true)],
        frame_program,
    ));
    let mut scene = Scene::open(mode, &Config::default());
    let items = [
        group(1, [0.0, 0.0, 1000.0, 500.0]),
        group(2, [0.0, 0.0, 1000.0, 500.0]),
        group(3, [0.0, 0.0, 1000.0, 500.0]),
    ];
    let frame = scene.evaluate_indexed(at(0), &state(), &items, &[0.0, 2.0, 4.0], &Ticking::new(0));
    let mut moved: Vec<(usize, f64)> = frame
        .nodes
        .iter()
        .map(|n| (n.item.expect("an item").0, n.transform.rows()[0][2]))
        .collect();
    moved.sort_by_key(|&(i, _)| i);
    assert_eq!(moved, [(0, 0.0), (1, 2.0), (2, 4.0)]);
}
