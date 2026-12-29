// SPDX-License-Identifier: GPL-3.0-or-later
//! The in-loop bound re-derived for the loop's UI share (J-4253's safety net, J-4260's method;
//! J-5994): the heaviest shapes a tree may take within a cost of the loop's layouts, each laid out
//! on the main loop as the loop lays a tree out (`RevisionJob::build` and the revision it
//! installs) and published there (`Playback::published_prepared`, what it moves worked out at
//! the publication, as for every tree the loop builds), one window resized every loop, both
//! units on a UI clock of the thread's CPU (m7-plan 4.11), a millisecond between loops as in the
//! tools' loops.
//!
//! | Shape | Of |
//! |---|---|
//! | chains of 7 | J-4260's costliest: chains of 7 boxes that grow, rows and columns alternating, padding and margin 1, a text at each foot |
//! | the loop tree | the tools' (`test_support::largest::loop_tree`): rows of texts and box leaves, three deep |
//! | skewed | U5's: a chain of padded boxes, leaves of a fixed size at its foot (the chain half the cost) |
//! | wrapped | U5's: four chains of padded boxes that grow, rows and columns alternating |
//! | texts | U5's: titles, each in a padded box |
//! | growing columns | `deep_nesting`'s: one chain of padded columns that grow |
//!
//! Each shape is the largest of its kind within 256 nodes and a cost (`koke_ui::presence`). In
//! any build, one loop of each shape at the loop's bound runs. The measurement (release) holds
//! the p99 and the longest of each shape at the loop's bound (`SYNC_LAYOUT_COST`) to the loop's
//! UI share ([`UI_SHARE`]), and records the shapes at other costs (the sweep the bound was chosen
//! from, with its margin: J-5994).

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_time::MonoTime;
use koke_ui::limits::{SYNC_LAYOUT_COST, SYNC_LAYOUT_NODES};
use koke_ui::{
    Content, Direction, FixedAdvance, Length, Node, PointerState, Style, Text, Tree, WindowSize,
};

use crate::app::ui::budget::Holding;
use crate::app::ui::entity::OwnedFacts;
use crate::app::ui::layouts::job::RevisionJob;
use crate::app::ui::playback::Playback;
use crate::app::ui::revision::{DeferredDrops, UiSceneRevision};
use crate::app::ui::test_support::largest::{
    DRAWN, chains, loop_leaves, loop_tree, padded, rooted,
};
use crate::app::ui::test_support::window;
use crate::app::ui::ui_clock::{CpuTime, ThreadCpu, UI_SHARE, UiClock, UnitKind};
use crate::app::ui::windows::kept::KeptSelections;

const ROOM: Holding = Holding {
    nodes: usize::MAX,
    regions: usize::MAX,
};
const LOOPS: usize = 300;
/// The costs the sweep records the shapes at.
const SWEEP: [usize; 11] = [256, 320, 384, 416, 448, 480, 512, 576, 640, 704, 768];

/// A chain of `per` padded boxes, `leaves` leaves of a fixed size at its foot.
fn skewed(per: u32, leaves: u32) -> Tree {
    let mut next = 2;
    let mut id = || {
        next += 1;
        next - 1
    };
    let foot = (0..leaves)
        .map(|_| {
            Node::new(id(), Content::Box).with_style(Style {
                width: Some(Length::Px(3.0)),
                height: Some(Length::Px(2.0)),
                ..Style::default()
            })
        })
        .collect();
    let mut node = Node::boxed(id(), foot).with_style(padded(Direction::Column, false));
    for _ in 1..per {
        node = Node::boxed(id(), vec![node]).with_style(padded(Direction::Column, false));
    }
    rooted(vec![node], id())
}

/// `titles` titles, each in a padded box.
fn texts(titles: u32) -> Tree {
    let mut next = 2;
    let mut id = || {
        next += 1;
        next - 1
    };
    let boxes = (0..titles)
        .map(|_| {
            let text = Node::new(
                id(),
                Content::Text(Text::Literal("A window's title 0123".into())),
            );
            Node::boxed(id(), vec![text]).with_style(padded(Direction::Row, false))
        })
        .collect();
    rooted(boxes, id())
}

fn cost(tree: &Tree) -> usize {
    koke_ui::presence(tree, DRAWN).cost
}

fn fits(tree: &Tree, bound: usize) -> bool {
    tree.len() <= SYNC_LAYOUT_NODES && cost(tree) <= bound
}

/// The largest of `make(1..=most)` within 256 nodes and a cost of `bound` (none: not even the
/// first).
fn largest_within(bound: usize, most: u32, make: impl Fn(u32) -> Tree) -> Option<Tree> {
    (1..=most)
        .map(make)
        .take_while(|tree| fits(tree, bound))
        .last()
}

/// The shapes of the table of [`self`](self), each the largest of its kind within `bound`.
fn shapes(bound: usize) -> Vec<(&'static str, Tree)> {
    let skewed_within = |bound: usize| {
        let per = (1..=62)
            .take_while(|&per| cost(&skewed(per, 0)) <= bound / 2)
            .last()?;
        largest_within(bound, 256, |leaves| skewed(per, leaves))
    };
    let wrapped_within =
        |bound: usize| largest_within(bound, 63, |per| chains(4, per, true, true, false));
    [
        (
            "chains of 7",
            largest_within(bound, 64, |n| chains(n, 7, true, true, true)),
        ),
        (
            "the loop tree",
            Some(loop_tree(loop_leaves(SYNC_LAYOUT_NODES, bound))),
        ),
        ("skewed", skewed_within(bound)),
        ("wrapped", wrapped_within(bound)),
        ("texts", largest_within(bound, 127, texts)),
        (
            "growing columns",
            largest_within(bound, 63, |per| chains(1, per, false, true, false)),
        ),
    ]
    .into_iter()
    .filter_map(|(name, tree)| tree.map(|t| (name, t)))
    .collect()
}

/// What one loop's UI work took: the layout's unit, the publication's, and both.
#[derive(Copy, Clone, Debug)]
struct Looped {
    layout: Duration,
    publication: Duration,
    used: Duration,
}

/// `loops` loops of one window of `tree` resized every loop, each laying it out and publishing
/// it on the main loop as the loop does a tree it builds, on a UI clock of `cpu`.
fn loops_of(tree: &Tree, loops: usize, cpu: &Rc<dyn CpuTime>) -> Vec<Looped> {
    let drops = DeferredDrops::begin();
    let tree = Arc::new(tree.clone());
    let mut play = Playback::default();
    let mut kept = KeptSelections::default();
    let facts = OwnedFacts {
        title: "t".into(),
        app_id: "foot".into(),
        ..OwnedFacts::default()
    };
    let presence = koke_ui::presence(&tree, DRAWN);
    let at = |i: usize| {
        MonoTime::ORIGIN
            .checked_add(Duration::from_millis(7 * i as u64))
            .expect("a time")
    };
    let mut shown: Option<UiSceneRevision> = None;
    let mut out = Vec::with_capacity(loops);
    for i in 0..=loops {
        let mut clock = UiClock::start(Rc::clone(cpu));
        let width = 800 + (i % 3) as u32;
        let revision = clock.unit(UnitKind::Layout, presence.cost, || {
            let built = RevisionJob::new(
                Arc::clone(&tree),
                DRAWN,
                PointerState::default(),
                facts.clone(),
                WindowSize { width, height: 600 },
                shown.clone(),
            )
            .build(&FixedAdvance::default(), &mut kept);
            UiSceneRevision::built(
                Arc::clone(&tree),
                built.built,
                built.motion,
                &facts.facts(),
                &[],
            )
        });
        let work = crate::app::ui::playback::publication_work(None, revision.looks().len());
        clock.unit(UnitKind::Publication, work, || {
            play.published_prepared(window(1), Some(&revision), None, at(i), ROOM)
        });
        let spent = clock.finish();
        if i > 0 {
            out.push(Looped {
                layout: spent.parts.layout,
                publication: spent.parts.publication,
                used: spent.used,
            });
        }
        shown = Some(revision);
        drop(drops.take());
        // About a 144 Hz frame's pace, as the tools' loops (out of the measured time): the
        // loop's caches and clock are as cold as between a session's frames.
        std::thread::sleep(Duration::from_millis(1));
    }
    out
}

/// The median, p99 and longest of `times`.
fn quantiles(mut times: Vec<Duration>) -> (Duration, Duration, Duration) {
    times.sort_unstable();
    (
        times[times.len() / 2],
        times[times.len() * 99 / 100],
        times[times.len() - 1],
    )
}

fn us(d: Duration) -> f64 {
    d.as_secs_f64() * 1e6
}

#[test]
fn every_shape_of_the_bound_is_laid_out_in_the_loop() {
    let cpu: Rc<dyn CpuTime> = Rc::new(ThreadCpu);
    let shapes = shapes(SYNC_LAYOUT_COST);
    assert_eq!(shapes.len(), 6, "each shape fits the bound");
    for (name, tree) in shapes {
        let presence = koke_ui::presence(&tree, DRAWN);
        assert_eq!(presence.place, koke_ui::Place::Frame, "{name}");
        assert_eq!(loops_of(&tree, 1, &cpu).len(), 1, "{name}");
    }
}

/// J-5994: each shape at the loop's bound lays out and publishes within the loop's UI share on
/// the main loop (p99 and longest), the sweep printed (what the bound was chosen from).
#[test]
#[ignore = "a measurement: run in a release build (J-4253, J-4260, J-5994)"]
fn the_heaviest_shapes_of_the_loop_s_bound_lay_out_and_publish_within_its_share() {
    if cfg!(debug_assertions) {
        panic!("a measurement of a release build");
    }
    let cpu: Rc<dyn CpuTime> = Rc::new(ThreadCpu);
    let mut over = Vec::new();
    let mut bounds: Vec<usize> = SWEEP.to_vec();
    if !bounds.contains(&SYNC_LAYOUT_COST) {
        bounds.push(SYNC_LAYOUT_COST);
        bounds.sort_unstable();
    }
    for bound in bounds {
        for (name, tree) in shapes(bound) {
            let looped = loops_of(&tree, LOOPS, &cpu);
            let (median, p99, longest) = quantiles(looped.iter().map(|l| l.used).collect());
            let (layout_median, layout_p99, layout_longest) =
                quantiles(looped.iter().map(|l| l.layout).collect());
            let (publication_median, publication_p99, publication_longest) =
                quantiles(looped.iter().map(|l| l.publication).collect());
            let c = cost(&tree);
            let held = bound == SYNC_LAYOUT_COST;
            println!(
                "loop bound {bound}{}: {name}, {} nodes, cost {c}: layout and publication p99 \
                 {:.1} us, longest {:.1} us, median {:.1} us ({:.3} us a unit of cost at the p99); \
                 layout p99 {:.1}, longest {:.1}, median {:.1}; publication p99 {:.1}, longest \
                 {:.1}, median {:.1}",
                if held { " (the loop's)" } else { "" },
                tree.len(),
                us(p99),
                us(longest),
                us(median),
                us(p99) / c as f64,
                us(layout_p99),
                us(layout_longest),
                us(layout_median),
                us(publication_p99),
                us(publication_longest),
                us(publication_median),
            );
            if held && (p99 > UI_SHARE || longest > UI_SHARE) {
                over.push(format!(
                    "{name} at {bound}: p99 {p99:?}, longest {longest:?} over {UI_SHARE:?}"
                ));
            }
        }
    }
    assert!(over.is_empty(), "the loop's bound: {over:?}");
}
