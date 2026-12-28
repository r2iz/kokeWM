// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: `app::ui::rebuild` (m6-plan 3.59, 4.3a the rebuild, 4.11): one notice in flight a
//! window and slot, the latest values once after its answer, 64 a loop, the end by its
//! answer, a second's silence, a new declaration or the host's going, and every window told
//! again by the next host; and the diff that may be of other names asked for once more (what the
//! names are: `said`).

use std::sync::Arc;
use std::time::Duration;

use koke_policy::contract::UiSlotId;
use koke_time::MonoTime;

use super::{ANSWER_WAIT, MAX_NOTICES_PER_LOOP, NoticeCause, Notices, RebuildValues, Rebuilds};
use crate::app::ui::test_support::window;
use crate::capture::{Names, SharedNames};
use crate::wm::WindowId;

/// A host that numbers its notices from 1 and records them.
#[derive(Default)]
struct Host {
    told: Vec<(UiSlotId, WindowId, Vec<bool>, u32)>,
    causes: Vec<NoticeCause>,
    declared: bool,
    /// The title that a rule hides, if any does; `*`: each is hidden.
    hidden: &'static str,
}

impl Notices for Host {
    fn tell(
        &mut self,
        slot: UiSlotId,
        window: WindowId,
        atoms: Vec<bool>,
        cause: NoticeCause,
    ) -> Option<u32> {
        if !self.declared {
            return None;
        }
        let id = u32::try_from(self.told.len()).expect("few") + 1;
        self.told.push((slot, window, atoms, id));
        self.causes.push(cause);
        Some(id)
    }

    fn hides(&self, names: &[Arc<Names>]) -> bool {
        self.hidden == "*" || names.iter().any(|names| names.title == self.hidden)
    }
}

fn speaking() -> Host {
    Host {
        declared: true,
        ..Host::default()
    }
}

fn values(focused: bool) -> RebuildValues {
    RebuildValues {
        atoms: vec![focused],
        title: Some("t".into()),
        app_id: None,
    }
}

const SLOT: UiSlotId = UiSlotId(7);
const CALLED: (&str, &str) = ("app", "t");

fn t(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

#[test]
fn one_notice_in_flight_and_the_latest_values_once_after_its_answer() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    rebuilds.want(SLOT, window(1), 1, values(false), CALLED);
    assert_eq!(rebuilds.flush(t(0), &mut host), 1);
    assert_eq!(host.told, [(SLOT, window(1), vec![false], 1)]);
    rebuilds.want(SLOT, window(1), 1, values(false), CALLED);
    assert_eq!(rebuilds.flush(t(1), &mut host), 0, "told already");

    rebuilds.want(SLOT, window(1), 1, values(true), CALLED);
    rebuilds.want(SLOT, window(1), 1, values(false), CALLED);
    rebuilds.want(SLOT, window(1), 1, values(true), CALLED);
    assert_eq!(rebuilds.flush(t(2), &mut host), 0, "one in flight");
    assert!(
        !rebuilds.answered(SLOT, window(1), 9),
        "another notice's id"
    );
    assert_eq!(rebuilds.in_flight(SLOT, window(1)), Some(1));
    assert!(rebuilds.answered(SLOT, window(1), 1));
    assert_eq!(rebuilds.flush(t(3), &mut host), 1);
    assert_eq!(host.told[1], (SLOT, window(1), vec![true], 2), "the latest");
    assert!(rebuilds.answered(SLOT, window(1), 2));
    assert_eq!(rebuilds.flush(t(4), &mut host), 0, "nothing changed since");
}

#[test]
fn an_answer_with_the_values_unchanged_ends_the_notice_and_tells_nothing() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    rebuilds.want(SLOT, window(1), 1, values(false), CALLED);
    rebuilds.flush(t(0), &mut host);
    assert!(rebuilds.answered(SLOT, window(1), 1));
    assert_eq!(rebuilds.in_flight(SLOT, window(1)), None);
    assert!(!rebuilds.waiting());
}

#[test]
fn at_most_64_notices_a_loop() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    for n in 0..70 {
        rebuilds.want(SLOT, window(n), 1, values(false), CALLED);
    }
    assert_eq!(rebuilds.flush(t(0), &mut host), MAX_NOTICES_PER_LOOP);
    assert!(rebuilds.waiting());
    assert_eq!(rebuilds.flush(t(1), &mut host), 70 - MAX_NOTICES_PER_LOOP);
    let windows: Vec<WindowId> = host.told.iter().map(|(_, w, _, _)| *w).collect();
    assert_eq!(windows, (0..70).map(window).collect::<Vec<_>>(), "in order");
}

#[test]
fn a_second_without_an_answer_ends_the_notice() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    rebuilds.want(SLOT, window(1), 1, values(false), CALLED);
    rebuilds.want(SLOT, window(2), 1, values(false), CALLED);
    rebuilds.flush(t(0), &mut host);
    assert_eq!(rebuilds.deadline(), t(0).checked_add(ANSWER_WAIT));
    rebuilds.want(SLOT, window(1), 1, values(true), CALLED);
    assert!(rebuilds.due(t(999)).is_empty());
    let ended = rebuilds.due(t(1000));
    assert_eq!(ended, [(SLOT, window(1)), (SLOT, window(2))]);
    assert_eq!(
        rebuilds.flush(t(1001), &mut host),
        1,
        "the changed one, again"
    );
    assert_eq!(host.told[2], (SLOT, window(1), vec![true], 3));
    assert!(
        !rebuilds.answered(SLOT, window(1), 1),
        "an old answer ends nothing"
    );
    assert_eq!(rebuilds.in_flight(SLOT, window(1)), Some(3));
}

#[test]
fn a_new_declaration_tells_again_and_ends_the_stale_notice() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    rebuilds.want(SLOT, window(1), 1, values(false), CALLED);
    rebuilds.flush(t(0), &mut host);
    rebuilds.want(SLOT, window(1), 2, values(false), CALLED);
    assert_eq!(rebuilds.in_flight(SLOT, window(1)), None);
    assert_eq!(
        rebuilds.flush(t(1), &mut host),
        1,
        "the same values, of revision 2"
    );
}

#[test]
fn the_host_s_going_ends_every_notice_and_the_next_host_is_told_all_again() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    rebuilds.want(SLOT, window(1), 1, values(false), CALLED);
    rebuilds.want(SLOT, window(2), 1, values(true), CALLED);
    rebuilds.flush(t(0), &mut host);
    rebuilds.host_gone();
    assert_eq!(rebuilds.in_flight(SLOT, window(1)), None);
    assert_eq!(rebuilds.deadline(), None);
    rebuilds.want(SLOT, window(1), 1, values(true), CALLED);
    assert_eq!(rebuilds.flush(t(1), &mut host), 0, "no host");
    rebuilds.host_declared();
    let mut next = speaking();
    assert_eq!(rebuilds.flush(t(2), &mut next), 2);
    assert_eq!(
        next.told,
        [
            (SLOT, window(1), vec![true], 1),
            (SLOT, window(2), vec![true], 2)
        ]
    );
}

#[test]
fn a_host_sent_the_whole_world_again_is_told_once_more_after_its_answer() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    for n in 1..=3 {
        rebuilds.want(SLOT, window(n), 1, values(false), CALLED);
    }
    rebuilds.flush_ready(t(0), &mut host, &|w| w != window(3));
    assert!(rebuilds.answered(SLOT, window(1), 1));
    rebuilds.host_resynced();
    rebuilds.host_resynced();
    let not_the_third = |w| w != window(3);
    assert_eq!(rebuilds.flush_ready(t(1), &mut host, &not_the_third), 1);
    assert_eq!(
        rebuilds.in_flight(SLOT, window(2)),
        Some(2),
        "it is waited for"
    );
    assert!(rebuilds.answered(SLOT, window(2), 2));
    assert_eq!(rebuilds.flush(t(2), &mut host), 2);
    let told: Vec<WindowId> = host.told.iter().map(|(_, w, _, _)| *w).collect();
    let [one, two, three] = [1, 2, 3].map(window);
    assert_eq!(told.len(), 5, "{told:?}");
    assert_eq!(told[..3], [one, two, one]);
    assert!(
        told[3..].contains(&two) && told[3..].contains(&three),
        "{told:?}"
    );
    assert_eq!(host.causes, [NoticeCause::First; 5]);
    for (_, window, _, id) in host.told.clone() {
        rebuilds.answered(SLOT, window, id);
    }
    assert_eq!(rebuilds.flush(t(3), &mut host), 0);
}

#[test]
fn a_notice_not_told_has_nothing_in_flight_and_a_forgotten_window_nothing_at_all() {
    let mut rebuilds = Rebuilds::default();
    let mut undeclared = Host::default();
    rebuilds.want(SLOT, window(1), 1, values(false), CALLED);
    assert_eq!(rebuilds.flush(t(0), &mut undeclared), 1);
    assert_eq!(rebuilds.in_flight(SLOT, window(1)), None);
    rebuilds.want(SLOT, window(2), 1, values(false), CALLED);
    rebuilds.forget_window(window(2));
    rebuilds.want(SLOT, window(3), 1, values(false), CALLED);
    rebuilds.forget(SLOT, window(3));
    let mut host = speaking();
    assert_eq!(rebuilds.flush(t(1), &mut host), 0);
}

/// Each notice names what it tells anew: the first of a window and slot (and of a new
/// declaration, and to the next host) `first`; after it, what changed of the values told.
#[test]
fn a_notice_names_what_it_tells_anew() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    rebuilds.want(SLOT, window(1), 1, values(false), CALLED);
    rebuilds.flush(t(0), &mut host);
    assert!(rebuilds.answered(SLOT, window(1), 1));
    let titled = RebuildValues {
        title: Some("u".into()),
        ..values(false)
    };
    rebuilds.want(SLOT, window(1), 1, titled.clone(), CALLED);
    rebuilds.flush(t(1), &mut host);
    assert!(rebuilds.answered(SLOT, window(1), 2));
    rebuilds.want(
        SLOT,
        window(1),
        1,
        RebuildValues {
            atoms: vec![true],
            ..titled.clone()
        },
        CALLED,
    );
    rebuilds.flush(t(2), &mut host);
    assert!(rebuilds.answered(SLOT, window(1), 3));
    rebuilds.want(
        SLOT,
        window(1),
        1,
        RebuildValues {
            atoms: vec![false],
            title: Some("v".into()),
            app_id: None,
        },
        CALLED,
    );
    rebuilds.flush(t(3), &mut host);
    rebuilds.want(SLOT, window(1), 2, values(false), CALLED);
    rebuilds.flush(t(4), &mut host);
    let changed = |atoms, title| NoticeCause::Changed {
        atoms,
        title,
        app_id: false,
    };
    assert_eq!(
        host.causes,
        [
            NoticeCause::First,
            changed(false, true),
            changed(true, false),
            changed(true, true),
            NoticeCause::First,
        ]
    );
    assert_eq!(host.causes[3].to_string(), "atoms+title");
    assert_eq!(host.causes[0].to_string(), "first");
}

/// A window whose slot reads its title or else its app id, with the host's diff it draws.
struct Drawn {
    rebuilds: Rebuilds,
    host: Host,
    now: u64,
    diff: Option<SharedNames>,
    reads_title: bool,
}

impl Drawn {
    /// Called `app_id` and `title`, which a rule hides as every name, the host asked for its
    /// first diff; the slot reads the title.
    fn new(app_id: &str, title: &str) -> Self {
        Self::reading(true, app_id, title)
    }

    /// The same, of a slot that reads the title or else the app id.
    fn reading(reads_title: bool, app_id: &str, title: &str) -> Self {
        let mut drawn = Self {
            rebuilds: Rebuilds::default(),
            host: Host {
                hidden: "*",
                ..speaking()
            },
            now: 0,
            diff: None,
            reads_title,
        };
        drawn.is_called(app_id, title);
        assert_eq!(drawn.asked(), ["first"]);
        drawn
    }

    fn is_called(&mut self, app_id: &str, title: &str) {
        let values = RebuildValues {
            title: self.reads_title.then(|| title.into()),
            app_id: (!self.reads_title).then(|| app_id.into()),
            ..RebuildValues::default()
        };
        let called = (app_id, title);
        self.rebuilds.want(SLOT, window(1), 1, values, called);
        self.follow();
    }

    /// The host's diff comes, the answer to notice `id`.
    fn takes(&mut self, id: Option<u32>) {
        self.diff = Some(self.rebuilds.taken(SLOT, window(1), id));
        self.follow();
        if let Some(id) = id {
            self.rebuilds.answered(SLOT, window(1), id);
        }
    }

    fn follow(&mut self) {
        if let Some(diff) = &self.diff {
            self.rebuilds.drawn(SLOT, window(1), diff);
        }
    }

    /// Why the host is asked now, each a loop of its own.
    fn asked(&mut self) -> Vec<String> {
        let before = self.host.causes.len();
        for _ in 0..3 {
            self.now += 1;
            self.rebuilds.flush(t(self.now), &mut self.host);
        }
        let causes = self.host.causes[before..].iter();
        causes.map(NoticeCause::to_string).collect()
    }

    fn times_out(&mut self) {
        self.now += 1000;
        self.rebuilds.due(t(self.now));
    }

    fn titles(&self) -> Vec<&str> {
        let diff = self.diff.as_ref().expect("a diff");
        diff.iter().map(|names| names.title.as_str()).collect()
    }
}

/// The host reads the title in the world, which may have shown another between its notice and
/// its answer: what it made of that is asked for again, once.
#[test]
fn a_title_said_and_taken_back_while_a_notice_is_in_flight_is_asked_for_again() {
    let mut w = Drawn::new("app", "news");
    w.is_called("app", "bank");
    w.is_called("app", "news");
    w.takes(Some(1));
    assert_eq!(w.titles(), ["bank", "news"]);
    assert_eq!(w.asked(), ["again"]);
    w.takes(Some(2));
    assert_eq!(w.titles(), ["news"]);
    assert_eq!(w.asked(), [""; 0], "once");
}

/// The host makes its diffs again and again without a notice, each time from what it may have
/// read before: it is asked once for each name the window gets.
#[test]
fn diffs_of_no_notice_are_asked_for_once_for_each_name() {
    let mut w = Drawn::new("app", "news");
    w.takes(Some(1));
    for (n, app_id) in ["bank", "post", "bank"].into_iter().enumerate() {
        w.is_called(app_id, "news");
        assert_eq!(w.asked(), ["again"], "a name the slot does not read");
        for _ in 0..5 {
            w.takes(None);
            assert_eq!(w.asked(), [""; 0], "asked already");
        }
        w.takes(Some(n as u32 + 2));
        for _ in 0..5 {
            w.takes(None);
            assert_eq!(w.asked(), [""; 0], "of its own name");
        }
    }
}

/// What the host made may be of a former name: while no rule hides that one, nothing asks for it
/// again or waits to; a rule that comes to hide it does.
#[test]
fn a_former_name_is_asked_for_again_once_a_rule_hides_it() {
    let mut w = Drawn::new("app", "news");
    w.host.hidden = "bank";
    w.takes(Some(1));
    for app_id in ["a", "b", "c"] {
        w.is_called(app_id, "news");
        assert!(!w.rebuilds.waiting(), "{app_id}");
        assert_eq!(w.asked(), [""; 0], "{app_id}");
    }
    w.follow();
    w.host.hidden = "news";
    assert_eq!(w.asked(), ["again"]);
    w.takes(Some(2));
    assert_eq!(w.asked(), [""; 0]);
}

/// A name the window had for a moment, which the host may have made its diff of, though the slot
/// does not read what changed.
#[test]
fn a_former_name_a_rule_hides_is_asked_about_among_others() {
    let mut w = Drawn::reading(false, "app", "news");
    w.host.hidden = "bank";
    for title in ["post", "bank", "news"] {
        w.is_called("app", title);
    }
    w.takes(Some(1));
    assert_eq!(w.titles(), ["post", "bank", "news"]);
    assert_eq!(w.asked(), ["again"]);
    for title in ["post", "news"] {
        w.is_called("app", title);
    }
    w.takes(Some(2));
    assert_eq!(w.titles(), ["post", "news"]);
    assert_eq!(w.asked(), [""; 0], "no rule hides that one");
}

/// What happens between a window, the loop and a host that reads the window's title in the world
/// whenever it likes.
#[derive(Copy, Clone, Debug)]
enum Turn {
    Called(&'static str),
    /// A loop sends what waits: the host reads the title with a notice.
    Loop,
    Reads,
    Answers,
    /// The host sends a diff of what it read last, asked for or not.
    Sends,
}

/// Whatever the order, no rule hiding anything: the host is asked no more often than the window's
/// title changed, and what it made last says the title of now.
#[test]
fn a_title_the_slot_reads_is_drawn_in_the_end_and_asked_for_at_most_once_a_change() {
    use Turn::*;
    const TURNS: [Turn; 6] = [Called("news"), Called("bank"), Loop, Reads, Answers, Sends];
    const LENGTH: u32 = 6;
    for order in 0..TURNS.len().pow(LENGTH) {
        let turns = (0..LENGTH).map(|n| TURNS[order / TURNS.len().pow(n) % TURNS.len()]);
        let turns: Vec<Turn> = turns.collect();
        let mut w = Drawn::new("app", "news");
        w.host.hidden = "nothing";
        let (mut now, mut read, mut drawn) = ("news", "news", "");
        let (mut changes, mut asked) = (0, 0);
        let mut waits = Some(1);
        // In the end the loop runs and the host answers until nothing is asked.
        let end = [Loop, Answers].into_iter().cycle().take(8);
        for turn in turns.iter().copied().chain(end) {
            match turn {
                Called(title) => {
                    changes += usize::from(title != now);
                    now = title;
                    w.is_called("app", title);
                }
                Loop => {
                    let causes = w.asked();
                    if !causes.is_empty() {
                        asked += causes.len();
                        waits = Some(asked as u32 + 1);
                        read = now;
                    }
                }
                Reads => read = now,
                Answers => {
                    if let Some(id) = waits.take() {
                        w.takes(Some(id));
                        drawn = read;
                    }
                }
                Sends => {
                    w.takes(None);
                    drawn = read;
                }
            }
        }
        assert_eq!(waits, None, "{turns:?}: it is asked on and on");
        assert_eq!(drawn, now, "{turns:?}");
        assert!(asked <= changes, "{turns:?}: {asked} for {changes}");
    }
}

/// Where the host refuses to answer, or says nothing, nothing asks it over and over.
#[test]
fn a_notice_without_an_answer_is_not_told_again() {
    let mut w = Drawn::new("app", "news");
    w.takes(Some(1));
    w.is_called("app", "bank");
    assert_eq!(w.asked(), ["title"]);
    w.times_out();
    w.follow();
    assert_eq!(w.asked(), [""; 0], "it said nothing");
    assert_eq!(w.titles(), ["news"]);
    w.is_called("app", "post");
    assert_eq!(w.asked(), ["title"]);
    w.rebuilds.answered(SLOT, window(1), 3);
    w.follow();
    assert_eq!(w.asked(), [""; 0], "its patch was refused");
    w.takes(Some(3));
    assert_eq!(w.titles(), ["post"], "late");
}

/// A diff of a window that does not draw the slot is of names nobody kept.
#[test]
fn a_diff_for_no_window_of_the_slot_may_be_of_any_name() {
    let mut rebuilds = Rebuilds::default();
    let names = rebuilds.taken(SLOT, window(1), None);
    assert!(names.iter().all(|names| names.are_lost()) && names.len() == 1);
}
