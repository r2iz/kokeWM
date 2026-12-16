// SPDX-License-Identifier: GPL-3.0-or-later
//! When the CPU first saw the GPU complete its points (J-2201): the time a frame's GPU work
//! took from its submission, its wait in the GPU's queue included, as the event loop saw it.
//! Pure.

use std::collections::VecDeque;

use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;

/// How many looks are kept: a frame's completion is asked for at its flip, a few
/// submissions after its own at most.
pub(crate) const KEPT_LOOKS: usize = 64;

/// The looks at a timeline that found it further along than the look before, each with its
/// time: the earliest time each point was seen complete.
#[derive(Debug, Default)]
pub(crate) struct SeenCompletions {
    looks: VecDeque<(GpuPoint, MonoTime)>,
    /// The completed point of the latest look let go: a point up to it was first seen at a
    /// time no longer kept.
    forgotten: Option<GpuPoint>,
}

impl SeenCompletions {
    /// A look at `at` found the timeline's work complete up to `completed`.
    pub(crate) fn looked(&mut self, completed: GpuPoint, at: MonoTime) {
        let further = self
            .looks
            .back()
            .is_none_or(|&(latest, _)| completed > latest);
        if !further {
            return;
        }
        if self.looks.len() == KEPT_LOOKS
            && let Some((dropped, _)) = self.looks.pop_front()
        {
            self.forgotten = Some(dropped);
        }
        self.looks.push_back((completed, at));
    }

    /// When a look first found `point` complete; `None` if none did yet, or if that look is
    /// no longer kept.
    pub(crate) fn seen(&self, point: GpuPoint) -> Option<MonoTime> {
        if self.forgotten.is_some_and(|forgotten| point <= forgotten) {
            return None;
        }
        self.looks
            .iter()
            .find(|&&(completed, _)| completed >= point)
            .map(|&(_, at)| at)
    }

    /// The timeline was replaced (a device rebuild): what was seen of the old one is
    /// forgotten.
    pub(crate) fn clear(&mut self) {
        self.looks.clear();
        self.forgotten = None;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_resource::retire::GpuPoint;
    use koke_time::MonoTime;

    use super::{KEPT_LOOKS, SeenCompletions};

    fn at(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(1000 + ms))
    }

    fn point(n: u64) -> GpuPoint {
        GpuPoint::new(n)
    }

    /// A point is seen at the first look that found it complete: a later look that found
    /// the same or more does not move it, and a look that found less (out of order) is no
    /// sight.
    #[test]
    fn a_point_is_seen_at_the_first_look_that_found_it_complete() {
        let mut seen = SeenCompletions::default();
        seen.looked(point(1), at(1));
        seen.looked(point(1), at(2));
        seen.looked(point(3), at(4));
        seen.looked(point(2), at(5));
        seen.looked(point(3), at(6));
        assert_eq!(seen.seen(point(1)), Some(at(1)));
        assert_eq!(seen.seen(point(2)), Some(at(4)), "complete with 3");
        assert_eq!(seen.seen(point(3)), Some(at(4)));
        assert_eq!(seen.seen(point(4)), None, "not complete yet");
    }

    /// Only the latest looks are kept: a point first seen at a look let go is not told (a
    /// later look's time would be too late).
    #[test]
    fn a_sight_no_longer_kept_is_not_told() {
        let mut seen = SeenCompletions::default();
        for n in 1..=KEPT_LOOKS as u64 + 2 {
            seen.looked(point(n), at(n));
        }
        assert_eq!(seen.seen(point(1)), None);
        assert_eq!(seen.seen(point(2)), None);
        assert_eq!(seen.seen(point(3)), Some(at(3)));
        let last = KEPT_LOOKS as u64 + 2;
        assert_eq!(seen.seen(point(last)), Some(at(last)));
    }

    /// A rebuild's new timeline starts again: nothing of the old one is told.
    #[test]
    fn a_new_timeline_forgets_the_old() {
        let mut seen = SeenCompletions::default();
        seen.looked(point(5), at(1));
        seen.clear();
        assert_eq!(seen.seen(point(5)), None);
        seen.looked(point(2), at(3));
        assert_eq!(seen.seen(point(2)), Some(at(3)));
    }
}
