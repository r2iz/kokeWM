// SPDX-License-Identifier: GPL-3.0-or-later
//! When the seat counts as idle, for each watcher of it (m2-plan 3.30): a pure set of
//! timeouts keyed by `K`, driven by the times the app hands in (a `ManualClock`'s in the
//! tests). No timer per watcher and no thinning: each watcher keeps the time its countdown
//! started.
//!
//! A watcher becomes idle once no activity came for its timeout since it was added, since
//! the last activity, or since what held it back stopped (as wlroots restarts it when the
//! idle inhibitors stop), and is resumed by the next activity. What holds a watcher back is
//! an [`Inhibition`] it obeys: while one is in effect, the watcher does not become idle; one
//! that already is stays idle.

use std::collections::BTreeMap;
use std::time::Duration;

use koke_time::MonoTime;

/// What keeps the watchers from becoming idle now, or which of those a watcher obeys.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Inhibition {
    /// An idle inhibitor's surface is visible, or a program holds the idleness back over
    /// D-Bus.
    pub(crate) surfaces: bool,
    /// A fullscreen window is shown.
    pub(crate) fullscreen: bool,
    /// Nothing is shown: no output is lit.
    pub(crate) dark: bool,
}

impl Inhibition {
    /// Whether this inhibition, in effect, holds back a watcher that obeys `obeys`.
    fn holds(self, obeys: Self) -> bool {
        (self.surfaces && obeys.surfaces)
            || (self.fullscreen && obeys.fullscreen)
            || (self.dark && obeys.dark)
    }
}

/// One watcher of the seat's idleness.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Watcher {
    timeout: Duration,
    /// What holds it back (an input-only notification obeys nothing).
    obeys: Inhibition,
    /// When its countdown started.
    since: MonoTime,
    idle: bool,
}

/// The idleness of the seat for each watcher.
#[derive(Debug)]
pub(crate) struct IdleTimers<K> {
    watchers: BTreeMap<K, Watcher>,
    inhibition: Inhibition,
}

impl<K> Default for IdleTimers<K> {
    fn default() -> Self {
        Self {
            watchers: BTreeMap::new(),
            inhibition: Inhibition::default(),
        }
    }
}

impl<K: Copy + Ord> IdleTimers<K> {
    /// Adds watcher `key` (or replaces it), not idle, whose countdown of `timeout` starts at
    /// `now`, held back by what of `obeys` is in effect.
    pub(crate) fn add(&mut self, key: K, timeout: Duration, obeys: Inhibition, now: MonoTime) {
        let watcher = Watcher {
            timeout,
            obeys,
            since: now,
            idle: false,
        };
        self.watchers.insert(key, watcher);
    }

    /// Forgets watcher `key`.
    pub(crate) fn remove(&mut self, key: K) {
        self.watchers.remove(&key);
    }

    /// The user was active at `now`: every countdown starts again, and the watchers that
    /// were idle are resumed (returned, in key order).
    pub(crate) fn activity(&mut self, now: MonoTime) -> Vec<K> {
        let mut resumed = Vec::new();
        for (key, watcher) in &mut self.watchers {
            watcher.since = now;
            if std::mem::take(&mut watcher.idle) {
                resumed.push(*key);
            }
        }
        resumed
    }

    /// What is in effect from `now` on. The countdowns of the watchers it stopped holding
    /// back start again.
    pub(crate) fn set_inhibition(&mut self, inhibition: Inhibition, now: MonoTime) {
        let before = std::mem::replace(&mut self.inhibition, inhibition);
        for watcher in self.watchers.values_mut() {
            if before.holds(watcher.obeys) && !inhibition.holds(watcher.obeys) {
                watcher.since = now;
            }
        }
    }

    /// The watchers that became idle by `now` (in key order), each once.
    pub(crate) fn due(&mut self, now: MonoTime) -> Vec<K> {
        let inhibition = self.inhibition;
        let mut idled = Vec::new();
        for (key, watcher) in &mut self.watchers {
            if watcher.at(inhibition).is_some_and(|at| at <= now) {
                watcher.idle = true;
                idled.push(*key);
            }
        }
        idled
    }

    /// When [`Self::due`] has a watcher next.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.watchers
            .values()
            .filter_map(|watcher| watcher.at(self.inhibition))
            .min()
    }

    /// How many watchers there are.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.watchers.len()
    }
}

impl Watcher {
    /// When it becomes idle: never while idle, nor while `inhibition` holds it back.
    fn at(&self, inhibition: Inhibition) -> Option<MonoTime> {
        if self.idle || inhibition.holds(self.obeys) {
            return None;
        }
        // A deadline past the clock's range never comes.
        self.since.checked_add(self.timeout)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_time::{Clock, ManualClock, MonoTime};

    use super::{IdleTimers, Inhibition};

    /// Obeys the idle inhibitors' surfaces (an inhibitable notification).
    const SURFACES: Inhibition = Inhibition {
        surfaces: true,
        fullscreen: false,
        dark: false,
    };
    /// Obeys nothing (an input-only notification).
    const NOTHING: Inhibition = Inhibition {
        surfaces: false,
        fullscreen: false,
        dark: false,
    };
    /// A fullscreen window is shown.
    const FULLSCREEN: Inhibition = Inhibition {
        surfaces: false,
        fullscreen: true,
        dark: false,
    };

    fn clock() -> ManualClock {
        ManualClock::new(MonoTime::from_since_origin(Duration::from_secs(100)))
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn after(clock: &ManualClock, d: Duration) -> MonoTime {
        clock.now().checked_add(d).expect("no overflow")
    }

    #[test]
    fn a_watcher_becomes_idle_after_its_timeout_once() {
        let clock = clock();
        let mut timers = IdleTimers::default();
        timers.add(1, ms(300), SURFACES, clock.now());
        assert_eq!(timers.deadline(), Some(after(&clock, ms(300))));

        clock.advance(ms(299));
        assert!(timers.due(clock.now()).is_empty());
        clock.advance(ms(1));
        assert_eq!(timers.due(clock.now()), [1], "due at the deadline");
        assert!(timers.due(clock.now()).is_empty(), "once");
        assert_eq!(timers.deadline(), None, "nothing left to wait for");
    }

    #[test]
    fn activity_resumes_the_idle_watchers_and_restarts_every_countdown() {
        let clock = clock();
        let mut timers = IdleTimers::default();
        timers.add(1, ms(100), SURFACES, clock.now());
        timers.add(2, ms(500), SURFACES, clock.now());
        clock.advance(ms(100));
        assert_eq!(timers.due(clock.now()), [1]);

        clock.advance(ms(50));
        assert_eq!(
            timers.activity(clock.now()),
            [1],
            "only the idle one resumes"
        );
        assert_eq!(timers.deadline(), Some(after(&clock, ms(100))));

        clock.advance(ms(400));
        assert_eq!(timers.due(clock.now()), [1], "2 counts from the activity");
        clock.advance(ms(100));
        assert_eq!(timers.due(clock.now()), [2]);
        assert!(timers.activity(clock.now()).len() == 2);
        assert!(timers.activity(clock.now()).is_empty(), "resumed once");
    }

    #[test]
    fn a_zero_timeout_is_idle_as_soon_as_the_seat_is() {
        let clock = clock();
        let mut timers = IdleTimers::default();
        timers.add(1, Duration::ZERO, SURFACES, clock.now());
        assert_eq!(timers.deadline(), Some(clock.now()));
        assert_eq!(timers.due(clock.now()), [1]);
        clock.advance(ms(5));
        assert_eq!(timers.activity(clock.now()), [1]);
        assert_eq!(timers.due(clock.now()), [1], "idle again at once");
    }

    #[test]
    fn an_inhibitor_holds_the_watchers_that_obey_it_and_restarts_them_when_it_goes() {
        let clock = clock();
        let mut timers = IdleTimers::default();
        timers.add(1, ms(100), SURFACES, clock.now());
        timers.add(2, ms(100), NOTHING, clock.now());
        timers.set_inhibition(SURFACES, clock.now());
        assert_eq!(timers.deadline(), Some(after(&clock, ms(100))), "2 only");

        clock.advance(ms(1000));
        assert_eq!(
            timers.due(clock.now()),
            [2],
            "input-only ignores the inhibitor"
        );
        assert_eq!(timers.deadline(), None);

        clock.advance(ms(1000));
        timers.set_inhibition(NOTHING, clock.now());
        assert_eq!(
            timers.deadline(),
            Some(after(&clock, ms(100))),
            "the countdown starts when the inhibitor goes"
        );
        assert!(timers.due(clock.now()).is_empty());
        clock.advance(ms(100));
        assert_eq!(timers.due(clock.now()), [1]);
    }

    #[test]
    fn an_inhibitor_does_not_resume_an_idle_watcher() {
        let clock = clock();
        let mut timers = IdleTimers::default();
        timers.add(1, ms(100), SURFACES, clock.now());
        clock.advance(ms(100));
        assert_eq!(timers.due(clock.now()), [1]);

        timers.set_inhibition(SURFACES, clock.now());
        timers.set_inhibition(NOTHING, clock.now());
        clock.advance(ms(500));

        assert!(
            timers.due(clock.now()).is_empty(),
            "still idle, not idle again"
        );
        assert_eq!(timers.activity(clock.now()), [1], "activity resumes it");
    }

    #[test]
    fn activity_while_inhibited_restarts_the_countdown_too() {
        let clock = clock();
        let mut timers = IdleTimers::default();
        timers.add(1, ms(100), NOTHING, clock.now());
        timers.set_inhibition(SURFACES, clock.now());
        clock.advance(ms(80));
        assert!(timers.activity(clock.now()).is_empty());
        clock.advance(ms(80));
        assert!(timers.due(clock.now()).is_empty());
        clock.advance(ms(20));
        assert_eq!(timers.due(clock.now()), [1]);
    }

    #[test]
    fn a_removed_watcher_is_forgotten() {
        let clock = clock();
        let mut timers = IdleTimers::default();
        timers.add(1, ms(100), SURFACES, clock.now());
        timers.add(2, ms(200), SURFACES, clock.now());
        assert_eq!(timers.len(), 2);

        timers.remove(1);
        timers.remove(9);

        assert_eq!(timers.len(), 1);
        assert_eq!(timers.deadline(), Some(after(&clock, ms(200))));
        clock.advance(ms(300));
        assert_eq!(timers.due(clock.now()), [2]);
    }

    #[test]
    fn a_new_watcher_counts_from_when_it_is_added() {
        let clock = clock();
        let mut timers = IdleTimers::default();
        timers.add(1, ms(100), SURFACES, clock.now());
        clock.advance(ms(90));
        timers.add(2, ms(100), SURFACES, clock.now());
        clock.advance(ms(10));
        assert_eq!(timers.due(clock.now()), [1]);
        clock.advance(ms(90));
        assert_eq!(timers.due(clock.now()), [2]);
    }

    /// m2-plan 3.26: a watcher is held back only by what it obeys: a fullscreen window holds
    /// back the DPMS timeout (`disable_on_fullscreen`), not a notification.
    #[test]
    fn a_watcher_is_held_back_only_by_what_it_obeys() {
        let clock = clock();
        let mut timers = IdleTimers::default();
        let dpms = Inhibition {
            surfaces: true,
            fullscreen: true,
            dark: true,
        };
        timers.add(1, ms(100), SURFACES, clock.now());
        timers.add(2, ms(100), dpms, clock.now());
        timers.add(3, ms(100), NOTHING, clock.now());

        timers.set_inhibition(FULLSCREEN, clock.now());
        clock.advance(ms(1000));
        assert_eq!(
            timers.due(clock.now()),
            [1, 3],
            "2 obeys the fullscreen window"
        );

        timers.set_inhibition(SURFACES, clock.now());
        clock.advance(ms(1000));
        assert!(
            timers.due(clock.now()).is_empty(),
            "2 obeys the inhibitors too"
        );
        assert_eq!(timers.deadline(), None);
    }

    /// When what holds a watcher back stops, its countdown starts again; when something it
    /// does not obey stops, it goes on counting.
    #[test]
    fn a_countdown_starts_again_only_when_what_it_obeys_stops() {
        let clock = clock();
        let mut timers = IdleTimers::default();
        let dpms = Inhibition {
            surfaces: true,
            fullscreen: true,
            dark: true,
        };
        timers.add(1, ms(100), SURFACES, clock.now());
        timers.add(2, ms(100), dpms, clock.now());
        timers.set_inhibition(FULLSCREEN, clock.now());
        clock.advance(ms(60));

        timers.set_inhibition(NOTHING, clock.now());
        clock.advance(ms(40));
        assert_eq!(timers.due(clock.now()), [1], "1 counted on");
        assert_eq!(timers.deadline(), Some(after(&clock, ms(60))));
        clock.advance(ms(60));
        assert_eq!(
            timers.due(clock.now()),
            [2],
            "2 from the fullscreen window's end"
        );

        timers.activity(clock.now());
        timers.set_inhibition(dpms, clock.now());
        clock.advance(ms(50));
        timers.set_inhibition(SURFACES, clock.now());
        clock.advance(ms(500));
        assert!(
            timers.due(clock.now()).is_empty(),
            "both still held back by the inhibitors"
        );
    }
}
