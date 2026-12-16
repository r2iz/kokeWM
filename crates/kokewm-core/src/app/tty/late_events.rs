// SPDX-License-Identifier: GPL-3.0-or-later
//! Which flip events of a CRTC are the late events of the chains let go on it, and what a
//! flip event's time tells (CP-M2-2/3's open issue 1; judgment-log 143.5).
//!
//! A head let go while its flip is pending leaves that flip's event to come: its CRTC is
//! turned off by a blocking commit, which waits for the flip, and the event stays queued on
//! the device's file. The CRTC is owed one late event per such chain. The events of one DRM
//! file come in order, so a CRTC's late events come before the events of any chain that
//! drives it later. While a CRTC is owed one, an event is that late event if it has no time
//! that can be compared, no head drives the CRTC, or it is stamped before the chain driving
//! the CRTC now was adopted. One stamped later is the new chain's: no late event is left
//! before it, and the debt is cleared. A CRTC owed nothing takes every event, whatever its
//! time: a driver may send the first event after a modeset that lit planes without a
//! framebuffer with no time at all (amdgpu), or stamped before the adoption.
//!
//! Only an event taken clears a debt (not an activation, which keeps the device's file and
//! its queued events, nor the end of a configuration). An event the kernel never sends
//! (a flip that timed out) leaves its debt: the next event without a time is then taken for
//! it.

use std::collections::BTreeMap;
use std::time::SystemTime;

use koke_time::MonoTime;
use smithay::backend::drm::DrmEventTime;

/// When a flip event says its vblank was.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum VblankTime {
    /// Its monotonic timestamp (the kernel's since 4.15).
    Monotonic(MonoTime),
    /// A realtime timestamp, which the session's monotonic clock cannot be compared with.
    Realtime,
    /// None: the driver sent the event without writing its time (nor its sequence, both
    /// zero), as amdgpu does after a modeset that lit planes without a framebuffer; or the
    /// event came without its metadata.
    None,
}

impl VblankTime {
    /// The time of an event whose metadata tells `time`.
    pub(super) fn of(time: Option<DrmEventTime>) -> Self {
        match time {
            Some(DrmEventTime::Monotonic(t)) if !t.is_zero() => {
                Self::Monotonic(MonoTime::from_since_origin(t))
            }
            Some(DrmEventTime::Realtime(t)) if t != SystemTime::UNIX_EPOCH => Self::Realtime,
            Some(DrmEventTime::Monotonic(_) | DrmEventTime::Realtime(_)) | None => Self::None,
        }
    }

    /// Its monotonic timestamp, the only one the session's clock can compare.
    pub(super) fn monotonic(self) -> Option<MonoTime> {
        match self {
            Self::Monotonic(t) => Some(t),
            Self::Realtime | Self::None => None,
        }
    }
}

/// What a flip event of a CRTC is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum FlipEvent {
    /// The late event of a chain let go on the CRTC, which no chain takes; `owed` more are
    /// still owed.
    Late { owed: u32 },
    /// An event of the chain driving the CRTC now, if one does.
    Take,
}

/// The late flip events each CRTC is owed by the chains let go on it with a flip pending.
#[derive(Debug, Default)]
pub(super) struct LateEvents {
    owed: BTreeMap<u32, u32>,
}

impl LateEvents {
    /// The chain driving `crtc` is let go; with `flip_pending`, that flip's event is still
    /// to come.
    pub(super) fn let_go(&mut self, crtc: u32, flip_pending: bool) {
        if flip_pending {
            *self.owed.entry(crtc).or_default() += 1;
        }
    }

    /// A flip event of `crtc` stamped `stamp` (its monotonic time, if it has one), the chain
    /// driving the CRTC now adopted at `adopted` (`None`: no head drives it): a late event,
    /// which pays one of the CRTC's debt, or one to take, which clears it.
    pub(super) fn on_vblank(
        &mut self,
        crtc: u32,
        stamp: Option<MonoTime>,
        adopted: Option<MonoTime>,
    ) -> FlipEvent {
        let Some(owed) = self.owed.remove(&crtc) else {
            return FlipEvent::Take;
        };
        let late = match (stamp, adopted) {
            (Some(stamp), Some(adopted)) => stamp < adopted,
            (None, _) | (_, None) => true,
        };
        if !late {
            return FlipEvent::Take;
        }
        let owed = owed - 1;
        if owed > 0 {
            self.owed.insert(crtc, owed);
        }
        FlipEvent::Late { owed }
    }

    /// The late events `crtc` is owed.
    #[cfg(test)]
    fn owed(&self, crtc: u32) -> u32 {
        self.owed.get(&crtc).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const CRTC: u32 = 387;
    const OTHER: u32 = 80;

    fn at(ms: u64) -> MonoTime {
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }

    /// The CRTC's chain was adopted at 100 ms.
    const ADOPTED: Option<MonoTime> = Some(MonoTime::from_since_origin(Duration::from_millis(100)));

    #[test]
    fn a_zero_time_is_no_time_and_a_realtime_one_cannot_be_compared() {
        let mono = |d| VblankTime::of(Some(DrmEventTime::Monotonic(d)));
        let real = |d| VblankTime::of(Some(DrmEventTime::Realtime(SystemTime::UNIX_EPOCH + d)));
        assert_eq!(mono(Duration::ZERO), VblankTime::None);
        assert_eq!(
            mono(Duration::from_nanos(1)).monotonic(),
            Some(MonoTime::from_since_origin(Duration::from_nanos(1)))
        );
        assert_eq!(
            mono(Duration::from_secs(7)),
            VblankTime::Monotonic(at(7_000))
        );
        assert_eq!(real(Duration::ZERO), VblankTime::None);
        assert_eq!(
            real(Duration::from_secs(1_800_000_000)),
            VblankTime::Realtime
        );
        assert_eq!(VblankTime::of(None), VblankTime::None);
        assert_eq!(VblankTime::Realtime.monotonic(), None);
        assert_eq!(VblankTime::None.monotonic(), None);
    }

    #[test]
    fn a_crtc_owed_nothing_takes_every_event_whatever_its_time() {
        let mut late = LateEvents::default();
        late.let_go(CRTC, false);
        for stamp in [
            None,
            Some(at(0)),
            Some(at(50)),
            Some(at(100)),
            Some(at(150)),
        ] {
            assert_eq!(
                late.on_vblank(CRTC, stamp, ADOPTED),
                FlipEvent::Take,
                "{stamp:?}"
            );
        }
        assert_eq!(late.on_vblank(CRTC, None, None), FlipEvent::Take, "no head");
        assert_eq!(late.owed(CRTC), 0);
    }

    #[test]
    fn a_chain_let_go_with_a_flip_pending_owes_one_late_event() {
        for (stamp, adopted, what) in [
            (None, ADOPTED, "no time"),
            (Some(at(99)), ADOPTED, "stamped before the adoption"),
            (Some(at(150)), None, "no head drives the CRTC"),
            (None, None, "no time and no head"),
        ] {
            let mut late = LateEvents::default();
            late.let_go(CRTC, true);
            assert_eq!(late.owed(CRTC), 1);
            assert_eq!(
                late.on_vblank(CRTC, stamp, adopted),
                FlipEvent::Late { owed: 0 },
                "{what}"
            );
            assert_eq!(late.owed(CRTC), 0, "{what}: paid");
            assert_eq!(
                late.on_vblank(CRTC, None, ADOPTED),
                FlipEvent::Take,
                "{what}: the next"
            );
        }
    }

    #[test]
    fn an_event_stamped_at_or_after_the_adoption_is_the_new_chains_and_clears_the_debt() {
        for stamp in [at(100), at(101)] {
            let mut late = LateEvents::default();
            late.let_go(CRTC, true);
            late.let_go(CRTC, true);
            assert_eq!(late.on_vblank(CRTC, Some(stamp), ADOPTED), FlipEvent::Take);
            assert_eq!(late.owed(CRTC), 0, "nothing older is still queued");
            assert_eq!(late.on_vblank(CRTC, None, ADOPTED), FlipEvent::Take);
        }
    }

    #[test]
    fn two_chains_let_go_owe_two_and_the_third_event_is_taken() {
        let mut late = LateEvents::default();
        late.let_go(CRTC, true);
        late.let_go(CRTC, true);
        assert_eq!(late.owed(CRTC), 2);
        assert_eq!(
            late.on_vblank(CRTC, None, ADOPTED),
            FlipEvent::Late { owed: 1 }
        );
        assert_eq!(
            late.on_vblank(CRTC, None, ADOPTED),
            FlipEvent::Late { owed: 0 }
        );
        assert_eq!(late.on_vblank(CRTC, None, ADOPTED), FlipEvent::Take);
    }

    #[test]
    fn the_debt_is_the_crtcs_whoever_drives_it_and_no_other_crtc_pays_it() {
        let mut late = LateEvents::default();
        late.let_go(CRTC, true);
        assert_eq!(late.on_vblank(OTHER, None, ADOPTED), FlipEvent::Take);
        assert_eq!(late.owed(OTHER), 0);
        assert_eq!(late.owed(CRTC), 1, "another CRTC's event pays nothing");
        assert_eq!(
            late.on_vblank(CRTC, Some(at(10)), None),
            FlipEvent::Late { owed: 0 }
        );
        assert_eq!(late.on_vblank(CRTC, None, Some(at(500))), FlipEvent::Take);
    }
}
