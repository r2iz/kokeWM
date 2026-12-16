// SPDX-License-Identifier: GPL-3.0-or-later
//! When a stream offers its formats again (m3-plan P5): a source whose size keeps changing
//! (an output's mode set, a window resized by hand) would make the consumer drop and make
//! its buffers at every frame. A change is offered once the source kept its size for
//! [`QUIET`], or [`LONGEST`] after the first change of a run, whichever comes first.

use std::time::Duration;

use koke_time::MonoTime;

/// How long a new offer waits for the source to stop changing.
pub const QUIET: Duration = Duration::from_millis(100);
/// How long a run of changes may hold an offer back.
pub const LONGEST: Duration = Duration::from_millis(500);

/// The offers a stream holds back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Debounce {
    /// The first and the latest change not offered yet.
    pending: Option<(MonoTime, MonoTime)>,
}

impl Debounce {
    /// Nothing held back.
    pub fn new() -> Self {
        Self::default()
    }

    /// The offer changed at `now`.
    pub fn changed(&mut self, now: MonoTime) {
        let first = self.pending.map_or(now, |(first, _)| first);
        self.pending = Some((first, now));
    }

    /// When the held-back offer is to be made, if one is held back.
    pub fn deadline(&self) -> Option<MonoTime> {
        let (first, latest) = self.pending?;
        let quiet = latest.checked_add(QUIET).unwrap_or(latest);
        let longest = first.checked_add(LONGEST).unwrap_or(first);
        Some(quiet.min(longest))
    }

    /// Whether the held-back offer is to be made at `now`; it is then no longer held back.
    pub fn due(&mut self, now: MonoTime) -> bool {
        if self.deadline().is_some_and(|at| at <= now) {
            self.pending = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use koke_time::{Clock, ManualClock};

    use super::*;

    fn clock() -> ManualClock {
        ManualClock::new(MonoTime::from_since_origin(Duration::from_secs(5)))
    }

    #[test]
    fn a_single_change_is_offered_once_the_source_is_quiet() {
        let clock = clock();
        let mut d = Debounce::new();
        assert_eq!(d.deadline(), None);
        assert!(!d.due(clock.now()));
        d.changed(clock.now());
        assert_eq!(d.deadline(), clock.now().checked_add(QUIET));
        clock.advance(QUIET - Duration::from_millis(1));
        assert!(!d.due(clock.now()));
        clock.advance(Duration::from_millis(1));
        assert!(d.due(clock.now()));
        assert!(!d.due(clock.now()), "offered once");
        assert_eq!(d.deadline(), None);
    }

    /// A resize by hand changes the size at every frame: the offer waits for the end, but
    /// never longer than half a second after the first change.
    #[test]
    fn a_run_of_changes_is_offered_at_its_end_or_after_the_longest_wait() {
        let clock = clock();
        let start = clock.now();
        let mut d = Debounce::new();
        let mut offered = Vec::new();
        for _ in 0..60 {
            d.changed(clock.now());
            clock.advance(Duration::from_millis(16));
            if d.due(clock.now()) {
                offered.push(clock.now().saturating_duration_since(start));
            }
        }
        assert_eq!(offered.len(), 1, "{offered:?}");
        assert!(offered[0] >= LONGEST && offered[0] < LONGEST + Duration::from_millis(16));
    }
}
