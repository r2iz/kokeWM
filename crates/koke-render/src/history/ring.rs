// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::VecDeque;

use koke_geom::{OutputPhysical, Rect};

use super::Repair;

/// The damage of the most recent frames, newest first, used to repair aged buffers.
///
/// Each entry is the region that changed in one frame relative to the frame
/// before it. The ring keeps at most `depth` entries, so it can repair buffers
/// of age up to `depth`.
#[derive(Debug, Clone)]
pub struct DamageRing {
    depth: usize,
    frames: VecDeque<Repair>,
}

impl DamageRing {
    /// An empty ring that remembers the damage of the last `depth` frames.
    pub fn new(depth: usize) -> Self {
        Self {
            depth,
            frames: VecDeque::new(),
        }
    }

    /// Records the damage of a newly drawn frame.
    pub fn push(&mut self, frame_damage: Repair) {
        self.frames.push_front(frame_damage);
        self.frames.truncate(self.depth);
    }

    /// Forgets all frames, so every aged buffer is repaired in full.
    pub fn clear(&mut self) {
        self.frames.clear();
    }

    /// The repair for a buffer of `age` given the `current` frame's damage.
    ///
    /// Age 0 is full. Age `k >= 1` is `current` plus the previous `k - 1`
    /// frames; it is full unless the ring holds at least `k` frames, that is,
    /// unless the frame the buffer holds is itself in the history.
    pub fn repair(
        &self,
        current: &[Rect<i32, OutputPhysical>],
        age: usize,
        full: Rect<i32, OutputPhysical>,
    ) -> Repair {
        if age == 0 || self.frames.len() < age {
            return Repair::Full(full);
        }
        let mut damage = current.to_vec();
        for frame in self.frames.iter().take(age - 1) {
            match frame {
                Repair::Full(_) => return Repair::Full(full),
                Repair::Partial(rects) => damage.extend_from_slice(rects),
            }
        }
        Repair::clipped(damage, full)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, OutputPhysical> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    fn full() -> Rect<i32, OutputPhysical> {
        rect(0, 0, 100, 50)
    }

    fn frame(n: i32) -> Repair {
        Repair::Partial(vec![rect(n, 0, n + 1, 1)])
    }

    /// A ring holding frames 1..=n, frame n being the newest.
    fn ring_with_frames(depth: usize, n: i32) -> DamageRing {
        let mut ring = DamageRing::new(depth);
        for i in 1..=n {
            ring.push(frame(i));
        }
        ring
    }

    fn current() -> Vec<Rect<i32, OutputPhysical>> {
        vec![rect(50, 20, 60, 30)]
    }

    #[test]
    fn age_zero_is_full() {
        let ring = ring_with_frames(4, 4);
        assert_eq!(ring.repair(&current(), 0, full()), Repair::Full(full()));
    }

    #[test]
    fn age_one_is_the_current_damage_only() {
        let ring = ring_with_frames(4, 4);
        assert_eq!(
            ring.repair(&current(), 1, full()),
            Repair::Partial(current())
        );
    }

    #[test]
    fn age_k_adds_the_previous_k_minus_one_frames() {
        let ring = ring_with_frames(4, 4);
        let mut expected = current();
        expected.extend([rect(4, 0, 5, 1), rect(3, 0, 4, 1)]);
        assert_eq!(
            ring.repair(&current(), 3, full()),
            Repair::Partial(expected)
        );
    }

    #[test]
    fn age_equal_to_history_length_is_partial() {
        let ring = ring_with_frames(4, 2);
        let mut expected = current();
        expected.push(rect(2, 0, 3, 1));
        assert_eq!(
            ring.repair(&current(), 2, full()),
            Repair::Partial(expected)
        );
    }

    #[test]
    fn insufficient_history_is_full() {
        let ring = ring_with_frames(4, 2);
        assert_eq!(ring.repair(&current(), 3, full()), Repair::Full(full()));
    }

    #[test]
    fn empty_ring_is_full_even_for_age_one() {
        let ring = DamageRing::new(4);
        assert_eq!(ring.repair(&current(), 1, full()), Repair::Full(full()));
    }

    #[test]
    fn ring_keeps_only_depth_frames() {
        let ring = ring_with_frames(2, 5);
        assert_eq!(ring.repair(&current(), 3, full()), Repair::Full(full()));
        let mut expected = current();
        expected.push(rect(5, 0, 6, 1));
        assert_eq!(
            ring.repair(&current(), 2, full()),
            Repair::Partial(expected)
        );
    }

    #[test]
    fn full_frame_inside_the_window_makes_the_repair_full() {
        let mut ring = ring_with_frames(4, 1);
        ring.push(Repair::Full(full()));
        ring.push(frame(3));
        assert_eq!(ring.repair(&current(), 3, full()), Repair::Full(full()));
    }

    #[test]
    fn full_frame_just_outside_the_window_is_not_used() {
        let mut ring = DamageRing::new(4);
        ring.push(Repair::Full(full()));
        ring.push(frame(2));
        let mut expected = current();
        expected.push(rect(2, 0, 3, 1));
        assert_eq!(
            ring.repair(&current(), 2, full()),
            Repair::Partial(expected)
        );
    }

    #[test]
    fn repair_is_clipped_to_the_output() {
        let ring = ring_with_frames(4, 1);
        let current = [rect(-5, -5, 5, 5), rect(100, 0, 110, 10)];
        assert_eq!(
            ring.repair(&current, 1, full()),
            Repair::Partial(vec![rect(0, 0, 5, 5)])
        );
    }

    #[test]
    fn clear_forgets_all_frames() {
        let mut ring = ring_with_frames(4, 4);
        ring.clear();
        assert_eq!(ring.repair(&current(), 1, full()), Repair::Full(full()));
    }
}
