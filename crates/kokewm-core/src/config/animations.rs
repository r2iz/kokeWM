// SPDX-License-Identifier: GPL-3.0-or-later
//! `[animations]`: how the changes that no rule of the policy animates go (m4-plan 4.6's
//! last column, E1–E4): Wayfire's values in the user's configuration by default.
//!
//! Each key is `"none"` (at once) or a table of an `effect` (for the windows' changes),
//! `duration_ms` (0 to 10000) and a `curve` (`"linear"`, `"circle"` or `"sigmoid"`, as
//! Wayfire names its easings).

use std::time::Duration;

use garde::Validate;
use serde::Deserialize;

use super::{Problem, validate_section};

/// The longest animation the configuration takes.
const MAX_DURATION_MS: u64 = 10_000;

/// `[animations]`; `None` for a key: at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AnimationsConfig {
    /// A window opens (`open`).
    pub(crate) open: Option<WindowAnimation>,
    /// A window closes (`close`).
    pub(crate) close: Option<WindowAnimation>,
    /// A window is minimized or restored (`minimize`).
    pub(crate) minimize: Option<WindowAnimation>,
    /// An output switches its group (`group_switch`).
    pub(crate) group_switch: Option<WindowAnimation>,
    /// A panel of layer-shell's overlay layer maps or unmaps: it fades (`layer_fade`).
    pub(crate) layer_fade: Option<Timing>,
    /// kokeWM starts: the outputs fade in from black (`startup`).
    pub(crate) startup: Option<Timing>,
}

impl Default for AnimationsConfig {
    /// Wayfire's values in the user's configuration (m3-plan 13.1): open zoom 400 ms circle,
    /// close zap 250 ms linear, minimize squeezimize 500 ms sigmoid, group switch slide
    /// 300 ms circle, the overlay layer's fade 250 ms circle, the start 600 ms linear.
    fn default() -> Self {
        let timing = |ms, curve| Timing {
            duration: Duration::from_millis(ms),
            curve,
        };
        let window = |effect, ms, curve| {
            Some(WindowAnimation {
                effect,
                timing: timing(ms, curve),
            })
        };
        Self {
            open: window(AnimationEffect::Zoom, 400, Easing::Circle),
            close: window(AnimationEffect::Zap, 250, Easing::Linear),
            minimize: window(AnimationEffect::Squeezimize, 500, Easing::Sigmoid),
            group_switch: window(AnimationEffect::Slide, 300, Easing::Circle),
            layer_fade: Some(timing(250, Easing::Circle)),
            startup: Some(timing(600, Easing::Linear)),
        }
    }
}

impl AnimationsConfig {
    /// Whether every change is at once: the user wants no animation.
    pub(crate) fn is_at_once(&self) -> bool {
        let Self {
            open,
            close,
            minimize,
            group_switch,
            layer_fade,
            startup,
        } = self;
        let windows = [open, close, minimize, group_switch];
        windows.iter().all(|w| w.is_none()) && layer_fade.is_none() && startup.is_none()
    }

    /// Every change at once.
    #[cfg(test)]
    pub(crate) const AT_ONCE: Self = Self {
        open: None,
        close: None,
        minimize: None,
        group_switch: None,
        layer_fade: None,
        startup: None,
    };
}

/// How a window's change animates.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct WindowAnimation {
    pub(crate) effect: AnimationEffect,
    pub(crate) timing: Timing,
}

/// How long an animation takes, and how its progress goes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Timing {
    pub(crate) duration: Duration,
    pub(crate) curve: Easing,
}

/// An effect of `[animations]`, by Wayfire's name.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum AnimationEffect {
    Fade,
    Zoom,
    Zap,
    Squeezimize,
    Slide,
}

/// Wayfire's easings.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "lowercase")]
pub(crate) enum Easing {
    Linear,
    Circle,
    Sigmoid,
}

/// Animation overrides. Set an entry to "none" for an immediate change.
#[derive(Default, Deserialize)]
#[cfg_attr(
    test,
    derive(schemars::JsonSchema),
    schemars(rename = "AnimationsSettings")
)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    /// Window opening animation.
    open: Animation<WindowSettings<OpenEffect>>,
    /// Window closing animation.
    close: Animation<WindowSettings<CloseEffect>>,
    /// Window minimization and restoration animation.
    minimize: Animation<WindowSettings<MinimizeEffect>>,
    /// Animation when an output switches groups.
    group_switch: Animation<WindowSettings<GroupSwitchEffect>>,
    /// Fade when a layer-shell overlay appears or disappears.
    layer_fade: Animation<TimingSettings>,
    /// Fade from black on startup.
    startup: Animation<TimingSettings>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "lowercase")]
enum DisabledAnimation {
    None,
}

#[derive(Default, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(untagged)]
enum Animation<T> {
    #[default]
    #[serde(skip)]
    Inherit,
    Disabled(DisabledAnimation),
    Enabled(
        #[serde(
            deserialize_with = "super::wire::table",
            bound(deserialize = "T: Deserialize<'de>")
        )]
        T,
    ),
}

impl<T: Validate<Context = ()>> Animation<T> {
    fn resolve<U>(
        self,
        path: &str,
        default: Option<U>,
        problems: &mut Vec<Problem>,
        convert: impl FnOnce(T) -> U,
    ) -> Option<U> {
        match self {
            Self::Inherit => default,
            Self::Disabled(_) => None,
            Self::Enabled(value) if validate_section(path, &value, problems) => {
                Some(convert(value))
            }
            Self::Enabled(_) => default,
        }
    }
}

#[derive(Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
struct WindowSettings<E> {
    /// Visual effect for this change.
    #[garde(skip)]
    effect: E,
    /// Duration in milliseconds.
    #[garde(range(max = MAX_DURATION_MS))]
    duration_ms: u64,
    /// Easing curve.
    #[garde(skip)]
    curve: Easing,
}

impl<E> WindowSettings<E> {
    fn window(self, effect: impl FnOnce(E) -> AnimationEffect) -> WindowAnimation {
        WindowAnimation {
            effect: effect(self.effect),
            timing: Timing {
                duration: Duration::from_millis(self.duration_ms),
                curve: self.curve,
            },
        }
    }
}

#[derive(Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub(super) struct TimingSettings {
    /// Duration in milliseconds.
    #[garde(range(max = MAX_DURATION_MS))]
    duration_ms: u64,
    /// Easing curve.
    #[garde(skip)]
    curve: Easing,
}

impl From<TimingSettings> for Timing {
    fn from(value: TimingSettings) -> Self {
        Self {
            duration: Duration::from_millis(value.duration_ms),
            curve: value.curve,
        }
    }
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "lowercase")]
enum OpenEffect {
    Fade,
    Zoom,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "lowercase")]
enum CloseEffect {
    Fade,
    Zoom,
    Zap,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "lowercase")]
enum MinimizeEffect {
    Fade,
    Zoom,
    Squeezimize,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "lowercase")]
enum GroupSwitchEffect {
    Fade,
    Slide,
}

impl Settings {
    pub(super) fn into_config(self, problems: &mut Vec<Problem>) -> AnimationsConfig {
        let d = AnimationsConfig::default();
        AnimationsConfig {
            open: self
                .open
                .resolve("animations.open", d.open, problems, |entry| {
                    entry.window(|e| match e {
                        OpenEffect::Fade => AnimationEffect::Fade,
                        OpenEffect::Zoom => AnimationEffect::Zoom,
                    })
                }),
            close: self
                .close
                .resolve("animations.close", d.close, problems, |entry| {
                    entry.window(|e| match e {
                        CloseEffect::Fade => AnimationEffect::Fade,
                        CloseEffect::Zoom => AnimationEffect::Zoom,
                        CloseEffect::Zap => AnimationEffect::Zap,
                    })
                }),
            minimize: self
                .minimize
                .resolve("animations.minimize", d.minimize, problems, |entry| {
                    entry.window(|e| match e {
                        MinimizeEffect::Fade => AnimationEffect::Fade,
                        MinimizeEffect::Zoom => AnimationEffect::Zoom,
                        MinimizeEffect::Squeezimize => AnimationEffect::Squeezimize,
                    })
                }),
            group_switch: self.group_switch.resolve(
                "animations.group_switch",
                d.group_switch,
                problems,
                |entry| {
                    entry.window(|e| match e {
                        GroupSwitchEffect::Fade => AnimationEffect::Fade,
                        GroupSwitchEffect::Slide => AnimationEffect::Slide,
                    })
                },
            ),
            layer_fade: self.layer_fade.resolve(
                "animations.layer_fade",
                d.layer_fade,
                problems,
                Timing::from,
            ),
            startup: self
                .startup
                .resolve("animations.startup", d.startup, problems, Timing::from),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_and_configured_animations_leave_other_defaults_intact() {
        let settings: Settings = toml::from_str(
            r#"
            minimize = "none"
            startup = { duration_ms = 10000, curve = "sigmoid" }
            [group_switch]
            effect = "slide"
            duration_ms = 0
            curve = "circle"
            "#,
        )
        .unwrap();
        let mut problems = Vec::new();
        assert_eq!(
            settings.into_config(&mut problems),
            AnimationsConfig {
                minimize: None,
                startup: Some(Timing {
                    duration: Duration::from_secs(10),
                    curve: Easing::Sigmoid
                }),
                group_switch: Some(WindowAnimation {
                    effect: AnimationEffect::Slide,
                    timing: Timing {
                        duration: Duration::ZERO,
                        curve: Easing::Circle
                    },
                }),
                ..AnimationsConfig::default()
            }
        );
        assert!(problems.is_empty());
    }

    #[test]
    fn only_a_configuration_with_every_key_none_animates_nothing() {
        assert!(AnimationsConfig::AT_ONCE.is_at_once());
        assert!(!AnimationsConfig::default().is_at_once());
        let layers_only = AnimationsConfig {
            layer_fade: AnimationsConfig::default().layer_fade,
            ..AnimationsConfig::AT_ONCE
        };
        assert!(!layers_only.is_at_once());
    }

    #[test]
    fn durations_are_checked_at_their_table_paths() {
        let settings: Settings = toml::from_str(
            r#"
            open = { effect = "zoom", duration_ms = 10001, curve = "linear" }
            layer_fade = { duration_ms = 10002, curve = "circle" }
            "#,
        )
        .unwrap();
        let mut problems = Vec::new();
        assert_eq!(
            settings.into_config(&mut problems),
            AnimationsConfig::default()
        );
        let mut paths: Vec<_> = problems.iter().map(|p| p.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(
            paths,
            [
                "animations.layer_fade.duration_ms",
                "animations.open.duration_ms"
            ]
        );
    }
}
