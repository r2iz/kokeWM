// SPDX-License-Identifier: GPL-3.0-or-later
//! VRR flicker mitigation via a controllable stability policy with hysteresis and dwell
//! windows. Off by default.
//!
//! Rapid frame-interval swings or repeated crossings of the panel's lower VRR boundary
//! (`min_hz`) cause luminance flicker on OLED and VA VRR panels. When opted in, this policy
//! monitors fresh scene intervals and either slew-clamps sudden downward interval jumps
//! ([`FlickerPolicyMode::Clamp`]) or requests a temporary hold on fixed refresh
//! ([`FlickerPolicyMode::HoldFixed`]) — strictly only when the monitor can switch VRR
//! without a modeset.

use std::time::Duration;

use koke_time::MonoTime;

use crate::Grid;
use crate::vrr_limiter::{VrrRangeHz, mhz_to_interval};

/// Default frame-to-frame interval swing threshold considered flicker-inducing (4 ms).
pub const DEFAULT_SWING_THRESHOLD: Duration = Duration::from_millis(4);

/// Default consecutive unstable intervals required to activate mitigation.
pub const DEFAULT_ENTER_UNSTABLE_FRAMES: u8 = 3;

/// Default consecutive stable intervals required after `min_dwell` to release mitigation.
pub const DEFAULT_EXIT_STABLE_FRAMES: u8 = 8;

/// Default minimum dwell duration once mitigation engages (500 ms).
pub const DEFAULT_MIN_DWELL: Duration = Duration::from_millis(500);

/// Default maximum downward interval slew step per frame in `Clamp` mode (2 ms).
pub const DEFAULT_MAX_SLEW: Duration = Duration::from_millis(2);

/// Default band around `min_hz` (3 Hz) counted as LFC boundary oscillation.
pub const DEFAULT_BOUNDARY_BAND_MHZ: u32 = 3_000;

/// Flicker mitigation policy mode for one output.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum FlickerPolicyMode {
    /// Disabled (default).
    #[default]
    Off,
    /// Dampen rapid downward frame-interval drops with a bounded slew-rate clamp while
    /// keeping VRR active.
    Clamp,
    /// Temporarily request fixed refresh while instability persists (only when the display
    /// can toggle VRR without a modeset).
    HoldFixed,
}

impl FlickerPolicyMode {
    /// All modes by their configuration and CLI names.
    pub const NAMED: [(&'static str, Self); 3] = [
        ("off", Self::Off),
        ("clamp", Self::Clamp),
        ("hold-fixed", Self::HoldFixed),
    ];

    /// Stable name in `outputs.toml` and `kokectl`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Clamp => "clamp",
            Self::HoldFixed => "hold-fixed",
        }
    }

    /// Parses a mode by name.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::NAMED
            .iter()
            .find(|(known, _)| *known == name)
            .map(|&(_, mode)| mode)
    }
}

/// Configuration for one output's VRR flicker stability policy.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct StabilityConfig {
    /// Policy mode; [`FlickerPolicyMode::Off`] by default.
    pub mode: FlickerPolicyMode,
    /// Frame-to-frame interval delta threshold that counts as an unstable swing.
    pub swing_threshold: Duration,
    /// Consecutive unstable intervals required to engage mitigation.
    pub enter_unstable_frames: u8,
    /// Consecutive stable intervals required (after `min_dwell`) to release mitigation.
    pub exit_stable_frames: u8,
    /// Minimum duration mitigation stays engaged once activated.
    pub min_dwell: Duration,
    /// Maximum downward interval reduction per frame when [`FlickerPolicyMode::Clamp`] is
    /// active.
    pub max_slew: Duration,
    /// Frequency band around `min_hz` (in millihertz) where crossings count as boundary
    /// oscillation.
    pub boundary_band_mhz: u32,
}

impl Default for StabilityConfig {
    fn default() -> Self {
        Self {
            mode: FlickerPolicyMode::Off,
            swing_threshold: DEFAULT_SWING_THRESHOLD,
            enter_unstable_frames: DEFAULT_ENTER_UNSTABLE_FRAMES,
            exit_stable_frames: DEFAULT_EXIT_STABLE_FRAMES,
            min_dwell: DEFAULT_MIN_DWELL,
            max_slew: DEFAULT_MAX_SLEW,
            boundary_band_mhz: DEFAULT_BOUNDARY_BAND_MHZ,
        }
    }
}

/// Diagnostic reason for the current stability state.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum StabilityReason {
    /// Flicker mitigation is disabled (`mode = off`).
    Disabled,
    /// Cadence is currently stable.
    Stable,
    /// Sustained large frame-to-frame interval swings triggered mitigation.
    IntervalSwing,
    /// Repeated crossings of the VRR lower boundary triggered mitigation.
    BoundaryOscillation,
    /// `HoldFixed` wanted to suppress VRR, but the display needs a modeset to switch VRR.
    ModesetBlocked,
}

impl StabilityReason {
    /// Stable diagnostic identifier.
    pub fn name(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Stable => "stable",
            Self::IntervalSwing => "interval_swing",
            Self::BoundaryOscillation => "boundary_oscillation",
            Self::ModesetBlocked => "modeset_blocked",
        }
    }
}

/// Current stability diagnostic snapshot for an output.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct StabilityStatus {
    /// Configured mitigation mode.
    pub mode: FlickerPolicyMode,
    /// Whether mitigation is currently active.
    pub active: bool,
    /// Diagnostic reason for the current state.
    pub reason: StabilityReason,
    /// Cumulative number of times mitigation engaged.
    pub activations: u64,
    /// Active slew-clamped minimum frame interval (`Clamp` mode only).
    pub clamped_interval: Option<Duration>,
    /// Whether fixed refresh is currently requested (`HoldFixed` mode without modeset).
    pub suppress_vrr: bool,
}

/// Pure per-output VRR flicker stability controller.
#[derive(Clone, Debug)]
pub struct StabilityController {
    config: StabilityConfig,
    prev_interval: Option<Duration>,
    prev_below_min: Option<bool>,
    unstable_streak: u8,
    stable_streak: u8,
    active_since: Option<MonoTime>,
    last_release: Option<MonoTime>,
    dwell: Duration,
    active_reason: Option<StabilityReason>,
    activations: u64,
    clamped_interval: Option<Duration>,
}

impl Default for StabilityController {
    fn default() -> Self {
        Self::new(StabilityConfig::default())
    }
}

impl StabilityController {
    /// Creates a stability controller with `config`.
    pub fn new(config: StabilityConfig) -> Self {
        Self {
            config: sanitize_config(config),
            prev_interval: None,
            prev_below_min: None,
            unstable_streak: 0,
            stable_streak: 0,
            active_since: None,
            last_release: None,
            dwell: config.min_dwell,
            active_reason: None,
            activations: 0,
            clamped_interval: None,
        }
    }

    /// Updates configuration; switching to `Off` resets transient state.
    pub fn set_config(&mut self, config: StabilityConfig) {
        let config = sanitize_config(config);
        if self.config != config {
            self.config = config;
            self.reset();
        }
    }

    /// Current configuration.
    pub fn config(&self) -> StabilityConfig {
        self.config
    }

    /// Feeds one measured fresh scene interval at `now` on the output's current grid.
    pub fn record_fresh_interval(
        &mut self,
        interval: Duration,
        now: MonoTime,
        range: Option<VrrRangeHz>,
        grid: Grid,
        can_toggle_without_modeset: bool,
    ) {
        if self.config.mode == FlickerPolicyMode::Off
            || (self.config.mode == FlickerPolicyMode::HoldFixed && !can_toggle_without_modeset)
        {
            self.reset();
            return;
        }
        let Some(range) = range.filter(|r| r.is_valid()) else {
            self.reset();
            return;
        };

        let (threshold, boundary) = match grid {
            Grid::Variable { .. } => (
                self.config.swing_threshold,
                self.boundary_crossing(interval, range),
            ),
            Grid::Fixed { refresh, .. } => {
                self.prev_below_min = None;
                if !self.suppress_vrr(can_toggle_without_modeset) {
                    self.refresh_changed();
                    return;
                }
                // A steady stream can alternate between adjacent numbers of fixed vblanks.
                (self.config.swing_threshold.saturating_add(refresh), false)
            }
        };
        let swing = self
            .prev_interval
            .is_some_and(|prev| prev.abs_diff(interval) > threshold);
        let trigger = if boundary {
            Some(StabilityReason::BoundaryOscillation)
        } else if swing {
            Some(StabilityReason::IntervalSwing)
        } else {
            None
        };

        if let Some(reason) = trigger {
            self.stable_streak = 0;
            self.unstable_streak = self.unstable_streak.saturating_add(1);
            if self.active_since.is_none()
                && self.unstable_streak >= self.config.enter_unstable_frames
            {
                let base = self.config.min_dwell;
                self.dwell = if self
                    .last_release
                    .take()
                    .is_some_and(|released| now.saturating_duration_since(released) <= base)
                {
                    self.dwell.saturating_mul(2).min(base.saturating_mul(8))
                } else {
                    base
                };
                self.active_since = Some(now);
                self.active_reason = Some(reason);
                self.activations = self.activations.saturating_add(1);
            } else if self.active_since.is_some() {
                self.active_reason = Some(reason);
            }
        } else {
            self.unstable_streak = 0;
            if let Some(since) = self.active_since {
                if now.saturating_duration_since(since) >= self.dwell {
                    self.stable_streak = self.stable_streak.saturating_add(1);
                    if self.stable_streak >= self.config.exit_stable_frames {
                        if self.config.mode == FlickerPolicyMode::HoldFixed {
                            self.last_release = Some(now);
                        }
                        self.active_since = None;
                        self.active_reason = None;
                        self.stable_streak = 0;
                        self.clamped_interval = None;
                    }
                } else {
                    self.stable_streak = 0;
                }
            }
        }

        // Update slew-clamped minimum interval in Clamp mode.
        if self.active_since.is_some() && self.config.mode == FlickerPolicyMode::Clamp {
            if let (Some(shortest), Some(longest)) =
                (range.shortest_interval(), range.longest_interval())
            {
                let base = interval.min(longest);
                let next_floor = base.saturating_sub(self.config.max_slew);
                self.clamped_interval = (next_floor > shortest).then_some(next_floor);
            } else {
                self.clamped_interval = None;
            }
        } else {
            self.clamped_interval = None;
        }

        self.prev_interval = Some(interval);
    }

    /// Returns the slew-clamped minimum interval in [`FlickerPolicyMode::Clamp`] while active
    /// and VRR is applied; `None` otherwise.
    pub fn clamped_min_interval(
        &self,
        range: Option<VrrRangeHz>,
        vrr_applied: bool,
    ) -> Option<Duration> {
        if !vrr_applied
            || self.config.mode != FlickerPolicyMode::Clamp
            || self.active_since.is_none()
        {
            return None;
        }
        let range = range.filter(|r| r.is_valid())?;
        let shortest = range.shortest_interval()?;
        let longest = range.longest_interval()?;
        self.clamped_interval
            .map(|d| d.clamp(shortest, longest))
            .filter(|&d| d > shortest)
    }

    /// Whether [`FlickerPolicyMode::HoldFixed`] asks the VRR policy to temporarily hold fixed
    /// refresh. Always `false` when toggling VRR would require a modeset.
    pub fn suppress_vrr(&self, can_toggle_without_modeset: bool) -> bool {
        self.config.mode == FlickerPolicyMode::HoldFixed
            && self.active_since.is_some()
            && can_toggle_without_modeset
    }

    /// Diagnostic snapshot of the stability controller.
    pub fn status(&self, can_toggle_without_modeset: bool) -> StabilityStatus {
        if self.config.mode == FlickerPolicyMode::Off {
            return StabilityStatus {
                mode: FlickerPolicyMode::Off,
                active: false,
                reason: StabilityReason::Disabled,
                activations: self.activations,
                clamped_interval: None,
                suppress_vrr: false,
            };
        }
        let active = self.active_since.is_some();
        let suppress = self.suppress_vrr(can_toggle_without_modeset);
        let reason =
            if self.config.mode == FlickerPolicyMode::HoldFixed && !can_toggle_without_modeset {
                StabilityReason::ModesetBlocked
            } else if !active {
                StabilityReason::Stable
            } else {
                self.active_reason.unwrap_or(StabilityReason::IntervalSwing)
            };
        StabilityStatus {
            mode: self.config.mode,
            active: active
                && !(self.config.mode == FlickerPolicyMode::HoldFixed
                    && !can_toggle_without_modeset),
            reason,
            activations: self.activations,
            clamped_interval: (self.config.mode == FlickerPolicyMode::Clamp && active)
                .then_some(self.clamped_interval)
                .flatten(),
            suppress_vrr: suppress,
        }
    }

    /// Drop samples across VRR transitions or cadence gaps. Keep pending and active
    /// fixed holds and their time-limited re-entry history. Reset other modes.
    pub fn refresh_changed(&mut self) {
        if self.config.mode != FlickerPolicyMode::HoldFixed {
            self.reset();
            return;
        }
        self.prev_interval = None;
        self.prev_below_min = None;
        self.unstable_streak = 0;
        self.stable_streak = 0;
    }

    /// Resets transient stability state across mode, focus, or pause transitions
    /// (retains cumulative activation count).
    pub fn reset(&mut self) {
        self.prev_interval = None;
        self.prev_below_min = None;
        self.unstable_streak = 0;
        self.stable_streak = 0;
        self.active_since = None;
        self.last_release = None;
        self.dwell = self.config.min_dwell;
        self.active_reason = None;
        self.clamped_interval = None;
    }

    fn boundary_crossing(&mut self, interval: Duration, range: VrrRangeHz) -> bool {
        let Some(longest) = range.longest_interval() else {
            return false;
        };
        let high_band_mhz = range
            .min_mhz()
            .saturating_add(self.config.boundary_band_mhz);
        let low_band_mhz = range
            .min_mhz()
            .saturating_sub(self.config.boundary_band_mhz)
            .max(1_000);
        let high_iv = mhz_to_interval(high_band_mhz).unwrap_or(longest);
        let low_iv = mhz_to_interval(low_band_mhz).unwrap_or(longest);
        let in_band = |iv: Duration| iv >= high_iv && iv <= low_iv;
        let below_min = interval > longest;
        let straddles = self.prev_below_min.is_some_and(|prev| prev != below_min)
            && (in_band(interval) || self.prev_interval.is_some_and(in_band));
        self.prev_below_min = Some(below_min);
        straddles
    }
}

fn sanitize_config(mut cfg: StabilityConfig) -> StabilityConfig {
    cfg.enter_unstable_frames = cfg.enter_unstable_frames.max(1);
    cfg.exit_stable_frames = cfg.exit_stable_frames.max(1);
    cfg
}
