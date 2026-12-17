// SPDX-License-Identifier: GPL-3.0-or-later
//! How often each surface's content changes (m5a-plan 3 の 6 (b), m5a-tables 1.3 row 6): the
//! buffers it committed in the last second. A surface whose buffers come at a video's rate
//! ([`VIDEO_RATE`] a second or more) is what the overlay planes are offered.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::Duration;

use koke_time::{Clock as _, MonoTime};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{BufferAssignment, SurfaceAttributes, with_states};

use super::State;

/// The commits of new buffers a second at which a surface looks like video.
pub(crate) const VIDEO_RATE: usize = 20;

/// How far back the rate looks.
const WINDOW: Duration = Duration::from_secs(1);

/// Minimum number of recent inter-commit intervals needed to estimate producer cadence.
const MIN_CADENCE_INTERVALS: usize = 3;

/// Maximum number of recent inter-commit intervals used in the cadence median.
const MAX_CADENCE_INTERVALS: usize = 7;

/// If no buffer commit arrived within this duration, producer cadence is considered stale.
const CADENCE_STALE_AFTER: Duration = Duration::from_millis(250);

/// The times a surface committed a new buffer within the last [`WINDOW`] (older ones are
/// forgotten as new ones come), plus a monotonic buffer-commit generation counter.
#[derive(Debug, Default)]
pub(crate) struct ContentRate {
    commits: VecDeque<MonoTime>,
    generation: u64,
}

impl ContentRate {
    /// The surface committed a new buffer at `at`.
    pub(crate) fn committed(&mut self, at: MonoTime) {
        self.generation = self.generation.saturating_add(1);
        while self
            .commits
            .front()
            .is_some_and(|&t| at.saturating_duration_since(t) >= WINDOW)
        {
            self.commits.pop_front();
        }
        self.commits.push_back(at);
    }

    /// Monotonic count of applied commits carrying a new buffer on this surface.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Conservative interval of recent applied new-buffer commits up to `now`,
    /// measured before scheduling. Returns `None` without enough recent samples or once
    /// the producer has gone idle past [`CADENCE_STALE_AFTER`].
    pub(crate) fn producer_interval(&self, now: MonoTime) -> Option<Duration> {
        let last = *self.commits.back()?;
        if last > now || now.saturating_duration_since(last) > CADENCE_STALE_AFTER {
            return None;
        }
        let len = self.commits.len();
        if len <= MIN_CADENCE_INTERVALS {
            return None;
        }
        let pairs = (len - 1).min(MAX_CADENCE_INTERVALS);
        let start = len - 1 - pairs;
        let mut intervals = [Duration::ZERO; MAX_CADENCE_INTERVALS];
        let mut count = 0;
        for idx in start..len - 1 {
            let prev = self.commits[idx];
            let next = self.commits[idx + 1];
            if now.saturating_duration_since(prev) > CADENCE_STALE_AFTER {
                continue;
            }
            let interval = next.saturating_duration_since(prev);
            if interval.is_zero() {
                return None;
            }
            intervals[count] = interval;
            count += 1;
        }
        if count < MIN_CADENCE_INTERVALS {
            return None;
        }
        let slice = &mut intervals[..count];
        slice.sort_unstable();
        // Require a strict majority even after discounting one short interval.
        // An alternating pair around the ceiling otherwise flips the vote every frame.
        Some(slice[count.div_ceil(2)])
    }

    /// How many new buffers the surface committed in the second up to `now` (later than a
    /// second before it).
    pub(crate) fn per_second(&self, now: MonoTime) -> usize {
        self.commits
            .iter()
            .filter(|&&t| t <= now && now.saturating_duration_since(t) < WINDOW)
            .count()
    }

    /// Whether the surface's buffers came at a video's rate in the second up to `now`.
    pub(crate) fn looks_like_video(&self, now: MonoTime) -> bool {
        self.per_second(now) >= VIDEO_RATE
    }
}

/// Whether `surface`'s buffers came at a video's rate in the second up to `now`.
pub(crate) fn looks_like_video(surface: &WlSurface, now: MonoTime) -> bool {
    with_states(surface, |states| {
        states
            .data_map
            .get::<RefCell<ContentRate>>()
            .is_some_and(|rate| rate.borrow().looks_like_video(now))
    })
}

/// Monotonic count of applied commits carrying a new buffer on `surface`.
pub(crate) fn buffer_generation(surface: &WlSurface) -> u64 {
    with_states(surface, |states| {
        states
            .data_map
            .get::<RefCell<ContentRate>>()
            .map_or(0, |rate| rate.borrow().generation())
    })
}

/// Recent conservative inter-commit interval of new buffers on `surface` up to `now`,
/// measured before scheduling.
pub(crate) fn producer_interval(surface: &WlSurface, now: MonoTime) -> Option<Duration> {
    with_states(surface, |states| {
        states
            .data_map
            .get::<RefCell<ContentRate>>()
            .and_then(|rate| rate.borrow().producer_interval(now))
    })
}

impl State {
    /// `surface` committed: a new buffer counts towards its rate. Called before Smithay
    /// takes the buffer from the committed state.
    pub(super) fn rate_committed(&mut self, surface: &WlSurface) {
        let now = self.clock.now();
        with_states(surface, |states| {
            let new_buffer = matches!(
                states
                    .cached_state
                    .get::<SurfaceAttributes>()
                    .current()
                    .buffer,
                Some(BufferAssignment::NewBuffer(_))
            );
            if new_buffer {
                states
                    .data_map
                    .insert_if_missing(|| RefCell::new(ContentRate::default()));
                if let Some(rate) = states.data_map.get::<RefCell<ContentRate>>() {
                    rate.borrow_mut().committed(now);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests;
