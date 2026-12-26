// SPDX-License-Identifier: GPL-3.0-or-later
//! Low Framerate Compensation (LFC) state diagnostics and opt-in bounded software
//! compensation.
//!
//! LFC state is strictly labeled [`LfcEvidence::Inferred`] unless there is direct evidence
//! of frame repetition (a completed kokeWM software repeat flip).
//! Software compensation is off by default, bounded per fresh frame and
//! to an active low-cadence window, cancelled on fresh content or transitions, and guarded
//! against idle wakeups and driver-side LFC duplication.

use std::collections::VecDeque;
use std::time::Duration;

use koke_time::MonoTime;

use crate::vrr_limiter::{VrrRangeHz, interval_to_mhz, mhz_to_interval};

/// Maximum number of recent intervals kept for estimated cadence summaries.
const CADENCE_WINDOW: usize = 32;

/// Default maximum software repeat flips per fresh scene frame.
pub const DEFAULT_MAX_REPEATS_PER_FRAME: u8 = 2;

/// Default active low-cadence window after the latest fresh scene update (250 ms).
pub const DEFAULT_ACTIVE_WINDOW: Duration = Duration::from_millis(250);

/// Default consecutive below-`min_hz` fresh intervals required before entering LFC state.
pub const DEFAULT_ENTER_HYSTERESIS_FRAMES: u8 = 2;

/// Default exit margin above `min_hz` (2 Hz) to prevent chatter near the LFC boundary.
pub const DEFAULT_EXIT_MARGIN_MHZ: u32 = 2_000;

/// How LFC activity is known.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LfcEvidence {
    /// LFC is not active.
    None,
    /// Inferred from cadence below the panel's `min_hz` without direct repetition evidence.
    Inferred,
    /// Directly observed repetition (software repeat flip completed).
    Observed,
}

impl LfcEvidence {
    /// Stable diagnostic identifier.
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Inferred => "inferred",
            Self::Observed => "observed",
        }
    }
}

/// Why the LFC state has its current value.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LfcReason {
    /// VRR is not applied on the CRTC.
    VrrOff,
    /// Output has no valid VRR range.
    NoRange,
    /// No recent fresh scene activity (idle guard).
    Idle,
    /// Fresh scene cadence is within the panel's native VRR range.
    InRange,
    /// Fresh scene cadence is below `min_hz`; LFC is inferred without direct observation.
    BelowMinHzInferred,
    /// Software compensation emitted and completed a repeat flip.
    SoftwareRepeatObserved,
    /// Below `min_hz` with compensation opted in, suppressed by driver duplication guard.
    DriverDuplicationGuarded,
    /// Async/tearing presentation is active; software repeats are suppressed.
    AsyncSuppressed,
}

impl LfcReason {
    /// Stable diagnostic identifier.
    pub fn name(self) -> &'static str {
        match self {
            Self::VrrOff => "vrr_off",
            Self::NoRange => "no_range",
            Self::Idle => "idle",
            Self::InRange => "in_range",
            Self::BelowMinHzInferred => "below_min_hz_inferred",
            Self::SoftwareRepeatObserved => "software_repeat_observed",
            Self::DriverDuplicationGuarded => "driver_duplication_guarded",
            Self::AsyncSuppressed => "async_suppressed",
        }
    }
}

/// Why pending software LFC repeats were cancelled.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LfcCancelReason {
    /// Fresh scene content arrived.
    FreshContent,
    /// VRR applied state transitioned on or off.
    VrrTransition,
    /// Focus, mode, or output configuration transitioned.
    FocusOrModeTransition,
    /// Output was paused, powered off, or held by a color switch.
    PausedOrHeld,
    /// A present or flip failed.
    FlipFailed,
    /// Content became idle beyond `active_window`.
    IdleTimeout,
    /// Async/tearing presentation became active.
    AsyncActive,
    /// Driver-side LFC duplication guard triggered.
    DriverGuard,
}

/// Configuration for LFC detection and opt-in low-FPS software compensation.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct LfcConfig {
    /// Opt-in software repeat compensation; `false` by default.
    pub compensation_enabled: bool,
    /// Maximum repeat flips emitted per fresh scene frame (clamped to `1..=4`).
    pub max_repeats_per_frame: u8,
    /// Maximum duration after a fresh scene update during which repeats may be scheduled.
    pub active_window: Duration,
    /// Consecutive below-`min_hz` fresh intervals required before entering LFC state.
    pub enter_hysteresis_frames: u8,
    /// Margin above `min_hz` (in millihertz) required to exit LFC state.
    pub exit_margin_mhz: u32,
    /// Guard against emitting software repeats when driver-side LFC is detected or suspected.
    pub driver_duplication_guard: bool,
}

impl Default for LfcConfig {
    fn default() -> Self {
        Self {
            compensation_enabled: false,
            max_repeats_per_frame: DEFAULT_MAX_REPEATS_PER_FRAME,
            active_window: DEFAULT_ACTIVE_WINDOW,
            enter_hysteresis_frames: DEFAULT_ENTER_HYSTERESIS_FRAMES,
            exit_margin_mhz: DEFAULT_EXIT_MARGIN_MHZ,
            driver_duplication_guard: true,
        }
    }
}

/// Current LFC diagnostic snapshot for an output.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct LfcDiagnostic {
    /// Whether opt-in software compensation is enabled.
    pub compensation_enabled: bool,
    /// Whether LFC is currently active.
    pub active: bool,
    /// Whether LFC activity is `none`, `inferred`, or `observed`.
    pub evidence: LfcEvidence,
    /// Diagnostic reason for the current state.
    pub reason: LfcReason,
    /// Estimated or observed frame multiplier (`1` when inactive).
    pub multiplier: u8,
    /// Whether software repeats are currently suppressed by the driver duplication guard.
    pub driver_guarded: bool,
}

/// Cumulative counters strictly separating fresh scene frames from software repeats.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct LfcCounters {
    /// Actual new scene frames submitted/recorded (composited + direct scanout; never repeats).
    pub fresh_frames: u64,
    /// Subset of `fresh_frames` that scanned out directly on the primary plane.
    pub direct_scanout_fresh_frames: u64,
    /// Software repeat flips scheduled.
    pub repeat_flips_scheduled: u64,
    /// Software repeat flips completed (never counted in `fresh_frames`).
    pub repeat_flips_completed: u64,
    /// Scheduled software repeats cancelled before completion.
    pub repeat_flips_cancelled: u64,
    /// Software repeat scheduling attempts suppressed by the driver duplication guard.
    pub driver_guard_suppressions: u64,
}

/// Pure per-output LFC diagnostic and bounded software compensation controller.
#[derive(Clone, Debug)]
pub struct LfcController {
    config: LfcConfig,
    /// Whether the backend/driver hints that driver-side LFC is active or suspected.
    driver_lfc_suspected: bool,
    guard_counted: bool,
    /// A `vblank_seq` stepping > 1 on a non-repeat flip below `min_hz`.
    driver_vblank_step_observed: bool,
    /// Last fresh scene timestamp (distinct from repeat flips).
    last_fresh_at: Option<MonoTime>,
    /// Last fresh scene interval.
    last_fresh_interval: Option<Duration>,
    /// Recent fresh scene intervals (for estimated fresh cadence).
    fresh_intervals: VecDeque<Duration>,
    /// Last flip completion timestamp (fresh or repeat).
    last_flip_at: Option<MonoTime>,
    /// Last vblank sequence number (for detecting multi-vblank driver steps).
    last_vblank_seq: Option<u32>,
    /// Recent flip completion intervals (for estimated flip cadence).
    flip_intervals: VecDeque<Duration>,
    /// Consecutive below-`min_hz` fresh intervals observed.
    low_cadence_streak: u8,
    /// Whether fresh cadence is currently in the LFC zone (with hysteresis).
    in_low_cadence: bool,
    /// Software repeats completed for the current fresh scene frame.
    repeats_this_frame: u8,
    /// Whether a software repeat timer is armed.
    repeat_armed: bool,
    /// Whether a software repeat completed in the current low-cadence episode.
    software_repeat_observed: bool,
    counters: LfcCounters,
}

impl Default for LfcController {
    fn default() -> Self {
        Self::new(LfcConfig::default())
    }
}

impl LfcController {
    /// Creates an LFC controller with `config`.
    pub fn new(config: LfcConfig) -> Self {
        Self {
            config: sanitize_config(config),
            driver_lfc_suspected: false,
            guard_counted: false,
            driver_vblank_step_observed: false,
            last_fresh_at: None,
            last_fresh_interval: None,
            fresh_intervals: VecDeque::with_capacity(CADENCE_WINDOW),
            last_flip_at: None,
            last_vblank_seq: None,
            flip_intervals: VecDeque::with_capacity(CADENCE_WINDOW),
            low_cadence_streak: 0,
            in_low_cadence: false,
            repeats_this_frame: 0,
            repeat_armed: false,
            software_repeat_observed: false,
            counters: LfcCounters::default(),
        }
    }

    /// Updates configuration; disabling compensation cancels any armed repeat.
    pub fn set_config(&mut self, config: LfcConfig) {
        let config = sanitize_config(config);
        if self.config != config {
            self.config = config;
            if !config.compensation_enabled && self.repeat_armed {
                self.cancel_repeats(LfcCancelReason::VrrTransition);
            }
        }
    }

    /// Current configuration.
    pub fn config(&self) -> LfcConfig {
        self.config
    }

    /// Hints whether the KMS driver is already expected to perform hardware/driver LFC.
    pub fn set_driver_lfc_suspected(&mut self, suspected: bool) {
        self.driver_lfc_suspected = suspected;
        if suspected && self.config.driver_duplication_guard && self.repeat_armed {
            self.cancel_repeats(LfcCancelReason::DriverGuard);
        }
    }

    /// Records an actual fresh scene frame (composited or direct scanout) at `at`.
    /// Cancels any pending software repeat for the prior frame and updates fresh scene cadence.
    pub fn record_fresh_scene(
        &mut self,
        at: MonoTime,
        direct_scanout: bool,
        range: Option<VrrRangeHz>,
        vrr_applied: bool,
    ) {
        if self.repeat_armed {
            self.cancel_repeats(LfcCancelReason::FreshContent);
        }
        self.guard_counted = false;
        if self.last_fresh_at.is_some() && self.is_idle(at) {
            self.reset(LfcCancelReason::IdleTimeout);
        }
        self.counters.fresh_frames = self.counters.fresh_frames.saturating_add(1);
        if direct_scanout {
            self.counters.direct_scanout_fresh_frames =
                self.counters.direct_scanout_fresh_frames.saturating_add(1);
        }
        self.repeats_this_frame = 0;

        if let Some(prev) = self.last_fresh_at
            && let Some(interval) = at.checked_duration_since(prev)
            && !interval.is_zero()
        {
            self.last_fresh_interval = Some(interval);
            push_bounded(&mut self.fresh_intervals, interval, CADENCE_WINDOW);
            self.update_low_cadence(interval, range, vrr_applied);
        }
        self.last_fresh_at = Some(at);
    }

    /// Records a flip completion at `at`. Repeat flips update flip cadence and observed
    /// evidence without touching fresh-frame counters or fresh scene cadence.
    pub fn record_flip_completion(
        &mut self,
        at: MonoTime,
        vblank_seq: Option<u32>,
        is_repeat: bool,
        range: Option<VrrRangeHz>,
        vrr_applied: bool,
    ) {
        if let Some(prev) = self.last_flip_at
            && let Some(interval) = at.checked_duration_since(prev)
            && !interval.is_zero()
        {
            push_bounded(&mut self.flip_intervals, interval, CADENCE_WINDOW);
        }

        if is_repeat {
            self.repeat_armed = false;
            self.repeats_this_frame = self.repeats_this_frame.saturating_add(1);
            self.counters.repeat_flips_completed =
                self.counters.repeat_flips_completed.saturating_add(1);
            if vrr_applied && self.in_low_cadence {
                self.software_repeat_observed = true;
            }
        } else {
            // A sequence gap suggests duplication but cannot prove a panel repeat.
            if vrr_applied
                && let (Some(prev_seq), Some(curr_seq), Some(r)) = (
                    self.last_vblank_seq,
                    vblank_seq,
                    range.filter(|r| r.is_valid()),
                )
            {
                let step = curr_seq.wrapping_sub(prev_seq);
                let below_min = self
                    .last_fresh_interval
                    .and_then(|iv| r.longest_interval().map(|l| iv > l))
                    .unwrap_or(false);
                if step > 1 && step < (1 << 31) && below_min {
                    self.driver_vblank_step_observed = true;
                    if self.config.driver_duplication_guard && self.repeat_armed {
                        self.cancel_repeats(LfcCancelReason::DriverGuard);
                    }
                } else if !self.in_low_cadence {
                    self.driver_vblank_step_observed = false;
                }
            }
        }

        self.last_flip_at = Some(at);
        self.last_vblank_seq = vblank_seq;
    }

    /// A flip that shows neither fresh content nor a repeat (a new gamma ramp's) completed at
    /// `vblank_seq`: the step it makes between the frames' vblanks is no driver's duplication.
    pub fn skip_vblank(&mut self, vblank_seq: Option<u32>) {
        self.last_vblank_seq = vblank_seq;
    }

    /// Marks that a software repeat flip has been armed/scheduled.
    pub fn mark_repeat_scheduled(&mut self) {
        if self.repeat_armed {
            return;
        }
        self.repeat_armed = true;
        self.counters.repeat_flips_scheduled =
            self.counters.repeat_flips_scheduled.saturating_add(1);
    }

    /// A queued flip is irrevocable. Cancelling a timer must no longer count it.
    pub fn repeat_queued(&mut self) {
        self.repeat_armed = false;
    }

    /// Cancels any pending software repeat.
    pub fn cancel_repeats(&mut self, _reason: LfcCancelReason) {
        if self.repeat_armed {
            self.repeat_armed = false;
            self.counters.repeat_flips_cancelled =
                self.counters.repeat_flips_cancelled.saturating_add(1);
        }
    }

    /// Resets transient LFC state across VRR, mode, focus, or pause transitions (retains
    /// cumulative counters).
    pub fn reset(&mut self, reason: LfcCancelReason) {
        self.cancel_repeats(reason);
        self.low_cadence_streak = 0;
        self.in_low_cadence = false;
        self.repeats_this_frame = 0;
        self.software_repeat_observed = false;
        self.driver_vblank_step_observed = false;
        self.last_fresh_at = None;
        self.last_flip_at = None;
        self.fresh_intervals.clear();
        self.flip_intervals.clear();
        self.last_fresh_interval = None;
        self.last_vblank_seq = None;
    }

    /// Computes the next bounded software repeat deadline, or `None` if software compensation
    /// is disabled, idle, out of bounds, guarded against driver duplication, or suppressed.
    pub fn next_repeat_deadline(
        &mut self,
        now: MonoTime,
        range: Option<VrrRangeHz>,
        vrr_applied: bool,
        flip_pending: bool,
        async_active: bool,
    ) -> Option<MonoTime> {
        if !self.config.compensation_enabled || !vrr_applied || flip_pending {
            return None;
        }
        if async_active {
            if self.repeat_armed {
                self.cancel_repeats(LfcCancelReason::AsyncActive);
            }
            return None;
        }
        let range = range.filter(|r| r.is_valid())?;
        let last_fresh = self.last_fresh_at?;
        if self.is_idle(now) {
            if self.repeat_armed {
                self.cancel_repeats(LfcCancelReason::IdleTimeout);
            }
            return None;
        }
        if !self.in_low_cadence {
            return None;
        }
        if self.is_driver_guarded() {
            if self.guard_counted {
                return None;
            }
            self.guard_counted = true;
            self.counters.driver_guard_suppressions =
                self.counters.driver_guard_suppressions.saturating_add(1);
            return None;
        }
        if self.repeats_this_frame >= self.config.max_repeats_per_frame {
            return None;
        }

        let shortest = range.shortest_interval()?;
        let longest = range.longest_interval()?;
        let fresh = self.last_fresh_interval?;
        let multiplier = self.compute_multiplier(fresh, range);
        let repeat_interval = fresh / u32::from(multiplier);
        if fresh <= longest
            || repeat_interval < shortest
            || repeat_interval > longest
            || self.repeats_this_frame >= multiplier - 1
        {
            return None;
        }
        let anchor = self.last_flip_at.unwrap_or(last_fresh).max(last_fresh);
        let deadline = anchor.checked_add(repeat_interval)?;
        // Reserve a whole scan interval for the next expected fresh submission.
        let next = last_fresh.checked_add(fresh.min(self.config.active_window))?;
        (deadline.max(now).checked_add(shortest)? <= next).then_some(deadline)
    }

    /// Current LFC diagnostic snapshot at `now`.
    pub fn diagnostic(
        &self,
        now: MonoTime,
        range: Option<VrrRangeHz>,
        vrr_applied: bool,
        async_active: bool,
    ) -> LfcDiagnostic {
        let compensation_enabled = self.config.compensation_enabled;
        let inactive = |reason| LfcDiagnostic {
            compensation_enabled,
            active: false,
            evidence: LfcEvidence::None,
            reason,
            multiplier: 1,
            driver_guarded: false,
        };
        if !vrr_applied {
            return inactive(LfcReason::VrrOff);
        }
        let Some(range) = range.filter(|r| r.is_valid()) else {
            return inactive(LfcReason::NoRange);
        };
        if async_active {
            return inactive(LfcReason::AsyncSuppressed);
        }
        if self.is_idle(now) {
            return inactive(LfcReason::Idle);
        }
        if !self.in_low_cadence {
            return inactive(LfcReason::InRange);
        }
        let multiplier = self
            .last_fresh_interval
            .map_or(2, |iv| self.compute_multiplier(iv, range));
        let driver_guarded = self.is_driver_guarded();
        let (evidence, reason) = if self.software_repeat_observed {
            (LfcEvidence::Observed, LfcReason::SoftwareRepeatObserved)
        } else if compensation_enabled && driver_guarded {
            (LfcEvidence::Inferred, LfcReason::DriverDuplicationGuarded)
        } else {
            (LfcEvidence::Inferred, LfcReason::BelowMinHzInferred)
        };
        LfcDiagnostic {
            compensation_enabled,
            active: true,
            evidence,
            reason,
            multiplier,
            driver_guarded,
        }
    }

    /// Estimated fresh scene cadence in millihertz from recent fresh scene intervals, or
    /// `None` if idle or insufficient samples.
    pub fn fresh_cadence_fps_mhz(&self, now: MonoTime) -> Option<u32> {
        if self.is_idle(now) {
            return None;
        }
        mean_fps_mhz(&self.fresh_intervals)
    }

    /// Estimated flip completion cadence in millihertz from recent flip intervals, or `None`
    /// if no flip intervals were recorded yet.
    pub fn flip_cadence_fps_mhz(&self, now: MonoTime) -> Option<u32> {
        let last = self.last_flip_at?;
        if now.saturating_duration_since(last) > self.config.active_window.saturating_mul(4) {
            return None;
        }
        mean_fps_mhz(&self.flip_intervals)
    }

    /// Cumulative fresh-frame and repeat counters.
    pub fn counters(&self) -> LfcCounters {
        self.counters
    }

    fn is_idle(&self, now: MonoTime) -> bool {
        self.last_fresh_at
            .is_none_or(|at| now.saturating_duration_since(at) > self.config.active_window)
    }

    fn is_driver_guarded(&self) -> bool {
        self.config.driver_duplication_guard
            && (self.driver_lfc_suspected || self.driver_vblank_step_observed)
    }

    fn update_low_cadence(
        &mut self,
        interval: Duration,
        range: Option<VrrRangeHz>,
        vrr_applied: bool,
    ) {
        if !vrr_applied {
            self.low_cadence_streak = 0;
            self.in_low_cadence = false;
            self.software_repeat_observed = false;
            return;
        }
        let Some(range) = range.filter(|r| r.is_valid()) else {
            self.low_cadence_streak = 0;
            self.in_low_cadence = false;
            self.software_repeat_observed = false;
            return;
        };
        let Some(longest) = range.longest_interval() else {
            return;
        };
        let exit_rate_mhz = range
            .min_mhz()
            .saturating_add(self.config.exit_margin_mhz)
            .min(range.max_mhz);
        let exit_interval = mhz_to_interval(exit_rate_mhz).unwrap_or(longest);

        if interval > longest {
            self.low_cadence_streak = self.low_cadence_streak.saturating_add(1);
            if self.low_cadence_streak >= self.config.enter_hysteresis_frames {
                self.in_low_cadence = true;
            }
        } else if !self.in_low_cadence || interval <= exit_interval {
            self.low_cadence_streak = 0;
            self.in_low_cadence = false;
            self.software_repeat_observed = false;
            self.driver_vblank_step_observed = false;
        }
    }

    fn compute_multiplier(&self, fresh_interval: Duration, range: VrrRangeHz) -> u8 {
        let Some(longest) = range.longest_interval() else {
            return 1;
        };
        if fresh_interval <= longest {
            return 1;
        }
        let max_mult = self
            .config
            .max_repeats_per_frame
            .saturating_add(1)
            .clamp(2, 5);
        for m in 2..=max_mult {
            if fresh_interval / u32::from(m) <= longest {
                return m;
            }
        }
        max_mult
    }
}

fn sanitize_config(mut cfg: LfcConfig) -> LfcConfig {
    cfg.max_repeats_per_frame = cfg.max_repeats_per_frame.clamp(1, 4);
    cfg.enter_hysteresis_frames = cfg.enter_hysteresis_frames.max(1);
    cfg
}

fn push_bounded(queue: &mut VecDeque<Duration>, value: Duration, cap: usize) {
    if queue.len() == cap {
        queue.pop_front();
    }
    queue.push_back(value);
}

fn mean_fps_mhz(intervals: &VecDeque<Duration>) -> Option<u32> {
    if intervals.is_empty() {
        return None;
    }
    let total_ns: u128 = intervals.iter().map(Duration::as_nanos).sum();
    let avg_ns = total_ns / u128::try_from(intervals.len()).ok()?;
    let avg = Duration::from_nanos(u64::try_from(avg_ns).ok()?);
    interval_to_mhz(avg)
}
