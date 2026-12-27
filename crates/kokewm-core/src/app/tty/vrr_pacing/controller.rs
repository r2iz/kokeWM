// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-head VRR pacing controller combining the opt-in VRR-aware FPS limiter, LFC
//! diagnostics & bounded software compensation, and flicker-mitigation stability policy.

use std::time::Duration;

use koke_ipc::reply::{
    DeadlineErrorMetrics, EstimatedVrrCadence, OutputVrrDiagnostics, VrrLfcDiagnostics,
    VrrLimiterDiagnostics, VrrPacingCounters, VrrStabilityDiagnostics,
};
use koke_time::MonoTime;
use koke_timing::{
    Grid, LfcCancelReason, LfcConfig, LfcController, LimiterDecision, StabilityConfig,
    StabilityController, VrrLimiter, VrrLimiterConfig, VrrRangeHz,
};

use crate::app::profiles::OutputPacingSettings;
use crate::app::tty::vrr::VrrCapability;
use crate::config::VrrPacingTuning;

/// Converts a head's [`VrrCapability`] into [`VrrRangeHz`] when VRR-capable.
pub(crate) fn range_of(capability: VrrCapability) -> Option<VrrRangeHz> {
    let VrrCapability::Capable { range, max_mhz } = capability else {
        return None;
    };
    let r = VrrRangeHz {
        min_hz: range.min_hz,
        max_mhz,
    };
    r.is_valid().then_some(r)
}

/// Per-head opt-in VRR limiter, LFC controller, flicker stability controller, and
/// VRR-specific diagnostic state.
#[derive(Debug, Default)]
pub(crate) struct HeadVrrPacing {
    settings: OutputPacingSettings,
    tuning: VrrPacingTuning,
    limiter: VrrLimiter,
    lfc: LfcController,
    stability: StabilityController,
    last_fresh_submit: Option<MonoTime>,
    async_active: bool,
    focus: Option<crate::wm::WindowId>,
    repeat_blocked: bool,
}

impl HeadVrrPacing {
    /// Applies resolved per-output settings and global `[vrr]` tuning defaults.
    pub(crate) fn configure(&mut self, settings: OutputPacingSettings, tuning: VrrPacingTuning) {
        if self.settings == settings && self.tuning == tuning {
            return;
        }
        self.on_transition(LfcCancelReason::FocusOrModeTransition);
        self.settings = settings;
        self.tuning = tuning;
        self.limiter.set_config(VrrLimiterConfig {
            enabled: settings.limiter,
            max_fps_mhz: settings.max_fps_mhz,
            headroom_mhz: settings.headroom_mhz.unwrap_or(tuning.limiter_headroom_mhz),
            hysteresis: tuning.limiter_hysteresis,
        });
        self.lfc.set_config(LfcConfig {
            compensation_enabled: settings.lfc_compensation,
            max_repeats_per_frame: tuning.lfc_max_repeats,
            active_window: tuning.lfc_active_window,
            enter_hysteresis_frames: tuning.lfc_enter_frames,
            exit_margin_mhz: tuning.lfc_exit_margin_mhz,
            driver_duplication_guard: tuning.lfc_driver_guard,
        });
        self.stability.set_config(StabilityConfig {
            mode: settings.flicker,
            swing_threshold: tuning.stability_swing_threshold,
            enter_unstable_frames: tuning.stability_enter_frames,
            exit_stable_frames: tuning.stability_exit_frames,
            min_dwell: tuning.stability_min_dwell,
            max_slew: tuning.stability_max_slew,
            boundary_band_mhz: tuning.stability_boundary_band_mhz,
        });
    }

    /// A per-frame async decision gates scheduling without discarding the scene history.
    pub(crate) fn set_async_active(&mut self, active: bool) {
        if active && !self.async_active {
            self.repeat_blocked = true;
            self.lfc.cancel_repeats(LfcCancelReason::AsyncActive);
        }
        self.async_active = active;
    }

    pub(crate) fn follow_focus(&mut self, focus: Option<crate::wm::WindowId>) -> bool {
        if self.focus == focus {
            return false;
        }
        self.focus = focus;
        self.on_transition(LfcCancelReason::FocusOrModeTransition);
        true
    }

    /// Effective minimum interval between fresh renders while VRR is applied: the larger of
    /// the VRR-aware FPS limiter interval and the stability `clamp` interval, or `None` when
    /// inactive or while async/tearing is active.
    pub(crate) fn min_frame_interval(
        &self,
        capability: VrrCapability,
        vrr_applied: bool,
    ) -> Option<Duration> {
        if self.async_active || !vrr_applied {
            return None;
        }
        let range = range_of(capability);
        let limiter_iv = self
            .limiter
            .min_interval(range, vrr_applied, self.async_active)
            .ok();
        let clamp_iv = self.stability.clamped_min_interval(range, vrr_applied);
        match (limiter_iv, clamp_iv) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }

    // A fixed-grid async flip still runs at fixed refresh and contributes to hold recovery.
    fn follows_stability(&self, vrr_applied: bool) -> bool {
        !self.async_active || !vrr_applied
    }

    /// Whether `HoldFixed` asks the VRR policy to temporarily hold fixed refresh.
    pub(crate) fn suppress_vrr(&self, grid: Grid, can_toggle_without_modeset: bool) -> bool {
        self.follows_stability(matches!(grid, Grid::Variable { .. }))
            && self.stability.suppress_vrr(can_toggle_without_modeset)
    }

    /// Evaluates the limiter for telemetry/hold accounting when a fresh render is checked at
    /// `now`.
    pub(crate) fn evaluate_limiter(
        &mut self,
        now: MonoTime,
        last_fresh_anchor: Option<MonoTime>,
        capability: VrrCapability,
        vrr_applied: bool,
    ) -> LimiterDecision {
        self.limiter.evaluate(
            now,
            last_fresh_anchor,
            range_of(capability),
            vrr_applied,
            self.async_active,
        )
    }

    /// Records a measured limiter timer wakeup error (`actual - scheduled`, in nanoseconds).
    pub(crate) fn record_deadline_error_ns(
        &mut self,
        err_ns: i64,
        capability: VrrCapability,
        vrr_applied: bool,
    ) {
        let limiter =
            self.limiter
                .min_interval(range_of(capability), vrr_applied, self.async_active);
        if let Ok(interval) = limiter
            && Some(interval) == self.min_frame_interval(capability, vrr_applied)
        {
            self.limiter.record_deadline_error_ns(err_ns);
        }
    }

    /// Fresh content damage arrived: cancels any armed software LFC repeat immediately.
    pub(crate) fn on_fresh_damage(&mut self) {
        self.repeat_blocked = true;
        self.lfc.cancel_repeats(LfcCancelReason::FreshContent);
    }

    /// An actual fresh scene frame (composited or direct scanout) was submitted at `at`.
    pub(crate) fn on_fresh_submitted(
        &mut self,
        at: MonoTime,
        direct_scanout: bool,
        capability: VrrCapability,
        grid: Grid,
        can_toggle_without_modeset: bool,
        async_flip: bool,
    ) {
        let range = range_of(capability);
        self.repeat_blocked = async_flip;
        let vrr_applied = matches!(grid, Grid::Variable { .. });
        self.lfc
            .record_fresh_scene(at, direct_scanout, range, vrr_applied);
        if self
            .last_fresh_submit
            .is_some_and(|t| at.saturating_duration_since(t) > self.tuning.lfc_active_window)
        {
            // The last flip can still show VRR while a fixed hold is pending.
            self.stability.refresh_changed();
            self.last_fresh_submit = None;
        }
        if (!async_flip || !vrr_applied)
            && let Some(prev) = self.last_fresh_submit
            && let Some(interval) = at.checked_duration_since(prev)
            && !interval.is_zero()
        {
            self.stability.record_fresh_interval(
                interval,
                at,
                range,
                grid,
                can_toggle_without_modeset,
            );
        }
        self.last_fresh_submit = Some(at);
    }

    /// A flip completed at `at`. Software repeats never increment fresh-frame counters or
    /// fresh scene cadence.
    pub(crate) fn on_flip_completed(
        &mut self,
        at: MonoTime,
        vblank_seq: Option<u32>,
        is_repeat: bool,
        capability: VrrCapability,
        vrr_applied: bool,
    ) {
        self.lfc.record_flip_completion(
            at,
            vblank_seq,
            is_repeat,
            range_of(capability),
            vrr_applied,
        );
    }

    /// A flip that is neither a frame's nor a repeat's completed ([`LfcController::skip_vblank`]).
    pub(crate) fn on_other_flip(&mut self, vblank_seq: Option<u32>) {
        self.lfc.skip_vblank(vblank_seq);
    }

    /// A present or flip failed: cancels pending repeats cleanly.
    pub(crate) fn on_present_failed(&mut self) {
        self.repeat_blocked = true;
        self.lfc.cancel_repeats(LfcCancelReason::FlipFailed);
    }

    /// Resets transient pacing state on VRR, focus, mode, pause, or color-switch transitions.
    pub(crate) fn on_transition(&mut self, reason: LfcCancelReason) {
        self.limiter.reset();
        self.lfc.reset(reason);
        self.repeat_blocked = true;
        self.last_fresh_submit = None;
        if reason == LfcCancelReason::VrrTransition {
            self.stability.refresh_changed();
        } else {
            self.stability.reset();
        }
    }

    /// Computes the next bounded software LFC repeat deadline, if all conditions hold.
    pub(crate) fn next_repeat_deadline(
        &mut self,
        now: MonoTime,
        capability: VrrCapability,
        vrr_applied: bool,
        flip_pending: bool,
    ) -> Option<MonoTime> {
        if self.repeat_blocked {
            return None;
        }
        self.lfc.next_repeat_deadline(
            now,
            range_of(capability),
            vrr_applied,
            flip_pending,
            self.async_active,
        )
    }

    /// Marks that a software LFC repeat flip was scheduled.
    pub(crate) fn mark_repeat_scheduled(&mut self) {
        self.lfc.mark_repeat_scheduled();
    }

    pub(crate) fn cancel_timer(&mut self) {
        self.lfc.cancel_repeats(LfcCancelReason::FreshContent);
    }

    pub(crate) fn repeat_queued(&mut self) {
        self.lfc.repeat_queued();
    }

    /// Builds the dedicated `kokectl debug vrr` diagnostic snapshot for this head.
    pub(crate) fn diagnostics(
        &self,
        name: String,
        now: MonoTime,
        capability: VrrCapability,
        vrr_applied: bool,
        toggle_without_modeset: Option<bool>,
        idle_wakeups: u64,
    ) -> OutputVrrDiagnostics {
        let range = range_of(capability);
        let can_toggle = toggle_without_modeset == Some(true);
        let err = self.limiter.deadline_error();
        let inactive_reason = self
            .limiter
            .min_interval(range, vrr_applied, self.async_active)
            .err()
            .map(|r| r.name().to_owned());
        let lfc = self
            .lfc
            .diagnostic(now, range, vrr_applied, self.async_active);
        let stab = self.stability.status(can_toggle);
        let follows_stability = self.follows_stability(vrr_applied);
        let counters = self.lfc.counters();

        OutputVrrDiagnostics {
            name,
            vrr_applied,
            vrr_range_mhz: range.map(|r| [r.min_mhz(), r.max_mhz]),
            toggle_without_modeset,
            async_active: self.async_active,
            async_submission: None,
            limiter: VrrLimiterDiagnostics {
                enabled: self.limiter.config().enabled,
                active: inactive_reason.is_none()
                    && self.limiter.is_active()
                    && self.last_fresh_submit.is_some_and(|t| {
                        now.saturating_duration_since(t)
                            <= self.tuning.lfc_active_window.max(
                                self.min_frame_interval(capability, vrr_applied)
                                    .unwrap_or_default(),
                            )
                    }),
                effective_cap_mhz: self.limiter.effective_cap_mhz(range),
                headroom_mhz: self.limiter.config().headroom_mhz,
                inactive_reason,
                holds: self.limiter.holds(),
                deadline_error: DeadlineErrorMetrics {
                    kind: "measured".into(),
                    origin: "limiter_deadline_error".into(),
                    unit: "ns".into(),
                    clock_domain: "CLOCK_MONOTONIC".into(),
                    samples: err.samples,
                    last_ns: err.last_ns,
                    min_ns: err.min_ns,
                    max_ns: err.max_ns,
                    p95_abs_ns: err.p95_abs_ns,
                    late_samples: err.late_samples,
                    early_samples: err.early_samples,
                },
            },
            lfc: VrrLfcDiagnostics {
                compensation_enabled: lfc.compensation_enabled,
                active: lfc.active,
                evidence: lfc.evidence.name().into(),
                reason: lfc.reason.name().into(),
                multiplier: lfc.multiplier,
                driver_guarded: lfc.driver_guarded,
            },
            stability: VrrStabilityDiagnostics {
                mode: stab.mode.name().into(),
                active: follows_stability && stab.active,
                reason: stab.reason.name().into(),
                activations: stab.activations,
                clamped_interval_ns: stab
                    .clamped_interval
                    .filter(|_| !self.async_active)
                    .and_then(|d| u64::try_from(d.as_nanos()).ok()),
                suppress_vrr: follows_stability && stab.suppress_vrr,
            },
            estimated_cadence: EstimatedVrrCadence {
                kind: "estimated".into(),
                unit: "mHz".into(),
                fresh_scene_fps_mhz: self.lfc.fresh_cadence_fps_mhz(now),
                flip_fps_mhz: self.lfc.flip_cadence_fps_mhz(now),
            },
            counters: VrrPacingCounters {
                fresh_frames: counters.fresh_frames,
                direct_scanout_fresh_frames: counters.direct_scanout_fresh_frames,
                repeat_flips_scheduled: counters.repeat_flips_scheduled,
                repeat_flips_completed: counters.repeat_flips_completed,
                repeat_flips_cancelled: counters.repeat_flips_cancelled,
                driver_guard_suppressions: counters.driver_guard_suppressions,
                idle_wakeups,
            },
        }
    }
}
