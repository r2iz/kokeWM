// SPDX-License-Identifier: GPL-3.0-or-later
//! The rule, whatever happens at a desk and in whatever order: as long as KMS lights one of its
//! monitors, one shows the desktop, unless the user put them all off, or it is off for the
//! idleness or a sleep. [`Asked`] keeps its own account of what was asked, and what KMS lights is
//! the [`Monitor`]'s: the rule is not looked up in what it checks.

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::iter::successors;
use std::time::Duration;

use koke_time::MonoTime;

use super::desk::{Event, FakeDesk, Monitor, Takes, modes};
use super::walk::{Happens, Random};
use super::{Followed, Lid, LidAndLight};
use crate::app::profiles::KeptOff;
use crate::output::configure::{DesiredOutputs, HeadId, Power};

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

/// What was asked of the monitors, by their places, as whoever asked it means it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
struct Asked {
    /// Those someone put off, and that are not on since.
    off: BTreeSet<usize>,
    all_off: AllOff,
    /// Panels someone put off that were to take over under the lid, and KMS did not let on:
    /// whether they are off for that someone still is open.
    passed_over: BTreeSet<usize>,
    /// Off until the next input.
    idle: BTreeSet<usize>,
    /// Off until the machine is awake.
    asleep: BTreeSet<usize>,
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
                    let stays_off = before.monitors[*other].stays_off;
                    let is_open = self.mended.contains(other) || self.passed_over.contains(other);
                    (stays_off || is_open) && !before.is_lit(*other)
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
                self.passed_over.remove(&nth);
                let panel = covered.filter(|panel| is_last && self.off.remove(panel));
                // It is lit as the sleep ends at the latest.
                self.passed_over
                    .extend(panel.filter(|panel| !self.asleep.contains(panel)));
            }
            Event::All(Power::Off) if !driven.is_empty() => {
                // Nobody asks a mirror anything.
                let asked = driven.iter().filter(|&&nth| !follows_another(before, nth));
                self.off.extend(asked);
                self.all_off = AllOff::AtOnce;
            }
            Event::Named(nth, Power::On) => {
                if self.all_off == AllOff::AtOnce {
                    self.off.extend(&driven);
                }
                self.on(&[nth], before);
            }
            Event::All(Power::On) if !driven.is_empty() => self.on(&driven, before),
            Event::All(_) => {}
            Event::Idle => self.idle.extend(driven),
            Event::Input => {
                self.idle.clear();
                self.asleep.clear();
                self.mended.clear();
            }
            Event::Sleep => {
                let lit = places.clone().filter(|&nth| before.is_lit(nth));
                self.asleep.extend(lit);
            }
            Event::Woken | Event::RoundTrip => self.asleep.clear(),
            Event::Plug(nth) => {
                let monitor = &after.monitors[nth];
                // One that could not be lit as it was put off by its name stays off still.
                let is_new = !before.knows(nth) && !self.off.contains(&nth);
                let comes = is_new && after.knows(nth);
                let can_be_lit = monitor.enabled && monitor.takes != Takes::Nothing;
                // Under the lid it shows the desktop instead of the panel.
                let source = monitor.mirrors.map(|source| &after.monitors[source]);
                let is_panels = source.is_some_and(|source| source.head.identity.is_built_in());
                let stands_in = is_panels && after.is_lid_closed() && after.covers();
                if comes && can_be_lit && (stands_in || !follows_another(before, nth)) {
                    self.all_off = AllOff::No;
                }
            }
            Event::Lid { closed: false } if before.covers() => self.all_off = AllOff::No,
            Event::Lid { .. } | Event::Unplug(_) => {}
            Event::StaysOff(nth, true) => drop(self.mended.remove(&nth)),
            Event::StaysOff(nth, false) => drop(self.mended.insert(nth)),
            Event::StaysOn(..) => {}
        }
        // One that is driven and off is not known to be gone before it is lit.
        self.off
            .retain(|&nth| !before.is_driven(nth) || after.knows(nth));
        // One that was off is known to be gone once it was lit.
        if places
            .clone()
            .any(|nth| before.is_powered_off(nth) && !after.knows(nth))
        {
            self.all_off = AllOff::No;
        }
        // KMS did not put it off.
        let stayed = |nth: &usize| after.monitors[*nth].stays_on && after.is_lit(*nth);
        if places.clone().any(|nth| stayed(&nth)) {
            self.off.retain(|nth| !stayed(nth));
            self.all_off = AllOff::No;
        }
    }

    /// Forgets what was asked of monitors of `desk` that are lit now, or went. One that was off for
    /// the idleness and comes back before that ends is off still.
    fn settle(&mut self, desk: &FakeDesk) {
        let places = 0..desk.monitors.len();
        for nth in places.filter(|&nth| desk.is_lit(nth) || !desk.knows(nth)) {
            self.mended.remove(&nth);
            self.passed_over.remove(&nth);
            if desk.is_lit(nth) {
                self.idle.remove(&nth);
                self.asleep.remove(&nth);
                self.all_off = AllOff::No;
            }
        }
        // A mirror is on with its source, if it can be, though under the lid that may be for its
        // own off.
        let covers = desk.is_lid_closed() && desk.covers();
        let is_with_its_source = |nth: usize| {
            let source = desk.monitors[nth].mirrors;
            let is_there = desk.knows(nth) && follows_another(desk, nth);
            is_there && source.is_some_and(|source| desk.is_lit(source))
        };
        self.off
            .retain(|&nth| !(desk.is_lit(nth) || is_with_its_source(nth) && !covers));
    }

    /// Someone asks `monitors` of `desk` on, and with them those that mirror one.
    fn on(&mut self, monitors: &[usize], desk: &FakeDesk) {
        self.all_off = AllOff::No;
        let is_asked = |nth: &usize| {
            let source = desk.monitors[*nth].mirrors;
            let source = source.filter(|_| desk.knows(*nth) && follows_another(desk, *nth));
            monitors.contains(nth) || source.is_some_and(|source| monitors.contains(&source))
        };
        for nth in (0..desk.monitors.len()).filter(is_asked) {
            let of_monitors = [
                &mut self.off,
                &mut self.passed_over,
                &mut self.idle,
                &mut self.asleep,
            ];
            for asked in of_monitors {
                asked.remove(&nth);
            }
        }
    }

    /// Whether the rule holds at `desk` after `event` at what was `before`; what is wrong if not.
    fn check(&self, event: Event, before: &FakeDesk, desk: &FakeDesk) -> Result<(), &'static str> {
        let places = || 0..desk.monitors.len();
        let mut lit = places().filter(|&nth| desk.is_lit(nth)).peekable();
        let is_lit = lit.peek().is_some();
        let stays_off = |nth: &usize| match self.all_off {
            AllOff::No => false,
            AllOff::ButOneThatStaysOff | AllOff::ByName => self.off.contains(nth),
            AllOff::AtOnce => true,
        };
        if self.all_off != AllOff::ButOneThatStaysOff && lit.any(|nth| stays_off(&nth)) {
            return Err("lit though it was put off with all the others");
        }
        if !desk.wants_what_is_wished() {
            return Err("something else is wished than is wanted of the heads");
        }
        if is_lit {
            return Ok(());
        }
        // One that is lit as the lid opens may turn out to be gone: the next input lights another.
        let is_found_gone = |nth| before.knows(nth) && !desk.knows(nth);
        let lights_at_once = desk.covers() && !places().any(is_found_gone);
        let opened = event == Event::Lid { closed: false } && lights_at_once;
        let ends_by_itself = |nth: usize| {
            let idle = self.idle.contains(&nth) && !opened;
            let waits = idle || self.asleep.contains(&nth);
            waits && !self.off.contains(&nth) && desk.is_driven(nth)
        };
        let can_light = |nth: usize| {
            let monitor = &desk.monitors[nth];
            let takes = monitor.takes != Takes::Nothing && !monitor.stays_off;
            let there = monitor.plugged && monitor.enabled && desk.knows(nth);
            let is_tried = !self.mended.contains(&nth) && !self.asleep.contains(&nth);
            let may = !stays_off(&nth) && !self.passed_over.contains(&nth);
            takes && there && is_tried && may && !follows_another(desk, nth)
        };
        if places().any(ends_by_itself) || !places().any(can_light) {
            return Ok(());
        }
        Err("dark though one can be lit")
    }
}

/// Whether the monitor mirrors another one, and is on and off with it: one that is driven, and that
/// KMS did not refuse to let on.
fn follows_another(desk: &FakeDesk, nth: usize) -> bool {
    let source = desk.monitors[nth].mirrors;
    source.is_some_and(|source| desk.is_driven(source) && !desk.monitors[source].was_refused.get())
}

/// A mouse moves a thousand times a second, and each look may have KMS refuse the heads again.
#[test]
fn inputs_look_again_once_a_second() {
    let at = |millis: u64| MonoTime::from_since_origin(Duration::from_millis(1_000_000 + millis));
    let mut light = LidAndLight::default();
    let mut looks = |millis, by_input| {
        light.followed = Some(Followed {
            desired: DesiredOutputs::default(),
            shown: DesiredOutputs::default(),
            kept_off: KeptOff::default(),
        });
        if by_input {
            light.look_again_at_input(at(millis));
        } else {
            light.look_again();
        }
        light.followed.is_none()
    };
    assert!(looks(0, true));
    assert!(!looks(999, true));
    assert!(looks(999, false), "whatever else may let KMS light a head");
    assert!(looks(1_000, true));
    assert!(!looks(1_500, true));

    // The desktop is there again: should it go once more, the next input counts.
    let lid = Lid {
        closed: false,
        open: true,
        covers: false,
    };
    light.follow(&mut desk(None, &[ANY], false), lid);
    assert!(light.followed.is_some());
    light.look_again_at_input(at(1_600));
    assert!(light.followed.is_none());
}

/// A monitor and whether it is enabled, and plugged in at first.
type Kind = (Takes, bool, bool);

const ANY: Kind = (Takes::Any, true, true);
const KINDS: [Kind; 4] = [
    ANY,
    (Takes::Preferred, true, true),
    (Takes::Nothing, true, true),
    (Takes::Any, false, true),
];

fn unplugged((takes, enabled, _): Kind) -> Kind {
    (takes, enabled, false)
}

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
    FakeDesk::new(monitors(panel, others), covers)
}

/// The desk of `monitors`, of which `mirror` mirrors `source`.
fn mirrored(mut monitors: Vec<Monitor>, [mirror, source]: [usize; 2], covers: bool) -> FakeDesk {
    monitors[mirror].mirrors = Some(source);
    FakeDesk::new(monitors, covers)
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

/// Every order of [`LONGEST`] events at `desks` of two monitors, with either kind of a dark that ends
/// by itself, and each monitor staying off or not; and of [`TOGETHER`] of all kinds.
fn explore_all(desks: Vec<FakeDesk>) {
    let idles = Happens {
        idles: true,
        sleeps: false,
        may_stay_off: &[],
        may_stay_on: &[],
    };
    let all = Happens {
        sleeps: true,
        may_stay_off: &[0, 1],
        may_stay_on: &[0, 1],
        ..idles
    };
    let sleeps = Happens {
        sleeps: true,
        idles: false,
        ..idles
    };
    for start in desks {
        for nth in 0..2 {
            let may_stay_off = &[nth];
            let happens = Happens {
                may_stay_off,
                ..idles
            };
            explore(&start, happens, LONGEST);
        }
        explore(&start, sleeps, LONGEST);
        explore(&start, all, TOGETHER);
    }
}

/// Each test is to take less than a minute unoptimized. The rule held in every state there is, too
/// (`usize::MAX`), with 4 together and on 100000 walks, which takes minutes: run it so when the rule
/// changes.
const LONGEST: usize = 6;
const TOGETHER: usize = 3;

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
    for panel in [ANY, KINDS[2]] {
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
    };
    let mut random = Random::new();
    for walk in 0..WALKS {
        let mut kind = || random.one_of(&KINDS);
        let (panel, others) = (kind(), [kind(), unplugged(kind())]);
        let mut monitors = monitors(Some(panel), &others);
        if let Some([mirror, source]) = random.one_of(&MIRRORS) {
            monitors[mirror].mirrors = Some(source);
        }
        let start = FakeDesk::new(monitors, walk % 4 != 0);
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
