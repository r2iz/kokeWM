// SPDX-License-Identifier: GPL-3.0-or-later
//! The motion of the decorations that the shares of windows' frames show (judgment-log 144.7):
//! while a shared window's decoration moves (a spring of its colors, a hover, its Captured
//! look turning), and once when it came to rest, its shares have something new to show,
//! though no client commits and no output may draw the window (a hidden one). A moving
//! window's shares are told so when it starts moving and at most once per its capture's
//! interval (its samples); one that came to rest once more, at once (its last look). Only that
//! window's shares are told: the other captures have nothing new to draw.

use std::time::Duration;

use koke_time::MonoTime;

use crate::wm::WindowId;

/// The shared windows whose decorations moved at the last follow, each with when it is sampled
/// next (`None`: past the clock's range, never by time), and when the last look of one that
/// came to rest is due.
#[derive(Debug, Default)]
pub(super) struct FrameMotion {
    moving: Vec<(WindowId, Option<MonoTime>)>,
    rested: Option<MonoTime>,
}

impl FrameMotion {
    /// Whether no shared window is moving or resting.
    pub(super) fn is_empty(&self) -> bool {
        self.moving.is_empty() && self.rested.is_none()
    }

    /// Follows at `now` the windows whose shares show their frames and whose decorations move
    /// (each with its capture's interval): the windows whose shares have something new to
    /// show now. A window that starts moving is sampled at once and then once its interval
    /// passed; one that came to rest since the last follow is sampled once more. Times that
    /// do not go forward sample nothing new.
    pub(super) fn follow(
        &mut self,
        now: MonoTime,
        moving: &[(WindowId, Duration)],
    ) -> Vec<WindowId> {
        let mut sampled = Vec::new();
        let mut next = Vec::with_capacity(moving.len());
        for &(window, every) in moving {
            match self.moving.iter().find(|(w, _)| *w == window) {
                // Sampled before, and not due yet (or never by time).
                Some(&(_, due)) if due.is_none_or(|due| now < due) => next.push((window, due)),
                _ => {
                    sampled.push(window);
                    next.push((window, now.checked_add(every)));
                }
            }
        }
        let rested: Vec<WindowId> = (self.moving.iter())
            .map(|(window, _)| *window)
            .filter(|window| moving.iter().all(|(w, _)| w != window))
            .collect();
        self.rested = (!rested.is_empty()).then_some(now);
        sampled.extend(rested);
        self.moving = next;
        sampled
    }

    /// When the next sample is due: the earliest moving window's, or at once for the last
    /// look of one that came to rest; `None` while none moves.
    pub(super) fn deadline(&self) -> Option<MonoTime> {
        let next = self.moving.iter().filter_map(|(_, due)| *due);
        next.chain(self.rested).min()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_time::MonoTime;

    use super::FrameMotion;
    use crate::wm::WindowId;

    const EVERY: Duration = Duration::from_millis(16);

    fn at(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_secs(10) + Duration::from_millis(ms))
    }

    fn window(index: u32) -> WindowId {
        WindowId::from_parts(index, 1)
    }

    /// A shared window's decoration that starts moving is sampled at once, then once a capture
    /// interval passed, not at every follow in between (a loop that runs for another reason
    /// draws nothing new for it); its next sample is the deadline.
    #[test]
    fn a_moving_decoration_is_sampled_once_per_capture_interval() {
        let mut motion = FrameMotion::default();
        let one = [(window(1), EVERY)];
        assert_eq!(motion.follow(at(0), &one), [window(1)], "it starts moving");
        assert_eq!(motion.deadline(), Some(at(16)));
        assert_eq!(motion.follow(at(0), &one), [], "the same time");
        assert_eq!(motion.follow(at(10), &one), [], "within its interval");
        assert_eq!(motion.deadline(), Some(at(16)), "not pushed back");
        assert_eq!(
            motion.follow(at(16), &one),
            [window(1)],
            "its interval passed"
        );
        assert_eq!(motion.deadline(), Some(at(32)));
    }

    /// One that came to rest is sampled once more, at once (the deadline is then), and then no
    /// more: no deadline.
    #[test]
    fn a_decoration_that_came_to_rest_is_sampled_once_more_at_once() {
        let mut motion = FrameMotion::default();
        assert_eq!(motion.follow(at(0), &[(window(1), EVERY)]), [window(1)]);
        assert_eq!(motion.follow(at(5), &[]), [window(1)], "came to rest");
        assert_eq!(motion.deadline(), Some(at(5)), "its last look at once");
        assert_eq!(motion.follow(at(6), &[]), [], "at rest");
        assert_eq!(motion.deadline(), None);
        assert_eq!(
            FrameMotion::default().follow(at(0), &[]),
            [],
            "nothing moved"
        );
    }

    /// Each window has its own samples: one coming to rest while another moves is sampled
    /// alone, and the deadline is the earliest next sample.
    #[test]
    fn each_window_is_sampled_on_its_own() {
        let mut motion = FrameMotion::default();
        let slow = Duration::from_millis(33);
        let both = [(window(1), slow), (window(2), EVERY)];
        assert_eq!(motion.follow(at(0), &both), [window(1), window(2)]);
        assert_eq!(motion.deadline(), Some(at(16)));
        assert_eq!(
            motion.follow(at(16), &both),
            [window(2)],
            "2's interval alone"
        );
        assert_eq!(
            motion.follow(at(20), &[(window(1), slow)]),
            [window(2)],
            "2 rests"
        );
        assert_eq!(motion.deadline(), Some(at(20)));
        assert_eq!(motion.follow(at(33), &[(window(1), slow)]), [window(1)]);
        assert_eq!(motion.deadline(), Some(at(66)));
    }

    /// At the end of the clock's range a moving window has no next sample (no deadline, no
    /// wake for ever), and still gets its last look when it comes to rest.
    #[test]
    fn the_end_of_time_leaves_no_deadline_and_keeps_the_last_look() {
        let end = MonoTime::from_since_origin(Duration::MAX);
        let mut motion = FrameMotion::default();
        assert_eq!(motion.follow(end, &[(window(1), EVERY)]), [window(1)]);
        assert_eq!(motion.deadline(), None, "past the clock's range");
        assert_eq!(
            motion.follow(end, &[(window(1), EVERY)]),
            [],
            "never due by time"
        );
        assert_eq!(motion.follow(end, &[]), [window(1)], "came to rest");
    }
}
