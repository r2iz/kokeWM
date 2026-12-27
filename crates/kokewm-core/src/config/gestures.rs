// SPDX-License-Identifier: GPL-3.0-or-later
//! Opt-in desktop gestures, keyed by motion and finger count.

use garde::Validate;
use serde::Deserialize;

use super::bindings::{BindingAction, MAX_VT, valid_command};
use super::{Problem, validate_section, wire};
use crate::input::binding;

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

/// What moves with the fingers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Follow {
    PreviousGroup,
    NextGroup,
    Expo,
    Cube,
}

/// What a gesture does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Follow(Follow),
    /// A key binding's action, once, as the gesture ends beyond half its way.
    Once(binding::Action),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Binding {
    pub(crate) gesture: Gesture,
    pub(crate) fingers: u32,
    pub(crate) action: Action,
    /// It is the desktop's while a client inhibits the shortcuts too.
    pub(crate) when_inhibited: bool,
}

/// `[input.gestures]`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Gestures {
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

/// The actions of `[bindings]` but the switchers, which last while a key is held, and those
/// that follow the fingers.
#[derive(Clone, Copy, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
enum GestureAction {
    PreviousGroup,
    NextGroup,
    Expo,
    Cube,
    Exit,
    ReloadConfig,
    WrotReset,
    WrotResetOne,
    AnnotateClear,
    FisheyeToggle,
}

impl From<GestureAction> for Action {
    fn from(action: GestureAction) -> Self {
        let once = |action: BindingAction| Self::Once(action.action());
        match action {
            GestureAction::PreviousGroup => Self::Follow(Follow::PreviousGroup),
            GestureAction::NextGroup => Self::Follow(Follow::NextGroup),
            GestureAction::Expo => Self::Follow(Follow::Expo),
            GestureAction::Cube => Self::Follow(Follow::Cube),
            GestureAction::Exit => once(BindingAction::Exit),
            GestureAction::ReloadConfig => once(BindingAction::ReloadConfig),
            GestureAction::WrotReset => once(BindingAction::Straighten { all: true }),
            GestureAction::WrotResetOne => once(BindingAction::Straighten { all: false }),
            GestureAction::AnnotateClear => once(BindingAction::ClearAnnotations),
            GestureAction::FisheyeToggle => once(BindingAction::ToggleFisheye),
        }
    }
}

/// A gesture, and what it does: exactly one of spawn, vt and action.
#[derive(Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(extend("oneOf" = [
    {"required": ["spawn"]}, {"required": ["vt"]}, {"required": ["action"]}
])))]
#[cfg_attr(test, schemars(rename = "GestureBinding"))]
#[serde(deny_unknown_fields)]
#[garde(allow_unvalidated)]
struct BindingSettings {
    gesture: Gesture,
    fingers: u32,
    /// Built-in action to invoke. previous-group, next-group, expo and cube follow the fingers;
    /// the others run once, as the fingers lift beyond half the distance.
    action: Option<GestureAction>,
    /// Program and arguments to start, without a shell.
    #[garde(inner(custom(valid_command)))]
    #[cfg_attr(test, schemars(length(min = 1)))]
    spawn: Option<Vec<String>>,
    /// Virtual terminal to switch to.
    #[garde(range(min = 1, max = MAX_VT))]
    vt: Option<u32>,
    /// Take the gesture while a client inhibits shortcuts too.
    #[serde(default)]
    when_inhibited: bool,
}

/// `[input.gestures]` as written.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "Gestures"))]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    #[serde(deserialize_with = "wire::tables")]
    bindings: Vec<BindingSettings>,
    distance: u16,
    inertia_ms: u16,
    scroll_factor: f64,
}

impl Default for Settings {
    fn default() -> Self {
        let d = Gestures::default();
        Self {
            bindings: Vec::new(),
            distance: d.distance,
            inertia_ms: d.inertia_ms,
            scroll_factor: d.scroll_factor,
        }
    }
}

impl BindingSettings {
    /// The binding at `path`, if it is one.
    fn into_binding(self, path: &str, problems: &mut Vec<Problem>) -> Option<Binding> {
        let mut sound = validate_section(path, &self, problems);
        let mut invalid = |key: &str, message: String| {
            sound = false;
            problems.push(Problem {
                path: format!("{path}{key}"),
                message,
            });
        };
        let least = match self.gesture {
            Gesture::PinchIn | Gesture::PinchOut => 2,
            _ => 3,
        };
        if !(least..=10).contains(&self.fingers) {
            invalid(".fingers", format!("expected {least} to 10 fingers"));
        }
        let action = match (self.spawn, self.vt, self.action) {
            (Some(argv), None, None) => Action::Once(BindingAction::Spawn(argv).action()),
            (None, Some(vt), None) => Action::Once(BindingAction::SwitchVt(vt).action()),
            (None, None, Some(action)) => action.into(),
            _ => {
                invalid(
                    "",
                    "a gesture takes exactly one of spawn, vt and action".into(),
                );
                return None;
            }
        };
        if self.gesture == Gesture::Hold && action == Action::Follow(Follow::Cube) {
            invalid(".action", "cube needs a swipe or pinch".into());
        }
        sound.then_some(Binding {
            gesture: self.gesture,
            fingers: self.fingers,
            action,
            when_inhibited: self.when_inhibited,
        })
    }
}

impl Settings {
    pub(super) fn into_config(self, problems: &mut Vec<Problem>) -> Gestures {
        let mut invalid = |key: &str, message: &str| {
            problems.push(Problem {
                path: format!("input.gestures.{key}"),
                message: message.into(),
            });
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
        let mut bindings = Vec::new();
        for (i, binding) in self.bindings.into_iter().enumerate() {
            let path = format!("input.gestures.bindings[{i}]");
            if !seen.insert((binding.gesture, binding.fingers)) {
                problems.push(Problem {
                    path: path.clone(),
                    message: "duplicate gesture and finger count".into(),
                });
            }
            bindings.extend(binding.into_binding(&path, problems));
        }
        Gestures {
            bindings,
            distance: self.distance,
            inertia_ms: self.inertia_ms,
            scroll_factor: self.scroll_factor,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{Action, Follow, Gesture};
    use crate::config::{ConfigError, parse};
    use crate::input::binding::{self, EmergencyAction};

    #[test]
    fn a_gesture_takes_what_a_key_does_or_follows_the_fingers() {
        let once = |action| Action::Once(action);
        for (does, action) in [
            ("action = 'expo'", Action::Follow(Follow::Expo)),
            ("action = 'cube'", Action::Follow(Follow::Cube)),
            (
                "spawn = ['alacritty', '-e', 'top']",
                once(binding::Action::Spawn(
                    ["alacritty", "-e", "top"].map(Into::into).into(),
                )),
            ),
            (
                "vt = 3",
                once(binding::Action::Emergency(EmergencyAction::SwitchVt(3))),
            ),
            ("action = 'exit'", once(binding::Action::Exit)),
            (
                "action = 'reload-config'",
                once(binding::Action::ReloadConfig),
            ),
            (
                "action = 'wrot-reset-one'",
                once(binding::Action::Straighten { all: false }),
            ),
            (
                "action = 'annotate-clear'",
                once(binding::Action::ClearAnnotations),
            ),
            (
                "action = 'fisheye-toggle'",
                once(binding::Action::ToggleFisheye),
            ),
        ] {
            let text =
                format!("[[input.gestures.bindings]]\nfingers = 3\ngesture = 'swipe-up'\n{does}");
            let config = parse(&text).unwrap_or_else(|e| panic!("{does}: {e}"));
            let [binding] = &config.input.gestures.bindings[..] else {
                panic!("one binding");
            };
            assert_eq!(binding.action, action, "{does}");
            assert_eq!((binding.gesture, binding.fingers), (Gesture::SwipeUp, 3));
            assert!(!binding.when_inhibited);
        }
    }

    #[test]
    fn a_mistake_is_reported_at_its_binding_and_key() {
        for (does, path) in [
            ("", ""),
            ("vt = 3\naction = 'expo'", ""),
            ("spawn = []", ".spawn"),
            ("spawn = ['']", ".spawn"),
            ("spawn = [\"a\\u0000\"]", ".spawn"),
            ("spawn = 'alacritty'", ".spawn"),
            ("vt = 0", ".vt"),
            ("vt = 64", ".vt"),
            ("action = 'next'", ".action"),
            // It lasts while a key is held.
            ("action = 'switcher'", ".action"),
            ("action = 'expo'\nrepeat = true", ".repeat"),
            ("action = 'expo'\nwhen_locked = true", ".when_locked"),
            ("action = 'expo'\nime_key = true", ".ime_key"),
        ] {
            let text = format!(
                "[[input.gestures.bindings]]\nfingers = 4\ngesture = 'hold'\naction = 'expo'\n\
                 [[input.gestures.bindings]]\nfingers = 3\ngesture = 'swipe-up'\n{does}"
            );
            let Err(ConfigError::Invalid(problems)) = parse(&text) else {
                panic!("{does} was taken");
            };
            let paths: BTreeSet<_> = problems.iter().map(|p| p.path.clone()).collect();
            let expected = format!("input.gestures.bindings[1]{path}");
            assert_eq!(paths, BTreeSet::from([expected]), "{does}: {problems:?}");
        }
    }
}
