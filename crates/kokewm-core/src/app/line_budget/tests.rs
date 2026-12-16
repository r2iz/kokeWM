// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: `app::line_budget`: a key writes its period's lines, the rest are held back by kind
//! and told once, at its first line after the period or when it goes; keys do not share a
//! budget.

use std::time::Duration;

use koke_time::MonoTime;

use super::{Held, LineBudget, Verdict};

/// 3 lines a key in 10 s.
fn budget() -> LineBudget<u32, bool> {
    LineBudget::new(3, Duration::from_secs(10))
}

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

fn held(lines: &[(bool, u32)]) -> Held<bool> {
    Held(lines.iter().copied().collect())
}

const WRITE: Verdict<bool> = Verdict {
    held: None,
    write: true,
};
const HOLD: Verdict<bool> = Verdict {
    held: None,
    write: false,
};

/// A flood within a period writes its first lines and holds the rest back, counted by kind;
/// the first line after the period tells them first and is written, in a new period.
#[test]
fn a_key_writes_its_period_s_lines_and_tells_the_rest_later() {
    let mut budget = budget();
    for n in 0..3 {
        assert_eq!(budget.line(1, true, at(n)), WRITE, "line {n}");
    }
    for n in 3..10 {
        assert_eq!(budget.line(1, n % 2 == 0, at(n)), HOLD, "line {n}");
    }
    assert_eq!(
        budget.line(1, true, at(9_999)),
        HOLD,
        "the period is not over"
    );
    assert_eq!(
        budget.line(1, false, at(10_000)),
        Verdict {
            held: Some(held(&[(true, 4), (false, 4)])),
            write: true,
        },
        "the period is over: told, and written"
    );
    assert_eq!(budget.line(1, false, at(10_001)), WRITE, "a new period");
    assert_eq!(budget.line(1, false, at(10_002)), WRITE);
    assert_eq!(budget.line(1, false, at(10_003)), HOLD);
}

/// Each key has its own budget: one key's flood holds back no other key's lines.
#[test]
fn keys_do_not_share_a_budget() {
    let mut budget = budget();
    for n in 0..5 {
        let _ = budget.line(1, true, at(n));
    }
    assert_eq!(budget.line(2, true, at(5)), WRITE);
}

/// A key that goes tells what it held back since the last told; one that held back nothing
/// tells nothing, and a key that comes again starts a new period.
#[test]
fn a_key_that_goes_tells_what_it_held_back() {
    let mut budget = budget();
    for n in 0..5 {
        let _ = budget.line(1, true, at(n));
    }
    assert_eq!(budget.forget(&1), Some(held(&[(true, 2)])));
    assert_eq!(budget.forget(&1), None, "told once");
    assert_eq!(budget.line(1, true, at(6)), WRITE, "a new period");
    let _ = budget.line(2, true, at(7));
    assert_eq!(budget.forget(&2), None, "nothing held back");
}

/// Every key going tells each one's lines held back, those that held back none left out;
/// afterwards each starts a new period.
#[test]
fn every_key_going_tells_each_one_s_lines_held_back() {
    let mut budget = budget();
    for n in 0..5 {
        let _ = budget.line(1, true, at(n));
        let _ = budget.line(2, false, at(n));
    }
    let _ = budget.line(3, true, at(5));
    assert_eq!(
        budget.forget_all(),
        [(1, held(&[(true, 2)])), (2, held(&[(false, 2)]))]
    );
    assert_eq!(budget.line(1, true, at(6)), WRITE, "a new period");
}

/// A period over without a line held back tells nothing at the next line.
#[test]
fn a_period_without_lines_held_back_tells_nothing() {
    let mut budget = budget();
    let _ = budget.line(1, true, at(0));
    assert_eq!(budget.line(1, true, at(20_000)), WRITE);
}

/// The counts of a kind.
#[test]
fn held_lines_count_by_kind() {
    let lines = held(&[(true, 2)]);
    assert_eq!((lines.of(true), lines.of(false)), (2, 0));
}
