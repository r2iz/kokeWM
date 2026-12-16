// SPDX-License-Identifier: GPL-3.0-or-later
//! The headless display (m3-plan R2): offscreen outputs whose frames show at the vblanks of
//! a timer grid (ADR-006 decision 3, "headless"). Pure.
//!
//! Each output's vblanks fall every refresh from the session's start, the `seq`th at
//! `origin + seq * refresh`. A frame queued at `t` waits for the first vblank after `t`, and
//! flips there once the GPU has finished it, as KMS waits for a frame's IN_FENCE; a frame the
//! GPU has not finished when the loop looks at its vblank misses it and waits for the first
//! vblank after the look. A flip is stamped with the vblank it waited for, not with the time
//! the loop looked, so that a frame without delay shows at its vblank exactly.

use std::time::Duration;

use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;

/// The shortest refresh the vblanks follow, so that a vblank timer is never due at once.
const MIN_REFRESH: Duration = Duration::from_millis(1);

/// A vblank of an offscreen output: the `seq`th of its grid, at `at`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Vblank {
    pub(crate) at: MonoTime,
    pub(crate) seq: u64,
}

/// The flip of a queued frame: the frame that completes at `point` shows from `vblank` on.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Flip {
    pub(crate) vblank: Vblank,
    pub(crate) point: GpuPoint,
}

/// The vblanks of one offscreen output and the one flip that waits for them.
#[derive(Debug)]
pub(crate) struct SyntheticVblanks {
    origin: MonoTime,
    refresh: Duration,
    /// The queued frame's point and the vblank it waits for.
    pending: Option<(GpuPoint, Vblank)>,
}

impl SyntheticVblanks {
    /// The vblanks every `refresh` (at least a millisecond) from `origin` on.
    pub(crate) fn new(origin: MonoTime, refresh: Duration) -> Self {
        Self {
            origin,
            refresh: refresh.max(MIN_REFRESH),
            pending: None,
        }
    }

    /// The time between two vblanks.
    pub(crate) fn refresh(&self) -> Duration {
        self.refresh
    }

    /// A frame that completes at `point` was queued at `now`: it waits for the first vblank
    /// after `now`. A flip still pending is replaced (the caller queues one at most).
    pub(crate) fn queued(&mut self, point: GpuPoint, now: MonoTime) {
        debug_assert!(
            self.pending.is_none(),
            "a frame was queued while a flip is pending"
        );
        self.pending = Some((point, self.first_after(now)));
    }

    /// Whether a queued frame waits for its flip.
    #[cfg(test)]
    pub(crate) fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// The pending flip is abandoned (its frame was cancelled with a lost device, CP-M3-1a's
    /// D3-03): it waits for no vblank. Returns its frame's point; `None` without one.
    pub(crate) fn abandon(&mut self) -> Option<GpuPoint> {
        self.pending.take().map(|(point, _)| point)
    }

    /// When the loop looks at the pending flip next: the vblank it waits for.
    pub(crate) fn due(&self) -> Option<MonoTime> {
        self.pending.map(|(_, vblank)| vblank.at)
    }

    /// The loop looks at `now`, the GPU having completed everything up to `completed`. Once
    /// the vblank the pending frame waits for has come, the frame flips there if the GPU has
    /// finished it, and otherwise waits for the first vblank after `now`.
    pub(crate) fn look(&mut self, now: MonoTime, completed: GpuPoint) -> Option<Flip> {
        let (point, vblank) = self.pending?;
        if now < vblank.at {
            return None;
        }
        if completed < point {
            self.pending = Some((point, self.first_after(now)));
            return None;
        }
        self.pending = None;
        Some(Flip { vblank, point })
    }

    /// The first vblank after `t`.
    fn first_after(&self, t: MonoTime) -> Vblank {
        let refresh = self.refresh.as_nanos();
        let seq = t
            .checked_duration_since(self.origin)
            .map_or(0, |since| since.as_nanos() / refresh + 1);
        let offset = u64::try_from(seq * refresh).map_or(Duration::MAX, Duration::from_nanos);
        Vblank {
            at: self.origin.checked_add(offset).unwrap_or(t),
            seq: u64::try_from(seq).unwrap_or(u64::MAX),
        }
    }
}

#[cfg(test)]
mod tests;
