// SPDX-License-Identifier: GPL-3.0-or-later
//! Wall-clock timestamps as kokewm.log stamps its lines (UTC, `2024-09-30T11:54:56.789012Z`),
//! so that the e2e's own logs line up with kokewm's.

use std::fmt;
use std::time::{Duration, SystemTime};

const MICROS_PER_DAY: u64 = 86_400_000_000;

/// A wall-clock time, to the microsecond.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Timestamp {
    since_epoch: Duration,
}

impl Timestamp {
    /// The time now.
    #[expect(
        clippy::disallowed_methods,
        reason = "the e2e's logs line up with kokewm.log, whose timestamps are wall-clock"
    )]
    pub(crate) fn now() -> Self {
        Self::from_unix(
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default(),
        )
    }

    /// The time `since_epoch` after the Unix epoch.
    pub(crate) fn from_unix(since_epoch: Duration) -> Self {
        Self { since_epoch }
    }

    /// The time from `earlier` to this one (zero if `earlier` is later).
    pub(crate) fn since(self, earlier: Self) -> Duration {
        self.since_epoch.saturating_sub(earlier.since_epoch)
    }

    /// The time of day alone: `11:54:56.789012Z`.
    pub(crate) fn time_of_day(self) -> String {
        let micros = self.micros() % MICROS_PER_DAY;
        format!(
            "{:02}:{:02}:{:02}.{:06}Z",
            micros / 3_600_000_000,
            micros / 60_000_000 % 60,
            micros / 1_000_000 % 60,
            micros % 1_000_000
        )
    }

    fn micros(self) -> u64 {
        u64::try_from(self.since_epoch.as_micros()).expect("a time before the year 586912")
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = civil_date(self.micros() / MICROS_PER_DAY);
        write!(f, "{year:04}-{month:02}-{day:02}T{}", self.time_of_day())
    }
}

/// The proleptic Gregorian date `days` after 1970-01-01, by H. Hinnant's
/// `civil_from_days` (<https://howardhinnant.github.io/date_algorithms.html>): days are
/// counted in 400-year eras from 0000-03-01, so that the leap day ends each year.
fn civil_date(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let day_of_era = z % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn at(micros: u64) -> Timestamp {
        Timestamp::from_unix(Duration::from_micros(micros))
    }

    #[test]
    fn a_stamp_reads_as_kokewm_log_stamps_its_lines() {
        assert_eq!(
            at(1_727_697_296_789_012).to_string(),
            "2024-09-30T11:54:56.789012Z"
        );
        assert_eq!(at(0).to_string(), "1970-01-01T00:00:00.000000Z");
        assert_eq!(
            at(1_709_251_199_999_999).to_string(),
            "2024-02-29T23:59:59.999999Z"
        );
        assert_eq!(
            at(951_782_400_000_000).to_string(),
            "2000-02-29T00:00:00.000000Z"
        );
        assert_eq!(
            at(4_102_444_800_000_000).to_string(),
            "2100-01-01T00:00:00.000000Z"
        );
    }

    #[test]
    fn the_time_of_day_and_the_time_between_two_stamps() {
        let first = at(1_727_697_296_789_012);
        assert_eq!(first.time_of_day(), "11:54:56.789012Z");
        let later = at(1_727_697_298_023_012);
        assert_eq!(later.since(first), Duration::from_millis(1234));
        assert_eq!(first.since(later), Duration::ZERO);
    }
}
