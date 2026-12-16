// SPDX-License-Identifier: GPL-3.0-or-later
//! The overview modes' CPU watch (m7-plan 4.11; J-5554): E2's model (`fx::cpu_watch`) with
//! the overview's share (150 µs a frame) and its unit's line (18.75 µs a `for_each` item:
//! J-6371). A frame's units are the run of no item and each item evaluated
//! ([`super::scene::Measured`]), over the frame program and the driven values' targets.
//!
//! A stop is the app's to carry out (O3): it ends the open mode for the budget reason
//! (ADR-027 decision 9) and warns once; the mode does not open again for the session
//! ([`OverviewWatch::may_open`]) until the configuration is read again,
//! `kokectl effects reset` ([`OverviewWatch::reset`]) or a new revision of its ID.

use koke_time::MonoTime;

use super::check::DeclaredMode;
use super::scene::Measured;
use crate::fx::cpu_watch::{CpuWatch, Declaration, FrameCost, Stop, WatchKind, WindowStatus};

/// The CPU watch of the declared modes.
#[derive(Debug, Default)]
pub(crate) struct OverviewWatch {
    watch: CpuWatch,
}

/// The watch's name of `mode`.
fn declaration(mode: &DeclaredMode) -> Declaration {
    Declaration {
        kind: WatchKind::Overview,
        id: mode.id,
        revision: mode.revision,
    }
}

impl OverviewWatch {
    /// `mode`'s frame at `at` took `measured`: its stop, once, if this stops it.
    pub(crate) fn frame(
        &mut self,
        at: MonoTime,
        mode: &DeclaredMode,
        measured: &Measured,
    ) -> Option<Stop> {
        if measured.evaluations == 0 {
            return None;
        }
        let cost = FrameCost {
            declaration: declaration(mode),
            sum: measured.sum,
            longest: measured.longest,
            evaluations: measured.evaluations,
        };
        self.watch.frame(at, [cost]).into_iter().next()
    }

    /// Whether `mode` (its revision) may open: the watch has not stopped it.
    pub(crate) fn may_open(&self, mode: &DeclaredMode) -> bool {
        !self.watch.stopped(declaration(mode))
    }

    /// The configuration was read again, or `kokectl effects reset`: every mode may open.
    pub(crate) fn reset(&mut self) {
        self.watch.reset();
    }

    /// The modes stopped now, as `kokectl effects status` shows them.
    pub(crate) fn stops(&self) -> Vec<Stop> {
        self.watch.stops()
    }

    /// Its windows that hold frames now.
    pub(crate) fn windows(&self) -> Vec<WindowStatus> {
        self.watch.windows()
    }

    /// The ids it stopped or holds frames of (their revisions are kept).
    pub(crate) fn watched(&self) -> Vec<u32> {
        let stops = self.watch.stops().into_iter().map(|s| s.declaration.id);
        let windows = self.watch.windows().into_iter().map(|w| w.declaration.id);
        stops.chain(windows).collect()
    }
}
