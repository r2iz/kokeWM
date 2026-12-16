// SPDX-License-Identifier: GPL-3.0-or-later
//! The gates of a declared mode's draw paths (J-5383, J-5498, CX2-9; m7-plan 4.6 "試用中の印と
//! 予算"): each path a mode's scene uses has today's trial marker and budget, under today's
//! names (expo, cube, switcher: `kokectl` and the marker files do not change), and a mode
//! opens only when every one of its paths admits it.

use std::collections::BTreeSet;

use koke_time::MonoTime;

use crate::app::State;
use crate::app::effects::Effect;
use crate::app::overview::declared::facts::DrawPath;

/// Whether a declared mode may open, by its draw paths' gates.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Admission {
    /// Every path admitted it (each wrote its trial marker at its first use).
    Admitted,
    /// This path refused (its budget sent it back, or its trial is quarantined or the markers
    /// are off): the mode does not open, and no other path's marker was written.
    Refused(DrawPath),
}

/// The heavy effect whose trial marker and budget `path` goes through (m7-plan 4.6: GROUP_GRID
/// thumbnails the expo's, GROUP_ROW faces the cube's, window thumbnails the switcher's).
pub(crate) fn path_effect(path: DrawPath) -> Effect {
    match path {
        DrawPath::Expo => Effect::Expo,
        DrawPath::Cube => Effect::Cube,
        DrawPath::Switcher => Effect::Switcher,
    }
}

/// Whether the budget took back any of `paths` among `withdrawn` (the open mode then ends as
/// today's do: `End::EffectWithdrawn`).
pub(crate) fn paths_withdrawn(paths: &BTreeSet<DrawPath>, withdrawn: &[Effect]) -> bool {
    paths
        .iter()
        .any(|&path| withdrawn.contains(&path_effect(path)))
}

impl State {
    /// Whether every one of `paths` would admit a mode now (its budget and trial), no marker
    /// written: whom the switcher's default keys are for.
    pub(crate) fn overview_paths_may_run(&self, paths: &BTreeSet<DrawPath>) -> bool {
        paths
            .iter()
            .all(|&path| self.effects.may_run(path_effect(path)))
    }

    /// Whether a declared mode drawing with `paths` may open at `now`: every path's budget
    /// and trial must let it (a mixed mode needs all of them; one of none, the windows in
    /// place alone, always opens). The paths are first asked whether they would, so that a
    /// refusal writes no other path's marker; then each is admitted, writing its marker at its
    /// first use. A refusal is warned of once per path, and gives Alt+Tab back to the
    /// policy's cycle as today's switcher's does.
    pub(crate) fn admit_overview_paths(
        &mut self,
        paths: &BTreeSet<DrawPath>,
        now: MonoTime,
    ) -> Admission {
        let refused = paths
            .iter()
            .copied()
            .find(|&path| !self.effects.may_run(path_effect(path)));
        if let Some(path) = refused {
            // Warns (once) of why, writing nothing.
            self.admit_heavy(path_effect(path), now);
            return Admission::Refused(path);
        }
        for &path in paths {
            if !self.admit_heavy(path_effect(path), now) {
                return Admission::Refused(path);
            }
        }
        Admission::Admitted
    }
}
