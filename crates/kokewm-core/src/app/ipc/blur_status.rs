// SPDX-License-Identifier: GPL-3.0-or-later
//! `effects status`'s blur (m6-plan 4.3a "ぼかしの落とし", 4.12's content cache; U8, I3): each
//! output's blur watch (`app::effects::budget::blur::BlurGuard`), glass counts (koke-render's
//! `Backdrops::glass_stats`), glasses past its blur area (those that drew their tint alone
//! and those that drew the blur it kept: judgment-log 131, 134) and glasses that blurred mapped
//! with their windows (judgment-log 136) as the IPC tells them.

#[cfg(test)]
mod tests;

use std::time::Duration;

use koke_ipc::reply;
use koke_render::GlassStats;
use koke_time::MonoTime;

use crate::app::effects::{BlurState, FallbackReason, MappedCounts, PastAreaCounts};

/// One output's blur as the loop data hands it to `effects status`: what the watch says of
/// it (`BlurGuard::state` and `BlurGuard::cooling`), how often its glasses blurred and
/// reused (its `Backdrops::glass_stats`), how many went past its blur area and how many blurred
/// where fx draws their windows mapped.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlurStatus {
    /// What the watch lets its glasses do now.
    pub(crate) state: BlurState,
    /// The cooling of its next fallback.
    pub(crate) cooling: Duration,
    /// Its glasses' counts.
    pub(crate) glass: GlassStats,
    /// Its glasses past its blur area.
    pub(crate) past_area: PastAreaCounts,
    /// Its glasses that blurred mapped with their windows (judgment-log 136).
    pub(crate) mapped: MappedCounts,
}

/// `status`, of the output named `name`, as `effects status` tells it at `now`.
pub(super) fn output_blur(name: String, status: &BlurStatus, now: MonoTime) -> reply::OutputBlur {
    let ms = |d: Duration| u64::try_from(d.as_millis()).unwrap_or(u64::MAX);
    let (state, reason, cooling_left_ms) = match status.state {
        BlurState::Enabled => ("enabled", None, None),
        BlurState::Probe { .. } => ("probe", None, None),
        BlurState::Fallback { until, reason } => (
            "fallback",
            Some(match reason {
                FallbackReason::Overrun => "overrun",
                FallbackReason::Probe => "probe",
                FallbackReason::Allocation => "allocation",
            }),
            Some(ms(until.saturating_duration_since(now))),
        ),
    };
    reply::OutputBlur {
        output: name,
        state: state.into(),
        reason: reason.map(Into::into),
        cooling_left_ms,
        next_cooling_ms: ms(status.cooling),
        blurs: status.glass.runs,
        reuses: status.glass.reuses,
        batches: status.glass.batches,
        past_area: status.past_area.latest,
        past_area_total: status.past_area.session,
        past_area_kept: status.past_area.kept,
        mapped: status.mapped.latest,
        mapped_total: status.mapped.session,
    }
}

impl crate::app::State {
    /// Each output's blur as `effects status` tells it: the outputs the effects' watch holds
    /// or that drew a glass (`app::effects::Effects::blur_status`), a glass's counts zero
    /// where none was drawn.
    pub(crate) fn blur_status(&self) -> Vec<(crate::input::OutputId, BlurStatus)> {
        self.effects
            .blur_status()
            .into_iter()
            .map(|b| {
                (
                    b.output,
                    BlurStatus {
                        state: b.state,
                        cooling: b.cooling,
                        glass: b.glass.unwrap_or_default(),
                        past_area: b.past_area,
                        mapped: b.mapped,
                    },
                )
            })
            .collect()
    }
}
