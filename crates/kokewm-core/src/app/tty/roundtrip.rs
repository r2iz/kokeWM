// SPDX-License-Identifier: GPL-3.0-or-later
//! `--tty-vt-roundtrip VT:AFTER[:N]`: AFTER into each active period, switch to VT; after the
//! Nth return (the third unless given), stop AFTER into the active period. Pure.

use std::time::Duration;

use koke_time::MonoTime;

/// What to arm when the session becomes active. Both kinds use the one round trip timer, and
/// `on_timer` says what is due.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum RoundtripStep {
    /// A VT switch is due at this time.
    SwitchAt(MonoTime),
    /// The session's stop is due at this time.
    StopAt(MonoTime),
    /// Nothing is due: disarm the timer.
    Nothing,
}

/// What the round trip asks when its timer fires.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum RoundtripAction {
    /// Switch to this VT.
    SwitchTo(u32),
    /// The round trips are done: stop the session (`Stop::Requested`).
    Stop,
}

/// The VT round trips of a session. It counts activations, the session's start included,
/// not switches: a switch the seat refused is not asked again, and a round trip made by hand
/// counts as one. What is due is cancelled by a pause and replaced by the next activation,
/// so the session only switches or stops in an active period.
#[derive(Debug)]
pub(crate) struct VtRoundtrip {
    vt: u32,
    after: Duration,
    /// How many times the session switches away.
    switches: u32,
    activations: u32,
    /// What is due, and when.
    due: Option<(MonoTime, RoundtripAction)>,
}

impl VtRoundtrip {
    /// `switches` round trips to `vt`, `after` into each active period.
    pub(crate) fn new(vt: u32, after: Duration, switches: u32) -> Self {
        Self {
            vt,
            after,
            switches,
            activations: 0,
            due: None,
        }
    }

    /// The session became active at `now`, which replaces what was due. The first
    /// `switches` activations arm a switch at `now + after`; every later one (the last
    /// return, or a return after a pause in the last active period) arms the stop at
    /// `now + after`. A time past the clock's range arms nothing.
    pub(crate) fn on_active(&mut self, now: MonoTime) -> RoundtripStep {
        self.activations = self.activations.saturating_add(1);
        let action = if self.activations <= self.switches {
            RoundtripAction::SwitchTo(self.vt)
        } else {
            RoundtripAction::Stop
        };
        self.due = now.checked_add(self.after).map(|at| (at, action));
        match self.due {
            Some((at, RoundtripAction::SwitchTo(_))) => RoundtripStep::SwitchAt(at),
            Some((at, RoundtripAction::Stop)) => RoundtripStep::StopAt(at),
            None => RoundtripStep::Nothing,
        }
    }

    /// The session was paused: the pending switch or stop is cancelled.
    pub(crate) fn on_pause(&mut self) {
        self.due = None;
    }

    /// The timer fired at `now`: what is due, if anything (once).
    pub(crate) fn on_timer(&mut self, now: MonoTime) -> Option<RoundtripAction> {
        let (at, action) = self.due?;
        if now < at {
            return None;
        }
        self.due = None;
        Some(action)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_time::MonoTime;

    use super::{RoundtripAction, RoundtripStep, VtRoundtrip};

    const AFTER: Duration = Duration::from_secs(20);

    fn at(secs: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_secs(secs))
    }

    /// Makes the three round trips, the first active period starting at 0 and each one 100 s
    /// after the previous.
    fn three_round_trips(roundtrip: &mut VtRoundtrip) {
        for n in 0..3 {
            roundtrip.on_active(at(n * 100));
            assert_eq!(
                roundtrip.on_timer(at(n * 100 + 20)),
                Some(RoundtripAction::SwitchTo(2))
            );
            roundtrip.on_pause();
        }
    }

    #[test]
    fn switches_after_the_delay_of_active_time() {
        let mut roundtrip = VtRoundtrip::new(2, AFTER, 3);
        assert_eq!(
            roundtrip.on_active(at(100)),
            RoundtripStep::SwitchAt(at(120))
        );
        assert_eq!(roundtrip.on_timer(at(119)), None, "not due yet");
        assert_eq!(
            roundtrip.on_timer(at(120)),
            Some(RoundtripAction::SwitchTo(2))
        );
        assert_eq!(roundtrip.on_timer(at(121)), None, "a switch is asked once");
    }

    #[test]
    fn a_pause_cancels_the_pending_switch() {
        let mut roundtrip = VtRoundtrip::new(2, AFTER, 3);
        assert_eq!(roundtrip.on_active(at(0)), RoundtripStep::SwitchAt(at(20)));
        roundtrip.on_pause();
        assert_eq!(roundtrip.on_timer(at(20)), None, "the user left first");
        assert_eq!(
            roundtrip.on_active(at(50)),
            RoundtripStep::SwitchAt(at(70)),
            "the next active period counts from its own start"
        );
        assert_eq!(roundtrip.on_timer(at(69)), None);
        assert_eq!(
            roundtrip.on_timer(at(70)),
            Some(RoundtripAction::SwitchTo(2))
        );
    }

    /// The first activation (the session's start) and the first two returns each arm a
    /// switch, AFTER into their active period.
    #[test]
    fn each_activation_rearms_it_up_to_three_times() {
        let mut roundtrip = VtRoundtrip::new(4, AFTER, 3);
        let mut now = 10;
        for switch in 1..=3 {
            assert_eq!(
                roundtrip.on_active(at(now)),
                RoundtripStep::SwitchAt(at(now + 20)),
                "activation {switch}"
            );
            assert_eq!(
                roundtrip.on_timer(at(now + 20)),
                Some(RoundtripAction::SwitchTo(4)),
                "switch {switch}"
            );
            roundtrip.on_pause();
            now += 60;
        }
    }

    /// S6a's ten round trips (`--tty-vt-roundtrip VT:AFTER:10`): ten switches, then the
    /// stop after the tenth return.
    #[test]
    fn it_switches_as_many_times_as_asked() {
        let mut roundtrip = VtRoundtrip::new(2, AFTER, 10);
        for n in 0..10 {
            assert_eq!(
                roundtrip.on_active(at(n * 100)),
                RoundtripStep::SwitchAt(at(n * 100 + 20)),
                "activation {}",
                n + 1
            );
            assert_eq!(
                roundtrip.on_timer(at(n * 100 + 20)),
                Some(RoundtripAction::SwitchTo(2))
            );
            roundtrip.on_pause();
        }
        assert_eq!(
            roundtrip.on_active(at(1000)),
            RoundtripStep::StopAt(at(1020))
        );
        assert_eq!(roundtrip.on_timer(at(1020)), Some(RoundtripAction::Stop));
    }

    #[test]
    fn after_the_third_return_it_stops_after_the_delay() {
        let mut roundtrip = VtRoundtrip::new(2, AFTER, 3);
        three_round_trips(&mut roundtrip);
        assert_eq!(roundtrip.on_active(at(300)), RoundtripStep::StopAt(at(320)));
        assert_eq!(roundtrip.on_timer(at(319)), None, "not due yet");
        assert_eq!(roundtrip.on_timer(at(320)), Some(RoundtripAction::Stop));
        assert_eq!(roundtrip.on_timer(at(321)), None, "the stop is asked once");
    }

    /// The session never ends while another VT is shown: a pause in the last active period
    /// cancels the stop, and the next active period arms it again.
    #[test]
    fn a_pause_before_the_stop_puts_it_off_to_the_next_active_period() {
        let mut roundtrip = VtRoundtrip::new(2, AFTER, 3);
        three_round_trips(&mut roundtrip);
        assert_eq!(roundtrip.on_active(at(300)), RoundtripStep::StopAt(at(320)));
        roundtrip.on_pause();
        assert_eq!(roundtrip.on_timer(at(320)), None, "paused: no stop");
        assert_eq!(roundtrip.on_active(at(400)), RoundtripStep::StopAt(at(420)));
        assert_eq!(roundtrip.on_timer(at(419)), None);
        assert_eq!(roundtrip.on_timer(at(420)), Some(RoundtripAction::Stop));
    }

    /// Counting activations, not switches: a switch the seat refused is not retried, and a
    /// round trip the user made by hand counts as one.
    #[test]
    fn a_switch_that_did_not_happen_is_not_asked_again() {
        let mut roundtrip = VtRoundtrip::new(2, AFTER, 3);
        roundtrip.on_active(at(0));
        assert_eq!(
            roundtrip.on_timer(at(20)),
            Some(RoundtripAction::SwitchTo(2))
        );
        assert_eq!(roundtrip.on_timer(at(40)), None);
    }

    /// Two activations without a pause between them: the second active period's own delay
    /// counts, not the first's.
    #[test]
    fn an_activation_replaces_the_pending_switch() {
        let mut roundtrip = VtRoundtrip::new(2, AFTER, 3);
        assert_eq!(roundtrip.on_active(at(0)), RoundtripStep::SwitchAt(at(20)));
        assert_eq!(roundtrip.on_active(at(10)), RoundtripStep::SwitchAt(at(30)));
        assert_eq!(roundtrip.on_timer(at(20)), None, "the first delay is gone");
        assert_eq!(
            roundtrip.on_timer(at(30)),
            Some(RoundtripAction::SwitchTo(2))
        );
    }

    #[test]
    fn a_delay_past_the_end_of_time_never_switches() {
        let mut roundtrip = VtRoundtrip::new(2, Duration::MAX, 3);
        assert_eq!(roundtrip.on_active(at(1)), RoundtripStep::Nothing);
        assert_eq!(roundtrip.on_timer(at(u64::MAX)), None);
    }

    /// An activation that arms nothing (its time is past the clock's range) also drops the
    /// switch an earlier activation armed.
    #[test]
    fn an_activation_that_arms_nothing_drops_the_pending_switch() {
        let mut roundtrip = VtRoundtrip::new(2, Duration::MAX - Duration::from_secs(100), 3);
        let first = at(0).checked_add(Duration::MAX - Duration::from_secs(100));
        assert_eq!(
            roundtrip.on_active(at(0)),
            RoundtripStep::SwitchAt(first.unwrap())
        );
        assert_eq!(roundtrip.on_active(at(200)), RoundtripStep::Nothing);
        let end_of_time = MonoTime::from_since_origin(Duration::MAX);
        assert_eq!(roundtrip.on_timer(end_of_time), None);
    }
}
