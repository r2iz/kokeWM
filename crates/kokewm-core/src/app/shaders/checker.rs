// SPDX-License-Identifier: GPL-3.0-or-later
//! The parent's checker (m7-plan 4.7): declared shaders are queued and checked on worker
//! threads, at most [`CHILDREN`] children at once; nothing runs on the main loop. The queue
//! holds at most [`QUEUE_SHADERS`] shaders and [`QUEUE_BYTES`] of words: past either, a
//! shader is not taken ([`Submitted::Budget`], which the app answers with
//! `DeclarationsRefused(SHADER, BUDGET)`: temporary, not remembered). Each result carries
//! its [`Ticket`] (the connection's generation and the key), so that the app drops those of
//! a connection that is gone. Once a child finds the tools missing, every later check is
//! refused the same without a child, for the rest of the session.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;

use super::protocol::{Mode, encode_request};
use super::reason::{Rejected, Rejection};
use super::recheck::{Outcome, recheck};
use super::run_child::ChildRun;
use super::source::{ShaderKey, ShaderSource};

/// The most children checking at once (freeze table 1.7).
pub(crate) const CHILDREN: usize = 2;
/// The most shaders waiting for a child.
pub(crate) const QUEUE_SHADERS: usize = 64;
/// The most bytes of words waiting for a child.
pub(crate) const QUEUE_BYTES: usize = 16 << 20;

/// Which declaration a check answers: the connection's generation and the shader's key.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Ticket {
    pub(crate) generation: u64,
    pub(crate) key: ShaderKey,
}

/// A shader to check.
#[derive(Clone, Debug)]
pub(crate) struct CheckJob {
    pub(crate) ticket: Ticket,
    pub(crate) source: ShaderSource,
    pub(crate) mode: Mode,
    /// The SHA-256 the checked words must have (a copy's), if any.
    pub(crate) expected: Option<[u8; 32]>,
}

/// A check's result.
#[derive(Clone, Debug)]
pub(crate) struct CheckResult {
    pub(crate) ticket: Ticket,
    pub(crate) outcome: Outcome,
}

/// Where results go (the app wakes its loop with them).
pub(crate) trait CheckSink: Send + Sync {
    fn deliver(&self, result: CheckResult);
}

/// Whether a shader was taken.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Submitted {
    /// Queued: its result will be delivered.
    Queued,
    /// The queue is full (shaders or bytes): not taken, not remembered.
    Budget,
}

/// The checker: its worker threads end once it is dropped, after their current child.
pub(crate) struct Checker {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    run: Box<dyn ChildRun>,
    sink: Box<dyn CheckSink>,
    no_tools: AtomicBool,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<CheckJob>,
    bytes: usize,
    stopped: bool,
}

impl Checker {
    /// Starts [`CHILDREN`] worker threads that run children with `run` and deliver to `sink`.
    pub(crate) fn start(run: impl ChildRun + 'static, sink: impl CheckSink + 'static) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::default(),
            wake: Condvar::new(),
            run: Box::new(run),
            sink: Box::new(sink),
            no_tools: AtomicBool::new(false),
        });
        let workers = (0..CHILDREN)
            .filter_map(|n| {
                let shared = Arc::clone(&shared);
                std::thread::Builder::new()
                    .name(format!("kokewm-spirv-{n}"))
                    .spawn(move || shared.work())
                    .map_err(|e| tracing::warn!(%e, "cannot start a shader checking thread"))
                    .ok()
            })
            .collect();
        Self { shared, workers }
    }

    /// The checker without tools (they were not found when it started): every check is refused
    /// as `NO_TOOLS` without a child.
    pub(crate) fn without_tools(self) -> Self {
        self.shared.no_tools.store(true, Ordering::Relaxed);
        self
    }

    /// Queues `job`, unless the queue is full.
    pub(crate) fn submit(&self, job: CheckJob) -> Submitted {
        let mut queue = self.shared.lock();
        let bytes = job.source.bytes();
        if queue.jobs.len() >= QUEUE_SHADERS || queue.bytes + bytes > QUEUE_BYTES {
            return Submitted::Budget;
        }
        queue.bytes += bytes;
        queue.jobs.push_back(job);
        self.shared.wake.notify_one();
        Submitted::Queued
    }

    /// Drops the waiting shaders of generations before `generation` (a connection that is
    /// gone): they are never checked nor answered.
    pub(crate) fn forget_before(&self, generation: u64) {
        let mut queue = self.shared.lock();
        queue.jobs.retain(|job| job.ticket.generation >= generation);
        queue.bytes = queue.jobs.iter().map(|job| job.source.bytes()).sum();
    }
}

impl Drop for Checker {
    fn drop(&mut self) {
        self.shared.lock().stopped = true;
        self.shared.wake.notify_all();
        // Each worker ends after its current child, which its deadline bounds.
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn work(&self) {
        while let Some(job) = self.next() {
            let outcome = self.check(&job);
            self.sink.deliver(CheckResult {
                ticket: job.ticket,
                outcome,
            });
        }
    }

    fn next(&self) -> Option<CheckJob> {
        let mut queue = self.lock();
        loop {
            if queue.stopped {
                return None;
            }
            if let Some(job) = queue.jobs.pop_front() {
                queue.bytes -= job.source.bytes();
                return Some(job);
            }
            queue = self
                .wake
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn check(&self, job: &CheckJob) -> Outcome {
        if self.no_tools.load(Ordering::Relaxed) {
            return Outcome::Rejected(Rejected::new(
                Rejection::NoTools,
                "spirv-opt or spirv-val was not found in this session",
            ));
        }
        let source = &job.source;
        let request = encode_request(job.mode, source.kind.number(), source.abi, &source.words);
        let outcome = recheck(source.kind, self.run.run(&request), job.expected);
        if outcome
            .rejected()
            .is_some_and(|r| r.reason == Rejection::NoTools)
        {
            self.no_tools.store(true, Ordering::Relaxed);
        }
        outcome
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::{
        CHILDREN, CheckJob, CheckResult, CheckSink, Checker, QUEUE_BYTES, QUEUE_SHADERS, Submitted,
        Ticket,
    };
    use crate::app::shaders::protocol::{Answer, Mode, Verdict, encode_answer};
    use crate::app::shaders::reason::{Rejected, Rejection};
    use crate::app::shaders::run_child::{ChildFailed, ChildRun};
    use crate::app::shaders::source::{ShaderKey, ShaderKind, ShaderSource};

    struct Channel(Mutex<Sender<CheckResult>>);

    impl CheckSink for Channel {
        fn deliver(&self, result: CheckResult) {
            let _ = self.0.lock().unwrap().send(result);
        }
    }

    /// A child that answers with `reason` after waiting for the gate, counting how many run
    /// at once.
    struct Gated {
        reason: Rejection,
        gate: Arc<Mutex<()>>,
        running: Arc<AtomicUsize>,
        most: Arc<AtomicUsize>,
        runs: Arc<AtomicUsize>,
    }

    impl ChildRun for Gated {
        fn run(&self, _: &[u8]) -> Result<Vec<u8>, ChildFailed> {
            let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(now, Ordering::SeqCst);
            self.runs.fetch_add(1, Ordering::SeqCst);
            drop(self.gate.lock().unwrap());
            std::thread::sleep(Duration::from_millis(5));
            self.running.fetch_sub(1, Ordering::SeqCst);
            Ok(encode_answer(&Answer {
                verdict: Verdict::Rejected(Rejected::new(self.reason, "")),
                peak_kib: 0,
            }))
        }
    }

    struct Fixture {
        checker: Checker,
        results: Receiver<CheckResult>,
        gate: Arc<Mutex<()>>,
        most: Arc<AtomicUsize>,
        runs: Arc<AtomicUsize>,
    }

    fn fixture(reason: Rejection) -> Fixture {
        let (send, results) = channel();
        let gate = Arc::new(Mutex::new(()));
        let most = Arc::new(AtomicUsize::new(0));
        let runs = Arc::new(AtomicUsize::new(0));
        let checker = Checker::start(
            Gated {
                reason,
                gate: Arc::clone(&gate),
                running: Arc::default(),
                most: Arc::clone(&most),
                runs: Arc::clone(&runs),
            },
            Channel(Mutex::new(send)),
        );
        Fixture {
            checker,
            results,
            gate,
            most,
            runs,
        }
    }

    fn job(generation: u64, n: u8, words: usize) -> CheckJob {
        CheckJob {
            ticket: Ticket {
                generation,
                key: ShaderKey([n; 32]),
            },
            source: ShaderSource {
                key: ShaderKey([n; 32]),
                abi: 1,
                kind: ShaderKind::WindowPlane,
                words: vec![0; words].into(),
            },
            mode: Mode::Normalize,
            expected: None,
        }
    }

    fn receive(results: &Receiver<CheckResult>) -> CheckResult {
        results
            .recv_timeout(Duration::from_secs(10))
            .expect("a result")
    }

    #[test]
    fn at_most_two_children_run_at_once_and_every_job_is_answered_by_its_ticket() {
        let f = fixture(Rejection::Limit);
        let held = f.gate.lock().unwrap();
        for n in 0..10 {
            assert_eq!(f.checker.submit(job(1, n, 8)), Submitted::Queued);
        }
        std::thread::sleep(Duration::from_millis(50));
        drop(held);
        let mut tickets: Vec<u8> = (0..10)
            .map(|_| receive(&f.results).ticket.key.0[0])
            .collect();
        tickets.sort_unstable();
        assert_eq!(tickets, (0..10).collect::<Vec<_>>());
        assert_eq!(f.most.load(Ordering::SeqCst), CHILDREN);
    }

    #[test]
    fn a_full_queue_refuses_by_count_and_by_bytes() {
        let f = fixture(Rejection::Limit);
        let held = f.gate.lock().unwrap();
        // The workers take one job each and wait at the gate; then the queue fills.
        for n in 0..CHILDREN as u8 {
            f.checker.submit(job(1, n, 1));
        }
        while f.runs.load(Ordering::SeqCst) < CHILDREN {
            std::thread::sleep(Duration::from_millis(1));
        }
        for n in 0..QUEUE_SHADERS {
            assert_eq!(
                f.checker.submit(job(1, n as u8, 1)),
                Submitted::Queued,
                "{n}"
            );
        }
        assert_eq!(f.checker.submit(job(1, 200, 1)), Submitted::Budget);
        f.checker.forget_before(2);
        assert_eq!(
            f.checker.submit(job(2, 0, QUEUE_BYTES / 4)),
            Submitted::Queued,
            "the generation's own bytes"
        );
        assert_eq!(
            f.checker.submit(job(2, 1, 1)),
            Submitted::Budget,
            "past 16 MiB"
        );
        drop(held);
    }

    #[test]
    fn waiting_jobs_of_a_gone_connection_are_dropped() {
        let f = fixture(Rejection::Limit);
        let held = f.gate.lock().unwrap();
        for n in 0..CHILDREN as u8 + 3 {
            f.checker.submit(job(1, n, 1));
        }
        while f.runs.load(Ordering::SeqCst) < CHILDREN {
            std::thread::sleep(Duration::from_millis(1));
        }
        f.checker.forget_before(2);
        f.checker.submit(job(2, 50, 1));
        drop(held);
        let mut seen = Vec::new();
        for _ in 0..CHILDREN + 1 {
            seen.push(receive(&f.results).ticket);
        }
        assert!(f.results.recv_timeout(Duration::from_millis(200)).is_err());
        assert_eq!(seen.iter().filter(|t| t.generation == 1).count(), CHILDREN);
        assert!(seen.contains(&Ticket {
            generation: 2,
            key: ShaderKey([50; 32])
        }));
    }

    #[test]
    fn missing_tools_are_remembered_for_the_session_without_another_child() {
        let f = fixture(Rejection::NoTools);
        f.checker.submit(job(1, 0, 1));
        let first = receive(&f.results);
        assert_eq!(first.outcome.rejected().unwrap().reason, Rejection::NoTools);
        f.checker.submit(job(1, 1, 1));
        let second = receive(&f.results);
        assert_eq!(
            second.outcome.rejected().unwrap().reason,
            Rejection::NoTools
        );
        assert_eq!(f.runs.load(Ordering::SeqCst), 1, "no second child");
    }

    /// J-7223: a checker whose tools were not found refuses every shader as NO_TOOLS without
    /// a child.
    #[test]
    fn a_checker_without_tools_refuses_without_a_child() {
        let mut f = fixture(Rejection::Loop);
        f.checker = std::mem::replace(
            &mut f.checker,
            Checker::start(
                Gated {
                    reason: Rejection::Loop,
                    gate: Arc::default(),
                    running: Arc::default(),
                    most: Arc::default(),
                    runs: Arc::default(),
                },
                Channel(Mutex::new(channel().0)),
            ),
        )
        .without_tools();
        f.checker.submit(job(1, 1, 4));
        let result = f.results.recv_timeout(Duration::from_secs(5)).unwrap();
        let rejected = result.outcome.rejected().expect("refused").clone();
        assert_eq!(rejected.reason, Rejection::NoTools);
        assert_eq!(f.runs.load(Ordering::SeqCst), 0, "no child");
    }
}
