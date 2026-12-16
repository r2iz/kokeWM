// SPDX-License-Identifier: GPL-3.0-or-later
//! The idle staging buffers that later uploads reuse (m3-plan Z4): which one an upload
//! takes, and which ones are let go. A device keeps its own, so a device that replaces a
//! lost one never reuses the lost device's buffers.

use std::collections::VecDeque;

use koke_resource::retire::GpuPoint;

/// The most idle buffers kept.
pub(crate) const MAX_IDLE: usize = 4;
/// The most bytes of idle buffers kept: two whole frames of a 5120x2880 client.
pub(crate) const MAX_IDLE_BYTES: usize = 128 << 20;
/// How many submissions may complete after an idle buffer's last use before it is let go.
pub(crate) const IDLE_POINTS: u64 = 600;

/// Idle buffers of type `T` with their capacities and the points of their last use.
#[derive(Debug)]
pub(crate) struct StagingPool<T> {
    /// Oldest first.
    idle: VecDeque<Idle<T>>,
}

#[derive(Debug)]
struct Idle<T> {
    item: T,
    capacity: usize,
    free_at: GpuPoint,
}

impl<T> Default for StagingPool<T> {
    fn default() -> Self {
        Self {
            idle: VecDeque::new(),
        }
    }
}

impl<T> StagingPool<T> {
    /// The idle buffer that suits an upload of `len` bytes best, with its capacity: one
    /// whose last use completed by `completed`, of at least `len` and at most twice `len`
    /// bytes, the smallest of those.
    pub(crate) fn take(&mut self, len: usize, completed: GpuPoint) -> Option<(T, usize)> {
        let most = len.saturating_mul(2);
        let (at, _) = self
            .idle
            .iter()
            .enumerate()
            .filter(|(_, i)| i.free_at <= completed && (len..=most).contains(&i.capacity))
            .min_by_key(|(_, i)| i.capacity)?;
        self.idle.remove(at).map(|i| (i.item, i.capacity))
    }

    /// Keeps `item` (of `capacity` bytes, last used by the submission at `free_at`) for
    /// reuse. Returns what the limits ([`MAX_IDLE`], [`MAX_IDLE_BYTES`]) no longer keep,
    /// oldest first, with the points of their last use: maybe `item` itself.
    pub(crate) fn give_back(
        &mut self,
        item: T,
        capacity: usize,
        free_at: GpuPoint,
    ) -> Vec<(T, GpuPoint)> {
        if capacity > MAX_IDLE_BYTES {
            return vec![(item, free_at)];
        }
        self.idle.push_back(Idle {
            item,
            capacity,
            free_at,
        });
        let mut gone = Vec::new();
        while self.idle.len() > MAX_IDLE || self.bytes() > MAX_IDLE_BYTES {
            let Some(oldest) = self.idle.pop_front() else {
                break;
            };
            gone.push((oldest.item, oldest.free_at));
        }
        gone
    }

    /// Lets go of the buffers that stayed idle while [`IDLE_POINTS`] submissions completed
    /// after their last use.
    pub(crate) fn expire(&mut self, completed: GpuPoint) -> Vec<(T, GpuPoint)> {
        let stale = |i: &Idle<T>| i.free_at.get().saturating_add(IDLE_POINTS) <= completed.get();
        let (gone, kept): (VecDeque<_>, VecDeque<_>) = self.idle.drain(..).partition(stale);
        self.idle = kept;
        gone.into_iter().map(|i| (i.item, i.free_at)).collect()
    }

    fn bytes(&self) -> usize {
        self.idle.iter().map(|i| i.capacity).sum()
    }

    /// Lets go of every idle buffer.
    pub(crate) fn drain(&mut self) -> Vec<(T, GpuPoint)> {
        self.idle.drain(..).map(|i| (i.item, i.free_at)).collect()
    }

    /// The number of idle buffers.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.idle.len()
    }
}

#[cfg(test)]
mod tests {
    use koke_resource::retire::GpuPoint;

    use super::{IDLE_POINTS, MAX_IDLE, MAX_IDLE_BYTES, StagingPool};

    fn at(v: u64) -> GpuPoint {
        GpuPoint::new(v)
    }

    #[test]
    fn a_buffer_is_reused_once_its_last_use_completed() {
        let mut pool = StagingPool::default();
        assert!(pool.give_back("a", 1000, at(5)).is_empty());
        assert_eq!(pool.take(1000, at(4)), None, "still in use");
        assert_eq!(pool.take(1000, at(5)), Some(("a", 1000)));
        assert_eq!(pool.take(1000, at(5)), None, "taken");
    }

    #[test]
    fn the_smallest_buffer_of_at_most_twice_the_length_is_taken() {
        let mut pool = StagingPool::default();
        for (item, capacity) in [("big", 4000), ("small", 999), ("fit", 1500), ("snug", 1200)] {
            assert!(pool.give_back(item, capacity, at(1)).is_empty());
        }
        assert_eq!(pool.take(1000, at(1)), Some(("snug", 1200)));
        assert_eq!(pool.take(1000, at(1)), Some(("fit", 1500)));
        assert_eq!(pool.take(1000, at(1)), None, "4000 is more than twice 1000");
        assert_eq!(pool.take(2000, at(1)), Some(("big", 4000)));
        assert_eq!(pool.take(999, at(1)), Some(("small", 999)));
    }

    #[test]
    fn the_oldest_buffers_go_past_the_count_limit() {
        let mut pool = StagingPool::default();
        for i in 0..MAX_IDLE {
            assert!(pool.give_back(i, 10, at(i as u64)).is_empty());
        }
        assert_eq!(pool.give_back(MAX_IDLE, 10, at(9)), [(0, at(0))]);
        assert_eq!(pool.len(), MAX_IDLE);
    }

    #[test]
    fn the_oldest_buffers_go_past_the_byte_limit() {
        let mut pool = StagingPool::default();
        let half = MAX_IDLE_BYTES / 2;
        assert!(pool.give_back("first", half, at(1)).is_empty());
        assert!(pool.give_back("second", half, at(2)).is_empty());
        assert_eq!(pool.give_back("third", 1, at(3)), [("first", at(1))]);
        assert_eq!(
            pool.give_back("huge", MAX_IDLE_BYTES + 1, at(4)),
            [("huge", at(4))],
            "a buffer past the byte limit alone is not kept"
        );
        assert_eq!(pool.len(), 2);
    }

    #[test]
    fn buffers_idle_for_long_expire() {
        let mut pool = StagingPool::default();
        assert!(pool.give_back("old", 10, at(10)).is_empty());
        assert!(pool.give_back("new", 10, at(20)).is_empty());
        assert!(pool.expire(at(10 + IDLE_POINTS - 1)).is_empty());
        assert_eq!(pool.expire(at(10 + IDLE_POINTS)), [("old", at(10))]);
        assert_eq!(pool.drain(), [("new", at(20))]);
        assert_eq!(pool.len(), 0);
    }
}
