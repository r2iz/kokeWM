// SPDX-License-Identifier: GPL-3.0-or-later
//! The rule, whatever happens at a desk and in whatever order: as long as KMS lights one of its
//! monitors, one shows the desktop, unless the user put them all off, or it is off for the
//! idleness or a sleep. [`Asked`] keeps its own account of what was asked, and what KMS lights is
//! the [`Monitor`]'s: the rule is not looked up in what it checks.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::iter::successors;
use std::time::Duration;

use koke_time::MonoTime;

use super::Retry;
use super::desk::{Event, FakeDesk, Monitor, Takes, modes};
use super::walk::{Happens, Random};
use crate::output::configure::{HeadId, Power};

/// Whether someone put all off that could show the desktop, and nothing calls for light since.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
enum AllOff {
    #[default]
    No,
    /// Each by its name, but for one that KMS did not let on: it may light, but whether they are
    /// to be lit for it depends on whether that was tried.
    ButOneThatStaysOff,
    /// Each by its name: they stay off.
    ByName,
    /// At once: nothing is to be lit.
    AtOnce,
}

/// The session rests: all monitors are off but those that were asked on since.
type Rest = Option<BTreeSet<usize>>;

/// What was asked of the monitors, by their places, as whoever asked it means it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct Asked {
    /// Those someone put off, and that are not on since.
    off: BTreeSet<usize>,
    all_off: AllOff,
    /// Those that showed the desktop, on or off, as all were put off at once.
    showed: BTreeSet<usize>,
    /// Whether these are off for someone is open: panels that were put off, were to take over under
    /// the lid, and KMS did not let on; monitors that went as they were off; and all others there
    /// were as one came or was disabled after all were put off at once.
    maybe_off: BTreeSet<usize>,
    /// Until the next input.
    idle: Rest,
    /// Until the machine is awake.
    asleep: Rest,
    /// KMS would light these again by now, but nothing has happened to try it.
    mended: BTreeSet<usize>,
}

impl Asked {
    /// What `event` asks of the monitors of `before`, on which it led to `after`.
    fn follow(&mut self, event: Event, before: &FakeDesk, after: &FakeDesk) {
        let places = 0..before.monitors.len();
        let driven: Vec<usize> = places
            .clone()
            .filter(|&nth| before.is_driven(nth))
            .collect();
        let could_show = places.clone().filter(|&nth| {
            let monitor = &before.monitors[nth];
            let is_there = before.knows(nth) && monitor.enabled;
            is_there && monitor.takes != Takes::Nothing && !follows_another(before, nth)
        });
        let could_show: Vec<usize> = could_show.collect();
        match event {
            Event::Named(nth, Power::Off) => {
                self.off.insert(nth);
                // A panel that is off for the lid takes over, whatever was asked of it before.
                let covers = before.is_lid_closed() && before.covers();
                let covered = places.clone().find(|&panel| {
                    let monitor = &before.monitors[panel];
                    let is_panel = covers && monitor.head.identity.is_built_in();
                    let is_dark = monitor.enabled && !before.is_driven(panel) && panel != nth;
                    is_panel && is_dark && !follows_another(before, panel)
                });
                // Those put off with all others are put off, as one is lit again.
                if self.all_off == AllOff::AtOnce && covered.is_some() {
                    self.off.extend(&driven);
                }
                let mut others = could_show;
                others.retain(|other| !self.off.contains(other));
                let stays_off = |other: &usize| {
                    let is_open = self.mended.contains(other) || self.maybe_off.contains(other);
                    let is_open = is_open || !after.is_lit(*other);
                    (before.monitors[*other].stays_off || is_open) && !before.is_lit(*other)
                };
                self.all_off = if covered.is_some() {
                    AllOff::No
                } else if self.all_off == AllOff::AtOnce {
                    AllOff::AtOnce
                } else if others.is_empty() {
                    AllOff::ByName
                } else if others.iter().all(stays_off) {
                    AllOff::ButOneThatStaysOff
                } else {
                    AllOff::No
                };
                let is_refused = |other: &usize| stays_off(other) || !before.is_driven(*other);
                let is_last = others.iter().all(is_refused);
                self.maybe_off.remove(&nth);
                let panel = covered.filter(|panel| is_last && self.off.remove(panel));
                self.maybe_off.extend(panel);
            }
            Event::Client(nth, Power::Off) => {
                // Asked anew, each that is off with all others is put off by itself.
                if self.all_off == AllOff::AtOnce {
                    self.off.extend(&driven);
                }
                self.off.insert(nth);
                let has_an_output = |other: &&usize| before.has_an_output(**other);
                let mut others = driven.iter().filter(has_an_output);
                let is_off = |other: &usize| {
                    self.off.contains(other) || before.monitors[*other].was_refused.get()
                };
                let may_be_off = |other: &usize| is_off(other) || self.maybe_off.contains(other);
                if others.clone().all(is_off) {
                    self.put_all_off(before);
                } else if self.all_off != AllOff::AtOnce {
                    self.all_off = if others.all(may_be_off) {
                        AllOff::ButOneThatStaysOff
                    } else {
                        AllOff::No
                    };
                }
            }
            Event::All(Power::Off) if !driven.is_empty() => {
                // Nobody asks a mirror anything, but it is one of all that are off already.
                let were_off = self.all_off == AllOff::AtOnce;
                let is_asked = |nth: &&usize| were_off || !follows_another(before, **nth);
                let asked = driven.iter().filter(is_asked);
                self.off.extend(asked);
                self.put_all_off(before);
            }
            Event::Named(nth, Power::On) => {
                if self.all_off == AllOff::AtOnce {
                    self.off.extend(&driven);
                }
                self.on(&[nth], before);
            }
            Event::Client(nth, Power::On) => {
                if self.all_off == AllOff::AtOnce {
                    self.off.extend(&driven);
                }
                self.asleep = None;
                self.on(&[nth], before);
            }
            Event::All(Power::On) => {
                let is_asked = |&nth: &usize| before.is_wanted(nth) || before.is_driven(nth);
                self.on(&places.clone().filter(is_asked).collect::<Vec<_>>(), before);
            }
            Event::All(_) | Event::Later | Event::NoLid | Event::Covers(_) => {}
            Event::Idle => self.idle = Some(BTreeSet::new()),
            Event::Input => {
                (self.idle, self.asleep) = (None, None);
                self.mended.clear();
            }
            Event::Sleep => self.asleep = Some(BTreeSet::new()),
            Event::Woken | Event::RoundTrip => {
                self.asleep = None;
                self.mended.clear();
            }
            Event::Plug(nth) | Event::Enable(nth, true) => {
                let monitor = &after.monitors[nth];
                // One that could not be lit as it was put off by its name stays off still.
                let was_there = before.knows(nth) && before.monitors[nth].enabled;
                let comes = !was_there && !self.off.contains(&nth) && after.knows(nth);
                let can_be_lit = monitor.enabled && monitor.takes != Takes::Nothing;
                // Under the lid it shows the desktop instead of the panel.
                let source = monitor.mirrors.map(|source| &after.monitors[source]);
                let is_panels = source.is_some_and(|source| source.head.identity.is_built_in());
                let stands_in = is_panels && after.is_lid_closed() && after.covers();
                let follows = follows_another(before, nth) && follows_another(after, nth);
                if comes && can_be_lit && (stands_in || !follows) {
                    // It may take KMS a while to light it, and those that are off stay so.
                    let is_dark = !places.clone().any(|nth| after.is_lit(nth));
                    if is_dark && self.all_off != AllOff::No {
                        let was_there = |other: &usize| before.is_wanted(*other) && *other != nth;
                        if self.all_off == AllOff::AtOnce {
                            self.maybe_off.extend(places.clone().filter(was_there));
                            // Nobody saw a panel under the lid go, or come back.
                            let is_panel = monitor.head.identity.is_built_in();
                            let is_covered = is_panel && after.is_lid_closed() && after.covers();
                            let is_dark = is_covered && !after.is_driven(nth);
                            self.maybe_off.extend(is_dark.then_some(nth));
                        }
                        self.all_off = AllOff::ButOneThatStaysOff;
                    } else {
                        self.all_off = AllOff::No;
                    }
                }
            }
            Event::Enable(nth, false) | Event::Unplug(nth) => {
                let is_disabled = before.monitors[nth].enabled && !after.monitors[nth].enabled;
                let is_gone = !before.is_driven(nth) && before.knows(nth) && !after.knows(nth);
                // It may have been one of those that showed the desktop as all were put off.
                let may_have = self.off.contains(&nth);
                if (is_disabled || is_gone) && may_have && self.all_off != AllOff::No {
                    // One that KMS refused may as well have been off before the others.
                    let was_refused = before.monitors[nth].was_refused.get();
                    let showed_it = self.showed.contains(&nth);
                    let is_open = was_refused || !before.is_driven(nth) || !showed_it;
                    if self.all_off == AllOff::AtOnce && is_open {
                        let is_one =
                            |&nth: &usize| before.knows(nth) && before.monitors[nth].enabled;
                        self.maybe_off.extend(places.clone().filter(is_one));
                    }
                    self.all_off = AllOff::ButOneThatStaysOff;
                }
            }
            Event::Lid { closed: false } if is_opened(event, before) => {
                self.all_off = AllOff::No;
                if before.hides_a_panel() {
                    (self.idle, self.asleep) = (None, None);
                    self.mended.clear();
                }
            }
            Event::Lid { .. } => {}
            Event::StaysOff(nth, true) => drop(self.mended.remove(&nth)),
            Event::StaysOff(nth, false) => drop(self.mended.insert(nth)),
            Event::StaysOn(..) => {}
        }
        // One that could not be lit beside the one that was put off is tried again.
        let was_alone = before
            .last_resort()
            .filter(|was| after.last_resort().as_ref() != Some(was));
        if was_alone.is_some() && self.all_off == AllOff::ByName {
            self.all_off = AllOff::ButOneThatStaysOff;
        }
        // One that is driven and off is not known to be gone before it is lit, or wanted no more.
        let is_disabled = |nth| event == Event::Enable(nth, false) && !after.monitors[nth].enabled;
        let is_gone = |&nth: &usize| before.is_driven(nth) && !after.knows(nth);
        let gone = self.off.iter().copied().filter(is_gone);
        // It may be off still once it is back.
        self.maybe_off.extend(gone);
        self.off.retain(|nth| !is_gone(nth) || is_disabled(*nth));
        // One that was off is known to be gone once it was lit, or KMS refused to have it show
        // something else.
        let went =
            |&nth: &usize| before.is_powered_off(nth) && !after.knows(nth) && !is_disabled(nth);
        let went: Vec<usize> = places.clone().filter(went).collect();
        if went.iter().any(|&nth| !after.is_lost(nth)) {
            self.all_off = AllOff::No;
        } else if !went.is_empty() && self.all_off != AllOff::No {
            let is_one = |&nth: &usize| after.knows(nth) && after.monitors[nth].enabled;
            self.maybe_off.extend(places.clone().filter(is_one));
            self.all_off = AllOff::ButOneThatStaysOff;
        }
        // The panel may have been let on before another one was lit: as the lid opened over the
        // dark, or under it for a monitor that KMS refused until it lit that.
        let is_lit_again = |nth: usize| before.monitors[nth].was_refused.get() && after.is_lit(nth);
        let was_let_on = if after.is_lid_closed() && after.covers() {
            places.clone().any(is_lit_again)
        } else {
            is_opened(event, before) && !places.clone().any(|nth| before.is_lit(nth))
        };
        if was_let_on {
            let is_panel = |&nth: &usize| after.monitors[nth].head.identity.is_built_in();
            let panels = places.clone().filter(is_panel);
            let let_on: Vec<_> = panels.filter(|nth| self.off.remove(nth)).collect();
            self.maybe_off.extend(let_on);
        }
        // KMS did not put it off.
        let stayed = |nth: &usize| after.monitors[*nth].stays_on && after.is_lit(*nth);
        if places.clone().any(|nth| stayed(&nth)) {
            self.off.retain(|nth| !stayed(nth));
            self.all_off = AllOff::No;
        }
    }

    /// Forgets what was asked of monitors of `desk` that are lit now, or went.
    fn settle(&mut self, desk: &FakeDesk) {
        let places = 0..desk.monitors.len();
        for nth in places.filter(|&nth| desk.is_lit(nth) || !desk.knows(nth)) {
            self.mended.remove(&nth);
            if desk.is_lit(nth) {
                self.maybe_off.remove(&nth);
                self.all_off = AllOff::No;
            }
        }
        if self.all_off != AllOff::AtOnce {
            self.showed.clear();
        }
        for let_on in [&mut self.idle, &mut self.asleep].into_iter().flatten() {
            let_on.retain(|&nth| desk.knows(nth));
            let_on.extend((0..desk.monitors.len()).filter(|&nth| desk.is_alight(nth)));
        }
        // A mirror is on with its source, if it can be, though under the lid that may be for its
        // own off.
        let covers = desk.is_lid_closed() && desk.covers();
        let is_with_its_source = |nth: usize| {
            let source = desk.monitors[nth].mirrors;
            let is_mirror = desk.is_driven(nth) && follows_another(desk, nth);
            is_mirror && source.is_some_and(|source| desk.is_lit(source))
        };
        self.off
            .retain(|&nth| !(desk.is_lit(nth) || is_with_its_source(nth) && !covers));
    }

    /// Someone puts all of `desk` off, or asks for that again.
    fn put_all_off(&mut self, desk: &FakeDesk) {
        if self.all_off != AllOff::AtOnce {
            let shows_it = |&nth: &usize| desk.is_driven(nth) && !follows_another(desk, nth);
            self.showed = (0..desk.monitors.len()).filter(shows_it).collect();
        }
        self.all_off = AllOff::AtOnce;
    }

    /// Someone asks `monitors` of `desk` on, and with them those that mirror one.
    fn on(&mut self, monitors: &[usize], desk: &FakeDesk) {
        self.all_off = AllOff::No;
        let is_asked = |nth: &usize| {
            let source = desk.monitors[*nth].mirrors;
            let source = source.filter(|_| desk.is_driven(*nth) && follows_another(desk, *nth));
            monitors.contains(nth) || source.is_some_and(|source| monitors.contains(&source))
        };
        for nth in (0..desk.monitors.len()).filter(is_asked) {
            self.off.remove(&nth);
            self.maybe_off.remove(&nth);
            self.mended.remove(&nth);
            for let_on in [&mut self.idle, &mut self.asleep].into_iter().flatten() {
                let_on.insert(nth);
            }
        }
    }

    /// Whether the rule holds at `desk` after `event` at what was `before`; what is wrong if not.
    fn check(&self, event: Event, before: &FakeDesk, desk: &FakeDesk) -> Result<(), &'static str> {
        self.check_the_dark(event, before, desk)?;
        if !desk.wants_what_is_wished() {
            return Err("something else is wished than is wanted of the heads");
        }
        self.check_the_light(event, before, desk)
    }

    /// Whether the monitor of `desk` is to stay off with all others: a mirror goes with the one it
    /// shows, and stands in for a panel under the lid.
    fn stays_off(&self, nth: usize, desk: &FakeDesk) -> bool {
        let covers = desk.is_lid_closed() && desk.covers();
        let source = desk.monitors[nth].mirrors.filter(|&source| {
            let monitor = &desk.monitors[source];
            let is_covered = covers && monitor.head.identity.is_built_in();
            monitor.enabled && desk.knows(source) && !is_covered
        });
        let is_off = |nth| self.off.contains(&nth);
        match self.all_off {
            AllOff::No => false,
            AllOff::ButOneThatStaysOff | AllOff::ByName => {
                is_off(nth) || source.is_some_and(is_off)
            }
            AllOff::AtOnce => true,
        }
    }

    /// Whether no monitor is on that is not to be.
    fn check_the_dark(
        &self,
        event: Event,
        before: &FakeDesk,
        desk: &FakeDesk,
    ) -> Result<(), &'static str> {
        let mut lit = (0..desk.monitors.len()).filter(|&nth| desk.is_lit(nth));
        if self.all_off != AllOff::ButOneThatStaysOff && lit.any(|nth| self.stays_off(nth, desk)) {
            return Err("lit though it was put off with all the others");
        }
        // The user is there.
        if is_opened(event, before) {
            return Ok(());
        }
        let rests = |rest: &Rest, nth: &usize| rest.as_ref().is_some_and(|on| !on.contains(nth));
        let is_to_be_off = |nth: &usize| {
            let source = desk.monitors[*nth].mirrors.unwrap_or(*nth);
            let of = |rest| rests(rest, nth) && rests(rest, &source);
            let kms_keeps_it = |nth: usize| desk.monitors[nth].stays_on;
            // So it did as the source went off, and nobody asks a mirror anything.
            let was_kept = before.is_alight(*nth) && !before.is_alight(source);
            let is_kept = was_kept || kms_keeps_it(*nth) || kms_keeps_it(source);
            (of(&self.idle) || of(&self.asleep)) && !is_kept
        };
        let mut on = (0..desk.monitors.len()).filter(|&nth| desk.is_alight(nth));
        if on.any(|nth| is_to_be_off(&nth)) {
            return Err("on though the session rests");
        }
        Ok(())
    }

    /// Whether a monitor shows the desktop, or will before long, if one is to.
    fn check_the_light(
        &self,
        event: Event,
        before: &FakeDesk,
        desk: &FakeDesk,
    ) -> Result<(), &'static str> {
        let places = || 0..desk.monitors.len();
        if places().any(|nth| desk.is_lit(nth)) || desk.will_ask_again() {
            return Ok(());
        }
        // One that is lit as the lid opens may turn out to be gone: the next input lights another.
        let is_found_gone = |nth| before.knows(nth) && !desk.knows(nth);
        let opened = is_opened(event, before) && !places().any(is_found_gone);
        let rests = self.idle.is_some() || self.asleep.is_some();
        // What ends a last resort has all tried as they are wanted: those rest.
        let is_light_asked = match event {
            Event::Named(nth, Power::On) | Event::Client(nth, Power::On) => {
                let was_alone = before.last_resort().is_some();
                let takes_it = desk.knows(nth) && !desk.monitors[nth].stays_off;
                before.is_driven(nth) && takes_it && !was_alone
            }
            _ => opened && self.asleep.is_none(),
        };
        if rests && !is_light_asked {
            return Ok(());
        }
        let can_light = |nth: usize| {
            let monitor = &desk.monitors[nth];
            // One it does not power on is made anew.
            let takes = monitor.takes != Takes::Nothing;
            let there = monitor.plugged && monitor.enabled && desk.knows(nth);
            let may = !self.stays_off(nth, desk) && !self.maybe_off.contains(&nth);
            takes && there && !self.mended.contains(&nth) && may && !follows_another(desk, nth)
        };
        if places().any(can_light) {
            return Err("dark though one can be lit");
        }
        Ok(())
    }
}

/// Whether the lid is opened over what it covered at the desk that was `before`.
fn is_opened(event: Event, before: &FakeDesk) -> bool {
    event == Event::Lid { closed: false } && before.covers() && before.is_lid_closed()
}

/// Whether the monitor mirrors another one, and is on and off with it: one that is driven, and that
/// KMS did not refuse to let on.
fn follows_another(desk: &FakeDesk, nth: usize) -> bool {
    let source = desk.monitors[nth].mirrors;
    source.is_some_and(|source| desk.is_driven(source) && !desk.monitors[source].was_refused.get())
}

fn at(millis: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(1_000_000 + millis))
}

/// Inputs come by the thousand: the heads KMS refused are asked once a second, and what was asked
/// before that is owed.
#[test]
fn refused_heads_are_asked_again_a_second_later() {
    let mut retry = Retry::default();
    assert!(retry.may_ask(at(0)));
    assert_eq!(retry.deadline(), None);

    retry.refused(at(0));
    assert_eq!(retry.deadline(), None, "nobody asked for it");
    retry.is_owed = true;
    assert_eq!(retry.deadline(), Some(at(1_000)));
    assert!(!retry.may_ask(at(999)) && retry.may_ask(at(1_000)));

    retry.anew();
    assert!(
        retry.may_ask(at(1)),
        "whatever else may let KMS light a head"
    );
    assert_eq!(retry.deadline(), None);
}

/// A monitor and whether it is enabled, and plugged in at first.
type Kind = (Takes, bool, bool);

const ANY: Kind = (Takes::Any, true, true);
const KINDS: [Kind; 5] = [
    ANY,
    (Takes::Preferred, true, true),
    (Takes::Slow, true, true),
    (Takes::Nothing, true, true),
    (Takes::Any, false, true),
];

fn unplugged((takes, enabled, _): Kind) -> Kind {
    (takes, enabled, false)
}

/// As many as there are monitors.
const CRTCS: usize = 3;

/// The monitors of a desk: the `panel` of a laptop, if it is one, and the `others`.
fn monitors(panel: Option<Kind>, others: &[Kind]) -> Vec<Monitor> {
    let monitor = |(connector, id), (takes, enabled, plugged)| Monitor {
        enabled,
        plugged,
        ..Monitor::on(connector, HeadId(id), modes(640, 480), takes)
    };
    let panel = panel.map(|kind| monitor(("eDP-1", 1), kind));
    let connectors = [("DP-2", 2), ("HDMI-A-1", 3)];
    let others = connectors.into_iter().zip(others.iter().copied());
    let others = others.map(|(connector, kind)| monitor(connector, kind));
    panel.into_iter().chain(others).collect()
}

/// A desk with the `panel` of a laptop, if it is one, which goes off with the lid if that
/// `covers`, and the `others`.
fn desk(panel: Option<Kind>, others: &[Kind], covers: bool) -> FakeDesk {
    FakeDesk::new(monitors(panel, others), CRTCS, covers)
}

/// The desk of `monitors`, of which `mirror` mirrors `source`.
fn mirrored(mut monitors: Vec<Monitor>, [mirror, source]: [usize; 2], covers: bool) -> FakeDesk {
    monitors[mirror].mirrors = Some(source);
    FakeDesk::new(monitors, CRTCS, covers)
}

fn setup(desk: &FakeDesk) -> String {
    let monitors = desk.monitors.iter().map(|m| {
        let connector = &m.head.identity.connector;
        let mirrors = m.mirrors.map(|source| format!(" mirrors: {source}"));
        let mirrors = mirrors.unwrap_or_default();
        format!("{connector} {:?} enabled: {}{mirrors}", m.takes, m.enabled)
    });
    let monitors: Vec<_> = monitors.collect();
    format!(
        "{} (the lid covers: {})",
        monitors.join(", "),
        desk.covers()
    )
}

/// What `path` leads to at `desk`, step by step.
fn replay(mut desk: FakeDesk, path: &[Event]) -> String {
    let mut asked = Asked::default();
    let mut told = String::new();
    for &event in path {
        let before = desk.clone();
        desk.happens(event);
        asked.follow(event, &before, &desk);
        let of = |is: &dyn Fn(usize) -> bool| {
            let places = 0..desk.monitors.len();
            places.filter(|&nth| is(nth)).collect::<Vec<_>>()
        };
        let lit = of(&|nth| desk.is_lit(nth));
        let driven = of(&|nth| desk.is_driven(nth));
        let kept_off = desk.kept_off();
        told += &format!("{event:?}: lit {lit:?} of {driven:?}\n  {kept_off:?}\n  {asked:?}\n");
        asked.settle(&desk);
    }
    told
}

/// What `event` leads to at `desk`, unless the rule does not hold then.
fn step(desk: &FakeDesk, asked: &Asked, event: Event) -> Result<(FakeDesk, Asked), &'static str> {
    let (mut after, mut asked) = (desk.clone(), asked.clone());
    after.happens(event);
    asked.follow(event, desk, &after);
    asked.check(event, desk, &after)?;
    asked.settle(&after);
    Ok((after, asked))
}

/// Every order of the events that may happen at `start`, up to `longest` of them, each state gone
/// on from once.
fn explore(start: &FakeDesk, happens: Happens<'_>, longest: usize) {
    let mut seen = HashSet::from([(start.fingerprint(), Asked::default())]);
    let mut steps: Vec<(usize, Option<Event>)> = vec![(0, None)];
    let mut next = VecDeque::from([(start.clone(), Asked::default(), 0, 1)]);
    while let Some((desk, asked, at, long)) = next.pop_front() {
        for event in happens.next(&desk) {
            let (after, asked) = step(&desk, &asked, event).unwrap_or_else(|what| {
                let earlier = successors(Some(at), |&at| Some(steps[at].0));
                let earlier = earlier.map_while(|at| steps[at].1);
                let mut path: Vec<_> = [event].into_iter().chain(earlier).collect();
                path.reverse();
                panic!("{what}: {}\n{}", setup(start), replay(start.clone(), &path));
            });
            if seen.insert((after.fingerprint(), asked.clone())) && long < longest {
                steps.push((at, Some(event)));
                next.push_back((after, asked, steps.len() - 1, long + 1));
            }
        }
    }
}

/// The laptops with one monitor whose panel is one of `panels`.
fn laptops(panels: &[Kind], covers: bool) -> Vec<FakeDesk> {
    let of = |&panel| KINDS.map(|other| desk(Some(panel), &[other], covers));
    panels.iter().flat_map(of).collect()
}

/// How many events in a row are looked at from `start`: [`LONGEST`] where KMS lights both
/// monitors in any mode, both in their preferred one only, or one so and the other never. What more
/// the other desks show, they show in few ([`SHORTEST`]).
fn longest(start: &FakeDesk) -> usize {
    let are = |takes: Takes| {
        let monitors = start.monitors.iter().filter(|monitor| monitor.enabled);
        monitors.filter(|monitor| monitor.takes == takes).count()
    };
    match [Takes::Any, Takes::Preferred, Takes::Nothing].map(are) {
        [2, ..] | [_, 2, _] | [_, 1, 1] => LONGEST,
        _ => SHORTEST,
    }
}

/// Every order of the events at `desks` of two monitors, with either kind of a dark that ends by
/// itself, and each monitor staying off or not, up to as many as [`longest`] has it; and of
/// [`TOGETHER`] of all kinds.
fn explore_all(desks: Vec<FakeDesk>) {
    let idles = Happens {
        idles: true,
        sleeps: false,
        may_stay_off: &[],
        may_stay_on: &[],
        clients: false,
        reloads: false,
    };
    let all = Happens {
        sleeps: true,
        may_stay_off: &[0, 1],
        may_stay_on: &[0, 1],
        clients: true,
        reloads: true,
        ..idles
    };
    let sleeps = Happens {
        sleeps: true,
        idles: false,
        ..idles
    };
    for start in desks {
        let longest = longest(&start);
        for nth in 0..2 {
            let may_stay_off = &[nth];
            let happens = Happens {
                may_stay_off,
                ..idles
            };
            explore(&start, happens, longest);
        }
        explore(&start, sleeps, longest);
        explore(&start, all, TOGETHER);
    }
}

/// The tests take a minute on four threads, unoptimized. The rule held in orders of 8 at every desk,
/// too, and on 100000 walks, which takes minutes: run it so when the rule changes.
const LONGEST: usize = 6;
const SHORTEST: usize = 3;
const TOGETHER: usize = 2;

#[test]
fn a_laptop_shows_the_desktop_in_every_order() {
    explore_all(laptops(&KINDS, false));
}

#[test]
fn a_laptop_whose_lid_covers_its_panel_shows_the_desktop_in_every_order() {
    explore_all(laptops(&[ANY], true));
}

#[test]
fn a_laptop_whose_lid_covers_a_weak_panel_shows_the_desktop_in_every_order() {
    explore_all(laptops(&KINDS[1..], true));
}

#[test]
fn one_of_two_monitors_shows_the_desktop_in_every_order() {
    let desks = KINDS.map(|first| KINDS.map(|other| desk(None, &[first, unplugged(other)], false)));
    explore_all(desks.into_iter().flatten().collect());
}

/// Laptops with one monitor, which `mirror` each other as it says.
fn mirroring_laptops(mirror: [usize; 2], covers: &[bool]) -> Vec<FakeDesk> {
    let mut desks = Vec::new();
    for panel in [ANY, KINDS[3]] {
        for (other, covers) in KINDS
            .iter()
            .flat_map(|other| covers.iter().map(move |c| (other, c)))
        {
            let monitors = monitors(Some(panel), &[*other]);
            desks.push(mirrored(monitors, mirror, *covers));
        }
    }
    desks
}

#[test]
fn a_laptop_whose_panel_is_mirrored_shows_the_desktop_in_every_order() {
    explore_all(mirroring_laptops([1, 0], &[false, true]));
}

#[test]
fn a_laptop_whose_panel_mirrors_shows_the_desktop_in_every_order() {
    explore_all(mirroring_laptops([0, 1], &[true]));
}

#[test]
fn two_monitors_that_mirror_show_the_desktop_in_every_order() {
    let desks = KINDS.map(|first| {
        KINDS.map(|other| mirrored(monitors(None, &[first, unplugged(other)]), [1, 0], false))
    });
    explore_all(desks.into_iter().flatten().collect());
}

/// A laptop at a desk with two monitors has too many states for every order: long walks through
/// them, the same ones each time.
#[test]
fn a_laptop_with_two_monitors_shows_the_desktop_on_long_walks() {
    let happens = Happens {
        idles: true,
        sleeps: true,
        may_stay_off: &[0, 1, 2],
        may_stay_on: &[0, 1, 2],
        clients: true,
        reloads: true,
    };
    let mut random = Random::new();
    for walk in 0..WALKS {
        let mut kind = || random.one_of(&KINDS);
        let (panel, others) = (kind(), [kind(), unplugged(kind())]);
        let mut monitors = monitors(Some(panel), &others);
        if let Some([mirror, source]) = random.one_of(&MIRRORS) {
            monitors[mirror].mirrors = Some(source);
        }
        let start = FakeDesk::new(monitors, 1 + walk % CRTCS, walk % 4 != 0);
        let (mut at, mut asked, mut path) = (start.clone(), Asked::default(), Vec::new());
        for _ in 0..40 {
            let events = happens.next(&at);
            let event = random.one_of(&events);
            path.push(event);
            (at, asked) = step(&at, &asked, event).unwrap_or_else(|what| {
                let path = shortest(&start, happens, path.clone());
                panic!(
                    "{what}: {}\n{}",
                    setup(&start),
                    replay(start.clone(), &path)
                );
            });
        }
    }
}

const WALKS: usize = 3000;

/// Which of three monitors mirrors which, if one does.
const MIRRORS: [Option<[usize; 2]>; 6] = [
    None,
    None,
    Some([1, 0]),
    Some([2, 0]),
    Some([2, 1]),
    Some([0, 1]),
];

/// `path`, which breaks the rule at `start`, without the events it does so without.
fn shortest(start: &FakeDesk, happens: Happens<'_>, mut path: Vec<Event>) -> Vec<Event> {
    let breaks = |path: &[Event]| {
        let mut state = (start.clone(), Asked::default());
        let mut path = path.iter();
        path.any(|event| {
            // Another path may not lead there at all.
            let may_happen = happens.next(&state.0).contains(event);
            let after = may_happen.then(|| step(&state.0, &state.1, *event));
            match after {
                Some(Ok(after)) => state = after,
                Some(Err(_)) => return true,
                None => {}
            }
            false
        })
    };
    let mut nth = 0;
    while nth < path.len() {
        let mut without = path.clone();
        without.remove(nth);
        if breaks(&without) {
            path = without;
            nth = 0;
        } else {
            nth += 1;
        }
    }
    path
}
