// SPDX-License-Identifier: GPL-3.0-or-later
//! `[vrr]` (m5a-plan 4.6, V3, V4; ADR-028 decisions 16 and 17): the windows whose focus turns
//! an output's on-demand VRR on or off (`[[vrr.rule]]`), and the longest a moving cursor waits
//! for a flip while VRR runs.

use std::time::Duration;

use garde::Validate;
use koke_timing::{
    DEFAULT_ACTIVE_WINDOW, DEFAULT_BOUNDARY_BAND_MHZ, DEFAULT_ENTER_HYSTERESIS_FRAMES,
    DEFAULT_ENTER_UNSTABLE_FRAMES, DEFAULT_EXIT_MARGIN_MHZ, DEFAULT_EXIT_STABLE_FRAMES,
    DEFAULT_HEADROOM_MHZ, DEFAULT_HYSTERESIS, DEFAULT_MAX_REPEATS_PER_FRAME, DEFAULT_MAX_SLEW,
    DEFAULT_MIN_DWELL, DEFAULT_SWING_THRESHOLD,
};

use serde::Deserialize;

use super::{Problem, validate_section};

/// Policy for immediate (async) page flips while VRR is active on an output that
/// opts into tearing.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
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
    /// App ID patterns that request tearing on behalf of matching clients.
    pub(crate) force_tearing_for: Vec<NamePattern>,
    /// Global tuning defaults for opt-in per-output VRR pacing controls.
    pub(crate) pacing: VrrPacingTuning,
}

/// What a `[[vrr.rule]]` asks of the VRR of a window's output while it has the focus.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "lowercase")]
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
    /// Whether any app ID patterns can request tearing.
    pub(crate) fn has_tearing_overrides(&self) -> bool {
        !self.force_tearing_for.is_empty()
    }

    /// Whether a nonempty app ID matches a tearing override.
    pub(crate) fn forces_tearing(&self, app_id: &str) -> bool {
        !app_id.is_empty()
            && self
                .force_tearing_for
                .iter()
                .any(|pattern| pattern.matches(app_id))
    }

    /// What the first rule for a window of `app_id` and `title` asks, if one is.
    pub(crate) fn rule_for(&self, app_id: &str, title: &str) -> Option<RuleVrr> {
        self.rules
            .iter()
            .find(|rule| rule.matches(app_id, title))
            .map(|rule| rule.vrr)
    }
}

/// Variable refresh rate policy and pacing defaults for outputs that opt in.
#[derive(Default, Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(rename = "VrrSettings"))]
#[serde(deny_unknown_fields)]
pub(super) struct Settings {
    /// Focus rules, in order. The first matching rule wins.
    #[serde(default)]
    #[garde(dive)]
    #[serde(deserialize_with = "super::wire::tables")]
    rule: Vec<VrrRuleSettings>,
    /// Maximum wait for a cursor-only flip in milliseconds. Defaults to the VRR range limit.
    #[garde(range(min = 1, max = 1000))]
    cursor_max_interval_ms: Option<u64>,
    /// When to allow immediate flips on outputs that permit tearing.
    #[serde(default)]
    #[garde(skip)]
    #[cfg_attr(test, schemars(extend("default" = "above-ceiling")))]
    immediate: VrrImmediatePolicy,
    /// Request tearing for matching app IDs. Patterns match the whole ID case-sensitively.
    /// An asterisk matches any sequence of characters. Empty app IDs never match.
    #[serde(default)]
    #[garde(inner(length(min = 1), custom(reject_nul)))]
    #[cfg_attr(test, schemars(inner(pattern(r"^[^\u0000]+$"))))]
    force_tearing_for: Vec<String>,
    /// Limiter headroom below the maximum refresh rate in Hz.
    #[garde(range(min = 0.0, max = 60.0), custom(reject_nan))]
    limiter_headroom_hz: Option<f64>,
    /// Limiter boundary hysteresis in microseconds.
    #[garde(range(max = 50_000))]
    limiter_hysteresis_us: Option<u64>,
    /// Maximum software low-framerate compensation repeats per fresh frame.
    #[garde(range(min = 1, max = 4))]
    lfc_max_repeats: Option<u8>,
    /// How long a fresh frame may be repeated in milliseconds.
    #[garde(range(min = 50, max = 1000))]
    lfc_active_window_ms: Option<u64>,
    /// Consecutive intervals below the minimum refresh rate before starting repeats.
    #[garde(range(min = 1, max = 10))]
    lfc_enter_frames: Option<u8>,
    /// Margin above the minimum refresh rate to stop repeats in Hz.
    #[garde(range(min = 0.0, max = 20.0), custom(reject_nan))]
    lfc_exit_margin_hz: Option<f64>,
    /// Guard against duplicating repeats performed by the driver.
    #[garde(skip)]
    lfc_driver_guard: Option<bool>,
    /// Frame interval swing that counts as unstable in microseconds.
    #[garde(range(min = 500, max = 50_000))]
    stability_swing_threshold_us: Option<u64>,
    /// Consecutive unstable intervals before engaging flicker mitigation.
    #[garde(range(min = 1, max = 20))]
    stability_enter_frames: Option<u8>,
    /// Consecutive stable intervals after the minimum dwell before releasing mitigation.
    #[garde(range(min = 1, max = 60))]
    stability_exit_frames: Option<u8>,
    /// Minimum dwell in flicker mitigation in milliseconds.
    #[garde(range(min = 50, max = 10_000))]
    stability_min_dwell_ms: Option<u64>,
    /// Maximum reduction in frame interval per frame in clamp mode, in microseconds.
    #[garde(range(min = 100, max = 20_000))]
    stability_max_slew_us: Option<u64>,
    /// Band around the minimum refresh rate that counts as boundary oscillation in Hz.
    #[garde(range(min = 0.0, max = 20.0), custom(reject_nan))]
    stability_boundary_band_hz: Option<f64>,
}

#[derive(Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
// Forbid the absence of both matchers so diagnostics point to the rule itself.
#[cfg_attr(test, schemars(extend("not" = {"properties": {"app_id": false, "title": false}})))]
#[serde(deny_unknown_fields)]
#[garde(custom(VrrRuleSettings::require_pattern))]
struct VrrRuleSettings {
    /// Match the entire app ID. An asterisk matches any sequence of characters.
    #[garde(length(min = 1), inner(custom(reject_nul)))]
    #[cfg_attr(test, schemars(extend("pattern" = r"^[^\u0000]+$")))]
    app_id: Option<String>,
    /// Match the entire window title. An asterisk matches any sequence of characters.
    #[garde(length(min = 1), inner(custom(reject_nul)))]
    #[cfg_attr(test, schemars(extend("pattern" = r"^[^\u0000]+$")))]
    title: Option<String>,
    /// Enable or disable VRR while a matching window has focus.
    #[garde(skip)]
    vrr: RuleVrr,
}

impl VrrRuleSettings {
    fn require_pattern(&self, _: &()) -> garde::Result {
        if self.app_id.is_none() && self.title.is_none() {
            return Err(garde::Error::new(
                "a rule needs app_id or title (it would be for every window)",
            ));
        }
        Ok(())
    }
}

/// A pattern with a NUL matches no name a client can say.
pub(super) fn reject_nul(pattern: &str, _: &()) -> garde::Result {
    if pattern.contains('\0') {
        return Err(garde::Error::new("a NUL character cannot be used"));
    }
    Ok(())
}

// NaN compares neither above nor below garde's range bounds.
fn reject_nan(value: &Option<f64>, _: &()) -> garde::Result {
    if value.is_some_and(f64::is_nan) {
        return Err(garde::Error::new("expected a finite number"));
    }
    Ok(())
}

fn millihertz(hz: f64) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "validated finite non-negative Hz within 0..=60"
    )]
    let mhz = (hz * 1000.0).round() as u32;
    mhz
}

impl Settings {
    pub(super) fn into_config(self, problems: &mut Vec<Problem>) -> VrrConfig {
        if !validate_section("vrr", &self, problems) {
            return VrrConfig::default();
        }
        let d = VrrPacingTuning::default();
        let pacing = VrrPacingTuning {
            limiter_headroom_mhz: self
                .limiter_headroom_hz
                .map_or(d.limiter_headroom_mhz, millihertz),
            limiter_hysteresis: self
                .limiter_hysteresis_us
                .map_or(d.limiter_hysteresis, Duration::from_micros),
            lfc_max_repeats: self.lfc_max_repeats.unwrap_or(d.lfc_max_repeats),
            lfc_active_window: self
                .lfc_active_window_ms
                .map_or(d.lfc_active_window, Duration::from_millis),
            lfc_enter_frames: self.lfc_enter_frames.unwrap_or(d.lfc_enter_frames),
            lfc_exit_margin_mhz: self
                .lfc_exit_margin_hz
                .map_or(d.lfc_exit_margin_mhz, millihertz),
            lfc_driver_guard: self.lfc_driver_guard.unwrap_or(d.lfc_driver_guard),
            stability_swing_threshold: self
                .stability_swing_threshold_us
                .map_or(d.stability_swing_threshold, Duration::from_micros),
            stability_enter_frames: self
                .stability_enter_frames
                .unwrap_or(d.stability_enter_frames),
            stability_exit_frames: self
                .stability_exit_frames
                .unwrap_or(d.stability_exit_frames),
            stability_min_dwell: self
                .stability_min_dwell_ms
                .map_or(d.stability_min_dwell, Duration::from_millis),
            stability_max_slew: self
                .stability_max_slew_us
                .map_or(d.stability_max_slew, Duration::from_micros),
            stability_boundary_band_mhz: self
                .stability_boundary_band_hz
                .map_or(d.stability_boundary_band_mhz, millihertz),
        };
        VrrConfig {
            rules: self
                .rule
                .into_iter()
                .map(|rule| VrrRule {
                    app_id: rule.app_id.map(NamePattern::new),
                    title: rule.title.map(NamePattern::new),
                    vrr: rule.vrr,
                })
                .collect(),
            cursor_max_interval: self.cursor_max_interval_ms.map(Duration::from_millis),
            immediate: self.immediate,
            force_tearing_for: self
                .force_tearing_for
                .into_iter()
                .map(NamePattern::new)
                .collect(),
            pacing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_rule_matcher_stays_a_single_problem_alongside_serde_errors() {
        use super::super::{ConfigError, parse};

        let Err(ConfigError::Invalid(problems)) = parse(
            r#"
            [[vrr.rule]]
            vrr = "on"
            [[vrr.rule]]
            app_id = "mpv"
            vrr = "invalid"
            "#,
        ) else {
            panic!("expected invalid VRR rules");
        };
        assert_eq!(
            problems.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(),
            ["vrr.rule[0]", "vrr.rule[1].vrr"]
        );
    }

    #[test]
    fn rule_and_pacing_problems_keep_their_paths() {
        let settings: Settings = toml::from_str(
            r#"
            limiter_headroom_hz = nan
            stability_boundary_band_hz = -inf
            lfc_max_repeats = 5
            [[rule]]
            title = "a\u0000b"
            app_id = ""
            vrr = "off"
            [[rule]]
            vrr = "on"
            "#,
        )
        .unwrap();
        let mut problems = Vec::new();
        assert_eq!(settings.into_config(&mut problems), VrrConfig::default());
        let mut paths: Vec<_> = problems.iter().map(|p| p.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(
            paths,
            [
                "vrr.lfc_max_repeats",
                "vrr.limiter_headroom_hz",
                "vrr.rule[0].app_id",
                "vrr.rule[0].title",
                "vrr.rule[1]",
                "vrr.stability_boundary_band_hz",
            ]
        );
    }

    #[test]
    fn pacing_converts_units_and_keeps_unspecified_defaults() {
        let settings: Settings = toml::from_str(
            "lfc_exit_margin_hz = 1.2346\nstability_boundary_band_hz = 20\nstability_max_slew_us = 100",
        ).unwrap();
        let mut problems = Vec::new();
        assert_eq!(
            settings.into_config(&mut problems).pacing,
            VrrPacingTuning {
                lfc_exit_margin_mhz: 1235,
                stability_boundary_band_mhz: 20_000,
                stability_max_slew: Duration::from_micros(100),
                ..VrrPacingTuning::default()
            }
        );
        assert!(problems.is_empty());
    }
}
