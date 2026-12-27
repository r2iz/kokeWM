// SPDX-License-Identifier: GPL-3.0-or-later
//! What each input device is set to (m2-plan 4.2, ADR-049). The configuration says it on
//! [`Level`]s: the entries for a device first, then the sections for every device. The first
//! level that gives a setting decides it; on each level, a touchpad's own settings come before
//! those it shares with the other pointing devices. The backend sets the devices as it finds
//! them (`backend::tty::input`).
//!
//! A drawing tablet has settings of its own besides (`tablet`), which no backend takes.

use super::DeviceInfo;
use super::accel::AccelProfile;

/// Where a place on a device counts for what it points at (libinput's calibration matrix): the
/// place x, y, in fractions of the device, becomes a·x + b·y + c, d·x + e·y + f.
#[derive(Copy, Clone, Debug, PartialEq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(transparent)]
pub(crate) struct Calibration(pub(crate) [f32; 6]);

impl Calibration {
    /// Every place counts for itself.
    pub(crate) const NONE: Self = Self([1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);

    /// Whether the device still points at something: every number is one, some of its area counts
    /// for places on it, and those are some of its area.
    pub(crate) fn is_sound(&self) -> bool {
        /// Less of an area than this is none.
        const NONE: f64 = 1e-6;
        let [a, b, c, d, e, f] = self.0;
        // In the precision of libinput: a far shift leaves nothing of the place that is shifted.
        let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
            .map(|[x, y]: [f32; 2]| [a * x + b * y + c, d * x + e * y + f].map(f64::from));
        if !corners.as_flattened().iter().all(|at| at.is_finite()) {
            return false;
        }
        let counts = area(&on_the_device(corners.to_vec()));
        counts > NONE && counts / area(&corners) > NONE
    }
}

/// The area of the polygon with these corners.
fn area(corners: &[[f64; 2]]) -> f64 {
    let next = corners.iter().cycle().skip(1);
    let twice: f64 = (corners.iter().zip(next))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum();
    twice.abs() / 2.0
}

/// The part of a convex polygon where both fractions are from 0 to 1.
fn on_the_device(mut corners: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    for (axis, limit, inward) in [(0, 0.0, 1.0), (0, 1.0, -1.0), (1, 0.0, 1.0), (1, 1.0, -1.0)] {
        let depth = |at: &[f64; 2]| (at[axis] - limit) * inward;
        let mut kept = Vec::with_capacity(corners.len() + 1);
        for (from, to) in corners.iter().zip(corners.iter().cycle().skip(1)) {
            let (inside, next) = (depth(from), depth(to));
            if inside >= 0.0 {
                kept.push(*from);
            }
            if (inside >= 0.0) != (next >= 0.0) {
                let along = inside / (inside - next);
                kept.push([0, 1].map(|i| from[i] + (to[i] - from[i]) * along));
            }
        }
        corners = kept;
    }
    corners
}

/// Settings of a pointing device, a touchpad too.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize, garde::Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
#[garde(allow_unvalidated)]
pub(crate) struct PointerOptions {
    /// By default adaptive.
    #[garde(custom(sound_profile))]
    pub(crate) accel_profile: Option<AccelProfile>,
    /// -1 to 1, by default 0.
    #[garde(range(min = -1.0, max = 1.0), custom(not_nan))]
    pub(crate) accel_speed: Option<f64>,
    /// The content follows the wheel or the fingers. By default it does not.
    pub(crate) natural_scroll: Option<bool>,
    /// Swap the left and the right button. This and the settings below are not a touchpad's,
    /// and by default as the device has them.
    pub(crate) left_handed: Option<bool>,
    /// The left and the right button at once are the middle one.
    pub(crate) middle_emulation: Option<bool>,
    /// Whether moving the device scrolls while `scroll_button` is down.
    pub(crate) scroll_method: Option<PointerScrollMethod>,
    /// The button of `scroll_method`, by its number in the kernel (0x110 to 0x117; the middle
    /// one is 0x112).
    #[garde(range(min = 0x110, max = 0x117))]
    pub(crate) scroll_button: Option<u32>,
    /// A click of `scroll_button` holds it until the next one.
    pub(crate) scroll_button_lock: Option<bool>,
    /// Degrees the device is turned clockwise (0 to 359), for a trackball that lies askew.
    #[garde(range(max = 359))]
    pub(crate) rotation: Option<u32>,
}

impl PointerOptions {
    /// These settings, with what libinput sets most devices to by default where these have
    /// none: kokeWM sets every pointing device to it.
    pub(crate) fn or_defaults(self) -> Self {
        Self {
            accel_profile: self.accel_profile.or(Some(AccelProfile::default())),
            accel_speed: self.accel_speed.or(Some(0.0)),
            natural_scroll: self.natural_scroll.or(Some(false)),
            ..self
        }
    }

    /// Whether it has a setting that touchpads do not take from it.
    pub(crate) fn has_settings_of_its_own(&self) -> bool {
        *self
            != Self {
                accel_profile: self.accel_profile.clone(),
                accel_speed: self.accel_speed,
                natural_scroll: self.natural_scroll,
                ..Self::default()
            }
    }
}

/// The buttons of one, two and three fingers in that order.
#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum ButtonMap {
    Lrm,
    Lmr,
}

/// How a physical click chooses its button.
#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum ClickMethod {
    ButtonAreas,
    Clickfinger,
}

/// When motion on the touchpad scrolls.
#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum ScrollMethod {
    TwoFinger,
    Edge,
    NoScroll,
    OnButtonDown,
}

/// When the motion of a device that is no touchpad scrolls.
#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum PointerScrollMethod {
    NoScroll,
    OnButtonDown,
}

impl From<PointerScrollMethod> for ScrollMethod {
    fn from(method: PointerScrollMethod) -> Self {
        match method {
            PointerScrollMethod::NoScroll => Self::NoScroll,
            PointerScrollMethod::OnButtonDown => Self::OnButtonDown,
        }
    }
}

/// Whether a tap-and-drag goes on when the finger lifts: `true` for a moment, `"sticky"` until
/// the next tap.
#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(untagged)]
pub(crate) enum DragLock {
    Brief(bool),
    Until(Sticky),
}

/// The word of [`DragLock::Until`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum Sticky {
    Sticky,
}

/// How many fingers drag as if the left button were down.
#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum FingerDrag {
    Disabled,
    ThreeFinger,
    FourFinger,
}

/// When the touchpad sends events to the seat.
#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum SendEvents {
    Enabled,
    Disabled,
    DisabledOnExternalMouse,
}

/// Settings of a touchpad. It takes acceleration and natural scrolling from the pointing
/// devices' settings where these leave them out; every other omitted one is the touchpad's
/// own default.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize, garde::Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
#[garde(allow_unvalidated)]
pub(crate) struct TouchpadOptions {
    #[garde(custom(sound_profile))]
    pub(crate) accel_profile: Option<AccelProfile>,
    /// -1 to 1.
    #[garde(range(min = -1.0, max = 1.0), custom(not_nan))]
    pub(crate) accel_speed: Option<f64>,
    pub(crate) natural_scroll: Option<bool>,
    /// Swap the left and the right button.
    pub(crate) left_handed: Option<bool>,
    /// The left and the right button at once are the middle one.
    pub(crate) middle_emulation: Option<bool>,
    /// Tapping clicks.
    pub(crate) tap: Option<bool>,
    /// Tap, then touch again to drag.
    pub(crate) tap_drag: Option<bool>,
    /// Keep a tap-and-drag active across a brief lift (true), or until the next tap ("sticky").
    pub(crate) drag_lock: Option<DragLock>,
    /// Buttons for one-, two- and three-finger taps (left, right, middle or left, middle, right).
    pub(crate) tap_button_map: Option<ButtonMap>,
    /// Drag with three or four fingers. Applications and `[input.gestures]` get no swipes of
    /// that many fingers.
    pub(crate) finger_drag: Option<FingerDrag>,
    /// Choose a physical click's button by area or finger count.
    pub(crate) click_method: Option<ClickMethod>,
    /// Buttons for clicks with one, two and three fingers, where `click_method` counts them.
    pub(crate) clickfinger_button_map: Option<ButtonMap>,
    /// How touchpad motion produces scrolling.
    pub(crate) scroll_method: Option<ScrollMethod>,
    /// Suppress accidental input while typing.
    pub(crate) disable_while_typing: Option<bool>,
    /// Suppress accidental input while the trackpoint moves.
    pub(crate) disable_while_trackpointing: Option<bool>,
    /// Whether to send input, including automatic suspension with an external mouse.
    pub(crate) send_events: Option<SendEvents>,
}

fn sound_profile(profile: &Option<AccelProfile>, _: &()) -> garde::Result {
    match profile.as_ref().and_then(AccelProfile::mistake) {
        Some((curve, mistake)) => Err(garde::Error::new(format!("{curve}: {mistake}"))),
        None => Ok(()),
    }
}

/// NaN is in no range, but no comparison says so.
fn not_nan(value: &Option<f64>, _: &()) -> garde::Result {
    if value.is_some_and(f64::is_nan) {
        return Err(garde::Error::new("expected a finite number"));
    }
    Ok(())
}

/// The lock LEDs a keyboard shows: lit, or out.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Leds {
    pub(crate) caps: bool,
    pub(crate) num: bool,
    pub(crate) scroll: bool,
}

/// What one device is set to; a setting left out stays as the device has it, or goes back to
/// the device's own default.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DeviceSettings {
    pub(crate) calibration: Option<Calibration>,
    pub(crate) accel_profile: Option<AccelProfile>,
    pub(crate) accel_speed: Option<f64>,
    pub(crate) natural_scroll: Option<bool>,
    pub(crate) left_handed: Option<bool>,
    pub(crate) middle_emulation: Option<bool>,
    pub(crate) scroll_method: Option<ScrollMethod>,
    pub(crate) scroll_button: Option<u32>,
    pub(crate) scroll_button_lock: Option<bool>,
    pub(crate) rotation: Option<u32>,
    pub(crate) tap: Option<bool>,
    pub(crate) tap_drag: Option<bool>,
    pub(crate) drag_lock: Option<DragLock>,
    pub(crate) tap_button_map: Option<ButtonMap>,
    pub(crate) finger_drag: Option<FingerDrag>,
    pub(crate) click_method: Option<ClickMethod>,
    pub(crate) clickfinger_button_map: Option<ButtonMap>,
    pub(crate) disable_while_typing: Option<bool>,
    pub(crate) disable_while_trackpointing: Option<bool>,
    pub(crate) send_events: Option<SendEvents>,
}

/// The settings one part of the configuration gives.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Level<'a> {
    pub(crate) calibration: Option<Calibration>,
    pub(crate) pointer: &'a PointerOptions,
    pub(crate) touchpad: &'a TouchpadOptions,
}

impl Level<'_> {
    /// What it gives `device`.
    fn settings(&self, device: &DeviceInfo) -> DeviceSettings {
        let any = DeviceSettings {
            calibration: self.calibration,
            ..DeviceSettings::default()
        };
        if !device.pointer {
            return any;
        }
        let pointer = self.pointer;
        let shared = DeviceSettings {
            accel_profile: pointer.accel_profile.clone(),
            accel_speed: pointer.accel_speed,
            natural_scroll: pointer.natural_scroll,
            ..any
        };
        if !device.touchpad {
            return DeviceSettings {
                left_handed: pointer.left_handed,
                middle_emulation: pointer.middle_emulation,
                scroll_method: pointer.scroll_method.map(ScrollMethod::from),
                scroll_button: pointer.scroll_button,
                scroll_button_lock: pointer.scroll_button_lock,
                rotation: pointer.rotation,
                ..shared
            };
        }
        let own = self.touchpad;
        DeviceSettings {
            accel_profile: own.accel_profile.clone(),
            accel_speed: own.accel_speed,
            natural_scroll: own.natural_scroll,
            left_handed: own.left_handed,
            middle_emulation: own.middle_emulation,
            scroll_method: own.scroll_method,
            tap: own.tap,
            tap_drag: own.tap_drag,
            drag_lock: own.drag_lock,
            tap_button_map: own.tap_button_map,
            finger_drag: own.finger_drag,
            click_method: own.click_method,
            clickfinger_button_map: own.clickfinger_button_map,
            disable_while_typing: own.disable_while_typing,
            disable_while_trackpointing: own.disable_while_trackpointing,
            send_events: own.send_events,
            ..DeviceSettings::default()
        }
        .over(shared)
    }
}

impl DeviceSettings {
    /// These settings, with `below`'s where these have none.
    pub(crate) fn over(self, below: Self) -> Self {
        Self {
            calibration: self.calibration.or(below.calibration),
            accel_profile: self.accel_profile.or(below.accel_profile),
            accel_speed: self.accel_speed.or(below.accel_speed),
            natural_scroll: self.natural_scroll.or(below.natural_scroll),
            left_handed: self.left_handed.or(below.left_handed),
            middle_emulation: self.middle_emulation.or(below.middle_emulation),
            scroll_method: self.scroll_method.or(below.scroll_method),
            scroll_button: self.scroll_button.or(below.scroll_button),
            scroll_button_lock: self.scroll_button_lock.or(below.scroll_button_lock),
            rotation: self.rotation.or(below.rotation),
            tap: self.tap.or(below.tap),
            tap_drag: self.tap_drag.or(below.tap_drag),
            drag_lock: self.drag_lock.or(below.drag_lock),
            tap_button_map: self.tap_button_map.or(below.tap_button_map),
            finger_drag: self.finger_drag.or(below.finger_drag),
            click_method: self.click_method.or(below.click_method),
            clickfinger_button_map: self.clickfinger_button_map.or(below.clickfinger_button_map),
            disable_while_typing: self.disable_while_typing.or(below.disable_while_typing),
            disable_while_trackpointing: self
                .disable_while_trackpointing
                .or(below.disable_while_trackpointing),
            send_events: self.send_events.or(below.send_events),
        }
    }
}

/// What `device` is set to by `levels`, the one that decides first: nothing but its
/// calibration for a device that moves no pointer.
pub(crate) fn device_settings<'a>(
    device: &DeviceInfo,
    levels: impl IntoIterator<Item = Level<'a>>,
) -> DeviceSettings {
    levels
        .into_iter()
        .map(|level| level.settings(device))
        .fold(DeviceSettings::default(), DeviceSettings::over)
}

#[cfg(test)]
mod tests {
    use super::{
        AccelProfile, Calibration, DeviceSettings, Level, PointerOptions, PointerScrollMethod,
        ScrollMethod, SendEvents, TouchpadOptions, device_settings,
    };
    use crate::input::{DeviceId, DeviceInfo};

    fn device(keyboard: bool, pointer: bool, touchpad: bool) -> DeviceInfo {
        DeviceInfo {
            keyboard,
            pointer,
            touchpad,
            ..DeviceInfo::new(DeviceId(1), "a device")
        }
    }

    const POINTER: PointerOptions = PointerOptions {
        accel_profile: Some(AccelProfile::Flat),
        accel_speed: Some(-0.25),
        natural_scroll: Some(false),
        left_handed: None,
        middle_emulation: None,
        scroll_method: None,
        scroll_button: None,
        scroll_button_lock: None,
        rotation: None,
    };

    fn touchpad() -> TouchpadOptions {
        TouchpadOptions {
            accel_profile: Some(AccelProfile::Adaptive),
            natural_scroll: Some(true),
            tap: Some(true),
            send_events: Some(SendEvents::Disabled),
            ..TouchpadOptions::default()
        }
    }

    fn settings(
        device: &DeviceInfo,
        levels: &[(PointerOptions, TouchpadOptions)],
    ) -> DeviceSettings {
        let levels = levels.iter().map(|(pointer, touchpad)| Level {
            calibration: None,
            pointer,
            touchpad,
        });
        device_settings(device, levels)
    }

    /// Where all of a device would point beside itself, at an edge of what it spans, is no
    /// calibration; one that turns, mirrors, or moves it a little is.
    #[test]
    fn a_calibration_leaves_some_of_the_device_on_itself() {
        for (matrix, sound) in [
            ([1.0, 0.0, 0.0, 0.0, 1.0, 0.0], true),
            // Turned by 90, 180 and 270 degrees, and mirrored.
            ([0.0, -1.0, 1.0, 1.0, 0.0, 0.0], true),
            ([-1.0, 0.0, 1.0, 0.0, -1.0, 1.0], true),
            ([0.0, 1.0, 0.0, -1.0, 0.0, 1.0], true),
            ([-1.0, 0.0, 1.0, 0.0, 1.0, 0.0], true),
            // Moved and stretched a little, and to a half that is in use.
            ([1.0, 0.0, 0.02, 0.0, 1.5, -0.01], true),
            ([1.0, 0.0, -0.006, 0.0, 1.0, 0.0], true),
            ([2.0, 0.0, -1.0, 0.0, 1.0, 0.0], true),
            ([1.0, 0.0, 0.9, 0.0, 1.0, -0.9], true),
            // A line, a point, no numbers.
            ([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], false),
            ([0.0; 6], false),
            ([1.0, 0.0, f32::NAN, 0.0, 1.0, 0.0], false),
            ([1.0, 0.0, 0.0, 0.0, f32::INFINITY, 0.0], false),
            // Beside the device: by a shift, or for it is not mirrored about its middle.
            ([1.0, 0.0, 1.0, 0.0, 1.0, 0.0], false),
            ([1.0, 0.0, 0.0, 0.0, 1.0, -1.5], false),
            ([-1.0, 0.0, 0.0, 0.0, 1.0, 0.0], false),
            // Past a corner, where the box about it would still be on the device.
            ([1.0, -1.0, 1.6, 1.0, 1.0, 0.5], false),
            // The place is lost beside such a number, or all but a hair of the device is out.
            ([1.0, 0.0, 1e30, 0.0, 1.0, 0.0], false),
            ([1.0, 0.0, -1e30, 0.0, 1.0, 1e30], false),
            ([1e30, 0.0, 0.0, 0.0, 1.0, 0.0], false),
            ([f32::MAX, f32::MAX, 0.0, 0.0, 1.0, 0.0], false),
        ] {
            assert_eq!(Calibration(matrix).is_sound(), sound, "{matrix:?}");
        }
    }

    #[test]
    fn a_device_that_does_not_point_is_left_as_it_is() {
        assert_eq!(
            settings(&device(true, false, false), &[(POINTER, touchpad())]),
            DeviceSettings::default()
        );
    }

    #[test]
    fn a_pointing_device_takes_the_pointers_settings_and_no_tap() {
        let expected = DeviceSettings {
            accel_profile: Some(AccelProfile::Flat),
            accel_speed: Some(-0.25),
            natural_scroll: Some(false),
            ..DeviceSettings::default()
        };
        let levels = [(POINTER, touchpad())];
        assert_eq!(settings(&device(false, true, false), &levels), expected);
        assert_eq!(
            settings(&device(true, true, false), &levels),
            expected,
            "a keyboard with a pointer (a trackpoint) too"
        );
    }

    /// A left-handed mouse leaves the touchpad's buttons as they are.
    #[test]
    fn a_touchpad_takes_only_the_motion_settings_of_the_pointers() {
        let own = PointerOptions {
            left_handed: Some(true),
            middle_emulation: Some(true),
            scroll_method: Some(PointerScrollMethod::OnButtonDown),
            scroll_button: Some(0x113),
            scroll_button_lock: Some(true),
            rotation: Some(90),
            ..PointerOptions::default()
        };
        assert!(own.has_settings_of_its_own());
        assert!(!POINTER.has_settings_of_its_own());

        let levels = [(own, TouchpadOptions::default())];
        assert_eq!(
            settings(&device(false, true, false), &levels),
            DeviceSettings {
                left_handed: Some(true),
                middle_emulation: Some(true),
                scroll_method: Some(ScrollMethod::OnButtonDown),
                scroll_button: Some(0x113),
                scroll_button_lock: Some(true),
                rotation: Some(90),
                ..DeviceSettings::default()
            }
        );
        assert_eq!(
            settings(&device(false, true, true), &levels),
            DeviceSettings::default()
        );
    }

    #[test]
    fn a_touchpad_takes_its_own_settings_over_the_pointers() {
        assert_eq!(
            settings(&device(false, true, true), &[(POINTER, touchpad())]),
            DeviceSettings {
                accel_profile: Some(AccelProfile::Adaptive),
                accel_speed: Some(-0.25),
                natural_scroll: Some(true),
                tap: Some(true),
                send_events: Some(SendEvents::Disabled),
                ..DeviceSettings::default()
            }
        );
    }

    #[test]
    fn an_unconfigured_touchpad_takes_the_pointers_settings() {
        assert_eq!(
            settings(
                &device(false, true, true),
                &[(POINTER, TouchpadOptions::default())]
            ),
            DeviceSettings {
                accel_profile: Some(AccelProfile::Flat),
                accel_speed: Some(-0.25),
                natural_scroll: Some(false),
                ..DeviceSettings::default()
            }
        );
    }

    #[test]
    fn a_calibration_is_for_any_device() {
        let (pointer, touchpad) = (PointerOptions::default(), TouchpadOptions::default());
        let level = |calibration| Level {
            calibration,
            pointer: &pointer,
            touchpad: &touchpad,
        };
        let shifted = Calibration([1.0, 0.0, 0.02, 0.0, 1.0, -0.01]);
        let levels = [
            level(None),
            level(Some(shifted)),
            level(Some(Calibration::NONE)),
        ];
        for device in [
            device(false, false, false),
            device(false, true, false),
            device(false, true, true),
        ] {
            let settings = device_settings(&device, levels);
            assert_eq!(settings.calibration, Some(shifted), "{device:?}");
        }
    }

    #[test]
    fn a_calibration_maps_the_device_onto_an_area() {
        for (matrix, sound) in [
            ([1.0, 0.0, 0.0, 0.0, 1.0, 0.0], true),
            ([0.0, -1.0, 1.0, 1.0, 0.0, 0.0], true),
            ([1.02, 0.01, -0.03, 0.0, 0.98, 0.01], true),
            ([0.0; 6], false),
            ([1.0, 2.0, 0.0, 2.0, 4.0, 0.0], false),
            ([1.0, 0.0, f32::NAN, 0.0, 1.0, 0.0], false),
            ([1.0, 0.0, 0.0, 0.0, f32::INFINITY, 0.0], false),
        ] {
            assert_eq!(Calibration(matrix).is_sound(), sound, "{matrix:?}");
        }
    }

    /// Each setting comes from the first level that has it, whichever of its tables has it.
    #[test]
    fn a_level_before_another_decides_setting_by_setting() {
        let speed = |accel_speed| PointerOptions {
            accel_speed: Some(accel_speed),
            ..PointerOptions::default()
        };
        let own_speed = TouchpadOptions {
            accel_speed: Some(0.75),
            tap: Some(false),
            ..TouchpadOptions::default()
        };
        let none = TouchpadOptions::default;
        let sections = (POINTER, touchpad());
        let pad = device(false, true, true);

        let settled = settings(
            &pad,
            &[
                (speed(0.5), none()),
                (speed(0.1), own_speed.clone()),
                sections.clone(),
            ],
        );
        assert_eq!(
            settled.accel_speed,
            Some(0.5),
            "the first, though not the touchpad's"
        );
        assert_eq!(settled.tap, Some(false), "the second");
        assert_eq!(settled.natural_scroll, Some(true), "the sections");

        let settled = settings(&pad, &[(speed(0.1), own_speed), sections]);
        assert_eq!(
            settled.accel_speed,
            Some(0.75),
            "the touchpad's on one level"
        );
    }
}
