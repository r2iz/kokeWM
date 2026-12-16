// SPDX-License-Identifier: GPL-3.0-or-later
//! The repeat of a held binding (m2-plan 3.5): kokeWM's own timer, since the keys of
//! bindings never reach a client that would repeat them. One binding repeats at a time:
//! its action comes again after the keyboard's repeat delay, then at its rate, until its
//! key is released or another key is pressed.

use std::time::Duration;

use koke_time::MonoTime;
use smithay::input::keyboard::Keycode;

use super::table::Binding;

/// How keys repeat: as `wl_keyboard.repeat_info` says it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct RepeatInfo {
    /// From the press to the first repeat.
    pub(crate) delay: Duration,
    /// Repeats per second after the delay; 0 never repeats.
    pub(crate) rate_hz: u32,
}

impl Default for RepeatInfo {
    /// 600 ms and 25 Hz, until the configuration says otherwise.
    fn default() -> Self {
        Self {
            delay: Duration::from_millis(600),
            rate_hz: 25,
        }
    }
}

/// The binding that repeats.
#[derive(Clone, Debug)]
struct Repeating {
    code: Keycode,
    binding: Binding,
    next: MonoTime,
    /// Between repeats, from the [`RepeatInfo`] of its press.
    period: Duration,
}

/// Repeats one held binding: see the module documentation.
#[derive(Clone, Debug, Default)]
pub(crate) struct BindingRepeat {
    info: RepeatInfo,
    held: Option<Repeating>,
}

impl BindingRepeat {
    /// Takes `info` for the presses from now on.
    pub(crate) fn set_info(&mut self, info: RepeatInfo) {
        self.info = info;
    }

    /// Repeats `binding`, which the key `code` pressed at `at` set off, instead of any
    /// other.
    pub(crate) fn start(&mut self, code: Keycode, binding: Binding, at: MonoTime) {
        self.held = None;
        if self.info.rate_hz == 0 {
            return;
        }
        let Some(next) = at.checked_add(self.info.delay) else {
            return;
        };
        self.held = Some(Repeating {
            code,
            binding,
            next,
            period: (Duration::from_secs(1) / self.info.rate_hz).max(Duration::from_nanos(1)),
        });
    }

    /// Stops the repeat.
    pub(crate) fn stop(&mut self) {
        self.held = None;
    }

    /// Stops the repeat if `code` is the repeating key: it was released.
    pub(crate) fn released(&mut self, code: Keycode) {
        if self.held.as_ref().is_some_and(|held| held.code == code) {
            self.held = None;
        }
    }

    /// When the next repeat is due.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.held.as_ref().map(|held| held.next)
    }

    /// The repeating binding if a repeat is due by `now`, once: repeats that a late call
    /// missed are skipped, not made up in a burst.
    pub(crate) fn due(&mut self, now: MonoTime) -> Option<Binding> {
        let held = self.held.as_mut().filter(|held| held.next <= now)?;
        let binding = held.binding.clone();
        // The first repeat after `now`, on the rhythm the press set.
        let late = now.saturating_duration_since(held.next).as_nanos();
        let into_period = late % held.period.as_nanos();
        let to_next = held.period
            - Duration::from_nanos(u64::try_from(into_period).expect("less than a period"));
        match now.checked_add(to_next) {
            Some(next) => held.next = next,
            None => self.held = None,
        }
        Some(binding)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_time::{Clock, ManualClock, MonoTime};
    use smithay::input::keyboard::Keycode;

    use super::{BindingRepeat, RepeatInfo};
    use crate::input::binding::{Action, BindingSpec, ModKey, Tier};
    use crate::input::table::Binding;

    const MS: Duration = Duration::from_millis(1);

    fn at(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }

    fn binding(action: Action) -> Binding {
        Binding {
            tier: Tier::Config,
            spec: BindingSpec::parse("XF86AudioRaiseVolume", ModKey::Super).expect("a binding"),
            action,
        }
    }

    fn repeat(delay_ms: u64, rate_hz: u32) -> BindingRepeat {
        let mut repeat = BindingRepeat::default();
        repeat.set_info(RepeatInfo {
            delay: Duration::from_millis(delay_ms),
            rate_hz,
        });
        repeat
    }

    /// The configured delay, then the rate: 400 ms and 40 Hz (the user's keyboard).
    #[test]
    fn a_held_binding_repeats_after_the_delay_at_the_rate() {
        let clock = ManualClock::new(at(1000));
        let mut repeat = repeat(400, 40);
        repeat.start(
            Keycode::new(122),
            binding(Action::ReloadConfig),
            clock.now(),
        );
        assert_eq!(repeat.deadline(), Some(at(1400)));

        clock.advance(399 * MS);
        assert_eq!(repeat.due(clock.now()).map(|b| b.action), None);
        clock.advance(MS);
        assert_eq!(
            repeat.due(clock.now()).map(|b| b.action),
            Some(Action::ReloadConfig)
        );
        assert_eq!(
            repeat.due(clock.now()).map(|b| b.action),
            None,
            "once per period"
        );
        assert_eq!(repeat.deadline(), Some(at(1425)));
        clock.advance(24 * MS);
        assert_eq!(repeat.due(clock.now()).map(|b| b.action), None);
        clock.advance(MS);
        assert_eq!(
            repeat.due(clock.now()).map(|b| b.action),
            Some(Action::ReloadConfig)
        );
        assert_eq!(repeat.deadline(), Some(at(1450)));
    }

    #[test]
    fn a_late_call_repeats_once_and_keeps_the_rhythm() {
        let clock = ManualClock::new(at(0));
        let mut repeat = repeat(400, 40);
        repeat.start(Keycode::new(122), binding(Action::Lock), clock.now());

        clock.advance(510 * MS);
        assert_eq!(
            repeat.due(clock.now()).map(|b| b.action),
            Some(Action::Lock)
        );
        assert_eq!(
            repeat.due(clock.now()).map(|b| b.action),
            None,
            "the missed repeats are skipped"
        );
        assert_eq!(repeat.deadline(), Some(at(525)));

        clock.advance(15 * MS);
        assert_eq!(
            repeat.due(clock.now()).map(|b| b.action),
            Some(Action::Lock)
        );
        assert_eq!(repeat.deadline(), Some(at(550)));
    }

    #[test]
    fn the_release_of_its_key_or_a_stop_ends_the_repeat() {
        let mut repeat = repeat(400, 40);
        repeat.start(Keycode::new(122), binding(Action::Lock), at(0));
        repeat.released(Keycode::new(123));
        assert_eq!(repeat.deadline(), Some(at(400)), "another key's release");
        repeat.released(Keycode::new(122));
        assert_eq!(repeat.deadline(), None);
        assert_eq!(repeat.due(at(10_000)).map(|b| b.action), None);

        repeat.start(Keycode::new(122), binding(Action::Lock), at(0));
        repeat.stop();
        assert_eq!(repeat.due(at(10_000)).map(|b| b.action), None);
    }

    #[test]
    fn a_new_start_replaces_the_repeating_binding() {
        let mut repeat = repeat(400, 40);
        repeat.start(Keycode::new(122), binding(Action::Lock), at(0));
        repeat.start(Keycode::new(123), binding(Action::Exit), at(100));
        assert_eq!(repeat.due(at(450)).map(|b| b.action), None);
        assert_eq!(repeat.due(at(500)).map(|b| b.action), Some(Action::Exit));
        repeat.released(Keycode::new(122));
        assert_eq!(
            repeat.deadline(),
            Some(at(525)),
            "the old key is not the repeating one"
        );
    }

    #[test]
    fn a_rate_of_zero_never_repeats() {
        let mut repeat = repeat(400, 0);
        repeat.start(Keycode::new(122), binding(Action::Lock), at(0));
        assert_eq!(repeat.deadline(), None);
        assert_eq!(repeat.due(at(10_000)).map(|b| b.action), None);
    }

    #[test]
    fn new_settings_apply_from_the_next_press() {
        let mut repeat = repeat(400, 40);
        repeat.start(Keycode::new(122), binding(Action::Lock), at(0));
        repeat.set_info(RepeatInfo {
            delay: Duration::from_millis(200),
            rate_hz: 10,
        });
        assert_eq!(repeat.due(at(400)).map(|b| b.action), Some(Action::Lock));
        assert_eq!(repeat.deadline(), Some(at(425)));
        repeat.start(Keycode::new(122), binding(Action::Lock), at(1000));
        assert_eq!(repeat.deadline(), Some(at(1200)));
        assert_eq!(repeat.due(at(1200)).map(|b| b.action), Some(Action::Lock));
        assert_eq!(repeat.deadline(), Some(at(1300)));
    }
}
