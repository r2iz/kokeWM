// SPDX-License-Identifier: GPL-3.0-or-later
//! `--tty-hdr-toggle T1,T2,...`: the HDR mode an output is asked to show, as a step function
//! of the time since the start that each Tn toggles. Pure.

use std::time::Duration;

use super::color::HdrMode;

/// The HDR mode over time: the initial mode from the start, toggled at each toggle time.
/// What the output shows can differ (a switch takes time, and a failed one rolls back);
/// the schedule says only what is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HdrSchedule {
    initial: HdrMode,
    /// After the start and strictly increasing.
    toggles: Vec<Duration>,
}

/// The toggle times do not make a schedule.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum HdrScheduleError {
    /// A toggle at the start, where the initial mode is shown.
    #[error("a toggle at the start")]
    AtStart,
    /// A toggle at or before the one listed before it.
    #[error("the toggle at {0:?} does not come after the one before it")]
    NotIncreasing(Duration),
}

impl HdrSchedule {
    /// `initial` from the start, toggled at each of `toggles` (from the start, increasing).
    pub(crate) fn new(initial: HdrMode, toggles: Vec<Duration>) -> Result<Self, HdrScheduleError> {
        let mut after = Duration::ZERO;
        for &at in &toggles {
            if at == Duration::ZERO {
                return Err(HdrScheduleError::AtStart);
            }
            if at <= after {
                return Err(HdrScheduleError::NotIncreasing(at));
            }
            after = at;
        }
        Ok(Self { initial, toggles })
    }

    /// `initial` from the start, never toggled.
    pub(crate) fn starting_at(initial: HdrMode) -> Self {
        Self {
            initial,
            toggles: Vec::new(),
        }
    }

    /// This schedule's toggles, from `initial` (M2 B4: what the app wants of a head, toggled
    /// as the command line asks).
    pub(crate) fn starting(&self, initial: HdrMode) -> Self {
        Self {
            initial,
            toggles: self.toggles.clone(),
        }
    }

    /// The mode at the start.
    #[cfg(test)]
    pub(crate) fn initial(&self) -> HdrMode {
        self.initial
    }

    /// The mode asked for `since_start` after the start: a toggle at that time has happened.
    pub(crate) fn mode_at(&self, since_start: Duration) -> HdrMode {
        let passed = self.toggles.partition_point(|&at| at <= since_start);
        if passed % 2 == 0 {
            self.initial
        } else {
            self.initial.toggled()
        }
    }

    /// Whether HDR is asked for at any time.
    pub(crate) fn asks_for_hdr(&self) -> bool {
        self.initial == HdrMode::On || !self.toggles.is_empty()
    }

    /// The first toggle after `since_start`, if any.
    pub(crate) fn next_toggle(&self, since_start: Duration) -> Option<Duration> {
        let passed = self.toggles.partition_point(|&at| at <= since_start);
        self.toggles.get(passed).copied()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{HdrSchedule, HdrScheduleError};
    use crate::app::tty::color::HdrMode;

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn schedule(initial: HdrMode, toggles: &[u64]) -> HdrSchedule {
        HdrSchedule::new(initial, toggles.iter().copied().map(secs).collect()).unwrap()
    }

    /// S4's `hdr-toggle`: SDR at the start, `--tty-hdr-toggle 20,40,60` (HDR, SDR, HDR).
    #[test]
    fn each_toggle_flips_the_mode_from_its_time_on() {
        let schedule = schedule(HdrMode::Off, &[20, 40, 60]);

        assert_eq!(schedule.initial(), HdrMode::Off);
        let modes: Vec<_> = [0, 19, 20, 39, 40, 59, 60, 80]
            .map(|s| schedule.mode_at(secs(s)))
            .into();
        use HdrMode::{Off, On};
        assert_eq!(modes, [Off, Off, On, On, Off, Off, On, On]);
        assert_eq!(
            schedule.mode_at(secs(20) - Duration::from_nanos(1)),
            Off,
            "a toggle happens at its time, not before"
        );
    }

    #[test]
    fn the_next_toggle_is_the_first_after_now() {
        let schedule = schedule(HdrMode::On, &[10, 25]);

        assert_eq!(schedule.next_toggle(Duration::ZERO), Some(secs(10)));
        assert_eq!(schedule.next_toggle(secs(9)), Some(secs(10)));
        assert_eq!(
            schedule.next_toggle(secs(10)),
            Some(secs(25)),
            "the toggle at now is due already"
        );
        assert_eq!(schedule.next_toggle(secs(25)), None);
        assert_eq!(schedule.next_toggle(secs(1000)), None);
        assert_eq!(schedule.mode_at(secs(10)), HdrMode::Off);
        assert_eq!(schedule.mode_at(secs(25)), HdrMode::On);
    }

    #[test]
    fn without_toggles_the_initial_mode_stays() {
        for initial in [HdrMode::Off, HdrMode::On] {
            let schedule = schedule(initial, &[]);
            assert_eq!(schedule.mode_at(Duration::ZERO), initial);
            assert_eq!(schedule.mode_at(secs(600)), initial);
            assert_eq!(schedule.next_toggle(Duration::ZERO), None);
        }
    }

    /// HDR is asked for at some time: from the start, or at a toggle (every toggle from SDR
    /// is one to HDR).
    #[test]
    fn a_schedule_asks_for_hdr_from_the_start_or_at_a_toggle() {
        assert!(!schedule(HdrMode::Off, &[]).asks_for_hdr());
        assert!(schedule(HdrMode::On, &[]).asks_for_hdr());
        assert!(schedule(HdrMode::Off, &[20]).asks_for_hdr());
        assert!(schedule(HdrMode::On, &[20, 40]).asks_for_hdr());
    }

    #[test]
    fn toggles_come_after_the_start_and_increase() {
        let new = |toggles: &[u64]| {
            HdrSchedule::new(HdrMode::Off, toggles.iter().copied().map(secs).collect())
        };
        assert_eq!(new(&[0, 10]), Err(HdrScheduleError::AtStart));
        assert_eq!(
            new(&[10, 10]),
            Err(HdrScheduleError::NotIncreasing(secs(10)))
        );
        assert_eq!(
            new(&[10, 30, 20]),
            Err(HdrScheduleError::NotIncreasing(secs(20)))
        );
        assert!(new(&[1, 2, 3]).is_ok());
        assert!(
            HdrSchedule::new(HdrMode::Off, vec![Duration::from_millis(1)]).is_ok(),
            "any time after the start"
        );
    }
}
