// SPDX-License-Identifier: GPL-3.0-or-later
//! When the next frame of an output is expected to be seen (ADR-006 decisions 2 and 3).

use std::time::Duration;

use koke_time::MonoTime;

/// How an output's frames can be seen: at a fixed refresh, or at a variable one (VRR
/// applied) no closer than its shortest interval.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pace {
    Fixed(Duration),
    Variable(Duration),
}

/// The target presentation times of one output's renders, never earlier than the target
/// given before: at a fixed refresh, on the grid of the last frame seen and the refresh, the
/// first time of it after `now` (one refresh after `now` while no frame was seen); at a
/// variable refresh, the shortest interval after the later of `now` and the last frame seen
/// ([`when_ready`] without an estimate).
#[derive(Debug, Default)]
pub(crate) struct Targets {
    /// When the last frame was seen, unless forgotten.
    shown: Option<MonoTime>,
    /// The target given last.
    last: Option<MonoTime>,
}

impl Targets {
    /// A frame was seen at `at`.
    pub(crate) fn shown(&mut self, at: MonoTime) {
        self.shown = Some(at);
    }

    /// When the last frame was seen, unless forgotten.
    pub(crate) fn last_shown(&self) -> Option<MonoTime> {
        self.shown
    }

    /// The phase of the grid can no longer be trusted (another desktop may have driven the
    /// CRTC): the next targets count from `now` until a frame is seen again.
    pub(crate) fn forget_phase(&mut self) {
        self.shown = None;
    }

    /// The target of a frame rendered at `now` on an output paced at `pace` (its interval
    /// not zero), remembered; `now` itself only where no later time can be told (the end of
    /// time).
    pub(crate) fn next(&mut self, now: MonoTime, pace: Pace) -> MonoTime {
        let target = self.peek(now, pace);
        self.last = Some(target);
        target
    }

    /// The target [`Targets::next`] would give at `now`, not remembered.
    pub(crate) fn peek(&self, now: MonoTime, pace: Pace) -> MonoTime {
        let target = match pace {
            Pace::Fixed(refresh) => next_on_grid(self.shown, refresh, now),
            Pace::Variable(shortest) => when_ready(now, self.shown, shortest, None),
        };
        target
            .unwrap_or(now)
            .max(self.last.unwrap_or(MonoTime::ORIGIN))
    }
}

/// Under VRR, when a frame started at `now` that takes `estimate` can be seen: once it is
/// ready (`now + estimate`; without an estimate, the shortest interval after the later of
/// `now` and the last frame seen), but no sooner than the shortest interval after the last
/// frame seen, and after `now` (ADR-006's M5a addendum, 8). None past the end of time.
pub(crate) fn when_ready(
    now: MonoTime,
    shown: Option<MonoTime>,
    shortest: Duration,
    estimate: Option<Duration>,
) -> Option<MonoTime> {
    let next = shown.and_then(|shown| shown.checked_add(shortest));
    let ready = match estimate {
        Some(estimate) => now.checked_add(estimate),
        None => now.max(shown.unwrap_or(now)).checked_add(shortest),
    };
    ready
        .max(next)
        .filter(|&t| t > now)
        .or_else(|| now.checked_add(shortest))
}

/// The first time `shown + k·refresh` (k ≥ 1) after `now`; `now + refresh` without `shown`.
/// None past the end of time.
fn next_on_grid(shown: Option<MonoTime>, refresh: Duration, now: MonoTime) -> Option<MonoTime> {
    let Some(shown) = shown else {
        return now.checked_add(refresh);
    };
    let elapsed = now.checked_duration_since(shown).unwrap_or(Duration::ZERO);
    let refreshes = elapsed.as_nanos() / refresh.as_nanos().max(1) + 1;
    let offset = refresh.as_nanos().checked_mul(refreshes)?;
    let secs = u64::try_from(offset / 1_000_000_000).ok()?;
    let nanos = u32::try_from(offset % 1_000_000_000).ok()?;
    shown.checked_add(Duration::new(secs, nanos))
}
