// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (judgment-log 144.5): when a window's shares turn its Captured look on and off: a second
//! after its oldest live share started, three seconds after its last share ended, never for a
//! share shorter than a second, and once for a picker's preview and the real share after it
//! (the user's Vesktop logs: a 0.697 s preview, the real cast 2.0 s later; 0.472 s, 2.379 s).

use std::time::Duration;

use koke_time::MonoTime;

use super::{OFF_AFTER, ON_AFTER, SharedWindows};
use crate::wm::WindowId;

/// `ms` milliseconds after the tests' start.
fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_secs(100) + Duration::from_millis(ms))
}

fn window(n: u32) -> WindowId {
    WindowId::from_parts(n, 1)
}

/// The turns of a window shared from `start` for `long` milliseconds, then by a second share
/// `gap` milliseconds after the first ended (none: no second), followed every 10 ms to 20 s.
fn turns_of(long: u64, gap: Option<u64>) -> Vec<(u64, bool)> {
    let mut shared = SharedWindows::default();
    let w = window(1);
    let mut turns = Vec::new();
    for ms in (0..20_000).step_by(10) {
        let first = (ms < long).then_some((w, at(0)));
        let second = gap
            .map(|gap| long + gap)
            .filter(|&from| ms >= from)
            .map(|from| (w, at(from)));
        let flips = shared.follow(at(ms), first.into_iter().chain(second));
        turns.extend(flips.into_iter().map(|(_, on)| (ms, on)));
    }
    turns
}

#[test]
fn a_share_turns_the_look_on_after_a_second_and_not_before() {
    let mut shared = SharedWindows::default();
    let w = window(1);
    assert_eq!(shared.follow(at(0), [(w, at(0))]), []);
    assert_eq!(shared.follow(at(999), [(w, at(0))]), [], "0.999 s");
    assert_eq!(shared.follow(at(1000), [(w, at(0))]), [(w, true)], "1 s");
    assert_eq!(shared.wearing(), 1);
    assert_eq!(shared.follow(at(5000), [(w, at(0))]), [], "once");
}

/// The user's Vesktop pattern (verify-feasibility A-1): the picker's preview cast, then the
/// real one about two seconds after it ended: the look turns on once, a second into the real
/// share, and never off and on.
#[test]
fn a_preview_then_the_real_share_two_seconds_later_never_turns_it_off_and_on() {
    for (preview, gap) in [(697_u64, 2000), (472, 2379), (780, 2000)] {
        let on = preview + gap + 1000;
        // The steps are 10 ms: the turn is at the first step at or past it.
        let step = on.div_ceil(10) * 10;
        assert_eq!(
            turns_of(preview, Some(gap)),
            [(step, true)],
            "a {preview} ms preview, the real share {gap} ms after it"
        );
    }
}

#[test]
fn a_one_shot_never_turns_it_on() {
    for long in [70, 120, 990] {
        assert_eq!(turns_of(long, None), [], "a share of {long} ms");
    }
}

#[test]
fn the_look_stays_three_seconds_after_the_last_share() {
    let mut shared = SharedWindows::default();
    let w = window(1);
    shared.follow(at(0), [(w, at(0))]);
    assert_eq!(shared.follow(at(1000), [(w, at(0))]), [(w, true)]);
    assert_eq!(shared.follow(at(2000), []), [], "the share ended");
    assert_eq!(shared.follow(at(4999), []), [], "2.999 s after");
    assert_eq!(shared.follow(at(5000), []), [(w, false)], "3 s after");
    assert_eq!(shared.wearing(), 0);
    assert_eq!(shared.follow(at(9000), []), []);
    assert_eq!(OFF_AFTER, Duration::from_secs(3));
}

#[test]
fn a_share_again_within_the_hold_keeps_the_look_without_a_flip() {
    let mut shared = SharedWindows::default();
    let w = window(1);
    shared.follow(at(0), [(w, at(0))]);
    assert_eq!(shared.follow(at(1000), [(w, at(0))]), [(w, true)]);
    assert_eq!(shared.follow(at(2000), []), []);
    assert_eq!(shared.follow(at(4500), [(w, at(4500))]), [], "shared again");
    assert_eq!(shared.follow(at(4600), [(w, at(4500))]), []);
    assert_eq!(
        shared.follow(at(5000), [(w, at(4500))]),
        [],
        "the first hold's end"
    );
    assert_eq!(shared.follow(at(6000), []), [], "the second share ended");
    assert_eq!(shared.follow(at(8999), []), []);
    assert_eq!(shared.follow(at(9000), []), [(w, false)]);
}

#[test]
fn the_oldest_live_share_counts() {
    let mut shared = SharedWindows::default();
    let w = window(1);
    shared.follow(at(0), [(w, at(0))]);
    assert_eq!(
        shared.follow(at(600), [(w, at(500)), (w, at(0))]),
        [],
        "two shares"
    );
    assert_eq!(
        shared.follow(at(1000), [(w, at(500)), (w, at(0))]),
        [(w, true)],
        "the older is a second old"
    );
    // The older ends: the younger keeps it on.
    assert_eq!(shared.follow(at(1200), [(w, at(500))]), []);
    assert_eq!(shared.follow(at(9000), [(w, at(500))]), []);

    // Another window: the older of two ends before its second, the younger counts from its
    // own start.
    let v = window(2);
    let t = 20_000;
    shared.follow(at(t), [(v, at(t)), (v, at(t + 400))]);
    assert_eq!(shared.follow(at(t + 900), [(v, at(t + 400))]), []);
    assert_eq!(
        shared.follow(at(t + 1000), [(v, at(t + 400))]),
        [],
        "the younger is 0.6 s old"
    );
    assert_eq!(shared.follow(at(t + 1400), [(v, at(t + 400))]), [(v, true)]);
}

#[test]
fn the_deadline_is_the_next_turn() {
    let mut shared = SharedWindows::default();
    let (w, v) = (window(1), window(2));
    assert_eq!(shared.deadline(), None, "idle");
    shared.follow(at(0), [(w, at(0))]);
    assert_eq!(shared.deadline(), Some(at(1000)), "waiting");
    shared.follow(at(300), [(w, at(0)), (v, at(200))]);
    assert_eq!(shared.deadline(), Some(at(1000)), "the earlier of two");
    shared.follow(at(1000), [(w, at(0)), (v, at(200))]);
    assert_eq!(shared.deadline(), Some(at(1200)), "w wears it, v waits");
    shared.follow(at(1200), [(w, at(0)), (v, at(200))]);
    assert_eq!(shared.deadline(), None, "both wear it while shared");
    shared.follow(at(2000), [(v, at(200))]);
    assert_eq!(shared.deadline(), Some(at(5000)), "w's hold");
    shared.follow(at(5000), []);
    assert_eq!(shared.deadline(), Some(at(8000)), "v's hold; w off");
    shared.follow(at(8000), []);
    assert_eq!(shared.deadline(), None);
    assert_eq!(ON_AFTER, Duration::from_secs(1));
}

/// Judgment-log 144.5 (Codex F13): a window that maps again is a new mapping: its share
/// counts its second afresh, even within the old mapping's hold.
#[test]
fn a_forgotten_window_counts_afresh() {
    let mut shared = SharedWindows::default();
    let w = window(1);
    shared.follow(at(0), [(w, at(0))]);
    assert_eq!(shared.follow(at(1000), [(w, at(0))]), [(w, true)]);
    assert_eq!(shared.follow(at(2000), []), []);
    shared.forget(w);
    assert_eq!(shared.wearing(), 0);
    assert_eq!(shared.follow(at(2500), [(w, at(2500))]), []);
    assert_eq!(shared.follow(at(3499), [(w, at(2500))]), []);
    assert_eq!(shared.follow(at(3500), [(w, at(2500))]), [(w, true)]);
}

/// A time that goes back (a share told a start after now, a follow before the last) is taken
/// as it comes: nothing panics, and a share whose start lies ahead waits.
#[test]
fn times_that_go_back_are_taken_as_they_come() {
    let mut shared = SharedWindows::default();
    let w = window(1);
    assert_eq!(shared.follow(at(1000), [(w, at(5000))]), []);
    assert_eq!(shared.follow(at(500), [(w, at(5000))]), []);
    assert_eq!(shared.follow(at(6000), [(w, at(5000))]), [(w, true)]);
    assert_eq!(shared.follow(at(7000), []), []);
    assert_eq!(
        shared.follow(at(100), []),
        [],
        "earlier than the hold's start"
    );
    let end = MonoTime::from_since_origin(Duration::MAX);
    assert_eq!(shared.follow(end, [(window(2), end)]), [(w, false)]);
}

/// Codex's review of S3, 2: a follow that comes late (here 0.1 s after the hold's end) and
/// sees a share that started after the hold ran out turns the look off, and that share waits
/// its own second; a share that started before the end keeps the look; one that started at the
/// end does not; one already a second old by the late follow leaves the look as it is.
#[test]
fn a_share_that_starts_after_the_hold_ran_out_waits_its_second() {
    let w = window(1);
    let held = || {
        let mut shared = SharedWindows::default();
        shared.follow(at(0), [(w, at(0))]);
        assert_eq!(shared.follow(at(1000), [(w, at(0))]), [(w, true)]);
        assert_eq!(
            shared.follow(at(2000), []),
            [],
            "gone: the hold ends at 5 s"
        );
        shared
    };
    let mut shared = held();
    assert_eq!(shared.follow(at(5100), [(w, at(5050))]), [(w, false)]);
    assert_eq!(shared.deadline(), Some(at(6050)), "its own second");
    assert_eq!(shared.follow(at(6049), [(w, at(5050))]), []);
    assert_eq!(shared.follow(at(6050), [(w, at(5050))]), [(w, true)]);

    for (start, follow, turns, wearing) in [
        (4999, 5100, vec![], 1),
        (5000, 5100, vec![(w, false)], 0),
        (5050, 7000, vec![], 1),
    ] {
        let mut shared = held();
        assert_eq!(
            shared.follow(at(follow), [(w, at(start))]),
            turns,
            "a share from {start} ms seen at {follow} ms"
        );
        assert_eq!(shared.wearing(), wearing, "from {start} ms");
    }
}

/// Codex's review of S3, 7: near the end of the clock's range a hold neither ends at once nor
/// leaves a deadline that has passed (the loop would wake for ever): a turn whose time is past
/// the range has no deadline and never comes.
#[test]
fn the_end_of_time_neither_ends_a_hold_early_nor_wakes_for_ever() {
    let end = MonoTime::from_since_origin(Duration::MAX);
    let before_end =
        |secs: u64| MonoTime::from_since_origin(Duration::MAX - Duration::from_secs(secs));
    let (w, v) = (window(1), window(2));
    let mut shared = SharedWindows::default();
    shared.follow(before_end(5), [(w, before_end(5))]);
    assert_eq!(
        shared.follow(before_end(4), [(w, before_end(5))]),
        [(w, true)]
    );
    assert_eq!(
        shared.follow(before_end(2), []),
        [],
        "held: its end is past the range"
    );
    assert_eq!(shared.deadline(), None);
    assert_eq!(shared.follow(end, []), [], "two seconds held");
    assert_eq!(shared.follow(end, [(v, end)]), []);
    assert_eq!(shared.deadline(), None, "v's second is past the range");
    assert_eq!(shared.follow(end, [(v, end)]), []);
}
