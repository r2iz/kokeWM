// SPDX-License-Identifier: GPL-3.0-or-later
//! The making of users' pipeline blobs (m7-plan 4.7, J-5560): one thread runs one pipeline
//! helper at a time for a queue of at most [`QUEUE`] pipelines; past it a pipeline is not
//! taken ([`Submitted::Full`]: the caller stays on the previous generation's pipeline or its
//! fallback and asks again when it needs it). Nothing runs on the main loop: the thread
//! reads the blob store and the budget records, runs the helper and delivers each result.
//!
//! For each pipeline: a blob kept for it (in memory or in the state directory) is
//! delivered without a helper; words recorded past the budget on this driver are refused
//! as `COMPILE_BUDGET` without a helper (J-5507: not tried at every start); otherwise a
//! helper compiles it. A helper past its memory, CPU time, wall time or answer size, or
//! killed by its CPU limit, or whose driver ran out of memory, or whose blob would pass the
//! shader's cap, is `COMPILE_BUDGET`, recorded on disk; one killed by another signal (a
//! crash) or failing otherwise is `DRIVER` (kept for the session only). A helper that fails
//! (`COMPILE_BUDGET` or `DRIVER`) while kokeWM records a device loss or switches its
//! renderer's generation ([`MadeSink::losses`] moved during the run: a GPU reset may have
//! been its cause) is a transient `DRIVER`: recorded nowhere, and tried again the next time
//! the pipeline is needed (the user's question B4 as its recommendation settles it, source A).

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use koke_gpu::CacheIdentity;
use koke_render::UserPipelineKey;

use super::compile_budget::CompileBudget;
use super::pipeline_protocol::{self, Outcome, encode_request};
use super::pipeline_run::{HelperFailed, HelperRun};
use super::pipeline_store::PipelineStore;
use super::reason::{Rejected, Rejection};
use super::source::ShaderKind;

/// The most pipelines waiting for the helper.
pub(crate) const QUEUE: usize = 16;
/// The most bytes of a helper's answer: the shader's cap and the answer's head and log.
const MAX_ANSWER: usize = super::pipeline_store::PER_SHADER + (64 << 10);

/// `SIGXCPU`: the helper's own CPU time limit. Not `SIGKILL`: the soft limit's SIGXCPU ends
/// the helper before its hard limit, and kokeWM's own kills are [`HelperFailed::Over`], so a
/// SIGKILL comes from outside (the kernel's OOM killer, say) and is no reason to refuse the
/// shader on this driver for good.
const LIMIT_SIGNALS: [i32; 1] = [24];

/// A pipeline to make: its key (the checked words' SHA-256 among it), its shader's kind and
/// checked words, and the render node of the device it is for.
#[derive(Clone, Debug)]
pub(crate) struct MakeJob {
    pub(crate) key: UserPipelineKey,
    pub(crate) kind: ShaderKind,
    pub(crate) words: Arc<[u32]>,
    pub(crate) node: u64,
    /// Made by the helper even if a blob is kept for it (the worker found it lacking).
    pub(crate) fresh: bool,
}

/// What became of a pipeline.
#[derive(Clone, Debug)]
pub(crate) enum Made {
    /// Its blob, kept in the store.
    Blob(Arc<[u8]>),
    /// Refused: the shader's `ShaderRejected` (by its original key, which the caller holds).
    Rejected(Rejected),
}

/// Where results go (the app wakes its loop with them), and what the app recorded of the
/// device meanwhile.
pub(crate) trait MadeSink: Send + Sync {
    fn deliver(&self, key: UserPipelineKey, made: Made);

    /// The device losses and renderer generation switches the app recorded so far: a helper
    /// failure while it moved is transient (the module documentation).
    fn losses(&self) -> u64 {
        0
    }
}

/// Whether a pipeline was taken.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Submitted {
    /// Queued: its result will be delivered.
    Queued,
    /// The queue is full: not taken; ask again when it is needed.
    Full,
}

/// How long the maker's drop waits for its thread (CX16-6): long enough for a stopped
/// helper to be killed and reaped (its run sees the stop within its watch); a thread stuck
/// past it (in the store's disk I/O on a stalled file system) is left to end on its own.
const DROP_WAIT: Duration = Duration::from_millis(200);

/// The maker: its thread ends once it is dropped, after its current helper.
pub(crate) struct PipelineMaker {
    shared: Arc<Shared>,
    worker: Option<(JoinHandle<()>, Receiver<()>)>,
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    run: Box<dyn HelperRun>,
    sink: Box<dyn MadeSink>,
    store: Arc<Mutex<PipelineStore>>,
    budget: CompileBudget,
    driver: CacheIdentity,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<MakeJob>,
    stopped: bool,
}

impl PipelineMaker {
    /// Starts the thread, which runs helpers with `run`, keeps blobs in `store` and the
    /// budget's records in `budget` (for blobs of `driver`), and delivers to `sink`.
    pub(crate) fn start(
        run: impl HelperRun + 'static,
        store: Arc<Mutex<PipelineStore>>,
        budget: CompileBudget,
        driver: CacheIdentity,
        sink: impl MadeSink + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::default(),
            wake: Condvar::new(),
            run: Box::new(run),
            sink: Box::new(sink),
            store,
            budget,
            driver,
        });
        let worker = {
            let shared = Arc::clone(&shared);
            let (ended, ending) = std::sync::mpsc::channel::<()>();
            std::thread::Builder::new()
                .name("kokewm-pipeline-helper".into())
                .spawn(move || {
                    // Dropped as the thread ends: the maker's drop hears it.
                    let _ended = ended;
                    shared.work();
                })
                .map_err(|e| tracing::warn!(%e, "cannot start the pipeline helper thread"))
                .ok()
                .map(|handle| (handle, ending))
        };
        Self { shared, worker }
    }

    /// Queues `job`, unless the queue is full or the job is queued already.
    pub(crate) fn submit(&self, job: MakeJob) -> Submitted {
        let mut queue = self.shared.lock();
        if queue.jobs.iter().any(|j| j.key == job.key) {
            return Submitted::Queued;
        }
        if queue.jobs.len() >= QUEUE {
            return Submitted::Full;
        }
        queue.jobs.push_back(job);
        self.shared.wake.notify_one();
        Submitted::Queued
    }
}

impl Drop for PipelineMaker {
    fn drop(&mut self) {
        self.shared.lock().stopped = true;
        self.shared.wake.notify_all();
        // The helper that runs is stopped first: the caller (the main thread) does not wait
        // for its wall time (J-7288 (2)).
        self.shared.run.stop();
        // The thread ends after its current helper, which the stop ends at once; the main
        // thread waits no longer than DROP_WAIT for it.
        if let Some((worker, ending)) = self.worker.take() {
            match ending.recv_timeout(DROP_WAIT) {
                Err(RecvTimeoutError::Disconnected) => {
                    let _ = worker.join();
                }
                Ok(()) | Err(RecvTimeoutError::Timeout) => {
                    tracing::warn!("the pipeline helper thread is busy: it is left to end alone");
                }
            }
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn store(&self) -> MutexGuard<'_, PipelineStore> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn work(&self) {
        while let Some(job) = self.next() {
            let made = self.make(&job);
            if self.lock().stopped {
                // A run the maker's drop stopped: nobody waits for it.
                return;
            }
            self.sink.deliver(job.key, made);
        }
    }

    fn next(&self) -> Option<MakeJob> {
        let mut queue = self.lock();
        loop {
            if queue.stopped {
                return None;
            }
            if let Some(job) = queue.jobs.pop_front() {
                return Some(job);
            }
            queue = self
                .wake
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn make(&self, job: &MakeJob) -> Made {
        if !job.fresh
            && let Some(blob) = self.store().get(&job.key)
        {
            return Made::Blob(blob);
        }
        if self.budget.is_over(&job.key.words, &self.driver) {
            return Made::Rejected(Rejected::new(
                Rejection::CompileBudget,
                "its pipeline ran out of the helper's budget on this driver before",
            ));
        }
        let request = encode_request(job.node, &job.key, job.kind.number(), &job.words);
        let losses = self.sink.losses();
        let ran = self.run.run(&request, MAX_ANSWER);
        let across_a_loss = self.sink.losses() != losses;
        let blob = self
            .verdict(ran)
            .map_err(|rejected| match rejected.reason {
                Rejection::CompileBudget | Rejection::Driver if across_a_loss => {
                    Rejected::transient(
                        Rejection::Driver,
                        format!("the helper failed across a device loss: {}", rejected.log),
                    )
                }
                _ => rejected,
            })
            .and_then(|data| {
                self.store()
                    .put(job.key, data)
                    .map_err(|over| Rejected::new(Rejection::CompileBudget, over.to_string()))
            });
        match blob {
            Ok(blob) => Made::Blob(blob),
            Err(rejected) => {
                if rejected.reason == Rejection::CompileBudget && !rejected.transient {
                    self.budget.remember(&job.key.words, &self.driver);
                }
                Made::Rejected(rejected)
            }
        }
    }

    /// What a helper's run means: its blob (still to be kept), or the refusal.
    fn verdict(&self, ran: Result<Vec<u8>, HelperFailed>) -> Result<Vec<u8>, Rejected> {
        let budget = |log: String| Rejected::new(Rejection::CompileBudget, log);
        let driver = |log: String| Rejected::new(Rejection::Driver, log);
        let bytes = match ran {
            Ok(bytes) => bytes,
            Err(e @ (HelperFailed::Over { .. } | HelperFailed::TooLong)) => {
                return Err(budget(e.to_string()));
            }
            Err(e @ HelperFailed::Signaled { signal, .. }) if LIMIT_SIGNALS.contains(&signal) => {
                return Err(budget(e.to_string()));
            }
            Err(HelperFailed::Stopped) => {
                return Err(Rejected::transient(Rejection::Driver, "stopped"));
            }
            Err(e) => return Err(driver(e.to_string())),
        };
        let answer = pipeline_protocol::decode_answer(&bytes).map_err(|e| driver(e.to_string()))?;
        match answer.outcome {
            Outcome::Blob(_) if answer.identity != self.driver => {
                Err(driver("the helper's device is not kokeWM's".into()))
            }
            Outcome::Blob(blob) => Ok(blob),
            Outcome::OutOfMemory => Err(budget(answer.log)),
            Outcome::Refused(n) => Err(Rejected::new(
                Rejection::from_number(n).unwrap_or(Rejection::Form),
                answer.log,
            )),
            Outcome::Failed => Err(driver(answer.log)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use koke_gpu::{Blend, CacheIdentity, ImageFormat};
    use koke_render::{UserPipelineKey, UserVertex};

    use super::{Made, MadeSink, MakeJob, PipelineMaker, QUEUE, Submitted};
    use crate::app::shaders::compile_budget::CompileBudget;
    use crate::app::shaders::pipeline_protocol::{Answer, Outcome, encode_answer};
    use crate::app::shaders::pipeline_run::{HelperFailed, HelperRun, Over};
    use crate::app::shaders::pipeline_store::PipelineStore;
    use crate::app::shaders::reason::Rejection;
    use crate::app::shaders::source::ShaderKind;

    fn driver() -> CacheIdentity {
        CacheIdentity {
            vendor_id: 0x8086,
            device_id: 0x56a0,
            driver_version: 7,
            uuid: [2; 16],
        }
    }

    fn key(n: u8) -> UserPipelineKey {
        UserPipelineKey {
            abi: 1,
            words: [n; 32],
            vertex: UserVertex::Plane,
            target: ImageFormat::Rgba16Float,
            blend: Blend::PremultipliedOver,
        }
    }

    fn job(n: u8) -> MakeJob {
        MakeJob {
            key: key(n),
            kind: ShaderKind::WindowPlane,
            words: vec![0x0723_0203].into(),
            node: 0,
            fresh: false,
        }
    }

    /// A helper that answers each request with the next of `runs`, after waiting for a
    /// go from the test if `gate` is given; counts its runs.
    struct Scripted {
        runs: Mutex<Vec<Result<Vec<u8>, HelperFailed>>>,
        ran: Arc<Mutex<usize>>,
        gate: Option<Mutex<Receiver<()>>>,
    }

    impl HelperRun for Scripted {
        fn run(&self, _: &[u8], _: usize) -> Result<Vec<u8>, HelperFailed> {
            if let Some(gate) = &self.gate {
                gate.lock().unwrap().recv().unwrap();
            }
            *self.ran.lock().unwrap() += 1;
            self.runs.lock().unwrap().remove(0)
        }
    }

    struct ToChannel(Mutex<Sender<(UserPipelineKey, Made)>>);

    impl MadeSink for ToChannel {
        fn deliver(&self, key: UserPipelineKey, made: Made) {
            let _ = self.0.lock().unwrap().send((key, made));
        }
    }

    fn blob_answer(blob: &[u8], identity: CacheIdentity) -> Vec<u8> {
        encode_answer(&Answer {
            outcome: Outcome::Blob(blob.to_vec()),
            peak_kib: 1,
            identity,
            log: String::new(),
        })
    }

    struct Setup {
        maker: PipelineMaker,
        made: Receiver<(UserPipelineKey, Made)>,
        ran: Arc<Mutex<usize>>,
        store: Arc<Mutex<PipelineStore>>,
    }

    fn setup(
        state: &std::path::Path,
        runs: Vec<Result<Vec<u8>, HelperFailed>>,
        gate: Option<Receiver<()>>,
    ) -> Setup {
        let (tx, made) = channel();
        let ran = Arc::new(Mutex::new(0));
        let store = Arc::new(Mutex::new(PipelineStore::new(Some(state), driver(), "b")));
        let maker = PipelineMaker::start(
            Scripted {
                runs: Mutex::new(runs),
                ran: Arc::clone(&ran),
                gate: gate.map(Mutex::new),
            },
            Arc::clone(&store),
            CompileBudget::new(Some(state)),
            driver(),
            ToChannel(Mutex::new(tx)),
        );
        Setup {
            maker,
            made,
            ran,
            store,
        }
    }

    fn next(made: &Receiver<(UserPipelineKey, Made)>) -> (UserPipelineKey, Made) {
        made.recv_timeout(Duration::from_secs(5)).expect("a result")
    }

    fn rejection(made: &Made) -> Rejection {
        match made {
            Made::Rejected(r) => r.reason,
            Made::Blob(_) => panic!("a blob"),
        }
    }

    #[test]
    fn a_helpers_blob_is_kept_and_not_made_again() {
        let state = tempfile::tempdir().unwrap();
        let s = setup(state.path(), vec![Ok(blob_answer(b"blob", driver()))], None);
        assert_eq!(s.maker.submit(job(1)), Submitted::Queued);
        let (key, made) = next(&s.made);
        assert_eq!(key, key_of(1));
        assert!(
            matches!(&made, Made::Blob(b) if &b[..] == b"blob"),
            "{made:?}"
        );
        assert_eq!(
            s.store.lock().unwrap().cached(&key_of(1)).as_deref(),
            Some(&b"blob"[..])
        );
        s.maker.submit(job(1));
        assert!(matches!(next(&s.made).1, Made::Blob(_)));
        assert_eq!(*s.ran.lock().unwrap(), 1, "the kept blob needs no helper");
    }

    fn key_of(n: u8) -> UserPipelineKey {
        key(n)
    }

    /// J-7274 as choice (d) settled it: a blob the worker found lacking (`NotInBlob`) is
    /// made again by the helper once, not handed back from the store.
    #[test]
    fn a_fresh_job_runs_the_helper_past_a_kept_blob_and_keeps_the_new_one() {
        let state = tempfile::tempdir().unwrap();
        let s = setup(
            state.path(),
            vec![
                Ok(blob_answer(b"old", driver())),
                Ok(blob_answer(b"new", driver())),
            ],
            None,
        );
        s.maker.submit(job(4));
        assert!(matches!(next(&s.made).1, Made::Blob(b) if &b[..] == b"old"));
        s.maker.submit(MakeJob {
            fresh: true,
            ..job(4)
        });
        assert!(matches!(next(&s.made).1, Made::Blob(b) if &b[..] == b"new"));
        assert_eq!(*s.ran.lock().unwrap(), 2);
        assert_eq!(
            s.store.lock().unwrap().cached(&key_of(4)).as_deref(),
            Some(&b"new"[..])
        );
    }

    /// J-7288 (2): dropping the maker stops the helper it runs at once (the main thread does
    /// not wait for the helper's wall time), and the stopped run's result is not delivered.
    #[test]
    fn dropping_the_maker_stops_its_running_helper_first() {
        struct Stoppable {
            started: Mutex<Sender<()>>,
            stopped: Arc<std::sync::atomic::AtomicBool>,
        }
        impl HelperRun for Stoppable {
            fn run(&self, _: &[u8], _: usize) -> Result<Vec<u8>, HelperFailed> {
                let _ = self.started.lock().unwrap().send(());
                while !self.stopped.load(std::sync::atomic::Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(HelperFailed::Stopped)
            }
            fn stop(&self) {
                self.stopped
                    .store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let state = tempfile::tempdir().unwrap();
        let (started, running) = channel();
        let (tx, made) = channel();
        let maker = PipelineMaker::start(
            Stoppable {
                started: Mutex::new(started),
                stopped: Arc::default(),
            },
            Arc::new(Mutex::new(PipelineStore::new(
                Some(state.path()),
                driver(),
                "b",
            ))),
            CompileBudget::new(Some(state.path())),
            driver(),
            ToChannel(Mutex::new(tx)),
        );
        maker.submit(job(5));
        running.recv_timeout(Duration::from_secs(5)).unwrap();
        use koke_time::Clock as _;
        let clock = crate::app::clock::MonotonicClock;
        let begun = clock.now();
        drop(maker);
        let took = clock.now().saturating_duration_since(begun);
        assert!(took < Duration::from_secs(2), "{took:?}");
        assert!(made.try_recv().is_err(), "nothing delivered");
    }

    /// CX16-6: a worker stuck past the helper (in the store's disk I/O on a stalled file
    /// system, say; here a run that ignores the stop) does not hold the main thread: the
    /// maker's drop returns within its deadline, and the worker ends on its own later.
    #[test]
    fn dropping_the_maker_does_not_wait_for_a_stuck_worker() {
        let state = tempfile::tempdir().unwrap();
        let (go, gate) = channel();
        let s = setup(
            state.path(),
            vec![Ok(blob_answer(b"late", driver()))],
            Some(gate),
        );
        s.maker.submit(job(6));
        // The worker waits for the gate: it is in its run.
        std::thread::sleep(Duration::from_millis(50));
        let (dropped, done) = channel();
        let maker = s.maker;
        std::thread::spawn(move || {
            drop(maker);
            let _ = dropped.send(());
        });
        assert!(
            done.recv_timeout(Duration::from_secs(1)).is_ok(),
            "the drop returns within a second"
        );
        go.send(()).unwrap();
        assert!(
            s.made.recv_timeout(Duration::from_millis(500)).is_err(),
            "the late result is not delivered"
        );
    }

    /// CP-M7-5 verify (CX16-6 with a real helper): a helper process that waits (a driver
    /// compile that takes long) is killed with its group when the maker is dropped, and the
    /// drop returns within its deadline, nothing left running.
    #[test]
    fn dropping_the_maker_kills_a_real_helper_that_waits() {
        let state = tempfile::tempdir().unwrap();
        let pid_file = state.path().join("pid");
        let script = format!("echo $$ > '{}'; exec sleep 30", pid_file.display());
        let helper = crate::app::shaders::pipeline_run::SpawnedHelper::new(
            std::ffi::OsStr::new("/bin/sh"),
            &[],
            crate::app::shaders::pipeline_helper::HelperLimits {
                rss_bytes: 64 << 20,
                cpu_seconds: 5,
                wall: Duration::from_secs(20),
            },
        )
        .with_args(&["sh", "-c", &script, "sh"]);
        let (tx, _made) = channel();
        let maker = PipelineMaker::start(
            helper,
            Arc::new(Mutex::new(PipelineStore::new(
                Some(state.path()),
                driver(),
                "b",
            ))),
            CompileBudget::new(Some(state.path())),
            driver(),
            ToChannel(Mutex::new(tx)),
        );
        maker.submit(job(9));
        let pid = (0..200)
            .find_map(|_| {
                let pid = std::fs::read_to_string(&pid_file)
                    .ok()
                    .and_then(|p| p.trim().parse::<i32>().ok());
                if pid.is_none() {
                    std::thread::sleep(Duration::from_millis(10));
                }
                pid
            })
            .expect("the helper started");
        let (dropped, done) = channel();
        std::thread::spawn(move || {
            drop(maker);
            let _ = dropped.send(());
        });
        assert!(
            done.recv_timeout(Duration::from_secs(1)).is_ok(),
            "the drop returns within a second"
        );
        assert!(
            crate::app::shaders::spawned::tests::gone_soon(pid),
            "the helper {pid} is gone"
        );
    }

    #[test]
    fn past_the_budget_is_remembered_across_starts_on_this_driver() {
        let state = tempfile::tempdir().unwrap();
        let s = setup(
            state.path(),
            vec![Err(HelperFailed::Over {
                over: Over::Memory,
                peak_kib: 2 << 20,
            })],
            None,
        );
        s.maker.submit(job(2));
        assert_eq!(rejection(&next(&s.made).1), Rejection::CompileBudget);
        drop(s);
        let s = setup(state.path(), vec![], None);
        s.maker.submit(job(2));
        assert_eq!(rejection(&next(&s.made).1), Rejection::CompileBudget);
        assert_eq!(*s.ran.lock().unwrap(), 0, "no helper at the next start");
    }

    /// B4 (the user's question as its recommendation settles it, source A): a helper that
    /// fails while the app records a device loss (or switches its renderer's generation) is a
    /// transient `DRIVER`, recorded neither on disk nor for the session, whatever its failure
    /// would be otherwise; the same failure with no loss during the run is held against the
    /// shader as before (`COMPILE_BUDGET` on disk).
    #[test]
    fn a_helper_failure_across_a_recorded_loss_is_transient_and_not_recorded() {
        use std::sync::atomic::{AtomicU64, Ordering};
        /// Whether a loss is recorded during the run, and how the run ends.
        type Run = (bool, Result<Vec<u8>, HelperFailed>);
        struct LossDuring {
            runs: Mutex<Vec<Run>>,
            losses: Arc<AtomicU64>,
        }
        impl HelperRun for LossDuring {
            fn run(&self, _: &[u8], _: usize) -> Result<Vec<u8>, HelperFailed> {
                let (lose, ran) = self.runs.lock().unwrap().remove(0);
                if lose {
                    self.losses.fetch_add(1, Ordering::SeqCst);
                }
                ran
            }
        }
        struct Counted {
            made: Mutex<Sender<(UserPipelineKey, Made)>>,
            losses: Arc<AtomicU64>,
        }
        impl MadeSink for Counted {
            fn deliver(&self, key: UserPipelineKey, made: Made) {
                let _ = self.made.lock().unwrap().send((key, made));
            }
            fn losses(&self) -> u64 {
                self.losses.load(Ordering::SeqCst)
            }
        }
        let over = || HelperFailed::Over {
            over: Over::Memory,
            peak_kib: 2 << 20,
        };
        let state = tempfile::tempdir().unwrap();
        let losses = Arc::new(AtomicU64::new(0));
        let (tx, made) = channel();
        let maker = PipelineMaker::start(
            LossDuring {
                runs: Mutex::new(vec![
                    (true, Err(over())),
                    (
                        true,
                        Err(HelperFailed::Signaled {
                            signal: 11,
                            log: String::new(),
                        }),
                    ),
                    (false, Err(over())),
                ]),
                losses: Arc::clone(&losses),
            },
            Arc::new(Mutex::new(PipelineStore::new(
                Some(state.path()),
                driver(),
                "b",
            ))),
            CompileBudget::new(Some(state.path())),
            driver(),
            Counted {
                made: Mutex::new(tx),
                losses,
            },
        );
        let budget = CompileBudget::new(Some(state.path()));
        for what in ["past its budget", "crashed"] {
            maker.submit(job(3));
            let (_, made) = next(&made);
            let Made::Rejected(rejected) = made else {
                panic!("{what}: a refusal, not {made:?}");
            };
            assert_eq!(rejected.reason, Rejection::Driver, "{what}");
            assert!(rejected.transient, "{what}: transient");
            assert!(
                !budget.is_over(&key(3).words, &driver()),
                "{what}: not recorded"
            );
        }
        maker.submit(job(3));
        let (_, made) = next(&made);
        assert_eq!(rejection(&made), Rejection::CompileBudget, "no loss");
        assert!(budget.is_over(&key(3).words, &driver()), "recorded");
    }

    #[test]
    fn each_end_of_a_helper_has_its_refusal() {
        let state = tempfile::tempdir().unwrap();
        let signaled = |signal| HelperFailed::Signaled {
            signal,
            log: String::new(),
        };
        let answer = |outcome| {
            Ok(encode_answer(&Answer {
                outcome,
                peak_kib: 0,
                identity: driver(),
                log: "log".into(),
            }))
        };
        let cases: Vec<(Result<Vec<u8>, HelperFailed>, Rejection)> = vec![
            (Err(signaled(24)), Rejection::CompileBudget),
            (Err(signaled(25)), Rejection::Driver),
            // SIGKILL is never the helper's own limit (its soft CPU limit's SIGXCPU ends it
            // first, and kokeWM's own kills are `Over`): an outside kill (the OOM killer's)
            // is not recorded on disk.
            (Err(signaled(9)), Rejection::Driver),
            (Err(signaled(11)), Rejection::Driver),
            (Err(signaled(6)), Rejection::Driver),
            (
                Err(HelperFailed::Over {
                    over: Over::Cpu,
                    peak_kib: 0,
                }),
                Rejection::CompileBudget,
            ),
            (
                Err(HelperFailed::Over {
                    over: Over::Wall,
                    peak_kib: 0,
                }),
                Rejection::CompileBudget,
            ),
            (
                Err(HelperFailed::Exited {
                    code: Some(2),
                    log: String::new(),
                }),
                Rejection::Driver,
            ),
            (Ok(b"garbage".to_vec()), Rejection::Driver),
            (answer(Outcome::OutOfMemory), Rejection::CompileBudget),
            (answer(Outcome::Failed), Rejection::Driver),
            (answer(Outcome::Refused(4)), Rejection::Limit),
            (
                Ok(blob_answer(
                    b"x",
                    CacheIdentity {
                        driver_version: 8,
                        ..driver()
                    },
                )),
                Rejection::Driver,
            ),
        ];
        let (runs, expected): (Vec<_>, Vec<_>) = cases.into_iter().unzip();
        let s = setup(state.path(), runs, None);
        for (n, want) in expected.into_iter().enumerate() {
            s.maker.submit(job(10 + n as u8));
            let (_, made) = next(&s.made);
            assert_eq!(rejection(&made), want, "case {n}");
        }
    }

    #[test]
    fn one_helper_at_a_time_and_at_most_sixteen_wait() {
        let state = tempfile::tempdir().unwrap();
        let (go, gate) = channel();
        let runs = (0..=QUEUE)
            .map(|_| Ok(blob_answer(b"b", driver())))
            .collect();
        let s = setup(state.path(), runs, Some(gate));
        assert_eq!(s.maker.submit(job(0)), Submitted::Queued);
        // The first is taken by the thread (and waits for its go); 16 more wait in the queue.
        std::thread::sleep(Duration::from_millis(100));
        for n in 1..=QUEUE as u8 {
            assert_eq!(s.maker.submit(job(n)), Submitted::Queued, "{n}");
        }
        assert_eq!(s.maker.submit(job(100)), Submitted::Full);
        assert_eq!(s.maker.submit(job(5)), Submitted::Queued, "queued already");
        for _ in 0..=QUEUE {
            go.send(()).unwrap();
            assert!(matches!(next(&s.made).1, Made::Blob(_)));
        }
        assert_eq!(*s.ran.lock().unwrap(), QUEUE + 1);
    }
}
