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

/// The times a surface committed a new buffer within the last [`WINDOW`] (older ones are
/// forgotten as new ones come).
#[derive(Debug, Default)]
pub(crate) struct ContentRate {
    commits: VecDeque<MonoTime>,
}

impl ContentRate {
    /// The surface committed a new buffer at `at`.
    pub(crate) fn committed(&mut self, at: MonoTime) {
        while self
            .commits
            .front()
            .is_some_and(|&t| at.saturating_duration_since(t) >= WINDOW)
        {
            self.commits.pop_front();
        }
        self.commits.push_back(at);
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
