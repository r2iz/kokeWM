// SPDX-License-Identifier: GPL-3.0-or-later
//! The compositor's own images that shm copies are encoded into, kept between copies: a
//! recorder's next copy draws only what changed since the image's last one, and its frames
//! make and free no image of the output's size.
//!
//! One image at most is kept for an output, so that clients cannot pile them up. A copy has
//! its image to itself until its pixels were read back: a second copy of the same output
//! frame would draw over it before that.

use std::sync::{Mutex, Weak};
use std::time::Duration;

use koke_geom::{Framebuffer, Size};
use koke_time::MonoTime;

use super::history::History;
use crate::input::OutputId;
use crate::output::capture::CaptureImageKey;

/// How long an image no copy uses is kept: a recorder asks for the next copy within a few
/// frames. The loop looks at it whenever it runs but is not woken for it: on a still desktop
/// the image stays until something happens.
const KEPT: Duration = Duration::from_secs(1);

/// An image no copy uses.
pub(super) struct Idle {
    pub(super) output: OutputId,
    /// The output's mode, which is the image's size.
    pub(super) size: Size<i32, Framebuffer>,
    pub(super) image: CaptureImageKey,
    /// The manager of the copy that used it, by its history: the image goes with it.
    pub(super) manager: Weak<Mutex<History>>,
    /// When that copy completed.
    pub(super) since: MonoTime,
}

/// The images no copy uses.
#[derive(Default)]
pub(super) struct IdleImages(Vec<Idle>);

impl IdleImages {
    /// The image a copy of `output`, of `size`, is encoded into: the one kept, or a new one.
    pub(super) fn take(
        &mut self,
        output: OutputId,
        size: Size<i32, Framebuffer>,
    ) -> CaptureImageKey {
        self.0
            .iter()
            .position(|idle| idle.output == output && idle.size == size)
            .map_or_else(CaptureImageKey::new, |at| self.0.swap_remove(at).image)
    }

    /// Keeps `idle` in place of the one kept for its output.
    pub(super) fn keep(&mut self, idle: Idle) {
        self.0.retain(|other| other.output != idle.output);
        self.0.push(idle);
    }

    /// Drops the images no client is about to use at `now`: its manager is gone, nothing
    /// used it for a while, or its output's mode, told by `mode`, is another now.
    pub(super) fn sweep(
        &mut self,
        now: MonoTime,
        mode: impl Fn(OutputId) -> Option<Size<i32, Framebuffer>>,
    ) {
        self.0.retain(|idle| {
            idle.manager.strong_count() > 0
                && now.saturating_duration_since(idle.since) < KEPT
                && mode(idle.output) == Some(idle.size)
        });
    }

    /// Drops every image (their device was lost).
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}
