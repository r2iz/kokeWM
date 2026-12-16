// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m7-plan C16-2): the layout worker's jobs ([`LayoutJob`]): a key's kept state between
//! its jobs, forgotten when the key is cancelled; what the worker holds for every key,
//! changed by the notes the main loop sends, in their order, before the next job; what the
//! main loop lets go dropped on the worker's thread; and a whole resting decoration built on
//! the worker as [`koke_ui::build`] builds it on the main loop.

mod largest;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use koke_ui::{
    Built, Combination, FixedAdvance, LayoutDone, LayoutJob, LayoutWorker, NodeId, PointerState,
    Tree, WindowFacts, WindowSize, build,
};

/// A job that counts its key's runs, reads what the worker holds, and may stop the thread.
struct Count {
    panic: bool,
}

impl LayoutJob for Count {
    type Done = (u32, Vec<u32>);
    type Kept = u32;
    type Held = Vec<u32>;
    type Note = u32;

    fn run(self, held: &Vec<u32>, kept: &mut u32) -> (u32, Vec<u32>) {
        assert!(!self.panic, "a job that ends the worker's thread");
        *kept += 1;
        (*kept, held.clone())
    }

    fn apply(held: &mut Vec<u32>, note: u32) {
        held.push(note);
    }
}

const COUNT: Count = Count { panic: false };

/// Polls until a result of `key` at `revision` comes (at most 200 times 50 ms).
fn result_of<J: LayoutJob>(
    worker: &LayoutWorker<u32, J>,
    key: u32,
    revision: u64,
) -> LayoutDone<u32, J::Done> {
    for _ in 0..200 {
        worker.wait(Duration::from_millis(50));
        if let Some(done) = worker
            .poll()
            .into_iter()
            .find(|d| d.key == key && d.revision == revision)
        {
            return done;
        }
    }
    panic!("no result of key {key} at {revision}");
}

#[test]
fn a_key_keeps_its_state_between_its_jobs_until_it_is_cancelled() {
    let worker: LayoutWorker<u32, Count> = LayoutWorker::spawn().unwrap();
    let runs = |key, revision| {
        worker.request(key, revision, COUNT).unwrap();
        result_of(&worker, key, revision).result.0
    };
    assert_eq!(runs(1, 1), 1);
    assert_eq!(runs(1, 2), 2);
    assert_eq!(runs(2, 1), 1, "a key of its own");
    worker.cancel(&1);
    assert_eq!(runs(1, 3), 1, "a cancelled key starts anew");
    assert_eq!(runs(2, 2), 2);
}

#[test]
fn notes_change_what_the_worker_holds_in_their_order_before_its_next_job() {
    let worker: LayoutWorker<u32, Count> = LayoutWorker::spawn_holding(vec![10]).unwrap();
    worker.note(1);
    worker.note(2);
    worker.request(1, 1, COUNT).unwrap();
    assert_eq!(result_of(&worker, 1, 1).result.1, [10, 1, 2]);
    for note in 3..40 {
        worker.note(note);
    }
    worker.request(2, 1, COUNT).unwrap();
    let held = result_of(&worker, 2, 1).result.1;
    assert_eq!(
        held,
        [10, 1, 2].into_iter().chain(3..40).collect::<Vec<_>>()
    );
}

/// Records the name of the thread it is dropped on.
struct DroppedOn(Arc<Mutex<Option<String>>>);

impl Drop for DroppedOn {
    fn drop(&mut self) {
        let name = std::thread::current().name().unwrap_or("").to_owned();
        *self.0.lock().unwrap() = Some(name);
    }
}

fn dropped_on(seen: &Mutex<Option<String>>) -> String {
    for _ in 0..2000 {
        if let Some(name) = seen.lock().unwrap().clone() {
            return name;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("never dropped");
}

#[test]
fn what_the_main_loop_lets_go_is_dropped_on_the_worker() {
    let worker: LayoutWorker<u32, Count> = LayoutWorker::spawn().unwrap();
    let seen = Arc::new(Mutex::new(None));
    worker
        .discard(DroppedOn(Arc::clone(&seen)))
        .expect("running");
    assert_eq!(dropped_on(&seen), "koke-ui-layout");
}

/// A job whose result records where it is dropped.
struct Recorded(Arc<Mutex<Option<String>>>);

impl LayoutJob for Recorded {
    type Done = DroppedOn;
    type Kept = ();
    type Held = ();
    type Note = std::convert::Infallible;

    fn run(self, _: &(), _: &mut ()) -> DroppedOn {
        DroppedOn(self.0)
    }

    fn apply(_: &mut (), note: Self::Note) {
        match note {}
    }
}

#[test]
fn a_cancelled_result_is_dropped_on_the_worker() {
    let worker: LayoutWorker<u32, Recorded> = LayoutWorker::spawn().unwrap();
    let seen = Arc::new(Mutex::new(None));
    worker.request(1, 1, Recorded(Arc::clone(&seen))).unwrap();
    assert!(worker.wait(Duration::from_secs(10)), "it finished");
    worker.cancel(&1);
    assert_eq!(dropped_on(&seen), "koke-ui-layout");
    assert!(worker.poll().is_empty());
}

#[test]
fn a_worker_whose_thread_ended_hands_back_what_it_is_let_go_of() {
    let worker: LayoutWorker<u32, Count> = LayoutWorker::spawn().unwrap();
    assert!(worker.is_alive());
    worker.request(1, 1, Count { panic: true }).unwrap();
    for _ in 0..2000 {
        if !worker.is_alive() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!worker.is_alive(), "the job ended the thread");
    let seen = Arc::new(Mutex::new(None));
    // m7-plan C16-6, J-5820 (i): what a dead worker is let go of is handed back, for the
    // caller to drop where it chooses (another worker), not dropped where it was let go.
    let back = worker
        .discard(DroppedOn(Arc::clone(&seen)))
        .expect_err("handed back");
    assert_eq!(back.len(), 1);
    assert_eq!(seen_now(&seen), None, "not dropped where it was let go");
    std::thread::Builder::new()
        .name("elsewhere".into())
        .spawn(move || drop(back))
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(seen_now(&seen).as_deref(), Some("elsewhere"));
    worker.note(1);
}

/// One window's resting decoration as the main loop hands it over: the tree shared, the
/// pointer and the facts copied.
struct Rest {
    tree: Arc<Tree>,
    combination: Combination,
    pointer: PointerState,
    title: String,
    size: WindowSize,
}

impl LayoutJob for Rest {
    type Done = Built;
    type Kept = ();
    type Held = FixedAdvance;
    type Note = FixedAdvance;

    fn run(self, measure: &FixedAdvance, _: &mut ()) -> Built {
        let facts = WindowFacts {
            title: &self.title,
            ..WindowFacts::default()
        };
        build(
            &self.tree,
            self.combination,
            &self.pointer,
            &facts,
            self.size,
            measure,
        )
    }

    fn apply(measure: &mut FixedAdvance, note: FixedAdvance) {
        *measure = note;
    }
}

#[test]
fn the_worker_builds_a_resting_decoration_as_the_main_loop_does() {
    let worker: LayoutWorker<u32, Rest> = LayoutWorker::spawn().unwrap();
    let measure = FixedAdvance {
        advance: 0.7,
        ..FixedAdvance::default()
    };
    worker.note(measure);
    for (i, dress) in largest::Dress::ALL.into_iter().enumerate() {
        let tree = Arc::new(largest::largest(dress));
        let pointer = PointerState {
            hovered: vec![NodeId(largest::HOVERED[i % 2])],
            pressed: vec![],
        };
        let size = WindowSize {
            width: 900 + i as u32,
            height: 600,
        };
        let job = Rest {
            tree: Arc::clone(&tree),
            combination: largest::MEASURED,
            pointer: pointer.clone(),
            title: "kokeWM".into(),
            size,
        };
        worker.request(i as u32, 1, job).unwrap();
        let built = result_of(&worker, i as u32, 1).result;
        let facts = WindowFacts {
            title: "kokeWM",
            ..WindowFacts::default()
        };
        let here = build(&tree, largest::MEASURED, &pointer, &facts, size, &measure);
        assert_eq!(built.layout, here.layout, "{dress:?}");
        assert!(built.scene == here.scene, "{dress:?}");
        assert!(built.hits == here.hits, "{dress:?}");
        assert_eq!(built.looks, here.looks, "{dress:?}");
        assert_eq!(built.selection.present(), here.selection.present());
        worker.discard(built).expect("running");
    }
}

/// A job that ends the worker's thread when `panic`, and records where it is dropped.
struct Fatal {
    panic: bool,
    _dropped: Option<DroppedOn>,
}

impl LayoutJob for Fatal {
    type Done = ();
    type Kept = ();
    type Held = ();
    type Note = std::convert::Infallible;

    fn run(self, _: &(), _: &mut ()) {
        assert!(!self.panic, "a job that ends the worker's thread");
    }

    fn apply(_: &mut (), note: Self::Note) {
        match note {}
    }
}

/// Whether `seen` is set within a second.
fn dropped_soon(seen: &Mutex<Option<String>>) -> Option<String> {
    for _ in 0..200 {
        if let Some(name) = seen.lock().unwrap().clone() {
            return Some(name);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

/// Once the thread has ended, a request it replaces and a request it cancels are dropped by
/// the caller (nothing would drop them on the worker: they would pile up loop after loop).
#[test]
fn a_worker_whose_thread_ended_drops_replaced_and_cancelled_requests_at_once() {
    let worker: LayoutWorker<u32, Fatal> = LayoutWorker::spawn().unwrap();
    worker
        .request(
            1,
            1,
            Fatal {
                panic: true,
                _dropped: None,
            },
        )
        .unwrap();
    for _ in 0..2000 {
        if !worker.is_alive() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!worker.is_alive(), "the job ended the thread");
    let here = std::thread::current().name().unwrap_or("").to_owned();
    let job = |seen: &Arc<Mutex<Option<String>>>| Fatal {
        panic: false,
        _dropped: Some(DroppedOn(Arc::clone(seen))),
    };

    let replaced = Arc::new(Mutex::new(None));
    worker.request(2, 1, job(&replaced)).unwrap();
    worker
        .request(2, 2, job(&Arc::new(Mutex::new(None))))
        .unwrap();
    assert_eq!(
        dropped_soon(&replaced),
        Some(here.clone()),
        "the replaced request"
    );

    let cancelled = Arc::new(Mutex::new(None));
    worker.request(3, 1, job(&cancelled)).unwrap();
    worker.cancel(&3);
    assert_eq!(
        dropped_soon(&cancelled),
        Some(here),
        "the cancelled request"
    );
}

/// A job that counts its key's runs, held until `gate` opens.
struct Gated {
    gate: Arc<(Mutex<bool>, std::sync::Condvar)>,
}

impl LayoutJob for Gated {
    type Done = u32;
    type Kept = u32;
    type Held = ();
    type Note = std::convert::Infallible;

    fn run(self, _: &(), kept: &mut u32) -> u32 {
        let (open, wake) = &*self.gate;
        let mut open = open.lock().unwrap();
        while !*open {
            open = wake.wait(open).unwrap();
        }
        *kept += 1;
        *kept
    }

    fn apply(_: &mut (), note: Self::Note) {
        match note {}
    }
}

/// A key cancelled while its job runs forgets what that job keeps: its next job starts anew,
/// and the cancelled job's result is not handed out.
#[test]
fn a_key_cancelled_while_its_job_runs_starts_anew() {
    let worker: LayoutWorker<u32, Gated> = LayoutWorker::spawn().unwrap();
    let open = Arc::new((Mutex::new(true), std::sync::Condvar::new()));
    let shut = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    worker
        .request(
            1,
            1,
            Gated {
                gate: Arc::clone(&open),
            },
        )
        .unwrap();
    assert_eq!(result_of(&worker, 1, 1).result, 1);
    worker
        .request(
            1,
            2,
            Gated {
                gate: Arc::clone(&shut),
            },
        )
        .unwrap();
    while worker.waiting() > 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
    worker.cancel(&1);
    worker
        .request(
            1,
            3,
            Gated {
                gate: Arc::clone(&open),
            },
        )
        .unwrap();
    *shut.0.lock().unwrap() = true;
    shut.1.notify_all();
    let done = result_of(&worker, 1, 3);
    assert_eq!(done.result, 1, "the cancelled key's count starts anew");
    assert!(worker.poll().iter().all(|d| d.revision != 2));
}

/// A gate that holds the jobs given it until it opens.
fn gate(open: bool) -> Arc<(Mutex<bool>, std::sync::Condvar)> {
    Arc::new((Mutex::new(open), std::sync::Condvar::new()))
}

fn open(gate: &Arc<(Mutex<bool>, std::sync::Condvar)>) {
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
}

fn gated(gate: &Arc<(Mutex<bool>, std::sync::Condvar)>) -> Gated {
    Gated {
        gate: Arc::clone(gate),
    }
}

/// Holds the worker on a job of key 99 until `shut` opens, so that requests wait.
fn hold(worker: &LayoutWorker<u32, Gated>, shut: &Arc<(Mutex<bool>, std::sync::Condvar)>) {
    worker.request(99, 1, gated(shut)).unwrap();
    while worker.waiting() > 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// m7-plan C16-4: a release forgets a key's kept state in the order it was sent among the
/// key's requests: after the jobs requested before it (a request that waits still runs with
/// what the key kept, a job under way keeps nothing past it), before those requested after
/// it (anew); a request it falls before that a newer one replaced never runs, so the newer
/// one starts anew.
#[test]
fn a_release_forgets_a_key_s_kept_state_in_its_order_among_the_key_s_requests() {
    let worker: LayoutWorker<u32, Gated> = LayoutWorker::spawn().unwrap();
    let opened = gate(true);
    let run = |revision| {
        worker.request(1, revision, gated(&opened)).unwrap();
        result_of(&worker, 1, revision).result
    };
    assert_eq!(run(1), 1);
    assert_eq!(run(2), 2);
    worker.release(&1);
    assert_eq!(run(3), 1, "released with nothing waiting: anew");

    let shut = gate(false);
    hold(&worker, &shut);
    worker.request(1, 4, gated(&opened)).unwrap();
    worker.release(&1);
    open(&shut);
    assert_eq!(
        result_of(&worker, 1, 4).result,
        2,
        "the request before the release runs with what the key kept"
    );
    assert_eq!(run(5), 1, "and the release follows it");

    let shut = gate(false);
    hold(&worker, &shut);
    worker.request(1, 6, gated(&opened)).unwrap();
    worker.release(&1);
    worker.request(1, 7, gated(&opened)).unwrap();
    open(&shut);
    assert_eq!(
        result_of(&worker, 1, 7).result,
        1,
        "the replaced request never ran: the newer one starts anew"
    );
    assert!(worker.poll().iter().all(|d| d.revision != 6));
    assert_eq!(run(8), 2);

    let shut = gate(false);
    worker.request(1, 9, gated(&shut)).unwrap();
    while worker.waiting() > 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
    worker.release(&1);
    worker.request(1, 10, gated(&opened)).unwrap();
    open(&shut);
    let done = result_of(&worker, 1, 10);
    assert_eq!(
        done.result, 1,
        "the job under way keeps nothing past the release"
    );

    worker.request(2, 1, gated(&opened)).unwrap();
    assert_eq!(result_of(&worker, 2, 1).result, 1);
    worker.release(&1);
    worker.request(2, 2, gated(&opened)).unwrap();
    assert_eq!(
        result_of(&worker, 2, 2).result,
        2,
        "another key keeps its state"
    );
}

/// A job that hands back what it carries as its result, or ends the worker's thread.
struct Carrying {
    panic: bool,
    carried: Option<DroppedOn>,
}

impl LayoutJob for Carrying {
    type Done = Option<DroppedOn>;
    type Kept = ();
    type Held = ();
    type Note = std::convert::Infallible;

    fn run(self, _: &(), _: &mut ()) -> Option<DroppedOn> {
        assert!(!self.panic, "a job that ends the worker's thread");
        self.carried
    }

    fn apply(_: &mut (), note: Self::Note) {
        match note {}
    }
}

/// m7-plan C16-6, J-5738: a worker whose thread ended still holds what the main loop handed it
/// (a request that waits, a result not polled); stopped with `into_leftovers`, it hands them
/// out to be dropped where the caller drops them, not where the worker is dropped.
#[test]
fn a_stopped_worker_hands_out_the_requests_and_the_results_it_held() {
    let worker: LayoutWorker<u32, Carrying> = LayoutWorker::spawn().unwrap();
    let carrying = |seen: &Arc<Mutex<Option<String>>>| Carrying {
        panic: false,
        carried: Some(DroppedOn(Arc::clone(seen))),
    };
    let finished = Arc::new(Mutex::new(None));
    worker.request(1, 1, carrying(&finished)).unwrap();
    assert!(worker.wait(Duration::from_secs(10)), "it finished");
    let fatal = Carrying {
        panic: true,
        carried: None,
    };
    worker.request(2, 1, fatal).unwrap();
    let waiting = Arc::new(Mutex::new(None));
    worker.request(3, 1, carrying(&waiting)).unwrap();
    for _ in 0..2000 {
        if !worker.is_alive() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!worker.is_alive(), "the job ended the thread");
    let left = worker.into_leftovers();
    assert_eq!(
        left.len(),
        2,
        "the result not polled and the request that waited"
    );
    assert_eq!(seen_now(&finished), None);
    assert_eq!(seen_now(&waiting), None);
    std::thread::Builder::new()
        .name("elsewhere".into())
        .spawn(move || drop(left))
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(seen_now(&finished).as_deref(), Some("elsewhere"));
    assert_eq!(seen_now(&waiting).as_deref(), Some("elsewhere"));
}

/// A running worker stopped with `into_leftovers` hands out what still waits (here nothing).
#[test]
fn a_running_worker_stopped_for_its_leftovers_holds_nothing_once_idle() {
    let worker: LayoutWorker<u32, Count> = LayoutWorker::spawn().unwrap();
    worker.request(1, 1, COUNT).unwrap();
    let _ = result_of(&worker, 1, 1);
    assert!(worker.into_leftovers().is_empty());
}

fn seen_now(seen: &Mutex<Option<String>>) -> Option<String> {
    seen.lock().unwrap().clone()
}

/// A job that tells it started, waits to be let on, and ends the worker's thread.
struct EndsWhenLet {
    started: std::sync::mpsc::Sender<()>,
    go: std::sync::mpsc::Receiver<()>,
}

impl LayoutJob for EndsWhenLet {
    type Done = ();
    type Kept = ();
    type Held = ();
    type Note = std::convert::Infallible;

    fn run(self, _: &(), _: &mut ()) {
        let _ = self.started.send(());
        let _ = self.go.recv();
        panic!("a job that ends the worker's thread");
    }

    fn apply(_: &mut (), note: Self::Note) {
        match note {}
    }
}

/// m7-plan C16-6, J-5738: what the main loop let go while the job that ends the thread ran
/// (the worker drops it before its next job, which never comes) is among a stopped worker's
/// leftovers, not dropped where the worker is stopped.
#[test]
fn a_stopped_worker_hands_out_what_the_loop_let_go_while_its_last_job_ran() {
    let worker: LayoutWorker<u32, EndsWhenLet> = LayoutWorker::spawn().unwrap();
    let (started, on_start) = std::sync::mpsc::channel();
    let (go, gate) = std::sync::mpsc::channel();
    worker
        .request(1, 1, EndsWhenLet { started, go: gate })
        .unwrap();
    on_start
        .recv_timeout(Duration::from_secs(10))
        .expect("the job started");
    let seen = Arc::new(Mutex::new(None));
    worker
        .discard(DroppedOn(Arc::clone(&seen)))
        .expect("running");
    go.send(()).unwrap();
    for _ in 0..2000 {
        if !worker.is_alive() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!worker.is_alive(), "the job ended the thread");
    let left = worker.into_leftovers();
    assert_eq!(left.len(), 1, "what the loop let go");
    assert_eq!(
        seen_now(&seen),
        None,
        "not dropped where the worker stopped"
    );
    std::thread::Builder::new()
        .name("elsewhere".into())
        .spawn(move || drop(left))
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(seen_now(&seen).as_deref(), Some("elsewhere"));
}
