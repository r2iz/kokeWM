// SPDX-License-Identifier: GPL-3.0-or-later
//! Counting live resources per kind, for leak detection by baseline comparison.
//!
//! ```
//! use koke_resource::census::{Census, CensusKey};
//!
//! const SURFACES: CensusKey = CensusKey::new("surfaces");
//!
//! let census = Census::default();
//! let base = census.snapshot();
//! let surface = census.track(SURFACES);
//! assert_eq!(census.snapshot().count(SURFACES), 1);
//! drop(surface);
//! assert_eq!(census.snapshot(), base);
//! ```
use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

/// The kind of a counted resource. Users define their own keys as constants.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CensusKey(&'static str);

impl CensusKey {
    /// A key named `name`. Keys with equal names are the same key.
    pub const fn new(name: &'static str) -> Self {
        CensusKey(name)
    }

    /// The key's name.
    pub const fn name(self) -> &'static str {
        self.0
    }
}

/// The live tally of one kind. Only [`Ledger`] touches it, under its gate.
#[derive(Default)]
struct Counter {
    count: AtomicU64,
    bytes: AtomicU64,
}

impl Counter {
    fn tally(&self) -> Tally {
        let count = self.count.load(Ordering::Relaxed);
        #[cfg(test)]
        tests::pause_here(tests::Pause::MidRead);
        Tally {
            count,
            bytes: self.bytes.load(Ordering::Relaxed),
        }
    }
}

/// The counters of every kind, plus the gate that makes snapshots point-in-time.
///
/// Counter updates hold the gate for writing and snapshots hold it for reading, so a
/// snapshot never sees half of an update. The gate, not the atomics' ordering,
/// synchronizes the counters. Releasing never takes the key map lock.
#[derive(Default)]
struct Ledger {
    counters: Mutex<BTreeMap<CensusKey, Arc<Counter>>>,
    gate: RwLock<()>,
}

impl Ledger {
    fn counter(&self, key: CensusKey) -> Arc<Counter> {
        Arc::clone(
            self.counters
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(key)
                .or_default(),
        )
    }

    fn admit(&self, counter: &Counter, bytes: u64) {
        self.update(counter, |tally| tally.plus_one(bytes));
    }

    fn release(&self, counter: &Counter, bytes: u64) {
        self.update(counter, |tally| tally.minus_one(bytes));
    }

    /// Moves one resource of `bytes` bytes from `from` to `to`, excluding snapshots
    /// throughout, so that none sees it in both kinds or in neither. The admission comes
    /// first: if it overflows, nothing has changed.
    fn transfer(&self, from: &Counter, to: &Counter, bytes: u64) {
        let _gate = self.gate.write().unwrap_or_else(PoisonError::into_inner);
        Self::apply(to, |tally| tally.plus_one(bytes));
        #[cfg(test)]
        tests::pause_here(tests::Pause::BetweenKinds);
        Self::apply(from, |tally| tally.minus_one(bytes));
    }

    /// Replaces the tally of `counter` with `change` of it, excluding snapshots throughout.
    fn update(&self, counter: &Counter, change: impl FnOnce(Tally) -> Tally) {
        let _gate = self.gate.write().unwrap_or_else(PoisonError::into_inner);
        Self::apply(counter, change);
    }

    /// The update itself, in two stores; the caller holds the gate for writing.
    fn apply(counter: &Counter, change: impl FnOnce(Tally) -> Tally) {
        let next = change(counter.tally());
        counter.count.store(next.count, Ordering::Relaxed);
        #[cfg(test)]
        tests::pause_here(tests::Pause::MidUpdate);
        counter.bytes.store(next.bytes, Ordering::Relaxed);
    }

    fn snapshot(&self) -> CensusSnapshot {
        let counters = self.counters.lock().unwrap_or_else(PoisonError::into_inner);
        let _gate = self.gate.read().unwrap_or_else(PoisonError::into_inner);
        CensusSnapshot::of(&counters)
    }
}

/// A shared ledger of live resources.
///
/// Clones share the same ledger. The ledger only counts; it never owns the resources.
///
/// Per kind, the live count and byte total are `u64`. Exceeding that range is an
/// invariant violation and panics.
#[derive(Clone, Default)]
pub struct Census {
    ledger: Arc<Ledger>,
}

impl Census {
    /// Counts one resource of kind `key` until the returned handle is dropped.
    ///
    /// # Panics
    ///
    /// If the live count of `key` would exceed `u64::MAX`.
    pub fn track(&self, key: CensusKey) -> Tracked {
        self.track_bytes(key, 0)
    }

    /// Counts one resource of kind `key` holding `bytes` bytes until the returned handle is dropped.
    ///
    /// # Panics
    ///
    /// If the live count or byte total of `key` would exceed `u64::MAX`.
    pub fn track_bytes(&self, key: CensusKey, bytes: u64) -> Tracked {
        let counter = self.ledger.counter(key);
        self.ledger.admit(&counter, bytes);
        Tracked {
            key,
            bytes,
            ledger: Arc::clone(&self.ledger),
            counter,
        }
    }

    /// The counts at one moment: no track or drop is ever half-visible, even when
    /// other threads track or drop concurrently.
    pub fn snapshot(&self) -> CensusSnapshot {
        self.ledger.snapshot()
    }
}

impl fmt::Debug for Census {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Census").field(&self.snapshot()).finish()
    }
}

/// Keeps one resource counted in a [`Census`] while alive.
///
/// Dropping it uncounts the resource without locking the ledger's key map; it only
/// briefly excludes concurrent snapshots.
#[must_use = "the resource is uncounted as soon as this handle is dropped"]
pub struct Tracked {
    key: CensusKey,
    bytes: u64,
    ledger: Arc<Ledger>,
    counter: Arc<Counter>,
}

impl fmt::Debug for Tracked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tracked")
            .field("key", &self.key)
            .field("bytes", &self.bytes)
            .finish()
    }
}

impl Tracked {
    /// Counts the resource as kind `key` from now on, with the same bytes. No snapshot sees
    /// it in both kinds or in neither. A move to its own kind changes nothing.
    ///
    /// # Panics
    ///
    /// If the live count or byte total of another `key` would exceed `u64::MAX`; the
    /// resource then stays counted as its old kind.
    pub fn move_to(&mut self, key: CensusKey) {
        if key == self.key {
            return;
        }
        let to = self.ledger.counter(key);
        self.ledger.transfer(&self.counter, &to, self.bytes);
        self.key = key;
        self.counter = to;
    }
}

impl Drop for Tracked {
    fn drop(&mut self) {
        self.ledger.release(&self.counter, self.bytes);
    }
}

/// The amount of one kind of resource.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// Number of live resources.
    pub count: u64,
    /// Total bytes held by them.
    pub bytes: u64,
}

impl Tally {
    /// The tally with one more resource of `bytes` bytes.
    fn plus_one(self, bytes: u64) -> Self {
        Tally {
            count: self.count.checked_add(1).expect("census count overflow"),
            bytes: self
                .bytes
                .checked_add(bytes)
                .expect("census bytes overflow"),
        }
    }

    /// The tally with one resource of `bytes` bytes less.
    fn minus_one(self, bytes: u64) -> Self {
        Tally {
            count: self.count.checked_sub(1).expect("census count underflow"),
            bytes: self
                .bytes
                .checked_sub(bytes)
                .expect("census bytes underflow"),
        }
    }
}

/// Counts at one moment.
///
/// A kind with nothing live is the same as a kind never tracked, for lookups,
/// equality and `Debug` alike.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CensusSnapshot {
    tallies: BTreeMap<CensusKey, Tally>,
}

impl CensusSnapshot {
    /// The current tallies of `counters`; the caller holds the ledger's gate.
    fn of(counters: &BTreeMap<CensusKey, Arc<Counter>>) -> Self {
        let tallies = counters
            .iter()
            .map(|(&key, counter)| (key, counter.tally()))
            .filter(|(_, tally)| *tally != Tally::default())
            .collect();
        CensusSnapshot { tallies }
    }

    /// Number of live resources of kind `key`.
    pub fn count(&self, key: CensusKey) -> u64 {
        self.tally(key).count
    }

    /// Bytes held by live resources of kind `key`.
    pub fn bytes(&self, key: CensusKey) -> u64 {
        self.tally(key).bytes
    }

    /// Kinds with live resources, in name order.
    pub fn iter(&self) -> impl Iterator<Item = (CensusKey, Tally)> + '_ {
        self.tallies.iter().map(|(&key, &tally)| (key, tally))
    }

    /// The kinds whose tally differs between `self` and `later`, in name order.
    pub fn diff(&self, later: &CensusSnapshot) -> CensusDiff {
        let mut keys: Vec<CensusKey> = self
            .tallies
            .keys()
            .chain(later.tallies.keys())
            .copied()
            .collect();
        keys.sort_unstable();
        keys.dedup();
        let changes = keys
            .into_iter()
            .map(|key| CensusChange {
                key,
                before: self.tally(key),
                after: later.tally(key),
            })
            .filter(|change| change.before != change.after)
            .collect();
        CensusDiff { changes }
    }

    fn tally(&self, key: CensusKey) -> Tally {
        self.tallies.get(&key).copied().unwrap_or_default()
    }
}

/// The change of one kind between two snapshots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CensusChange {
    /// The kind that changed.
    pub key: CensusKey,
    /// Its tally in the earlier snapshot.
    pub before: Tally,
    /// Its tally in the later snapshot.
    pub after: Tally,
}

impl fmt::Display for CensusChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: count {} -> {}, bytes {} -> {}",
            self.key.name(),
            self.before.count,
            self.after.count,
            self.before.bytes,
            self.after.bytes
        )
    }
}

/// The changed kinds between two snapshots, in name order.
///
/// `Display` prints one line per changed kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CensusDiff {
    changes: Vec<CensusChange>,
}

impl CensusDiff {
    /// True if nothing changed.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// The changes in name order.
    pub fn changes(&self) -> &[CensusChange] {
        &self.changes
    }
}

impl fmt::Display for CensusDiff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, change) in self.changes.iter().enumerate() {
            if i > 0 {
                f.write_str("\n")?;
            }
            write!(f, "{change}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    //! The two halves of the snapshot guarantee, each at the one interleaving that would
    //! break it: a snapshot in the middle of an update (between its two stores), and an
    //! update in the middle of a snapshot (between the two loads of a tally). A move between
    //! kinds is one update of both. A test stops one thread at a pause point and probes from
    //! another without blocking.

    use std::cell::RefCell;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{TryLockError, TryLockResult};
    use std::thread;
    use std::time::Duration;

    use super::*;

    const BUFFERS: CensusKey = CensusKey::new("buffers");
    const IDLE_BUFFERS: CensusKey = CensusKey::new("idle buffers");
    /// A hang guard only: a stopped thread reaches its pause point at once.
    const STEP_TIMEOUT: Duration = Duration::from_secs(10);

    /// Where a thread can be stopped.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum Pause {
        /// Between the count and the bytes stores of an update.
        MidUpdate,
        /// Between the count and the bytes loads of a tally.
        MidRead,
        /// Between the admission to the new kind and the release of the old one in a move.
        BetweenKinds,
    }

    /// The pause point a test set for one thread, and what the thread does there.
    struct Stop {
        at: Pause,
        wait: Box<dyn Fn()>,
    }

    thread_local! {
        static STOP: RefCell<Option<Stop>> = const { RefCell::new(None) };
    }

    /// Stops the current thread if a test asked it to stop at `point`.
    pub(super) fn pause_here(point: Pause) {
        STOP.with_borrow(|stop| {
            if let Some(stop) = stop
                && stop.at == point
            {
                (stop.wait)();
            }
        });
    }

    /// Makes the current thread stop at every `point`: it tells `paused`, then waits for
    /// `resume` (or for its sender to be dropped, as a failed assertion does).
    fn stop_at(point: Pause, paused: Sender<()>, resume: Receiver<()>) {
        STOP.set(Some(Stop {
            at: point,
            wait: Box::new(move || {
                let _ = paused.send(());
                let _ = resume.recv();
            }),
        }));
    }

    fn wait_for(paused: &Receiver<()>, what: &str) {
        paused
            .recv_timeout(STEP_TIMEOUT)
            .unwrap_or_else(|e| panic!("{what} did not reach its pause point: {e}"));
    }

    /// The guard of a `try_read` / `try_write`, or `None` where taking it would wait.
    fn without_waiting<G>(lock: TryLockResult<G>) -> Option<G> {
        match lock {
            Ok(gate) => Some(gate),
            Err(TryLockError::Poisoned(gate)) => Some(gate.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    impl Ledger {
        /// [`Ledger::snapshot`], but `None` where it would wait for the gate.
        fn try_snapshot(&self) -> Option<CensusSnapshot> {
            let counters = self.counters.lock().unwrap_or_else(PoisonError::into_inner);
            let _gate = without_waiting(self.gate.try_read())?;
            Some(CensusSnapshot::of(&counters))
        }

        /// [`Ledger::update`], but `false` (and no change) where it would wait for the gate.
        fn try_update(&self, counter: &Counter, change: impl FnOnce(Tally) -> Tally) -> bool {
            without_waiting(self.gate.try_write())
                .map(|_gate| Self::apply(counter, change))
                .is_some()
        }
    }

    fn buffers(count: u64, bytes: u64) -> CensusSnapshot {
        CensusSnapshot {
            tallies: BTreeMap::from([(BUFFERS, Tally { count, bytes })]),
        }
    }

    /// A snapshot taken while a track or a drop is half done may wait or see the state
    /// before it, never the count of the update without its bytes.
    #[test]
    fn a_snapshot_never_sees_half_an_update() {
        let census = Census::default();
        let (paused_tx, paused) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();

        thread::scope(|scope| {
            // Dropped with the closure when an assertion fails, which lets the writer finish.
            let resume = resume_tx;
            let writer = scope.spawn(|| {
                stop_at(Pause::MidUpdate, paused_tx, resume_rx);
                drop(census.track_bytes(BUFFERS, 7));
            });
            for (step, before) in [
                ("track", CensusSnapshot::default()),
                ("drop", buffers(1, 7)),
            ] {
                wait_for(&paused, step);
                let seen = census.ledger.try_snapshot();
                assert!(
                    seen.is_none() || seen.as_ref() == Some(&before),
                    "a snapshot in the middle of the {step} saw {seen:?}"
                );
                resume
                    .send(())
                    .expect("the writer waits at its pause point");
            }
            writer.join().expect("the writer finishes");
        });

        assert_eq!(census.snapshot(), CensusSnapshot::default());
    }

    /// An update cannot land between the two loads of a snapshot's tally: it waits, so the
    /// snapshot sees the state before it.
    #[test]
    fn an_update_never_lands_in_the_middle_of_a_snapshot() {
        let census = Census::default();
        let held = census.track_bytes(BUFFERS, 7);
        let (paused_tx, paused) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();

        let (seen, updated) = thread::scope(|scope| {
            let resume = resume_tx;
            let reader = scope.spawn(|| {
                stop_at(Pause::MidRead, paused_tx, resume_rx);
                census.snapshot()
            });
            wait_for(&paused, "the snapshot");
            let updated = census.ledger.try_update(&held.counter, |t| Tally {
                count: t.count + 1,
                bytes: t.bytes + 7,
            });
            resume
                .send(())
                .expect("the reader waits at its pause point");
            (reader.join().expect("the reader finishes"), updated)
        });

        let after = if updated {
            buffers(2, 14)
        } else {
            buffers(1, 7)
        };
        assert_eq!(
            census.snapshot(),
            after,
            "the probe's update is whole or absent"
        );
        assert!(
            seen == buffers(1, 7) || seen == after,
            "the update landed in the middle of the snapshot: {seen:?}"
        );
        drop(held);
    }

    /// A snapshot taken in the middle of a move sees the resource in one kind, never in both
    /// or in neither (C1-05).
    #[test]
    fn a_snapshot_never_sees_a_moved_resource_in_both_kinds() {
        let census = Census::default();
        let mut held = census.track_bytes(BUFFERS, 7);
        let before = buffers(1, 7);
        let after = CensusSnapshot {
            tallies: BTreeMap::from([(IDLE_BUFFERS, Tally { count: 1, bytes: 7 })]),
        };
        let (paused_tx, paused) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();

        thread::scope(|scope| {
            let resume = resume_tx;
            let mover = scope.spawn(|| {
                stop_at(Pause::BetweenKinds, paused_tx, resume_rx);
                held.move_to(IDLE_BUFFERS);
                held
            });
            wait_for(&paused, "the move");
            let seen = census.ledger.try_snapshot();
            assert!(
                seen.is_none() || seen.as_ref() == Some(&before) || seen.as_ref() == Some(&after),
                "a snapshot in the middle of the move saw {seen:?}"
            );
            resume.send(()).expect("the mover waits at its pause point");
            let held = mover.join().expect("the mover finishes");
            assert_eq!(census.snapshot(), after);
            drop(held);
        });

        assert_eq!(census.snapshot(), CensusSnapshot::default());
    }
}
