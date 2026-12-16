// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan C-16's CP-M6-0 row, `a_largest_tree_layout_stays_within_the_loop_budget`; M6 P0
//! (2)'s worst tree; judgment-log J-4834; m7-plan C16-2): the main loop's share of the layout
//! of the largest tree a host may declare stays within the budget of one 144 Hz loop (ADR-031
//! decision 18: an eighth of a frame, 868 µs), as koke-text's `tests/loop_budget.rs` holds the
//! text's share. The tree is of [`MAX_NODES`] nodes, a chain of boxes [`CHAIN`] deep (within
//! [`MAX_DEPTH`]) whose innermost box holds rows of text and box leaves; its layout is the
//! worker's ([`Place::Worker`]). The main loop is modelled as C16 has it (m7-plan C16-2, C16-4):
//! it counts the tree's markers alone ([`presence`]: where the layout runs), hands the worker
//! the inputs ([`Rest`]: the tree shared, the combination, the pointer copied, the size),
//! polls, and hands the result it replaces back to the worker to drop; the worker selects
//! (keeping the key's selection while the tree, its combination and the pointer's nodes are
//! the same: [`Selection::is_of`], J-4922's (1)), measures (a fixed advance here), lays out
//! and builds the scene at rest, the hit table and the looks ([`build_from`]). Every loop
//! asks for the tree anew, in each [`Change`]: the window resizes; or the pointer moves onto
//! another node of a hover style, so that the tree is selected anew. The loops are measured in
//! the thread's CPU time (J-4806): the longest and the p99, in a release build (a measurement,
//! as `tests/layout.rs`'s deep nesting: J-4262), every change held to the budget, and, apart
//! and with no claim on the budget, a loop that selects anew held to one frame's (J-5006's
//! form); in any build, the tree goes to the worker and the last decoration handed out is the
//! one [`build`] makes of the last inputs on the main loop.
//!
//! The tree comes in each [`Dress`] (`largest/mod.rs`).

mod largest;

use std::sync::Arc;
use std::time::Duration;

use koke_ui::limits::{MAX_DEPTH, MAX_NODES};
use koke_ui::{
    Built, Color, Combination, FixedAdvance, LayoutDone, LayoutJob, LayoutWorker, NodeId, Place,
    PointerState, Selection, Sides, Tree, WindowFacts, WindowSize, build, build_from, presence,
};
use rustix::time::{ClockId, clock_gettime};

use largest::{CHAIN, Dress, HOVERED, MEASURED, largest};

/// An eighth of a 144 Hz frame (ADR-031 decision 18; m6-plan 6.4).
const BUDGET: Duration = Duration::from_micros(868);
/// A 144 Hz frame.
const FRAME: Duration = Duration::from_micros(6944);
/// The loops measured, and the loops of the check that runs in any build.
const LOOPS: usize = 200;
const CHECKED_LOOPS: usize = 20;

fn thread_cpu() -> Duration {
    let t = clock_gettime(ClockId::ThreadCPUTime);
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

/// What changes from one loop to the next.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Change {
    /// The window's width.
    Resize,
    /// The node the pointer is on.
    Pointer,
}

/// The pointer in loop `round` of `change`: on one of the leaves in turn when it moves.
fn pointer(change: Change, round: usize) -> PointerState {
    match change {
        Change::Resize => PointerState::default(),
        Change::Pointer => PointerState {
            hovered: vec![NodeId(HOVERED[round % 2])],
            pressed: vec![],
        },
    }
}

/// A window's decoration as the modelled main loop hands it to the worker.
struct Rest {
    tree: Arc<Tree>,
    combination: Combination,
    pointer: PointerState,
    size: WindowSize,
}

impl LayoutJob for Rest {
    type Done = Built;
    /// The key's last selection.
    type Kept = Option<Selection>;
    type Held = ();
    type Note = std::convert::Infallible;

    fn run(self, _: &(), kept: &mut Option<Selection>) -> Built {
        let selection = match kept.take() {
            Some(s) if s.is_of(&self.tree, self.combination, &self.pointer) => s,
            _ => Selection::new(&self.tree, self.combination, &self.pointer),
        };
        *kept = Some(selection.clone());
        build_from(
            &self.tree,
            selection,
            &WindowFacts::default(),
            self.size,
            &FixedAdvance::default(),
        )
    }

    fn apply(_: &mut (), note: Self::Note) {
        match note {}
    }
}

/// The window's size in loop `round` (the width changes every loop).
fn size(round: usize) -> WindowSize {
    WindowSize {
        width: 800 + (round as u32 % 400),
        height: 600,
    }
}

/// Takes what the worker finished: the newest is kept, the one it replaces goes back to
/// the worker to drop.
fn take(worker: &LayoutWorker<u32, Rest>, newest: &mut Option<LayoutDone<u32, Built>>) {
    for done in worker.poll() {
        if let Some(old) = newest.replace(done) {
            worker.discard(old).expect("running");
        }
    }
}

/// The modelled main loop's `loops` requests of `tree` from a worker, a quarter of a 144 Hz
/// frame apart, each of `change`: what each took of the thread's CPU time, sorted. Waits
/// until the worker hands out the last one and checks it is what the main loop would build.
fn relayouts(tree: &Arc<Tree>, change: Change, loops: usize) -> Vec<Duration> {
    let worker: LayoutWorker<u32, Rest> = LayoutWorker::spawn().expect("a layout worker");
    let mut cpu = Vec::with_capacity(loops);
    let mut newest = None;
    for round in 0..loops {
        let start = thread_cpu();
        let counted = presence(tree, MEASURED);
        assert_eq!(counted.place, Place::Worker, "the worker lays it out");
        let job = Rest {
            tree: Arc::clone(tree),
            combination: MEASURED,
            pointer: pointer(change, round),
            size: size(round),
        };
        worker.request(1, round as u64, job).expect("one key waits");
        take(&worker, &mut newest);
        cpu.push(thread_cpu() - start);
        std::thread::sleep(FRAME / 4);
    }
    let last = loops as u64 - 1;
    let mut waits = 0;
    while newest.as_ref().is_none_or(|d| d.revision != last) {
        assert!(waits < 200, "the worker builds the last request");
        waits += 1;
        worker.wait(Duration::from_millis(50));
        take(&worker, &mut newest);
    }
    let built = newest.expect("the last").result;
    let pointer = pointer(change, loops - 1);
    let here = build(
        tree,
        MEASURED,
        &pointer,
        &WindowFacts::default(),
        size(loops - 1),
        &FixedAdvance::default(),
    );
    assert_eq!(
        built.layout, here.layout,
        "as the main loop would lay it out"
    );
    assert!(built.scene == here.scene, "and draw it");
    assert!(built.hits == here.hits, "and hit it");
    assert_eq!(built.looks, here.looks);
    cpu.sort_unstable();
    cpu
}

#[test]
fn the_largest_tree_is_laid_out_on_the_worker_as_of_its_last_snapshot() {
    const { assert!(CHAIN + 2 <= MAX_DEPTH) };
    for dress in Dress::ALL {
        let tree = Arc::new(largest(dress));
        assert_eq!(tree.len(), MAX_NODES, "{dress:?}");
        for change in [Change::Resize, Change::Pointer] {
            relayouts(&tree, change, CHECKED_LOOPS);
        }
    }
}

#[test]
fn every_node_of_a_dressed_tree_takes_its_own_style() {
    for dress in [Dress::Styled, Dress::Cased, Dress::Crowded] {
        let tree = largest(dress);
        let selection = Selection::new(&tree, MEASURED, &PointerState::default());
        let mut nodes = 0;
        for visit in tree.walk() {
            let id = visit.node.id.0;
            let style = selection.get(visit.node.id).expect("a node").style;
            let own = if dress == Dress::Styled {
                id
            } else {
                id ^ 0x5555
            };
            assert_eq!(
                style.padding,
                Sides::all((own % 1024) as f32 / 1024.0),
                "{dress:?}, node {id}"
            );
            assert_eq!(
                style.border_color,
                Color(own.wrapping_mul(0x9E37_79B9) | 0xFF),
                "{dress:?}, node {id}"
            );
            nodes += 1;
        }
        assert_eq!(nodes, MAX_NODES, "{dress:?}: every node");
    }
}

/// The relayouts of each dressed largest tree in each of `changes` whose CPU p99 or longest
/// is over `line`, after printing what each took.
fn over(changes: &[Change], line: Duration) -> Vec<String> {
    let mut over = Vec::new();
    for dress in Dress::ALL {
        let tree = Arc::new(largest(dress));
        for &change in changes {
            let cpu = relayouts(&tree, change, LOOPS);
            let p99 = cpu[cpu.len() * 99 / 100];
            let longest = *cpu.last().expect("loops");
            println!(
                "largest tree ({MAX_NODES} nodes, {CHAIN} deep, {dress:?}, {change:?}): CPU p99 \
                 {p99:?}, longest {longest:?}, median {:?}",
                cpu[cpu.len() / 2]
            );
            if p99 > line || longest > line {
                over.push(format!(
                    "{dress:?} {change:?}: CPU p99 {p99:?}, longest {longest:?} over {line:?}"
                ));
            }
        }
    }
    over
}

/// Every relayout, the ones that select anew too, within the loop's budget (ADR-031 decision
/// 18). M6's main loop, which selected and took the snapshot itself, was red while the
/// dressed trees' new selections were over it (C-16's open hole: J-5187); C16 gates it
/// (m7-plan C16-6).
#[test]
#[ignore = "a measurement: run in a release build (m6-plan C-16, J-4262's form)"]
fn a_largest_tree_layout_stays_within_the_loop_budget() {
    if cfg!(debug_assertions) {
        panic!("a measurement of a release build");
    }
    let over = over(&[Change::Resize, Change::Pointer], BUDGET);
    assert!(over.is_empty(), "the main loop's share: {over:?}");
}

/// A relayout that selects anew within one frame (J-5006's form; J-5132): no claim on the
/// loop's budget, which the measurement above holds every relayout to.
#[test]
#[ignore = "a measurement: run in a release build (judgment-log J-5132)"]
fn a_largest_tree_reselection_stays_within_one_frame() {
    if cfg!(debug_assertions) {
        panic!("a measurement of a release build");
    }
    let over = over(&[Change::Pointer], FRAME);
    assert!(over.is_empty(), "a frame: {over:?}");
}
