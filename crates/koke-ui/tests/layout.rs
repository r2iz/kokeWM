// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the table of `koke_ui::layout` (m6-plan 3.30: the fixed insets and the client area;
//! WF's values of 4.5), where a layout runs, and the boxes FLIP moves.

mod common;

use std::sync::Arc;

use common::{
    BAR, CLIENT, CLOSE, FOCUSED, FOCUSED_MAXIMIZED, MAXIMIZE, MINIMIZE, OUTER, RESTORE, TITLE,
    around_client, decoration, wf_tree,
};
use koke_ui::limits::SYNC_LAYOUT_NODES;
use koke_ui::{
    Combination, Content, Direction, FixedAdvance, Insets, Instance, Layout, LayoutInput, Length,
    Mask, Node, NodeId, Op, Place, PointerState, Selection, Sides, Style, Target, Text, Tree,
    UiRect, WindowFacts, WindowSize, layout,
};

fn laid_out(tree: &Tree, combination: u8, title: &str, w: u32, h: u32) -> Layout {
    let selection = Selection::new(tree, Combination(combination), &PointerState::default());
    let facts = WindowFacts {
        title,
        ..WindowFacts::default()
    };
    let input = LayoutInput::new(
        tree,
        &selection,
        &facts,
        WindowSize {
            width: w,
            height: h,
        },
        &FixedAdvance::default(),
    );
    layout(&input)
}

fn frame(layout: &Layout, id: NodeId) -> (f64, f64, f64, f64) {
    let f: UiRect = layout.get(id).expect("laid out").frame;
    (f.left(), f.top(), f.width(), f.height())
}

#[test]
fn the_wf_tree_lays_out_like_wf() {
    let l = laid_out(&wf_tree(), FOCUSED, "kokeWM", 640, 400);
    let o = l.outer();
    assert_eq!((o.width(), o.height()), (646.0, 431.0));
    assert_eq!(frame(&l, OUTER), (0.0, 0.0, 646.0, 431.0));
    assert_eq!(frame(&l, BAR), (3.0, 3.0, 640.0, 25.0));
    // 632 px inside the bar's padding, three buttons of 17.5 and their margins of 4.
    assert_eq!(frame(&l, TITLE), (7.0, 3.0, 567.5, 25.0));
    assert_eq!(frame(&l, MINIMIZE), (578.5, 6.75, 17.5, 17.5));
    assert_eq!(frame(&l, MAXIMIZE), (600.0, 6.75, 17.5, 17.5));
    assert_eq!(frame(&l, CLOSE), (621.5, 6.75, 17.5, 17.5));
    assert!(l.get(RESTORE).is_none(), "absent nodes are not laid out");
    assert_eq!(frame(&l, CLIENT), (3.0, 28.0, 640.0, 400.0));
    assert_eq!(l.client(), l.get(CLIENT).unwrap().frame);
    let run = l.get(TITLE).unwrap().text.unwrap();
    assert_eq!((run.width, run.height, run.baseline), (60.0, 25.0, 20.0));
}

#[test]
fn the_insets_do_not_hang_on_the_windows_size() {
    let tree = wf_tree();
    for (w, h) in [(1, 1), (100, 50), (640, 400), (3840, 2160)] {
        let l = laid_out(&tree, FOCUSED, "a title", w, h);
        assert_eq!(
            l.insets(),
            Insets {
                top: 28,
                right: 3,
                bottom: 3,
                left: 3
            }
        );
        assert_eq!(frame(&l, CLIENT), (3.0, 28.0, f64::from(w), f64::from(h)));
        assert_eq!(l.outer().width(), f64::from(w) + 6.0);
        assert_eq!(l.outer().height(), f64::from(h) + 31.0);
        // The close button stays at the bar's right end (when the buttons fit).
        let close = frame(&l, CLOSE);
        if w >= 100 {
            assert_eq!(close.0 + close.2, f64::from(w) + 3.0 - 4.0);
        }
    }
}

#[test]
fn a_long_title_shrinks_to_its_room() {
    let tree = wf_tree();
    let long = "x".repeat(300);
    let l = laid_out(&tree, FOCUSED, &long, 640, 400);
    assert_eq!(frame(&l, TITLE).2, 567.5);
    assert_eq!(l.get(TITLE).unwrap().text.unwrap().width, 3000.0);
    // Too narrow a window for the buttons: the title goes to nothing, the buttons stay.
    let l = laid_out(&tree, FOCUSED, &long, 40, 40);
    assert_eq!(frame(&l, TITLE).2, 0.0);
    assert_eq!(frame(&l, CLOSE).2, 17.5);
}

#[test]
fn the_client_areas_size_and_margin_are_not_read() {
    let mut client = Node::new(common::AROUND.0, Content::ClientArea);
    client.style = Style {
        width: Some(Length::Px(10.0)),
        margin: Some(Sides::all(50.0)),
        ..Style::default()
    };
    let root = Node::boxed(1, vec![client]).with_style(Style {
        padding: Some(Sides::all(30.0)),
        ..Style::default()
    });
    let mut d = decoration(root);
    d.insets = Insets::all(5);
    let l = laid_out(&Tree::new(d).unwrap(), 0, "", 200, 100);
    assert_eq!(frame(&l, common::AROUND), (5.0, 5.0, 200.0, 100.0));
    assert_eq!(frame(&l, NodeId(1)), (0.0, 0.0, 210.0, 110.0));
}

#[test]
fn fractions_icons_and_images() {
    let half = Node::boxed(2, vec![]).with_style(Style {
        width: Some(Length::Fraction(0.5)),
        height: Some(Length::Px(10.0)),
        ..Style::default()
    });
    let icon = Node::new(3, Content::Icon(koke_ui::Icon::Close)).with_style(Style {
        font_size: Some(12.0),
        ..Style::default()
    });
    let image = Node::new(4, Content::Image(vec![7; 32]));
    let panel = Node::boxed(5, vec![half, icon, image]).with_style(Style {
        direction: Some(Direction::Column),
        align_items: Some(koke_ui::Align::Start),
        width: Some(Length::Px(100.0)),
        shrink: Some(0.0),
        ..Style::default()
    });
    let mut d = decoration(around_client(1, vec![panel]));
    d.insets.left = 100;
    let l = laid_out(&Tree::new(d).unwrap(), 0, "", 200, 100);
    assert_eq!(frame(&l, NodeId(5)), (0.0, 0.0, 100.0, 100.0));
    assert_eq!(frame(&l, NodeId(2)), (0.0, 0.0, 50.0, 10.0));
    assert_eq!(frame(&l, NodeId(3)), (0.0, 10.0, 12.0, 12.0));
    assert_eq!(frame(&l, NodeId(4)), (0.0, 22.0, 0.0, 0.0));
    assert_eq!(frame(&l, common::AROUND), (100.0, 0.0, 200.0, 100.0));
}

#[test]
fn borders_take_no_room() {
    let child = Node::boxed(2, vec![]).with_style(Style {
        width: Some(Length::Px(10.0)),
        height: Some(Length::Px(10.0)),
        ..Style::default()
    });
    let root = around_client(1, vec![child]).with_style(Style {
        border_width: Some(5.0),
        ..Style::default()
    });
    let mut d = decoration(root);
    d.insets.left = 10;
    let l = laid_out(&Tree::new(d).unwrap(), 0, "", 50, 50);
    assert_eq!(frame(&l, NodeId(2)), (0.0, 0.0, 10.0, 10.0));
}

#[test]
fn where_a_layout_runs() {
    let tree_of = |nodes: u32| {
        let children = (2..nodes).map(|id| Node::boxed(id, vec![])).collect();
        Tree::new(decoration(around_client(1, children))).unwrap()
    };
    let place = |tree: &Tree, combination: u8| {
        let s = Selection::new(tree, Combination(combination), &PointerState::default());
        let input = LayoutInput::new(
            tree,
            &s,
            &WindowFacts::default(),
            WindowSize::default(),
            &FixedAdvance::default(),
        );
        (input.nodes(), input.place())
    };
    // A flat tree of n nodes costs 2n - 1: within the cost bound, its nodes decide.
    let within = (koke_ui::limits::SYNC_LAYOUT_COST as u32).div_ceil(2);
    assert_eq!(place(&tree_of(within), 0), (within as usize, Place::Frame));
    assert_eq!(
        place(&tree_of(within + 1), 0),
        (within as usize + 1, Place::Worker),
        "one more costs past the bound"
    );
    let n = SYNC_LAYOUT_NODES as u32;
    let flat_cost = 2 * SYNC_LAYOUT_NODES - 1;
    let at_most = if flat_cost <= koke_ui::limits::SYNC_LAYOUT_COST {
        Place::Frame
    } else {
        // Since J-5994's bound a flat tree of 256 nodes (cost 511) costs past it (J-5995).
        Place::Worker
    };
    assert_eq!(place(&tree_of(n), 0), (SYNC_LAYOUT_NODES, at_most));
    assert_eq!(
        place(&tree_of(n + 1), 0),
        (SYNC_LAYOUT_NODES + 1, Place::Worker)
    );
    // The nodes laid out count: absent ones do not.
    let mut d = decoration(around_client(
        1,
        (2..within + 1).map(|id| Node::boxed(id, vec![])).collect(),
    ));
    d.space.atoms = vec![koke_ui::Atom::State(koke_ui::StateAtom::Focused)];
    d.root.children[0].present = Some(Mask::of([1]));
    let tree = Tree::new(d).unwrap();
    assert_eq!(place(&tree, 0), (within as usize, Place::Frame));
    assert_eq!(place(&tree, 1), (within as usize + 1, Place::Worker));
}

#[test]
fn flip_finds_what_moved_appeared_and_left() {
    let tree = wf_tree();
    let normal = laid_out(&tree, FOCUSED, "kokeWM", 640, 400);
    let maximized = laid_out(&tree, FOCUSED_MAXIMIZED, "kokeWM", 640, 400);
    let flip = maximized.flip_from(&normal);
    assert!(flip.moved.is_empty());
    assert_eq!(flip.appeared, [RESTORE]);
    assert_eq!(flip.left.len(), 1);
    assert_eq!(flip.left[0].id, MAXIMIZE);
    assert_eq!(flip.left[0].frame, normal.get(MAXIMIZE).unwrap().frame);

    let slot = Arc::new(tree);
    let window = Instance::with_diff(slot, vec![Op::Remove(MINIMIZE)]).unwrap();
    let fewer = laid_out(window.tree(), FOCUSED, "kokeWM", 640, 400);
    let flip = fewer.flip_from(&normal);
    let title = flip
        .moved
        .iter()
        .find(|m| m.id == TITLE)
        .expect("the title widened");
    assert_eq!(title.from.width(), 567.5);
    assert_eq!(title.to.width(), 589.0);
    assert_eq!(title.offset(), (0.0, 0.0));
    assert_eq!(
        flip.left.iter().map(|l| l.id).collect::<Vec<_>>(),
        [MINIMIZE]
    );
    assert!(flip.moved.iter().all(|m| m.id != MAXIMIZE && m.id != CLOSE));
}

#[test]
fn the_client_area_never_flips() {
    let tree = wf_tree();
    let before = laid_out(&tree, FOCUSED, "", 640, 400);
    let insets = Op::SetInsets {
        insets: Insets::all(10),
        cases: Vec::new(),
    };
    let after = laid_out(
        &tree.patched(&[insets], Target::Slot).unwrap(),
        FOCUSED,
        "",
        640,
        400,
    );
    let flip = after.flip_from(&before);
    assert!(flip.moved.iter().all(|m| m.id != CLIENT));
    assert!(flip.moved.iter().any(|m| m.id == OUTER));
}

#[test]
fn an_app_id_text() {
    let text = Node::new(2, Content::Text(Text::WindowAppId));
    let tree = Tree::new(decoration(around_client(1, vec![text]))).unwrap();
    let s = Selection::new(&tree, Combination(0), &PointerState::default());
    let facts = WindowFacts {
        app_id: "foot",
        ..WindowFacts::default()
    };
    let input = LayoutInput::new(
        &tree,
        &s,
        &facts,
        WindowSize::default(),
        &FixedAdvance::default(),
    );
    let l = layout(&input);
    assert_eq!(
        l.get(NodeId(2)).unwrap().text.unwrap().width,
        4.0 * 13.0 * 0.5
    );
    assert_eq!(input.window(), WindowSize::default());
}

// --- The cost of deep nesting (the user's answer J-4253; m6-plan 5 U5's C3-4 note). ---

/// `chains` chains of `per` nested boxes (padding and margin 1) above the client area, the
/// deepest a box with no children; columns, or rows and columns alternating; growing when
/// `grow`.
fn nested(chains: u32, per: u32, alternate: bool, grow: bool) -> Tree {
    nested_over(chains, per, alternate, grow, false)
}

/// [`nested`], a text in the deepest box of each chain when `text`.
fn nested_over(chains: u32, per: u32, alternate: bool, grow: bool, text: bool) -> Tree {
    let padded = |direction| Style {
        direction: Some(direction),
        padding: Some(Sides::all(1.0)),
        margin: Some(Sides::all(1.0)),
        grow: grow.then_some(1.0),
        ..Style::default()
    };
    let mut id = 1;
    let made = (0..chains)
        .map(|_| {
            id += 1;
            let foot = text
                .then(|| Node::new(50_000 + id, Content::Text(Text::Literal("Title".into()))))
                .into_iter()
                .collect();
            let mut node = Node::boxed(id, foot).with_style(padded(Direction::Column));
            for depth in 1..per {
                let direction = if alternate && depth % 2 == 0 {
                    Direction::Row
                } else {
                    Direction::Column
                };
                id += 1;
                node = Node::boxed(id, vec![node]).with_style(padded(direction));
            }
            node
        })
        .collect();
    let mut root = around_client(1, made);
    root.style.direction = Some(Direction::Column);
    Tree::new(decoration(root)).expect("a valid tree")
}

fn input_of(tree: &Tree) -> LayoutInput {
    let s = Selection::new(tree, Combination(0), &PointerState::default());
    LayoutInput::new(
        tree,
        &s,
        &WindowFacts::default(),
        WindowSize {
            width: 1920,
            height: 1080,
        },
        &FixedAdvance::default(),
    )
}

#[expect(
    clippy::disallowed_methods,
    reason = "how long a layout takes is wall time; layout takes no clock"
)]
fn took(input: &LayoutInput) -> std::time::Duration {
    let started = std::time::Instant::now();
    std::hint::black_box(layout(std::hint::black_box(input)));
    started.elapsed()
}

/// Each box of a chain in one direction measured its child twice over, so that the layout
/// doubled with each level (C3-4: 67 ms at 16 levels in a release build); it grows with the
/// nodes now, in any build.
#[test]
fn a_deep_chain_of_boxes_lays_out_in_time_that_grows_with_its_nodes() {
    let input = input_of(&nested(1, 20, false, true));
    took(&input);
    let fastest = (0..3).map(|_| took(&input)).min().expect("three runs");
    assert!(
        fastest < std::time::Duration::from_millis(50),
        "a chain of 20 boxes took {fastest:?}"
    );
}

/// C3-4 (m6-plan 5 U5's note; the user's answer J-4253): the nested boxes U5E measured over
/// 0.87 ms, the frame's share of one window's layout, lay out within it at the p99 of 500
/// runs in a release build: a chain of 16 columns, a chain of 63 growing columns, and four
/// chains of 63 growing boxes, rows and columns alternating (254 nodes). So does the
/// costliest shape the safety net keeps in the frame: as many chains of 7 such boxes, a
/// text at the foot of each, as stay in the frame.
#[test]
#[ignore = "a measurement: run in a release build (m6-plan 5 U5, C3-4)"]
fn deep_nesting_lays_out_within_the_frames_share() {
    if cfg!(debug_assertions) {
        panic!("a measurement of a release build");
    }
    let share = std::time::Duration::from_micros(870);
    let at_the_bound = (1..)
        .map(|chains| nested_over(chains, 7, true, true, true))
        .take_while(|tree| input_of(tree).place() == Place::Frame)
        .last()
        .expect("one chain is in the frame");
    let mut over = Vec::new();
    for (name, tree) in [
        ("16 columns", nested(1, 16, false, false)),
        ("63 growing columns", nested(1, 63, false, true)),
        ("4 x 63 alternating, growing", nested(4, 63, true, true)),
        ("chains of 7 with texts at the bound", at_the_bound),
    ] {
        let input = input_of(&tree);
        for _ in 0..20 {
            took(&input);
        }
        let mut runs: Vec<_> = (0..500).map(|_| took(&input)).collect();
        runs.sort();
        let (p99, longest) = (runs[495], runs[499]);
        eprintln!(
            "deep nesting {name}: {} nodes, cost {}, p99 {p99:?}, longest {longest:?}",
            input.nodes(),
            input.cost()
        );
        if p99 > share {
            over.push(format!("{name}: p99 {p99:?}"));
        }
    }
    assert!(over.is_empty(), "over {share:?}: {over:?}");
}

/// The safety net (the user's answer J-4253): a tree nested deep enough is laid out on the
/// worker however few its nodes; each node costs its depth, up to
/// [`LAYOUT_COST_DEPTH`](koke_ui::limits::LAYOUT_COST_DEPTH), and a tree of more than
/// [`SYNC_LAYOUT_COST`](koke_ui::limits::SYNC_LAYOUT_COST) goes to the worker.
#[test]
fn a_deep_or_costly_tree_is_laid_out_on_the_worker_however_few_its_nodes() {
    use koke_ui::limits::{LAYOUT_COST_DEPTH, MAX_DEPTH, SYNC_LAYOUT_COST};
    let place = |tree: &Tree| {
        let input = input_of(tree);
        (input.nodes(), input.cost(), input.place())
    };
    // The root (1), a chain of `per` below it (2..), the client area (2).
    let chain_cost = |per: usize| {
        1 + 2
            + (2..=per + 1)
                .map(|d| d.min(LAYOUT_COST_DEPTH))
                .sum::<usize>()
    };
    // One chain as deep as a tree goes (65 nodes, cost 486) costs more than the bound since
    // J-5994 (J-5995): it is laid out on the worker however few its nodes.
    let deep = nested(1, (MAX_DEPTH - 1) as u32, false, false);
    assert_eq!(
        place(&deep),
        (MAX_DEPTH + 1, chain_cost(MAX_DEPTH - 1), Place::Worker),
        "one chain as deep as a tree goes costs more than the bound"
    );
    // Chains of 15 boxes: a few of them cost more than the bound in far fewer than 256 nodes.
    let per = 15;
    let chains = (SYNC_LAYOUT_COST - 3) / (chain_cost(per) - 3) + 1;
    let costly = nested(chains as u32, per as u32, true, true);
    let (nodes, cost, at) = place(&costly);
    assert!(nodes <= SYNC_LAYOUT_NODES, "{nodes}");
    assert!(cost > SYNC_LAYOUT_COST);
    assert_eq!(at, Place::Worker);
    let fewer = nested(chains as u32 - 1, per as u32, true, true);
    let (_, cost, at) = place(&fewer);
    assert!(cost <= SYNC_LAYOUT_COST);
    assert_eq!(at, Place::Frame, "at the bound, in the frame");
    // The WF tree (the default package's, J-5997) costs little and is laid out in the frame.
    let (_, cost, at) = place(&common::wf_tree());
    assert!(cost < 32, "{cost}");
    assert_eq!(at, Place::Frame);
}

/// C-16 (J-4994): an input shares its nodes' layout styles by their selection's styles, and
/// one whose selection made a style more (a hover layer that sets a value a node already has)
/// is the same input and lays out the same; one of another layout style is not.
#[test]
fn an_input_is_its_nodes_and_their_layout_styles() {
    let rows = |hover: Style| {
        let mut row = Node::boxed(10, vec![Node::boxed(11, vec![]), Node::boxed(12, vec![])])
            .with_style(Style {
                direction: Some(Direction::Row),
                ..Style::default()
            });
        row.hover = hover;
        let mut root = around_client(1, vec![row, Node::boxed(13, vec![])]);
        root.style.direction = Some(Direction::Column);
        Tree::new(decoration(root)).expect("a valid tree")
    };
    let input = |tree: &Tree, hovered: Vec<NodeId>| {
        let pointer = PointerState {
            hovered,
            pressed: vec![],
        };
        let s = Selection::new(tree, Combination(0), &pointer);
        LayoutInput::new(
            tree,
            &s,
            &WindowFacts::default(),
            WindowSize {
                width: 400,
                height: 300,
            },
            &FixedAdvance::default(),
        )
    };
    let same = rows(Style {
        grow: Some(0.0),
        ..Style::default()
    });
    let at_rest = input(&same, vec![]);
    let hovered = input(&same, vec![NodeId(10)]);
    assert_eq!(hovered, at_rest);
    assert_eq!(layout(&hovered), layout(&at_rest));
    let grown = rows(Style {
        grow: Some(1.0),
        ..Style::default()
    });
    assert_ne!(input(&grown, vec![NodeId(10)]), at_rest);
    assert_eq!(input(&grown, vec![]), at_rest);
}
