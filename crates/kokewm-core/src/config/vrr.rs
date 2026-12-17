// SPDX-License-Identifier: GPL-3.0-or-later
//! `[vrr]` (m5a-plan 4.6, V3, V4; ADR-028 decisions 16 and 17): the windows whose focus turns
//! an output's on-demand VRR on or off (`[[vrr.rule]]`), and the longest a moving cursor waits
//! for a flip while VRR runs.

use std::ops::RangeInclusive;
use std::time::Duration;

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
