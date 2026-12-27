// SPDX-License-Identifier: GPL-3.0-or-later
//! O2's L0 and L1 of the declared modes' drawing: the plan of an evaluated frame (order,
//! clips, maps, tints, the nodes left out, the paths), the windows in place, the paths'
//! gates and the hit list of the frame drawn. Frames come from the scene model
//! (`app::overview::declared::scene`) with hand-built KIR1 programs.

#[cfg(feature = "testkit")]
mod fixture;
pub(super) mod modes;

use std::collections::BTreeSet;

use koke_geom::{Homography, OutputPhysical};

use self::modes::{Look, evaluate, groups, homography_of, rect, template, unit_onto, window};
use super::gate::{path_effect, paths_withdrawn};
use super::nodes::{Carried, NodeKey, OpenFrame, Shows, drawable, in_place_alphas, paths, plan};
use crate::app::effects::Effect;
use crate::app::overview::declared::facts::DrawPath;
use crate::app::overview::declared::mode::{ItemId, Source, View};
use crate::app::overview::declared::scene::{Node, Tint};
use crate::app::policy::bridge::policy_window;
use crate::app::policy::bridge::window as wm_window;
use crate::fx::InPlace;
use crate::wm::groups::GroupId;

fn open(source: Source, nodes: Vec<Node>) -> OpenFrame {
    OpenFrame {
        nodes,
        source,
        background: 0x1a1a1aff,
        instance: 1,
        drawing: 1,
        cards: false,
        carried: Vec::new(),
    }
}

fn same_map(
    a: &Homography<OutputPhysical, OutputPhysical>,
    b: &Homography<OutputPhysical, OutputPhysical>,
) -> bool {
    let (a, b) = (a.rows(), b.rows());
    a.iter()
        .flatten()
        .zip(b.iter().flatten())
        .all(|(x, y)| (x - y).abs() < 1e-9)
}

/// The frame's nodes far to near are drawn nearest first, each with its map, its clip and its
/// tint premultiplied; ties keep the declaration's order (the later declared is nearer).
#[test]
fn the_plan_is_the_frame_nearest_first_with_its_maps_clips_and_tints() {
    let output = rect(0.0, 0.0, 640.0, 400.0);
    // Template 0 for each group (depths 3 and 1), template 1 once (depth 2, tinted), template
    // 2 once at template 1's depth.
    let looks = vec![
        Look::each(vec![unit_onto(rect(10.0, 10.0, 100.0, 60.0)); 2]).depths(vec![3.0, 1.0]),
        Look::once(unit_onto(rect(200.0, 20.0, 160.0, 100.0)))
            .tint(0.5, 0.8)
            .depth(2.0),
        Look::once(unit_onto(rect(300.0, 200.0, 160.0, 100.0))).depth(2.0),
    ];
    let templates = vec![
        template(View::Group, true, 0),
        template(View::Group, false, 1),
        template(View::Group, false, 2),
    ];
    let nodes = evaluate(Source::GroupGrid, templates, &looks, &groups(&[1, 2]));
    let frame = open(Source::GroupGrid, nodes);
    let planned = plan(&frame);
    let keys: Vec<NodeKey> = planned.iter().map(|p| p.key).collect();
    let g = |n| Some(ItemId::Group(GroupId(n)));
    assert_eq!(
        keys,
        [
            NodeKey {
                template: 0,
                item: g(2)
            },
            NodeKey {
                template: 2,
                item: None
            },
            NodeKey {
                template: 1,
                item: None
            },
            NodeKey {
                template: 0,
                item: g(1)
            },
        ],
        "nearest first, the later declared nearer at a tie"
    );
    let shows: Vec<Shows> = planned.iter().map(|p| p.shows).collect();
    assert_eq!(
        shows,
        [
            Shows::Group(Some(GroupId(2))),
            Shows::Group(None),
            Shows::Group(None),
            Shows::Group(Some(GroupId(1))),
        ]
    );
    for (p, node) in planned.iter().zip(frame.nodes.iter().rev()) {
        assert_eq!(p.path, DrawPath::Expo);
        assert_eq!(p.clip, output, "a GROUP's clip is the output");
        assert!(same_map(&p.map, &node.map), "{:?}", p.key);
    }
    assert_eq!(planned[2].tint, [0.4, 0.4, 0.4, 0.8], "premultiplied");
    assert_eq!(planned[0].tint, [1.0; 4]);
}

/// A WINDOW node keeps its item's content as its clip, and its frame's homography whatever its
/// kind (a perspective too): the plan draws what the scene maps.
#[test]
fn a_window_node_keeps_its_clip_and_its_perspective() {
    let perspective = homography_of([[200.0, 0.0, 100.0], [0.0, 120.0, 50.0], [0.4, 0.0, 1.0]]);
    let looks = vec![Look::each(vec![perspective; 2])];
    let items = vec![
        window(7, rect(10.0, 20.0, 300.0, 200.0)),
        window(8, rect(50.0, 60.0, 100.0, 80.0)),
    ];
    let nodes = evaluate(
        Source::ShownOutputWindows,
        vec![template(View::Window, true, 0)],
        &looks,
        &items,
    );
    let frame = open(Source::ShownOutputWindows, nodes);
    let planned = plan(&frame);
    assert_eq!(planned.len(), 2);
    for p in &planned {
        assert_eq!(p.path, DrawPath::Switcher);
        let Shows::Window(id) = p.shows else {
            panic!("a window: {:?}", p.shows);
        };
        let item = items
            .iter()
            .find(|i| i.id == ItemId::Window(policy_window(id)))
            .expect("its item");
        assert_eq!(p.clip, item.content);
        assert!(!p.map.is_affine(), "a perspective");
    }
}

/// Each view and source takes its path (J-6658): a GROUP over GROUP_ROW the cube's, over
/// another source the expo's, a WINDOW the switcher's, the windows in place none; a mixed
/// mode draws with each of its paths.
#[test]
fn each_node_takes_its_path_and_a_mixed_mode_all_of_them() {
    let face = unit_onto(rect(0.0, 0.0, 640.0, 400.0));
    let row = evaluate(
        Source::GroupRow,
        vec![template(View::Group, true, 0)],
        &[Look::each(vec![face; 2])],
        &groups(&[3, 4]),
    );
    let row = open(Source::GroupRow, row);
    assert_eq!(paths(&plan(&row)), BTreeSet::from([DrawPath::Cube]));

    let items = vec![window(1, rect(0.0, 0.0, 100.0, 100.0))];
    let mixed = evaluate(
        Source::OutputWindows,
        vec![
            template(View::Window, true, 0),
            template(View::Group, false, 1),
            template(View::WindowsInPlace, true, 2),
        ],
        &[
            Look::each(vec![face]),
            Look::once(face),
            Look::each(vec![unit_onto(rect(0.0, 0.0, 100.0, 100.0))]),
        ],
        &items,
    );
    let mixed = open(Source::OutputWindows, mixed);
    assert_eq!(
        paths(&plan(&mixed)),
        BTreeSet::from([DrawPath::Switcher, DrawPath::Expo])
    );
}

/// m8-plan 3.3 (J-8442): a window the mode carries is planned in front of every node, on the
/// expo's path (a key of its template and its window, apart from the tiles'), that window from
/// its thumbnail with its map, clip and tint, no panels; over a group row (the cube's faces)
/// none is planned.
#[test]
fn a_carried_window_is_planned_in_front_on_the_expo_s_path() {
    let tile = unit_onto(rect(10.0, 10.0, 100.0, 60.0));
    let nodes = |source| {
        evaluate(
            source,
            vec![template(View::Group, true, 0)],
            &[Look::each(vec![tile; 2])],
            &groups(&[1, 2]),
        )
    };
    let id = wm_window(modes::policy_id(7));
    let carried = Carried {
        window: id,
        template: 0,
        map: unit_onto(rect(300.0, 200.0, 50.0, 40.0)),
        clip: rect(0.0, 0.0, 640.0, 400.0),
        tint: Tint {
            brightness: 0.5,
            alpha: 1.0,
        },
    };
    let mut frame = open(Source::GroupGrid, nodes(Source::GroupGrid));
    frame.carried = vec![carried];
    let planned = plan(&frame);
    assert_eq!(planned.len(), 3);
    let front = &planned[0];
    assert_eq!(
        front.key,
        NodeKey {
            template: 0,
            item: Some(ItemId::Window(policy_window(id)))
        }
    );
    assert_eq!(front.path, DrawPath::Expo);
    assert_eq!(front.shows, Shows::Window(id));
    assert!(same_map(&front.map, &carried.map));
    assert_eq!(front.clip, carried.clip);
    assert_eq!(front.tint, [0.5, 0.5, 0.5, 1.0]);
    assert!(!front.panels);
    assert_eq!(paths(&planned), BTreeSet::from([DrawPath::Expo]));

    let mut row = open(Source::GroupRow, nodes(Source::GroupRow));
    row.carried = vec![carried];
    let planned = plan(&row);
    assert_eq!(planned.len(), 2, "no face carries a window");
    assert_eq!(paths(&planned), BTreeSet::from([DrawPath::Cube]));
}

/// The windows in place are fx's, not the scene's: not planned, still hit. A GROUP of a window
/// item and a WINDOW of a group item have no view of their item: neither drawn nor hit.
#[test]
fn the_nodes_the_scene_leaves_out() {
    let face = unit_onto(rect(0.0, 0.0, 640.0, 400.0));
    let items = vec![window(1, rect(0.0, 0.0, 100.0, 100.0))];
    let nodes = evaluate(
        Source::OutputWindows,
        vec![
            template(View::Group, true, 0),
            template(View::WindowsInPlace, true, 1),
        ],
        &[
            Look::each(vec![face]),
            Look::each(vec![unit_onto(rect(0.0, 0.0, 100.0, 100.0))]),
        ],
        &items,
    );
    assert_eq!(nodes.len(), 2, "the scene draws both");
    let frame = open(Source::OutputWindows, nodes);
    assert!(plan(&frame).is_empty());
    let kept: Vec<View> = (frame.nodes.iter())
        .filter(|n| drawable(n, frame.source))
        .map(|n| n.view)
        .collect();
    assert_eq!(kept, [View::WindowsInPlace]);

    let grid = evaluate(
        Source::GroupGrid,
        vec![template(View::Window, true, 0)],
        &[Look::each(vec![face])],
        &groups(&[1]),
    );
    let grid = open(Source::GroupGrid, grid);
    assert!(plan(&grid).is_empty());
    assert!(!drawable(&grid.nodes[0], grid.source));
}

/// T-K6.1 (judgment-log 142.7; it replaces J-6754's emphasis): the windows in place are per
/// window: each window item at the largest alpha of its WINDOWS_IN_PLACE nodes, while the items
/// at 1, the items without such a node drawn and every other window are not named (whole); in
/// front the window of alpha 1 when every other item's is below 1 (one at least) and the frame
/// draws no WINDOW node of its item (D4 (a)): ties, a largest below 1 and a mode that shows its
/// windows on cards (partial alphas while its cards lift them) bring none in front. A node of no
/// item names none; none when every window shows whole (a lone item too: J-6991).
#[test]
fn in_place_alphas_are_per_window_for_the_modes_items() {
    let place = unit_onto(rect(0.0, 0.0, 100.0, 100.0));
    let nowhere = homography_of([[0.0, 0.0, 10.0], [0.0, 0.0, 10.0], [0.0, 0.0, 1.0]]);
    let items = vec![
        window(1, rect(0.0, 0.0, 100.0, 100.0)),
        window(2, rect(0.0, 0.0, 100.0, 100.0)),
        window(3, rect(0.0, 0.0, 100.0, 100.0)),
    ];
    let in_place = |templates: Vec<_>, looks: &[Look]| {
        let nodes = evaluate(Source::ShownOutputWindows, templates, looks, &items);
        in_place_alphas(&open(Source::ShownOutputWindows, nodes))
    };
    let id = |n| wm_window(modes::policy_id(n));
    let each = |alphas: Vec<f64>| Look::each(vec![place; 3]).alphas(alphas);
    let in_place_only = || vec![template(View::WindowsInPlace, true, 0)];
    let named = |alphas: &[(u32, f64)], front: Option<u32>| {
        Some(InPlace {
            alphas: alphas.iter().map(|&(n, a)| (id(n), a)).collect(),
            front: front.map(id),
        })
    };
    assert_eq!(
        in_place(in_place_only(), &[each(vec![0.0, 0.3, 1.0])]),
        named(&[(1, 0.0), (2, 0.3)], Some(3)),
        "each its own; the unique whole one in front"
    );
    assert_eq!(
        in_place(in_place_only(), &[each(vec![1.0, 0.3, 1.0])]),
        named(&[(2, 0.3)], None),
        "a tie: none in front"
    );
    assert_eq!(
        in_place(in_place_only(), &[each(vec![0.6, 0.6, 0.8])]),
        named(&[(1, 0.6), (2, 0.6), (3, 0.8)], None),
        "the largest below 1: none in front"
    );
    assert_eq!(in_place(in_place_only(), &[each(vec![1.0; 3])]), None);
    assert_eq!(
        in_place(
            in_place_only(),
            &[Look::each(vec![nowhere, nowhere, place]).alphas(vec![0.0, 0.0, 1.0])]
        ),
        None,
        "a lone item whole: nothing to dim, none in front"
    );
    assert_eq!(
        in_place(
            in_place_only(),
            &[Look::each(vec![place, nowhere, place]).alphas(vec![0.0, 0.0, 1.0])]
        ),
        named(&[(1, 0.0)], Some(3)),
        "an item whose node is not drawn: not named"
    );
    let two = vec![
        template(View::WindowsInPlace, true, 0),
        template(View::WindowsInPlace, true, 1),
    ];
    assert_eq!(
        in_place(two, &[each(vec![0.2, 0.5, 1.0]), each(vec![0.4, 0.1, 1.0])]),
        named(&[(1, 0.4), (2, 0.5)], Some(3)),
        "the largest of a window's nodes"
    );
    let lifts = vec![
        template(View::Window, true, 0),
        template(View::WindowsInPlace, true, 1),
    ];
    assert_eq!(
        in_place(
            lifts,
            &[Look::each(vec![place; 3]), each(vec![0.0, 0.4, 1.0])]
        ),
        named(&[(1, 0.0), (2, 0.4)], None),
        "D4: a mode that lifts its windows onto cards brings none in front"
    );
    let once = vec![template(View::WindowsInPlace, false, 0)];
    assert_eq!(
        in_place(once, &[Look::once(place).tint(1.0, 0.3)]),
        None,
        "a node of no item"
    );
    let none = vec![template(View::Window, true, 0)];
    assert_eq!(in_place(none, &[Look::each(vec![place; 3])]), None);
}

/// D4 (a) by the mode (judgment-log 142.10; the part-2 reader's m2): a mode that declares
/// WINDOW templates brings no window in front, even in a frame that draws none of its cards
/// (a card hidden: edge-on, behind, out of its slot) while that window's item is whole and the
/// others below 1; the same frame of a mode without cards (the fast switcher's) brings it in
/// front.
#[test]
fn a_mode_with_cards_brings_no_window_in_front() {
    let looks =
        vec![Look::each(vec![unit_onto(rect(0.0, 0.0, 100.0, 60.0)); 2]).alphas(vec![1.0, 0.5])];
    let items = [
        window(1, rect(0.0, 0.0, 100.0, 60.0)),
        window(2, rect(200.0, 0.0, 100.0, 60.0)),
    ];
    let nodes = evaluate(
        Source::ShownOutputWindows,
        vec![template(View::WindowsInPlace, true, 0)],
        &looks,
        &items,
    );
    let mut frame = open(Source::ShownOutputWindows, nodes);
    let id = |n| wm_window(modes::policy_id(n));
    assert_eq!(
        in_place_alphas(&frame).and_then(|p| p.front),
        Some(id(1)),
        "no cards: the whole one in front"
    );
    frame.cards = true;
    assert_eq!(
        in_place_alphas(&frame).and_then(|p| p.front),
        None,
        "a mode with cards: none in front"
    );
}

/// Each path goes through today's effect of its name (the markers and `kokectl` do not change),
/// and the budget's withdrawal of any of a mode's paths ends it.
#[test]
fn the_paths_go_through_todays_effects() {
    assert_eq!(path_effect(DrawPath::Expo), Effect::Expo);
    assert_eq!(path_effect(DrawPath::Cube), Effect::Cube);
    assert_eq!(path_effect(DrawPath::Switcher), Effect::Switcher);
    let mixed = BTreeSet::from([DrawPath::Expo, DrawPath::Switcher]);
    assert!(paths_withdrawn(&mixed, &[Effect::Switcher]));
    assert!(!paths_withdrawn(&mixed, &[Effect::Cube, Effect::Zap]));
    assert!(!paths_withdrawn(&BTreeSet::new(), &[Effect::Expo]));
}
