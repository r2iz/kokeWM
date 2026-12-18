// SPDX-License-Identifier: GPL-3.0-or-later
//! What each input device is set to (m2-plan 4.2): the configuration's pointer settings for
//! the pointing devices, and its touchpad settings, over the pointer's, for the touchpads.
//! The backend sets the devices as it finds them (`backend::tty::input`).

use super::DeviceInfo;

/// How pointer motion is accelerated.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum AccelProfile {
    #[default]
    Adaptive,
    Flat,
}

/// How the pointing devices are set.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct PointerSettings {
    pub(crate) accel_profile: AccelProfile,
    /// -1 to 1.
    pub(crate) accel_speed: f64,
    pub(crate) natural_scroll: bool,
}

/// How the touchpads are set: what is not given is the pointer's, and the tap libinput's
/// default for the device.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct TouchpadSettings {
    pub(crate) accel_profile: Option<AccelProfile>,
    pub(crate) accel_speed: Option<f64>,
    pub(crate) natural_scroll: Option<bool>,
    /// Tapping clicks.
    pub(crate) tap: Option<bool>,
}

/// The settings of the input devices.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct DeviceConfig {
    pub(crate) pointer: PointerSettings,
    pub(crate) touchpad: TouchpadSettings,
}

/// The lock LEDs a keyboard shows: lit, or out.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Leds {
    pub(crate) caps: bool,
    pub(crate) num: bool,
    pub(crate) scroll: bool,
}

/// What one device is set to; `None` leaves the setting as the device has it.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct DeviceSettings {
    pub(crate) accel_profile: Option<AccelProfile>,
    pub(crate) accel_speed: Option<f64>,
    pub(crate) natural_scroll: Option<bool>,
    pub(crate) tap: Option<bool>,
}

/// What `dev` is set to under `cfg`: nothing for a device that does not point, the
/// pointer's settings for a pointing device, and the touchpad's over them for a touchpad.
pub(crate) fn device_settings(dev: &DeviceInfo, cfg: &DeviceConfig) -> DeviceSettings {
    if !dev.pointer {
        return DeviceSettings::default();
    }
    let PointerSettings {
        accel_profile,
        accel_speed,
        natural_scroll,
    } = cfg.pointer;
    let pointer = DeviceSettings {
        accel_profile: Some(accel_profile),
        accel_speed: Some(accel_speed),
        natural_scroll: Some(natural_scroll),
        tap: None,
    };
    if !dev.touchpad {
        return pointer;
    }
    let TouchpadSettings {
        accel_profile,
        accel_speed,
        natural_scroll,
        tap,
    } = cfg.touchpad;
    DeviceSettings {
        accel_profile: accel_profile.or(pointer.accel_profile),
        accel_speed: accel_speed.or(pointer.accel_speed),
        natural_scroll: natural_scroll.or(pointer.natural_scroll),
        tap,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AccelProfile, DeviceConfig, DeviceSettings, PointerSettings, TouchpadSettings,
        device_settings,
    };
    use crate::input::{DeviceId, DeviceInfo};

    fn device(keyboard: bool, pointer: bool, touchpad: bool) -> DeviceInfo {
        DeviceInfo {
            id: DeviceId(1),
            name: "a device".into(),
            keyboard,
            pointer,
            touchpad,
        }
    }

    const POINTER: PointerSettings = PointerSettings {
        accel_profile: AccelProfile::Flat,
        accel_speed: -0.25,
        natural_scroll: false,
    };

    #[test]
    fn a_device_that_does_not_point_is_left_as_it_is() {
        let cfg = DeviceConfig {
            pointer: POINTER,
            touchpad: TouchpadSettings {
                tap: Some(true),
                ..TouchpadSettings::default()
            },
        };
        assert_eq!(
            device_settings(&device(true, false, false), &cfg),
            DeviceSettings::default()
        );
    }

    #[test]
    fn a_pointing_device_takes_the_pointers_settings_and_no_tap() {
        let cfg = DeviceConfig {
            pointer: POINTER,
            touchpad: TouchpadSettings {
                accel_profile: Some(AccelProfile::Adaptive),
                natural_scroll: Some(true),
                tap: Some(true),
                ..TouchpadSettings::default()
            },
        };
        let expected = DeviceSettings {
            accel_profile: Some(AccelProfile::Flat),
            accel_speed: Some(-0.25),
            natural_scroll: Some(false),
            tap: None,
        };
        assert_eq!(device_settings(&device(false, true, false), &cfg), expected);
        assert_eq!(
            device_settings(&device(true, true, false), &cfg),
            expected,
            "a keyboard with a pointer (a trackpoint) too"
        );
    }

    #[test]
    fn a_touchpad_takes_its_own_settings_over_the_pointers() {
        let cfg = DeviceConfig {
            pointer: POINTER,
            touchpad: TouchpadSettings {
                accel_profile: Some(AccelProfile::Adaptive),
                accel_speed: None,
                natural_scroll: Some(true),
                tap: Some(true),
            },
        };
        assert_eq!(
            device_settings(&device(false, true, true), &cfg),
            DeviceSettings {
                accel_profile: Some(AccelProfile::Adaptive),
                accel_speed: Some(-0.25),
                natural_scroll: Some(true),
                tap: Some(true),
            }
        );
    }

    #[test]
    fn a_touchpad_without_settings_of_its_own_takes_the_pointers_and_keeps_its_tap() {
        let cfg = DeviceConfig {
            pointer: POINTER,
            touchpad: TouchpadSettings::default(),
        };
        assert_eq!(
            device_settings(&device(false, true, true), &cfg),
            DeviceSettings {
                accel_profile: Some(AccelProfile::Flat),
                accel_speed: Some(-0.25),
                natural_scroll: Some(false),
                tap: None,
            }
        );
    }
}
