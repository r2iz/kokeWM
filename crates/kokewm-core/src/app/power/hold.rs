// SPDX-License-Identifier: GPL-3.0-or-later
//! Why a monitor is off, and which ask lets it on again (m6-plan 3.24, ADR-030 decision 24,
//! J-397): the reasons it is held off, each undone only by its own way back. A monitor with
//! any reason is off. The ask that comes last wins (no client holds a monitor for itself),
//! and the reasons are never saved.

use crate::output::configure::Power;

/// The reasons a monitor is held off: none, or any of them.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct PowerHold {
    /// Asked off from outside: an output-power client, or kokectl's `output … power off`.
    external: bool,
    /// The built-in DPMS timeout (`[power] dpms_timeout`).
    idle: bool,
    /// logind's sleep: the monitors on as the machine went to sleep (`app::sleep`).
    sleep: bool,
    /// The backend refused to let it on, and was not asked since. What undoes the other reasons
    /// asks it again; with none, only an ask in so many words does, or nothing being lit.
    refused: bool,
}

/// What the session itself has every monitor off for as long as it lasts.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Resting {
    /// The DPMS timeout passed, and the user was not active since.
    pub(crate) idle: bool,
    /// The machine goes to sleep, sleeps, or is not known to be awake.
    pub(crate) asleep: bool,
}

/// Who asks a monitor's power, and which way.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum PowerAsk {
    /// Off, from outside (an output-power client, kokectl).
    ExternalOff,
    /// Off, by the built-in DPMS timeout.
    IdleOff,
    /// Off, before logind's sleep.
    SleepOff,
    /// On, asked for in so many words (an output-power client, kokectl): lets on what was
    /// asked off from outside or by the timeout, but not what the sleep holds off (unless the
    /// machine still waits to sleep, [`Self::Resume`] is asked with it: `app::sleep`).
    ExplicitOn,
    /// On, by the user's input (`[power] wake_on_input`): lets on only what the timeout put
    /// off.
    Wake,
    /// On, after the sleep: lets on only what the sleep put off.
    Resume,
    /// On, for no other monitor shows the desktop (`app::always_lit`): lets on what
    /// [`Self::ExplicitOn`] does, though nobody asks it.
    AlwaysLit,
}

impl PowerAsk {
    /// The ask for `power` in so many words: [`Self::ExternalOff`] or [`Self::ExplicitOn`].
    pub(crate) fn explicit(power: Power) -> Self {
        match power {
            Power::Off => Self::ExternalOff,
            Power::On => Self::ExplicitOn,
        }
    }

    /// Why it asks, for the log: `external`, `idle`, `sleep` (the reasons it adds), or
    /// `explicit`, `input`, `resume`, `always-lit` (the ways back).
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::ExternalOff => "external",
            Self::IdleOff => "idle",
            Self::SleepOff => "sleep",
            Self::ExplicitOn => "explicit",
            Self::Wake => "input",
            Self::Resume => "resume",
            Self::AlwaysLit => "always-lit",
        }
    }

    /// The way it asks: off, or on (which lets on only what its reasons held off).
    pub(crate) fn power(self) -> Power {
        match self {
            Self::ExternalOff | Self::IdleOff | Self::SleepOff => Power::Off,
            Self::ExplicitOn | Self::Wake | Self::Resume | Self::AlwaysLit => Power::On,
        }
    }

    /// Whether a user or a program asks it in so many words.
    pub(crate) fn is_from_outside(self) -> bool {
        matches!(self, Self::ExternalOff | Self::ExplicitOn)
    }

    /// Whether it undoes only what the session itself put off (the timeout, the sleep). Nobody
    /// asks that again for a monitor whose output went meanwhile, so it outlives the output.
    pub(crate) fn is_way_back(self) -> bool {
        matches!(self, Self::Wake | Self::Resume)
    }

    /// Whether this ask, made after `earlier`, leaves nothing of `earlier` standing: it adds
    /// or takes away every reason `earlier` does. Asks with those a later one supersedes
    /// left out hold a monitor as they all do, so that a monitor's asks never pile up.
    pub(crate) fn supersedes(self, earlier: Self) -> bool {
        let touched = self.reasons();
        earlier
            .reasons()
            .iter()
            .all(|reason| touched.contains(reason))
    }

    /// The reasons it adds or takes away.
    fn reasons(self) -> &'static [Reason] {
        match self {
            Self::ExternalOff => &[Reason::External],
            Self::IdleOff | Self::Wake => &[Reason::Idle],
            Self::SleepOff | Self::Resume => &[Reason::Sleep],
            Self::ExplicitOn | Self::AlwaysLit => &[Reason::External, Reason::Idle],
        }
    }
}

/// One reason of a [`PowerHold`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Reason {
    External,
    Idle,
    Sleep,
}

impl PowerHold {
    /// A hold for `resting` alone.
    pub(crate) fn resting(resting: Resting) -> Self {
        Self {
            idle: resting.idle,
            sleep: resting.asleep,
            ..Self::default()
        }
    }

    /// This hold and the `other`: a monitor either holds off is off for the reasons of both.
    #[must_use]
    pub(crate) fn and(self, other: Self) -> Self {
        Self {
            external: self.external || other.external,
            idle: self.idle || other.idle,
            sleep: self.sleep || other.sleep,
            refused: self.refused || other.refused,
        }
    }

    /// This hold after `ask`: an off adds its reason, an on takes away the reasons it may.
    #[must_use]
    pub(crate) fn asked(self, ask: PowerAsk) -> Self {
        let on = |held: Self, in_so_many_words: bool| {
            let is_asked = in_so_many_words || held != self;
            let others = held.external || held.idle || held.sleep;
            Self {
                refused: held.refused && (others || !is_asked),
                ..held
            }
        };
        match ask {
            PowerAsk::ExternalOff => Self {
                external: true,
                ..self
            },
            PowerAsk::IdleOff => Self { idle: true, ..self },
            PowerAsk::SleepOff => Self {
                sleep: true,
                ..self
            },
            PowerAsk::ExplicitOn | PowerAsk::AlwaysLit => {
                let held = Self {
                    external: false,
                    idle: false,
                    ..self
                };
                on(held, true)
            }
            PowerAsk::Wake => {
                let held = Self {
                    idle: false,
                    ..self
                };
                on(held, false)
            }
            PowerAsk::Resume => {
                let held = Self {
                    sleep: false,
                    ..self
                };
                on(held, false)
            }
        }
    }

    /// This hold, the one asked of a monitor, after the backend refused the power step it led
    /// to, the monitor showing `shown`. `asked` is the last on asked of it with the hold
    /// before that ask, when an ask led to the step (CP-M6-3 G1-1). On is no reason. Off
    /// after the input's wake, the sleep's end or an on nobody asked is the hold before it, when
    /// that held the monitor (J-4017 (a): the next input, or the next sign that the sleep is over,
    /// asks it again). Off otherwise keeps the reasons left, else is for the refusal alone, so that
    /// only the explicit on asks it again (J-3613 (a)).
    #[must_use]
    pub(crate) fn after_refused(self, asked: Option<(PowerAsk, Self)>, shown: Power) -> Self {
        match (shown, asked) {
            (Power::On, _) => Self::default(),
            (
                Power::Off,
                Some((PowerAsk::Wake | PowerAsk::Resume | PowerAsk::AlwaysLit, before)),
            ) if before.is_held() => Self {
                refused: true,
                ..before
            },
            (Power::Off, _) if self.is_held() => self,
            (Power::Off, _) => Self {
                refused: true,
                ..Self::default()
            },
        }
    }

    /// This hold once the monitor is unplugged: what the backend refused then says nothing of it once
    /// it is back, and nor does the idleness or the sleep that was over as it was asked on.
    #[must_use]
    pub(crate) fn unplugged(self) -> Self {
        if !self.refused {
            return self;
        }
        Self {
            external: self.external,
            ..Self::default()
        }
    }

    /// Whether someone put it off: nothing but an ask in so many words lets it on.
    pub(crate) fn is_from_outside(self) -> bool {
        self.external
    }

    /// Whether the backend refused to let it on, the last time it was asked.
    pub(crate) fn is_refused(self) -> bool {
        self.refused
    }

    /// Whether `way_back` ends a reason it is held off for.
    pub(crate) fn waits_for(self, way_back: PowerAsk) -> bool {
        match way_back {
            PowerAsk::Wake => self.idle,
            PowerAsk::Resume => self.sleep,
            _ => false,
        }
    }

    /// Whether the machine's sleep holds the monitor off.
    pub(crate) fn is_for_sleep(self) -> bool {
        self.sleep
    }

    /// Whether it is off only until the idleness or the sleep ends, for all that is known: it was
    /// not put off from outside, and the backend did not refuse to let it on again.
    pub(crate) fn ends_by_itself(self) -> bool {
        (self.idle || self.sleep) && !self.external && !self.refused
    }

    /// Off while any reason holds, else on.
    pub(crate) fn power(self) -> Power {
        if self.is_held() {
            Power::Off
        } else {
            Power::On
        }
    }

    /// Whether any reason holds the monitor off.
    pub(crate) fn is_held(self) -> bool {
        self.external || self.idle || self.sleep || self.refused
    }
}

#[cfg(test)]
mod tests {
    use super::{PowerAsk, PowerHold};
    use crate::output::configure::Power;

    const ASKS: [PowerAsk; 7] = [
        PowerAsk::ExternalOff,
        PowerAsk::IdleOff,
        PowerAsk::SleepOff,
        PowerAsk::ExplicitOn,
        PowerAsk::Wake,
        PowerAsk::Resume,
        PowerAsk::AlwaysLit,
    ];

    fn hold(external: bool, idle: bool, sleep: bool) -> PowerHold {
        PowerHold {
            external,
            idle,
            sleep,
            refused: false,
        }
    }

    fn refused(held: PowerHold) -> PowerHold {
        PowerHold {
            refused: true,
            ..held
        }
    }

    /// Every hold there can be: each reason on or off.
    fn every_hold() -> impl Iterator<Item = PowerHold> {
        (0..8u8).map(|bits| hold(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0))
    }

    /// ADR-030 decision 24: an off adds its own reason and keeps the others; the explicit on
    /// takes away the outside's and the timeout's, the input's wake only the timeout's, and
    /// logind's wake only the sleep's.
    #[test]
    fn each_ask_adds_or_takes_away_only_its_own_reasons() {
        for before in every_hold() {
            let PowerHold {
                external,
                idle,
                sleep,
                ..
            } = before;
            let expected = [
                (PowerAsk::ExternalOff, hold(true, idle, sleep)),
                (PowerAsk::IdleOff, hold(external, true, sleep)),
                (PowerAsk::SleepOff, hold(external, idle, true)),
                (PowerAsk::ExplicitOn, hold(false, false, sleep)),
                (PowerAsk::Wake, hold(external, false, sleep)),
                (PowerAsk::Resume, hold(external, idle, false)),
                (PowerAsk::AlwaysLit, hold(false, false, sleep)),
            ];
            for (ask, after) in expected {
                assert_eq!(before.asked(ask), after, "{before:?} after {ask:?}");
            }
        }
    }

    /// A monitor is off while any reason holds it, and on with none.
    #[test]
    fn a_monitor_is_off_while_any_reason_holds_it() {
        for held in every_hold() {
            let any = held.external || held.idle || held.sleep;
            assert_eq!(held.is_held(), any, "{held:?}");
            let power = if any { Power::Off } else { Power::On };
            assert_eq!(held.power(), power, "{held:?}");
        }
        assert_eq!(PowerHold::default().power(), Power::On, "none by default");
    }

    /// m6-plan 12.10 (a): a monitor asked off from outside stays off through the input's
    /// wake, one the timeout put off comes on, and one both put off waits for the outside's
    /// on; the explicit on lets both on, but not a monitor the sleep holds, which logind's
    /// wake lets on.
    #[test]
    fn the_input_wakes_only_what_the_timeout_put_off() {
        let none = PowerHold::default();
        let off = |asks: &[PowerAsk]| asks.iter().fold(none, |held, &ask| held.asked(ask));

        assert_eq!(
            off(&[PowerAsk::ExternalOff, PowerAsk::Wake]).power(),
            Power::Off
        );
        assert_eq!(off(&[PowerAsk::IdleOff, PowerAsk::Wake]).power(), Power::On);
        let both = off(&[PowerAsk::ExternalOff, PowerAsk::IdleOff]);
        assert_eq!(both.asked(PowerAsk::Wake).power(), Power::Off);
        assert_eq!(both.asked(PowerAsk::ExplicitOn).power(), Power::On);
        let asleep = off(&[PowerAsk::IdleOff, PowerAsk::SleepOff]);
        assert_eq!(asleep.asked(PowerAsk::ExplicitOn).power(), Power::Off);
        assert_eq!(asleep.asked(PowerAsk::Wake).power(), Power::Off);
        assert_eq!(
            asleep.asked(PowerAsk::Resume).power(),
            Power::Off,
            "the timeout's"
        );
        assert_eq!(
            asleep.asked(PowerAsk::Resume).asked(PowerAsk::Wake).power(),
            Power::On
        );
    }

    /// The last ask wins: an on undoes the off before it (of its own reasons), whatever asked
    /// that off; asking the same twice is asking it once.
    #[test]
    fn asking_twice_is_asking_once() {
        for held in every_hold() {
            for ask in ASKS {
                assert_eq!(
                    held.asked(ask).asked(ask),
                    held.asked(ask),
                    "{held:?} {ask:?}"
                );
            }
        }
    }

    /// CP-M6-3 G1-1 (J-4017 (a), J-3613 (a)): the backend refused the power step of `ask`,
    /// made of every hold there can be. An off refused leaves the monitor on with no reason;
    /// the input's wake refused leaves it the timeout's again, so that the next input asks it
    /// again (not as if asked off from outside, which only the explicit on lets on), and the
    /// sleep's end refused leaves it the sleep's, and so on for an on that nobody asked; the
    /// explicit on refused holds it for that alone.
    #[test]
    fn hold_after_each_refused_step() {
        let stays_off = refused(PowerHold::default());
        for before in every_hold() {
            for ask in ASKS {
                let asked = before.asked(ask);
                let shown = before.power();
                if asked.power() == shown {
                    continue;
                }
                let after = asked.after_refused(Some((ask, before)), shown);
                let expected = match ask {
                    PowerAsk::ExternalOff | PowerAsk::IdleOff | PowerAsk::SleepOff => {
                        PowerHold::default()
                    }
                    PowerAsk::Wake | PowerAsk::Resume | PowerAsk::AlwaysLit => refused(before),
                    PowerAsk::ExplicitOn => stays_off,
                };
                assert_eq!(after, expected, "{before:?} refused {ask:?}");
                assert_eq!(after.power(), shown, "{before:?} refused {ask:?}");
                let woken = after.asked(PowerAsk::Wake).power();
                let timeouts = before == hold(false, true, false);
                let input_again = if timeouts && ask != PowerAsk::ExplicitOn {
                    Power::On
                } else {
                    shown
                };
                assert_eq!(woken, input_again, "{before:?} refused {ask:?}, then input");
            }
        }
    }

    /// The four rules of a refused power step, for every hold it leaves, every ask (or none:
    /// a step no ask of this configuration made) and either power the head shows: on is no
    /// reason; off after the input's wake or the sleep's end is the hold before it, when that
    /// held the monitor; off keeps the reasons left, else is the refusal's. The hold agrees
    /// with what the head shows.
    #[test]
    fn hold_after_refused_every_hold_ask_and_shown_power() {
        let asks = ASKS.map(Some).into_iter().chain([None]);
        for asks_of in asks {
            for before in every_hold() {
                let now = asks_of.map_or(before, |ask| before.asked(ask));
                for shown in [Power::On, Power::Off] {
                    let after = now.after_refused(asks_of.map(|ask| (ask, before)), shown);
                    let expected = match (shown, asks_of) {
                        (Power::On, _) => PowerHold::default(),
                        (
                            Power::Off,
                            Some(PowerAsk::Wake | PowerAsk::Resume | PowerAsk::AlwaysLit),
                        ) if before.is_held() => refused(before),
                        (Power::Off, _) if now.is_held() => now,
                        (Power::Off, _) => refused(PowerHold::default()),
                    };
                    assert_eq!(
                        after, expected,
                        "{now:?} {asks_of:?} from {before:?}, {shown:?}"
                    );
                    assert_eq!(after.power(), shown, "{now:?} {asks_of:?} {shown:?}");
                }
            }
        }
    }

    /// What is off for the idleness or a sleep comes on once that ends, but for what was put off
    /// from outside too, or what the backend refused to let on.
    #[test]
    fn a_refused_wake_does_not_end_by_itself() {
        for held in every_hold() {
            let ends = held.is_held() && !held.is_from_outside();
            assert_eq!(held.ends_by_itself(), ends, "{held:?}");
            assert!(!refused(held).ends_by_itself(), "{held:?}");
            assert_eq!(refused(held).is_from_outside(), held.is_from_outside());
        }
    }

    /// A refusal stands until the monitor is asked on: once nothing else holds it, and only in so
    /// many words, or as nothing is lit, if nothing else held it.
    #[test]
    fn a_refused_monitor_is_tried_again_by_what_lets_it_on() {
        for held in every_hold() {
            for ask in ASKS {
                let after = held.asked(ask);
                let lets_on = held.is_held() && !after.is_held();
                let in_so_many_words = matches!(ask, PowerAsk::ExplicitOn | PowerAsk::AlwaysLit);
                let is_tried = lets_on || (in_so_many_words && !after.is_held());
                let expected = if is_tried { after } else { refused(after) };
                assert_eq!(refused(held).asked(ask), expected, "{held:?} {ask:?}");
            }
        }
    }

    /// A monitor that was refused, and is plugged in again, is held by nothing but whoever put it off.
    #[test]
    fn a_monitor_that_was_unplugged_may_be_let_on() {
        for held in every_hold() {
            assert_eq!(held.unplugged(), held);
            let after = refused(held).unplugged();
            assert_eq!(after, hold(held.external, false, false), "{held:?}");
        }
    }

    /// kokectl's `output … power` and an output-power client ask in so many words.
    #[test]
    fn an_explicit_ask_is_the_outsides_off_or_the_explicit_on() {
        assert_eq!(PowerAsk::explicit(Power::Off), PowerAsk::ExternalOff);
        assert_eq!(PowerAsk::explicit(Power::On), PowerAsk::ExplicitOn);
        for ask in ASKS {
            assert_eq!(
                PowerAsk::explicit(ask.power()).power(),
                ask.power(),
                "{ask:?}"
            );
        }
    }

    /// Every sequence of asks of up to `len`.
    fn sequences(len: usize) -> Vec<Vec<PowerAsk>> {
        let mut level = vec![Vec::new()];
        let mut all = level.clone();
        for _ in 0..len {
            level = level
                .iter()
                .flat_map(|seq| {
                    ASKS.iter().map(move |&ask| {
                        let mut seq: Vec<PowerAsk> = seq.clone();
                        seq.push(ask);
                        seq
                    })
                })
                .collect();
            all.extend(level.iter().cloned());
        }
        all
    }

    /// `asks` with each ask a later one supersedes left out, as the state keeps them.
    fn compacted(asks: &[PowerAsk]) -> Vec<PowerAsk> {
        asks.iter().fold(Vec::new(), |mut kept, &ask| {
            kept.retain(|&earlier| !ask.supersedes(earlier));
            kept.push(ask);
            kept
        })
    }

    /// m6-plan W8: the asks a later one supersedes can be left out (the state keeps a
    /// monitor's asks so between two loop iterations): every hold after the asks left is
    /// the hold after them all, and no more asks are left than there are kinds of ask.
    #[test]
    fn hold_the_asks_a_later_one_supersedes_change_nothing() {
        for asks in sequences(4) {
            let left = compacted(&asks);
            assert!(left.len() <= ASKS.len(), "{asks:?} left {left:?}");
            for before in every_hold() {
                let fold = |asks: &[PowerAsk]| asks.iter().fold(before, |h, &a| h.asked(a));
                assert_eq!(fold(&left), fold(&asks), "{before:?}: {asks:?} as {left:?}");
            }
        }
        assert!(PowerAsk::ExplicitOn.supersedes(PowerAsk::ExternalOff));
        assert!(PowerAsk::ExplicitOn.supersedes(PowerAsk::IdleOff));
        assert!(
            !PowerAsk::ExternalOff.supersedes(PowerAsk::ExplicitOn),
            "the timeout's"
        );
        assert!(!PowerAsk::Wake.supersedes(PowerAsk::ExternalOff));
        assert_eq!(
            compacted(&[PowerAsk::ExternalOff, PowerAsk::ExplicitOn].repeat(50)),
            [PowerAsk::ExplicitOn],
            "a client's off and on, over and over"
        );
    }
}
