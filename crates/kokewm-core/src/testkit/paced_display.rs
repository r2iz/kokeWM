// SPDX-License-Identifier: GPL-3.0-or-later
//! A display's vblanks on the monotonic clock, for tests that flip as a display would
//! (m3-plan Z14's headless baseline): one every refresh from the first, each with the next
//! sequence number. A vblank that passes while no frame is ready to flip is counted all the
//! same, so that a flip that missed it comes with a sequence number two or more after the
//! flip before, as the kernel's would.

use std::time::Duration;

use koke_time::MonoTime;

/// One vblank: its sequence number and its time.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Vblank {
    pub(crate) seq: u32,
    pub(crate) time: MonoTime,
}

/// The vblanks of a display of a fixed refresh.
#[derive(Clone, Debug)]
pub(crate) struct PacedDisplay {
    first: MonoTime,
    refresh: Duration,
    first_seq: u32,
    /// The index (from the first) of the next vblank not taken yet.
    next: u32,
}

impl PacedDisplay {
    /// A display whose first vblank is at `first` with sequence number `first_seq`, the
    /// others `refresh` apart.
    pub(crate) fn new(first: MonoTime, refresh: Duration, first_seq: u32) -> Self {
        Self {
            first,
            refresh,
            first_seq,
            next: 0,
        }
    }

    /// When the next vblank not taken yet comes.
    pub(crate) fn next_at(&self) -> MonoTime {
        self.at(self.next)
    }

    /// The latest vblank at or before `now` not taken yet, if one came: the ones before it
    /// passed without a flip.
    pub(crate) fn take(&mut self, now: MonoTime) -> Option<Vblank> {
        let since = now.checked_duration_since(self.first)?;
        let latest = u32::try_from(since.as_nanos() / self.refresh.as_nanos())
            .expect("a vblank index within u32");
        if latest < self.next {
            return None;
        }
        self.next = latest + 1;
        Some(Vblank {
            seq: self.first_seq.wrapping_add(latest),
            time: self.at(latest),
        })
    }

    /// The time of vblank `index` (from the first).
    fn at(&self, index: u32) -> MonoTime {
        self.first
            .checked_add(self.refresh * index)
            .expect("a vblank within the clock's range")
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_time::MonoTime;

    use super::{PacedDisplay, Vblank};

    fn at(us: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_micros(us))
    }

    /// 144 Hz from 1 s: no vblank before the first; each one taken once, at or after its
    /// time; the ones between two takes pass, their sequence numbers counted.
    #[test]
    fn vblanks_come_every_refresh_and_pass_when_not_taken() {
        let refresh = Duration::from_micros(6944);
        let mut d = PacedDisplay::new(at(1_000_000), refresh, 500);
        assert_eq!(d.take(at(999_999)), None);
        assert_eq!(d.next_at(), at(1_000_000));
        assert_eq!(
            d.take(at(1_000_000)),
            Some(Vblank {
                seq: 500,
                time: at(1_000_000)
            })
        );
        assert_eq!(d.take(at(1_000_100)), None);
        assert_eq!(d.next_at(), at(1_006_944));
        // Two and a half refreshes later: vblank 501 passed, 502 is taken.
        assert_eq!(
            d.take(at(1_017_360)),
            Some(Vblank {
                seq: 502,
                time: at(1_013_888)
            })
        );
        assert_eq!(d.take(at(1_017_360)), None);
        assert_eq!(d.next_at(), at(1_020_832));
    }
}
