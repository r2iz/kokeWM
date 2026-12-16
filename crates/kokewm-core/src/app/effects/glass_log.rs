// SPDX-License-Identifier: GPL-3.0-or-later
//! Each window's glass on each output as kokewm's log tells it (S11's s11-glass; m6-s11 2.1;
//! J-4358, J-4435): what it blurs, its client area, how much of that its content surely
//! covers, and how much glass lies under the client, logged as the glass starts on the output
//! and again only when what it is changes (whether its content covers its client whole,
//! whether glass lies under the client), so that a frame does not log a line and the report can
//! tell an opaque window's glass is the frame alone.
//!
//! A glass past the output's blur area (judgment-log 131, 134) is logged the first time one of
//! its window's goes past it on the output as it draws the blur its output kept of it, and the
//! first time as it draws its tint alone, each with what it reads, the area left and the
//! output's whole area; the later ones are not (a glass at the edge of the area may go past it
//! and back every frame), and `kokectl effects status` counts those that draw their tint alone.
//! The lines follow the same rule: once while the window and the output stay, the glass's own
//! line again when what it is changes.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use crate::elements::ui::aero::{GlassArea, PastArea};
use crate::input::OutputId;
use crate::wm::WindowId;

/// What a window's glass is, as far as the log tells it again.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Kind {
    covered_whole: bool,
    under_client: bool,
}

impl Kind {
    fn of(area: &GlassArea) -> Self {
        Self {
            covered_whole: area.client > 0 && area.covered == area.client,
            under_client: area.under > 0,
        }
    }
}

/// The glasses logged, by output and window.
#[derive(Debug, Default)]
pub(crate) struct GlassLog {
    told: BTreeMap<(OutputId, WindowId), Kind>,
    /// The windows whose glass past the blur area was logged, by output, as it drew the blur
    /// it kept (`true`) or its tint alone.
    told_past: BTreeSet<(OutputId, WindowId, bool)>,
}

impl GlassLog {
    /// `output`'s frame made and admitted the glasses of `areas` (as its pieces are cut,
    /// whether the frame then draws them or not: J-5056): each window's logged if it is new
    /// on the output or what it is changed. The line's words stay as S11 reads them.
    pub(crate) fn frame(&mut self, output: OutputId, areas: &[(WindowId, GlassArea)]) {
        for (window, area) in areas {
            let kind = Kind::of(area);
            if self.told.insert((output, *window), kind) == Some(kind) {
                continue;
            }
            tracing::info!(
                window = %window,
                output = output.0,
                glass = area.glass,
                client = area.client,
                covered = area.covered,
                under = area.under,
                "a window's glass blurs on an output"
            );
        }
    }

    /// `output`'s frame, whose blur area is `cap` px, had the glasses of `past` past the area
    /// (each draws the blur its output kept of it, or its tint alone): each window's first of
    /// each on the output is logged.
    pub(crate) fn past_area(&mut self, output: OutputId, past: &[PastArea], cap: u64) {
        for glass in past {
            if !self.told_past.insert((output, glass.window, glass.kept)) {
                continue;
            }
            if glass.kept {
                tracing::info!(
                    window = %glass.window,
                    output = output.0,
                    read = glass.read,
                    left = glass.left,
                    cap,
                    "a window's glass draws the blur it kept, refreshed in turn: past the \
                     output's blur area"
                );
            } else {
                tracing::info!(
                    window = %glass.window,
                    output = output.0,
                    read = glass.read,
                    left = glass.left,
                    cap,
                    "a window's glass draws its tint alone: past the output's blur area"
                );
            }
        }
    }

    /// The windows there are now: the others' are forgotten (one that comes back is logged
    /// again).
    pub(crate) fn follow_windows(&mut self, windows: &[WindowId]) {
        self.told.retain(|(_, w), _| windows.contains(w));
        self.told_past.retain(|(_, w, _)| windows.contains(w));
    }

    /// `output` went.
    pub(crate) fn output_gone(&mut self, output: OutputId) {
        self.told.retain(|(o, _), _| *o != output);
        self.told_past.retain(|(o, _, _)| *o != output);
    }
}
