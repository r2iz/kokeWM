// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan C-16; Codex CP-M6-R R2-3): the main loop's share of a relayout of the largest
//! tree a host may declare *and* of the install of the worker's result, through the real
//! [`UiWindows::run`] and a real layout worker, within the budget of one 144 Hz loop
//! (ADR-031 decision 18: an eighth of a frame, 868 µs). `koke-ui`'s
//! `tests/largest_tree_budget.rs` measures the snapshot, the hand-over and the poll alone;
//! a loop that takes a result installs the revision the worker built
//! ([`UiEntity::install`](crate::app::ui::entity::UiEntity::install): since C16-4 the
//! selection, the layout, the scene at rest and the hit table are the worker's; the worker's
//! texts measured by an estimate here, as the loop's were before) and lets the one before it
//! go.
//!
//! The trees are the same shapes as `koke-ui`'s measurement ([`MAX_NODES`] nodes, a chain of
//! [`CHAIN`] boxes over rows of texts and box leaves, in each [`Dress`]), kokeWM's own tree
//! for the windows no slot matches. Every loop resizes the windows (the selection kept, J-4922's
//! (1)) and runs, installing and laying out as many windows as the loop's UI clock lets it
//! (m7-plan 4.11, C16-1: `ui_clock`, the thread's CPU time; the installs first, a window whose
//! result waits laid out after it); after a round of as many loops as windows the worker
//! finishes what it was asked (out of the measured time), so that the next loop has every
//! window's result to take as well as windows to lay out again: one window (every loop), and
//! eight (a loop with eight results). The loops measured are the ones that made a revision, in
//! the thread's CPU time (J-4806): their p99 and longest held to the budget, in a release
//! build (a measurement, J-4262's form; red while a revision of the largest tree is over it:
//! C-16's open hole, closed by C16-4's worker-side selection, layout, scene and hits and
//! C16-5's publication). The UI clock's exceptions (a loop where one unit alone took more than its
//! share) are counted and told. In any build, on a clock that stands still, every round's
//! first loop takes every window's result and the last revisions are laid out as the frame
//! would.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use koke_ui::limits::{MAX_DEPTH, MAX_NODES};
use koke_ui::{
    AtRest, FixedAdvance, HitTable, Insets, LayoutDone, LayoutInput, LayoutJob, LayoutWorker,
    LayoutWorkerError, PointerState, Selection, Tree, UiScene, WindowFacts, WindowSize, layout,
};
use std::rc::Rc;

use rustix::time::{ClockId, clock_gettime};

use super::super::{Mapped, UiWindows};
use crate::app::clock::MonotonicClock;
use crate::app::ui::atoms::WindowStates;
use crate::app::ui::layouts::job::{BuiltRevision, RevisionJob};
use crate::app::ui::layouts::{EntityKey, LayoutRunner};
use crate::app::ui::revision::{DeferredDrops, RevisionAudit, UiSceneRevision};
use crate::app::ui::test_support::largest::{CHAIN, DRAWN, Dress, largest};
use crate::app::ui::test_support::window;
use crate::app::ui::text_cache::measure::MeasureEpoch;
use crate::app::ui::ui_clock::fake::ManualCpu;
use crate::app::ui::ui_clock::{CpuTime, ThreadCpu, UiClock, UnitRates};
use crate::app::ui::windows::kept::KeptSelections;

/// An eighth of a 144 Hz frame (ADR-031 decision 18; m6-plan 6.4).
const BUDGET: Duration = Duration::from_micros(868);
/// The loops measured, and the loops of the check that runs in any build.
const LOOPS: usize = 200;
const CHECKED_LOOPS: usize = 4;
/// The windows of the loops that take several results.
const MANY: u32 = 8;
const HEIGHT: u32 = 600;

fn thread_cpu() -> Duration {
    let t = clock_gettime(ClockId::ThreadCPUTime);
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

/// The app's job, its texts measured by an estimate (as before C16-4, when the loop measured
/// the worker's trees with its own measure), so that the measurement stays comparable.
struct Estimated(RevisionJob);

impl LayoutJob for Estimated {
    type Done = BuiltRevision;
    type Kept = KeptSelections;
    type Held = ();
    type Note = std::convert::Infallible;

    fn run(self, _: &(), kept: &mut KeptSelections) -> BuiltRevision {
        let made = kept.made();
        let decoration = self.0.build_prepared(&FixedAdvance::default(), kept);
        BuiltRevision {
            decoration,
            inexact: Vec::new(),
            estimated: false,
            measured_at: MeasureEpoch::default(),
            missed: None,
            selected_anew: kept.made() > made,
        }
    }

    fn apply(_: &mut (), note: Self::Note) {
        match note {}
    }
}

/// The layout worker, its results handed to the loop only once every request it was given
/// is laid out ([`Self::finish`], out of the measured time), so that a loop takes the
/// results of the loop before it.
struct Finishing {
    worker: LayoutWorker<EntityKey, Estimated>,
    /// Each key's newest request not laid out yet.
    asked: RefCell<HashMap<EntityKey, u64>>,
    done: RefCell<Vec<LayoutDone<EntityKey, BuiltRevision>>>,
}

impl Finishing {
    fn new() -> Self {
        Self {
            worker: LayoutWorker::spawn().expect("a layout worker"),
            asked: RefCell::new(HashMap::new()),
            done: RefCell::new(Vec::new()),
        }
    }

    /// Waits until every request asked for is laid out.
    fn finish(&self) {
        let mut waits = 0;
        while !self.asked.borrow().is_empty() {
            assert!(waits < 400, "the worker lays out what it was asked");
            waits += 1;
            self.worker.wait(Duration::from_millis(50));
            for done in self.worker.poll() {
                let mut asked = self.asked.borrow_mut();
                if asked.get(&done.key) == Some(&done.revision) {
                    asked.remove(&done.key);
                }
                self.done.borrow_mut().push(done);
            }
        }
    }
}

impl LayoutRunner for Finishing {
    fn request(
        &self,
        key: EntityKey,
        request: u64,
        job: RevisionJob,
    ) -> Result<(), LayoutWorkerError> {
        self.worker.request(key, request, Estimated(job))?;
        self.asked.borrow_mut().insert(key, request);
        Ok(())
    }

    fn release(&self, key: &EntityKey) {
        self.worker.release(key);
    }

    fn discard(&self, done: LayoutDone<EntityKey, BuiltRevision>) {
        drop(self.worker.discard(done));
    }

    fn let_go(&self, garbage: Box<dyn Send>) {
        drop(self.worker.discard(garbage));
    }

    fn cancel(&self, key: &EntityKey) {
        self.worker.cancel(key);
        self.asked.borrow_mut().remove(key);
        self.done.borrow_mut().retain(|d| &d.key != key);
    }

    fn poll(&self) -> Vec<LayoutDone<EntityKey, BuiltRevision>> {
        std::mem::take(&mut self.done.borrow_mut())
    }
}

/// Window `round`'s width.
fn width(round: usize) -> u32 {
    800 + (round as u32 % 400)
}

/// What the loops of [`installs`] did.
struct Installs {
    /// The CPU time of the loops that made a revision, sorted.
    cpu: Vec<Duration>,
    /// The CPU time of every measured loop, sorted.
    every: Vec<Duration>,
    /// How many loops made one.
    installed: usize,
    /// The fewest and the most revisions one of those loops made.
    fewest: usize,
    most: usize,
    /// The first window's last revision.
    last: UiSceneRevision,
    /// The measured loops where one unit alone took more than the UI share.
    exceptions: usize,
}

/// [`Installs`] of `windows` windows of `tree` (kokeWM's own), every window first on a
/// revision, over `installs` rounds of `windows` loops and the loop after them, each loop
/// resizing every window on a UI clock of `cpu`: the worker's results of a round's loops come
/// to the next round's first loop together. Checks that every window ends on a revision of
/// the tree laid out as the frame would.
/// `installs` rounds of `windows` windows of `tree`, on a UI clock of `cpu` whose units start
/// on `rates` and learn from loop to loop.
fn installs(
    tree: &Arc<Tree>,
    windows: u32,
    installs: usize,
    cpu: Rc<dyn CpuTime>,
    rates: UnitRates,
) -> Installs {
    let rates = std::cell::Cell::new(rates);
    let audit = RevisionAudit::begin();
    // As the app's loop: the revisions it releases are dropped on the worker.
    let drops = DeferredDrops::begin();
    let clock = MonotonicClock;
    let runner = Finishing::new();
    let measure = FixedAdvance::default();
    let mut ui: UiWindows<u32> = UiWindows::default();
    ui.set_own(Some(Arc::clone(tree)));
    let size = |round| WindowSize {
        width: width(round),
        height: HEIGHT,
    };
    for n in 1..=windows {
        ui.map(
            window(n),
            &Mapped {
                app_id: "foot",
                title: "t",
                dialog: false,
                xwayland: false,
                decorated: true,
                size: size(0),
                states: WindowStates::default(),
                insets: Insets::default(),
            },
        );
    }
    // Every window on its first revision and nothing left to lay out, so that each round's
    // first loop takes every window's result (the first loop also: its round is a whole one).
    let run = |ui: &mut UiWindows<u32>| {
        let mut on = UiClock::with_rates(Rc::clone(&cpu), rates.get());
        let ran = ui.run_on(&clock, &mut on, &runner, &measure);
        runner.let_go(Box::new(drops.take()));
        rates.set(on.rates());
        (ran, on.finish())
    };
    while run(&mut ui).0.busy {
        runner.finish();
    }
    let mut exceptions = 0;
    let mut cpu = Vec::with_capacity(installs);
    let mut every = Vec::with_capacity(installs * windows as usize + 1);
    let (mut installed, mut fewest, mut most) = (0, usize::MAX, 0);
    let loops = installs * windows as usize + 1;
    for round in 1..=loops {
        for n in 1..=windows {
            ui.resized(window(n), size(round));
        }
        let made = audit.made();
        let start = thread_cpu();
        let (_, spent) = run(&mut ui);
        let took = thread_cpu() - start;
        every.push(took);
        if audit.made() > made {
            exceptions += usize::from(spent.overran.is_some());
            installed += 1;
            fewest = fewest.min(audit.made() - made);
            most = most.max(audit.made() - made);
            cpu.push(took);
        }
        if round % windows as usize == 0 {
            runner.finish();
        }
    }
    while run(&mut ui).0.busy {
        runner.finish();
    }
    assert_eq!(
        ui.counts().refused,
        0,
        "the budget holds every window's tree"
    );
    let selection = Selection::new(tree, DRAWN, &PointerState::default());
    let laid = layout(&LayoutInput::new(
        tree,
        &selection,
        &WindowFacts {
            title: "t",
            app_id: "foot",
            ..WindowFacts::default()
        },
        size(loops),
        &measure,
    ));
    for n in 1..=windows {
        let revision = ui.revision(window(n)).expect("a revision of the tree");
        assert_eq!(revision.tree().len(), MAX_NODES);
        assert_eq!(
            revision.layout(),
            &laid,
            "window {n}: as the frame would lay it out"
        );
    }
    cpu.sort_unstable();
    every.sort_unstable();
    Installs {
        cpu,
        every,
        installed,
        fewest,
        most,
        last: ui.revision(window(1)).expect("a revision").clone(),
        exceptions,
    }
}

/// The median CPU time of the two parts of a revision the loop makes (record only): the
/// scene at rest and the hit table of `revision`'s tree, selection and layout.
fn revision_parts(revision: &UiSceneRevision) -> (Duration, Duration) {
    let facts = WindowFacts {
        title: "t",
        app_id: "foot",
        ..WindowFacts::default()
    };
    let median = |part: &dyn Fn()| {
        let mut runs: Vec<Duration> = (0..50)
            .map(|_| {
                let start = thread_cpu();
                part();
                thread_cpu() - start
            })
            .collect();
        runs.sort_unstable();
        runs[runs.len() / 2]
    };
    let (tree, selection, laid) = (revision.tree(), revision.selection(), revision.layout());
    (
        median(&|| drop(UiScene::new(tree, selection, laid, &facts, &AtRest))),
        median(&|| drop(HitTable::new(tree, selection, laid))),
    )
}

#[test]
fn every_loop_of_the_install_measurement_takes_a_result_and_ends_on_the_last_size() {
    const { assert!(CHAIN + 2 <= MAX_DEPTH) };
    for dress in Dress::ALL {
        let tree = Arc::new(largest(dress));
        assert_eq!(tree.len(), MAX_NODES, "{dress:?}");
        for windows in [1, MANY] {
            let done = installs(
                &tree,
                windows,
                CHECKED_LOOPS,
                Rc::new(ManualCpu::default()),
                UnitRates::free(),
            );
            assert_eq!(
                (done.installed, done.fewest, done.most),
                (CHECKED_LOOPS, windows as usize, windows as usize),
                "{dress:?}, {windows} windows: every round's first loop takes every window's \
                 result"
            );
        }
    }
}

/// Every loop that takes a result and lays the tree out again within the loop's budget
/// (ADR-031 decision 18; Codex CP-M6-R R2-3), on the loop's UI clock (the installs a loop
/// makes spread over loops). Red while the main loop makes the largest tree's revision
/// (C-16's open hole: J-5187; C16-4, C16-5).
#[test]
#[ignore = "a measurement: run in a release build (m6-plan C-16, Codex CP-M6-R R2-3)"]
fn a_largest_tree_relayout_and_its_install_stay_within_the_loop_budget() {
    if cfg!(debug_assertions) {
        panic!("a measurement of a release build");
    }
    let mut over = Vec::new();
    for dress in Dress::ALL {
        let tree = Arc::new(largest(dress));
        for windows in [1, MANY] {
            let Installs {
                cpu,
                every,
                installed,
                fewest,
                most,
                last,
                exceptions,
            } = installs(
                &tree,
                windows,
                LOOPS,
                Rc::new(ThreadCpu),
                UnitRates::default(),
            );
            // On the UI clock a loop that installs the largest tree's revision does not also
            // lay a window out again: the loops alternate.
            assert!(installed > 0, "{dress:?}, {windows} windows: installs");
            let (every_p99, every_longest) =
                (every[every.len() * 99 / 100], every[every.len() - 1]);
            let p99 = cpu[cpu.len() * 99 / 100];
            let longest = *cpu.last().expect("loops");
            let (scene, hits) = revision_parts(&last);
            println!(
                "largest tree ({MAX_NODES} nodes, {CHAIN} deep, {dress:?}), {windows} windows, \
                 {installed} loops that installed {fewest}..={most} each ({exceptions} UI clock \
                 exceptions): CPU p99 {p99:?}, longest {longest:?}, median {:?}; a revision's \
                 scene {scene:?}, hit table {hits:?} (medians); every loop ({}): CPU p99 \
                 {every_p99:?}, longest {every_longest:?}",
                cpu[cpu.len() / 2],
                every.len()
            );
            if p99 > BUDGET || longest > BUDGET {
                over.push(format!(
                    "{dress:?} x{windows}: CPU p99 {p99:?}, longest {longest:?} over {BUDGET:?}"
                ));
            }
        }
    }
    assert!(over.is_empty(), "the main loop's share: {over:?}");
}
