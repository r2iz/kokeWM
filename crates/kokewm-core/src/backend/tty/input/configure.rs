// SPDX-License-Identifier: GPL-3.0-or-later
//! Setting an input device as the app asks (m2-plan 4.10): each setting of its
//! [`DeviceSettings`] on its own, so that one the device does not support (natural
//! scrolling on a mouse without it, the tap on a touchpad without it) leaves the others set.

use smithay::reexports::input as libinput;

use crate::input::device::{AccelProfile, DeviceSettings};

/// One setting of a device.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Setting {
    AccelProfile(AccelProfile),
    AccelSpeed(f64),
    NaturalScroll(bool),
    Tap(bool),
}

/// Why a device did not take a setting.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SettingError {
    #[error("the device does not support it")]
    Unsupported,
    #[error("the device refuses the value")]
    Invalid,
}

/// A device whose settings can be changed: libinput's, or a test's fake.
pub(crate) trait Configurable {
    /// Changes `setting`.
    fn set(&mut self, setting: Setting) -> Result<(), SettingError>;
}

/// Sets `device` as `settings` say, leaving what they do not give; returns the settings it
/// did not take, in the order tried.
pub(crate) fn configure(
    device: &mut impl Configurable,
    settings: &DeviceSettings,
) -> Vec<(Setting, SettingError)> {
    let DeviceSettings {
        accel_profile,
        accel_speed,
        natural_scroll,
        tap,
    } = *settings;
    [
        accel_profile.map(Setting::AccelProfile),
        accel_speed.map(Setting::AccelSpeed),
        natural_scroll.map(Setting::NaturalScroll),
        tap.map(Setting::Tap),
    ]
    .into_iter()
    .flatten()
    .filter_map(|setting| device.set(setting).err().map(|e| (setting, e)))
    .collect()
}

impl Configurable for libinput::Device {
    fn set(&mut self, setting: Setting) -> Result<(), SettingError> {
        let result = match setting {
            Setting::AccelProfile(profile) => self.config_accel_set_profile(match profile {
                AccelProfile::Adaptive => libinput::AccelProfile::Adaptive,
                AccelProfile::Flat => libinput::AccelProfile::Flat,
            }),
            Setting::AccelSpeed(speed) => self.config_accel_set_speed(speed),
            Setting::NaturalScroll(on) => self.config_scroll_set_natural_scroll_enabled(on),
            Setting::Tap(on) => self.config_tap_set_enabled(on),
        };
        result.map_err(|e| match e {
            libinput::DeviceConfigError::Unsupported => SettingError::Unsupported,
            libinput::DeviceConfigError::Invalid => SettingError::Invalid,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Configurable, Setting, SettingError, configure};
    use crate::input::device::{AccelProfile, DeviceSettings};

    /// A device that records what it takes and refuses what it does not support.
    #[derive(Default)]
    struct FakeDevice {
        accel: bool,
        natural_scroll: bool,
        tap: bool,
        taken: Vec<Setting>,
    }

    impl Configurable for FakeDevice {
        fn set(&mut self, setting: Setting) -> Result<(), SettingError> {
            let supported = match setting {
                Setting::AccelProfile(_) | Setting::AccelSpeed(_) => self.accel,
                Setting::NaturalScroll(_) => self.natural_scroll,
                Setting::Tap(_) => self.tap,
            };
            if !supported {
                return Err(SettingError::Unsupported);
            }
            if matches!(setting, Setting::AccelSpeed(speed) if !(-1.0..=1.0).contains(&speed)) {
                return Err(SettingError::Invalid);
            }
            self.taken.push(setting);
            Ok(())
        }
    }

    const ALL: DeviceSettings = DeviceSettings {
        accel_profile: Some(AccelProfile::Flat),
        accel_speed: Some(0.5),
        natural_scroll: Some(true),
        tap: Some(true),
    };

    #[test]
    fn a_device_takes_each_setting_it_supports() {
        let mut touchpad = FakeDevice {
            accel: true,
            natural_scroll: true,
            tap: true,
            ..FakeDevice::default()
        };
        assert!(configure(&mut touchpad, &ALL).is_empty());
        assert_eq!(
            touchpad.taken,
            [
                Setting::AccelProfile(AccelProfile::Flat),
                Setting::AccelSpeed(0.5),
                Setting::NaturalScroll(true),
                Setting::Tap(true),
            ]
        );
    }

    #[test]
    fn a_setting_a_device_does_not_take_leaves_the_others_set() {
        let mut mouse = FakeDevice {
            accel: true,
            ..FakeDevice::default()
        };
        let refused = configure(&mut mouse, &ALL);
        assert_eq!(
            refused,
            [
                (Setting::NaturalScroll(true), SettingError::Unsupported),
                (Setting::Tap(true), SettingError::Unsupported),
            ]
        );
        assert_eq!(
            mouse.taken,
            [
                Setting::AccelProfile(AccelProfile::Flat),
                Setting::AccelSpeed(0.5)
            ]
        );

        let mut odd = FakeDevice {
            accel: true,
            ..FakeDevice::default()
        };
        let speed = DeviceSettings {
            accel_speed: Some(2.0),
            ..DeviceSettings::default()
        };
        assert_eq!(
            configure(&mut odd, &speed),
            [(Setting::AccelSpeed(2.0), SettingError::Invalid)]
        );
    }

    #[test]
    fn nothing_given_changes_nothing() {
        let mut device = FakeDevice {
            accel: true,
            natural_scroll: true,
            tap: true,
            ..FakeDevice::default()
        };
        assert!(configure(&mut device, &DeviceSettings::default()).is_empty());
        assert!(device.taken.is_empty());
    }
}
