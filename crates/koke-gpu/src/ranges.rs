// SPDX-License-Identifier: GPL-3.0-or-later
//! Which ranges of a buffer are free: what splits one buffer into the memory of many small
//! ones. Pure; tested without a GPU.

use std::ops::Range;

/// The free ranges of a buffer, in whole granules.
#[derive(Debug)]
pub(crate) struct FreeRanges {
    /// By their start; no two overlap or touch.
    free: Vec<Range<u64>>,
    granule: u64,
}

impl FreeRanges {
    /// All of `0..capacity`, handed out in multiples of `granule` (at least 1); what
    /// `capacity` holds past its last whole granule is never handed out.
    pub(crate) fn new(capacity: u64, granule: u64) -> Self {
        let granule = granule.max(1);
        let whole = capacity - capacity % granule;
        Self {
            free: (whole > 0).then_some(0..whole).into_iter().collect(),
            granule,
        }
    }

    /// The first free range that holds `len` bytes, cut to the granules they take (at least
    /// one). `None` if none is long enough.
    pub(crate) fn take(&mut self, len: u64) -> Option<Range<u64>> {
        let len = len.max(1).checked_next_multiple_of(self.granule)?;
        let at = self.free.iter().position(|r| r.end - r.start >= len)?;
        let free = &mut self.free[at];
        let taken = free.start..free.start + len;
        free.start = taken.end;
        if free.is_empty() {
            self.free.remove(at);
        }
        Some(taken)
    }

    /// Frees `range`, which [`take`](Self::take) returned and nothing uses any more.
    pub(crate) fn give_back(&mut self, range: Range<u64>) {
        let at = self.free.partition_point(|r| r.start < range.start);
        debug_assert!(
            (at == 0 || self.free[at - 1].end <= range.start)
                && self.free.get(at).is_none_or(|next| range.end <= next.start),
            "{range:?} is free already: {:?}",
            self.free
        );
        let joins_next = self.free.get(at).is_some_and(|r| r.start == range.end);
        let joins_previous = at > 0 && self.free[at - 1].end == range.start;
        match (joins_previous, joins_next) {
            (true, true) => {
                self.free[at - 1].end = self.free[at].end;
                self.free.remove(at);
            }
            (true, false) => self.free[at - 1].end = range.end,
            (false, true) => self.free[at].start = range.start,
            (false, false) => self.free.insert(at, range),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use proptest::prelude::*;

    use super::FreeRanges;

    #[test]
    fn ranges_are_whole_granules_from_the_first_that_fits() {
        let mut ranges = FreeRanges::new(1024, 64);
        assert_eq!(ranges.take(1), Some(0..64));
        assert_eq!(ranges.take(64), Some(64..128));
        assert_eq!(ranges.take(65), Some(128..256));
        assert_eq!(
            ranges.take(0),
            Some(256..320),
            "an empty buffer has a place"
        );
        ranges.give_back(64..128);
        assert_eq!(ranges.take(100), Some(320..448), "the hole is too short");
        assert_eq!(ranges.take(60), Some(64..128), "the hole fits");
        assert_eq!(ranges.take(577), None, "576 are left");
        assert_eq!(ranges.take(576), Some(448..1024));
        assert_eq!(ranges.take(1), None, "full");
        assert_eq!(ranges.take(u64::MAX), None);
    }

    #[test]
    fn ranges_given_back_join_their_neighbours() {
        let mut ranges = FreeRanges::new(256, 64);
        let taken: Vec<_> = (0..4).map(|_| ranges.take(64).expect("free")).collect();
        for i in [0, 2, 3, 1] {
            ranges.give_back(taken[i].clone());
        }
        assert_eq!(ranges.take(256), Some(0..256), "one range again");
    }

    #[test]
    fn a_tail_shorter_than_a_granule_is_not_handed_out() {
        let mut ranges = FreeRanges::new(100, 64);
        assert_eq!(ranges.take(64), Some(0..64));
        assert_eq!(ranges.take(1), None);
        assert_eq!(FreeRanges::new(10, 64).take(1), None);
    }

    proptest! {
        /// Whatever is taken and given back, no two ranges in use overlap, each holds what
        /// was asked for within the buffer, and the whole buffer is free once all are back.
        #[test]
        fn ranges_in_use_never_overlap(
            steps in prop::collection::vec((any::<bool>(), 0u64..700, any::<prop::sample::Index>()), 1..200)
        ) {
            const CAPACITY: u64 = 4096;
            let mut ranges = FreeRanges::new(CAPACITY, 64);
            let mut used: Vec<Range<u64>> = Vec::new();
            for (take, len, pick) in steps {
                if take || used.is_empty() {
                    let Some(r) = ranges.take(len) else { continue };
                    prop_assert!(r.end - r.start >= len && r.end <= CAPACITY);
                    prop_assert!(r.start % 64 == 0 && r.end % 64 == 0);
                    prop_assert!(used.iter().all(|u| u.end <= r.start || r.end <= u.start));
                    used.push(r);
                } else {
                    ranges.give_back(used.swap_remove(pick.index(used.len())));
                }
            }
            for r in used {
                ranges.give_back(r);
            }
            prop_assert_eq!(ranges.take(CAPACITY), Some(0..CAPACITY));
        }
    }
}
