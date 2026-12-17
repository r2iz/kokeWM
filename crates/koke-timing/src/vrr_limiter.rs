// SPDX-License-Identifier: GPL-3.0-or-later
//! VRR-aware per-output FPS limiter with refresh headroom, hysteresis, and deadline-error
//! tracking. Off by default and never busy-loops: callers arm a timer at the returned
//! [`LimiterDecision::HoldUntil`] deadline.

use std::collections::VecDeque;
use std::time::Duration;

use koke_time::MonoTime;

/// Maximum number of recent deadline-error samples kept for percentile summaries.
const ERROR_WINDOW: usize = 120;

/// Default refresh headroom below a panel's effective VRR maximum (3 Hz).
pub const DEFAULT_HEADROOM_MHZ: u32 = 3_000;

/// Default hysteresis around the limiter boundary (500 µs).
pub const DEFAULT_HYSTERESIS: Duration = Duration::from_micros(500);

/// A display's effective VRR refresh range in a given mode.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VrrRangeHz {
    /// Minimum native refresh rate of the panel's VRR range, in whole hertz.
    pub min_hz: u16,
    /// Maximum effective refresh rate in the current mode, in millihertz.
    pub max_mhz: u32,
}

impl VrrRangeHz {
    /// Minimum refresh rate in millihertz.
    pub fn min_mhz(self) -> u32 {
        u32::from(self.min_hz).saturating_mul(1_000)
    }

    /// Shortest interval between flips (`1 / max_mhz`), or `None` if `max_mhz == 0`.
    pub fn shortest_interval(self) -> Option<Duration> {
        mhz_to_interval(self.max_mhz)
    }

    /// Longest native VRR interval (`1 / min_hz`), or `None` if `min_hz == 0`.
    pub fn longest_interval(self) -> Option<Duration> {
        mhz_to_interval(self.min_mhz())
    }

    /// Whether the range is valid (`min_hz > 0` and `max_mhz > min_mhz`).
    pub fn is_valid(self) -> bool {
        self.min_hz > 0 && self.max_mhz > self.min_mhz()
    }
}

/// Converts a rate in millihertz to its frame interval; `None` for zero.
pub(crate) fn mhz_to_interval(rate_mhz: u32) -> Option<Duration> {
    if rate_mhz == 0 {
        return None;
    }
    let nanos = 1_000_000_000_000u64 / u64::from(rate_mhz);
    Some(Duration::from_nanos(nanos.max(1)))
}

/// Converts a frame interval to an estimated rate in millihertz; `None` for zero.
pub(crate) fn interval_to_mhz(interval: Duration) -> Option<u32> {
    let nanos = interval.as_nanos();
    if nanos == 0 {
        return None;
    }
    let mhz = 1_000_000_000_000u128 / nanos;
    u32::try_from(mhz).ok()
}

/// Configuration for one output's VRR-aware FPS limiter.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VrrLimiterConfig {
    /// Opt-in switch; `false` by default.
    pub enabled: bool,
    /// Optional explicit FPS cap in millihertz; clamped to `max_mhz - headroom_mhz`.
    pub max_fps_mhz: Option<u32>,
    /// Refresh headroom below the panel's effective VRR maximum, in millihertz.
    pub headroom_mhz: u32,
    /// Hysteresis around the limiter release boundary to avoid rapid engage/release chatter.
    pub hysteresis: Duration,
}

impl Default for VrrLimiterConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            max_fps_mhz: None,
            headroom_mhz: DEFAULT_HEADROOM_MHZ,
            hysteresis: DEFAULT_HYSTERESIS,
        }
    }
}

/// Outcome of evaluating the limiter for a fresh scene render.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LimiterDecision {
    /// Render may proceed immediately.
    Allow,
    /// Hold the render until this monotonic deadline (never busy-loop).
    HoldUntil(MonoTime),
}

/// Why the VRR limiter is currently inactive on an output.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LimiterInactiveReason {
    /// Opt-in limiter is disabled.
    Disabled,
    /// VRR is not currently applied on the CRTC.
    VrrNotApplied,
    /// Output has no valid VRR range.
    NoRange,
    /// Async/tearing presentation is active; limiter stays out of the async path.
    AsyncBypass,
    /// The computed rate falls below the minimum configurable cap of 1 Hz.
    InvalidCap,
}

impl LimiterInactiveReason {
    /// Stable diagnostic identifier.
    pub fn name(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::VrrNotApplied => "vrr_not_applied",
            Self::NoRange => "no_range",
            Self::AsyncBypass => "async_bypass",
            Self::InvalidCap => "invalid_cap",
        }
    }
}

/// Measured summary of limiter timer wakeup error (`actual - scheduled`), in nanoseconds.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct DeadlineErrorSummary {
    /// Total deadline-error samples recorded.
    pub samples: u64,
    /// Most recent signed error in nanoseconds (`> 0` late, `< 0` early).
    pub last_ns: Option<i64>,
    /// Minimum signed error across the sliding window.
    pub min_ns: Option<i64>,
    /// Maximum signed error across the sliding window.
    pub max_ns: Option<i64>,
    /// 95th percentile of absolute deadline error across the sliding window.
    pub p95_abs_ns: Option<u64>,
    /// Count of samples that woke after their scheduled deadline (`> 0`).
    pub late_samples: u64,
    /// Count of samples that woke before their scheduled deadline (`< 0`).
    pub early_samples: u64,
}

/// Pure per-output VRR-aware FPS limiter state machine.
#[derive(Clone, Debug)]
pub struct VrrLimiter {
    config: VrrLimiterConfig,
    active: bool,
    holds: u64,
    inactive_reason: Option<LimiterInactiveReason>,
    error_samples: u64,
    late_samples: u64,
    early_samples: u64,
    recent_errors_ns: VecDeque<i64>,
}

impl Default for VrrLimiter {
    fn default() -> Self {
        Self::new(VrrLimiterConfig::default())
    }
}

impl VrrLimiter {
    /// Creates a limiter with `config`.
    pub fn new(config: VrrLimiterConfig) -> Self {
        Self {
            config,
            active: false,
            holds: 0,
            inactive_reason: (!config.enabled).then_some(LimiterInactiveReason::Disabled),
            error_samples: 0,
            late_samples: 0,
            early_samples: 0,
            recent_errors_ns: VecDeque::with_capacity(ERROR_WINDOW),
        }
    }

    /// Updates the limiter's configuration.
    pub fn set_config(&mut self, config: VrrLimiterConfig) {
        if self.config != config {
            self.config = config;
            if !config.enabled {
                self.active = false;
                self.inactive_reason = Some(LimiterInactiveReason::Disabled);
            }
        }
    }

    /// Current configuration.
    pub fn config(&self) -> VrrLimiterConfig {
        self.config
    }

    /// Effective rate cap in millihertz for `range`, respecting `headroom_mhz` and any
    /// explicit `max_fps_mhz`. Returns `None` when disabled or when no valid cap exists.
    pub fn effective_cap_mhz(&self, range: Option<VrrRangeHz>) -> Option<u32> {
        if !self.config.enabled {
            return None;
        }
        let range = range.filter(|r| r.is_valid())?;
        let ceiling = range.max_mhz.saturating_sub(self.config.headroom_mhz);
        if ceiling == 0 {
            return None;
        }
        let cap = match self.config.max_fps_mhz {
            Some(0) => return None,
            Some(explicit) => explicit.min(ceiling),
            None => ceiling,
        };
        // Apply the same 1 Hz floor as the explicit cap, even after subtracting headroom.
        (cap >= 1_000).then_some(cap)
    }

    /// Computes the minimum interval between fresh frames when active, or why the limiter is
    /// inactive.
    pub fn min_interval(
        &self,
        range: Option<VrrRangeHz>,
        vrr_applied: bool,
        async_active: bool,
    ) -> Result<Duration, LimiterInactiveReason> {
        if !self.config.enabled {
            return Err(LimiterInactiveReason::Disabled);
        }
        if async_active {
            return Err(LimiterInactiveReason::AsyncBypass);
        }
        if !vrr_applied {
            return Err(LimiterInactiveReason::VrrNotApplied);
        }
        let Some(range) = range.filter(|r| r.is_valid()) else {
            return Err(LimiterInactiveReason::NoRange);
        };
        let cap = self
            .effective_cap_mhz(Some(range))
            .ok_or(LimiterInactiveReason::InvalidCap)?;
        // Round the wait up so even an instantaneous direct scanout respects the cap.
        Ok(Duration::from_nanos(
            1_000_000_000_000u64.div_ceil(u64::from(cap)),
        ))
    }

    /// Evaluates whether a fresh render at `now` (anchored to `last_fresh_anchor`) may
    /// proceed or must wait until a per-output timer deadline.
    pub fn evaluate(
        &mut self,
        now: MonoTime,
        last_fresh_anchor: Option<MonoTime>,
        range: Option<VrrRangeHz>,
        vrr_applied: bool,
        async_active: bool,
    ) -> LimiterDecision {
        let interval = match self.min_interval(range, vrr_applied, async_active) {
            Ok(interval) => {
                self.inactive_reason = None;
                interval
            }
            Err(reason) => {
                self.active = false;
                self.inactive_reason = Some(reason);
                return LimiterDecision::Allow;
            }
        };
        let Some(anchor) = last_fresh_anchor else {
            self.active = false;
            return LimiterDecision::Allow;
        };
        let Some(release_at) = anchor.checked_add(interval) else {
            self.active = false;
            return LimiterDecision::Allow;
        };
        if now < release_at {
            self.active = true;
            self.holds = self.holds.saturating_add(1);
            return LimiterDecision::HoldUntil(release_at);
        }
        // Hysteresis: remain marked active while cadence stays within `hysteresis` of the cap
        // so diagnostics do not chatter when hovering at the boundary.
        let slack = now.saturating_duration_since(release_at);
        if self.active && slack > self.config.hysteresis {
            self.active = false;
        }
        LimiterDecision::Allow
    }

    /// Records a measured deadline error (`actual - scheduled`) in `CLOCK_MONOTONIC`
    /// nanoseconds.
    pub fn record_deadline_error(&mut self, scheduled: MonoTime, actual: MonoTime) {
        let err_ns = signed_diff_ns(actual, scheduled);
        self.record_deadline_error_ns(err_ns);
    }

    /// Records a pre-computed signed deadline error in nanoseconds.
    pub fn record_deadline_error_ns(&mut self, err_ns: i64) {
        self.error_samples = self.error_samples.saturating_add(1);
        if err_ns > 0 {
            self.late_samples = self.late_samples.saturating_add(1);
        } else if err_ns < 0 {
            self.early_samples = self.early_samples.saturating_add(1);
        }
        if self.recent_errors_ns.len() == ERROR_WINDOW {
            self.recent_errors_ns.pop_front();
        }
        self.recent_errors_ns.push_back(err_ns);
    }

    /// Summary of recorded deadline errors.
    pub fn deadline_error(&self) -> DeadlineErrorSummary {
        let last_ns = self.recent_errors_ns.back().copied();
        let min_ns = self.recent_errors_ns.iter().copied().min();
        let max_ns = self.recent_errors_ns.iter().copied().max();
        let p95_abs_ns = if self.recent_errors_ns.is_empty() {
            None
        } else {
            let mut abs: Vec<u64> = self
                .recent_errors_ns
                .iter()
                .map(|&v| v.unsigned_abs())
                .collect();
            abs.sort_unstable();
            let idx = ((abs.len() * 95).div_ceil(100)).saturating_sub(1);
            abs.get(idx).copied()
        };
        DeadlineErrorSummary {
            samples: self.error_samples,
            last_ns,
            min_ns,
            max_ns,
            p95_abs_ns,
            late_samples: self.late_samples,
            early_samples: self.early_samples,
        }
    }

    /// Whether the limiter is actively engaging on recent frames.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Why the limiter is inactive, if it is.
    pub fn inactive_reason(&self) -> Option<LimiterInactiveReason> {
        self.inactive_reason
    }

    /// Total times the limiter held a render to a deadline.
    pub fn holds(&self) -> u64 {
        self.holds
    }

    /// Resets transient active state across VRR/mode/pause transitions (retains cumulative
    /// counters).
    pub fn reset(&mut self) {
        self.active = false;
    }
}

/// Signed difference `a - b` in nanoseconds, saturated to `i64`.
pub(crate) fn signed_diff_ns(a: MonoTime, b: MonoTime) -> i64 {
    if let Some(d) = a.checked_duration_since(b) {
        i64::try_from(d.as_nanos()).unwrap_or(i64::MAX)
    } else if let Some(d) = b.checked_duration_since(a) {
        let mag = i64::try_from(d.as_nanos()).unwrap_or(i64::MAX);
        mag.saturating_neg()
    } else {
        0
    }
}
