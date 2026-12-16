// SPDX-License-Identifier: GPL-3.0-or-later
//! The submit slots of a device: at most `capacity` submissions are recorded or in flight.
//! A slot (a command buffer and its exportable semaphore) is reused only after the timeline
//! has passed the point of its submission.

use koke_resource::census::Tracked;
use koke_resource::retire::GpuPoint;

/// What [`SlotPool::take`] found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Take<S> {
    /// A reclaimed slot.
    Free(S),
    /// No free slot, but the pool may grow: the caller creates one.
    Create,
    /// Every slot is recording or in flight.
    Busy,
}

/// Submit slots by state. Slots are created lazily, up to the capacity.
#[derive(Debug)]
pub(crate) struct SlotPool<S> {
    capacity: usize,
    free: Vec<S>,
    in_flight: Vec<InFlight<S>>,
    /// Slots handed out by `take` and not yet returned.
    recording: usize,
}

#[derive(Debug)]
struct InFlight<S> {
    point: GpuPoint,
    slot: S,
    _counted: Tracked,
}

impl<S> SlotPool<S> {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            free: Vec::new(),
            in_flight: Vec::new(),
            recording: 0,
        }
    }

    /// Makes the slots of submissions at or before `completed` free again.
    pub(crate) fn reclaim(&mut self, completed: GpuPoint) {
        let (done, pending) = std::mem::take(&mut self.in_flight)
            .into_iter()
            .partition(|f| f.point <= completed);
        self.in_flight = pending;
        let done: Vec<InFlight<S>> = done;
        self.free.extend(done.into_iter().map(|f| f.slot));
    }

    /// A slot for a new recording.
    pub(crate) fn take(&mut self) -> Take<S> {
        if let Some(slot) = self.free.pop() {
            self.recording += 1;
            return Take::Free(slot);
        }
        if self.recording + self.in_flight.len() < self.capacity {
            self.recording += 1;
            return Take::Create;
        }
        Take::Busy
    }

    /// Returns a slot whose recording was not submitted.
    pub(crate) fn give_back(&mut self, slot: S) {
        self.recording -= 1;
        self.free.push(slot);
    }

    /// Forgets a slot from `take` that could not be created.
    pub(crate) fn not_created(&mut self) {
        self.recording -= 1;
    }

    /// Keeps a submitted slot until `point` completes; `counted` counts it as in flight.
    pub(crate) fn submitted(&mut self, slot: S, point: GpuPoint, counted: Tracked) {
        self.recording -= 1;
        self.in_flight.push(InFlight {
            point,
            slot,
            _counted: counted,
        });
    }

    /// Every slot that is not recording, for destruction on an idle device.
    pub(crate) fn drain(&mut self) -> Vec<S> {
        let mut slots = std::mem::take(&mut self.free);
        slots.extend(
            std::mem::take(&mut self.in_flight)
                .into_iter()
                .map(|f| f.slot),
        );
        slots
    }
}

#[cfg(test)]
mod tests {
    use koke_resource::census::{Census, CensusKey};
    use koke_resource::retire::GpuPoint;

    use super::{SlotPool, Take};

    const IN_FLIGHT: CensusKey = CensusKey::new("in_flight");

    #[test]
    fn busy_when_all_slots_in_flight() {
        let census = Census::default();
        let mut pool = SlotPool::new(2);
        assert_eq!(pool.take(), Take::<u32>::Create);
        assert_eq!(pool.take(), Take::Create);
        assert_eq!(pool.take(), Take::Busy);
        pool.submitted(1, GpuPoint::new(1), census.track(IN_FLIGHT));
        pool.submitted(2, GpuPoint::new(2), census.track(IN_FLIGHT));
        assert_eq!(census.snapshot().count(IN_FLIGHT), 2);
        assert_eq!(pool.take(), Take::Busy);
    }

    #[test]
    fn completed_slots_are_reused() {
        let census = Census::default();
        let mut pool = SlotPool::new(2);
        assert_eq!(pool.take(), Take::<u32>::Create);
        assert_eq!(pool.take(), Take::Create);
        pool.submitted(1, GpuPoint::new(1), census.track(IN_FLIGHT));
        pool.submitted(2, GpuPoint::new(2), census.track(IN_FLIGHT));

        pool.reclaim(GpuPoint::new(1));
        assert_eq!(census.snapshot().count(IN_FLIGHT), 1);
        assert_eq!(pool.take(), Take::Free(1));
        assert_eq!(pool.take(), Take::Busy);
    }

    #[test]
    fn unsubmitted_slots_come_back_free() {
        let mut pool = SlotPool::new(1);
        assert_eq!(pool.take(), Take::<u32>::Create);
        pool.give_back(7);
        assert_eq!(pool.take(), Take::Free(7));
        pool.give_back(7);
        assert_eq!(pool.drain(), [7]);
    }

    #[test]
    fn a_failed_creation_frees_the_capacity() {
        let mut pool = SlotPool::<u32>::new(1);
        assert_eq!(pool.take(), Take::Create);
        pool.not_created();
        assert_eq!(pool.take(), Take::Create);
    }
}
