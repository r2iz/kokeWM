// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: `app::ui::rebuild` (m6-plan 3.59, 4.3a the rebuild, 4.11): one notice in flight a
//! window and slot, the latest values once after its answer, 64 a loop, the end by its
//! answer, a second's silence, a new declaration or the host's going, and every window told
//! again by the next host; and the names a window's diff goes by, from the notice it answers.

use std::time::Duration;

use koke_policy::contract::UiSlotId;
use koke_time::MonoTime;

use super::{
    ANSWER_WAIT, MAX_NAMES, MAX_NOTICES_PER_LOOP, NoticeCause, Notices, RebuildValues, Rebuilds,
};
use crate::app::ui::test_support::window;
use crate::wm::WindowId;

/// A host that numbers its notices from 1 and records them.
#[derive(Default)]
struct Host {
    told: Vec<(UiSlotId, WindowId, Vec<bool>, u32)>,
    causes: Vec<NoticeCause>,
    declared: bool,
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

fn t(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

#[test]
fn one_notice_in_flight_and_the_latest_values_once_after_its_answer() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    rebuilds.want(SLOT, window(1), 1, values(false));
    assert_eq!(rebuilds.flush(t(0), &mut host), 1);
    assert_eq!(host.told, [(SLOT, window(1), vec![false], 1)]);
    rebuilds.want(SLOT, window(1), 1, values(false));
    assert_eq!(rebuilds.flush(t(1), &mut host), 0, "told already");

    rebuilds.want(SLOT, window(1), 1, values(true));
    rebuilds.want(SLOT, window(1), 1, values(false));
    rebuilds.want(SLOT, window(1), 1, values(true));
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
    rebuilds.want(SLOT, window(1), 1, values(false));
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
        rebuilds.want(SLOT, window(n), 1, values(false));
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
    rebuilds.want(SLOT, window(1), 1, values(false));
    rebuilds.want(SLOT, window(2), 1, values(false));
    rebuilds.flush(t(0), &mut host);
    assert_eq!(rebuilds.deadline(), t(0).checked_add(ANSWER_WAIT));
    rebuilds.want(SLOT, window(1), 1, values(true));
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
    rebuilds.want(SLOT, window(1), 1, values(false));
    rebuilds.flush(t(0), &mut host);
    rebuilds.want(SLOT, window(1), 2, values(false));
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
    rebuilds.want(SLOT, window(1), 1, values(false));
    rebuilds.want(SLOT, window(2), 1, values(true));
    rebuilds.flush(t(0), &mut host);
    rebuilds.host_gone();
    assert_eq!(rebuilds.in_flight(SLOT, window(1)), None);
    assert_eq!(rebuilds.deadline(), None);
    rebuilds.want(SLOT, window(1), 1, values(true));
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
fn a_notice_not_told_has_nothing_in_flight_and_a_forgotten_window_nothing_at_all() {
    let mut rebuilds = Rebuilds::default();
    let mut undeclared = Host::default();
    rebuilds.want(SLOT, window(1), 1, values(false));
    assert_eq!(rebuilds.flush(t(0), &mut undeclared), 1);
    assert_eq!(rebuilds.in_flight(SLOT, window(1)), None);
    rebuilds.want(SLOT, window(2), 1, values(false));
    rebuilds.forget_window(window(2));
    rebuilds.want(SLOT, window(3), 1, values(false));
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
    rebuilds.want(SLOT, window(1), 1, values(false));
    rebuilds.flush(t(0), &mut host);
    assert!(rebuilds.answered(SLOT, window(1), 1));
    let titled = RebuildValues {
        title: Some("u".into()),
        ..values(false)
    };
    rebuilds.want(SLOT, window(1), 1, titled.clone());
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
    );
    rebuilds.flush(t(3), &mut host);
    rebuilds.want(SLOT, window(1), 2, values(false));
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

/// What a slot that reads its windows' titles is told: `rebuilds`' window says `title`.
fn says(rebuilds: &mut Rebuilds, title: &str) {
    let values = RebuildValues {
        title: Some(title.into()),
        ..RebuildValues::default()
    };
    rebuilds.want(SLOT, window(1), 1, values);
    rebuilds.reads(SLOT, window(1), None, Some(title));
}

/// The names the window's diff may show, as `APP_ID/TITLE`, while the window says `bank/now`.
fn made_under(rebuilds: &Rebuilds) -> Vec<String> {
    let names = rebuilds.made_under(SLOT, window(1), ("bank", "now"));
    (names.iter())
        .map(|names| match names.are_lost() {
            true => "lost".to_owned(),
            false => format!("{}/{}", names.app_id, names.title),
        })
        .collect()
}

/// The host gives the window a diff, its answer to notice `id`.
fn answers(rebuilds: &mut Rebuilds, id: u32) -> bool {
    rebuilds.patched(SLOT, window(1));
    let changed = rebuilds.remade(SLOT, window(1), id, true);
    rebuilds.answered(SLOT, window(1), id);
    changed
}

#[test]
fn a_diff_goes_by_what_the_window_said_from_its_notice_to_its_answer() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    says(&mut rebuilds, "first");
    rebuilds.flush(t(0), &mut host);
    assert_eq!(made_under(&rebuilds), ["lost"], "one from before");
    says(&mut rebuilds, "second");
    answers(&mut rebuilds, 1);
    assert_eq!(made_under(&rebuilds), ["bank/first", "bank/second"]);

    rebuilds.flush(t(1), &mut host);
    says(&mut rebuilds, "third");
    assert_eq!(
        made_under(&rebuilds),
        ["bank/first", "bank/second"],
        "drawn still"
    );
    assert!(answers(&mut rebuilds, 2));
    assert_eq!(made_under(&rebuilds), ["bank/second", "bank/third"]);
}

/// A window would stay hidden for a title nothing draws any more, had the answer to be in time.
#[test]
fn an_answer_past_the_wait_still_tells_what_the_diff_goes_by() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    says(&mut rebuilds, "old");
    rebuilds.flush(t(0), &mut host);
    answers(&mut rebuilds, 1);
    says(&mut rebuilds, "new");
    rebuilds.flush(t(1), &mut host);
    rebuilds.due(t(2000));
    assert_eq!(rebuilds.in_flight(SLOT, window(1)), None, "timed out");
    assert_eq!(made_under(&rebuilds), ["bank/old"]);
    assert!(answers(&mut rebuilds, 2));
    assert_eq!(made_under(&rebuilds), ["bank/new"]);
}

#[test]
fn a_refused_answer_leaves_the_names_of_the_diff_still_drawn() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    says(&mut rebuilds, "old");
    rebuilds.flush(t(0), &mut host);
    answers(&mut rebuilds, 1);
    says(&mut rebuilds, "new");
    rebuilds.flush(t(1), &mut host);
    assert!(!rebuilds.remade(SLOT, window(1), 2, false));
    assert_eq!(made_under(&rebuilds), ["bank/old"]);
}

/// The answer to a notice that timed out may come after the next notice was told: the diff is of
/// what was said since the first one, until the next answer.
#[test]
fn a_diff_between_two_notices_goes_by_the_names_since_the_first() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    says(&mut rebuilds, "old");
    rebuilds.flush(t(0), &mut host);
    rebuilds.due(t(1000));
    says(&mut rebuilds, "new");
    rebuilds.flush(t(2000), &mut host);
    answers(&mut rebuilds, 2);
    assert_eq!(made_under(&rebuilds), ["bank/new"]);

    says(&mut rebuilds, "newer");
    rebuilds.flush(t(3000), &mut host);
    rebuilds.due(t(4000));
    says(&mut rebuilds, "newest");
    rebuilds.flush(t(5000), &mut host);
    assert!(!answers(&mut rebuilds, 3), "not the last notice's");
    assert_eq!(
        made_under(&rebuilds),
        ["bank/new", "bank/newer", "bank/newest"]
    );
    assert!(answers(&mut rebuilds, 4));
    assert_eq!(made_under(&rebuilds), ["bank/newest"]);
}

/// The host reads the title in the world, which may have shown another between its notice and
/// its answer: what it made of that is asked for again, once.
#[test]
fn a_title_said_and_taken_back_while_a_notice_is_in_flight_is_asked_for_again() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    says(&mut rebuilds, "news");
    rebuilds.flush(t(0), &mut host);
    says(&mut rebuilds, "bank");
    says(&mut rebuilds, "news");
    answers(&mut rebuilds, 1);
    assert_eq!(made_under(&rebuilds), ["bank/news", "bank/bank"]);
    assert_eq!(rebuilds.flush(t(1), &mut host), 1);
    assert_eq!(host.causes[1].to_string(), "again");
    assert!(answers(&mut rebuilds, 2));
    assert_eq!(made_under(&rebuilds), ["bank/news"]);
    assert_eq!(rebuilds.flush(t(2), &mut host), 0, "once");
}

/// Names that ask for no notice would hide a window until one of its inputs changes.
#[test]
fn a_name_the_slot_does_not_read_is_the_windows_own_now() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    let values = RebuildValues {
        app_id: Some("bank".into()),
        ..RebuildValues::default()
    };
    rebuilds.want(SLOT, window(1), 1, values);
    rebuilds.reads(SLOT, window(1), Some("browser"), None);
    rebuilds.flush(t(0), &mut host);
    answers(&mut rebuilds, 1);
    assert_eq!(made_under(&rebuilds), ["browser/now"]);

    rebuilds.want(SLOT, window(2), 1, values_of_atoms());
    rebuilds.reads(SLOT, window(2), None, None);
    rebuilds.flush(t(1), &mut host);
    rebuilds.patched(SLOT, window(2));
    let none = rebuilds.made_under(SLOT, window(2), ("bank", "now"));
    assert!(none.is_empty(), "it reads neither");
}

fn values_of_atoms() -> RebuildValues {
    RebuildValues {
        atoms: vec![true],
        ..RebuildValues::default()
    }
}

#[test]
fn a_diff_of_more_names_than_are_kept_may_be_of_any() {
    let mut rebuilds = Rebuilds::default();
    let mut host = speaking();
    says(&mut rebuilds, "first");
    rebuilds.flush(t(0), &mut host);
    for n in 1..MAX_NAMES {
        says(&mut rebuilds, &format!("title {n}"));
    }
    answers(&mut rebuilds, 1);
    assert_eq!(made_under(&rebuilds).len(), MAX_NAMES);
    rebuilds.flush(t(1), &mut host);
    for n in 0..=MAX_NAMES {
        says(&mut rebuilds, &format!("another {n}"));
    }
    answers(&mut rebuilds, 2);
    let names = made_under(&rebuilds);
    assert_eq!(names.len(), MAX_NAMES + 1);
    assert_eq!(names.last().map(String::as_str), Some("lost"));

    rebuilds.flush(t(2), &mut host);
    answers(&mut rebuilds, 3);
    let last = format!("bank/another {MAX_NAMES}");
    assert_eq!(made_under(&rebuilds), [last], "known again");
}
