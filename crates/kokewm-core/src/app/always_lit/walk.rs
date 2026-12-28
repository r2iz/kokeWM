// SPDX-License-Identifier: GPL-3.0-or-later
//! Walks at a [`FakeDesk`]: what may happen next, and which of it does, the same each time.

use super::desk::{Event, FakeDesk};
use crate::output::configure::Power;

/// What may happen at a desk.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Happens<'a> {
    pub(crate) idles: bool,
    pub(crate) sleeps: bool,
    /// The monitors KMS may refuse to power on again.
    pub(crate) may_stay_off: &'a [usize],
    /// Those it may refuse to power off.
    pub(crate) may_stay_on: &'a [usize],
    /// Output-power clients ask each output by itself.
    pub(crate) clients: bool,
    /// The configuration is read again, and the lid's switch may go.
    pub(crate) reloads: bool,
}

impl Happens<'_> {
    /// What may happen next at `desk`.
    pub(crate) fn next(&self, desk: &FakeDesk) -> Vec<Event> {
        let mut events = vec![
            Event::Input,
            Event::RoundTrip,
            Event::All(Power::Off),
            Event::All(Power::On),
        ];
        if desk.will_ask_again() {
            events.push(Event::Later);
        }
        if self.reloads {
            events.extend([Event::Covers(!desk.covers()), Event::NoLid]);
        }
        let rests = desk.resting();
        if self.idles && !rests.idle {
            events.push(Event::Idle);
        }
        if self.sleeps {
            events.push(if rests.asleep {
                Event::Woken
            } else {
                Event::Sleep
            });
        }
        for (nth, monitor) in desk.monitors.iter().enumerate() {
            if monitor.head.identity.is_built_in() {
                let closed = !desk.is_lid_closed();
                events.push(Event::Lid { closed });
            } else if monitor.plugged {
                events.push(Event::Unplug(nth));
            } else {
                events.push(Event::Plug(nth));
            }
            if desk.knows(nth) && monitor.enabled && desk.has_own_power(nth) {
                events.push(Event::Named(nth, Power::Off));
                events.push(Event::Named(nth, Power::On));
            }
            if self.clients && desk.has_an_output(nth) {
                events.push(Event::Client(nth, Power::Off));
                events.push(Event::Client(nth, Power::On));
            }
            if self.reloads {
                events.push(Event::Enable(nth, !monitor.enabled));
            }
            if self.may_stay_off.contains(&nth) {
                events.push(Event::StaysOff(nth, !monitor.stays_off));
            }
            if self.may_stay_on.contains(&nth) {
                events.push(Event::StaysOn(nth, !monitor.stays_on));
            }
        }
        events
    }
}

/// The same choices each time (SplitMix64).
pub(crate) struct Random(u64);

impl Random {
    pub(crate) fn new() -> Self {
        Self(0x6b6f_6b65)
    }

    pub(crate) fn one_of<T: Copy>(&mut self, choices: &[T]) -> T {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        let nth = (z ^ (z >> 31)) % choices.len() as u64;
        choices[usize::try_from(nth).expect("below an usize")]
    }
}
