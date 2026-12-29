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

use koke_ipc::reply::{AsyncSubmission, OutputVrrDiagnostics};
use koke_time::MonoTime;
use koke_timing::{
    ClockActions, ClockEvent, FrameClock as _, GenerationChange, Grid, LfcCancelReason,
    PresentOutcome, VariableRefresh, VblankClock,
};

use super::TtyApp;
use super::vrr::{VrrCapability, VrrToggle};
use crate::app::profiles::OutputPacingSettings;
use crate::backend::tty::color::ConnectorColors;
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::seat::VtSwitch;
use crate::config::VrrPacingTuning;
use crate::input::OutputId;
use crate::output::configure::HeadId;
use crate::output::drm::ScanoutChain;

mod controller;
pub(crate) use controller::HeadVrrPacing;

/// How long after a frame with content a head whose mode is `always` still counts its
/// content as running (m5a-tables 4.5).
pub(crate) const CONTENT_RUNS_FOR: Duration = Duration::from_secs(1);

/// A mixed iteration can expedite an uncapped cursor without making it scene damage.
pub(super) fn redraw(
    clock: &mut VblankClock,
    iteration: ClockEvent,
    scene_changed: bool,
    now: MonoTime,
) -> ClockActions {
    if scene_changed {
        clock.handle(ClockEvent::Damage, now)
    } else if iteration == ClockEvent::CursorMoved || clock.limits_scene() {
        clock.handle(ClockEvent::CursorMoved, now)
    } else {
        clock.redraw_cursor_now(now)
    }
}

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

/// What paces one head by its VRR (see the module documentation): what drives it, when
/// its content last changed, and its opt-in VRR limiter/LFC/stability controller.
#[derive(Debug, Default)]
pub(crate) struct HeadPacing {
    drive: VrrDrive,
    /// When content (not the cursor alone) was last damaged on the head.
    content_at: Option<MonoTime>,
    /// Opt-in VRR limiter, LFC diagnostics/software compensation, and flicker stability policy.
    controller: HeadVrrPacing,
}

impl HeadPacing {
    /// A suspend can leave the session active and an already queued flip outstanding.
    pub(super) fn woke(&mut self, clock: &mut VblankClock, now: MonoTime) -> ClockActions {
        self.content_at = None;
        self.controller.on_transition(LfcCancelReason::PausedOrHeld);
        clock.reset_scene();
        clock.handle(ClockEvent::Poll, now)
    }

    /// Resolve the optional flip and catch up callbacks that became due during submission.
    pub(super) fn repeat_presented(
        &mut self,
        clock: &mut VblankClock,
        queued: bool,
        now: MonoTime,
    ) -> ClockActions {
        let outcome = if queued {
            self.controller.repeat_queued();
            PresentOutcome::Queued
        } else {
            self.controller.on_present_failed();
            PresentOutcome::Failed
        };
        clock.handle_repeat_presented(outcome, now)
    }

    /// The policy tells what drives the head's VRR.
    pub(crate) fn set_drive(&mut self, drive: VrrDrive) {
        self.drive = drive;
    }

    /// Content (not the cursor alone) changed on the head at `now`.
    pub(crate) fn content_changed(&mut self, now: MonoTime) {
        self.content_at = Some(now);
        self.controller.on_fresh_damage();
    }

    /// Mutable access to this head's opt-in VRR pacing controller.
    pub(crate) fn controller_mut(&mut self) -> &mut HeadVrrPacing {
        &mut self.controller
    }

    /// Read access to this head's opt-in VRR pacing controller.
    pub(crate) fn controller(&self) -> &HeadVrrPacing {
        &self.controller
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
        pacing
            .controller_mut()
            .set_async_active(h.immediate_due(self.runtime.state(), now));
        let vrr = h.output.presenter().vrr();
        let applied = vrr.applied;
        let vrr_applied = applied == Some(true) && vrr.prepared && !h.hdr.switching();
        let variable = pacing.variable(applied, capability, cursor_max, now);
        let vrr_changed = matches!(h.clock.grid(), Grid::Variable { .. }) != variable.is_some();
        if vrr_changed {
            // Whether VRR is applied changed: the frames cost and are seen otherwise
            // (ADR-006's M5a addendum, 8; V4's handoff to T2).
            h.starts.change(GenerationChange::Vrr);
            pacing
                .controller_mut()
                .on_transition(LfcCancelReason::VrrTransition);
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
        let min_interval = pacing
            .controller()
            .min_frame_interval(capability, vrr_applied);
        let flip_pending = h.output.presenter_mut().flip_pending();
        let repeat_deadline = if h.power == super::power::HeadPower::On
            && self.session.is_active()
            && !h.hdr.held()
            && !h.hdr.switching()
            && !h.clock.has_redraw()
            && !h.scene_dirty
            && !h.clock.retrying()
        {
            pacing
                .controller_mut()
                .next_repeat_deadline(now, capability, vrr_applied, flip_pending)
        } else {
            None
        };
        let mut poll_needed = h.clock.set_variable(variable);
        poll_needed |= h.clock.set_min_frame_interval(min_interval);
        let repeat_changed = h.clock.set_repeat_deadline(repeat_deadline);
        if repeat_deadline.is_none() && !flip_pending {
            pacing.controller_mut().cancel_timer();
        } else if repeat_changed && repeat_deadline.is_some() {
            pacing.controller_mut().mark_repeat_scheduled();
        }
        poll_needed |= repeat_changed;
        if poll_needed {
            let decision = h.clock.handle(ClockEvent::Poll, now);
            self.apply(head, decision);
        }
    }

    /// Applies per-output VRR pacing settings, global tuning, and async interplay state to
    /// `head`.
    pub(crate) fn configure_head_vrr_pacing(
        &mut self,
        head: HeadId,
        settings: OutputPacingSettings,
        tuning: VrrPacingTuning,
        async_active: bool,
    ) {
        if let Some((pacing, _, h)) = self.heads.pacing_of(head) {
            let controller = pacing.controller_mut();
            controller.configure(settings, tuning);
            controller.set_async_active(async_active);
            if controller.follow_focus(self.runtime.state().pacing_focus(h.id))
                && h.clock.reset_scene()
            {
                let decision = h.clock.handle(ClockEvent::Poll, self.runtime.now());
                self.apply(head, decision);
            }
        }
    }

    /// Records a fresh scene submission (composited or direct scanout) for `head`'s VRR
    /// pacing controller.
    pub(super) fn vrr_fresh_submitted(&mut self, head: HeadId, at: MonoTime, direct_scanout: bool) {
        let can_toggle = self
            .heads
            .vrr(head)
            .is_some_and(|v| v.toggle() == VrrToggle::WithoutModeset);
        if let Some((pacing, capability, h)) = self.heads.pacing_of(head) {
            pacing.controller_mut().on_fresh_submitted(
                at,
                direct_scanout,
                capability,
                h.clock.grid(),
                can_toggle,
                h.output
                    .presenter()
                    .last_queued()
                    .is_some_and(|q| q.async_flip),
            );
        }
    }

    /// Records a flip completion (fresh or software repeat) for `head`'s VRR pacing
    /// controller.
    pub(super) fn vrr_flip_completed(
        &mut self,
        head: HeadId,
        at: MonoTime,
        vblank_seq: Option<u32>,
        is_repeat: bool,
    ) {
        if let Some((pacing, capability, h)) = self.heads.pacing_of(head) {
            let vrr_applied = h.output.presenter().vrr().applied == Some(true);
            pacing.controller_mut().on_flip_completed(
                at,
                vblank_seq,
                is_repeat,
                capability,
                vrr_applied,
            );
        }
    }

    /// A gamma ramp's flip completed on `head`: neither a frame nor a repeat to its pacing.
    pub(super) fn vrr_ramp_flipped(&mut self, head: HeadId, vblank_seq: Option<u32>) {
        if let Some((pacing, _, _)) = self.heads.pacing_of(head) {
            pacing.controller_mut().on_other_flip(vblank_seq);
        }
    }

    /// Records a failed present/flip on `head`, cancelling any pending software repeats.
    pub(super) fn vrr_present_failed(&mut self, head: HeadId) {
        if let Some((pacing, _, _)) = self.heads.pacing_of(head) {
            pacing.controller_mut().on_present_failed();
        }
    }

    /// Resets transient VRR pacing state on `head` across transitions (pause, mode, focus).
    pub(super) fn vrr_transition(&mut self, head: HeadId, reason: LfcCancelReason) {
        if let Some((pacing, _, _)) = self.heads.pacing_of(head) {
            pacing.controller_mut().on_transition(reason);
        }
    }

    /// Dedicated VRR pacing diagnostics for every driven head (`kokectl debug vrr`).
    pub(super) fn vrr_diagnostics(&self) -> Vec<(OutputId, OutputVrrDiagnostics)> {
        let now = self.runtime.now();
        self.heads
            .iter()
            .map(|(head, h)| {
                let vrr = self.heads.vrr(head);
                let capability =
                    vrr.map_or(VrrCapability::NotCapable, super::vrr::HeadVrr::capability);
                let toggle_without_modeset = vrr.and_then(|v| match v.toggle() {
                    VrrToggle::WithoutModeset => Some(true),
                    VrrToggle::NeedsModeset => Some(false),
                    VrrToggle::Unknown => None,
                });
                let presenter = h.output.presenter();
                let vrr_applied = presenter.vrr().applied == Some(true);
                let diag = |controller: &HeadVrrPacing| {
                    controller.diagnostics(
                        h.name.clone(),
                        now,
                        capability,
                        vrr_applied,
                        toggle_without_modeset,
                        h.idle_wakeups,
                    )
                };
                let mut output = self
                    .heads
                    .pacing(head)
                    .map_or_else(|| diag(&HeadVrrPacing::default()), |p| diag(p.controller()));
                output.async_submission = presenter.last_queued().map(|last| {
                    let totals = presenter.async_totals();
                    AsyncSubmission {
                        frame: last.frame.id.0,
                        armed_async: last.armed_async,
                        requested_async: last.requested_async,
                        async_flip: last.async_flip,
                        reason: Some(last.async_reason.to_owned()),
                        requested: totals.requested,
                        accepted: totals.accepted,
                    }
                });
                (h.id, output)
            })
            .collect()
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
        if let Some((pacing, _, h)) = self.heads.pacing_of(head) {
            h.scene_dirty = true;
            pacing.content_changed(now);
        }
    }
}

#[cfg(test)]
mod tests;
