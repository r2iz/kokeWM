// SPDX-License-Identifier: GPL-3.0-or-later
//! Setting an input device as the app asks (m2-plan 4.10): each setting of its
//! [`DeviceSettings`] on its own, so that one the device does not support (natural
//! scrolling on a mouse without it, the tap on a touchpad without it) leaves the others set.

use smithay::reexports::input as libinput;

use crate::input::device::{
    AccelProfile, ClickMethod, DeviceSettings, ScrollMethod, SendEvents, TapButtonMap,
    TouchpadOptions,
};

/// One setting of a device.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Setting {
    AccelProfile(AccelProfile),
    AccelSpeed(f64),
    NaturalScroll(bool),
    Tap(bool),
    TapDrag(bool),
    DragLock(libinput::DragLockState),
    TapButtonMap(libinput::TapButtonMap),
    ClickMethod(libinput::ClickMethod),
    ScrollMethod(libinput::ScrollMethod),
    DisableWhileTyping(bool),
    SendEvents(libinput::SendEventsMode),
}

/// The device's defaults, captured before its first configuration.
#[derive(Copy, Clone, Debug)]
pub(super) struct TouchpadDefaults {
    tap: bool,
    tap_drag: bool,
    drag_lock: libinput::DragLockState,
    tap_button_map: Option<libinput::TapButtonMap>,
    click_method: Option<libinput::ClickMethod>,
    scroll_method: Option<libinput::ScrollMethod>,
    disable_while_typing: bool,
    send_events: libinput::SendEventsMode,
}

/// What a pointing device tells us beyond Smithay's gesture capability.
pub(super) trait TouchpadDevice {
    fn supports_tapping(&self) -> bool;
    fn touchpad_defaults(&self) -> TouchpadDefaults;
}

impl TouchpadDevice for libinput::Device {
    fn supports_tapping(&self) -> bool {
        self.config_tap_finger_count() > 0
    }

    fn touchpad_defaults(&self) -> TouchpadDefaults {
        TouchpadDefaults {
            tap: self.config_tap_default_enabled(),
            tap_drag: self.config_tap_default_drag_enabled(),
            drag_lock: self.config_tap_default_drag_lock_enabled(),
            tap_button_map: self.config_tap_default_button_map(),
            click_method: self.config_click_default_method(),
            scroll_method: self.config_scroll_default_method(),
            disable_while_typing: self.config_dwt_default_enabled(),
            // The input crate exposes only the current send-events mode.
            send_events: self.config_send_events_mode(),
        }
    }
}

impl TouchpadDefaults {
    fn settings(&self, options: TouchpadOptions) -> impl Iterator<Item = Setting> {
        let drag_lock = match options.drag_lock {
            Some(true) => libinput::DragLockState::EnabledTimeout,
            Some(false) => libinput::DragLockState::Disabled,
            None => self.drag_lock,
        };
        let tap_button_map = options.tap_button_map.map(|map| match map {
            TapButtonMap::Lrm => libinput::TapButtonMap::LeftRightMiddle,
            TapButtonMap::Lmr => libinput::TapButtonMap::LeftMiddleRight,
        });
        let click_method = options.click_method.map(|method| match method {
            ClickMethod::ButtonAreas => libinput::ClickMethod::ButtonAreas,
            ClickMethod::Clickfinger => libinput::ClickMethod::Clickfinger,
        });
        let scroll_method = options.scroll_method.map(|method| match method {
            ScrollMethod::TwoFinger => libinput::ScrollMethod::TwoFinger,
            ScrollMethod::Edge => libinput::ScrollMethod::Edge,
            ScrollMethod::NoScroll => libinput::ScrollMethod::NoScroll,
            ScrollMethod::OnButtonDown => libinput::ScrollMethod::OnButtonDown,
        });
        let send_events = match options.send_events {
            Some(SendEvents::Enabled) => libinput::SendEventsMode::ENABLED,
            Some(SendEvents::Disabled) => libinput::SendEventsMode::DISABLED,
            Some(SendEvents::DisabledOnExternalMouse) => {
                libinput::SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE
            }
            None => self.send_events,
        };
        [
            Some(Setting::Tap(options.tap.unwrap_or(self.tap))),
            Some(Setting::TapDrag(options.tap_drag.unwrap_or(self.tap_drag))),
            Some(Setting::DragLock(drag_lock)),
            tap_button_map
                .or(self.tap_button_map)
                .map(Setting::TapButtonMap),
            click_method.or(self.click_method).map(Setting::ClickMethod),
            scroll_method
                .or(self.scroll_method)
                .map(Setting::ScrollMethod),
            Some(Setting::DisableWhileTyping(
                options
                    .disable_while_typing
                    .unwrap_or(self.disable_while_typing),
            )),
            Some(Setting::SendEvents(send_events)),
        ]
        .into_iter()
        .flatten()
    }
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

/// Applies the overrides and restores omitted touchpad options. Returns rejected settings in order.
pub(super) fn configure(
    device: &mut impl Configurable,
    settings: &DeviceSettings,
    defaults: Option<&TouchpadDefaults>,
) -> Vec<(Setting, SettingError)> {
    let DeviceSettings {
        accel_profile,
        accel_speed,
        natural_scroll,
        touchpad,
    } = *settings;
    [
        accel_profile.map(Setting::AccelProfile),
        accel_speed.map(Setting::AccelSpeed),
        natural_scroll.map(Setting::NaturalScroll),
    ]
    .into_iter()
    .flatten()
    .chain(
        defaults
            .zip(touchpad)
            .into_iter()
            .flat_map(|(defaults, options)| defaults.settings(options)),
    )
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
            Setting::TapDrag(on) => self.config_tap_set_drag_enabled(on),
            Setting::DragLock(state) => self.config_tap_set_drag_lock_enabled(state),
            Setting::TapButtonMap(map) => self.config_tap_set_button_map(map),
            Setting::ClickMethod(method) => self.config_click_set_method(method),
            Setting::ScrollMethod(method) => self.config_scroll_set_method(method),
            Setting::DisableWhileTyping(on) => self.config_dwt_set_enabled(on),
            Setting::SendEvents(mode) => self.config_send_events_set_mode(mode),
        };
        result.map_err(|e| match e {
            libinput::DeviceConfigError::Unsupported => SettingError::Unsupported,
            libinput::DeviceConfigError::Invalid => SettingError::Invalid,
        })
    }
}

#[cfg(test)]
pub(super) const TEST_DEFAULTS: TouchpadDefaults = TouchpadDefaults {
    tap: false,
    tap_drag: true,
    drag_lock: libinput::DragLockState::Disabled,
    tap_button_map: Some(libinput::TapButtonMap::LeftRightMiddle),
    click_method: Some(libinput::ClickMethod::ButtonAreas),
    scroll_method: Some(libinput::ScrollMethod::Edge),
    disable_while_typing: true,
    send_events: libinput::SendEventsMode::ENABLED,
};

#[cfg(test)]
mod tests {
    use super::{Configurable, Setting, SettingError, TEST_DEFAULTS, configure, libinput};
    use crate::input::device::{
        AccelProfile, ClickMethod, DeviceSettings, ScrollMethod, SendEvents, TapButtonMap,
        TouchpadOptions,
    };

    /// A device that records what it takes and refuses what it does not support.
    #[derive(Default)]
    struct FakeDevice {
        accel: bool,
        natural_scroll: bool,
        reject: Option<Setting>,
        taken: Vec<Setting>,
    }

    impl Configurable for FakeDevice {
        fn set(&mut self, setting: Setting) -> Result<(), SettingError> {
            let supported = match setting {
                Setting::AccelProfile(_) | Setting::AccelSpeed(_) => self.accel,
                Setting::NaturalScroll(_) => self.natural_scroll,
                _ => self.reject != Some(setting),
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

    const POINTER: DeviceSettings = DeviceSettings {
        accel_profile: Some(AccelProfile::Flat),
        accel_speed: Some(0.5),
        natural_scroll: Some(true),
        touchpad: None,
    };

    #[test]
    fn a_device_takes_each_setting_it_supports() {
        let mut pointer = FakeDevice {
            accel: true,
            natural_scroll: true,
            ..FakeDevice::default()
        };
        assert!(configure(&mut pointer, &POINTER, None).is_empty());
        assert_eq!(
            pointer.taken,
            [
                Setting::AccelProfile(AccelProfile::Flat),
                Setting::AccelSpeed(0.5),
                Setting::NaturalScroll(true),
            ]
        );
    }

    #[test]
    fn a_setting_a_device_does_not_take_leaves_the_others_set() {
        let mut mouse = FakeDevice {
            accel: true,
            ..FakeDevice::default()
        };
        let refused = configure(&mut mouse, &POINTER, None);
        assert_eq!(
            refused,
            [(Setting::NaturalScroll(true), SettingError::Unsupported)]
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
            configure(&mut odd, &speed, None),
            [(Setting::AccelSpeed(2.0), SettingError::Invalid)]
        );
    }

    #[test]
    fn nothing_given_changes_nothing() {
        let mut device = FakeDevice {
            accel: true,
            natural_scroll: true,
            ..FakeDevice::default()
        };
        assert!(configure(&mut device, &DeviceSettings::default(), None).is_empty());
        assert!(device.taken.is_empty());
    }

    #[test]
    fn removing_touchpad_overrides_restores_the_devices_own_defaults() {
        let mut device = FakeDevice::default();
        let mut settings = DeviceSettings {
            touchpad: Some(TouchpadOptions {
                tap: Some(true),
                tap_drag: Some(false),
                drag_lock: Some(true),
                tap_button_map: Some(TapButtonMap::Lmr),
                click_method: Some(ClickMethod::Clickfinger),
                scroll_method: Some(ScrollMethod::TwoFinger),
                disable_while_typing: Some(false),
                send_events: Some(SendEvents::DisabledOnExternalMouse),
            }),
            ..DeviceSettings::default()
        };
        assert!(configure(&mut device, &settings, Some(&TEST_DEFAULTS)).is_empty());
        assert_eq!(
            device.taken,
            [
                Setting::Tap(true),
                Setting::TapDrag(false),
                Setting::DragLock(libinput::DragLockState::EnabledTimeout),
                Setting::TapButtonMap(libinput::TapButtonMap::LeftMiddleRight),
                Setting::ClickMethod(libinput::ClickMethod::Clickfinger),
                Setting::ScrollMethod(libinput::ScrollMethod::TwoFinger),
                Setting::DisableWhileTyping(false),
                Setting::SendEvents(libinput::SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE),
            ]
        );
        device.taken.clear();
        settings.touchpad = Some(TouchpadOptions::default());
        assert!(configure(&mut device, &settings, Some(&TEST_DEFAULTS)).is_empty());
        assert_eq!(
            device.taken,
            [
                Setting::Tap(false),
                Setting::TapDrag(true),
                Setting::DragLock(libinput::DragLockState::Disabled),
                Setting::TapButtonMap(libinput::TapButtonMap::LeftRightMiddle),
                Setting::ClickMethod(libinput::ClickMethod::ButtonAreas),
                Setting::ScrollMethod(libinput::ScrollMethod::Edge),
                Setting::DisableWhileTyping(true),
                Setting::SendEvents(libinput::SendEventsMode::ENABLED),
            ]
        );
    }

    #[test]
    fn touchpad_send_events_changes_independently_of_tapping() {
        let mut device = FakeDevice::default();
        for (send_events, mode) in [
            (SendEvents::Disabled, libinput::SendEventsMode::DISABLED),
            (SendEvents::Enabled, libinput::SendEventsMode::ENABLED),
        ] {
            let settings = DeviceSettings {
                touchpad: Some(TouchpadOptions {
                    send_events: Some(send_events),
                    ..TouchpadOptions::default()
                }),
                ..DeviceSettings::default()
            };
            device.taken.clear();
            assert!(configure(&mut device, &settings, Some(&TEST_DEFAULTS)).is_empty());
            assert!(device.taken.contains(&Setting::Tap(TEST_DEFAULTS.tap)));
            assert!(device.taken.contains(&Setting::SendEvents(mode)));
        }
    }

    #[test]
    fn unsupported_touchpad_options_leave_other_settings_and_defaults_intact() {
        let click = Setting::ClickMethod(libinput::ClickMethod::Clickfinger);
        let mut device = FakeDevice {
            reject: Some(click),
            ..FakeDevice::default()
        };
        let defaults = super::TouchpadDefaults {
            tap: true,
            click_method: None,
            send_events: libinput::SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE,
            ..TEST_DEFAULTS
        };
        let settings = DeviceSettings {
            touchpad: Some(TouchpadOptions {
                click_method: Some(ClickMethod::Clickfinger),
                ..TouchpadOptions::default()
            }),
            ..DeviceSettings::default()
        };
        assert_eq!(
            configure(&mut device, &settings, Some(&defaults)),
            [(click, SettingError::Unsupported)]
        );
        assert!(device.taken.contains(&Setting::Tap(true)));
        assert!(device.taken.contains(&Setting::SendEvents(
            libinput::SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE
        )));
    }
}
