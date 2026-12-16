// SPDX-License-Identifier: GPL-3.0-or-later
//! The layout worker (the user's answer of 2026-10-23): a thread that runs the jobs of the
//! trees of more than [`SYNC_LAYOUT_NODES`](crate::limits::SYNC_LAYOUT_NODES) nodes, or of a
//! cost over [`SYNC_LAYOUT_COST`](crate::limits::SYNC_LAYOUT_COST) (J-4253), off the main
//! loop: a layout of a [`LayoutInput`], or another [`LayoutJob`] (a whole decoration at rest,
//! m7-plan C16-2).
//!
//! | Rule | |
//! |---|---|
//! | requests | one waits a key: a newer request of a key replaces the one waiting, in its place in the queue; at most [`MAX_WAITING_LAYOUTS`] keys wait ([`LayoutWorkerError::Full`]) |
//! | results | carry the request's revision; the newest of a key replaces an older one not taken yet; every finished job is handed out (a key whose requests keep coming still gets its results) |
//! | taking in | [`LayoutWorker::poll`] never blocks; the app installs a result whose revision is newer than the one it shows, and FLIP bridges the boxes it drew to the new ones |
//! | a key's state | [`LayoutJob::Kept`], kept between the key's jobs (a selection, say) |
//! | what the worker holds | [`LayoutJob::Held`], for every key (a copy of the text measures, say); [`LayoutWorker::note`]s change it in the order sent, each before the first job taken after it |
//! | releasing | [`LayoutWorker::release`] forgets a key's kept state in its order among the key's requests: after the jobs requested before it (a request that waits still runs with it), before those requested after it (a request it falls before that a newer one replaced never runs) |
//! | cancelling | [`LayoutWorker::cancel`] drops a key's waiting request, its results, the result of its job under way, and its kept state |
//! | letting go | what the main loop lets go ([`LayoutWorker::discard`], a cancelled result, a replaced request or result) is dropped on the worker's thread, before its next job |
//! | the end | dropping the worker stops the thread and joins it; a job that panics ends the thread, and from then on what the main loop lets go (a discarded item, a note, a replaced or cancelled request) is dropped at once by the caller ([`LayoutWorker::is_alive`]) |
//! | what is left | [`LayoutWorker::into_leftovers`] stops the worker and hands out what it still holds (the requests that wait, the results not polled, the notes, what the main loop let go), for the caller to drop where it chooses: a worker whose thread ended holds what the main loop handed it, which the worker started in its place may drop off the main loop |

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::layout::{Layout, LayoutInput, layout};
use crate::limits::MAX_WAITING_LAYOUTS;

/// What the worker runs for a request of a key.
pub trait LayoutJob: Send + 'static {
    /// What a finished job hands back.
    type Done: Send + 'static;
    /// What the worker keeps of a key between its jobs; forgotten when the key is cancelled.
    type Kept: Default + Send + 'static;
    /// What the worker holds for every key.
    type Held: Send + 'static;
    /// A change of [`Self::Held`] the main loop sends.
    type Note: Send + 'static;

    /// Runs the job with what the worker holds and its key's kept state.
    fn run(self, held: &Self::Held, kept: &mut Self::Kept) -> Self::Done;

    /// Applies `note` to what the worker holds.
    fn apply(held: &mut Self::Held, note: Self::Note);
}

/// A layout alone: [`layout`] of the input.
impl LayoutJob for LayoutInput {
    type Done = Layout;
    type Kept = ();
    type Held = ();
    type Note = std::convert::Infallible;

    fn run(self, _: &(), _: &mut ()) -> Layout {
        layout(&self)
    }

    fn apply(_: &mut (), note: Self::Note) {
        match note {}
    }
}

/// A job the worker finished.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutDone<K, D = Layout> {
    /// Whose.
    pub key: K,
    /// The request's revision.
    pub revision: u64,
    /// What the job made: the layout, or another job's result.
    pub result: D,
}

/// Why the worker did not take a request.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LayoutWorkerError {
    /// [`MAX_WAITING_LAYOUTS`] keys wait already.
    #[error("{MAX_WAITING_LAYOUTS} layouts wait already")]
    Full,
}

/// What the worker drops on its thread.
type Garbage = Box<dyn Send>;

/// What a worker still held when it was stopped ([`LayoutWorker::into_leftovers`]): the
/// requests that waited, the results not polled, the notes not applied and what the main loop
/// let go. Dropped where it is dropped.
#[must_use = "dropped where it is dropped"]
pub struct Leftovers(Vec<Garbage>);

impl Leftovers {
    /// How many items it holds.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Leftovers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Leftovers").field(&self.0.len()).finish()
    }
}

/// A key's request that waits, and the releases of the key around it.
struct Waiting<J> {
    revision: u64,
    job: J,
    /// The key's kept state is forgotten before the job (a release came before it, after a
    /// request it replaced).
    forget_before: bool,
    /// The key's kept state is forgotten after the job (a release came after it).
    forget_after: bool,
}

struct State<K, J: LayoutJob> {
    waiting: HashMap<K, Waiting<J>>,
    queue: VecDeque<K>,
    busy: Option<K>,
    busy_cancelled: bool,
    done: Vec<LayoutDone<K, J::Done>>,
    notes: Vec<J::Note>,
    /// Keys whose kept state the worker forgets before its next job.
    forget: Vec<K>,
    garbage: Vec<Garbage>,
    stop: bool,
}

struct Shared<K, J: LayoutJob> {
    state: Mutex<State<K, J>>,
    work: Condvar,
    finished: Condvar,
}

impl<K, J: LayoutJob> Shared<K, J> {
    fn lock(&self) -> MutexGuard<'_, State<K, J>> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// A thread that runs the [`LayoutJob`]s `J` (by default a [`LayoutInput`]'s layout) of keys
/// `K` (the app's windows) and hands the results back with their revisions (the table of
/// [`crate::worker`]).
pub struct LayoutWorker<K, J: LayoutJob = LayoutInput> {
    shared: Arc<Shared<K, J>>,
    thread: Option<JoinHandle<()>>,
}

impl<K: Eq + Hash + Clone + Send + 'static, J: LayoutJob> LayoutWorker<K, J> {
    /// Starts the thread, holding `J::Held`'s default.
    pub fn spawn() -> std::io::Result<Self>
    where
        J::Held: Default,
    {
        Self::spawn_holding(J::Held::default())
    }

    /// Starts the thread, holding `held`.
    pub fn spawn_holding(held: J::Held) -> std::io::Result<Self> {
        Self::spawn_as("koke-ui-layout", held)
    }

    /// Starts the thread named `name` (another job than a layout's), holding `J::Held`'s
    /// default.
    pub fn spawn_named(name: &str) -> std::io::Result<Self>
    where
        J::Held: Default,
    {
        Self::spawn_as(name, J::Held::default())
    }

    fn spawn_as(name: &str, held: J::Held) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::new()),
            work: Condvar::new(),
            finished: Condvar::new(),
        });
        let theirs = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || run(&theirs, held))?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Runs `job` for `key` at `revision`, in place of a request of `key` that waits.
    pub fn request(&self, key: K, revision: u64, job: J) -> Result<(), LayoutWorkerError> {
        let mut state = self.shared.lock();
        let queued = state.enqueue(key, revision, job);
        self.unlock(state);
        if queued? {
            self.shared.work.notify_one();
        }
        Ok(())
    }

    /// Forgets `key`: its waiting request, its results, the result of its job under way, and
    /// what the worker keeps of it.
    pub fn cancel(&self, key: &K) {
        let mut state = self.shared.lock();
        if let Some(waiting) = state.waiting.remove(key) {
            state.garbage.push(Box::new(waiting.job));
        }
        state.queue.retain(|k| k != key);
        let (gone, kept): (Vec<_>, Vec<_>) = state.done.drain(..).partition(|d| &d.key == key);
        state.done = kept;
        state
            .garbage
            .extend(gone.into_iter().map(|d| Box::new(d) as Garbage));
        if state.busy.as_ref() == Some(key) {
            state.busy_cancelled = true;
        }
        state.forget.push(key.clone());
        self.unlock(state);
        self.shared.work.notify_one();
    }

    /// Forgets what the worker keeps of `key`, in its order among `key`'s requests: after the
    /// jobs requested before it, before those requested after it.
    pub fn release(&self, key: &K) {
        let mut state = self.shared.lock();
        match state.waiting.get_mut(key) {
            Some(waiting) => waiting.forget_after = true,
            None => state.forget.push(key.clone()),
        }
        self.unlock(state);
        self.shared.work.notify_one();
    }

    /// Changes what the worker holds by `note`, after the notes sent before and before the
    /// next job it takes.
    pub fn note(&self, note: J::Note) {
        if !self.is_alive() {
            return;
        }
        let mut state = self.shared.lock();
        state.notes.push(note);
        self.unlock(state);
        self.shared.work.notify_one();
    }

    /// Drops `garbage` on the worker's thread (what the main loop lets go). Once the thread
    /// has ended (also between the caller's check and this call), hands it back, with what
    /// else waited to be dropped there, for the caller to drop where it chooses.
    ///
    /// # Errors
    /// [`Leftovers`] holding `garbage`, when the thread has ended.
    pub fn discard(&self, garbage: impl Send + 'static) -> Result<(), Leftovers> {
        if !self.is_alive() {
            return Err(Leftovers(vec![Box::new(garbage)]));
        }
        let mut state = self.shared.lock();
        state.garbage.push(Box::new(garbage));
        if !self.is_alive() {
            let mut left = std::mem::take(&mut state.garbage);
            left.extend(state.notes.drain(..).map(|n| Box::new(n) as Garbage));
            state.forget.clear();
            return Err(Leftovers(left));
        }
        drop(state);
        self.shared.work.notify_one();
        Ok(())
    }

    /// Unlocks `state`; once the thread has ended, first takes out what waits for it (the
    /// garbage, the notes, the keys to forget) and drops it here, so that it does not pile up.
    fn unlock(&self, mut state: MutexGuard<'_, State<K, J>>) {
        if self.is_alive() {
            return;
        }
        let garbage = std::mem::take(&mut state.garbage);
        let notes = std::mem::take(&mut state.notes);
        state.forget.clear();
        drop(state);
        drop((garbage, notes));
    }

    /// The jobs finished since the last poll, at most one a key (the newest); never blocks.
    pub fn poll(&self) -> Vec<LayoutDone<K, J::Done>> {
        std::mem::take(&mut self.shared.lock().done)
    }

    /// Blocks until a job is finished or `timeout` passes; whether one is (for tests and the
    /// end, never the main loop).
    pub fn wait(&self, timeout: Duration) -> bool {
        let state = self.shared.lock();
        let (state, _) = self
            .shared
            .finished
            .wait_timeout_while(state, timeout, |s| s.done.is_empty())
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        !state.done.is_empty()
    }

    /// How many requests wait.
    pub fn waiting(&self) -> usize {
        self.shared.lock().waiting.len()
    }

    /// Whether the thread still runs (a job that panicked ended it: no result comes again).
    pub fn is_alive(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Stops the worker, joins its thread (the job under way, if any, finishes first) and
    /// takes out what it still holds, for the caller to drop where it chooses.
    pub fn into_leftovers(mut self) -> Leftovers {
        self.shared.lock().stop = true;
        self.shared.work.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let mut state = self.shared.lock();
        let mut left: Vec<Garbage> = Vec::new();
        left.extend(
            state
                .waiting
                .drain()
                .map(|(_, waiting)| Box::new(waiting.job) as Garbage),
        );
        state.queue.clear();
        left.extend(state.done.drain(..).map(|d| Box::new(d) as Garbage));
        left.extend(state.notes.drain(..).map(|n| Box::new(n) as Garbage));
        left.append(&mut state.garbage);
        state.forget.clear();
        drop(state);
        Leftovers(left)
    }
}

impl<K, J: LayoutJob> Drop for LayoutWorker<K, J> {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.work.notify_all();
        if let Some(thread) = self.thread.take() {
            // A job that panicked has ended the thread already: nothing is left to join.
            let _ = thread.join();
        }
    }
}

/// What the worker takes from the shared state at once.
enum Next<K, J: LayoutJob> {
    Stop,
    Chores {
        notes: Vec<J::Note>,
        forget: Vec<K>,
        garbage: Vec<Garbage>,
    },
    Job(K, Waiting<J>),
}

fn run<K: Eq + Hash + Clone, J: LayoutJob>(shared: &Shared<K, J>, mut held: J::Held) {
    let mut kept: HashMap<K, J::Kept> = HashMap::new();
    loop {
        match next(shared) {
            Next::Stop => return,
            Next::Chores {
                notes,
                forget,
                garbage,
            } => {
                for note in notes {
                    J::apply(&mut held, note);
                }
                for key in forget {
                    kept.remove(&key);
                }
                drop(garbage);
            }
            Next::Job(key, waiting) => {
                let Waiting {
                    revision,
                    job,
                    forget_before,
                    forget_after,
                } = waiting;
                if forget_before {
                    kept.remove(&key);
                }
                let done = job.run(&held, kept.entry(key.clone()).or_default());
                if forget_after {
                    kept.remove(&key);
                }
                let mut state = shared.lock();
                state.busy = None;
                let replaced = if std::mem::take(&mut state.busy_cancelled) {
                    Some(done)
                } else {
                    state.finish(key, revision, done)
                };
                drop(state);
                shared.finished.notify_all();
                drop(replaced);
            }
        }
    }
}

/// Waits for what the worker does next: its chores (notes, keys to forget, garbage) before
/// any job.
fn next<K: Eq + Hash + Clone, J: LayoutJob>(shared: &Shared<K, J>) -> Next<K, J> {
    let mut state = shared.lock();
    loop {
        if state.stop {
            return Next::Stop;
        }
        if !state.notes.is_empty() || !state.forget.is_empty() || !state.garbage.is_empty() {
            return Next::Chores {
                notes: std::mem::take(&mut state.notes),
                forget: std::mem::take(&mut state.forget),
                garbage: std::mem::take(&mut state.garbage),
            };
        }
        if let Some(key) = state.queue.pop_front()
            && let Some(waiting) = state.waiting.remove(&key)
        {
            state.busy = Some(key.clone());
            state.busy_cancelled = false;
            return Next::Job(key, waiting);
        }
        if state.queue.is_empty() {
            state = shared
                .work
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

impl<K: Eq + Hash + Clone, J: LayoutJob> State<K, J> {
    fn new() -> Self {
        Self {
            waiting: HashMap::new(),
            queue: VecDeque::new(),
            busy: None,
            busy_cancelled: false,
            done: Vec::new(),
            notes: Vec::new(),
            forget: Vec::new(),
            garbage: Vec::new(),
            stop: false,
        }
    }

    /// Takes a request; whether its key is new in the queue. A request it replaces goes to
    /// the garbage.
    fn enqueue(&mut self, key: K, revision: u64, job: J) -> Result<bool, LayoutWorkerError> {
        if let Some(waiting) = self.waiting.get_mut(&key) {
            // A release after the replaced request falls before this one (it never runs).
            let forget_before = waiting.forget_before || waiting.forget_after;
            let replaced = std::mem::replace(
                waiting,
                Waiting {
                    revision,
                    job,
                    forget_before,
                    forget_after: false,
                },
            );
            self.garbage.push(Box::new(replaced.job));
            return Ok(false);
        }
        if self.waiting.len() >= MAX_WAITING_LAYOUTS {
            return Err(LayoutWorkerError::Full);
        }
        self.waiting.insert(
            key.clone(),
            Waiting {
                revision,
                job,
                forget_before: false,
                forget_after: false,
            },
        );
        self.queue.push_back(key);
        Ok(true)
    }

    /// Keeps a finished job's result, unless a newer one of its key waits to be taken; the
    /// result not kept, for its caller to drop outside the lock.
    fn finish(&mut self, key: K, revision: u64, done: J::Done) -> Option<J::Done> {
        match self.done.iter_mut().find(|d| d.key == key) {
            Some(newer) if newer.revision > revision => Some(done),
            Some(older) => {
                older.revision = revision;
                Some(std::mem::replace(&mut older.result, done))
            }
            None => {
                self.done.push(LayoutDone {
                    key,
                    revision,
                    result: done,
                });
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::WindowSize;
    use crate::{
        Combination, Content, Decoration, FixedAdvance, Node, PointerState, Selection, Tree,
        WindowFacts,
    };

    fn input(width: u32) -> LayoutInput {
        let root = Node::boxed(1, vec![Node::new(2, Content::ClientArea)]);
        let tree = Tree::new(Decoration {
            root,
            ..Decoration::default()
        })
        .unwrap();
        let s = Selection::new(&tree, Combination(0), &PointerState::default());
        let size = WindowSize { width, height: 10 };
        LayoutInput::new(
            &tree,
            &s,
            &WindowFacts::default(),
            size,
            &FixedAdvance::default(),
        )
    }

    #[test]
    fn a_newer_request_of_a_key_takes_the_waiting_ones_place() {
        let mut state: State<i32, LayoutInput> = State::new();
        assert_eq!(state.enqueue(1, 1, input(10)), Ok(true));
        assert_eq!(state.enqueue(2, 1, input(20)), Ok(true));
        assert_eq!(state.enqueue(1, 2, input(30)), Ok(false));
        assert_eq!(state.queue, [1, 2]);
        assert_eq!(state.waiting[&1].revision, 2);
        assert_eq!(state.waiting[&1].job.window().width, 30);
        assert_eq!(
            state.garbage.len(),
            1,
            "the replaced request is dropped on the worker"
        );
    }

    #[test]
    fn at_most_so_many_keys_wait() {
        let mut state: State<usize, LayoutInput> = State::new();
        for key in 0..MAX_WAITING_LAYOUTS {
            assert_eq!(state.enqueue(key, 1, input(1)), Ok(true));
        }
        assert_eq!(
            state.enqueue(MAX_WAITING_LAYOUTS, 1, input(1)),
            Err(LayoutWorkerError::Full)
        );
        // A key that waits may still be replaced.
        assert_eq!(state.enqueue(0, 2, input(1)), Ok(false));
    }

    #[test]
    fn the_newest_result_of_a_key_is_kept() {
        let mut state: State<i32, LayoutInput> = State::new();
        let laid = |w| layout(&input(w));
        assert!(state.finish(1, 1, laid(10)).is_none());
        let replaced = state.finish(1, 3, laid(30));
        assert_eq!(replaced.map(|l| l.window().width), Some(10));
        let not_kept = state.finish(1, 2, laid(20));
        assert_eq!(not_kept.map(|l| l.window().width), Some(20));
        assert!(state.finish(2, 1, laid(5)).is_none());
        let kept: Vec<(i32, u64, u32)> = state
            .done
            .iter()
            .map(|d| (d.key, d.revision, d.result.window().width))
            .collect();
        assert_eq!(kept, [(1, 3, 30), (2, 1, 5)]);
    }

    /// A job that reads the name of the thread it runs on.
    struct ThreadName;

    impl LayoutJob for ThreadName {
        type Done = Option<String>;
        type Kept = ();
        type Held = ();
        type Note = std::convert::Infallible;

        fn run(self, _: &(), _: &mut ()) -> Option<String> {
            std::thread::current().name().map(str::to_owned)
        }

        fn apply(_: &mut (), note: Self::Note) {
            match note {}
        }
    }

    /// A worker of another job runs on a thread of the name it is given.
    #[test]
    fn a_worker_runs_on_a_thread_of_its_name() {
        let worker: LayoutWorker<i32, ThreadName> =
            LayoutWorker::spawn_named("koke-test-named").unwrap();
        worker.request(1, 1, ThreadName).unwrap();
        assert!(worker.wait(Duration::from_secs(10)));
        let done = worker.poll();
        assert_eq!(done[0].result.as_deref(), Some("koke-test-named"));
    }
}
