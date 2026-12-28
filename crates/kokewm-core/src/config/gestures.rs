// SPDX-License-Identifier: GPL-3.0-or-later
//! Opt-in desktop gestures, keyed by motion and finger count: a touchpad's
//! (`[input.gestures]`), and those on a touch screen (`[input.touch.gestures]`).

use std::ops::RangeInclusive;

use garde::Validate;
use serde::Deserialize;

#[cfg(test)]
use super::bindings::command_schema;
use super::bindings::{BindingAction, MAX_VT, valid_command};
use super::{Problem, validate_section, wire};
use crate::input::binding;

/// The logical pixels a swipe may take for one step.
const DISTANCE: RangeInclusive<u16> = 40..=2000;
/// The milliseconds the fingers' speed may go on for.
const INERTIA_MS: RangeInclusive<u16> = 0..=300;
/// What the finger scrolling may be multiplied by.
const SCROLL_FACTOR: RangeInclusive<f64> = 0.1..=10.0;
/// The most fingers a gesture may take.
const MOST_FINGERS: u32 = 10;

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
    /// A key binding's action, once, as the gesture ends where its speed takes it beyond half its
    /// way.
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
        let screen = ScreenGestures::default();
        Self {
            bindings: Vec::new(),
            distance: screen.distance,
            inertia_ms: screen.inertia_ms,
            scroll_factor: 1.0,
        }
    }
}

/// `[input.touch.gestures]`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ScreenGestures {
    pub(crate) bindings: Vec<Binding>,
    pub(crate) distance: u16,
    pub(crate) inertia_ms: u16,
}

impl Default for ScreenGestures {
    fn default() -> Self {
        Self {
            bindings: Vec::new(),
            distance: 240,
            inertia_ms: 90,
        }
    }
}

/// What the fingers of a gesture are on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum On {
    Touchpad,
    Screen,
}

impl On {
    /// How many fingers `gesture` takes at least there, if there is one. Two on a screen are
    /// the application's: they scroll and zoom.
    fn least(self, gesture: Gesture) -> Option<u32> {
        match (self, gesture) {
            (Self::Touchpad, Gesture::PinchIn | Gesture::PinchOut) => Some(2),
            (Self::Screen, Gesture::Hold) => None,
            _ => Some(3),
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
#[cfg_attr(test, schemars(extend(
    "oneOf" = [{"required": ["spawn"]}, {"required": ["vt"]}, {"required": ["action"]}],
    // `On::least`.
    "if" = {"properties": {"gesture": {"enum": ["pinch-in", "pinch-out"]}}},
    "then" = {"properties": {"fingers": {"minimum": 2, "maximum": MOST_FINGERS}}},
    "else" = {"properties": {"fingers": {"minimum": 3, "maximum": MOST_FINGERS}}},
    "allOf" = [{
        "if": {"properties": {"gesture": {"const": "hold"}}},
        "then": {"properties": {"action": {"not": {"const": "cube"}}}}
    }]
)))]
#[cfg_attr(test, schemars(rename = "GestureBinding"))]
#[serde(deny_unknown_fields)]
#[garde(allow_unvalidated)]
struct BindingSettings {
    gesture: Gesture,
    /// How many fingers: 3 to 10, or 2 to 10 for a pinch on a touchpad.
    fingers: u32,
    /// Built-in action to invoke. previous-group, next-group, expo and cube follow the fingers;
    /// the others run once, as the fingers lift. All of them count the way the fingers' speed
    /// would still take them (inertia_ms): half the distance with it is enough, so a quick short
    /// swipe does.
    action: Option<GestureAction>,
    /// Program and arguments to start, without a shell.
    #[garde(inner(custom(valid_command)))]
    #[cfg_attr(test, schemars(transform = command_schema))]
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
    /// How far a swipe goes for one step, in logical pixels.
    #[cfg_attr(test, schemars(range(min = *DISTANCE.start(), max = *DISTANCE.end())))]
    distance: u16,
    /// For how many milliseconds the fingers' speed counts on as they lift (0: not at all).
    #[cfg_attr(test, schemars(range(min = *INERTIA_MS.start(), max = *INERTIA_MS.end())))]
    inertia_ms: u16,
    /// What the finger scrolling is multiplied by.
    #[cfg_attr(test, schemars(range(min = *SCROLL_FACTOR.start(), max = *SCROLL_FACTOR.end())))]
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
    fn into_binding(self, on: On, path: &str, problems: &mut Vec<Problem>) -> Option<Binding> {
        let mut sound = validate_section(path, &self, problems);
        let mut invalid = |key: &str, message: String| {
            sound = false;
            problems.push(Problem {
                path: format!("{path}{key}"),
                message,
            });
        };
        match on.least(self.gesture) {
            None => invalid(".gesture", "a touch screen has swipes and pinches".into()),
            Some(least) if !(least..=MOST_FINGERS).contains(&self.fingers) => {
                let message = format!("expected {least} to {MOST_FINGERS} fingers");
                invalid(".fingers", message);
            }
            Some(_) => {}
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

/// `[input.touch.gestures]` as written.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(rename = "ScreenGestures"))]
#[serde(default, deny_unknown_fields)]
pub(super) struct ScreenSettings {
    /// Swipes and pinches of three fingers and more on a touch screen, and what they do.
    #[cfg_attr(test, schemars(extend("items" = {"allOf": [
        {"$ref": "#/definitions/GestureBinding"},
        // `On::least`.
        {"properties": {
            "gesture": {"not": {"const": "hold"}},
            "fingers": {"minimum": 3, "maximum": MOST_FINGERS}
        }}
    ]})))]
    #[serde(deserialize_with = "wire::tables")]
    bindings: Vec<BindingSettings>,
    /// How far a swipe goes for one step, in logical pixels.
    #[cfg_attr(test, schemars(range(min = *DISTANCE.start(), max = *DISTANCE.end())))]
    distance: u16,
    /// For how many milliseconds the fingers' speed counts on as they lift (0: not at all).
    #[cfg_attr(test, schemars(range(min = *INERTIA_MS.start(), max = *INERTIA_MS.end())))]
    inertia_ms: u16,
}

impl Default for ScreenSettings {
    fn default() -> Self {
        let d = ScreenGestures::default();
        Self {
            bindings: Vec::new(),
            distance: d.distance,
            inertia_ms: d.inertia_ms,
        }
    }
}

impl ScreenSettings {
    pub(super) fn into_config(self, problems: &mut Vec<Problem>) -> ScreenGestures {
        self.checked(On::Screen, "input.touch.gestures", problems)
    }

    fn checked(self, on: On, section: &str, problems: &mut Vec<Problem>) -> ScreenGestures {
        for (key, value, allowed, unit) in [
            ("distance", self.distance, DISTANCE, "logical pixels"),
            ("inertia_ms", self.inertia_ms, INERTIA_MS, "ms"),
        ] {
            if !allowed.contains(&value) {
                let (least, most) = allowed.into_inner();
                problems.push(Problem {
                    path: format!("{section}.{key}"),
                    message: format!("expected {least} to {most} {unit}"),
                });
            }
        }
        let mut seen = std::collections::HashSet::new();
        let mut bindings = Vec::new();
        for (i, binding) in self.bindings.into_iter().enumerate() {
            let path = format!("{section}.bindings[{i}]");
            if !seen.insert((binding.gesture, binding.fingers)) {
                problems.push(Problem {
                    path: path.clone(),
                    message: "duplicate gesture and finger count".into(),
                });
            }
            bindings.extend(binding.into_binding(on, &path, problems));
        }
        ScreenGestures {
            bindings,
            distance: self.distance,
            inertia_ms: self.inertia_ms,
        }
    }
}

impl Settings {
    pub(super) fn into_config(self, problems: &mut Vec<Problem>) -> Gestures {
        if !SCROLL_FACTOR.contains(&self.scroll_factor) {
            let (least, most) = SCROLL_FACTOR.into_inner();
            problems.push(Problem {
                path: "input.gestures.scroll_factor".into(),
                message: format!("expected {least} to {most}"),
            });
        }
        // The rest is as a screen's.
        let fingers = ScreenSettings {
            bindings: self.bindings,
            distance: self.distance,
            inertia_ms: self.inertia_ms,
        };
        let fingers = fingers.checked(On::Touchpad, "input.gestures", problems);
        Gestures {
            bindings: fingers.bindings,
            distance: fingers.distance,
            inertia_ms: fingers.inertia_ms,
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

    #[test]
    fn a_touch_screen_has_swipes_and_pinches_of_three_fingers_and_more() {
        let read = |keys: &str| {
            parse(&format!(
                "[input.touch.gestures]\ndistance = 300\n[[input.touch.gestures.bindings]]\n{keys}"
            ))
        };
        let config = read("fingers = 3\ngesture = 'pinch-in'\naction = 'expo'").expect("valid");
        let gestures = config.input.touch_gestures;
        assert_eq!((gestures.distance, gestures.inertia_ms), (300, 90));
        assert_eq!(gestures.bindings.len(), 1);
        assert_eq!(gestures.bindings[0].action, Action::Follow(Follow::Expo));
        assert_eq!(
            config.input.gestures.bindings,
            [],
            "the touchpads' are theirs"
        );
        for (keys, path) in [
            (
                "fingers = 2\ngesture = 'pinch-in'\naction = 'expo'",
                ".fingers",
            ),
            ("fingers = 3\ngesture = 'hold'\naction = 'expo'", ".gesture"),
            ("fingers = 3\ngesture = 'swipe-up'\nvt = 0", ".vt"),
        ] {
            let Err(ConfigError::Invalid(problems)) = read(keys) else {
                panic!("{keys} was taken");
            };
            let paths: Vec<_> = problems.iter().map(|p| p.path.as_str()).collect();
            let expected = format!("input.touch.gestures.bindings[0]{path}");
            assert_eq!(paths, [expected], "{keys}: {problems:?}");
        }
    }
}
