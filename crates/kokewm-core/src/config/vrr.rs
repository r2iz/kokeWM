// SPDX-License-Identifier: GPL-3.0-or-later
//! `[vrr]` (m5a-plan 4.6, V3, V4; ADR-028 decisions 16 and 17): the windows whose focus turns
//! an output's on-demand VRR on or off (`[[vrr.rule]]`), and the longest a moving cursor waits
//! for a flip while VRR runs.

use std::ops::RangeInclusive;
use std::time::Duration;

use koke_timing::{
    DEFAULT_ACTIVE_WINDOW, DEFAULT_BOUNDARY_BAND_MHZ, DEFAULT_ENTER_HYSTERESIS_FRAMES,
    DEFAULT_ENTER_UNSTABLE_FRAMES, DEFAULT_EXIT_MARGIN_MHZ, DEFAULT_EXIT_STABLE_FRAMES,
    DEFAULT_HEADROOM_MHZ, DEFAULT_HYSTERESIS, DEFAULT_MAX_REPEATS_PER_FRAME, DEFAULT_MAX_SLEW,
    DEFAULT_MIN_DWELL, DEFAULT_SWING_THRESHOLD,
};

use super::read::{self, Section};

/// Policy for immediate (async) page flips while VRR is active on an output that
/// opts into tearing.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum VrrImmediatePolicy {
    /// Preserve synchronized presentation inside the VRR range and allow immediate
    /// flips only when measured producer cadence exceeds the VRR ceiling.
    #[default]
    AboveCeiling,
    /// Allow immediate flips under VRR whenever output opt-in and surface gates pass.
    Always,
    /// Preserve synchronized VRR presentation and disallow immediate flips while VRR
    /// is applied.
    Never,
}

/// Global tuning defaults under `[vrr]` for opt-in per-output VRR pacing controls.
/// Opt-in switches themselves live per output in `outputs.toml` (all off by default).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct VrrPacingTuning {
    /// Default headroom below effective VRR max refresh, in millihertz (3000 = 3 Hz).
    pub(crate) limiter_headroom_mhz: u32,
    /// Limiter boundary hysteresis.
    pub(crate) limiter_hysteresis: Duration,
    /// Maximum software LFC repeats per fresh frame (1..=4).
    pub(crate) lfc_max_repeats: u8,
    /// Active low-cadence window after a fresh frame during which repeats may occur.
    pub(crate) lfc_active_window: Duration,
    /// Consecutive below-`min_hz` fresh intervals before entering LFC state.
    pub(crate) lfc_enter_frames: u8,
    /// Exit margin above `min_hz` in millihertz.
    pub(crate) lfc_exit_margin_mhz: u32,
    /// Guard software repeats against driver-side LFC duplication.
    pub(crate) lfc_driver_guard: bool,
    /// Frame-to-frame interval swing threshold for flicker stability policy.
    pub(crate) stability_swing_threshold: Duration,
    /// Consecutive unstable intervals before engaging flicker mitigation.
    pub(crate) stability_enter_frames: u8,
    /// Consecutive stable intervals after `min_dwell` before releasing mitigation.
    pub(crate) stability_exit_frames: u8,
    /// Minimum dwell time once flicker mitigation engages.
    pub(crate) stability_min_dwell: Duration,
    /// Maximum downward interval slew step per frame in `clamp` mode.
    pub(crate) stability_max_slew: Duration,
    /// Frequency band around `min_hz` (in millihertz) counted as boundary oscillation.
    pub(crate) stability_boundary_band_mhz: u32,
}

impl Default for VrrPacingTuning {
    fn default() -> Self {
        Self {
            limiter_headroom_mhz: DEFAULT_HEADROOM_MHZ,
            limiter_hysteresis: DEFAULT_HYSTERESIS,
            lfc_max_repeats: DEFAULT_MAX_REPEATS_PER_FRAME,
            lfc_active_window: DEFAULT_ACTIVE_WINDOW,
            lfc_enter_frames: DEFAULT_ENTER_HYSTERESIS_FRAMES,
            lfc_exit_margin_mhz: DEFAULT_EXIT_MARGIN_MHZ,
            lfc_driver_guard: true,
            stability_swing_threshold: DEFAULT_SWING_THRESHOLD,
            stability_enter_frames: DEFAULT_ENTER_UNSTABLE_FRAMES,
            stability_exit_frames: DEFAULT_EXIT_STABLE_FRAMES,
            stability_min_dwell: DEFAULT_MIN_DWELL,
            stability_max_slew: DEFAULT_MAX_SLEW,
            stability_boundary_band_mhz: DEFAULT_BOUNDARY_BAND_MHZ,
        }
    }
}

/// `[vrr]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct VrrConfig {
    /// `[[vrr.rule]]`, in the file's order: the first that matches a window decides.
    pub(crate) rules: Vec<VrrRule>,
    /// `cursor_max_interval_ms` (1 to 1000): the longest a cursor-only update waits for the
    /// next flip while VRR runs (m5a-plan 12 の 6); `None`: the longest interval of the
    /// output's VRR range. The cursor's throttle (m5a-plan V4) reads it.
    pub(crate) cursor_max_interval: Option<Duration>,
    /// `immediate`: `"above-ceiling"` (default), `"always"`, or `"never"`.
    pub(crate) immediate: VrrImmediatePolicy,
    /// Global tuning defaults for opt-in per-output VRR pacing controls.
    pub(crate) pacing: VrrPacingTuning,
}

/// What a `[[vrr.rule]]` asks of the VRR of a window's output while it has the focus.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum RuleVrr {
    /// `vrr = "on"`: VRR while it is shown there.
    On,
    /// `vrr = "off"`: no VRR while it is shown there, even fullscreen.
    Off,
}

/// One `[[vrr.rule]]`: the windows it is for (each pattern it gives matches) and what it asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VrrRule {
    /// `app_id`: a pattern of the whole app_id.
    pub(crate) app_id: Option<NamePattern>,
    /// `title`: a pattern of the whole title.
    pub(crate) title: Option<NamePattern>,
    pub(crate) vrr: RuleVrr,
}

/// A pattern of a whole name: `*` stands for any run of characters (none too), every other
/// character for itself (case matters). `"mpv"` is that app_id alone, `"*Steam*"` any title
/// with `Steam` in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NamePattern(String);

impl NamePattern {
    pub(crate) fn new(pattern: impl Into<String>) -> Self {
        Self(pattern.into())
    }

    /// Whether `name` is matched whole.
    pub(crate) fn matches(&self, name: &str) -> bool {
        let mut parts = self.0.split('*');
        let first = parts.next().unwrap_or("");
        let Some(mut rest) = name.strip_prefix(first) else {
            return false;
        };
        let parts: Vec<&str> = parts.collect();
        let Some((last, middle)) = parts.split_last() else {
            return rest.is_empty();
        };
        for part in middle {
            match rest.find(part) {
                Some(i) => rest = &rest[i + part.len()..],
                None => return false,
            }
        }
        rest.len() >= last.len() && rest.ends_with(last)
    }
}

impl VrrRule {
    /// Whether the rule is for a window of `app_id` and `title`.
    pub(crate) fn matches(&self, app_id: &str, title: &str) -> bool {
        self.app_id.as_ref().is_none_or(|p| p.matches(app_id))
            && self.title.as_ref().is_none_or(|p| p.matches(title))
    }
}

impl VrrConfig {
    /// The cursor's longest waits `cursor_max_interval_ms` takes, in milliseconds.
    const CURSOR_INTERVAL_MS: RangeInclusive<u64> = 1..=1000;

    /// What the first rule for a window of `app_id` and `title` asks, if one is.
    pub(crate) fn rule_for(&self, app_id: &str, title: &str) -> Option<RuleVrr> {
        self.rules
            .iter()
            .find(|rule| rule.matches(app_id, title))
            .map(|rule| rule.vrr)
    }

    pub(super) fn read(s: &mut Section<'_>) -> Self {
        let d = VrrPacingTuning::default();
        let hz_mhz = |range: RangeInclusive<f64>| {
            move |value: &toml::Value| {
                let hz = read::number(range.clone())(value)?;
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "validated finite non-negative Hz within 0..=60"
                )]
                let mhz = (hz * 1000.0).round() as u32;
                Ok(mhz)
            }
        };
        let pacing = VrrPacingTuning {
            limiter_headroom_mhz: s
                .get("limiter_headroom_hz", hz_mhz(0.0..=60.0))
                .unwrap_or(d.limiter_headroom_mhz),
            limiter_hysteresis: s
                .get("limiter_hysteresis_us", read::integer(0..=50_000))
                .map(Duration::from_micros)
                .unwrap_or(d.limiter_hysteresis),
            lfc_max_repeats: s
                .get("lfc_max_repeats", read::integer::<u8>(1..=4))
                .unwrap_or(d.lfc_max_repeats),
            lfc_active_window: s
                .get("lfc_active_window_ms", read::integer::<u64>(50..=1_000))
                .map(Duration::from_millis)
                .unwrap_or(d.lfc_active_window),
            lfc_enter_frames: s
                .get("lfc_enter_frames", read::integer::<u8>(1..=10))
                .unwrap_or(d.lfc_enter_frames),
            lfc_exit_margin_mhz: s
                .get("lfc_exit_margin_hz", hz_mhz(0.0..=20.0))
                .unwrap_or(d.lfc_exit_margin_mhz),
            lfc_driver_guard: s
                .get("lfc_driver_guard", read::boolean)
                .unwrap_or(d.lfc_driver_guard),
            stability_swing_threshold: s
                .get(
                    "stability_swing_threshold_us",
                    read::integer::<u64>(500..=50_000),
                )
                .map(Duration::from_micros)
                .unwrap_or(d.stability_swing_threshold),
            stability_enter_frames: s
                .get("stability_enter_frames", read::integer::<u8>(1..=20))
                .unwrap_or(d.stability_enter_frames),
            stability_exit_frames: s
                .get("stability_exit_frames", read::integer::<u8>(1..=60))
                .unwrap_or(d.stability_exit_frames),
            stability_min_dwell: s
                .get("stability_min_dwell_ms", read::integer::<u64>(50..=10_000))
                .map(Duration::from_millis)
                .unwrap_or(d.stability_min_dwell),
            stability_max_slew: s
                .get("stability_max_slew_us", read::integer::<u64>(100..=20_000))
                .map(Duration::from_micros)
                .unwrap_or(d.stability_max_slew),
            stability_boundary_band_mhz: s
                .get("stability_boundary_band_hz", hz_mhz(0.0..=20.0))
                .unwrap_or(d.stability_boundary_band_mhz),
        };
        Self {
            rules: s
                .tables("rule", VrrRule::read)
                .into_iter()
                .flatten()
                .collect(),
            cursor_max_interval: s
                .get(
                    "cursor_max_interval_ms",
                    read::integer(Self::CURSOR_INTERVAL_MS),
                )
                .map(Duration::from_millis),
            immediate: s
                .get(
                    "immediate",
                    read::word(&[
                        ("above-ceiling", VrrImmediatePolicy::AboveCeiling),
                        ("always", VrrImmediatePolicy::Always),
                        ("never", VrrImmediatePolicy::Never),
                    ]),
                )
                .unwrap_or_default(),
            pacing,
        }
    }
}

impl VrrRule {
    /// One `[[vrr.rule]]`; `None` without a usable `vrr`, or without `app_id` and `title`.
    fn read(s: &mut Section<'_>) -> Option<Self> {
        let pattern = |value: &toml::Value| {
            let text = read::text(value)?;
            if text.is_empty() {
                Err("the pattern is empty".to_owned())
            } else {
                Ok(NamePattern::new(text))
            }
        };
        let app_id = s.get("app_id", pattern);
        let title = s.get("title", pattern);
        if !s.has("app_id") && !s.has("title") {
            s.problem("a rule needs app_id or title (it would be for every window)");
        }
        if !s.has("vrr") {
            s.problem_at("vrr", "missing");
        }
        let vrr = s.get(
            "vrr",
            read::word(&[("on", RuleVrr::On), ("off", RuleVrr::Off)]),
        )?;
        if app_id.is_none() && title.is_none() {
            return None;
        }
        Some(Self { app_id, title, vrr })
    }
}
