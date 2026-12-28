// SPDX-License-Identifier: GPL-3.0-or-later
//! The targets a capture stream draws into (ADR-010 decision 11): at most a few per stream
//! (four, the design's §3.4), each drawn again only once its reader returned it, the one
//! returned longest ago first (PipeWire returns a target before its reader starts on it), and
//! all of them made again on a new device generation (ADR-021: an owner keyed by the
//! generation makes its GPU objects again itself).
//!
//! A returned target carries what its reader may still be doing with it (`R`): a dmabuf's
//! reader leaves a fence that the next draw waits for on the GPU; a memfd's reader leaves
//! nothing to wait for (`()`). A target is returned with the [`Lease`] of its acquisition:
//! a late return (of a target of an older generation, from before a clear, or returned
//! already) frees nothing (CP-M3-1b's E1-06).

/// What a reader may still be doing with a target it returned.
pub(crate) trait ReadFence {}

impl ReadFence for () {}

/// One acquisition of a target of a ring, which returns it ([`BufferRing::returned`]).
/// Never the same for two acquisitions of one ring, across generations and clears.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Lease {
    slot: usize,
    serial: u64,
}

/// A target of a ring, free to draw into: its lease, the target, and what its reader left
/// to wait for (`None` for a target drawn into for the first time).
#[derive(Debug)]
pub(crate) struct Acquired<'a, B, R> {
    pub(crate) lease: Lease,
    pub(crate) target: &'a B,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "a dmabuf reader's fence: PipeWire's consumers leave none yet (m3-plan P5)"
        )
    )]
    pub(crate) wait: Option<R>,
    /// The target was made now: it holds nothing yet.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the cast sink knows what each of its buffers holds (`CastBuffer::shows`)"
        )
    )]
    pub(crate) new: bool,
}

/// The targets of one stream, of one device generation `G`.
#[derive(Debug)]
pub(crate) struct BufferRing<B, R, G> {
    capacity: usize,
    generation: Option<G>,
    slots: Vec<Slot<B, R>>,
    /// The serial of the next acquisition.
    next_serial: u64,
    /// How many times a target was returned.
    returns: u64,
}

#[derive(Debug)]
struct Slot<B, R> {
    target: B,
    state: SlotState<R>,
    /// The serial of its latest acquisition.
    serial: u64,
    /// Its latest return, by the ring's count of them (0: none yet).
    returned: u64,
}

#[derive(Debug)]
enum SlotState<R> {
    /// Free; its reader left this to wait for.
    Free(Option<R>),
    /// Being drawn into, or with its reader.
    Busy,
}

impl<B, R: ReadFence, G: PartialEq> BufferRing<B, R, G> {
    /// A ring of at most `capacity` targets, holding none yet.
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            generation: None,
            slots: Vec::new(),
            next_serial: 0,
            returns: 0,
        }
    }

    /// A free target of `generation`, now busy: one `make` makes while there are fewer than
    /// the capacity, or else the one returned longest ago. The targets of another generation
    /// are dropped first. `None` if every target is busy (the frame is missed); an error of
    /// `make` is returned if no other is free, the ring unchanged but for the dropped targets.
    pub(crate) fn acquire<E>(
        &mut self,
        generation: G,
        make: impl FnOnce() -> Result<B, E>,
    ) -> Result<Option<Acquired<'_, B, R>>, E> {
        if self.generation.as_ref() != Some(&generation) {
            self.slots.clear();
            self.generation = Some(generation);
        }
        let serial = self.next_serial;
        let made = (self.slots.len() < self.capacity).then(make);
        let (slot, wait, new) = match (made, self.returned_longest_ago()) {
            (Some(Ok(target)), _) => {
                self.slots.push(Slot {
                    target,
                    state: SlotState::Busy,
                    serial,
                    returned: 0,
                });
                (self.slots.len() - 1, None, true)
            }
            (_, Some(slot)) => {
                let s = &mut self.slots[slot];
                s.serial = serial;
                let SlotState::Free(wait) = std::mem::replace(&mut s.state, SlotState::Busy) else {
                    unreachable!("the slot is free");
                };
                (slot, wait, false)
            }
            (Some(Err(e)), None) => return Err(e),
            (None, None) => return Ok(None),
        };
        self.next_serial += 1;
        Ok(Some(Acquired {
            lease: Lease { slot, serial },
            target: &self.slots[slot].target,
            wait,
            new,
        }))
    }

    fn returned_longest_ago(&self) -> Option<usize> {
        let free = (self.slots.iter().enumerate())
            .filter(|(_, slot)| matches!(slot.state, SlotState::Free(_)));
        free.min_by_key(|(_, slot)| slot.returned).map(|(n, _)| n)
    }

    /// The reader returned the target of `lease`, leaving `fence` to wait for; a lease of
    /// a target the ring no longer holds busy under it (of another generation, from before
    /// a clear, or returned already) is ignored.
    pub(crate) fn returned(&mut self, lease: Lease, fence: Option<R>) {
        let nth = self.returns + 1;
        if let Some(slot) = self.busy(lease) {
            slot.state = SlotState::Free(fence);
            slot.returned = nth;
            self.returns = nth;
        }
    }

    /// The target of `lease` was not drawn into: it is free as it was, `wait` still to wait for.
    pub(crate) fn unused(&mut self, lease: Lease, wait: Option<R>) {
        if let Some(slot) = self.busy(lease) {
            slot.state = SlotState::Free(wait);
        }
    }

    /// The slot of `lease`, if it is busy under it still.
    fn busy(&mut self, lease: Lease) -> Option<&mut Slot<B, R>> {
        let slot = self.slots.get_mut(lease.slot)?;
        (slot.serial == lease.serial && matches!(slot.state, SlotState::Busy)).then_some(slot)
    }

    /// Drops every target (a renegotiation, a stop, a device loss): those that were free
    /// are returned (their reader is done with them).
    pub(crate) fn clear(&mut self) -> Vec<B> {
        self.generation = None;
        self.slots
            .drain(..)
            .filter(|s| matches!(s.state, SlotState::Free(_)))
            .map(|s| s.target)
            .collect()
    }

    /// Whether a target it holds is free.
    pub(crate) fn has_free_target(&self) -> bool {
        (self.slots.iter()).any(|slot| matches!(slot.state, SlotState::Free(_)))
    }

    /// How many targets the ring holds.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;

    /// A fence a reader left.
    #[derive(Debug, PartialEq)]
    struct Fence(u32);
    impl ReadFence for Fence {}

    type Ring = BufferRing<u32, Fence, u8>;

    /// An acquisition: its lease, its target, what it waits for and whether it is new.
    type Taken = (Lease, u32, Option<Fence>, bool);

    fn take(ring: &mut Ring, generation: u8, made: &mut u32) -> Option<Taken> {
        ring.acquire(generation, || {
            *made += 1;
            Ok::<_, Infallible>(*made)
        })
        .expect("make does not fail")
        .map(|a| (a.lease, *a.target, a.wait, a.new))
    }

    /// `taken` without its lease's serial: its slot, target, wait and newness.
    fn slotted(taken: Option<Taken>) -> Option<(usize, u32, Option<Fence>, bool)> {
        taken.map(|(lease, target, wait, new)| (lease.slot, target, wait, new))
    }

    #[test]
    fn a_ring_makes_up_to_its_capacity_and_misses_while_every_target_is_busy() {
        let mut ring = Ring::new(4);
        let mut made = 0;
        let taken: Vec<_> = (0..4)
            .map(|_| slotted(take(&mut ring, 0, &mut made)))
            .collect();
        assert_eq!(
            taken,
            [
                Some((0, 1, None, true)),
                Some((1, 2, None, true)),
                Some((2, 3, None, true)),
                Some((3, 4, None, true)),
            ]
        );
        assert!(take(&mut ring, 0, &mut made).is_none(), "all four busy");
        assert_eq!(made, 4);
    }

    #[test]
    fn a_target_is_drawn_again_only_once_returned_with_its_readers_fence() {
        let mut ring = Ring::new(2);
        let mut made = 0;
        let first = take(&mut ring, 0, &mut made).expect("a target");
        let second = take(&mut ring, 0, &mut made).expect("a target");
        ring.returned(second.0, Some(Fence(7)));
        assert_eq!(
            slotted(take(&mut ring, 0, &mut made)),
            Some((1, 2, Some(Fence(7)), false))
        );
        ring.returned(first.0, None);
        ring.returned(first.0, Some(Fence(8)));
        assert_eq!(
            slotted(take(&mut ring, 0, &mut made)),
            Some((0, 1, None, false)),
            "a second return of a free target is ignored"
        );
        assert!(take(&mut ring, 0, &mut made).is_none());
    }

    /// Its reader may only now start on the target returned last.
    #[test]
    fn a_target_rests_as_long_as_the_others_let_it() {
        let mut ring = Ring::new(3);
        let mut made = 0;
        let mut drawn = Vec::new();
        for _ in 0..7 {
            let taken = take(&mut ring, 0, &mut made).expect("a target");
            ring.returned(taken.0, None);
            drawn.push(taken.1);
        }
        assert_eq!(drawn, [1, 2, 3, 1, 2, 3, 1]);

        let taken: Vec<_> = (0..3)
            .map(|_| take(&mut ring, 0, &mut made).expect("a target"))
            .collect();
        for nth in [1, 0, 2] {
            ring.returned(taken[nth].0, None);
        }
        let again: Vec<_> = (0..3)
            .map(|_| take(&mut ring, 0, &mut made).expect("a target").1)
            .collect();
        assert_eq!(
            again,
            [1, 0, 2].map(|nth| taken[nth].1),
            "as they came back"
        );
    }

    /// One not drawn into after all is as old as before.
    #[test]
    fn an_unused_target_comes_first_again() {
        let mut ring = Ring::new(2);
        let mut made = 0;
        for _ in 0..2 {
            let taken = take(&mut ring, 0, &mut made).expect("a target");
            ring.returned(taken.0, Some(Fence(taken.1)));
        }
        for _ in 0..2 {
            let (lease, target, wait, _) = take(&mut ring, 0, &mut made).expect("a target");
            assert_eq!((target, &wait), (1, &Some(Fence(1))));
            ring.unused(lease, wait);
        }
    }

    #[test]
    fn a_target_is_drawn_again_if_no_other_can_be_made() {
        let mut ring = Ring::new(2);
        let mut made = 0;
        let first = take(&mut ring, 0, &mut made).expect("a target");
        assert!(ring.acquire(0, || Err::<u32, _>("no memory")).is_err());
        ring.returned(first.0, None);
        let again = ring.acquire(0, || Err::<u32, _>("no memory"));
        assert_eq!(again.map(|a| a.map(|a| *a.target)), Ok(Some(1)));
    }

    #[test]
    fn a_new_generation_drops_the_targets_and_makes_them_again() {
        let mut ring = Ring::new(2);
        let mut made = 0;
        take(&mut ring, 0, &mut made);
        let old = take(&mut ring, 0, &mut made).expect("a target");
        assert_eq!(
            slotted(take(&mut ring, 1, &mut made)),
            Some((0, 3, None, true))
        );
        assert_eq!(ring.len(), 1, "the old generation's are gone");
        ring.returned(old.0, Some(Fence(1)));
        assert_eq!(ring.len(), 1, "a lease of the old generation is ignored");
        assert_eq!(ring.clear(), [] as [u32; 0], "the one target is busy");
        assert_eq!(ring.len(), 0);
    }

    #[test]
    fn clearing_a_ring_gives_back_its_free_targets() {
        let mut ring = Ring::new(3);
        let mut made = 0;
        let first = take(&mut ring, 0, &mut made).expect("a target");
        take(&mut ring, 0, &mut made);
        let third = take(&mut ring, 0, &mut made).expect("a target");
        ring.returned(first.0, None);
        ring.returned(third.0, Some(Fence(3)));
        assert_eq!(ring.clear(), [1, 3]);
        assert_eq!(
            slotted(take(&mut ring, 0, &mut made)),
            Some((0, 4, None, true))
        );
    }

    /// CP-M3-1b's E1-06: a late return of a target the ring no longer holds (of an older
    /// generation, from before a clear, or returned twice) never frees the busy target that
    /// took its slot since.
    #[test]
    fn a_late_return_never_frees_the_busy_target_of_its_slot() {
        let mut ring = Ring::new(2);
        let mut made = 0;
        let old = take(&mut ring, 0, &mut made).expect("a target");
        let new = take(&mut ring, 1, &mut made).expect("a target of the new generation");
        assert_eq!((old.0.slot, new.0.slot), (0, 0), "the same slot");
        ring.returned(old.0, None);
        assert_eq!(
            take(&mut ring, 1, &mut made).map(|t| t.1),
            Some(3),
            "the busy target stays busy: a new one is made"
        );

        let mut ring = Ring::new(2);
        let mut made = 0;
        let before = take(&mut ring, 0, &mut made).expect("a target");
        ring.clear();
        take(&mut ring, 0, &mut made).expect("a target after the clear");
        ring.returned(before.0, None);
        assert_eq!(
            take(&mut ring, 0, &mut made).map(|t| t.1),
            Some(3),
            "a return from before the clear"
        );

        let mut ring = Ring::new(1);
        let mut made = 0;
        let first = take(&mut ring, 0, &mut made).expect("a target");
        ring.returned(first.0, None);
        let again = take(&mut ring, 0, &mut made).expect("the target again");
        assert_eq!(again.1, 1);
        ring.returned(first.0, None);
        assert_eq!(
            take(&mut ring, 0, &mut made).map(|t| t.1),
            None,
            "a repeated late return"
        );
        ring.returned(again.0, None);
        assert_eq!(
            take(&mut ring, 0, &mut made).map(|t| t.1),
            Some(1),
            "the return of the latest acquisition frees it"
        );
    }

    #[test]
    fn a_failed_make_leaves_the_slot_free() {
        let mut ring = Ring::new(1);
        let failed = ring.acquire(0, || Err::<u32, _>("no memory"));
        assert_eq!(failed.err(), Some("no memory"));
        assert_eq!(ring.len(), 0);
        let mut made = 0;
        assert_eq!(
            slotted(take(&mut ring, 0, &mut made)),
            Some((0, 1, None, true))
        );
    }
}
