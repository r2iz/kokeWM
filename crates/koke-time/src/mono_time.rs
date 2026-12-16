// SPDX-License-Identifier: GPL-3.0-or-later
use std::time::Duration;

/// An absolute point on the monotonic clock (`CLOCK_MONOTONIC`).
///
/// Intervals are plain [`Duration`]s; only points in time use this type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MonoTime(Duration);

impl MonoTime {
    /// The clock's origin (offset zero).
    pub const ORIGIN: MonoTime = MonoTime(Duration::ZERO);

    /// The point `offset` after the clock's origin.
    pub const fn from_since_origin(offset: Duration) -> Self {
        MonoTime(offset)
    }

    /// The offset of this point from the clock's origin.
    pub const fn since_origin(self) -> Duration {
        self.0
    }

    /// `self + d`, or `None` on overflow.
    pub fn checked_add(self, d: Duration) -> Option<MonoTime> {
        self.0.checked_add(d).map(MonoTime)
    }

    /// `self - earlier`, or `None` if `earlier` is later than `self`.
    pub fn checked_duration_since(self, earlier: MonoTime) -> Option<Duration> {
        self.0.checked_sub(earlier.0)
    }

    /// `self - earlier`, clamped to zero if `earlier` is later than `self`.
    pub fn saturating_duration_since(self, earlier: MonoTime) -> Duration {
        self.0.saturating_sub(earlier.0)
    }
}
