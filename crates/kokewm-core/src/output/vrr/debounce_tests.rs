// SPDX-License-Identifier: GPL-3.0-or-later
//! The debounce and cooldown of an output's VRR (L0, m5a-tables 4.3): every cell of the
//! state table, and the times its steps are due.

use std::time::Duration;

use koke_time::MonoTime;

use super::{DebounceStep, VrrAsk, VrrDebounce};

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

/// A debounce stepped by `(ms, ask)` in order, and the steps it made.
fn run(steps: &[(u64, VrrAsk)]) -> (VrrDebounce, Vec<DebounceStep>) {
    let mut d = VrrDebounce::default();
    let made = steps
        .iter()
        .map(|&(ms, ask)| d.follow(ask, at(ms)))
        .collect();
    (d, made)
}

use DebounceStep::{Entered, Held, Left, LeftAtOnce, Waits};
use VrrAsk::{Enter, Forbidden, Leave};

#[test]
fn out_enters_at_once_and_stays_out_otherwise() {
    assert_eq!(run(&[(0, Enter)]).1, [Entered]);
    let (d, steps) = run(&[(0, Leave), (10, Forbidden)]);
    assert_eq!(steps, [Held, Held]);
    assert!(!d.wanted());
    assert_eq!(d.deadline(), None, "no cooldown without an exit");
}

#[test]
fn in_starts_leaving_on_a_leave_and_is_still_wanted() {
    let (d, steps) = run(&[(0, Enter), (100, Leave)]);
    assert_eq!(steps, [Entered, Held]);
    assert!(d.wanted());
    assert_eq!(d.deadline(), Some(at(600)));
}

#[test]
fn leaving_is_entered_again_by_an_enter_before_its_end() {
    let (d, steps) = run(&[(0, Enter), (100, Leave), (599, Enter)]);
    assert_eq!(steps, [Entered, Held, Held]);
    assert!(d.wanted());
    assert_eq!(d.deadline(), None);
}

#[test]
fn leaving_leaves_once_the_leave_held_500_ms_and_cools_down_for_a_second() {
    let (d, steps) = run(&[(0, Enter), (100, Leave), (599, Leave)]);
    assert_eq!(steps[2], Held, "not yet");
    assert!(d.wanted());

    let (d, steps) = run(&[(0, Enter), (100, Leave), (600, Leave)]);
    assert_eq!(steps[2], Left);
    assert!(!d.wanted());
    assert_eq!(d.deadline(), Some(at(1600)));
}

#[test]
fn a_late_step_leaves_and_counts_the_cooldown_from_the_exit() {
    let (d, steps) = run(&[(0, Enter), (100, Leave), (750, Leave)]);
    assert_eq!(steps[2], Left);
    assert_eq!(d.deadline(), Some(at(1750)));
}

#[test]
fn a_forbid_leaves_in_and_leaving_at_once() {
    let (d, steps) = run(&[(0, Enter), (100, Forbidden)]);
    assert_eq!(steps, [Entered, LeftAtOnce]);
    assert!(!d.wanted());
    assert_eq!(d.deadline(), Some(at(1100)));

    let (d, steps) = run(&[(0, Enter), (100, Leave), (200, Forbidden)]);
    assert_eq!(steps, [Entered, Held, LeftAtOnce]);
    assert_eq!(d.deadline(), Some(at(1200)));
}

#[test]
fn an_enter_within_the_cooldown_waits_for_its_end_and_is_told_once() {
    let (d, steps) = run(&[
        (0, Enter),
        (100, Forbidden),
        (200, Enter),
        (300, Enter),
        (1099, Enter),
        (1100, Enter),
    ]);
    assert_eq!(
        steps,
        [
            Entered,
            LeftAtOnce,
            Waits { until: at(1100) },
            Held,
            Held,
            Entered
        ]
    );
    assert!(d.wanted());
}

#[test]
fn the_cooldown_ends_out_when_nothing_asks_and_keeps_its_end_under_a_forbid() {
    let (d, steps) = run(&[
        (0, Enter),
        (100, Forbidden),
        (500, Forbidden),
        (1100, Leave),
    ]);
    assert_eq!(steps, [Entered, LeftAtOnce, Held, Held]);
    assert!(!d.wanted());
    assert_eq!(d.deadline(), None);

    let (d, _) = run(&[(0, Enter), (100, Forbidden), (500, Forbidden)]);
    assert_eq!(d.deadline(), Some(at(1100)), "a forbid does not stretch it");
}

#[test]
fn a_forbid_lifted_within_the_cooldown_enters_at_its_end() {
    let (d, steps) = run(&[
        (0, Enter),
        (100, Forbidden),
        (400, Forbidden),
        (500, Enter),
        (1100, Enter),
    ]);
    assert_eq!(
        steps,
        [
            Entered,
            LeftAtOnce,
            Held,
            Waits { until: at(1100) },
            Entered
        ]
    );
    assert!(d.wanted());
}

#[test]
fn a_forbid_lifted_after_the_cooldown_enters_at_once() {
    let (_, steps) = run(&[
        (0, Enter),
        (100, Forbidden),
        (1500, Forbidden),
        (1600, Enter),
    ]);
    assert_eq!(steps, [Entered, LeftAtOnce, Held, Entered]);
}

#[test]
fn an_ask_to_enter_that_went_within_the_cooldown_is_not_entered_at_its_end() {
    let (d, steps) = run(&[
        (0, Enter),
        (100, Forbidden),
        (200, Enter),
        (300, Leave),
        (1100, Leave),
    ]);
    assert_eq!(
        steps,
        [Entered, LeftAtOnce, Waits { until: at(1100) }, Held, Held]
    );
    assert!(!d.wanted());
    let (_, steps) = run(&[
        (0, Enter),
        (100, Forbidden),
        (200, Enter),
        (300, Leave),
        (400, Enter),
    ]);
    assert_eq!(
        steps[4],
        Waits { until: at(1100) },
        "asked again within it, told again"
    );
}
