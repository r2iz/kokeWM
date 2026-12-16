// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU time of a submission's sections, from the timestamps the queue writes between
//! them ([`Submission::mark_time`](crate::Submission::mark_time)). Pure; tested without a
//! GPU. The device reads the timestamps once a submission has completed, never waiting
//! for them.

use std::time::Duration;

/// How the queue's timestamps count time: the bits that carry a value
/// (`timestampValidBits`) and the nanoseconds of one tick (`timestampPeriod`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct TimestampClock {
    mask: u64,
    period_ns: f64,
}

impl TimestampClock {
    /// The clock of a queue with `valid_bits` and a tick of `period_ns`; `None` if the queue
    /// writes no timestamps (`timestampValidBits` 0) or the period is not a positive number.
    pub(crate) fn of(valid_bits: u32, period_ns: f32) -> Option<Self> {
        if valid_bits == 0 || !(period_ns > 0.0 && period_ns.is_finite()) {
            return None;
        }
        let mask = u64::MAX >> 64u32.saturating_sub(valid_bits.min(64));
        Some(Self {
            mask,
            period_ns: f64::from(period_ns),
        })
    }

    /// The time from the stamp `from` to the stamp `to`, counting forward across a wrap of
    /// the valid bits.
    fn between(&self, from: u64, to: u64) -> Duration {
        let ticks = to.wrapping_sub(from) & self.mask;
        // f64 holds every tick count below 2^53 exactly: over a day of 1 ns ticks.
        Duration::from_nanos((ticks as f64 * self.period_ns).round() as u64)
    }
}

/// One section of a submission: the work recorded between two marks, named by the tag of
/// the mark that ends it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// The tag of the mark that ends the section.
    pub tag: u16,
    /// When the section began, since the submission's first timestamp.
    pub start: Duration,
    /// When it ended, since the submission's first timestamp.
    pub end: Duration,
}

impl Section {
    /// How long the section took.
    pub fn duration(&self) -> Duration {
        self.end.saturating_sub(self.start)
    }
}

/// What the timestamps of a submission say ([`GpuDevice::submission_times`](crate::GpuDevice::submission_times)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubmissionTimes {
    /// The submission has not completed yet.
    Pending,
    /// No times: the queue writes no timestamps (`timestampValidBits` 0), the submission
    /// marked no section or more than a submission holds, its timestamps could not be read,
    /// the device was lost, or the times are older than the device keeps.
    Unknown,
    /// The sections in the order they were marked; each begins where the one before ended.
    Measured(Vec<Section>),
}

/// The sections between consecutive `stamps` (the submission's first stamp, then one per
/// mark), each named by its mark's tag in `tags`; `stamps` has one more element than
/// `tags`.
pub(crate) fn sections(clock: &TimestampClock, stamps: &[u64], tags: &[u16]) -> Vec<Section> {
    let Some(&first) = stamps.first() else {
        return Vec::new();
    };
    let since_first = |stamp: u64| clock.between(first, stamp);
    stamps
        .windows(2)
        .zip(tags)
        .map(|(pair, &tag)| Section {
            tag,
            start: since_first(pair[0]),
            end: since_first(pair[1]),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Section, TimestampClock, sections};

    #[test]
    fn a_queue_without_valid_bits_writes_no_timestamps() {
        assert_eq!(TimestampClock::of(0, 52.083), None);
        assert_eq!(TimestampClock::of(36, 0.0), None);
        assert_eq!(TimestampClock::of(36, f32::NAN), None);
        assert!(TimestampClock::of(36, 52.083).is_some());
        assert!(TimestampClock::of(64, 1.0).is_some());
    }

    #[test]
    fn sections_are_the_steps_between_consecutive_stamps() {
        let clock = TimestampClock::of(64, 2.0).unwrap();
        let stamps = [1000, 1500, 1500, 4000];
        assert_eq!(
            sections(&clock, &stamps, &[7, 8, 9]),
            [
                Section {
                    tag: 7,
                    start: Duration::ZERO,
                    end: Duration::from_nanos(1000),
                },
                Section {
                    tag: 8,
                    start: Duration::from_nanos(1000),
                    end: Duration::from_nanos(1000),
                },
                Section {
                    tag: 9,
                    start: Duration::from_nanos(1000),
                    end: Duration::from_nanos(6000),
                },
            ]
        );
    }

    /// The A770's queue has 36 valid bits: a stamp past the top starts again at 0.
    #[test]
    fn stamps_that_wrap_past_the_valid_bits_count_forward() {
        let clock = TimestampClock::of(36, 1.0).unwrap();
        let top = (1u64 << 36) - 10;
        let s = sections(&clock, &[top, 5], &[1]);
        assert_eq!(s[0].end, Duration::from_nanos(15));
        // Bits above the valid ones are ignored.
        let s = sections(&clock, &[(1 << 40) | 100, 130], &[1]);
        assert_eq!(s[0].end, Duration::from_nanos(30));
    }

    #[test]
    fn a_fractional_period_rounds_to_the_nanosecond() {
        let clock = TimestampClock::of(64, 52.083_332).unwrap();
        let s = sections(&clock, &[0, 3, 96], &[1, 2]);
        assert_eq!(s[0].end, Duration::from_nanos(156));
        assert_eq!(s[1].start, s[0].end);
        assert_eq!(s[1].end, Duration::from_nanos(5000));
        assert_eq!(s[1].duration(), Duration::from_nanos(4844));
    }

    #[test]
    fn no_marks_is_no_sections() {
        let clock = TimestampClock::of(64, 1.0).unwrap();
        assert_eq!(sections(&clock, &[42], &[]), []);
    }
}
