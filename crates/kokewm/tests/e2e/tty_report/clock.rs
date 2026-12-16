// SPDX-License-Identifier: GPL-3.0-or-later
//! A run's two clocks (m3-plan 7.1): kokewm's log is in CLOCK_REALTIME, its stats in
//! CLOCK_MONOTONIC. `tty-run.sh` reads both together at the run's start (start.txt's clock
//! line) and at its end (end.txt's); the log's times are placed among the stats' only when
//! the two readings agree, that is when CLOCK_REALTIME did not step during the run.

use std::fmt;

use super::kokewm_log::LogEvent;

/// How far the two readings may disagree: CLOCK_REALTIME and CLOCK_MONOTONIC run at the
/// same rate and differ only by a step (Codex's C4-08).
const MAX_STEP_NS: i128 = 20_000_000;

/// The two clocks at one moment, from a clock line.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Reading {
    realtime_ns: i128,
    monotonic_ns: i128,
}

impl Reading {
    /// The reading of the line `clock: realtime_ns=<ns> monotonic_ns=<ns>`.
    fn parse(line: &str) -> Option<Self> {
        let mut realtime_ns = None;
        let mut monotonic_ns = None;
        for field in line.trim().strip_prefix("clock: ")?.split(' ') {
            match field.split_once('=')? {
                ("realtime_ns", v) => realtime_ns = v.parse().ok(),
                ("monotonic_ns", v) => monotonic_ns = v.parse().ok(),
                _ => {}
            }
        }
        Some(Self {
            realtime_ns: realtime_ns?,
            monotonic_ns: monotonic_ns?,
        })
    }

    /// CLOCK_REALTIME ahead of CLOCK_MONOTONIC.
    fn offset_ns(self) -> i128 {
        self.realtime_ns - self.monotonic_ns
    }
}

/// Why a run's log times cannot be placed among its stats' times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ClockUnknown {
    /// start.txt has no clock line.
    NoStart,
    /// end.txt has no clock line (or the run wrote no end.txt).
    NoEnd,
    /// The readings at the start and the end disagree by this much: CLOCK_REALTIME stepped.
    Stepped { ns: i128 },
}

impl fmt::Display for ClockUnknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoStart => f.write_str("no clock line in start.txt"),
            Self::NoEnd => f.write_str("no clock line in end.txt"),
            Self::Stepped { ns } => write!(
                f,
                "the clock lines of start.txt and end.txt disagree by {:.1} ms, more than {} ms: \
                 CLOCK_REALTIME stepped during the run",
                *ns as f64 / 1e6,
                MAX_STEP_NS / 1_000_000
            ),
        }
    }
}

/// A run's mapping of kokewm's log times onto CLOCK_MONOTONIC.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct RunClock {
    start: Reading,
}

impl RunClock {
    /// The run's clock from the clock lines of start.txt (`start`) and end.txt (`end`); not
    /// known without either, or when they disagree by more than 20 ms.
    pub(crate) fn of(start: Option<&str>, end: Option<&str>) -> Result<Self, ClockUnknown> {
        let start = start
            .and_then(Reading::parse)
            .ok_or(ClockUnknown::NoStart)?;
        let end = end.and_then(Reading::parse).ok_or(ClockUnknown::NoEnd)?;
        let ns = (end.offset_ns() - start.offset_ns()).abs();
        if ns > MAX_STEP_NS {
            return Err(ClockUnknown::Stepped { ns });
        }
        Ok(Self { start })
    }

    /// The CLOCK_MONOTONIC time, in nanoseconds, of `event`'s log time.
    pub(crate) fn monotonic_ns(self, event: &LogEvent<'_>) -> Option<i128> {
        Some(self.monotonic_ns_of_micros(event.micros()?))
    }

    /// The CLOCK_MONOTONIC time, in nanoseconds, of a CLOCK_REALTIME time in microseconds
    /// since 1970, such as a line of a run's helper (`date -u +%Y-%m-%dT%H:%M:%S.%6NZ`).
    pub(crate) fn monotonic_ns_of_micros(self, micros: i64) -> i128 {
        i128::from(micros) * 1000 - self.start.offset_ns()
    }
}

#[cfg(test)]
mod tests {
    use super::{ClockUnknown, RunClock};
    use crate::tty_report::kokewm_log;

    const START: &str = "clock: realtime_ns=1791508500000000000 monotonic_ns=1000000000000";

    /// The end's clock line `seconds` after the start, CLOCK_REALTIME `step_ns` further.
    fn end(seconds: i128, step_ns: i128) -> String {
        format!(
            "clock: realtime_ns={} monotonic_ns={}",
            1_791_508_500_000_000_000 + seconds * 1_000_000_000 + step_ns,
            1_000_000_000_000 + seconds * 1_000_000_000
        )
    }

    /// m3-plan 7.1 (Codex's C4-08): a log time is placed in CLOCK_MONOTONIC through the
    /// start's clock line when the end's agrees with it within 20 ms either way; a step of
    /// CLOCK_REALTIME beyond that, or a missing line, leaves the times unknown.
    #[test]
    fn the_log_times_are_placed_only_when_the_start_and_the_end_agree() {
        let events = kokewm_log::events(
            "2026-10-09T01:15:10.000000Z  WARN kokewm_core::app::recovery: gpu lost\n",
        );
        for step_ns in [0, 20_000_000, -20_000_000] {
            let clock = RunClock::of(Some(START), Some(&end(300, step_ns)))
                .unwrap_or_else(|e| panic!("{step_ns}: {e}"));
            assert_eq!(clock.monotonic_ns(&events[0]), Some(1_010_000_000_000));
        }
        assert_eq!(
            RunClock::of(Some(START), Some(&end(300, 35_000_000))),
            Err(ClockUnknown::Stepped { ns: 35_000_000 })
        );
        let back = RunClock::of(Some(START), Some(&end(300, -2_000_000_000))).unwrap_err();
        assert_eq!(
            back.to_string(),
            "the clock lines of start.txt and end.txt disagree by 2000.0 ms, more than 20 ms: \
             CLOCK_REALTIME stepped during the run"
        );
        assert_eq!(
            RunClock::of(None, Some(&end(300, 0))),
            Err(ClockUnknown::NoStart)
        );
        assert_eq!(RunClock::of(Some(START), None), Err(ClockUnknown::NoEnd));
        assert_eq!(
            RunClock::of(Some(START), Some("clock: realtime_ns=x")),
            Err(ClockUnknown::NoEnd)
        );
    }
}
