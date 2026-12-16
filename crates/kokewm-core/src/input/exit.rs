// SPDX-License-Identifier: GPL-3.0-or-later
//! The exit binding's confirmation (m2-plan appendix A): the session ends only when the
//! exit binding is pressed twice within 2 s, so that one stray press does not end it. The
//! first press arms it; a press after the window arms it again.

use std::time::Duration;

use koke_time::MonoTime;

/// What a press of the exit binding does.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExitPress {
    /// The first press: the next one within [`ExitConfirm::WINDOW`] ends the session.
    Armed,
    /// The second press within the window: the session ends.
    Confirmed,
}

/// The exit binding's presses: see the module documentation.
#[derive(Clone, Debug, Default)]
pub(crate) struct ExitConfirm {
    /// When the press that armed it was.
    armed_at: Option<MonoTime>,
}

impl ExitConfirm {
    /// How long after the first press the second one ends the session (inclusive).
    pub(crate) const WINDOW: Duration = Duration::from_secs(2);

    /// The exit binding was pressed at `now`.
    pub(crate) fn press(&mut self, now: MonoTime) -> ExitPress {
        let within = self.armed_at.is_some_and(|armed| {
            now >= armed && now.saturating_duration_since(armed) <= Self::WINDOW
        });
        if within {
            self.armed_at = None;
            ExitPress::Confirmed
        } else {
            self.armed_at = Some(now);
            ExitPress::Armed
        }
    }

    /// Forgets the press that armed it: the next press arms it again.
    pub(crate) fn disarm(&mut self) {
        self.armed_at = None;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_time::MonoTime;

    use super::{ExitConfirm, ExitPress};

    fn at(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }

    #[test]
    fn a_disarmed_confirmation_takes_two_presses_again() {
        let mut exit = ExitConfirm::default();
        exit.press(at(0));
        exit.disarm();
        assert_eq!(exit.press(at(500)), ExitPress::Armed);
        assert_eq!(exit.press(at(1_000)), ExitPress::Confirmed);
    }

    #[test]
    fn the_second_press_within_two_seconds_confirms() {
        let mut exit = ExitConfirm::default();
        assert_eq!(exit.press(at(1_000)), ExitPress::Armed);
        assert_eq!(exit.press(at(2_500)), ExitPress::Confirmed);
    }

    #[test]
    fn a_press_two_seconds_after_the_first_still_confirms_and_a_later_one_arms_again() {
        let mut exit = ExitConfirm::default();
        exit.press(at(0));
        assert_eq!(exit.press(at(2_000)), ExitPress::Confirmed, "inclusive");

        exit.press(at(10_000));
        assert_eq!(
            exit.press(at(12_001)),
            ExitPress::Armed,
            "too late: arms again"
        );
        assert_eq!(
            exit.press(at(13_000)),
            ExitPress::Confirmed,
            "within two seconds of the press that armed it again"
        );
    }

    #[test]
    fn a_confirmation_starts_over() {
        let mut exit = ExitConfirm::default();
        exit.press(at(0));
        exit.press(at(100));
        assert_eq!(exit.press(at(200)), ExitPress::Armed, "a third press arms");
    }

    /// A clock that went back (an input time from before the arming press) is no press
    /// within the window: it arms again.
    #[test]
    fn a_press_before_the_arming_one_arms_again() {
        let mut exit = ExitConfirm::default();
        exit.press(at(5_000));
        assert_eq!(exit.press(at(4_000)), ExitPress::Armed);
        assert_eq!(exit.press(at(4_500)), ExitPress::Confirmed);
    }
}
