// SPDX-License-Identifier: GPL-3.0-or-later
//! The wait for a consumer that has every buffer of its cast (ADR-010 decision 11): only a look at
//! the stream tells that one came back.
//!
//! - The looks are further and further apart, by a part of how long it waits already. They wake
//!   no output.
//! - A consumer that gave none back for [`REMAKE_AFTER`] has its buffers made again, once: one
//!   that lost them goes on with the new ones. While such waits come one after another it is not
//!   done again, for a consumer may just be that slow.
//! - Before either, however late the loop comes to it, there is a last look, and [`LAST_LOOK`] for
//!   what it finds.
//! - One that gave none back for [`END_AFTER`] ends its cast. That is long after, since one that
//!   takes a frame every few seconds looks the same, and the wait costs two cycles a second.
//!
//! This holds the times alone; the cast's sink looks, and says whether it still waits.

use std::time::Duration;

use koke_time::MonoTime;

/// How far the looks are apart, at first and at most.
const LOOKS_APART: (Duration, Duration) = (Duration::from_millis(16), Duration::from_millis(500));
/// How long a graph cycle has to tell of a buffer that came back.
const LAST_LOOK: Duration = Duration::from_millis(100);
const REMAKE_AFTER: Duration = Duration::from_secs(2);
const END_AFTER: Duration = Duration::from_secs(30);
/// Without a wait of [`REMAKE_AFTER`] for so long, the next one may make the buffers again.
const FORGET_AFTER: Duration = Duration::from_secs(60);

/// What a wait has come to.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// The buffers that came back are looked for.
    Look,
    /// The buffers are to be made again.
    Remake,
    /// The cast is to end.
    End,
}

/// The waits of one cast.
#[derive(Debug, Default)]
pub(super) struct Stall {
    wait: Option<Wait>,
    /// When the last wait was over that was long enough for the buffers to be made again.
    long: Option<MonoTime>,
}

#[derive(Debug)]
struct Wait {
    since: MonoTime,
    look: MonoTime,
    /// The last look before what is due now was taken.
    looked: bool,
    remade: bool,
}

impl Stall {
    /// The cast waits for its consumer at `now`, or does not (any more).
    pub(super) fn follow(&mut self, now: MonoTime, waits: bool) {
        if !waits {
            if let Some(wait) = self.wait.take()
                && now.saturating_duration_since(wait.since) >= REMAKE_AFTER
            {
                self.long = Some(now);
            }
            return;
        }
        self.wait.get_or_insert(Wait {
            since: now,
            look: now.checked_add(LOOKS_APART.0).unwrap_or(now),
            looked: false,
            remade: false,
        });
    }

    /// Whether it waits since before the buffers were made again.
    pub(super) fn remade(&self) -> bool {
        self.wait.as_ref().is_some_and(|wait| wait.remade)
    }

    /// When [`Self::step`] is to be called next.
    pub(super) fn deadline(&self) -> Option<MonoTime> {
        self.wait.as_ref().map(|wait| wait.look)
    }

    /// What is to be done at `now`, if anything.
    pub(super) fn step(&mut self, now: MonoTime) -> Option<Step> {
        let wait = self.wait.as_mut().filter(|wait| wait.look <= now)?;
        let waited = now.saturating_duration_since(wait.since);
        let again = |long: MonoTime| now.saturating_duration_since(long) < FORGET_AFTER;
        let step = if waited >= END_AFTER {
            Step::End
        } else if waited >= REMAKE_AFTER && !self.long.is_some_and(again) {
            Step::Remake
        } else {
            Step::Look
        };
        wait.looked = step != Step::Look && !wait.looked;
        let (step, apart) = if wait.looked {
            (Step::Look, LAST_LOOK)
        } else {
            let apart = (waited / 4).clamp(LOOKS_APART.0, LOOKS_APART.1);
            (step, apart)
        };
        wait.look = now.checked_add(apart).unwrap_or(now);
        if step == Step::Remake {
            self.long = Some(now);
            wait.remade = true;
        }
        Some(step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The steps until `until` after `start`, each with when it came.
    fn steps(stall: &mut Stall, start: MonoTime, until: Duration) -> Vec<(Duration, Step)> {
        let mut steps = Vec::new();
        while let Some(at) = stall.deadline() {
            let after = at.saturating_duration_since(start);
            if after > until {
                break;
            }
            let step = stall.step(at).expect("it is due");
            steps.push((after, step));
            if step == Step::End {
                stall.follow(at, false);
            }
        }
        steps
    }

    fn after(start: MonoTime, time: Duration) -> MonoTime {
        start.checked_add(time).expect("a time")
    }

    /// The looks grow apart; the buffers are made again once, and the end comes long after.
    #[test]
    fn a_wait_without_an_end_ends_its_cast() {
        let start = MonoTime::ORIGIN;
        let mut stall = Stall::default();
        assert_eq!(stall.deadline(), None);
        stall.follow(start, true);
        let steps = steps(&mut stall, start, Duration::from_secs(100));
        assert!(steps.len() < 100, "{steps:?}");
        let within_a_second = |second: u64| {
            let of = |at: Duration| at.as_secs() == second;
            steps.iter().filter(|(at, _)| of(*at)).count()
        };
        assert!(within_a_second(0) <= 20, "{steps:?}");
        assert!(within_a_second(10) <= 2, "{steps:?}");
        let others = steps.iter().filter(|(_, step)| *step != Step::Look);
        let others: Vec<(u64, Step)> = others.map(|(at, step)| (at.as_secs(), *step)).collect();
        assert_eq!(others, [(2, Step::Remake), (30, Step::End)]);
    }

    /// However late it is come to, the buffers are looked for once more before they are made again
    /// and before the end: only a look tells that one came back.
    #[test]
    fn a_wait_looks_once_more_before_it_acts() {
        let start = MonoTime::ORIGIN;
        for (late, step) in [(5, Step::Remake), (40, Step::End)] {
            let mut stall = Stall::default();
            stall.follow(start, true);
            let now = after(start, Duration::from_secs(late));
            assert_eq!(stall.step(now), Some(Step::Look));
            let next = stall.deadline().expect("it waits");
            let soon = next.saturating_duration_since(now);
            assert!((1..=200).contains(&soon.as_millis()), "{soon:?}");
            assert_eq!(stall.step(next), Some(step));
        }
    }

    /// A consumer that gives a buffer back every few seconds has them made again once, however
    /// often it is waited for; one whose waits were short, or long ago, starts anew.
    #[test]
    fn a_slow_consumer_has_its_buffers_made_again_once() {
        let start = MonoTime::ORIGIN;
        let mut stall = Stall::default();
        let mut now = start;
        let mut remade = Vec::new();
        for wait in [1, 10, 10, 1, 20, 10] {
            stall.follow(now, true);
            for (_, step) in steps(&mut stall, now, Duration::from_secs(wait)) {
                if step != Step::Look {
                    remade.push((wait, step));
                }
            }
            now = after(now, Duration::from_secs(wait));
            stall.follow(now, false);
        }
        assert_eq!(remade, [(10, Step::Remake)]);

        now = after(now, FORGET_AFTER);
        stall.follow(now, true);
        let again = steps(&mut stall, now, REMAKE_AFTER * 2);
        assert!(again.iter().any(|(_, step)| *step == Step::Remake));
    }
}
