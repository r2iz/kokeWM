// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m7-plan C16-5; P0-5's checker's publication measurement, J-5607): the main loop's share
//! of publishing a revision of the largest tree a host may declare (`playback`'s publication:
//! before C16-5 a second scene, every node's declared motion and a retarget of every node,
//! 5.0–5.6 ms a resize of one window, up to 9.3 ms). The revisions are built and prepared as
//! the worker does (`RevisionJob::build_prepared`, out of the measured time), each over the
//! revision published before it, a resize of one window after another; the revisions released
//! are kept for the worker as the app's loop keeps them (`revision::DeferredDrops`), out of the
//! measured time as they are dropped on the worker's thread.
//!
//! In any build, a few publications of each dress move as prepared. The measurement (release,
//! each publication a unit of a UI clock of the thread's CPU, as the loop charges it: m7-plan
//! 4.11, C16-6) holds each publication's p99 and longest to the loop's UI share
//! (`ui_clock::UI_SHARE`), gated with C16 at quiet times.
//!
//! A window that goes from a tree the worker builds to one the loop builds (a redeclaration, or
//! kokeWM's own tree) publishes the frame tree's revision with nothing prepared: the loop works
//! out what it moves over the large revision shown (J-5743). Its own measurement publishes that
//! switch, and back, as many times, each switch a unit of the UI clock.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use koke_time::MonoTime;
use koke_ui::{FixedAdvance, PointerState, Tree, WindowSize};

use crate::app::ui::budget::Holding;
use crate::app::ui::entity::OwnedFacts;
use crate::app::ui::layouts::job::RevisionJob;
use crate::app::ui::playback::{Playback, Prepared};
use crate::app::ui::revision::{DeferredDrops, UiSceneRevision};
use crate::app::ui::test_support::largest::{DRAWN, Dress, largest};
use crate::app::ui::test_support::window;
use crate::app::ui::ui_clock::{CpuTime, ThreadCpu, UI_SHARE, UiClock, UnitKind};
use crate::app::ui::windows::kept::KeptSelections;

const ROOM: Holding = Holding {
    nodes: usize::MAX,
    regions: usize::MAX,
};
const LOOPS: usize = 200;
const CHECKED_LOOPS: usize = 3;

/// What `publish` took as a unit of a loop's UI clock on `cpu`, and what it returned.
fn on_the_clock<T>(cpu: &Rc<dyn CpuTime>, publish: impl FnOnce() -> T) -> (Duration, T) {
    let mut clock = UiClock::start(Rc::clone(cpu));
    let done = clock.unit(UnitKind::Publication, 1, publish);
    (clock.finish().used, done)
}

/// A tree the loop builds: `test_support`'s bar.
fn frame_tree() -> Arc<Tree> {
    Arc::new(crate::app::ui::convert::tree(&crate::app::ui::test_support::bar(20)).expect("a tree"))
}

/// The p99 and the longest of `sorted`, and its median.
fn quantiles(sorted: &[Duration]) -> (Duration, Duration, Duration) {
    (
        sorted[sorted.len() * 99 / 100],
        sorted[sorted.len() - 1],
        sorted[sorted.len() / 2],
    )
}

/// `tree`'s revision for a window `width` wide, prepared over `shown` as the worker prepares
/// it (its selection kept in `kept`).
fn prepared(
    tree: &Arc<Tree>,
    width: u32,
    shown: Option<&UiSceneRevision>,
    kept: &mut KeptSelections,
) -> (UiSceneRevision, Prepared) {
    let facts = OwnedFacts {
        title: "t".into(),
        app_id: "foot".into(),
        ..OwnedFacts::default()
    };
    let decoration = RevisionJob::new(
        Arc::clone(tree),
        DRAWN,
        PointerState::default(),
        facts.clone(),
        WindowSize { width, height: 600 },
        shown.cloned(),
    )
    .build_prepared(&FixedAdvance::default(), kept);
    let prepared = decoration.prepared.expect("prepared");
    let revision = UiSceneRevision::built(
        Arc::clone(tree),
        decoration.built,
        decoration.motion,
        &facts.facts(),
        &[],
    );
    (revision, prepared)
}

/// The UI clock's time of `loops` publications of resized revisions of `tree` after its first,
/// each moving as prepared over the one before it.
fn publications(tree: &Arc<Tree>, loops: usize, cpu: &Rc<dyn CpuTime>) -> Vec<Duration> {
    let drops = DeferredDrops::begin();
    let mut play = Playback::default();
    let mut kept = KeptSelections::default();
    let at = |i: usize| {
        MonoTime::ORIGIN
            .checked_add(Duration::from_millis(7 * i as u64))
            .expect("a time")
    };
    let (mut shown, first) = prepared(tree, 800, None, &mut kept);
    assert!(play.published_prepared(window(1), Some(&shown), Some(first), at(0), ROOM));
    let mut times = Vec::with_capacity(loops);
    for i in 1..=loops {
        let width = 800 + (i % 2) as u32;
        let (next, over) = prepared(tree, width, Some(&shown), &mut kept);
        let (took, of_use) = on_the_clock(cpu, || {
            play.published_prepared(window(1), Some(&next), Some(over), at(i), ROOM)
        });
        times.push(took);
        assert!(of_use, "publication {i} moves as prepared");
        shown = next;
        drop(drops.take());
    }
    times.sort_unstable();
    times
}

/// The UI clock's time of `loops` switches of a window from a revision of `tree` (prepared, as
/// the worker prepares it) to a revision of a frame tree (built and published by the loop with
/// nothing prepared: J-5743), each followed by the switch back (not measured).
fn switches(tree: &Arc<Tree>, loops: usize, cpu: &Rc<dyn CpuTime>) -> Vec<Duration> {
    let drops = DeferredDrops::begin();
    let mut play = Playback::default();
    let (mut kept, mut kept_frame) = (KeptSelections::default(), KeptSelections::default());
    let frame = frame_tree();
    let facts = OwnedFacts {
        title: "t".into(),
        app_id: "foot".into(),
        ..OwnedFacts::default()
    };
    let at = |i: usize| {
        MonoTime::ORIGIN
            .checked_add(Duration::from_millis(7 * i as u64))
            .expect("a time")
    };
    let (mut shown, first) = prepared(tree, 800, None, &mut kept);
    assert!(play.published_prepared(window(1), Some(&shown), Some(first), at(0), ROOM));
    let mut times = Vec::with_capacity(loops);
    for i in 1..=loops {
        let width = 800 + (i % 2) as u32;
        let built = RevisionJob::new(
            Arc::clone(&frame),
            koke_ui::Combination(0),
            PointerState::default(),
            facts.clone(),
            WindowSize { width, height: 600 },
            Some(shown.clone()),
        )
        .build(&FixedAdvance::default(), &mut kept_frame);
        let small = UiSceneRevision::built(
            Arc::clone(&frame),
            built.built,
            built.motion,
            &facts.facts(),
            &[],
        );
        let (took, _) = on_the_clock(cpu, || {
            play.published_prepared(window(1), Some(&small), None, at(2 * i - 1), ROOM)
        });
        times.push(took);
        let (back, over) = prepared(tree, width, Some(&small), &mut kept);
        assert!(
            play.published_prepared(window(1), Some(&back), Some(over), at(2 * i), ROOM),
            "the switch back moves as prepared"
        );
        shown = back;
        drop(small);
        drop(drops.take());
    }
    times.sort_unstable();
    times
}

#[test]
fn each_publication_of_the_largest_tree_moves_as_prepared() {
    let cpu: Rc<dyn CpuTime> = Rc::new(ThreadCpu);
    for dress in Dress::ALL {
        let tree = Arc::new(largest(dress));
        assert_eq!(
            publications(&tree, CHECKED_LOOPS, &cpu).len(),
            CHECKED_LOOPS
        );
    }
}

#[test]
fn each_switch_from_the_largest_tree_to_a_frame_tree_is_published() {
    let cpu: Rc<dyn CpuTime> = Rc::new(ThreadCpu);
    let tree = Arc::new(largest(Dress::Crowded));
    assert_eq!(switches(&tree, CHECKED_LOOPS, &cpu).len(), CHECKED_LOOPS);
}

/// Each publication of a resized revision of the largest tree within the loop's UI share
/// (m7-plan 4.11, C16-5; P0-5's 5.0–5.6 ms before), in the thread's CPU time.
#[test]
#[ignore = "a measurement: run in a release build (m7-plan C16-5, C16-6)"]
fn a_largest_tree_publication_stays_within_the_loop_s_ui_share() {
    if cfg!(debug_assertions) {
        panic!("a measurement of a release build");
    }
    let cpu: Rc<dyn CpuTime> = Rc::new(ThreadCpu);
    let mut over = Vec::new();
    for dress in Dress::ALL {
        let tree = Arc::new(largest(dress));
        let times = publications(&tree, LOOPS, &cpu);
        let (p99, longest, median) = quantiles(&times);
        println!(
            "largest tree ({dress:?}), {LOOPS} resize publications on the UI clock: p99 {p99:?}, \
             longest {longest:?}, median {median:?}"
        );
        if p99 > UI_SHARE || longest > UI_SHARE {
            over.push(format!(
                "{dress:?}: CPU p99 {p99:?}, longest {longest:?} over {UI_SHARE:?}"
            ));
        }
    }
    assert!(over.is_empty(), "the publication's share: {over:?}");
}

/// Each switch of a window from a revision of the largest tree to a frame tree's (J-5743: the
/// loop works out what it moves over the large revision), on the UI clock: a record, not a gate
/// (J-5743 left the switch's M6 cost as it is: a rare publication, one unit of its loop, which
/// is the UI clock's exception when it alone takes more than the share). It reports how many
/// switches would be.
#[test]
#[ignore = "a measurement: run in a release build (m7-plan C16-6, J-5743)"]
fn a_switch_from_the_largest_tree_to_a_frame_tree_is_measured_on_the_ui_clock() {
    if cfg!(debug_assertions) {
        panic!("a measurement of a release build");
    }
    let cpu: Rc<dyn CpuTime> = Rc::new(ThreadCpu);
    for dress in Dress::ALL {
        let tree = Arc::new(largest(dress));
        let times = switches(&tree, LOOPS, &cpu);
        let (p99, longest, median) = quantiles(&times);
        let over = times.iter().filter(|t| **t > UI_SHARE).count();
        println!(
            "largest tree ({dress:?}) to a frame tree, {LOOPS} switches on the UI clock: p99 \
             {p99:?}, longest {longest:?}, median {median:?}; {over} over the share \
             {UI_SHARE:?} (each a UI clock exception)"
        );
    }
}
