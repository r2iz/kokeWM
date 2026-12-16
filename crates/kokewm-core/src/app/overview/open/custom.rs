// SPDX-License-Identifier: GPL-3.0-or-later
//! The Custom round trip of one open mode (m7-plan 4.6; CX2-10, CX3-6): each Custom action
//! is a request numbered within the open (rising, never 0), on the target fixed when it was
//! made, to the connection then; the policy's answer applies at most once, when its connection
//! and number match the request outstanding; any other is dropped. A request lapses when the
//! mode ends, the connection changes, its deadline passes or it was answered. The deadline
//! is kept by the time the answer or an input comes (CX11-1), not only when the timer lapses
//! the request. Pure: the app sends the event and carries the answer out.

use koke_time::MonoTime;

/// A request outstanding.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Outstanding<C, T> {
    number: u32,
    connection: C,
    target: T,
    deadline: MonoTime,
}

/// The Custom requests of an open mode: at most one outstanding (the scene stays as it is
/// until it is answered or lapses).
#[derive(Clone, Debug)]
pub(crate) struct Customs<C, T> {
    last: u32,
    outstanding: Option<Outstanding<C, T>>,
}

impl<C, T> Default for Customs<C, T> {
    fn default() -> Self {
        Self {
            last: 0,
            outstanding: None,
        }
    }
}

impl<C: Copy + PartialEq, T: Copy> Customs<C, T> {
    /// A new request on `target` to `connection`, answered by `deadline`: its number (it
    /// replaces one outstanding, which lapses).
    pub(crate) fn ask(&mut self, connection: C, target: T, deadline: MonoTime) -> u32 {
        self.last = self.last.checked_add(1).unwrap_or(1);
        self.outstanding = Some(Outstanding {
            number: self.last,
            connection,
            target,
            deadline,
        });
        self.last
    }

    /// The answer from `connection` to request `number` at `now`: the request's target, once,
    /// if it is the one outstanding from that connection and its deadline has not passed;
    /// `None` (dropped) otherwise.
    pub(crate) fn answer(&mut self, connection: C, number: u32, now: MonoTime) -> Option<T> {
        self.expire(now);
        let outstanding = self.outstanding?;
        if outstanding.number != number || outstanding.connection != connection {
            return None;
        }
        self.outstanding = None;
        Some(outstanding.target)
    }

    /// Whether a request waits for its answer at `now` (one whose deadline passed does not,
    /// before the timer lapses it).
    pub(crate) fn waiting(&self, now: MonoTime) -> bool {
        self.outstanding.is_some_and(|o| now < o.deadline)
    }

    /// The outstanding request's deadline.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.outstanding.map(|o| o.deadline)
    }

    /// The request outstanding lapses if its deadline passed by `now`: whether it did.
    pub(crate) fn expire(&mut self, now: MonoTime) -> bool {
        let passed = self.outstanding.is_some_and(|o| o.deadline <= now);
        if passed {
            self.outstanding = None;
        }
        passed
    }

    /// The request outstanding lapses (the mode ends or closes, the connection changed).
    pub(crate) fn lapse(&mut self) {
        self.outstanding = None;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_time::MonoTime;

    use super::Customs;

    fn at(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }

    #[test]
    fn an_answer_applies_once_to_the_request_outstanding() {
        let mut customs: Customs<u64, char> = Customs::default();
        let first = customs.ask(1, 'a', at(100));
        assert_eq!(first, 1);
        assert!(customs.waiting(at(0)));
        assert_eq!(
            customs.answer(2, first, at(0)),
            None,
            "another connection's"
        );
        assert_eq!(customs.answer(1, first + 1, at(0)), None, "another number");
        assert_eq!(customs.answer(1, first, at(0)), Some('a'));
        assert_eq!(customs.answer(1, first, at(0)), None, "applied once");
        assert!(!customs.waiting(at(0)));
    }

    /// The numbers rise within an open, so a late answer to a request that lapsed never
    /// matches a later one.
    #[test]
    fn a_late_answer_to_a_lapsed_request_is_dropped() {
        let mut customs: Customs<u64, char> = Customs::default();
        let first = customs.ask(1, 'a', at(100));
        assert!(!customs.expire(at(99)));
        assert!(customs.expire(at(100)));
        let second = customs.ask(1, 'b', at(300));
        assert!(second > first);
        assert_eq!(customs.answer(1, first, at(100)), None);
        assert_eq!(customs.deadline(), Some(at(300)));
        customs.lapse();
        assert_eq!(customs.answer(1, second, at(100)), None);
        assert_eq!(customs.deadline(), None);
    }

    /// CX11-1: the deadline is kept by the time the answer or the input comes, not by the
    /// timer or a frame lapsing the request first.
    #[test]
    fn an_answer_after_its_deadline_is_dropped_with_no_timer() {
        let mut customs: Customs<u64, char> = Customs::default();
        let first = customs.ask(1, 'a', at(100));
        assert!(customs.waiting(at(99)));
        assert!(!customs.waiting(at(100)), "the deadline passed");
        assert_eq!(customs.answer(1, first, at(100)), None, "too late");
        assert_eq!(customs.deadline(), None, "it lapsed");
        let second = customs.ask(1, 'b', at(300));
        assert_eq!(customs.answer(1, second, at(299)), Some('b'), "in time");
    }
}
