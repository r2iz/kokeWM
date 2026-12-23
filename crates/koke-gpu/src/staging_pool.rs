// SPDX-License-Identifier: GPL-3.0-or-later
//! The idle host buffers that later uploads and readbacks reuse (m3-plan Z4): which one
//! takes a new use, and which ones are let go. A device keeps its own, so a device that
//! replaces a lost one never reuses the lost device's buffers.

use std::collections::VecDeque;

use koke_resource::retire::GpuPoint;

/// The most idle buffers kept.
pub(crate) const MAX_IDLE: usize = 4;
/// The most bytes of idle buffers kept: two whole frames of a 5120x2880 client.
pub(crate) const MAX_IDLE_BYTES: usize = 128 << 20;
/// How many submissions may complete after an idle buffer's last use before it is let go.
pub(crate) const IDLE_POINTS: u64 = 600;

/// An idle buffer: `item`, for a later use of the same `kind`.
#[derive(Debug, PartialEq)]
pub(crate) struct Idle<K, T> {
    pub(crate) item: T,
    pub(crate) kind: K,
    /// The bytes it holds.
    pub(crate) capacity: usize,
    /// The point of its last use.
    pub(crate) free_at: GpuPoint,
    /// Making another one allocates no device memory, so it is let go before those that do.
    pub(crate) cheap: bool,
}

/// Idle buffers of type `T`, each for uses of its kind `K`.
#[derive(Debug)]
pub(crate) struct StagingPool<K, T> {
    /// Oldest first.
    idle: VecDeque<Idle<K, T>>,
}

impl<K, T> Default for StagingPool<K, T> {
    fn default() -> Self {
        Self {
            idle: VecDeque::new(),
        }
    }
}

impl<K: PartialEq, T> StagingPool<K, T> {
    /// The idle buffer that suits a use of `kind` of `len` bytes best: one of the kind whose
    /// last use completed by `completed`, of at least `len` and at most twice `len` bytes, the
    /// smallest of those.
    pub(crate) fn take(&mut self, kind: K, len: usize, completed: GpuPoint) -> Option<Idle<K, T>> {
        let suits = len..=len.saturating_mul(2);
        let (at, _) = self
            .idle
            .iter()
            .enumerate()
            .filter(|(_, i)| i.kind == kind && i.free_at <= completed)
            .filter(|(_, i)| suits.contains(&i.capacity))
            .min_by_key(|(_, i)| i.capacity)?;
        self.idle.remove(at)
    }

    /// Keeps `buffer` for reuse. Returns what the limits ([`MAX_IDLE`], [`MAX_IDLE_BYTES`])
    /// no longer keep, maybe `buffer` itself: the cheap ones first, each kind of them oldest
    /// first.
    pub(crate) fn give_back(&mut self, buffer: Idle<K, T>) -> Vec<Idle<K, T>> {
        if buffer.capacity > MAX_IDLE_BYTES {
            return vec![buffer];
        }
        self.idle.push_back(buffer);
        let mut gone = Vec::new();
        while self.idle.len() > MAX_IDLE || self.bytes() > MAX_IDLE_BYTES {
            let first = self.idle.iter().position(|i| i.cheap).unwrap_or(0);
            gone.extend(self.idle.remove(first));
        }
        gone
    }

    /// Lets go of the buffers that stayed idle while [`IDLE_POINTS`] submissions completed
    /// after their last use.
    pub(crate) fn expire(&mut self, completed: GpuPoint) -> Vec<Idle<K, T>> {
        let stale = |i: &Idle<K, T>| i.free_at.get().saturating_add(IDLE_POINTS) <= completed.get();
        if !self.idle.iter().any(stale) {
            return Vec::new();
        }
        let (gone, kept): (VecDeque<_>, VecDeque<_>) = self.idle.drain(..).partition(stale);
        self.idle = kept;
        gone.into()
    }

    fn bytes(&self) -> usize {
        self.idle.iter().map(|i| i.capacity).sum()
    }

    /// Lets go of every idle buffer.
    pub(crate) fn drain(&mut self) -> Vec<Idle<K, T>> {
        self.idle.drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use koke_resource::retire::GpuPoint;

    use super::{IDLE_POINTS, Idle, MAX_IDLE, MAX_IDLE_BYTES, StagingPool};

    #[derive(Copy, Clone, Debug, PartialEq)]
    enum Kind {
        Up,
        Down,
    }

    fn at(v: u64) -> GpuPoint {
        GpuPoint::new(v)
    }

    /// An idle buffer for uploads with memory of its own.
    fn own(item: &'static str, capacity: usize, free_at: u64) -> Idle<Kind, &'static str> {
        Idle {
            item,
            kind: Kind::Up,
            capacity,
            free_at: at(free_at),
            cheap: false,
        }
    }

    /// One that allocated nothing of its own.
    fn cheap(item: &'static str, capacity: usize, free_at: u64) -> Idle<Kind, &'static str> {
        Idle {
            cheap: true,
            ..own(item, capacity, free_at)
        }
    }

    fn names(idle: Vec<Idle<Kind, &'static str>>) -> Vec<&'static str> {
        idle.into_iter().map(|i| i.item).collect()
    }

    #[test]
    fn a_buffer_is_reused_once_its_last_use_completed() {
        let mut pool = StagingPool::default();
        assert!(pool.give_back(own("a", 1000, 5)).is_empty());
        assert_eq!(pool.take(Kind::Up, 1000, at(4)), None, "still in use");
        assert_eq!(pool.take(Kind::Up, 1000, at(5)), Some(own("a", 1000, 5)));
        assert_eq!(pool.take(Kind::Up, 1000, at(5)), None, "taken");
    }

    #[test]
    fn a_buffer_is_reused_for_its_own_kind_only() {
        let mut pool = StagingPool::default();
        let down = |item, capacity| Idle {
            kind: Kind::Down,
            ..own(item, capacity, 1)
        };
        assert!(pool.give_back(down("down", 1000)).is_empty());
        assert!(pool.give_back(own("up", 1500, 1)).is_empty());
        assert_eq!(pool.take(Kind::Up, 1000, at(1)), Some(own("up", 1500, 1)));
        assert_eq!(pool.take(Kind::Up, 1000, at(1)), None);
        assert_eq!(pool.take(Kind::Down, 1000, at(1)), Some(down("down", 1000)));
    }

    #[test]
    fn the_smallest_buffer_of_at_most_twice_the_length_is_taken() {
        let mut pool = StagingPool::default();
        for (item, capacity) in [("big", 4000), ("small", 999), ("fit", 1500), ("snug", 1200)] {
            assert!(pool.give_back(own(item, capacity, 1)).is_empty());
        }
        let mut take = |len| pool.take(Kind::Up, len, at(1)).map(|i| i.item);
        assert_eq!(take(1000), Some("snug"));
        assert_eq!(take(1000), Some("fit"));
        assert_eq!(take(1000), None, "4000 is more than twice 1000");
        assert_eq!(take(2000), Some("big"));
        assert_eq!(take(999), Some("small"));
    }

    #[test]
    fn the_oldest_buffers_go_past_the_count_limit() {
        let mut pool = StagingPool::default();
        for (i, item) in ["a", "b", "c", "d"].into_iter().enumerate() {
            assert!(pool.give_back(own(item, 10, i as u64)).is_empty());
        }
        assert_eq!(names(pool.give_back(own("e", 10, 9))), ["a"]);
        assert_eq!(names(pool.drain()), ["b", "c", "d", "e"]);
    }

    /// Small uploads, whose memory costs nothing to make again, do not push out the large
    /// buffers that do.
    #[test]
    fn cheap_buffers_go_before_those_with_memory_of_their_own() {
        let mut pool = StagingPool::default();
        for idle in [
            own("a", 10, 1),
            cheap("s", 10, 2),
            own("b", 10, 3),
            cheap("t", 10, 4),
        ] {
            assert!(pool.give_back(idle).is_empty());
        }
        assert_eq!(names(pool.give_back(cheap("u", 10, 5))), ["s"]);
        assert_eq!(names(pool.give_back(own("c", 10, 6))), ["t"]);
        assert_eq!(names(pool.give_back(own("d", 10, 7))), ["u"]);
        assert_eq!(names(pool.give_back(cheap("v", 10, 8))), ["v"], "itself");
        assert_eq!(names(pool.give_back(own("e", 10, 9))), ["a"]);
        assert_eq!(pool.drain().len(), MAX_IDLE);
    }

    #[test]
    fn the_oldest_buffers_go_past_the_byte_limit() {
        let mut pool = StagingPool::default();
        let half = MAX_IDLE_BYTES / 2;
        assert!(pool.give_back(own("first", half, 1)).is_empty());
        assert!(pool.give_back(own("second", half, 2)).is_empty());
        assert_eq!(names(pool.give_back(own("third", 1, 3))), ["first"]);
        assert_eq!(
            names(pool.give_back(own("huge", MAX_IDLE_BYTES + 1, 4))),
            ["huge"],
            "a buffer past the byte limit alone is not kept"
        );
        assert_eq!(names(pool.drain()), ["second", "third"]);
    }

    #[test]
    fn buffers_idle_for_long_expire() {
        let mut pool = StagingPool::default();
        assert!(pool.give_back(own("old", 10, 10)).is_empty());
        assert!(pool.give_back(own("new", 10, 20)).is_empty());
        assert!(pool.expire(at(10 + IDLE_POINTS - 1)).is_empty());
        assert_eq!(names(pool.expire(at(10 + IDLE_POINTS))), ["old"]);
        assert_eq!(names(pool.drain()), ["new"]);
        assert!(pool.drain().is_empty());
    }
}
