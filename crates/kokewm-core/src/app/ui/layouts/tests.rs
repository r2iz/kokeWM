// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: `app::ui::layouts` (m6-plan 4.11, m7-plan 4.11): a loop lays out 64 windows, its
//! installs and layouts within their shares of the loop's UI clock (the clock itself:
//! `ui_clock`'s tests). L2 (a measurement, release builds only; m6-plan 5 U5's C3-4 note): a
//! tree that lays out 256 nodes, the most the loop lays out, takes at most 0.87 ms.

use std::time::Duration;

use koke_time::Clock;
use koke_ui::{
    Combination, Content, Decoration, Direction, FixedAdvance, Insets, LayoutInput, Length, Node,
    PointerState, Selection, Sides, Style, Text, Tree, WindowFacts, WindowSize, layout,
    limits::{MAX_DEPTH, SYNC_LAYOUT_NODES},
};

use super::{INSTALL_SHARE, LOOP_LAYOUT_TIME, MAX_LOOP_LAYOUTS};
use crate::app::clock::MonotonicClock;
use crate::app::ui::ui_clock::UI_SHARE;

#[test]
fn the_installs_go_first_and_the_layouts_follow_within_the_loop_s_ui_share() {
    const {
        assert!(INSTALL_SHARE.as_nanos() < LOOP_LAYOUT_TIME.as_nanos());
        assert!(LOOP_LAYOUT_TIME.as_nanos() <= UI_SHARE.as_nanos());
    };
    assert_eq!(MAX_LOOP_LAYOUTS, 64);
}

/// The longest the loop may lay out one window for (m6-plan 6.4: the main loop's growth).
const IN_LOOP: Duration = Duration::from_micros(870);

fn boxed(id: &mut u32, children: Vec<Node>, style: Style) -> Node {
    *id += 1;
    Node::boxed(*id, children).with_style(style)
}

fn padded() -> Style {
    Style {
        padding: Some(Sides::all(1.0)),
        margin: Some(Sides::all(1.0)),
        ..Style::default()
    }
}

/// A root (id 1) of `children` and the client area, in a column.
fn tree(id: &mut u32, children: Vec<Node>) -> Tree {
    *id += 1;
    let mut children = children;
    children.push(Node::new(*id, Content::ClientArea));
    let root = Node::boxed(1, children).with_style(Style {
        direction: Some(Direction::Column),
        ..Style::default()
    });
    Tree::new(Decoration {
        insets: Insets::all(8),
        root,
        ..Decoration::default()
    })
    .expect("a valid tree")
}

/// A chain as deep as a tree goes, the rest of 256 nodes as leaves at its foot.
fn skewed() -> Tree {
    let mut id = 1;
    let leaves = SYNC_LAYOUT_NODES - (MAX_DEPTH - 1) - 1;
    let leaves = (0..leaves)
        .map(|_| {
            id += 1;
            Node::new(id, Content::Box).with_style(Style {
                width: Some(Length::Px(3.0)),
                height: Some(Length::Px(2.0)),
                ..Style::default()
            })
        })
        .collect();
    let mut node = boxed(&mut id, leaves, padded());
    for _ in 0..MAX_DEPTH - 3 {
        node = boxed(&mut id, vec![node], padded());
    }
    tree(&mut id, vec![node])
}

/// `chains` chains of wrapping boxes of `per` boxes each (at most as deep as a tree goes),
/// rows and columns alternating when `alternate`, growing when `grow`.
fn chains(chains: usize, per: usize, alternate: bool, grow: bool) -> Tree {
    let mut id = 1;
    let made = (0..chains)
        .map(|_| {
            let mut node = boxed(&mut id, Vec::new(), padded());
            for depth in 1..per {
                let mut style = padded();
                style.direction = Some(if alternate && depth % 2 == 0 {
                    Direction::Row
                } else {
                    Direction::Column
                });
                style.grow = grow.then_some(1.0);
                node = boxed(&mut id, vec![node], style);
            }
            node
        })
        .collect();
    tree(&mut id, made)
}

/// Four chains of wrapping boxes, each as deep as a tree goes, alternating rows and columns
/// that grow, of 254 nodes in all.
fn wrapped() -> Tree {
    chains(4, (SYNC_LAYOUT_NODES - 2) / 4, true, true)
}

/// 254 titles in rows of a bar.
fn texts() -> Tree {
    let mut id = 1;
    let rows = (0..(SYNC_LAYOUT_NODES - 2) / 2)
        .map(|_| {
            id += 1;
            let text = Node::new(
                id,
                Content::Text(Text::Literal("A window's title 0123".into())),
            );
            boxed(&mut id, vec![text], padded())
        })
        .collect();
    tree(&mut id, rows)
}

/// The p99 and the longest of `runs` layouts of `tree` (after a warm-up).
fn timed(tree: &Tree, runs: usize) -> (Duration, Duration, usize) {
    let selection = Selection::new(tree, Combination(0), &PointerState::default());
    let input = LayoutInput::new(
        tree,
        &selection,
        &WindowFacts::default(),
        WindowSize {
            width: 1920,
            height: 1080,
        },
        &FixedAdvance::default(),
    );
    // The deep trees go to the worker since J-4253's safety net (TL); their layouts are
    // measured all the same.
    for _ in 0..20 {
        std::hint::black_box(layout(&input));
    }
    let mut took: Vec<Duration> = (0..runs)
        .map(|_| {
            let start = MonotonicClock.now();
            std::hint::black_box(layout(std::hint::black_box(&input)));
            MonotonicClock.now().saturating_duration_since(start)
        })
        .collect();
    took.sort();
    (took[runs * 99 / 100], took[runs - 1], input.nodes())
}

/// One layout of `tree`, after one to warm up (stops early when that one is slow).
fn timed_once(tree: &Tree) -> (Duration, Duration, usize) {
    let selection = Selection::new(tree, Combination(0), &PointerState::default());
    let input = LayoutInput::new(
        tree,
        &selection,
        &WindowFacts::default(),
        WindowSize {
            width: 1920,
            height: 1080,
        },
        &FixedAdvance::default(),
    );
    let start = MonotonicClock.now();
    std::hint::black_box(layout(&input));
    let first = MonotonicClock.now().saturating_duration_since(start);
    if first > Duration::from_millis(50) {
        return (first, first, input.nodes());
    }
    let start = MonotonicClock.now();
    std::hint::black_box(layout(std::hint::black_box(&input)));
    (
        MonotonicClock.now().saturating_duration_since(start),
        first,
        input.nodes(),
    )
}

/// C3-4 (m6-plan 5 U5's CP-M6-1 note): a skewed tree 64 deep, deep wrapping boxes and a tree
/// of texts, each of 256 nodes, take at most 0.87 ms at the p99 in a release build. Since the
/// safety net of the user's answer J-4253, the skewed and the deep trees are laid out on the
/// worker (their cost is past `koke_ui::limits::SYNC_LAYOUT_COST`), and since J-5994's bound
/// the tree of texts too (cost 638; J-5995): this measures the layout's time, not where it runs
/// (the name is the one the C3-4 evidence records).
#[test]
#[ignore = "a measurement: run in a release build (m6-plan 5 U5, C3-4)"]
fn a_tree_of_256_nodes_lays_out_in_the_loop_within_its_share() {
    if cfg!(debug_assertions) {
        panic!("a measurement of a release build");
    }
    let mut over = Vec::new();
    for (name, tree) in [
        ("skewed", skewed()),
        ("wrapped", wrapped()),
        ("texts", texts()),
    ] {
        let (p99, longest, nodes) = timed(&tree, 500);
        eprintln!("C3-4 {name}: {nodes} nodes, p99 {p99:?}, longest {longest:?}");
        assert!(nodes <= SYNC_LAYOUT_NODES && nodes > SYNC_LAYOUT_NODES - 8);
        if p99 > IN_LOOP {
            over.push(format!("{name}: p99 {p99:?}"));
        }
    }
    // What the cost of wrapping boxes grows with (not asserted: the user's question). One
    // chain, deeper and deeper, until one layout takes over 50 ms.
    for (alternate, grow) in [(true, true), (true, false), (false, true), (false, false)] {
        for per in (4..=60).step_by(4) {
            let tree = chains(1, per, alternate, grow);
            let (took, _, nodes) = timed_once(&tree);
            eprintln!(
                "C3-4 chain of {per} alternate {alternate} grow {grow}: {nodes} nodes, {took:?}"
            );
            if took > Duration::from_millis(50) {
                break;
            }
        }
    }
    assert!(over.is_empty(), "over {IN_LOOP:?}: {over:?}");
}

#[test]
fn the_measured_trees_are_of_256_nodes_and_as_deep_as_a_tree_goes() {
    let skewed = skewed();
    assert!(skewed.walk().map(|v| v.depth).max() == Some(MAX_DEPTH));
    for tree in [skewed, wrapped(), texts()] {
        assert!(
            tree.len() <= SYNC_LAYOUT_NODES && tree.len() > SYNC_LAYOUT_NODES - 8,
            "{}",
            tree.len()
        );
    }
}

/// J-4253's revisit condition (J-5997): the decorations kokeWM draws of its own (the emergency
/// frame, in each of its combinations), the default package's (the wire fixture the C# package
/// writes byte for byte, in every combination of its state space) and the tests' bar are laid
/// out in the loop, far within the bound (the policy samples' and koke-ui's WF fixture, of 7 to
/// 10 nodes and a cost of 17 to 29, are listed with J-5997).
#[test]
fn kokewm_s_own_decorations_are_laid_out_in_the_loop() {
    use koke_ui::limits::SYNC_LAYOUT_COST;
    let emergency = crate::app::ui::emergency::tree();
    for (focused, maximized) in [(false, false), (true, false), (false, true), (true, true)] {
        let combination = crate::app::ui::emergency::combination(focused, maximized);
        let counted = koke_ui::presence(&emergency, combination);
        assert_eq!(counted.place, koke_ui::Place::Frame);
        assert!(counted.cost <= SYNC_LAYOUT_COST / 8, "{}", counted.cost);
    }
    let package =
        crate::app::ui::convert::tree(&crate::app::ui::emergency::tests::default_package())
            .expect("a tree");
    for combination in 0..package.space().combinations() {
        let combination = u8::try_from(combination).expect("at most 8 atoms");
        let counted = koke_ui::presence(&package, Combination(combination));
        assert_eq!(counted.place, koke_ui::Place::Frame, "{combination}");
        assert!(
            counted.cost <= SYNC_LAYOUT_COST / 8,
            "the default package's cost {} in {combination}",
            counted.cost
        );
    }
    let bar =
        crate::app::ui::convert::tree(&crate::app::ui::test_support::bar(20)).expect("a tree");
    let counted = koke_ui::presence(&bar, Combination(0));
    assert_eq!(counted.place, koke_ui::Place::Frame);
    assert!(counted.cost <= SYNC_LAYOUT_COST / 8, "{}", counted.cost);
}
