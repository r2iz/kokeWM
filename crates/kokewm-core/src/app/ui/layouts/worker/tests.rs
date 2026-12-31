// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m7-plan C16-4): the layout worker as the app runs it, against the real text worker:
//! the measure notes reach the worker's copy in their order, so that every decoration it
//! builds is the one the main loop would build at that moment, across a font reload and a
//! restart of the worker after its thread ended, with no note ever missed; and a copy that
//! missed one is started anew once, the layouts made again.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use koke_resource::census::Census;
use koke_text::{TextRequest, WorkerLimits};
use koke_ui::{
    Combination, Content, Decoration, LayoutDone, LayoutJob, Node, PointerState, Style, Text, Tree,
    WindowSize,
};

use super::{MAX_RESTARTS, MeasureSource, WorkerRunner};
use crate::app::ui::entity::OwnedFacts;
use crate::app::ui::layouts::job::{BuiltRevision, RevisionJob};
use crate::app::ui::layouts::{EntityKey, Lane, LayoutRunner};
use crate::app::ui::test_support::window;
use crate::app::ui::text_cache::measure::{CopyNote, MeasureCopy, MeasureNote, WorkerMeasures};
use crate::app::ui::text_cache::testing::{FakeTexture, library};
use crate::app::ui::text_cache::worker::TextService;
use crate::app::ui::text_cache::{TextCache, TextCacheLimits};
use crate::app::ui::windows::kept::KeptSelections;

/// The next [`Crashing`] job of test `N` panics once its flag is set (each test its own, so
/// that the tests that run at once never end each other's worker).
static CRASH: [AtomicBool; 3] = [
    AtomicBool::new(false),
    AtomicBool::new(false),
    AtomicBool::new(false),
];

/// The app's job, which ends the worker's thread when its test's [`CRASH`] is set.
struct Crashing<const N: usize>(RevisionJob);

impl<const N: usize> From<RevisionJob> for Crashing<N> {
    fn from(job: RevisionJob) -> Self {
        Self(job)
    }
}

impl<const N: usize> LayoutJob for Crashing<N> {
    type Done = BuiltRevision;
    type Kept = KeptSelections;
    type Held = WorkerMeasures;
    type Note = CopyNote;

    fn run(self, held: &WorkerMeasures, kept: &mut KeptSelections) -> BuiltRevision {
        assert!(
            !CRASH[N].swap(false, Ordering::SeqCst),
            "a job that ends the worker's thread"
        );
        self.0.run(held, kept)
    }

    fn apply(held: &mut WorkerMeasures, note: CopyNote) {
        RevisionJob::apply(held, note);
    }
}

/// The text service as the loop drives it, its notes and its copy the worker's source.
struct Texts {
    service: TextService,
    cache: TextCache<FakeTexture>,
    /// The notes it handed out, the epochs they bring a copy to.
    noted: Vec<MeasureNote>,
}

impl MeasureSource for Texts {
    fn take_notes(&mut self) -> Vec<MeasureNote> {
        let notes = self.service.take_notes();
        self.noted.extend(notes.iter().cloned());
        notes
    }

    fn copy(&self) -> MeasureCopy {
        self.service.measure_copy()
    }
}

impl Texts {
    fn new() -> Self {
        Self {
            service: TextService::new(library(), WorkerLimits::default()),
            cache: TextCache::new(&Census::default(), TextCacheLimits::default()),
            noted: Vec::new(),
        }
    }

    /// The decoration the main loop builds of `job` with the shapes taken so far.
    fn main_built(&mut self, job: RevisionJob) -> (koke_ui::Built, Vec<TextRequest>) {
        let measure = self.service.measure();
        let built = job.build(&measure, &mut KeptSelections::default()).built;
        (built, measure.into_inexact())
    }
}

/// A box of texts in two styles beside the client area.
fn tree() -> Arc<Tree> {
    let text = |id, text: &str, size| {
        Node::new(id, Content::Text(Text::Literal(text.into()))).with_style(Style {
            font_size: Some(size),
            ..Style::default()
        })
    };
    let root = Node::boxed(
        1,
        vec![
            text(3, "kokeWM", 14.0),
            text(4, "a decoration's title", 20.0),
            Node::new(5, Content::Text(Text::WindowTitle)),
            Node::new(2, Content::ClientArea),
        ],
    );
    Arc::new(
        Tree::new(Decoration {
            root,
            ..Decoration::default()
        })
        .expect("a valid tree"),
    )
}

fn job(tree: &Arc<Tree>, width: u32) -> RevisionJob {
    RevisionJob::new(
        Arc::clone(tree),
        Combination(0),
        PointerState::default(),
        OwnedFacts {
            title: "a window's title".into(),
            app_id: "org.example.app".into(),
            ..OwnedFacts::default()
        },
        WindowSize { width, height: 80 },
        None,
    )
}

fn key() -> EntityKey {
    EntityKey {
        window: window(1),
        generation: 1,
        lane: Lane::Now,
    }
}

/// The result of `request` of [`key`], once built (up to 10 s), or none if the thread ended.
fn built<J>(runner: &WorkerRunner<J>, request: u64) -> Option<LayoutDone<EntityKey, BuiltRevision>>
where
    J: LayoutJob<Held = WorkerMeasures, Note = CopyNote, Done = BuiltRevision> + From<RevisionJob>,
{
    for _ in 0..200 {
        let worker = runner.worker().expect("a worker runs");
        worker.wait(Duration::from_millis(50));
        if let Some(done) = runner.poll().into_iter().find(|d| d.revision == request) {
            return Some(done);
        }
        if !runner.worker().expect("a worker").is_alive() {
            return None;
        }
    }
    panic!("no result of request {request}");
}

/// Every loop: the worker followed (the notes since), a request, its result compared with the
/// main loop's build of the same inputs at that moment (layout, scene, hits, the runs
/// estimated), the estimated runs asked for, the text worker's exchange. Once the measures are
/// exact the fonts are loaded again, and once exact again the worker's thread is ended: each
/// time the copy follows, and no note is ever missed.
#[test]
fn the_worker_s_copy_follows_the_notes_in_order_across_a_font_reload_and_a_restart() {
    const { assert!(MAX_RESTARTS >= 1) };
    let tree = tree();
    let mut texts = Texts::new();
    let mut runner: WorkerRunner<Crashing<0>> = WorkerRunner::default();
    let mut request = 0;
    let (mut reloaded, mut crashed, mut restarted, mut compared) = (false, false, false, 0);
    for round in 0..20_000u32 {
        let followed = runner.follow(&mut texts);
        assert!(!followed.remeasure, "round {round}: no note missed");
        restarted |= followed.restarted;
        request += 1;
        let width = 300 + round % 50;
        if runner.request(key(), request, job(&tree, width)).is_err() {
            assert!(runner.worker().is_none(), "refused while none runs");
            continue;
        }
        let Some(done) = built(&runner, request) else {
            assert!(crashed, "the thread ended only when told");
            continue;
        };
        assert_eq!(done.result.missed, None, "round {round}");
        let (main, main_inexact) = texts.main_built(job(&tree, width));
        assert_eq!(
            done.result.decoration.built.layout, main.layout,
            "round {round}: the layout"
        );
        assert!(
            done.result.decoration.built.scene == main.scene,
            "round {round}: the scene"
        );
        assert!(
            done.result.decoration.built.hits == main.hits,
            "round {round}: the hits"
        );
        assert_eq!(
            done.result.inexact, main_inexact,
            "round {round}: the runs estimated"
        );
        compared += 1;
        let exact = done.result.inexact.is_empty();
        texts.service.estimated(done.result.inexact);
        if exact && !reloaded {
            reloaded = true;
            texts.service.set_fonts(library());
        } else if exact && reloaded && !crashed && !texts.noted.is_empty() {
            crashed = true;
            CRASH[0].store(true, Ordering::SeqCst);
        } else if exact && restarted {
            break;
        }
        texts.service.exchange(&mut texts.cache);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        reloaded && crashed && restarted,
        "{reloaded} {crashed} {restarted}"
    );
    assert!(compared > 3, "{compared}");
    assert!(
        texts.noted.windows(2).all(|n| n[0].epoch() < n[1].epoch()),
        "the notes in the order of the polls"
    );
}

/// A copy that missed a note (never in normal operation) is told by the results built from
/// it; the loop then starts it anew once from the main loop's measures and makes the layouts
/// again, and the results built from the new copy tell no miss.
#[test]
fn a_copy_that_missed_a_note_is_started_anew_once() {
    let tree = tree();
    let mut texts = Texts::new();
    let mut runner: WorkerRunner = WorkerRunner::default();
    assert!(
        runner.request(key(), 1, job(&tree, 300)).is_err(),
        "none runs yet"
    );
    assert_eq!(runner.follow(&mut texts), super::Followed::default());
    runner.request(key(), 2, job(&tree, 300)).expect("it runs");
    let done = built(&runner, 2).expect("built");
    texts.service.estimated(done.result.inexact);
    // Two learnings: the worker is sent the second alone (the first lost on the way).
    let mut notes = Vec::new();
    for _ in 0..10_000 {
        texts.service.exchange(&mut texts.cache);
        notes.extend(texts.service.take_notes());
        if !notes.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let (built_again, inexact) = texts.main_built(job(&tree, 300));
    drop(built_again);
    texts.service.estimated(inexact);
    texts
        .service
        .estimated(vec![request_of("never asked before", 30.0)]);
    for _ in 0..10_000 {
        texts.service.exchange(&mut texts.cache);
        let more = texts.service.take_notes();
        if !more.is_empty() {
            notes.extend(more);
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(notes.len() >= 2, "two learnings");
    let worker = runner.worker().expect("a worker");
    for note in notes.into_iter().skip(1) {
        worker.note(CopyNote::Learned(note));
    }
    runner.request(key(), 3, job(&tree, 300)).expect("it runs");
    let done = built(&runner, 3).expect("built");
    assert_eq!(done.result.missed, Some(0), "the copy tells its miss");
    // A second result built from the stale copy, polled after it was started anew, tells the
    // same miss: it restarts nothing more.
    let other = EntityKey {
        window: window(2),
        ..key()
    };
    runner.request(other, 3, job(&tree, 300)).expect("it runs");
    let worker = runner.worker().expect("a worker");
    assert!(worker.wait(Duration::from_secs(10)), "built");
    let followed = runner.follow(&mut texts);
    assert!(followed.remeasure, "the layouts are made again");
    assert!(!followed.restarted, "the worker runs on");
    let stale: Vec<_> = runner.poll();
    assert!(
        stale.iter().any(|d| d.result.missed == Some(0)),
        "the stale copy's second result"
    );
    assert_eq!(runner.copy_restarts, 1);
    runner.request(key(), 4, job(&tree, 300)).expect("it runs");
    let done = built(&runner, 4).expect("built");
    assert_eq!(done.result.missed, None, "the new copy missed nothing");
    let (main, _) = texts.main_built(job(&tree, 300));
    assert_eq!(
        done.result.decoration.built.layout, main.layout,
        "as the main loop's"
    );
    assert!(!runner.follow(&mut texts).remeasure, "started anew once");
}

/// An ended worker starts anew at most [`MAX_RESTARTS`] times; then none runs, and the trees
/// it would build draw the emergency frame (`LayoutRunner::running`).
#[test]
fn a_worker_that_keeps_ending_stops_after_its_restarts() {
    let tree = tree();
    let mut texts = Texts::new();
    let mut runner: WorkerRunner<Crashing<1>> = WorkerRunner::default();
    assert!(runner.request(key(), 1, job(&tree, 300)).is_err());
    let mut restarts = 0;
    let mut request = 1;
    for _ in 0..=MAX_RESTARTS {
        assert!(runner.follow(&mut texts).restarted == (request > 1));
        assert!(runner.running());
        request += 1;
        CRASH[1].store(true, Ordering::SeqCst);
        runner
            .request(key(), request, job(&tree, 300))
            .expect("it runs");
        assert!(built(&runner, request).is_none(), "the thread ended");
        restarts += 1;
    }
    assert_eq!(restarts, MAX_RESTARTS + 1);
    let followed = runner.follow(&mut texts);
    assert!(followed.restarted, "the windows ask again");
    assert!(!runner.running(), "none runs from now on");
    assert!(runner.request(key(), 99, job(&tree, 300)).is_err());
    assert!(runner.worker().is_none());
}

fn request_of(text: &str, size: f32) -> TextRequest {
    TextRequest {
        text: text.into(),
        style: crate::app::ui::text_cache::measure::run_style(
            &koke_ui::FontFamily::default(),
            size,
            400,
            koke_ui::Overflow::Ellipsis,
        ),
        max_width: f32::INFINITY,
        raster: None,
    }
}

/// Builds `request` of [`key`] at `width`; whether its selection was made anew.
fn selected_anew(runner: &WorkerRunner, tree: &Arc<Tree>, request: u64, width: u32) -> bool {
    runner
        .request(key(), request, job(tree, width))
        .expect("it runs");
    built(runner, request).expect("built").result.selected_anew
}

/// The worker keeps a lane's selection across its relayouts; a release lets it go, and a
/// cancel (the window's end) forgets the lane.
#[test]
fn the_worker_keeps_a_lane_s_selection_until_a_release_or_the_window_s_end() {
    let tree = tree();
    let mut texts = Texts::new();
    let mut runner: WorkerRunner = WorkerRunner::default();
    assert!(runner.request(key(), 1, job(&tree, 300)).is_err());
    runner.follow(&mut texts);
    assert!(selected_anew(&runner, &tree, 2, 300));
    assert!(
        !selected_anew(&runner, &tree, 3, 310),
        "kept across a relayout"
    );
    runner.release(&key());
    assert!(selected_anew(&runner, &tree, 4, 320), "released");
    assert!(!selected_anew(&runner, &tree, 5, 330));
    runner.cancel(&key());
    assert!(
        selected_anew(&runner, &tree, 6, 340),
        "forgotten at the window's end"
    );
}

/// m7-plan C16-5: what the loop releases goes to the worker's thread to be dropped there: the
/// revisions whose last references went on the loop's thread (kept there by its
/// `DeferredDrops`) and a decoration it does not install; none is dropped on the loop's thread.
#[test]
fn what_the_loop_releases_is_dropped_on_the_worker_s_thread() {
    use crate::app::ui::revision::{DeferredDrops, UiSceneRevision, drop_hook};

    let drops = DeferredDrops::begin();
    let tree = tree();
    let mut texts = Texts::new();
    let mut runner: WorkerRunner = WorkerRunner::default();
    assert!(
        runner.request(key(), 1, job(&tree, 300)).is_err(),
        "none runs yet"
    );
    runner.follow(&mut texts);
    runner.request(key(), 1, job(&tree, 300)).expect("it runs");
    let done = built(&runner, 1).expect("built");
    let decoration = done.result.decoration;
    let facts = koke_ui::WindowFacts::default();
    let revision = UiSceneRevision::built(
        Arc::clone(&tree),
        decoration.built.clone(),
        Arc::clone(&decoration.motion),
        &facts,
        &[],
    );
    let second = UiSceneRevision::built(
        Arc::clone(&tree),
        decoration.built,
        decoration.motion,
        &facts,
        &[],
    );
    let (id, other) = (revision.id(), second.id());
    drop_hook::watch(id);
    drop_hook::watch(other);
    drop(revision);
    assert_eq!(drop_hook::dropped_on(id), None, "kept for the worker");
    let released = drops.take();
    assert_eq!(released.len(), 1);
    runner.let_go(Box::new(released));
    // A result the loop does not install, holding the revision the window showed.
    runner
        .request(key(), 2, {
            RevisionJob::new(
                Arc::clone(&tree),
                Combination(0),
                PointerState::default(),
                OwnedFacts::default(),
                WindowSize {
                    width: 200,
                    height: 80,
                },
                Some(second),
            )
        })
        .expect("it runs");
    let stale = built(&runner, 2).expect("built");
    runner.discard(stale);
    let here = std::thread::current().id();
    for id in [id, other] {
        let on = (0..400)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(5));
                drop_hook::dropped_on(id)
            })
            .expect("dropped");
        assert_ne!(on, here, "on the worker's thread");
    }
}

/// m7-plan C16-6, J-5738: what a worker whose thread ended still held (a request that waited,
/// what the loop let go of after the end) is dropped on the worker started in its place, not on
/// the loop's thread.
#[test]
fn what_an_ended_worker_held_is_dropped_on_the_worker_that_replaces_it() {
    use crate::app::ui::revision::{UiSceneRevision, drop_hook};

    let tree = tree();
    let mut texts = Texts::new();
    let mut runner: WorkerRunner<Crashing<2>> = WorkerRunner::default();
    assert!(runner.request(key(), 1, job(&tree, 300)).is_err());
    runner.follow(&mut texts);
    runner.request(key(), 2, job(&tree, 300)).expect("it runs");
    let done = built(&runner, 2).expect("built");
    let decoration = done.result.decoration;
    let facts = koke_ui::WindowFacts::default();
    let revision = |decoration: &crate::app::ui::layouts::job::BuiltDecoration| {
        UiSceneRevision::built(
            Arc::clone(&tree),
            decoration.built.clone(),
            Arc::clone(&decoration.motion),
            &facts,
            &[],
        )
    };
    let (waiting, let_go) = (revision(&decoration), revision(&decoration));
    let (waiting_id, let_go_id) = (waiting.id(), let_go.id());
    drop_hook::watch(waiting_id);
    drop_hook::watch(let_go_id);
    CRASH[2].store(true, Ordering::SeqCst);
    runner.request(key(), 3, job(&tree, 300)).expect("it runs");
    // Another lane's request waits behind the one that ends the thread, holding the revision
    // its window shows (its last reference).
    let other = EntityKey {
        lane: Lane::Configured,
        ..key()
    };
    let held = RevisionJob::new(
        Arc::clone(&tree),
        Combination(0),
        PointerState::default(),
        OwnedFacts::default(),
        WindowSize {
            width: 310,
            height: 80,
        },
        Some(waiting),
    );
    let _ = runner.request(other, 4, held);
    for _ in 0..400 {
        if !runner.worker().expect("a worker").is_alive() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !runner.worker().expect("a worker").is_alive(),
        "the thread ended"
    );
    runner.let_go(Box::new(let_go));
    let followed = runner.follow(&mut texts);
    assert!(followed.restarted);
    let here = std::thread::current().id();
    for id in [waiting_id, let_go_id] {
        let on = (0..400)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(5));
                drop_hook::dropped_on(id)
            })
            .expect("dropped");
        assert_ne!(on, here, "on the new worker's thread");
    }
}
