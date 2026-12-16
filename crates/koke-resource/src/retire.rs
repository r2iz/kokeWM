// SPDX-License-Identifier: GPL-3.0-or-later
//! Deferred release of items until the GPU work that uses them has completed (ADR-005).
//!
//! ```
//! use koke_resource::retire::{CompletionSource, GpuPoint, ManualCompletion, Retirement};
//!
//! let gpu = ManualCompletion::new();
//! let mut queue = Retirement::new();
//! queue.defer(GpuPoint::new(2), "vertex buffer");
//!
//! gpu.advance_to(GpuPoint::new(1));
//! assert!(queue.take_completed(gpu.completed()).is_empty());
//!
//! gpu.advance_to(GpuPoint::new(2));
//! assert_eq!(queue.take_completed(gpu.completed()), ["vertex buffer"]);
//! ```

/// A point on the GPU timeline: a value of the device's timeline semaphore.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GpuPoint(u64);

impl GpuPoint {
    /// The point before any submission; it is always complete.
    pub const ZERO: Self = Self(0);

    /// The point with timeline value `v`.
    pub const fn new(v: u64) -> Self {
        Self(v)
    }

    /// The timeline value.
    pub const fn get(self) -> u64 {
        self.0
    }

    /// The following point.
    ///
    /// # Panics
    /// If the timeline value overflows.
    pub fn next(self) -> Self {
        Self(self.0.checked_add(1).expect("GpuPoint overflow"))
    }
}

/// Reports the latest point known to be complete, without blocking.
pub trait CompletionSource {
    /// The latest completed point.
    fn completed(&self) -> GpuPoint;
}

/// A completion source that tests advance by hand.
#[derive(Debug)]
pub struct ManualCompletion {
    completed: std::cell::Cell<GpuPoint>,
}

impl ManualCompletion {
    /// A source at [`GpuPoint::ZERO`].
    pub fn new() -> Self {
        Self {
            completed: std::cell::Cell::new(GpuPoint::ZERO),
        }
    }

    /// Marks every point up to `p` complete.
    ///
    /// # Panics
    /// If `p` is before the current completed point.
    pub fn advance_to(&self, p: GpuPoint) {
        let current = self.completed.get();
        assert!(
            p >= current,
            "completion moved backwards from {current:?} to {p:?}"
        );
        self.completed.set(p);
    }
}

impl Default for ManualCompletion {
    fn default() -> Self {
        Self::new()
    }
}

impl CompletionSource for ManualCompletion {
    fn completed(&self) -> GpuPoint {
        self.completed.get()
    }
}

/// Items waiting for GPU points. Items may be deferred in any order of their points.
#[derive(Debug)]
pub struct Retirement<G> {
    pending: Vec<(GpuPoint, G)>,
}

impl<G> Retirement<G> {
    /// An empty queue.
    pub fn new() -> Self {
        Self {
            pending: Vec::new(),
        }
    }

    /// Holds `item` until `until` is complete.
    pub fn defer(&mut self, until: GpuPoint, item: G) {
        self.pending.push((until, item));
    }

    /// Removes and returns the items whose point is at or before `completed`.
    ///
    /// The caller drops them after releasing any borrow of the queue, so that a `Drop`
    /// that defers again does not borrow a shared queue twice.
    #[must_use]
    pub fn take_completed(&mut self, completed: GpuPoint) -> Vec<G> {
        self.pending
            .extract_if(.., |(until, _)| *until <= completed)
            .map(|(_, item)| item)
            .collect()
    }

    /// Removes and returns every item. Only for device teardown, after the device is idle.
    #[must_use]
    pub fn take_all(&mut self) -> Vec<G> {
        self.pending.drain(..).map(|(_, item)| item).collect()
    }

    /// The number of waiting items.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// True if no item is waiting.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}

impl<G> Default for Retirement<G> {
    fn default() -> Self {
        Self::new()
    }
}
