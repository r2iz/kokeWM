// SPDX-License-Identifier: GPL-3.0-or-later
//! `[animations]`: how the changes that no rule of the policy animates go (m4-plan 4.6's
//! last column, E1–E4): Wayfire's values in the user's configuration by default.
//!
//! Each key is `"none"` (at once) or a table of an `effect` (for the windows' changes),
//! `duration_ms` (0 to 10000) and a `curve` (`"linear"`, `"circle"` or `"sigmoid"`, as
//! Wayfire names its easings).

use std::time::Duration;

use toml::Value;

use super::read::{Section, expected, integer, word};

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

    pub(super) fn read(s: &mut Section<'_>) -> Self {
        use AnimationEffect::{Fade, Slide, Squeezimize, Zap, Zoom};
        let d = Self::default();
        Self {
            open: window(s, "open", &[Fade, Zoom]).unwrap_or(d.open),
            close: window(s, "close", &[Fade, Zoom, Zap]).unwrap_or(d.close),
            minimize: window(s, "minimize", &[Fade, Zoom, Squeezimize]).unwrap_or(d.minimize),
            group_switch: window(s, "group_switch", &[Fade, Slide]).unwrap_or(d.group_switch),
            layer_fade: fade(s, "layer_fade").unwrap_or(d.layer_fade),
            startup: fade(s, "startup").unwrap_or(d.startup),
        }
    }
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

impl AnimationEffect {
    const NAMES: [(&'static str, Self); 5] = [
        ("fade", Self::Fade),
        ("zoom", Self::Zoom),
        ("zap", Self::Zap),
        ("squeezimize", Self::Squeezimize),
        ("slide", Self::Slide),
    ];

    fn name(self) -> &'static str {
        Self::NAMES
            .iter()
            .find(|(_, effect)| *effect == self)
            .map_or("", |(name, _)| name)
    }
}

/// Wayfire's easings.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Easing {
    Linear,
    Circle,
    Sigmoid,
}

/// The value of window change `key`, whose effect is one of `allowed`: `None` if absent or
/// unusable (a problem then), `Some(None)` for `"none"`.
fn window(
    s: &mut Section<'_>,
    key: &str,
    allowed: &[AnimationEffect],
) -> Option<Option<WindowAnimation>> {
    either(s, key, |t| {
        let effect = required(t, "effect", |value| {
            let effect = word(&AnimationEffect::NAMES)(value)?;
            if allowed.contains(&effect) {
                Ok(effect)
            } else {
                let names: Vec<String> =
                    allowed.iter().map(|e| format!("{:?}", e.name())).collect();
                Err(format!(
                    "{:?} is not one of {}",
                    effect.name(),
                    names.join(", ")
                ))
            }
        });
        let timing = timing(t);
        Some(WindowAnimation {
            effect: effect?,
            timing: timing?,
        })
    })
}

/// The value of fade `key` (no effect: it fades): as [`window`] reads one.
fn fade(s: &mut Section<'_>, key: &str) -> Option<Option<Timing>> {
    either(s, key, timing)
}

/// `"none"`, or a table read by `read`.
fn either<'a, T>(
    s: &mut Section<'a>,
    key: &str,
    read: impl FnOnce(&mut Section<'a>) -> Option<T>,
) -> Option<Option<T>> {
    match s.get(key, Ok::<&'a Value, String>)? {
        Value::String(none) if none == "none" => Some(None),
        Value::Table(table) => s.table_at(key, table, read).map(Some),
        other => {
            s.problem_at(key, expected("\"none\" or a table", other));
            None
        }
    }
}

/// `duration_ms` and `curve`, both required.
pub(super) fn timing(t: &mut Section<'_>) -> Option<Timing> {
    let duration = required(t, "duration_ms", integer(0..=MAX_DURATION_MS));
    let curve = required(
        t,
        "curve",
        word(&[
            ("linear", Easing::Linear),
            ("circle", Easing::Circle),
            ("sigmoid", Easing::Sigmoid),
        ]),
    );
    Some(Timing {
        duration: Duration::from_millis(duration?),
        curve: curve?,
    })
}

/// The value of `key` read by `read`, a problem if it is missing.
fn required<'a, T>(
    t: &mut Section<'a>,
    key: &str,
    read: impl FnOnce(&'a Value) -> Result<T, String>,
) -> Option<T> {
    if !t.has(key) {
        t.problem_at(key, "missing");
        return None;
    }
    t.get(key, read)
}
