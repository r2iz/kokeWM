// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (pure; m6-plan 5 U5's rows that need neither the draw path nor the springs): every
//! window's decoration through `UiWindows`, the app's side faked (a clock, a layout worker
//! that finishes when told, a host that numbers its notices).

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use koke_policy::contract::UiSlotId;
use koke_policy::contract::ui::{
    UiAtom, UiContent, UiDecoration, UiInsert, UiInsetsCase, UiMask, UiNode, UiNodeId, UiOp,
    UiRole, UiSetStyle, UiStateAtom, UiStateSpace, UiStyle, UiStyleState, UiText,
};
use koke_policy::ui::UiDeclarations;
use koke_time::{Clock, ManualClock, MonoTime};
use koke_ui::{FixedAdvance, Insets, LayoutDone, LayoutWorkerError, NodeId, UiPoint, WindowSize};

use super::{Configure, Mapped, PointerAction, Ran, UiWindows};
use crate::app::ui::atoms::WindowStates;
use crate::app::ui::budget::{Holding, UiBudget};
use crate::app::ui::entity::Shown;
use crate::app::ui::layouts::job::{BuiltRevision, RevisionJob};
use crate::app::ui::layouts::{EntityKey, Lane, LayoutRunner, MAX_LOOP_LAYOUTS};
use crate::app::ui::places::Places;
use crate::app::ui::pointer::{Clicked, CustomClick, Declared};
use crate::app::ui::rebuild::Notices;
use crate::app::ui::revision::RevisionAudit;
use crate::app::ui::test_support::{bar, bar_for, declare, node, patch, rebuilt_bar, window};
use crate::app::ui::text_cache::measure::{LayoutMeasure, MeasureEpoch, MeasureFeed};
use crate::app::ui::ui_clock::UiClock;
use crate::app::ui::ui_clock::fake::TickingCpu;
use crate::app::ui::windows::kept::KeptSelections;
use crate::wm::WindowId;

/// What the app told the layout worker, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Told {
    Request(EntityKey, u64),
    Release(EntityKey),
    Cancel(EntityKey),
}

/// A layout worker that builds what it was asked for when told to, as the real one does (a
/// key's selections kept between its jobs, let go by a release in its order among the key's
/// requests, forgotten by a cancel), measuring by an estimate.
#[derive(Default)]
struct Worker {
    waiting: RefCell<Vec<(EntityKey, u64, RevisionJob)>>,
    /// The jobs it took ([`Self::start`]): a newer request no longer replaces them.
    under_way: RefCell<Vec<(EntityKey, u64, RevisionJob)>>,
    done: RefCell<Vec<LayoutDone<EntityKey, BuiltRevision>>>,
    kept: RefCell<HashMap<EntityKey, KeptSelections>>,
    /// The keys released after a request that waits: let go once it is built.
    released: RefCell<Vec<EntityKey>>,
    told: RefCell<Vec<Told>>,
    full: bool,
    /// It could not start (`LayoutRunner::running`).
    stopped: bool,
    /// The epoch of the measures its builds measure as (`LayoutRunner::measure_epoch`; none:
    /// it keeps no copy).
    epoch: std::cell::Cell<Option<MeasureEpoch>>,
    /// Its builds measure from no shape (every run estimated, at [`Self::epoch`]); else by
    /// `FixedAdvance`.
    estimating: std::cell::Cell<bool>,
    /// How many runs its builds estimated.
    estimated_runs: std::cell::Cell<usize>,
    /// How many results the app handed back to be dropped where they were built.
    discarded: std::cell::Cell<usize>,
}

impl LayoutRunner for Worker {
    fn request(
        &self,
        key: EntityKey,
        request: u64,
        job: RevisionJob,
    ) -> Result<(), LayoutWorkerError> {
        if self.full {
            return Err(LayoutWorkerError::Full);
        }
        self.told.borrow_mut().push(Told::Request(key, request));
        let mut waiting = self.waiting.borrow_mut();
        if waiting.iter().any(|(k, _, _)| *k == key) && self.released.borrow().contains(&key) {
            // The release after the replaced request falls before this one.
            self.released.borrow_mut().retain(|k| *k != key);
            self.kept.borrow_mut().remove(&key);
        }
        waiting.retain(|(k, _, _)| *k != key);
        waiting.push((key, request, job));
        Ok(())
    }

    fn release(&self, key: &EntityKey) {
        self.told.borrow_mut().push(Told::Release(*key));
        if self.waiting.borrow().iter().any(|(k, _, _)| k == key) {
            self.released.borrow_mut().push(*key);
        } else {
            self.kept.borrow_mut().remove(key);
        }
    }

    fn cancel(&self, key: &EntityKey) {
        self.told.borrow_mut().push(Told::Cancel(*key));
        self.waiting.borrow_mut().retain(|(k, _, _)| k != key);
        self.under_way.borrow_mut().retain(|(k, _, _)| k != key);
        self.done.borrow_mut().retain(|d| &d.key != key);
        self.released.borrow_mut().retain(|k| k != key);
        self.kept.borrow_mut().remove(key);
    }

    fn poll(&self) -> Vec<LayoutDone<EntityKey, BuiltRevision>> {
        std::mem::take(&mut self.done.borrow_mut())
    }

    fn running(&self) -> bool {
        !self.stopped
    }

    fn measure_epoch(&self) -> Option<MeasureEpoch> {
        self.epoch.get()
    }

    fn discard(&self, done: LayoutDone<EntityKey, BuiltRevision>) {
        self.discarded.set(self.discarded.get() + 1);
        drop(done);
    }
}

impl Worker {
    /// Its thread ended and one started in its place (`WorkerRunner::follow`): the requests
    /// that waited, the results not polled and what it kept are gone.
    fn restart(&self) {
        self.waiting.borrow_mut().clear();
        self.under_way.borrow_mut().clear();
        self.done.borrow_mut().clear();
        self.released.borrow_mut().clear();
        self.kept.borrow_mut().clear();
    }

    /// Builds the jobs under way, then every request that waits.
    fn finish(&self) {
        self.finish_started();
        let waiting = std::mem::take(&mut *self.waiting.borrow_mut());
        self.build(waiting);
    }

    /// Takes the requests that wait as its jobs under way: a newer request of a key waits
    /// after its job, as on the real worker.
    fn start(&self) {
        let waiting = std::mem::take(&mut *self.waiting.borrow_mut());
        self.under_way.borrow_mut().extend(waiting);
    }

    /// Builds the jobs under way ([`Self::start`]) alone.
    fn finish_started(&self) {
        let under_way = std::mem::take(&mut *self.under_way.borrow_mut());
        self.build(under_way);
    }

    fn build(&self, jobs: Vec<(EntityKey, u64, RevisionJob)>) {
        for (key, revision, job) in jobs {
            let mut kept = self.kept.borrow_mut();
            let kept_of = kept.entry(key).or_default();
            let made = kept_of.made();
            let estimating = self.estimating.get();
            // Off the test's thread, as the worker builds (the audit tells the two apart).
            let (decoration, inexact) = std::thread::scope(|s| {
                s.spawn(|| {
                    if estimating {
                        let copy =
                            MeasureFeed::default().start(&koke_text::LearnedMeasures::default());
                        let measure = LayoutMeasure::new(&copy);
                        let decoration = job.build_prepared(&measure, kept_of);
                        (decoration, measure.into_inexact())
                    } else {
                        let decoration = job.build_prepared(&FixedAdvance::default(), kept_of);
                        (decoration, Vec::new())
                    }
                })
                .join()
                .expect("built")
            });
            let selected_anew = kept_of.made() > made;
            self.estimated_runs
                .set(self.estimated_runs.get() + inexact.len());
            let mut released = self.released.borrow_mut();
            if released.contains(&key) {
                released.retain(|k| *k != key);
                kept.remove(&key);
            }
            self.done.borrow_mut().push(LayoutDone {
                key,
                revision,
                result: BuiltRevision {
                    decoration,
                    estimated: !inexact.is_empty(),
                    inexact,
                    measured_at: self.epoch.get().unwrap_or_default(),
                    missed: None,
                    selected_anew,
                },
            });
        }
    }

    fn requests(&self) -> usize {
        self.waiting.borrow().len()
    }

    /// How many selections the worker keeps of `key`.
    fn kept_of(&self, key: &EntityKey) -> usize {
        self.kept.borrow().get(key).map_or(0, KeptSelections::kept)
    }

    /// What the app told the worker of window `n`'s lanes, in order.
    fn told_of(&self, n: u32) -> Vec<Told> {
        self.told
            .borrow()
            .iter()
            .filter(|t| {
                let (Told::Request(key, _) | Told::Release(key) | Told::Cancel(key)) = t;
                key.window == window(n)
            })
            .cloned()
            .collect()
    }
}

/// A host that numbers its notices from 1.
#[derive(Default)]
struct Host {
    told: Vec<(UiSlotId, WindowId, Vec<bool>)>,
}

impl Notices for Host {
    fn tell(
        &mut self,
        slot: UiSlotId,
        window: WindowId,
        atoms: Vec<bool>,
        _cause: crate::app::ui::rebuild::NoticeCause,
    ) -> Option<u32> {
        self.told.push((slot, window, atoms));
        Some(u32::try_from(self.told.len()).expect("few"))
    }

    fn hides(&self, _: &[std::sync::Arc<crate::capture::Names>]) -> bool {
        false
    }
}

struct App {
    ui: UiWindows<u32>,
    declared: UiDeclarations,
    clock: ManualClock,
    worker: Worker,
    host: Host,
    windows: Vec<u32>,
    /// What the test's thread (the loop's) and the worker built (m7-plan C16-6).
    audit: RevisionAudit,
}

/// m7-plan C16-4, C16-6: in every test of the loop, the loop selected, laid out, scened and
/// hit-tabled no tree the worker builds, nor worked out its publication's retargets (J-5998).
impl Drop for App {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            assert_eq!(
                self.audit.loop_worked_worker_trees(),
                0,
                "the loop built a tree the worker builds"
            );
        }
    }
}

const SIZE: WindowSize = WindowSize {
    width: 200,
    height: 100,
};

const MAXIMIZED: WindowStates = WindowStates {
    maximized: true,
    fullscreen: false,
    snapped_left: false,
    snapped_right: false,
    snapped_top: false,
    snapped_bottom: false,
};

const FULLSCREEN: WindowStates = WindowStates {
    maximized: false,
    fullscreen: true,
    snapped_left: false,
    snapped_right: false,
    snapped_top: false,
    snapped_bottom: false,
};

impl App {
    fn new() -> Self {
        Self::with(UiWindows::default())
    }

    fn with(ui: UiWindows<u32>) -> Self {
        Self {
            ui,
            declared: UiDeclarations::default(),
            clock: ManualClock::new(MonoTime::from_since_origin(Duration::from_secs(1))),
            worker: Worker::default(),
            host: Host::default(),
            windows: Vec::new(),
            audit: RevisionAudit::begin(),
        }
    }

    fn now(&self) -> MonoTime {
        self.clock.now()
    }

    /// The policy's batch of UI `changes`.
    fn batch(&mut self, changes: &[koke_policy::ui::UiChange]) {
        let world = crate::app::ui::test_support::world(&self.windows);
        let applied = (self.declared).apply(changes, &world, &|_: &[u8]| true, &self.ui);
        assert_eq!(applied.refused, [], "every change is taken");
        let now = self.now();
        if applied.declarations == self.declared {
            self.ui.made_again(&applied.patched);
        } else {
            self.declared = applied.declarations;
            self.ui.batch(&self.declared, &applied.patched, now);
        }
    }

    fn set_title(&mut self, n: u32, title: &str) {
        let app_id = self.ui.windows[&window(n)].atoms.app_id().to_owned();
        self.ui.set_names(window(n), &app_id, title);
    }

    fn map_as(&mut self, n: u32, app_id: &str, decorated: bool) {
        self.windows.push(n);
        let insets = self.first_insets(app_id, decorated);
        self.ui.map(
            window(n),
            &Mapped {
                app_id,
                title: "t",
                dialog: false,
                xwayland: false,
                decorated,
                size: SIZE,
                states: WindowStates::default(),
                insets,
            },
        );
    }

    /// The insets the app asks a window's first size with: those of the slot it takes.
    fn first_insets(&self, app_id: &str, decorated: bool) -> Insets {
        if !decorated {
            return Insets::default();
        }
        let mut places = Places::default();
        places.sync(&self.declared);
        places
            .choose(&crate::app::ui::places::WindowKind {
                app_id,
                dialog: false,
            })
            .map_or(crate::app::ui::entity::EMERGENCY_INSETS, |p| {
                p.tree.insets(koke_ui::Combination(0))
            })
    }

    fn map(&mut self, n: u32) {
        self.map_as(n, "foot", true);
        self.ui.policy_sees(window(n));
    }

    fn run(&mut self) -> Ran {
        self.ui
            .run(&self.clock, &self.worker, &FixedAdvance::default())
    }

    /// A loop on a UI clock each of whose units takes `tick` of the CPU.
    fn run_ticking(&mut self, tick: Duration) -> Ran {
        let cpu = std::rc::Rc::new(TickingCpu::new(tick));
        self.ui.run_on(
            &self.clock,
            &mut UiClock::start(cpu),
            &self.worker,
            &FixedAdvance::default(),
        )
    }

    fn flush(&mut self) -> usize {
        let now = self.now();
        self.ui.flush_notices(now, &mut self.host)
    }

    fn top(&self, n: u32) -> Option<u32> {
        self.ui.revision(window(n)).map(|r| r.insets().top)
    }

    fn id(&self, n: u32) -> Option<crate::app::ui::revision::UiRevisionId> {
        self.ui.revision(window(n)).map(|r| r.id())
    }

    fn configure(&mut self, n: u32, states: WindowStates, serial: u32) {
        let now = self.now();
        self.ui.configure(
            window(n),
            Configure {
                states,
                decorated: true,
                size: SIZE,
                serial,
            },
            now,
        );
    }
}

/// A bar of insets `top` whose space is `maximized` and `focused`: focused, its bar is
/// filled; maximized, its insets are 0 and the bar is gone.
fn focus_bar(top: u32) -> UiDecoration {
    let mut d = bar(top);
    d.space = Some(UiStateSpace {
        atoms: vec![
            UiAtom::State(UiStateAtom::Maximized),
            UiAtom::State(UiStateAtom::Focused),
        ],
    });
    d.insets_cases = vec![UiInsetsCase {
        when: UiMask::of([1, 3]),
        insets: koke_policy::contract::ui::UiInsets::default(),
    }];
    let bar = &mut d.root.children[0];
    bar.present = Some(UiMask::of([0, 2]));
    bar.cases = vec![koke_policy::contract::ui::UiCase {
        when: UiMask::of([2]),
        style: UiStyle {
            fill: Some(koke_policy::contract::ui::UiFill::Solid(0x2222_22FF)),
            ..UiStyle::default()
        },
    }];
    d
}

/// A decoration of more nodes than a loop lays out: [`bar`] and `n` boxes between the bar
/// and the client area, in every combination.
fn wide(n: u32, top: u32) -> UiDecoration {
    let mut d = bar(top);
    let client = d.root.children.pop().expect("the client area");
    d.root
        .children
        .extend((0..n).map(|i| node(100 + i, UiContent::Box)));
    d.root.children.push(client);
    d
}

/// `d` for windows of `app_id` alone.
fn with_match(d: UiDecoration, app_id: &str) -> UiDecoration {
    UiDecoration {
        window_match: Some(koke_policy::contract::WindowMatch {
            app_id: app_id.to_owned(),
            roles: Vec::new(),
        }),
        ..d
    }
}

fn opaque_bar() -> UiOp {
    UiOp::SetStyle(UiSetStyle {
        id: UiNodeId(2),
        state: UiStyleState::Base,
        style: Some(UiStyle {
            opacity: Some(1.0),
            ..UiStyle::default()
        }),
    })
}

fn bar_opacity(app: &App, n: u32) -> Option<f32> {
    app.ui
        .revision(window(n))
        .and_then(|r| r.tree().node(NodeId(2)))
        .and_then(|node| node.style.opacity)
}

// --- Slots, entities and publication. ---

#[test]
fn a_mapped_window_publishes_its_slot_s_decoration_whole() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    let ran = app.run();
    assert_eq!(ran.published, [window(1)]);
    assert_eq!(
        ran.configures,
        [],
        "its first size was asked with these insets"
    );
    let revision = app.ui.revision(window(1)).expect("decorated");
    assert_eq!(revision.insets().top, 20);
    assert_eq!(
        revision.layout().insets(),
        revision.insets(),
        "one publication"
    );
    assert!(
        revision.hits().at(UiPoint::new(10.0, 10.0)).is_some(),
        "the bar is hit"
    );
    assert_eq!(app.run(), Ran::default(), "nothing changed");
}

#[test]
fn a_window_no_slot_matches_draws_kokewm_s_own_or_the_emergency_frame() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(bar_for(20, "org.a")))]);
    app.map_as(1, "org.b", true);
    app.run();
    assert!(matches!(app.ui.shown(window(1)), Some(Shown::Emergency)));
    let own = std::sync::Arc::new(crate::app::ui::convert::tree(&bar(28)).expect("a tree"));
    app.ui.set_own(Some(own));
    let ran = app.run();
    assert_eq!(
        ran.configures,
        [window(1)],
        "other insets than the emergency frame's"
    );
    let now = app.now();
    app.ui.configured(window(1), 3, now);
    app.ui.committed(window(1), 3);
    assert_eq!(app.run().published, [window(1)]);
    assert!(matches!(
        app.ui.shown(window(1)),
        Some(Shown::Decorated { declared: None, .. })
    ));
}

#[test]
fn windows_kokewm_does_not_decorate_or_fullscreen_ones_show_none() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map_as(1, "foot", false);
    app.map(2);
    app.run();
    assert!(matches!(app.ui.shown(window(1)), Some(Shown::Bare)));
    assert_eq!(app.ui.insets(window(1)), Insets::default());
    assert_eq!(
        app.ui.insets_for(window(2), FULLSCREEN, true),
        Insets::default()
    );
    app.configure(2, FULLSCREEN, 5);
    app.ui.committed(window(2), 5);
    let ran = app.run();
    assert_eq!(ran.published, [window(2)]);
    assert!(matches!(app.ui.shown(window(2)), Some(Shown::Bare)));
}

// --- Insets on configures (m6-plan 3.30, 3.60, 4.12). ---

/// A declaration that changes the insets configures the windows whose insets change, and no
/// other (the number of configures is the number of windows whose insets change).
#[test]
fn a_declaration_configures_only_the_windows_whose_insets_change() {
    let mut app = App::new();
    app.batch(&[
        declare(1, 1, Some(bar_for(20, "org.a"))),
        declare(2, 1, Some(bar(30))),
    ]);
    app.map_as(1, "org.a", true);
    app.map_as(2, "org.b", true);
    app.map_as(3, "org.c", true);
    app.run();
    app.batch(&[declare(2, 2, Some(bar(40)))]);
    let ran = app.run();
    assert_eq!(ran.configures, [window(2), window(3)]);
    assert_eq!(ran.published, [], "they wait for their configures");
    assert_eq!(app.top(2), Some(30));
    let now = app.now();
    app.ui.configured(window(2), 10, now);
    app.ui.configured(window(3), 11, now);
    app.ui.committed(window(2), 10);
    let ran = app.run();
    assert_eq!(ran.published, [window(2)]);
    assert_eq!(app.top(2), Some(40));
    assert_eq!(app.top(3), Some(30), "not committed yet");

    // A declaration that keeps the insets publishes at once.
    app.batch(&[patch(1, 1, None, None, vec![opaque_bar()])]);
    let ran = app.run();
    assert_eq!(ran.configures, []);
    assert_eq!(ran.published, [window(1)]);
}

/// Maximize: the insets ride on the configure the app sends for the new size; an ack alone
/// (no commit) publishes nothing; the commit publishes the tree, insets and hits together.
#[test]
fn maximize_carries_its_insets_on_its_own_configure() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.run();
    let before = app.id(1);
    assert_eq!(app.ui.insets_for(window(1), MAXIMIZED, true).top, 0);
    app.configure(1, MAXIMIZED, 5);
    let ran = app.run();
    assert_eq!(ran.configures, [], "no configure of its own");
    assert_eq!(ran.published, []);
    assert_eq!(app.id(1), before);
    app.ui.committed(window(1), 4);
    assert_eq!(app.run().published, [], "an older serial's commit");
    app.ui.committed(window(1), 5);
    let ran = app.run();
    assert_eq!(ran.published, [window(1)]);
    assert_eq!(app.top(1), Some(0));
    let revision = app.ui.revision(window(1)).expect("decorated");
    assert!(
        revision.layout().get(NodeId(2)).is_none(),
        "maximized, the bar is not there"
    );
}

#[test]
fn maximize_then_restore_before_the_commit_publishes_the_restore_alone() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.run();
    app.configure(1, MAXIMIZED, 5);
    app.run();
    app.configure(1, WindowStates::default(), 6);
    app.ui.committed(window(1), 5);
    assert_eq!(app.run().published, [], "the maximize's commit");
    assert_eq!(app.top(1), Some(20));
    app.ui.committed(window(1), 6);
    let ran = app.run();
    assert_eq!(ran.published, [window(1)]);
    assert_eq!(app.top(1), Some(20));
    let revision = app.ui.revision(window(1)).expect("decorated");
    assert!(revision.layout().get(NodeId(2)).is_some(), "restored");
}

#[test]
fn a_configure_that_is_not_committed_times_out() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.run();
    app.configure(1, MAXIMIZED, 5);
    app.run();
    assert_eq!(
        app.ui.deadline(),
        app.now().checked_add(crate::wm::txn::TIMEOUT)
    );
    app.clock
        .advance(crate::wm::txn::TIMEOUT - Duration::from_millis(1));
    assert_eq!(app.run().published, []);
    app.clock.advance(Duration::from_millis(1));
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(app.top(1), Some(0));
}

#[test]
fn consecutive_declarations_ask_for_a_new_configure_each() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.run();
    app.batch(&[declare(1, 2, Some(bar(30)))]);
    assert_eq!(app.run().configures, [window(1)]);
    let now = app.now();
    app.ui.configured(window(1), 10, now);
    app.batch(&[declare(1, 3, Some(bar(40)))]);
    assert_eq!(app.run().configures, [window(1)], "a new serial");
    app.ui.configured(window(1), 11, now);
    app.ui.committed(window(1), 10);
    assert_eq!(app.run().published, []);
    app.ui.committed(window(1), 11);
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(app.top(1), Some(40));
}

#[test]
fn an_unmap_during_a_configure_drops_it() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.run();
    app.configure(1, MAXIMIZED, 5);
    app.run();
    app.ui.unmap(window(1), &app.worker);
    app.ui.committed(window(1), 5);
    assert_eq!(app.run(), Ran::default());
    assert!(app.ui.shown(window(1)).is_none());
    assert_eq!(app.ui.counts().held, Holding::default(), "nothing held");
}

/// While a configure waits, the now lane still takes what keeps the insets it shows (the
/// pointer's hover), and the pending revision gets the same values.
#[test]
fn hover_during_a_maximize_shows_at_once_and_in_the_pending_revision() {
    let mut app = App::new();
    let mut hovered = bar(20);
    hovered.root.children[0].hover = Some(UiStyle {
        opacity: Some(0.5),
        ..UiStyle::default()
    });
    app.batch(&[declare(1, 1, Some(hovered))]);
    app.map(1);
    app.run();
    app.configure(1, MAXIMIZED, 5);
    app.run();
    assert!(
        app.ui
            .pointer_motion(window(1), Some(UiPoint::new(10.0, 10.0).into()))
    );
    let ran = app.run();
    assert_eq!(ran.published, [window(1)], "at once");
    assert_eq!(app.top(1), Some(20));
    app.ui.committed(window(1), 5);
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(app.top(1), Some(0));
}

// --- Atoms, rebuilds and the hand-over (m6-plan 3.59, 4.3a). ---

#[test]
fn an_atom_s_change_switches_the_combination_without_telling_the_host() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(focus_bar(20)))]);
    app.map(1);
    app.run();
    assert!(!bar_painted(&app, 1));
    app.ui.focus(window(1), true);
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(app.flush(), 0, "no round trip");
    assert!(bar_painted(&app, 1), "focused, its case applies");
    assert_eq!(app.top(1), Some(20));
    app.ui.focus(window(1), false);
    assert_eq!(app.run().published, [window(1)]);
    assert!(!bar_painted(&app, 1), "inactive");
}

/// [`bar`] whose space is `maximized` and then `atoms`, any of which fills the bar.
fn space_bar(atoms: &[UiStateAtom]) -> UiDecoration {
    let mut d = bar(20);
    let mut space = vec![UiAtom::State(UiStateAtom::Maximized)];
    space.extend(atoms.iter().map(|a| UiAtom::State(*a)));
    let combinations = 1usize << space.len();
    d.space = Some(UiStateSpace { atoms: space });
    d.insets_cases = vec![UiInsetsCase {
        when: UiMask::of((0..combinations).filter(|c| c & 1 == 1)),
        insets: koke_policy::contract::ui::UiInsets::default(),
    }];
    let bar = &mut d.root.children[0];
    bar.present = Some(UiMask::of((0..combinations).filter(|c| c & 1 == 0)));
    bar.cases = vec![koke_policy::contract::ui::UiCase {
        when: UiMask::of((0..combinations).filter(|c| c & !1 != 0)),
        style: UiStyle {
            fill: Some(koke_policy::contract::ui::UiFill::Solid(0xFF00_00FF)),
            ..UiStyle::default()
        },
    }];
    d
}

#[test]
fn urgent_moving_and_resizing_switch_the_combination() {
    let mut app = App::new();
    app.batch(&[declare(
        1,
        1,
        Some(space_bar(&[
            UiStateAtom::Urgent,
            UiStateAtom::Moving,
            UiStateAtom::Resizing,
        ])),
    )]);
    app.map(1);
    app.run();
    assert!(!bar_painted(&app, 1));
    app.ui.activation_refused(window(1));
    assert_eq!(app.run().published, [window(1)]);
    assert!(bar_painted(&app, 1), "urgent");
    app.ui.focus(window(1), true);
    assert_eq!(app.run().published, [window(1)]);
    assert!(!bar_painted(&app, 1), "the focus ends it");
    app.ui.set_resizing(window(1), true);
    assert_eq!(app.run().published, [window(1)]);
    assert!(bar_painted(&app, 1), "resizing");
    app.ui.set_resizing(window(1), false);
    app.ui.set_moving(window(1), true);
    let ran = app.run();
    assert_eq!(ran.published, [window(1)]);
    assert_eq!(ran.configures, [], "no insets change");
    assert!(bar_painted(&app, 1), "moving");
}

/// C-40 (a snap and a move; J-4919's appendix-C gap): a snap's insets ride on the configure the
/// app sends for it (none of their own) and are published with its commit; a move (the
/// interaction's `moving` atom, not a window state) asks for no configure, its combination
/// switches, and the snapped insets stay (the cases hang on window states alone), as they do
/// once it ends.
#[test]
fn a_snap_carries_its_insets_on_its_configure_and_a_move_keeps_them() {
    let snapped_left = WindowStates {
        snapped_left: true,
        ..WindowStates::default()
    };
    let mut d = bar(20);
    d.space = Some(UiStateSpace {
        atoms: vec![
            UiAtom::State(UiStateAtom::SnappedLeft),
            UiAtom::State(UiStateAtom::Moving),
        ],
    });
    // Snapped left, moving or not: a thinner bar.
    d.insets_cases = vec![UiInsetsCase {
        when: UiMask::of([1, 3]),
        insets: koke_policy::contract::ui::UiInsets {
            top: 12,
            right: 0,
            bottom: 0,
            left: 0,
        },
    }];
    d.root.children[0].present = None;
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(d))]);
    app.map(1);
    app.run();
    assert_eq!(app.top(1), Some(20));
    assert_eq!(app.ui.insets_for(window(1), snapped_left, true).top, 12);
    app.configure(1, snapped_left, 5);
    let ran = app.run();
    assert_eq!(ran.configures, [], "no configure of its own");
    assert_eq!(ran.published, [], "nothing before its commit");
    app.ui.committed(window(1), 5);
    let ran = app.run();
    assert_eq!(ran.published, [window(1)]);
    assert_eq!(app.top(1), Some(12), "the snap's insets, with its commit");
    app.ui.set_moving(window(1), true);
    let ran = app.run();
    assert_eq!(ran.configures, [], "a move asks for no configure");
    assert_eq!(ran.published, [window(1)], "its combination switches");
    assert_eq!(
        app.top(1),
        Some(12),
        "the snapped insets stay while it moves"
    );
    app.ui.set_moving(window(1), false);
    let ran = app.run();
    assert_eq!(ran.configures, []);
    assert_eq!(app.top(1), Some(12));
}

/// Whether the shown revision paints the bar (its case's fill).
fn bar_painted(app: &App, n: u32) -> bool {
    app.ui
        .revision(window(n))
        .is_some_and(|r| r.scene().items().iter().any(|item| item.node == NodeId(2)))
}

#[test]
fn a_new_app_id_takes_another_slot() {
    let mut app = App::new();
    app.batch(&[
        declare(1, 1, Some(bar_for(20, "org.a"))),
        declare(2, 1, Some(bar(20))),
    ]);
    app.map_as(1, "org.b", true);
    app.run();
    let slot = |app: &App| match app.ui.shown(window(1)) {
        Some(Shown::Decorated {
            declared: Some(d), ..
        }) => Some(d.slot),
        _ => None,
    };
    assert_eq!(slot(&app), Some(UiSlotId(2)));
    app.ui.set_names(window(1), "org.a", "t");
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(slot(&app), Some(UiSlotId(1)));
}

#[test]
fn a_rebuild_is_asked_for_its_inputs_once_in_flight() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(rebuilt_bar(20)))]);
    app.map(1);
    app.run();
    assert_eq!(app.flush(), 1, "it takes the slot");
    assert_eq!(app.host.told, [(UiSlotId(1), window(1), vec![false])]);
    app.ui.focus(window(1), true);
    app.set_title(1, "new title");
    assert_eq!(app.flush(), 0, "one in flight");
    app.ui.rebuild_answered(UiSlotId(1), window(1), 1);
    assert_eq!(app.flush(), 1);
    assert_eq!(app.host.told[1], (UiSlotId(1), window(1), vec![true]));
    app.set_title(1, "newer title");
    app.ui.rebuild_answered(UiSlotId(1), window(1), 2);
    assert_eq!(app.flush(), 1, "the title is an input too");
    app.ui.rebuild_answered(UiSlotId(1), window(1), 3);
    app.ui.set_moving(window(1), true);
    assert_eq!(app.flush(), 0, "moving is not an input of this slot");
}

/// A window's notices wait until the policy's world shows it (its map): an answer the host
/// made for a window it does not know is dropped (`UnknownWindow`; seen in the e2e
/// `nested_policy_ui_rebuild_title`).
#[test]
fn a_rebuild_waits_until_the_policy_sees_the_window() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(rebuilt_bar(20)))]);
    app.map_as(1, "foot", true);
    app.run();
    assert_eq!(app.flush(), 0, "not told before the policy sees the window");
    assert!(app.host.told.is_empty());
    app.ui.policy_sees(window(1));
    assert_eq!(app.flush(), 1, "told once it does");
    assert_eq!(app.host.told, [(UiSlotId(1), window(1), vec![false])]);
}

#[test]
fn the_host_s_going_ends_the_notices_and_its_successor_is_told_again() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(rebuilt_bar(20)))]);
    app.map(1);
    app.run();
    app.flush();
    app.ui.host_gone();
    assert_eq!(app.flush(), 0);
    assert!(
        app.ui.revision(window(1)).is_some(),
        "the window keeps its tree"
    );
    app.batch(&[declare(1, 2, Some(rebuilt_bar(20)))]);
    assert_eq!(app.flush(), 1);
}

/// A redeclaration (m6-plan 4.3a): a window that drew a diff of its own keeps drawing it
/// until the answer to its new notice; one without a diff takes the new tree at once.
#[test]
fn a_redeclared_slot_s_windows_with_a_diff_keep_it_until_their_answer() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(rebuilt_bar(20)))]);
    app.map(1);
    app.map(2);
    app.run();
    app.flush();
    app.batch(&[patch(1, 1, Some(1), Some(1), vec![opaque_bar()])]);
    app.ui.rebuild_answered(UiSlotId(1), window(1), 1);
    app.ui.rebuild_answered(UiSlotId(1), window(2), 2);
    app.run();
    assert_eq!(bar_opacity(&app, 1), Some(1.0), "its diff");
    assert_eq!(bar_opacity(&app, 2), None);

    let mut faded = rebuilt_bar(20);
    faded.root.children[0].style = Some(UiStyle {
        opacity: Some(0.25),
        ..faded.root.children[0].style.clone().unwrap_or_default()
    });
    app.batch(&[declare(1, 2, Some(faded))]);
    app.run();
    assert_eq!(bar_opacity(&app, 1), Some(1.0), "its previous tree, held");
    assert_eq!(
        bar_opacity(&app, 2),
        Some(0.25),
        "no diff: the new tree at once"
    );
    let pressed_on = app.ui.shown(window(1)).and_then(|s| match s {
        Shown::Decorated { declared, .. } => *declared,
        _ => None,
    });
    assert_eq!(
        pressed_on.map(|d| d.revision),
        Some(1),
        "of its declaration"
    );
    assert_eq!(app.flush(), 2, "both told again");
    let id = app
        .host
        .told
        .iter()
        .rposition(|(_, w, _)| *w == window(1))
        .expect("told") as u32
        + 1;
    app.ui.rebuild_answered(UiSlotId(1), window(1), id);
    app.run();
    assert_eq!(bar_opacity(&app, 1), Some(0.25), "the answer came");
}

#[test]
fn a_held_previous_tree_goes_after_a_second() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(rebuilt_bar(20)))]);
    app.map(1);
    app.run();
    app.flush();
    app.batch(&[patch(1, 1, Some(1), Some(1), vec![opaque_bar()])]);
    app.ui.rebuild_answered(UiSlotId(1), window(1), 1);
    app.run();
    app.batch(&[declare(1, 2, Some(rebuilt_bar(20)))]);
    app.run();
    assert_eq!(bar_opacity(&app, 1), Some(1.0));
    app.clock.advance(Duration::from_millis(999));
    app.run();
    assert_eq!(bar_opacity(&app, 1), Some(1.0));
    app.clock.advance(Duration::from_millis(1));
    app.run();
    assert_eq!(bar_opacity(&app, 1), None, "a second without an answer");
}

/// The titles that count for the texts window `n`'s decoration draws.
fn goes_by(app: &App, n: u32) -> Vec<&str> {
    let revision = app.ui.revision(window(n)).expect("decorated");
    revision.names().iter().map(|names| &*names.title).collect()
}

/// ADR-045: a tree the policy made for the window may hold the title it had then.
#[test]
fn a_diff_goes_by_the_titles_from_its_notice_to_its_answer() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(rebuilt_bar(20)))]);
    app.map(1);
    app.run();
    app.flush();
    app.batch(&[patch(1, 1, Some(1), Some(1), vec![opaque_bar()])]);
    app.ui.rebuild_answered(UiSlotId(1), window(1), 1);
    app.run();
    assert_eq!(goes_by(&app, 1), ["t"], "made as it is now");

    app.set_title(1, "new title");
    app.run();
    assert_eq!(goes_by(&app, 1), ["t", "new title"], "not rebuilt yet");
    assert_eq!(app.flush(), 1);
    app.run();
    assert_eq!(goes_by(&app, 1), ["t", "new title"], "nor answered");
    app.batch(&[patch(1, 1, Some(1), Some(2), vec![opaque_bar()])]);
    app.ui.rebuild_answered(UiSlotId(1), window(1), 2);
    app.run();
    assert_eq!(goes_by(&app, 1), ["new title"], "the same diff, made now");
}

/// The policy's diffs of a window outlive its mapping, and so do their names.
#[test]
fn a_window_that_maps_again_draws_a_diff_of_the_title_it_was_made_under() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(rebuilt_bar(20)))]);
    app.map(1);
    app.run();
    app.flush();
    app.set_title(1, "bank");
    app.batch(&[patch(1, 1, Some(1), Some(1), vec![opaque_bar()])]);
    app.ui.rebuild_answered(UiSlotId(1), window(1), 1);
    app.run();
    assert_eq!(goes_by(&app, 1), ["t", "bank"]);
    app.ui.unmap(window(1), &app.worker);
    app.map(1);
    app.run();
    assert_eq!(bar_opacity(&app, 1), Some(1.0), "the diff of before");
    assert_eq!(goes_by(&app, 1), ["bank", "t"]);

    assert_eq!(app.flush(), 1);
    app.batch(&[patch(1, 1, Some(1), Some(2), vec![opaque_bar()])]);
    app.ui.rebuild_answered(UiSlotId(1), window(1), 2);
    app.run();
    assert_eq!(goes_by(&app, 1), ["t"], "made as it is now");
}

/// The previous tree a window keeps for its answer is a diff of its own too.
#[test]
fn a_held_previous_tree_goes_by_the_title_it_was_made_under() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(rebuilt_bar(20)))]);
    app.map(1);
    app.run();
    app.flush();
    app.batch(&[patch(1, 1, Some(1), Some(1), vec![opaque_bar()])]);
    app.ui.rebuild_answered(UiSlotId(1), window(1), 1);
    app.run();
    app.batch(&[declare(1, 2, Some(rebuilt_bar(20)))]);
    app.set_title(1, "new title");
    app.run();
    assert_eq!(bar_opacity(&app, 1), Some(1.0), "held");
    assert_eq!(goes_by(&app, 1), ["t", "new title"]);
    app.clock.advance(Duration::from_secs(1));
    app.run();
    assert_eq!(bar_opacity(&app, 1), None, "the tree of every window");
    assert_eq!(goes_by(&app, 1), ["new title"]);
}

/// A tree laid out on the worker draws the title it was asked with until the next is in.
#[test]
fn a_decoration_goes_by_the_title_it_was_laid_out_with() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    app.run();
    app.worker.finish();
    app.run();
    app.set_title(1, "new title");
    app.run();
    assert_eq!(app.worker.requests(), 1, "laid out on the worker");
    assert_eq!(goes_by(&app, 1), ["t"]);
    app.worker.finish();
    app.run();
    assert_eq!(goes_by(&app, 1), ["new title"]);
}

// --- The layout worker (m6-plan 4.12, the CP-M6-1 note (3); C3-5). ---

/// A late result of `job` (one the worker had under way).
fn late(job: &RevisionJob) -> BuiltRevision {
    let job = job.clone();
    BuiltRevision {
        decoration: std::thread::spawn(move || {
            job.build_prepared(&FixedAdvance::default(), &mut KeptSelections::default())
        })
        .join()
        .expect("built off the loop"),
        inexact: Vec::new(),
        estimated: false,
        measured_at: MeasureEpoch::default(),
        missed: None,
        selected_anew: true,
    }
}

/// A large tree is laid out on the worker. A resize while its request is on the worker waits
/// for that request's result (CX1-2: asked again first, the lane would take it as stale), then
/// asks with the newest size; a newer tree asks at once, in place of the request that waits, and
/// the late result of the replaced request is dropped.
#[test]
fn a_large_tree_is_laid_out_on_the_worker_and_a_resize_waits_for_its_request_s_result() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    let ran = app.run();
    assert_eq!(ran.published, [], "it waits for the worker");
    assert!(ran.busy);
    assert_eq!(app.worker.requests(), 1);
    let width = |app: &App| {
        app.ui
            .revision(window(1))
            .map(|r| r.layout().window().width)
    };
    app.ui.resized(
        window(1),
        WindowSize {
            width: 300,
            height: 100,
        },
    );
    let ran = app.run();
    assert!(ran.busy, "the resize waits");
    assert_eq!(
        app.worker.told_of(1),
        [Told::Request(lane_key(1, 1, Lane::Now), 1)],
        "the resize waits for the request on the worker"
    );
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(width(&app), Some(200), "the result it waited for");
    assert_eq!(app.worker.requests(), 1, "then the newest size asked for");
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(width(&app), Some(300), "the newest");

    app.ui.resized(window(1), WindowSize { width: 250, ..SIZE });
    app.run();
    let replaced = {
        let waiting = app.worker.waiting.borrow();
        let (key, request, job) = &waiting[0];
        (*key, *request, late(job))
    };
    app.batch(&[declare(1, 2, Some(wide(301, 20)))]);
    app.run();
    assert_eq!(
        app.worker.requests(),
        1,
        "the newer tree's request replaces it"
    );
    app.worker.done.borrow_mut().push(LayoutDone {
        key: replaced.0,
        revision: replaced.1,
        result: replaced.2,
    });
    assert_eq!(app.run().published, [], "a stale result is dropped");
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    let revision = app.ui.revision(window(1)).expect("decorated");
    assert_eq!(revision.layout().window().width, 250);
    assert_eq!(revision.tree().len(), 4 + 301, "the newer tree");
    assert_eq!(revision.insets().top, 20);
}

#[test]
fn a_result_for_an_unmapped_or_remapped_window_is_dropped() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    app.run();
    let (old_key, old_request, old_built) = {
        let waiting = app.worker.waiting.borrow();
        let (key, request, job) = &waiting[0];
        (*key, *request, late(job))
    };
    app.ui.unmap(window(1), &app.worker);
    assert_eq!(
        app.worker
            .told_of(1)
            .iter()
            .filter(|t| matches!(t, Told::Cancel(_)))
            .count(),
        2,
        "both lanes"
    );
    app.map(1);
    app.run();
    app.worker.done.borrow_mut().push(LayoutDone {
        key: old_key,
        revision: old_request,
        result: old_built,
    });
    assert_eq!(app.run().published, [], "of the earlier mapping");
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
}

/// m7-plan C16-5 (released trees dropped on the worker): the results that wait to be installed
/// when their window ends (an unmap, a new mapping over the old one) are handed to the worker to
/// be dropped there, as every other result the loop does not install, not dropped in the loop.
#[test]
fn results_waiting_at_a_window_s_end_are_dropped_on_the_worker() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    for n in 1..=3 {
        app.map(n);
    }
    app.run();
    app.worker.finish();
    let ran = app.run_ticking(Duration::from_millis(1));
    assert_eq!(ran.published.len(), 1, "one install this loop");
    let waiting: Vec<u32> = (1..=3).filter(|n| app.top(*n).is_none()).collect();
    assert_eq!(waiting.len(), 2, "two results wait");
    let before = app.worker.discarded.get();

    app.ui.unmap(window(waiting[0]), &app.worker);
    assert_eq!(
        app.worker.discarded.get(),
        before + 1,
        "the unmapped window's result goes to the worker"
    );
    app.map(waiting[1]);
    app.run();
    assert_eq!(
        app.worker.discarded.get(),
        before + 2,
        "the earlier mapping's result goes to the worker"
    );
}

/// A pending revision a configure waits on waits for both its layout and the commit, in
/// either order.
#[test]
fn a_configure_s_revision_waits_for_its_layout_and_its_commit() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    app.run();
    app.worker.finish();
    app.run();
    app.configure(1, MAXIMIZED, 5);
    app.run();
    app.ui.committed(window(1), 5);
    assert_eq!(app.run().published, [], "committed, not laid out");
    assert_eq!(app.worker.requests(), 1, "no second layout for the commit");
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(app.top(1), Some(0));

    app.configure(1, WindowStates::default(), 6);
    app.run();
    app.worker.finish();
    assert_eq!(app.run().published, [], "laid out, not committed");
    app.ui.committed(window(1), 6);
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(app.top(1), Some(20));
}

/// A declaration that changes the insets between a configure's commit and the loop that
/// publishes it: the commit publishes the revision it waited with, and the new insets ask
/// for a configure of their own (never shown on a size asked with other insets).
#[test]
fn a_declaration_after_a_commit_asks_for_its_own_configure() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.run();
    app.configure(1, MAXIMIZED, 5);
    app.run();
    app.ui.committed(window(1), 5);
    app.run();
    app.configure(1, WindowStates::default(), 6);
    app.run();
    app.ui.committed(window(1), 6);
    app.batch(&[declare(1, 2, Some(bar(30)))]);
    let ran = app.run();
    assert_eq!(ran.published, [window(1)], "the restore it waited with");
    assert_eq!(app.top(1), Some(20));
    assert_eq!(ran.configures, [window(1)], "30 asks for its own configure");
    let now = app.now();
    app.ui.configured(window(1), 7, now);
    app.ui.committed(window(1), 7);
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(app.top(1), Some(30));
}

/// The same with the configure's layout still on the worker when the declaration comes.
#[test]
fn a_declaration_after_a_commit_before_its_layout_asks_for_its_own_configure() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    app.run();
    app.worker.finish();
    app.run();
    app.configure(1, MAXIMIZED, 5);
    app.run();
    app.worker.finish();
    app.ui.committed(window(1), 5);
    app.run();
    assert_eq!(app.top(1), Some(0));
    app.configure(1, WindowStates::default(), 6);
    app.run();
    app.ui.committed(window(1), 6);
    app.batch(&[declare(1, 2, Some(wide(300, 30)))]);
    assert_eq!(
        app.run().configures,
        [window(1)],
        "30 asks for its own configure"
    );
    app.worker.finish();
    assert_eq!(app.run().published, [], "it waits for that configure");
    assert_eq!(app.top(1), Some(0));
    let now = app.now();
    app.ui.configured(window(1), 7, now);
    app.ui.committed(window(1), 7);
    assert_eq!(app.run().published, [window(1)], "laid out and committed");
    assert_eq!(app.top(1), Some(30));
}

// --- Large trees never laid out in the loop, and a safe revision by the deadline (m7-plan
// C16-1, CX1-9). ---

/// A full worker's queue: the window is laid out again next loop and asks with its newest
/// request (one request a window), never laid out in the loop; meanwhile it stands the
/// emergency frame in from `wm::txn::TIMEOUT` on, and its tree comes later.
#[test]
fn a_full_worker_is_asked_again_next_loop_and_the_tree_is_never_laid_out_in_the_loop() {
    let mut app = App::new();
    app.worker.full = true;
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    let ran = app.run();
    assert_eq!(ran.published, [], "not laid out in the loop");
    assert!(ran.busy, "it asks again");
    assert!(matches!(app.ui.shown(window(1)), Some(Shown::Bare)));
    for width in [250, 300] {
        app.ui.resized(window(1), WindowSize { width, height: 100 });
        assert_eq!(app.run().published, []);
    }
    app.clock.advance(crate::wm::txn::TIMEOUT);
    let ran = app.run();
    assert_eq!(
        ran.published,
        [window(1)],
        "a safe revision by the deadline"
    );
    assert!(matches!(app.ui.shown(window(1)), Some(Shown::Emergency)));
    assert_eq!(
        ran.configures,
        [],
        "a stand-in asks for no configure of its own"
    );

    app.worker.full = false;
    let ran = app.run();
    assert!(ran.busy);
    assert_eq!(app.worker.requests(), 1, "its newest request alone");
    app.worker.finish();
    let ran = app.run();
    assert_eq!(ran.published, [window(1)], "the tree comes later");
    let revision = app.ui.revision(window(1)).expect("decorated");
    assert_eq!(revision.layout().window().width, 300, "the newest size");
    assert!(!app.run().busy);
}

/// With no worker running, a tree too large for the loop draws the emergency frame at once,
/// its insets asking for their configure (as past the budget); a tree the loop lays out is
/// drawn as ever.
#[test]
fn with_no_worker_running_a_large_tree_draws_the_emergency_frame_with_its_insets() {
    let mut app = App::new();
    app.worker.stopped = true;
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    let ran = app.run();
    assert_eq!(ran.published, [window(1)]);
    assert!(matches!(app.ui.shown(window(1)), Some(Shown::Emergency)));
    assert_eq!(
        ran.configures,
        [window(1)],
        "the frame's insets ask for theirs"
    );
    assert_eq!(app.worker.requests(), 0);
    let now = app.now();
    app.ui.configured(window(1), 7, now);
    app.ui.committed(window(1), 7);
    app.run();
    assert_eq!(
        app.ui.insets(window(1)),
        crate::app::ui::entity::EMERGENCY_INSETS
    );
    assert!(!app.run().busy, "nothing waits for a worker");
    drop(app);

    let mut app = App::new();
    app.worker.stopped = true;
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    assert_eq!(app.run().published, [window(1)]);
    assert_eq!(app.top(1), Some(20), "laid out in the loop");
}

/// 64 large windows map at once, as the app maps them (their first size asked without
/// insets: each asks for its tree's configure): none is laid out in the loop, each shows a
/// safe revision (the emergency frame: it showed nothing) within `wm::txn::TIMEOUT`, and the
/// trees come later, a loop installing as many as its share of the UI clock lets it (the
/// configured lane's first). One worker lays out 8 such windows in 39–124 ms (P0-5): their
/// trees are not asked for within the deadline.
#[test]
fn sixty_four_large_windows_show_a_safe_revision_within_the_timeout_and_their_trees_later() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    let windows: Vec<u32> = (1..=64).collect();
    for &n in &windows {
        app.windows.push(n);
        app.ui.map(
            window(n),
            &Mapped {
                app_id: "foot",
                title: "t",
                dialog: false,
                xwayland: false,
                decorated: true,
                size: SIZE,
                states: WindowStates::default(),
                insets: Insets::default(),
            },
        );
        app.ui.policy_sees(window(n));
    }
    let ran = app.run();
    assert_eq!(ran.configures.len(), 64, "each asks for its tree's insets");
    assert_eq!(ran.published, [], "none laid out in the loop");
    for &n in &windows {
        let now = app.now();
        app.ui.configured(window(n), n, now);
        app.ui.committed(window(n), n);
    }
    app.clock.advance(Duration::from_millis(50));
    assert_eq!(app.run().published, [], "the trees may still come");
    app.clock
        .advance(crate::wm::txn::TIMEOUT - Duration::from_millis(50));
    let ran = app.run();
    assert_eq!(
        ran.published.len(),
        64,
        "a safe revision each, by the deadline"
    );
    for &n in &windows {
        assert!(
            matches!(app.ui.shown(window(n)), Some(Shown::Emergency)),
            "window {n}"
        );
    }
    assert!(ran.busy, "the trees are still to come");

    app.worker.finish();
    let tick = Duration::from_micros(100);
    let mut loops = 0;
    loop {
        let ran = app.run_ticking(tick);
        loops += 1;
        assert!(
            ran.published.len() <= 3,
            "at most 300 µs of installs a loop"
        );
        if !ran.busy {
            break;
        }
        assert!(loops < 64, "the trees come");
    }
    assert!(loops >= 64 / 3, "{loops} loops");
    for &n in &windows {
        assert_eq!(app.top(n), Some(20), "window {n}: its tree");
    }
}

/// The pointer hovers a decoration whose configure's tree comes after the deadline: the
/// revision it shows stays (its selection and the hover kept: a safe revision of the
/// configure's insets), and the configure's tree comes with the hover.
#[test]
fn hover_held_across_a_configure_whose_tree_comes_late() {
    let mut app = App::new();
    let mut hovered = wide(300, 20);
    hovered.root.children[0].hover = Some(UiStyle {
        opacity: Some(0.5),
        ..UiStyle::default()
    });
    app.batch(&[declare(1, 1, Some(hovered))]);
    app.map(1);
    app.run();
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    assert!(
        app.ui
            .pointer_motion(window(1), Some(UiPoint::new(10.0, 10.0).into()))
    );
    app.run();
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)], "hovered");
    let hovered_revision = app.id(1);

    app.configure(1, MAXIMIZED, 5);
    app.run();
    app.ui.committed(window(1), 5);
    app.clock.advance(crate::wm::txn::TIMEOUT);
    let ran = app.run();
    assert_eq!(ran.published, [], "the hovered revision stays");
    assert_eq!(app.id(1), hovered_revision);
    let hover = |app: &App| {
        app.ui
            .pointer_state(window(1))
            .is_some_and(|s| !s.hovered.is_empty())
    };
    assert!(hover(&app), "the hover kept");
    assert!(
        app.ui
            .atoms_now(window(1))
            .is_some_and(|a| a.contains(koke_ui::StateAtom::Hovered))
    );
    app.worker.finish();
    let ran = app.run();
    assert_eq!(ran.published, [window(1)], "the configure's tree, later");
    assert_ne!(app.id(1), hovered_revision);
    assert!(hover(&app), "with the hover");
    assert_eq!(ran.settled.len(), 1, "the configure settled");
}

/// A stand-in whose time came while the configure it waits on is still out does not wake
/// the loop at once: it cannot show before that configure ends (its commit wakes the loop;
/// its timeout is the next deadline), and a deadline already past would spin the loop.
#[test]
fn a_stand_in_that_waits_for_its_configure_does_not_keep_a_past_deadline() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.windows.push(1);
    app.ui.map(
        window(1),
        &Mapped {
            app_id: "foot",
            title: "t",
            dialog: false,
            xwayland: false,
            decorated: true,
            size: SIZE,
            states: WindowStates::default(),
            insets: Insets::default(),
        },
    );
    app.ui.policy_sees(window(1));
    assert_eq!(app.run().configures, [window(1)]);
    let now = app.now();
    app.ui.configured(window(1), 1, now);
    app.clock.advance(Duration::from_millis(50));
    // A newer configure of the window's own states, before the first is committed.
    app.configure(1, MAXIMIZED, 2);
    app.run();
    app.clock.advance(Duration::from_millis(60));
    app.run();
    assert!(
        matches!(app.ui.shown(window(1)), Some(Shown::Bare)),
        "its configure is still out"
    );
    let now = app.now();
    assert!(
        app.ui.deadline().is_some_and(|d| d > now),
        "{:?} at {now:?}",
        app.ui.deadline()
    );
    app.ui.committed(window(1), 2);
    let ran = app.run();
    assert_eq!(ran.published, [window(1)], "it stands in once committed");
    assert!(matches!(app.ui.shown(window(1)), Some(Shown::Emergency)));
}

/// With no worker running, once the emergency frame's configure is committed the window is
/// sized within the frame's insets: the commit's relayout (the tree still too large for the
/// loop) asks for no configure again, commit after commit.
#[test]
fn with_no_worker_running_the_emergency_frame_s_configure_is_asked_once() {
    let mut app = App::new();
    app.worker.stopped = true;
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    assert_eq!(app.run().configures, [window(1)]);
    for serial in 7..10 {
        let now = app.now();
        app.ui.configured(window(1), serial, now);
        app.ui.committed(window(1), serial);
        let ran = app.run();
        assert_eq!(ran.configures, [], "commit {serial}: asked once");
        assert!(matches!(app.ui.shown(window(1)), Some(Shown::Emergency)));
        assert!(!ran.busy);
        app.set_title(1, &format!("t{serial}"));
        assert_eq!(
            app.run().configures,
            [],
            "a change of the window's: asked once"
        );
    }
}

/// The same past the budget (CP-M6-3 G2-03): the frame's configure committed, the commit's
/// relayout (the tree still refused) asks for no configure again.
#[test]
fn past_the_budget_the_emergency_frame_s_configure_is_asked_once() {
    let mut app = App::with(UiWindows::new(
        Places::default(),
        UiBudget::with_most(Holding {
            nodes: 8,
            regions: 8,
        }),
    ));
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.map(2);
    app.map(3);
    assert_eq!(app.run().configures, [window(3)]);
    for serial in 7..10 {
        let now = app.now();
        app.ui.configured(window(3), serial, now);
        app.ui.committed(window(3), serial);
        assert_eq!(app.run().configures, [], "commit {serial}: asked once");
        assert!(matches!(app.ui.shown(window(3)), Some(Shown::Emergency)));
    }
}

// --- The safety net for deep trees (worker TL; the user's answer J-4253). ---

/// [`bar`] with `chains` chains of `per` nested boxes between the bar and the client area.
fn nested_bar(chains: u32, per: u32, top: u32) -> UiDecoration {
    let mut d = bar(top);
    let client = d.root.children.pop().expect("the client area");
    for c in 0..chains {
        let mut chain = node(1000 + c * 100, UiContent::Box);
        for i in 1..per {
            chain = UiNode {
                children: vec![chain],
                ..node(1000 + c * 100 + i, UiContent::Box)
            };
        }
        d.root.children.push(chain);
    }
    d.root.children.push(client);
    d
}

#[test]
fn a_deep_tree_of_few_nodes_is_laid_out_on_the_worker() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(nested_bar(3, 62, 20)))]);
    app.map(1);
    let ran = app.run();
    assert_eq!(ran.published, [], "it waits for the worker");
    assert_eq!(app.worker.requests(), 1);
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    drop(app);
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(nested_bar(3, 4, 20)))]);
    app.map(1);
    assert_eq!(
        app.run().published,
        [window(1)],
        "a shallow one in the loop"
    );
}

// --- Budgets (m6-plan 4.11). ---

#[test]
fn a_loop_lays_out_at_most_64_windows() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    for n in 0..70 {
        app.map(n);
    }
    let ran = app.run();
    assert_eq!(ran.published.len(), MAX_LOOP_LAYOUTS);
    assert!(ran.busy);
    let ran = app.run();
    assert_eq!(ran.published.len(), 70 - MAX_LOOP_LAYOUTS);
    assert!(!ran.busy);
}

#[test]
fn past_the_budget_a_new_window_draws_the_emergency_frame_and_an_old_keeps_its_tree() {
    let mut app = App::with(UiWindows::new(
        Places::default(),
        UiBudget::with_most(Holding {
            nodes: 8,
            regions: 8,
        }),
    ));
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.map(2);
    app.map(3);
    app.run();
    assert!(matches!(
        app.ui.shown(window(1)),
        Some(Shown::Decorated { .. })
    ));
    assert!(matches!(
        app.ui.shown(window(2)),
        Some(Shown::Decorated { .. })
    ));
    assert!(matches!(app.ui.shown(window(3)), Some(Shown::Emergency)));
    assert_eq!(app.ui.counts().refused, 1);
    let before = app.id(1);
    let grow = UiOp::Insert(UiInsert {
        parent: UiNodeId(2),
        index: 9,
        node: node(10, UiContent::Box),
    });
    app.batch(&[patch(1, 1, Some(1), None, vec![grow])]);
    app.run();
    assert_eq!(app.id(1), before, "it keeps what it shows");
    assert_eq!(
        app.ui.counts().held,
        Holding {
            nodes: 8,
            regions: 8
        }
    );
}

// --- The pointer (m6-plan 3.32, 3.34; E2-2). ---

/// A bar of 28 whose right end is a custom button (node 5, 20 wide) over a window of
/// 200 × 100: the button is (180, 0)–(200, 28).
fn custom_bar() -> UiDecoration {
    let mut d = bar(28);
    let title = &mut d.root.children[0].children[0];
    title.style = Some(UiStyle {
        grow: Some(1.0),
        ..UiStyle::default()
    });
    d.root.children[0].children.push(UiNode {
        role: Some(UiRole::Custom),
        style: Some(UiStyle {
            width: Some(koke_policy::contract::ui::UiLength::Px(20.0)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(5))
    });
    d.root.children[0].children[0].content = UiContent::Text(UiText::WindowTitle);
    d
}

#[test]
fn a_custom_click_through_a_redeclaration_carries_its_press_s_revision() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(custom_bar()))]);
    app.map(1);
    app.run();
    let button = UiPoint::new(190.0, 14.0);
    assert_eq!(
        app.ui
            .pointer_button(window(1), Some(button.into()), 0x111, true),
        None
    );
    assert_eq!(
        app.run().published,
        [window(1)],
        "pressed: the pressed styles and atom"
    );
    app.batch(&[declare(1, 2, Some(custom_bar()))]);
    app.run();
    assert_eq!(
        app.ui
            .pointer_button(window(1), Some(button.into()), 0x111, false),
        Some(PointerAction::Click(Clicked::Custom(CustomClick {
            declared: Declared {
                slot: UiSlotId(1),
                revision: 1,
            },
            node: NodeId(5),
            button: 0x111,
        })))
    );
}

#[test]
fn the_title_bar_starts_a_move_and_hover_publishes_no_configure() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(custom_bar()))]);
    app.map(1);
    app.run();
    assert!(
        app.ui
            .pointer_motion(window(1), Some(UiPoint::new(50.0, 14.0).into()))
    );
    let ran = app.run();
    assert_eq!(ran.configures, []);
    assert_eq!(ran.published, [window(1)]);
    assert_eq!(
        app.ui.pointer_button(
            window(1),
            Some(UiPoint::new(50.0, 14.0).into()),
            0x110,
            true
        ),
        Some(PointerAction::Drag(crate::app::ui::pointer::Drag::Move))
    );
    assert!(
        !app.ui
            .pointer_motion(window(1), Some(UiPoint::new(51.0, 14.0).into()))
    );
}

// --- The wiring's (m6-plan U5, wave 3b): new measures, the fading nodes' budget. ---

/// A window whose texts were measured anew (the shapes its estimate asked for came) is
/// laid out again: a new revision, though nothing else changed.
#[test]
fn remeasure_lays_the_window_out_again() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.run();
    let before = app.id(1);
    assert_eq!(app.run(), Ran::default(), "nothing changed");
    app.ui.remeasure(window(1));
    let ran = app.run();
    assert_eq!(ran.published, [window(1)]);
    assert_ne!(app.id(1), before, "a new revision");
}

/// The nodes fading out of a window's earlier revision count in the whole budget until
/// they go (m6-plan 4.11, the live revisions' row).
#[test]
fn fading_nodes_count_in_the_budget() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.run();
    let held = app.ui.counts().held;
    let fades = |nodes, regions| Holding { nodes, regions };
    app.ui.set_fading(window(1), fades(3, 2));
    assert_eq!(app.ui.counts().held, held.plus(fades(3, 2)));
    app.ui.set_fading(window(1), Holding::default());
    assert_eq!(app.ui.counts().held, held);
    app.ui.set_fading(window(1), fades(2, 2));
    app.ui.unmap(window(1), &app.worker);
    assert_eq!(
        app.ui.counts().held,
        Holding::default(),
        "the unmap lets go"
    );
}

/// CP-M6-3 G2-04 (J-4538; wave 4a audit): the room a window's fades have is what they hold
/// and the budget's room, of nodes and of hit regions (CP-M6-4 H5-P1: a fade holds the
/// revision it left whole); set to it, they are taken (the budget is full), and past it
/// refused.
#[test]
fn the_fading_room_is_what_the_fade_holds_and_the_budget_s_room() {
    let most = Holding {
        nodes: 16,
        regions: 16,
    };
    let mut app = App::with(UiWindows::new(Places::default(), UiBudget::with_most(most)));
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.run();
    let held = app.ui.counts().held;
    assert!(
        held.nodes + 2 < most.nodes && held.regions + 2 < most.regions,
        "{held:?}"
    );
    let two = Holding {
        nodes: 2,
        regions: 2,
    };
    app.ui.set_fading(window(1), two);
    let room = app.ui.fading_room(window(1));
    assert_eq!(
        room,
        Holding {
            nodes: most.nodes - held.nodes,
            regions: most.regions - held.regions,
        }
    );
    app.ui.set_fading(window(1), room);
    assert_eq!(app.ui.counts().held, most, "taken: the budget is full");
    assert_eq!(app.ui.counts().refused, 0);
    assert_eq!(app.ui.fading_room(window(1)), room);
    app.ui.set_fading(
        window(1),
        Holding {
            nodes: room.nodes + 1,
            ..room
        },
    );
    assert_eq!(app.ui.counts().refused, 1, "past it");
    assert_eq!(app.ui.counts().held, most);
}

/// CP-M6-3 G2-03: a window the budget turns to the emergency frame asks for a configure of
/// the emergency frame's insets (its size is asked within them, not its tree's), and once
/// the budget has room again a change lays its tree out anew (what it saw was the frame,
/// not the refused tree).
#[test]
fn past_the_budget_the_emergency_frame_s_insets_are_configured_and_the_tree_comes_back() {
    use crate::app::ui::entity::EMERGENCY_INSETS;
    let mut app = App::with(UiWindows::new(
        Places::default(),
        UiBudget::with_most(Holding {
            nodes: 8,
            regions: 8,
        }),
    ));
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.map(2);
    app.map(3);
    let ran = app.run();
    assert!(matches!(app.ui.shown(window(3)), Some(Shown::Emergency)));
    assert_eq!(
        ran.configures,
        [window(3)],
        "the emergency frame's insets ask for a configure"
    );
    let now = app.now();
    app.ui.configured(window(3), 7, now);
    app.ui.committed(window(3), 7);
    app.run();
    assert!(matches!(app.ui.shown(window(3)), Some(Shown::Emergency)));
    assert_eq!(app.ui.insets(window(3)), EMERGENCY_INSETS, "shown");
    assert_eq!(
        app.ui.windows[&window(3)].entity.sized(),
        EMERGENCY_INSETS,
        "the size was asked within them"
    );
    assert_eq!(app.run().configures, [], "asked once");

    app.ui.unmap(window(1), &app.worker);
    app.set_title(3, "room again");
    let ran = app.run();
    assert_eq!(
        ran.configures,
        [window(3)],
        "the tree's insets ask for theirs"
    );
    app.ui.configured(window(3), 8, now);
    app.ui.committed(window(3), 8);
    app.run();
    assert!(
        matches!(app.ui.shown(window(3)), Some(Shown::Decorated { .. })),
        "its tree is chosen again"
    );
    assert_eq!(app.top(3), Some(20));
}

// --- What the changes cost, as S11 reads it (`super::tally`; m6-s11 2.1). ---

/// A declaration that changes two windows' insets closes its tally once both configures'
/// revisions are shown, not before: 3 windows, 2 of them of other insets, 2 configures, 2
/// revisions settled. It closes once.
#[test]
fn a_declaration_s_tally_closes_once_its_configures_settled() {
    use crate::app::ui::tally::DeclarationSettled;
    let mut app = App::new();
    app.batch(&[
        declare(1, 1, Some(bar_for(20, "org.a"))),
        declare(2, 1, Some(bar(30))),
    ]);
    app.map_as(1, "org.a", true);
    app.map_as(2, "org.b", true);
    app.map_as(3, "org.c", true);
    app.run();
    app.batch(&[declare(2, 2, Some(bar(40)))]);
    let ran = app.run();
    assert_eq!(ran.configures, [window(2), window(3)]);
    assert_eq!(ran.declared, None, "their configures wait");
    let now = app.now();
    app.ui.configured(window(2), 10, now);
    app.ui.configured(window(3), 11, now);
    app.ui.committed(window(2), 10);
    assert_eq!(app.run().declared, None, "window 3's configure waits");
    app.ui.committed(window(3), 11);
    let ran = app.run();
    assert_eq!(
        ran.declared,
        Some(DeclarationSettled {
            declarations: 1,
            windows: 3,
            insets_changed: 2,
            configures: 2,
            settled: 2,
            timed_out: 0,
        })
    );
    assert_eq!(app.run().declared, None, "closed once");

    // A declaration that keeps the insets closes at once, with nothing configured.
    app.batch(&[patch(1, 1, None, None, vec![opaque_bar()])]);
    let ran = app.run();
    assert_eq!(
        ran.declared,
        Some(DeclarationSettled {
            declarations: 1,
            windows: 3,
            ..DeclarationSettled::default()
        })
    );
}

/// J-5088 (2): a window configured for the declaration's new insets that unmaps before its
/// commit leaves the tally with its configure: 2 windows (of 3 at the declaration) counted,
/// 1 of other insets, 1 configure, 1 revision, as S11's s11-decor reads them equal.
#[test]
fn a_window_that_unmaps_while_a_declaration_is_open_leaves_its_tally() {
    use crate::app::ui::tally::DeclarationSettled;
    let mut app = App::new();
    app.batch(&[
        declare(1, 1, Some(bar_for(20, "org.a"))),
        declare(2, 1, Some(bar(30))),
    ]);
    app.map_as(1, "org.a", true);
    app.map_as(2, "org.b", true);
    app.map_as(3, "org.c", true);
    app.run();
    app.batch(&[declare(2, 2, Some(bar(40)))]);
    assert_eq!(app.run().configures, [window(2), window(3)]);
    let now = app.now();
    app.ui.configured(window(2), 10, now);
    app.ui.configured(window(3), 11, now);
    app.ui.unmap(window(3), &app.worker);
    app.ui.committed(window(2), 10);
    assert_eq!(
        app.run().declared,
        Some(DeclarationSettled {
            declarations: 1,
            windows: 2,
            insets_changed: 1,
            configures: 1,
            settled: 1,
            timed_out: 0,
        })
    );
}

/// A configure that is not committed settles its revision at its timeout: counted so.
#[test]
fn a_declaration_s_tally_counts_a_configure_that_timed_out() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.run();
    app.batch(&[declare(1, 2, Some(bar(30)))]);
    assert_eq!(app.run().configures, [window(1)]);
    let now = app.now();
    app.ui.configured(window(1), 10, now);
    app.clock.advance(crate::wm::txn::TIMEOUT);
    let declared = app.run().declared.expect("closed at the timeout");
    assert_eq!(
        (
            declared.insets_changed,
            declared.configures,
            declared.settled
        ),
        (1, 1, 1)
    );
    assert_eq!(declared.timed_out, 1);
}

/// A maximize's revision settles with the one configure of its states; a maximize undone
/// before its commit settles with both configures of its states, and no other.
#[test]
fn a_state_configure_settles_with_its_count() {
    use crate::app::ui::tally::ConfigureSettled;
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.run();
    app.configure(1, MAXIMIZED, 5);
    assert_eq!(app.run().settled, [], "not committed");
    app.ui.committed(window(1), 5);
    assert_eq!(
        app.run().settled,
        [ConfigureSettled {
            window: window(1),
            states: 1,
            configures: 1,
            timed_out: false,
        }]
    );
    app.configure(1, WindowStates::default(), 6);
    app.run();
    app.configure(1, MAXIMIZED, 7);
    app.ui.committed(window(1), 7);
    let ran = app.run();
    assert_eq!(
        ran.settled,
        [ConfigureSettled {
            window: window(1),
            states: 2,
            configures: 2,
            timed_out: false,
        }]
    );
    assert_eq!(ran.configures, [], "no configure of the decoration's own");
}

/// An atom's change switches the shown tree's combination (focused: 2 of the space
/// maximized, focused), told as a switch; another tree is no switch.
#[test]
fn an_atom_s_change_is_a_switch_of_the_combination() {
    use crate::app::ui::tally::Switched;
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(focus_bar(20)))]);
    app.map(1);
    assert_eq!(app.run().switched, [], "its first revision");
    app.ui.focus(window(1), true);
    assert_eq!(
        app.run().switched,
        [Switched {
            window: window(1),
            from: 0,
            to: 2,
        }]
    );
    assert_eq!(app.flush(), 0, "no notice");
    app.batch(&[declare(1, 2, Some(focus_bar(20)))]);
    let ran = app.run();
    assert_eq!(ran.published, [window(1)]);
    assert_eq!(ran.switched, [], "another tree");
}

// --- The selections a relayout keeps (m6-plan C-16; J-4922's (1)). ---

/// [`focus_bar`] whose bar holds a box of 40 px (no hover layer) and the title (a hover
/// layer), which grows.
fn live_bar() -> UiDecoration {
    let mut d = focus_bar(20);
    let bar = &mut d.root.children[0];
    bar.children[0].style = Some(UiStyle {
        grow: Some(1.0),
        ..UiStyle::default()
    });
    bar.children[0].hover = Some(UiStyle {
        opacity: Some(0.5),
        ..UiStyle::default()
    });
    bar.children.insert(
        0,
        UiNode {
            style: Some(UiStyle {
                width: Some(koke_policy::contract::ui::UiLength::Px(40.0)),
                ..UiStyle::default()
            }),
            ..node(5, UiContent::Box)
        },
    );
    d
}

/// The shown revision of window `n` is of `combination`, and its selection is the one its
/// tree selects in it with the pointer where it is now (a kept selection is never stale).
fn assert_selected_anew(app: &App, n: u32, combination: u8) {
    let revision = app.ui.revision(window(n)).expect("decorated");
    let pointer = app.ui.pointer_state(window(n)).expect("mapped");
    assert_eq!(revision.combination(), combination);
    assert_eq!(
        revision.selection(),
        &koke_ui::Selection::new(revision.tree(), koke_ui::Combination(combination), &pointer),
        "a stale selection"
    );
}

fn made(app: &App, n: u32) -> usize {
    app.ui.selections_made(window(n)).expect("mapped")
}

fn title_opacity(app: &App, n: u32) -> f32 {
    let revision = app.ui.revision(window(n)).expect("decorated");
    revision
        .selection()
        .get(NodeId(3))
        .expect("the title")
        .style
        .opacity
}

#[test]
fn a_relayout_keeps_its_selection_only_while_tree_combination_and_pointer_are_the_same() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(live_bar()))]);
    app.map(1);
    app.run();
    assert_selected_anew(&app, 1, 0);
    let first = made(&app, 1);

    app.ui.resized(window(1), WindowSize { width: 300, ..SIZE });
    assert_eq!(app.run().published, [window(1)], "a resize");
    assert_selected_anew(&app, 1, 0);
    app.ui.remeasure(window(1));
    assert_eq!(app.run().published, [window(1)], "a scale's new measures");
    assert_selected_anew(&app, 1, 0);
    assert_eq!(made(&app, 1), first, "kept");

    assert!(
        app.ui
            .pointer_motion(window(1), Some(UiPoint::new(10.0, 10.0).into()))
    );
    app.run();
    assert_selected_anew(&app, 1, 0);
    assert_eq!(
        made(&app, 1),
        first,
        "the box the pointer is on has no hover layer"
    );
    assert_eq!(title_opacity(&app, 1), 1.0);
    assert!(
        app.ui
            .pointer_motion(window(1), Some(UiPoint::new(100.0, 10.0).into()))
    );
    app.run();
    assert_selected_anew(&app, 1, 0);
    assert_eq!(title_opacity(&app, 1), 0.5, "the title hovered");
    assert_eq!(made(&app, 1), first + 1);
    app.ui.pointer_motion(window(1), None);
    app.run();
    assert_selected_anew(&app, 1, 0);
    assert_eq!(title_opacity(&app, 1), 1.0, "the pointer left");

    app.ui.focus(window(1), true);
    app.run();
    assert_selected_anew(&app, 1, 2);
    assert!(bar_painted(&app, 1), "focused, the bar's case");

    app.configure(1, MAXIMIZED, 7);
    app.run();
    app.ui.committed(window(1), 7);
    app.run();
    assert_selected_anew(&app, 1, 3);
    assert_eq!(app.top(1), Some(0), "maximized");
    app.configure(1, WindowStates::default(), 8);
    app.run();
    app.ui.committed(window(1), 8);
    app.run();
    assert_selected_anew(&app, 1, 2);

    let before = made(&app, 1);
    app.batch(&[patch(1, 1, None, None, vec![opaque_bar()])]);
    app.run();
    assert_selected_anew(&app, 1, 2);
    assert_eq!(bar_opacity(&app, 1), Some(1.0), "the patched tree");
    assert_eq!(made(&app, 1), before + 1);
    app.batch(&[declare(1, 2, Some(live_bar()))]);
    app.run();
    assert_selected_anew(&app, 1, 2);
    assert_eq!(bar_opacity(&app, 1), None, "the slot's next revision");
}

#[test]
fn kokewm_s_own_tree_anew_is_selected_anew() {
    use std::sync::Arc;
    let tree = || Arc::new(crate::app::ui::convert::tree(&live_bar()).expect("valid"));
    let mut app = App::new();
    let first = tree();
    app.ui.set_own(Some(Arc::clone(&first)));
    app.map(1);
    assert_eq!(
        app.run().configures,
        [window(1)],
        "the emergency frame's insets before"
    );
    let now = app.now();
    app.ui.configured(window(1), 3, now);
    app.ui.committed(window(1), 3);
    app.run();
    assert_selected_anew(&app, 1, 0);
    assert!(
        app.ui
            .revision(window(1))
            .expect("own")
            .selection()
            .is_of_tree(&first)
    );
    let next = tree();
    assert_eq!(
        *next, *first,
        "an equal tree, as a new theme's default stage may be"
    );
    app.ui.set_own(Some(Arc::clone(&next)));
    app.run();
    assert_selected_anew(&app, 1, 0);
    assert!(
        app.ui
            .revision(window(1))
            .expect("own")
            .selection()
            .is_of_tree(&next),
        "of the new tree"
    );
}

/// A window keeps no selection while it draws none of a tree (the budget refused its tree,
/// it went fullscreen): what the budget does not count is not held for it (C-16's kept
/// selections; ADR-031 decision 25).
#[test]
fn a_window_whose_tree_is_refused_or_not_drawn_keeps_no_selection() {
    let mut app = App::with(UiWindows::new(
        Places::default(),
        UiBudget::with_most(Holding {
            nodes: 8,
            regions: 8,
        }),
    ));
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.map(2);
    app.map(3);
    app.run();
    assert!(matches!(app.ui.shown(window(3)), Some(Shown::Emergency)));
    assert_eq!(
        app.ui.selections_kept(window(3)),
        Some(0),
        "the refused tree's selection"
    );
    assert!(
        app.ui.selections_kept(window(1)) > Some(0),
        "a window that draws its tree keeps its selection"
    );

    app.configure(1, FULLSCREEN, 5);
    app.ui.committed(window(1), 5);
    app.run();
    assert!(matches!(app.ui.shown(window(1)), Some(Shown::Bare)));
    assert_eq!(app.ui.selections_kept(window(1)), Some(0), "fullscreen");
    app.configure(1, WindowStates::default(), 6);
    app.ui.committed(window(1), 6);
    app.run();
    assert_selected_anew(&app, 1, 0);
}

/// A decorated window whose next tree the budget refuses on the now lane keeps what it shows
/// and no selection (the refused tree's is not held: ADR-031 decision 25).
#[test]
fn a_decorated_window_whose_next_tree_is_refused_keeps_what_it_shows_and_no_selection() {
    let mut app = App::with(UiWindows::new(
        Places::default(),
        UiBudget::with_most(Holding {
            nodes: 4,
            regions: 8,
        }),
    ));
    app.batch(&[declare(1, 1, Some(bar(20)))]);
    app.map(1);
    app.run();
    let shown = app.id(1).expect("decorated");
    assert!(app.ui.selections_kept(window(1)) > Some(0));

    app.batch(&[declare(1, 2, Some(live_bar()))]);
    let ran = app.run();
    assert_eq!(ran.configures, [], "the same insets: the now lane");
    assert_eq!(app.id(1), Some(shown), "it keeps what it shows");
    assert_eq!(
        app.ui.selections_kept(window(1)),
        Some(0),
        "the refused tree's selection"
    );
}

/// A window that drew kokeWM's own tree and is left with no tree at all (no slot, no tree of
/// kokeWM's own) draws the emergency frame and keeps no selection.
#[test]
fn a_window_left_with_no_tree_draws_the_emergency_frame_and_keeps_no_selection() {
    use std::sync::Arc;
    let mut app = App::new();
    app.ui.set_own(Some(Arc::new(
        crate::app::ui::convert::tree(&live_bar()).expect("valid"),
    )));
    app.map(1);
    app.run();
    let now = app.now();
    app.ui.configured(window(1), 3, now);
    app.ui.committed(window(1), 3);
    app.run();
    assert!(
        app.ui.selections_kept(window(1)) > Some(0),
        "its own tree's"
    );

    app.ui.set_own(None);
    app.run();
    let now = app.now();
    app.ui.configured(window(1), 4, now);
    app.ui.committed(window(1), 4);
    app.run();
    assert!(matches!(app.ui.shown(window(1)), Some(Shown::Emergency)));
    assert_eq!(app.ui.selections_kept(window(1)), Some(0));
}

/// The insets a configure carries come of its tree and combination alone: asking for them
/// selects nothing, and a maximize selects its tree once, on its configured lane (C-16's kept
/// selections cover the configure path).
#[test]
fn a_configure_s_insets_are_worked_out_without_a_selection() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(live_bar()))]);
    app.map(1);
    app.run();
    let before = crate::app::ui::windows::kept::made_on_this_thread();
    assert_eq!(app.ui.insets_for(window(1), MAXIMIZED, true).top, 0);
    assert_eq!(
        crate::app::ui::windows::kept::made_on_this_thread(),
        before,
        "the insets select nothing"
    );

    app.configure(1, MAXIMIZED, 7);
    app.run();
    app.ui.committed(window(1), 7);
    app.run();
    assert_selected_anew(&app, 1, 1);
    assert_eq!(
        crate::app::ui::windows::kept::made_on_this_thread(),
        before + 1,
        "the maximize selects its tree once"
    );
}

/// While a configure to a state that draws no tree (fullscreen) waits, the window still draws
/// its tree on the now lane: a relayout then (the pointer moves) takes the kept selection, and
/// the selection goes once the window draws no tree.
#[test]
fn a_window_waiting_for_a_bare_configure_keeps_the_selection_it_draws() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(live_bar()))]);
    app.map(1);
    app.run();
    app.configure(1, FULLSCREEN, 5);
    app.run();
    let first = made(&app, 1);
    assert!(
        app.ui.selections_kept(window(1)) > Some(0),
        "the now lane draws its tree while the configure waits"
    );
    assert!(
        app.ui
            .pointer_motion(window(1), Some(UiPoint::new(10.0, 10.0).into()))
    );
    app.run();
    assert_selected_anew(&app, 1, 0);
    assert_eq!(made(&app, 1), first, "the kept selection, during the wait");

    app.ui.committed(window(1), 5);
    app.run();
    assert!(matches!(app.ui.shown(window(1)), Some(Shown::Bare)));
    assert_eq!(app.ui.selections_kept(window(1)), Some(0), "fullscreen");
}

// --- The worker's selections and their releases (m7-plan C16-4). ---

/// [`live_bar`] and `n` boxes between the bar and the client area: a tree the worker builds,
/// whose title has a hover style.
fn wide_live(n: u32) -> UiDecoration {
    let mut d = live_bar();
    let client = d.root.children.pop().expect("the client area");
    d.root
        .children
        .extend((0..n).map(|i| node(100 + i, UiContent::Box)));
    d.root.children.push(client);
    d
}

/// Window `n`'s `lane` on the worker in its mapping `generation`.
fn lane_key(n: u32, generation: u64, lane: Lane) -> EntityKey {
    EntityKey {
        window: window(n),
        generation,
        lane,
    }
}

/// The worker keeps a lane's selection between the lane's jobs (a relayout of the same tree,
/// combination and pointer selects nothing anew, in the loop or on the worker), the loop
/// selects nothing of a tree the worker builds, and the window's end forgets the lane.
#[test]
fn the_worker_keeps_a_lane_s_selection_across_relayouts_and_forgets_it_at_the_window_s_end() {
    use crate::app::ui::revision::audit::{On, Work};
    // The selections of the tree, on the worker's thread or the loop's.
    let made = |app: &App| {
        app.audit.did(Work::Selection, On::Worker, On::Worker)
            + app.audit.did(Work::Selection, On::Loop, On::Worker)
    };
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide_live(300)))]);
    app.map(1);
    let before = made(&app);
    app.run();
    assert_eq!(
        made(&app),
        before,
        "the loop selects nothing of a large tree"
    );
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)]);
    let now = lane_key(1, 1, Lane::Now);
    assert_eq!(app.worker.kept_of(&now), 1);
    assert_eq!(
        app.ui.selections_kept(window(1)),
        Some(0),
        "the loop keeps none of a tree the worker builds"
    );
    let first = made(&app);
    assert_eq!(first, before + 1);

    app.ui.resized(window(1), WindowSize { width: 300, ..SIZE });
    app.run();
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)], "a resize");
    assert_eq!(
        app.ui
            .revision(window(1))
            .map(|r| r.layout().window().width),
        Some(300)
    );
    app.ui.remeasure(window(1));
    app.run();
    app.worker.finish();
    assert_eq!(app.run().published, [window(1)], "new measures");
    assert_eq!(made(&app), first, "kept across the relayouts");

    assert!(
        app.ui
            .pointer_motion(window(1), Some(UiPoint::new(100.0, 10.0).into()))
    );
    app.run();
    app.worker.finish();
    app.run();
    assert_eq!(title_opacity(&app, 1), 0.5, "the title hovered");
    assert_eq!(made(&app), first + 1, "the hover selects anew");
    assert_eq!(app.worker.kept_of(&now), 2);
    app.ui.pointer_motion(window(1), None);
    app.run();
    app.worker.finish();
    app.run();
    assert_eq!(title_opacity(&app, 1), 1.0, "the pointer left");
    assert_eq!(
        made(&app),
        first + 1,
        "the selection before the hover, kept"
    );
    assert_selected_anew(&app, 1, 0);

    app.ui.unmap(window(1), &app.worker);
    assert_eq!(
        app.worker.told_of(1)[app.worker.told_of(1).len() - 2..],
        [
            Told::Cancel(now),
            Told::Cancel(lane_key(1, 1, Lane::Configured))
        ],
        "the window's end cancels both lanes"
    );
    assert_eq!(
        app.worker.kept_of(&now),
        0,
        "nothing of the lane outlives the window"
    );
    app.map(1);
    app.run();
    app.worker.finish();
    app.run();
    assert_eq!(made(&app), first + 2, "a new mapping selects anew");
    assert_eq!(app.worker.kept_of(&lane_key(1, 2, Lane::Now)), 1);
    assert_eq!(
        app.audit.did(Work::Selection, On::Loop, On::Worker),
        0,
        "every selection of the tree on the worker's thread"
    );
}

/// A window that draws no tree (bare), whose tree the worker cannot build (none runs: the
/// emergency frame) or whose next tree the budget refused lets go of what the worker keeps of
/// its lanes: a release sent in order with the lanes' requests (after the requests before it,
/// before those after it); its end cancels both lanes.
#[test]
fn the_worker_is_told_its_releases_in_order_with_the_requests_and_a_cancel_at_the_end() {
    let mut app = App::new();
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(1);
    app.run();
    app.worker.finish();
    app.run();
    let (now, configured) = (lane_key(1, 1, Lane::Now), lane_key(1, 1, Lane::Configured));
    assert_eq!(app.worker.kept_of(&now), 1);

    app.configure(1, FULLSCREEN, 5);
    app.run();
    app.ui.committed(window(1), 5);
    app.run();
    assert!(matches!(app.ui.shown(window(1)), Some(Shown::Bare)));
    assert_eq!(app.worker.kept_of(&now), 0, "bare: let go");

    app.configure(1, WindowStates::default(), 6);
    app.run();
    app.ui.committed(window(1), 6);
    app.run();
    app.worker.finish();
    app.run();
    assert_eq!(
        app.top(1),
        Some(20),
        "the tree back, on the configured lane"
    );
    assert_eq!(app.worker.kept_of(&configured), 1);

    app.worker.stopped = true;
    app.ui.resized(window(1), WindowSize { width: 300, ..SIZE });
    app.run();
    assert!(
        matches!(app.ui.shown(window(1)), Some(Shown::Emergency)),
        "no worker runs: the emergency frame"
    );
    assert_eq!(
        app.worker.kept_of(&configured),
        0,
        "the emergency frame: let go"
    );
    app.ui.unmap(window(1), &app.worker);
    assert_eq!(
        app.worker.told_of(1),
        [
            Told::Request(now, 1),
            Told::Release(now),
            Told::Request(configured, 2),
            Told::Release(configured),
            Told::Cancel(now),
            Told::Cancel(configured),
        ]
    );

    // The budget refuses a decorated window's next tree while its newest request waits: the
    // release follows that request (the request still runs with what the lane kept), and
    // the next tree's request starts anew.
    drop(app);
    let mut app = App::with(UiWindows::new(
        Places::default(),
        UiBudget::with_most(Holding {
            nodes: 350,
            regions: 350,
        }),
    ));
    app.batch(&[declare(1, 1, Some(wide(300, 20)))]);
    app.map(2);
    app.run();
    app.worker.finish();
    app.run();
    let now = lane_key(2, 1, Lane::Now);
    app.ui.resized(window(2), WindowSize { width: 300, ..SIZE });
    app.run();
    assert_eq!(app.worker.requests(), 1, "a request waits");
    let shown = app.id(2).expect("decorated");
    app.batch(&[declare(1, 2, Some(wide(400, 20)))]);
    app.run();
    assert_eq!(app.id(2), Some(shown), "refused: it keeps what it shows");
    app.worker.finish();
    assert_eq!(
        app.worker.kept_of(&now),
        0,
        "the release after the waiting request"
    );
    app.run();
    assert_eq!(
        app.ui
            .revision(window(2))
            .map(|r| r.layout().window().width),
        Some(300),
        "the request before the refusal still installs"
    );
    app.batch(&[declare(1, 3, Some(wide(300, 20)))]);
    app.run();
    app.worker.finish();
    app.run();
    assert_eq!(app.worker.kept_of(&now), 1);
    assert_eq!(
        app.worker.told_of(2),
        [
            Told::Request(now, 1),
            Told::Request(now, 2),
            Told::Release(now),
            Told::Request(now, 3),
        ]
    );
}

mod built;
mod cadence;
mod drop_cost;
mod fit;
mod held_drops;
mod install_budget;
mod invariants;
mod loop_bound;
mod parity;
mod publication;
mod publish_budget;
mod real_measure_budget;
