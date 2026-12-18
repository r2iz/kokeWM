// SPDX-License-Identifier: GPL-3.0-or-later
//! Opt-in desktop gestures, keyed by motion and finger count.
use super::{Problem, wire};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum Gesture {
    SwipeLeft,
    SwipeRight,
    SwipeUp,
    SwipeDown,
    PinchIn,
    PinchOut,
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum Action {
    PreviousGroup,
    NextGroup,
    Expo,
    Cube,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub(crate) struct Binding {
    pub(crate) gesture: Gesture,
    pub(crate) fingers: u32,
    pub(crate) action: Action,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Gestures {
    #[serde(deserialize_with = "wire::tables")]
    pub(crate) bindings: Vec<Binding>,
    pub(crate) distance: u16,
    pub(crate) inertia_ms: u16,
    pub(crate) scroll_factor: f64,
}

impl Default for Gestures {
    fn default() -> Self {
        Self {
            bindings: Vec::new(),
            distance: 240,
            inertia_ms: 90,
            scroll_factor: 1.0,
        }
    }
}

impl Gestures {
    pub(super) fn validate(&self, problems: &mut Vec<Problem>) {
        let mut invalid = |key: &str, message: &str| {
            problems.push(Problem {
                path: format!("input.gestures.{key}"),
                message: message.into(),
            })
        };
        if !(40..=2000).contains(&self.distance) {
            invalid("distance", "expected 40 to 2000 logical pixels");
        }
        if self.inertia_ms > 300 {
            invalid("inertia_ms", "expected 0 to 300 ms");
        }
        if !(0.1..=10.0).contains(&self.scroll_factor) {
            invalid("scroll_factor", "expected 0.1 to 10");
        }
        let mut seen = std::collections::HashSet::new();
        for (i, b) in self.bindings.iter().enumerate() {
            let min = match b.gesture {
                Gesture::PinchIn | Gesture::PinchOut => 2,
                _ => 3,
            };
            if !(min..=10).contains(&b.fingers) {
                invalid(
                    &format!("bindings[{i}].fingers"),
                    &format!("expected {min} to 10 fingers"),
                );
            }
            if !seen.insert((b.gesture, b.fingers)) {
                invalid(
                    &format!("bindings[{i}]"),
                    "duplicate gesture and finger count",
                );
            }
            if b.gesture == Gesture::Hold && b.action == Action::Cube {
                invalid(
                    &format!("bindings[{i}].action"),
                    "cube needs a swipe or pinch",
                );
            }
        }
    }
}
