// SPDX-License-Identifier: GPL-3.0-or-later
//! How a TTY head's frames are paced by the VRR its screen runs at (m5a-plan V4: 3 の 16,
//! 3 の 19 and 4.13; ADR-006's M5a addendum, 8 and 9; ADR-028 decisions 13 and 17;
//! m5a-tables 4.5).
//!
//! Only the value the head's last flip applied (`A`, `DrmPresenter::vrr`) counts: while it is
//! on, the head's clock paces at a variable refresh ([`VariableRefresh`]: a frame targets the
//! shortest interval of the range after the later of now and the last frame seen, never the
//! fixed grid), its frames are told at a variable refresh (`FrameRefresh::Variable`), and,
//! while the content runs at the rate VRR gives it, a cursor-only update waits for the
//! content's next frame, at most the longest interval of the range after the last frame
//! (`[vrr] cursor_max_interval_ms` shortens it): its cursor is throttled. The content runs at
//! that rate while it requests VRR (m5a-tables 4.2), or, on a head whose mode is `always`,
//! while a frame with content came in the last second; a desk under `always` whose content
//! stands still moves its cursor at once. What the content requests and the mode are the VRR
//! policy's (m5a-plan V3), which tells them ([`VrrDrive`]).

use std::time::Duration;

use koke_time::MonoTime;
use koke_timing::{ClockEvent, FrameClock as _, GenerationChange, Grid, VariableRefresh};

use super::TtyApp;
use super::vrr::VrrCapability;
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::output::configure::HeadId;
use crate::output::drm::ScanoutChain;

/// How long after a frame with content a head whose mode is `always` still counts its
/// content as running (m5a-tables 4.5).
pub(crate) const CONTENT_RUNS_FOR: Duration = Duration::from_secs(1);

/// What drives a head's VRR, as the VRR policy (m5a-plan V3) tells it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct VrrDrive {
    /// The content requests VRR (`content_requests_vrr`, m5a-tables 4.2).
    pub(crate) content_requests: bool,
    /// The head's mode is `always` (or the fallback that acts as it, m5a-tables 4.1).
    pub(crate) always: bool,
}

impl Default for VrrDrive {
    /// Until the policy tells otherwise, VRR is asked of a head for its content.
    fn default() -> Self {
        Self {
            content_requests: true,
            always: false,
        }
    }
}

/// What paces one head by its VRR (see the module documentation): what drives it, and when
/// its content last changed. Kept across the head's adoptions.
#[derive(Debug, Default)]
pub(crate) struct HeadPacing {
    drive: VrrDrive,
    /// When content (not the cursor alone) was last damaged on the head.
    content_at: Option<MonoTime>,
}

impl HeadPacing {
    /// The policy tells what drives the head's VRR.
    pub(crate) fn set_drive(&mut self, drive: VrrDrive) {
        self.drive = drive;
    }

    /// Content (not the cursor alone) changed on the head at `now`.
    pub(crate) fn content_changed(&mut self, now: MonoTime) {
        self.content_at = Some(now);
    }

    /// The variable refresh the head's clock paces with at `now`, while its last flip
    /// applied VRR (`applied`) where its `capability` lets it: the shortest interval of its
    /// range in its mode, and the cursor's wait (the longest interval, at most
    /// `cursor_max`) while its cursor is throttled. `None`: the fixed refresh of its mode.
    pub(crate) fn variable(
        &self,
        applied: Option<bool>,
        capability: VrrCapability,
        cursor_max: Option<Duration>,
        now: MonoTime,
    ) -> Option<VariableRefresh> {
        let VrrCapability::Capable { range, max_mhz } = capability else {
            return None;
        };
        if applied != Some(true) || max_mhz == 0 || range.min_hz == 0 {
            return None;
        }
        let shortest = Duration::from_nanos(1_000_000_000_000 / u64::from(max_mhz));
        let longest = Duration::from_nanos(1_000_000_000 / u64::from(range.min_hz));
        let content_runs = self.drive.content_requests
            || (self.drive.always
                && self
                    .content_at
                    .is_some_and(|at| now.saturating_duration_since(at) < CONTENT_RUNS_FOR));
        Some(VariableRefresh {
            shortest,
            cursor_wait: content_runs.then(|| cursor_max.map_or(longest, |max| max.min(longest))),
        })
    }
}

impl<C: ScanoutChain + 'static, K: KmsSession + ConnectorColors + 'static, V: VtSwitch + 'static>
    TtyApp<C, K, V>
{
    /// Paces `head`'s clock by the VRR its last flip applied (see the module
    /// documentation); a clock that has a decision to make then makes it. Nothing for a head
    /// that is not driven.
    pub(super) fn pace_vrr(&mut self, head: HeadId) {
        let now = self.runtime.now();
        let cursor_max = self.heads.cursor_max_interval();
        let Some((pacing, capability, h)) = self.heads.pacing_of(head) else {
            return;
        };
        let applied = h.output.presenter_mut().vrr().applied;
        let variable = pacing.variable(applied, capability, cursor_max, now);
        if matches!(h.clock.grid(), Grid::Variable { .. }) != variable.is_some() {
            // Whether VRR is applied changed: the frames cost and are seen otherwise
            // (ADR-006's M5a addendum, 8; V4's handoff to T2).
            h.starts.change(GenerationChange::Vrr);
            tracing::debug!(
                connector = %h.name,
                ?variable,
                "the head's clock paces at {}",
                if variable.is_some() {
                    "a variable refresh"
                } else {
                    "its mode's refresh"
                }
            );
        }
        if h.clock.set_variable(variable) {
            let decision = h.clock.handle(ClockEvent::Poll, now);
            self.apply(head, decision);
        }
    }

    /// The VRR policy (m5a-plan V3) tells what drives `head`'s VRR: its clock paces by it
    /// from now on. Nothing for a head that is not driven.
    pub(crate) fn set_head_vrr_drive(&mut self, head: HeadId, drive: VrrDrive) {
        let Some((pacing, _, _)) = self.heads.pacing_of(head) else {
            return;
        };
        pacing.set_drive(drive);
        self.pace_vrr(head);
    }

    /// `[vrr] cursor_max_interval_ms`: a throttled cursor waits at most `max` (`None`: the
    /// longest interval of the range) after a head's last frame.
    pub(crate) fn set_cursor_max_interval(&mut self, max: Option<Duration>) {
        self.heads.set_cursor_max_interval(max);
        for head in self.heads.ids() {
            self.pace_vrr(head);
        }
    }

    /// Content (not the cursor alone) changed on `head` at `now`.
    pub(super) fn content_changed(&mut self, head: HeadId, now: MonoTime) {
        if let Some((pacing, _, _)) = self.heads.pacing_of(head) {
            pacing.content_changed(now);
        }
    }
}

#[cfg(test)]
mod tests;
