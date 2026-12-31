// SPDX-License-Identifier: GPL-3.0-or-later
//! How long an overlay shows, and how opaque it is meanwhile (ADR-047).
//!
//! | When | Its opacity |
//! |---|---|
//! | it comes | rises over [`FADE_IN`] |
//! | until its time is over | whole |
//! | its time is over, or it is told to go | falls over [`FADE_OUT`]; then it is over |
//! | it is shown again meanwhile | rises again from where it is, its time counted anew |
//!
//! A run that nothing interrupts ends [`MAX_RUN`] after it began, however often it is shown
//! again.

use std::time::Duration;

use koke_policy::overlay::MAX_RUN;
use koke_time::MonoTime;

/// How long an overlay takes to come.
pub(super) const FADE_IN: Duration = Duration::from_millis(120);

/// How long an overlay takes to go.
pub(super) const FADE_OUT: Duration = Duration::from_millis(200);

/// One run of an overlay (the table of [`self`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    /// The latest its fade out begins.
    latest: MonoTime,
    /// When it last began to rise, and how far it had come then (0 to 1).
    rising: (MonoTime, f64),
    /// When its fade out begins.
    until: MonoTime,
}

fn after(at: MonoTime, time: Duration) -> MonoTime {
    at.checked_add(time).unwrap_or(at)
}

impl Span {
    /// A run that begins at `now`, for `time`.
    pub(super) fn begin(now: MonoTime, time: Duration) -> Self {
        let latest = after(now, MAX_RUN);
        Self {
            latest,
            rising: (now, 0.0),
            until: after(now, time).min(latest),
        }
    }

    /// It is shown again at `now`, for `time` from then on.
    pub(super) fn again(&mut self, now: MonoTime, time: Duration) {
        let until = after(now, time).min(self.latest);
        if until > now {
            self.rising = (now, self.progress(now));
            self.until = until;
        }
    }

    /// It goes at `now`, if it is not going already.
    pub(super) fn end(&mut self, now: MonoTime) {
        self.until = self.until.min(now);
    }

    /// Whether its time is over at `t`: it goes, or is gone.
    pub(super) fn is_going(&self, t: MonoTime) -> bool {
        t >= self.until
    }

    /// How opaque it is at `t`.
    pub(super) fn opacity(&self, t: MonoTime) -> f32 {
        let p = self.progress(t);
        (p * p * (3.0 - 2.0 * p)) as f32
    }

    /// Whether nothing of it is left at `t`.
    pub(super) fn is_over(&self, t: MonoTime) -> bool {
        t >= self.over_at()
    }

    /// Whether its opacity changes from `t` on without another call.
    pub(super) fn moves(&self, t: MonoTime) -> bool {
        !self.is_over(t) && (self.is_going(t) || self.risen(t) < 1.0)
    }

    /// When it next changes what it does by itself after `now`: it begins to go, or is over.
    pub(super) fn next_change(&self, now: MonoTime) -> MonoTime {
        if self.is_going(now) {
            self.over_at()
        } else {
            self.until
        }
    }

    fn over_at(&self) -> MonoTime {
        after(self.until, FADE_OUT.mul_f64(self.risen(self.until)))
    }

    fn risen(&self, t: MonoTime) -> f64 {
        let (at, from) = self.rising;
        let gained = t.saturating_duration_since(at).as_secs_f64() / FADE_IN.as_secs_f64();
        (from + gained).min(1.0)
    }

    fn progress(&self, t: MonoTime) -> f64 {
        let gone = t.saturating_duration_since(self.until).as_secs_f64() / FADE_OUT.as_secs_f64();
        (self.risen(t.min(self.until)) - gone).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }

    const TIME: Duration = Duration::from_millis(1000);

    #[test]
    fn it_comes_stays_and_goes() {
        let span = Span::begin(ms(5000), TIME);
        assert_eq!(span.opacity(ms(5000)), 0.0);
        assert!(span.moves(ms(5000)));
        assert_eq!(span.opacity(ms(5060)), 0.5);
        assert_eq!(span.opacity(ms(5120)), 1.0);
        assert!(!span.moves(ms(5120)), "whole: no frame is needed");
        assert_eq!(span.next_change(ms(5120)), ms(6000));
        assert_eq!(span.opacity(ms(6000)), 1.0);
        assert!(span.moves(ms(6000)));
        assert_eq!(span.opacity(ms(6100)), 0.5);
        assert_eq!(span.next_change(ms(6000)), ms(6200));
        assert!(!span.is_over(ms(6199)));
        assert!(span.is_over(ms(6200)) && !span.moves(ms(6200)));
        assert_eq!(span.opacity(ms(7000)), 0.0);
    }

    #[test]
    fn shown_again_it_stays_as_it_is_and_longer() {
        let mut span = Span::begin(ms(0), TIME);
        span.again(ms(900), TIME);
        for t in [900, 1000, 1899] {
            assert_eq!(span.opacity(ms(t)), 1.0, "{t}");
            assert!(!span.moves(ms(t)), "{t}");
        }
        assert_eq!(span.next_change(ms(900)), ms(1900));
        // While it goes, it comes back from where it is.
        let half = span.opacity(ms(2000));
        assert_eq!(half, 0.5);
        span.again(ms(2000), TIME);
        assert_eq!(span.opacity(ms(2000)), half, "no jump");
        assert_eq!(span.opacity(ms(2060)), 1.0);
        assert_eq!(span.next_change(ms(2000)), ms(3000));
        // A shorter time counts too.
        span.again(ms(2100), Duration::from_millis(10));
        assert_eq!(span.next_change(ms(2100)), ms(2110));
    }

    #[test]
    fn told_to_go_it_goes_at_once_from_where_it_is() {
        let mut span = Span::begin(ms(0), TIME);
        span.end(ms(60));
        assert_eq!(span.opacity(ms(60)), 0.5);
        assert!(span.moves(ms(60)));
        assert!(span.is_over(ms(160)), "half as opaque, half as long");
        span.end(ms(90));
        assert!(span.is_over(ms(160)), "told twice, it goes once");
        let mut never_seen = Span::begin(ms(0), TIME);
        never_seen.end(ms(0));
        assert!(never_seen.is_over(ms(0)));
    }

    #[test]
    fn shown_again_and_again_it_ends_with_its_run() {
        let end = u64::try_from(MAX_RUN.as_millis()).unwrap();
        let mut span = Span::begin(ms(0), TIME);
        for t in (0..=end + 150).step_by(50) {
            span.again(ms(t), TIME);
        }
        assert_eq!(span.opacity(ms(end)), 1.0);
        assert!(span.opacity(ms(end + 150)) < 0.5, "it goes on going");
        assert!(span.is_over(ms(end + 200)));
        let long = Span::begin(ms(0), MAX_RUN * 2);
        assert_eq!(long.next_change(ms(0)), ms(end));
    }
}
