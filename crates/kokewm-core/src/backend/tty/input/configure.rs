// SPDX-License-Identifier: GPL-3.0-or-later
//! Setting an input device as the app asks (m2-plan 4.10): each setting of its
//! [`DeviceSettings`] on its own, so that one the device does not support (natural
//! scrolling on a mouse without it, the tap on a touchpad without it) leaves the others set.

use smithay::reexports::input as libinput;

use crate::input::DeviceInfo;
use crate::input::accel::{AccelCurve, AccelCurves, AccelProfile};
use crate::input::device::{
    ButtonMap, Calibration, ClickMethod, DeviceSettings, DragLock, FingerDrag, ScrollMethod,
    SendEvents, Sticky,
};

/// One setting of a device.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Setting {
    Calibration(Calibration),
    AccelProfile(AccelProfile),
    AccelSpeed(f64),
    NaturalScroll(bool),
    LeftHanded(bool),
    MiddleEmulation(bool),
    ScrollMethod(ScrollMethod),
    ScrollButton(u32),
    ScrollButtonLock(bool),
    Rotation(u32),
    Tap(bool),
    TapDrag(bool),
    DragLock(DragLock),
    TapButtonMap(ButtonMap),
    FingerDrag(FingerDrag),
    ClickMethod(ClickMethod),
    ClickfingerButtonMap(ButtonMap),
    DisableWhileTyping(bool),
    DisableWhileTrackpointing(bool),
    SendEvents(SendEvents),
}

impl Setting {
    /// The settings `settings` has.
    fn of(settings: DeviceSettings) -> impl Iterator<Item = Self> {
        let DeviceSettings {
            calibration,
            accel_profile,
            accel_speed,
            natural_scroll,
            left_handed,
            middle_emulation,
            scroll_method,
            scroll_button,
            scroll_button_lock,
            rotation,
            tap,
            tap_drag,
            drag_lock,
            tap_button_map,
            finger_drag,
            click_method,
            clickfinger_button_map,
            disable_while_typing,
            disable_while_trackpointing,
            send_events,
        } = settings;
        [
            calibration.map(Self::Calibration),
            accel_profile.map(Self::AccelProfile),
            accel_speed.map(Self::AccelSpeed),
            natural_scroll.map(Self::NaturalScroll),
            left_handed.map(Self::LeftHanded),
            middle_emulation.map(Self::MiddleEmulation),
            scroll_method.map(Self::ScrollMethod),
            scroll_button.map(Self::ScrollButton),
            scroll_button_lock.map(Self::ScrollButtonLock),
            rotation.map(Self::Rotation),
            tap.map(Self::Tap),
            tap_drag.map(Self::TapDrag),
            drag_lock.map(Self::DragLock),
            tap_button_map.map(Self::TapButtonMap),
            finger_drag.map(Self::FingerDrag),
            click_method.map(Self::ClickMethod),
            clickfinger_button_map.map(Self::ClickfingerButtonMap),
            disable_while_typing.map(Self::DisableWhileTyping),
            disable_while_trackpointing.map(Self::DisableWhileTrackpointing),
            send_events.map(Self::SendEvents),
        ]
        .into_iter()
        .flatten()
    }

    /// Its key in `config.toml`.
    pub(crate) fn key(&self) -> &'static str {
        match self {
            Self::Calibration(_) => "calibration",
            Self::AccelProfile(_) => "accel_profile",
            Self::AccelSpeed(_) => "accel_speed",
            Self::NaturalScroll(_) => "natural_scroll",
            Self::LeftHanded(_) => "left_handed",
            Self::MiddleEmulation(_) => "middle_emulation",
            Self::ScrollMethod(_) => "scroll_method",
            Self::ScrollButton(_) => "scroll_button",
            Self::ScrollButtonLock(_) => "scroll_button_lock",
            Self::Rotation(_) => "rotation",
            Self::Tap(_) => "tap",
            Self::TapDrag(_) => "tap_drag",
            Self::DragLock(_) => "drag_lock",
            Self::TapButtonMap(_) => "tap_button_map",
            Self::FingerDrag(_) => "finger_drag",
            Self::ClickMethod(_) => "click_method",
            Self::ClickfingerButtonMap(_) => "clickfinger_button_map",
            Self::DisableWhileTyping(_) => "disable_while_typing",
            Self::DisableWhileTrackpointing(_) => "disable_while_trackpointing",
            Self::SendEvents(_) => "send_events",
        }
    }

    /// Its value as `config.toml` has it.
    pub(crate) fn value(&self) -> String {
        let word = match self {
            Self::Calibration(Calibration(matrix)) => return format!("{matrix:?}"),
            Self::AccelProfile(AccelProfile::Custom(curves)) => {
                return format!("{{ custom = {} }}", curves_value(curves));
            }
            Self::AccelSpeed(speed) => return format!("{speed:?}"),
            Self::NaturalScroll(on)
            | Self::LeftHanded(on)
            | Self::MiddleEmulation(on)
            | Self::ScrollButtonLock(on)
            | Self::Tap(on)
            | Self::TapDrag(on)
            | Self::DragLock(DragLock::Brief(on))
            | Self::DisableWhileTyping(on)
            | Self::DisableWhileTrackpointing(on) => return on.to_string(),
            Self::ScrollButton(button) => return format!("{button:#x}"),
            Self::Rotation(degrees) => return degrees.to_string(),
            Self::AccelProfile(AccelProfile::Adaptive) => "adaptive",
            Self::AccelProfile(AccelProfile::Flat) => "flat",
            Self::DragLock(DragLock::Until(Sticky::Sticky)) => "sticky",
            Self::TapButtonMap(map) | Self::ClickfingerButtonMap(map) => match map {
                ButtonMap::Lrm => "lrm",
                ButtonMap::Lmr => "lmr",
            },
            Self::FingerDrag(drag) => match drag {
                FingerDrag::Disabled => "disabled",
                FingerDrag::ThreeFinger => "three-finger",
                FingerDrag::FourFinger => "four-finger",
            },
            Self::ClickMethod(method) => match method {
                ClickMethod::ButtonAreas => "button-areas",
                ClickMethod::Clickfinger => "clickfinger",
            },
            Self::ScrollMethod(method) => match method {
                ScrollMethod::TwoFinger => "two-finger",
                ScrollMethod::Edge => "edge",
                ScrollMethod::NoScroll => "no-scroll",
                ScrollMethod::OnButtonDown => "on-button-down",
            },
            Self::SendEvents(mode) => match mode {
                SendEvents::Enabled => "enabled",
                SendEvents::Disabled => "disabled",
                SendEvents::DisabledOnExternalMouse => "disabled-on-external-mouse",
            },
        };
        format!("\"{word}\"")
    }
}

fn curves_value(AccelCurves { motion, scroll }: &AccelCurves) -> String {
    let curve = |AccelCurve { step, points }: &AccelCurve| {
        format!("{{ step = {step:?}, points = {points:?} }}")
    };
    match scroll {
        Some(scroll) => format!(
            "{{ motion = {}, scroll = {} }}",
            curve(motion),
            curve(scroll)
        ),
        None => format!("{{ motion = {} }}", curve(motion)),
    }
}

/// What a device tells of its settings.
pub(super) trait HasDefaults {
    fn supports_tapping(&self) -> bool;
    /// What it is set to by itself, asked before it is configured: the settings it has, of
    /// those the configuration can give `info`, this device.
    fn defaults(&self, info: &DeviceInfo) -> DeviceSettings;
}

impl HasDefaults for libinput::Device {
    fn supports_tapping(&self) -> bool {
        self.config_tap_finger_count() > 0
    }

    fn defaults(&self, info: &DeviceInfo) -> DeviceSettings {
        // libinput gives no matrix where it changes nothing.
        let calibration = self.config_calibration_has_matrix().then(|| {
            self.config_calibration_default_matrix()
                .map_or(Calibration::NONE, Calibration)
        });
        let any = DeviceSettings {
            calibration,
            ..DeviceSettings::default()
        };
        if !info.pointer {
            return any;
        }
        let left_handed = self.config_left_handed_is_available();
        let middle_emulation = self.config_middle_emulation_is_available();
        let pointer = DeviceSettings {
            left_handed: left_handed.then(|| self.config_left_handed_default()),
            middle_emulation: middle_emulation
                .then(|| self.config_middle_emulation_default_enabled()),
            scroll_method: self
                .config_scroll_default_method()
                .and_then(from_libinput::scroll_method),
            ..any
        };
        if !info.touchpad {
            let button_scrolls = self
                .config_scroll_methods()
                .contains(&libinput::ScrollMethod::OnButtonDown);
            let rotation = self.config_rotation_is_available();
            return DeviceSettings {
                scroll_button: button_scrolls.then(|| self.config_scroll_default_button()),
                scroll_button_lock: button_scrolls.then(|| {
                    self.config_scroll_default_button_lock()
                        == libinput::ScrollButtonLockState::Enabled
                }),
                rotation: rotation.then(|| self.config_rotation_default_angle()),
                ..pointer
            };
        }
        let tap = self.supports_tapping();
        let finger_drag = self.config_3fg_drag_get_finger_count() >= 3;
        let clickfinger = self
            .config_click_methods()
            .contains(&libinput::ClickMethod::Clickfinger);
        let typing = self.config_dwt_is_available();
        let trackpointing = self.config_dwtp_is_available();
        DeviceSettings {
            tap: tap.then(|| self.config_tap_default_enabled()),
            tap_drag: tap.then(|| self.config_tap_default_drag_enabled()),
            drag_lock: tap
                .then(|| from_libinput::drag_lock(self.config_tap_default_drag_lock_enabled())),
            tap_button_map: self
                .config_tap_default_button_map()
                .filter(|_| tap)
                .and_then(from_libinput::tap_button_map),
            finger_drag: finger_drag
                .then(|| from_libinput::finger_drag(self.config_3fg_drag_get_default_enabled())),
            click_method: self
                .config_click_default_method()
                .and_then(from_libinput::click_method),
            clickfinger_button_map: clickfinger
                .then(|| self.config_click_clickfinger_default_button_map())
                .and_then(from_libinput::clickfinger_button_map),
            disable_while_typing: typing.then(|| self.config_dwt_default_enabled()),
            disable_while_trackpointing: trackpointing.then(|| self.config_dwtp_default_enabled()),
            // The input crate exposes only the current send-events mode.
            send_events: Some(from_libinput::send_events(self.config_send_events_mode())),
            ..pointer
        }
    }
}

/// libinput's words as the configuration has them: none where it has no word for one.
mod from_libinput {
    use super::{
        ButtonMap, ClickMethod, DragLock, FingerDrag, ScrollMethod, SendEvents, Sticky, libinput,
    };

    pub(super) fn scroll_method(method: libinput::ScrollMethod) -> Option<ScrollMethod> {
        match method {
            libinput::ScrollMethod::TwoFinger => Some(ScrollMethod::TwoFinger),
            libinput::ScrollMethod::Edge => Some(ScrollMethod::Edge),
            libinput::ScrollMethod::NoScroll => Some(ScrollMethod::NoScroll),
            libinput::ScrollMethod::OnButtonDown => Some(ScrollMethod::OnButtonDown),
            _ => None,
        }
    }

    pub(super) fn drag_lock(state: libinput::DragLockState) -> DragLock {
        match state {
            libinput::DragLockState::EnabledTimeout => DragLock::Brief(true),
            libinput::DragLockState::EnabledSticky => DragLock::Until(Sticky::Sticky),
            _ => DragLock::Brief(false),
        }
    }

    pub(super) fn tap_button_map(map: libinput::TapButtonMap) -> Option<ButtonMap> {
        match map {
            libinput::TapButtonMap::LeftRightMiddle => Some(ButtonMap::Lrm),
            libinput::TapButtonMap::LeftMiddleRight => Some(ButtonMap::Lmr),
            _ => None,
        }
    }

    pub(super) fn clickfinger_button_map(map: libinput::ClickfingerButtonMap) -> Option<ButtonMap> {
        match map {
            libinput::ClickfingerButtonMap::LeftRightMiddle => Some(ButtonMap::Lrm),
            libinput::ClickfingerButtonMap::LeftMiddleRight => Some(ButtonMap::Lmr),
            _ => None,
        }
    }

    pub(super) fn finger_drag(state: libinput::ThreeFingerDragState) -> FingerDrag {
        match state {
            libinput::ThreeFingerDragState::EnabledThreeFinger => FingerDrag::ThreeFinger,
            libinput::ThreeFingerDragState::EnabledFourFinger => FingerDrag::FourFinger,
            _ => FingerDrag::Disabled,
        }
    }

    pub(super) fn click_method(method: libinput::ClickMethod) -> Option<ClickMethod> {
        match method {
            libinput::ClickMethod::ButtonAreas => Some(ClickMethod::ButtonAreas),
            libinput::ClickMethod::Clickfinger => Some(ClickMethod::Clickfinger),
            _ => None,
        }
    }

    pub(super) fn send_events(mode: libinput::SendEventsMode) -> SendEvents {
        if mode.contains(libinput::SendEventsMode::DISABLED) {
            SendEvents::Disabled
        } else if mode.contains(libinput::SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE) {
            SendEvents::DisabledOnExternalMouse
        } else {
            SendEvents::Enabled
        }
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
    fn set(&mut self, setting: &Setting) -> Result<(), SettingError>;
}

/// A setting asked of a device, and whether it took it.
pub(crate) type Outcome = (Setting, Result<(), SettingError>);

/// Sets `device` as `settings` say, and back to its own `defaults` where they say nothing.
/// Returns what was asked of it, in order.
pub(super) fn configure(
    device: &mut impl Configurable,
    settings: &DeviceSettings,
    defaults: &DeviceSettings,
) -> Vec<Outcome> {
    Setting::of(settings.clone().over(defaults.clone()))
        .map(|setting| {
            let taken = device.set(&setting);
            (setting, taken)
        })
        .collect()
}

impl Configurable for libinput::Device {
    fn set(&mut self, setting: &Setting) -> Result<(), SettingError> {
        let result = match setting {
            Setting::Calibration(Calibration(matrix)) => {
                self.config_calibration_set_matrix(*matrix)
            }
            Setting::AccelProfile(profile) => set_accel_profile(self, profile),
            Setting::AccelSpeed(speed) => self.config_accel_set_speed(*speed),
            Setting::NaturalScroll(on) => self.config_scroll_set_natural_scroll_enabled(*on),
            Setting::LeftHanded(on) => self.config_left_handed_set(*on),
            Setting::MiddleEmulation(on) => self.config_middle_emulation_set_enabled(*on),
            Setting::ScrollMethod(method) => self.config_scroll_set_method(match method {
                ScrollMethod::TwoFinger => libinput::ScrollMethod::TwoFinger,
                ScrollMethod::Edge => libinput::ScrollMethod::Edge,
                ScrollMethod::NoScroll => libinput::ScrollMethod::NoScroll,
                ScrollMethod::OnButtonDown => libinput::ScrollMethod::OnButtonDown,
            }),
            Setting::ScrollButton(button) => self.config_scroll_set_button(*button),
            Setting::ScrollButtonLock(on) => self.config_scroll_set_button_lock(if *on {
                libinput::ScrollButtonLockState::Enabled
            } else {
                libinput::ScrollButtonLockState::Disabled
            }),
            Setting::Rotation(degrees) => self.config_rotation_set_angle(*degrees),
            Setting::Tap(on) => self.config_tap_set_enabled(*on),
            Setting::TapDrag(on) => self.config_tap_set_drag_enabled(*on),
            Setting::DragLock(lock) => self.config_tap_set_drag_lock_enabled(match lock {
                DragLock::Brief(false) => libinput::DragLockState::Disabled,
                DragLock::Brief(true) => libinput::DragLockState::EnabledTimeout,
                DragLock::Until(Sticky::Sticky) => libinput::DragLockState::EnabledSticky,
            }),
            Setting::TapButtonMap(map) => self.config_tap_set_button_map(match map {
                ButtonMap::Lrm => libinput::TapButtonMap::LeftRightMiddle,
                ButtonMap::Lmr => libinput::TapButtonMap::LeftMiddleRight,
            }),
            Setting::FingerDrag(drag) => self.config_3fg_drag_set_enabled(match drag {
                FingerDrag::Disabled => libinput::ThreeFingerDragState::Disabled,
                FingerDrag::ThreeFinger => libinput::ThreeFingerDragState::EnabledThreeFinger,
                FingerDrag::FourFinger => libinput::ThreeFingerDragState::EnabledFourFinger,
            }),
            Setting::ClickMethod(method) => self.config_click_set_method(match method {
                ClickMethod::ButtonAreas => libinput::ClickMethod::ButtonAreas,
                ClickMethod::Clickfinger => libinput::ClickMethod::Clickfinger,
            }),
            Setting::ClickfingerButtonMap(map) => {
                self.config_click_clickfinger_set_button_map(match map {
                    ButtonMap::Lrm => libinput::ClickfingerButtonMap::LeftRightMiddle,
                    ButtonMap::Lmr => libinput::ClickfingerButtonMap::LeftMiddleRight,
                })
            }
            Setting::DisableWhileTyping(on) => self.config_dwt_set_enabled(*on),
            Setting::DisableWhileTrackpointing(on) => self.config_dwtp_set_enabled(*on),
            Setting::SendEvents(mode) => self.config_send_events_set_mode(match mode {
                SendEvents::Enabled => libinput::SendEventsMode::ENABLED,
                SendEvents::Disabled => libinput::SendEventsMode::DISABLED,
                SendEvents::DisabledOnExternalMouse => {
                    libinput::SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE
                }
            }),
        };
        result.map_err(|e| match e {
            libinput::DeviceConfigError::Unsupported => SettingError::Unsupported,
            libinput::DeviceConfigError::Invalid => SettingError::Invalid,
        })
    }
}

fn set_accel_profile(
    device: &mut libinput::Device,
    profile: &AccelProfile,
) -> libinput::DeviceConfigResult {
    let AccelCurves { motion, scroll } = match profile {
        AccelProfile::Adaptive => {
            return device.config_accel_set_profile(libinput::AccelProfile::Adaptive);
        }
        AccelProfile::Flat => return device.config_accel_set_profile(libinput::AccelProfile::Flat),
        AccelProfile::Custom(curves) => curves,
    };
    let config = libinput::AccelConfig::new(libinput::AccelProfile::Custom)
        .ok_or(libinput::DeviceConfigError::Unsupported)?;
    config.set_points(libinput::AccelType::Motion, motion.step, &motion.points)?;
    if let Some(scroll) = scroll {
        config.set_points(libinput::AccelType::Scroll, scroll.step, &scroll.points)?;
    }
    device.config_accel_apply(config)
}

/// The settings a touchpad has of its own, but the pointer's.
#[cfg(test)]
pub(super) fn touchpad_defaults() -> DeviceSettings {
    DeviceSettings {
        left_handed: Some(false),
        scroll_method: Some(ScrollMethod::Edge),
        tap: Some(false),
        tap_drag: Some(true),
        drag_lock: Some(DragLock::Brief(false)),
        tap_button_map: Some(ButtonMap::Lrm),
        finger_drag: Some(FingerDrag::Disabled),
        click_method: Some(ClickMethod::ButtonAreas),
        clickfinger_button_map: Some(ButtonMap::Lrm),
        disable_while_typing: Some(true),
        disable_while_trackpointing: Some(true),
        send_events: Some(SendEvents::Enabled),
        ..DeviceSettings::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{Configurable, Setting, SettingError, configure, touchpad_defaults};
    use crate::config::parse;
    use crate::input::accel::{AccelCurve, AccelCurves, AccelProfile};
    use crate::input::device::{
        ButtonMap, Calibration, ClickMethod, DeviceSettings, DragLock, FingerDrag, ScrollMethod,
        SendEvents, Sticky,
    };
    use crate::input::{DeviceId, DeviceInfo};

    /// A device that records what it takes, but not a speed out of range nor what it `lacks`.
    #[derive(Default)]
    struct FakeDevice {
        lacks: Option<Setting>,
        taken: Vec<Setting>,
    }

    impl Configurable for FakeDevice {
        fn set(&mut self, setting: &Setting) -> Result<(), SettingError> {
            if self.lacks.as_ref() == Some(setting) {
                return Err(SettingError::Unsupported);
            }
            if matches!(setting, Setting::AccelSpeed(speed) if !(-1.0..=1.0).contains(speed)) {
                return Err(SettingError::Invalid);
            }
            self.taken.push(setting.clone());
            Ok(())
        }
    }

    fn pointer_settings() -> DeviceSettings {
        DeviceSettings {
            accel_profile: Some(AccelProfile::Flat),
            accel_speed: Some(0.5),
            natural_scroll: Some(true),
            ..DeviceSettings::default()
        }
    }

    /// Sets `device` as `settings` say; what it refuses.
    fn refused(
        device: &mut FakeDevice,
        settings: &DeviceSettings,
        defaults: &DeviceSettings,
    ) -> Vec<(Setting, SettingError)> {
        configure(device, settings, defaults)
            .into_iter()
            .filter_map(|(setting, taken)| Some((setting, taken.err()?)))
            .collect()
    }

    #[test]
    fn a_device_takes_each_setting_it_supports() {
        let none = DeviceSettings::default();
        let mut pointer = FakeDevice::default();
        assert!(refused(&mut pointer, &pointer_settings(), &none).is_empty());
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
        let none = DeviceSettings::default();
        let mut mouse = FakeDevice {
            lacks: Some(Setting::NaturalScroll(true)),
            ..FakeDevice::default()
        };
        assert_eq!(
            refused(&mut mouse, &pointer_settings(), &none),
            [(Setting::NaturalScroll(true), SettingError::Unsupported)]
        );
        assert_eq!(
            mouse.taken,
            [
                Setting::AccelProfile(AccelProfile::Flat),
                Setting::AccelSpeed(0.5)
            ]
        );

        let speed = DeviceSettings {
            accel_speed: Some(2.0),
            ..DeviceSettings::default()
        };
        assert_eq!(
            refused(&mut FakeDevice::default(), &speed, &none),
            [(Setting::AccelSpeed(2.0), SettingError::Invalid)]
        );
    }

    #[test]
    fn nothing_given_changes_nothing() {
        let none = DeviceSettings::default();
        let mut device = FakeDevice::default();
        assert!(refused(&mut device, &none, &none).is_empty());
        assert!(device.taken.is_empty());
    }

    #[test]
    fn a_setting_no_longer_given_goes_back_to_the_devices_own() {
        let trackpoint = DeviceSettings {
            left_handed: Some(false),
            middle_emulation: Some(false),
            scroll_method: Some(ScrollMethod::OnButtonDown),
            scroll_button: Some(0x112),
            scroll_button_lock: Some(false),
            rotation: Some(0),
            ..DeviceSettings::default()
        };
        let configured = DeviceSettings {
            left_handed: Some(true),
            middle_emulation: Some(true),
            scroll_method: Some(ScrollMethod::NoScroll),
            scroll_button: Some(0x113),
            scroll_button_lock: Some(true),
            rotation: Some(180),
            ..DeviceSettings::default()
        };
        let mut device = FakeDevice::default();
        configure(&mut device, &configured, &trackpoint);
        assert_eq!(
            device.taken,
            [
                Setting::LeftHanded(true),
                Setting::MiddleEmulation(true),
                Setting::ScrollMethod(ScrollMethod::NoScroll),
                Setting::ScrollButton(0x113),
                Setting::ScrollButtonLock(true),
                Setting::Rotation(180),
            ]
        );
        device.taken.clear();
        configure(&mut device, &DeviceSettings::default(), &trackpoint);
        assert_eq!(
            device.taken,
            [
                Setting::LeftHanded(false),
                Setting::MiddleEmulation(false),
                Setting::ScrollMethod(ScrollMethod::OnButtonDown),
                Setting::ScrollButton(0x112),
                Setting::ScrollButtonLock(false),
                Setting::Rotation(0),
            ]
        );
    }

    fn touchpad_settings() -> DeviceSettings {
        DeviceSettings {
            left_handed: Some(true),
            scroll_method: Some(ScrollMethod::TwoFinger),
            tap: Some(true),
            tap_drag: Some(false),
            drag_lock: Some(DragLock::Until(Sticky::Sticky)),
            tap_button_map: Some(ButtonMap::Lmr),
            finger_drag: Some(FingerDrag::ThreeFinger),
            click_method: Some(ClickMethod::Clickfinger),
            clickfinger_button_map: Some(ButtonMap::Lmr),
            disable_while_typing: Some(false),
            disable_while_trackpointing: Some(false),
            send_events: Some(SendEvents::DisabledOnExternalMouse),
            ..DeviceSettings::default()
        }
    }

    #[test]
    fn removing_touchpad_overrides_restores_the_devices_own_defaults() {
        let mut device = FakeDevice::default();
        let defaults = touchpad_defaults();
        assert!(refused(&mut device, &touchpad_settings(), &defaults).is_empty());
        assert_eq!(
            device.taken,
            [
                Setting::LeftHanded(true),
                Setting::ScrollMethod(ScrollMethod::TwoFinger),
                Setting::Tap(true),
                Setting::TapDrag(false),
                Setting::DragLock(DragLock::Until(Sticky::Sticky)),
                Setting::TapButtonMap(ButtonMap::Lmr),
                Setting::FingerDrag(FingerDrag::ThreeFinger),
                Setting::ClickMethod(ClickMethod::Clickfinger),
                Setting::ClickfingerButtonMap(ButtonMap::Lmr),
                Setting::DisableWhileTyping(false),
                Setting::DisableWhileTrackpointing(false),
                Setting::SendEvents(SendEvents::DisabledOnExternalMouse),
            ]
        );
        device.taken.clear();
        assert!(refused(&mut device, &DeviceSettings::default(), &defaults).is_empty());
        assert_eq!(
            device.taken,
            [
                Setting::LeftHanded(false),
                Setting::ScrollMethod(ScrollMethod::Edge),
                Setting::Tap(false),
                Setting::TapDrag(true),
                Setting::DragLock(DragLock::Brief(false)),
                Setting::TapButtonMap(ButtonMap::Lrm),
                Setting::FingerDrag(FingerDrag::Disabled),
                Setting::ClickMethod(ClickMethod::ButtonAreas),
                Setting::ClickfingerButtonMap(ButtonMap::Lrm),
                Setting::DisableWhileTyping(true),
                Setting::DisableWhileTrackpointing(true),
                Setting::SendEvents(SendEvents::Enabled),
            ]
        );
    }

    #[test]
    fn touchpad_send_events_changes_independently_of_tapping() {
        let mut device = FakeDevice::default();
        for mode in [SendEvents::Disabled, SendEvents::Enabled] {
            let settings = DeviceSettings {
                send_events: Some(mode),
                ..DeviceSettings::default()
            };
            device.taken.clear();
            assert!(refused(&mut device, &settings, &touchpad_defaults()).is_empty());
            assert!(device.taken.contains(&Setting::Tap(false)));
            assert!(device.taken.contains(&Setting::SendEvents(mode)));
        }
    }

    #[test]
    fn unsupported_touchpad_options_leave_other_settings_and_defaults_intact() {
        let click = Setting::ClickMethod(ClickMethod::Clickfinger);
        let mut device = FakeDevice {
            lacks: Some(click.clone()),
            ..FakeDevice::default()
        };
        let defaults = DeviceSettings {
            tap: Some(true),
            click_method: None,
            send_events: Some(SendEvents::DisabledOnExternalMouse),
            ..touchpad_defaults()
        };
        let settings = DeviceSettings {
            click_method: Some(ClickMethod::Clickfinger),
            ..DeviceSettings::default()
        };
        assert_eq!(
            refused(&mut device, &settings, &defaults),
            [(click, SettingError::Unsupported)]
        );
        assert!(device.taken.contains(&Setting::Tap(true)));
        assert!((device.taken).contains(&Setting::SendEvents(SendEvents::DisabledOnExternalMouse)));
    }

    /// udev's matrix is the device's own: it is back once the configuration has none.
    #[test]
    fn a_calibration_replaces_the_devices_own_while_it_is_configured() {
        let own = Calibration([0.0, -1.0, 1.0, 1.0, 0.0, 0.0]);
        let shifted = Calibration([1.0, 0.0, 0.02, 0.0, 1.0, 0.0]);
        let calibrated = |calibration| DeviceSettings {
            calibration,
            ..DeviceSettings::default()
        };
        let mut device = FakeDevice::default();
        for (configured, taken) in [(None, own), (Some(shifted), shifted), (None, own)] {
            device.taken.clear();
            configure(&mut device, &calibrated(configured), &calibrated(Some(own)));
            assert_eq!(device.taken, [Setting::Calibration(taken)]);
        }
    }

    #[test]
    fn a_device_that_cannot_be_calibrated_says_so_only_if_asked() {
        let asked = Setting::Calibration(Calibration::NONE);
        let mut device = FakeDevice {
            lacks: Some(asked.clone()),
            ..FakeDevice::default()
        };
        let settings = DeviceSettings {
            calibration: Some(Calibration::NONE),
            ..DeviceSettings::default()
        };
        let none = DeviceSettings::default();
        assert!(configure(&mut device, &none, &none).is_empty());
        assert_eq!(
            configure(&mut device, &settings, &none),
            [(asked, Err(SettingError::Unsupported))]
        );
    }

    /// Asserts that what the list of the devices shows of `settings` can be written into the
    /// table `section` of `config.toml` for `device`, and means the same there.
    fn reads_back(section: &str, device: &DeviceInfo, settings: &DeviceSettings) {
        let text: String = Setting::of(settings.clone())
            .map(|setting| format!("{} = {}\n", setting.key(), setting.value()))
            .collect();
        let text = format!("{section}\n{text}");
        let config = parse(&text).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_eq!(config.input.device_settings(device), *settings, "{text}");
    }

    #[test]
    fn a_setting_says_its_key_and_value_as_the_configuration_has_them() {
        let mouse = DeviceInfo {
            pointer: true,
            ..DeviceInfo::new(DeviceId(1), "a mouse")
        };
        let touchpad = DeviceInfo {
            touchpad: true,
            ..mouse.clone()
        };
        let curve = |points: &[f64]| AccelCurve {
            step: 0.1,
            points: points.to_vec(),
        };
        let custom = |scroll| {
            Some(AccelProfile::Custom(AccelCurves {
                motion: curve(&[0.0, 1.0 / 3.0, 1e-7, 10_000.0]),
                scroll,
            }))
        };
        for scroll_method in [ScrollMethod::NoScroll, ScrollMethod::OnButtonDown] {
            let settings = DeviceSettings {
                accel_profile: custom(None),
                left_handed: Some(true),
                middle_emulation: Some(false),
                scroll_method: Some(scroll_method),
                scroll_button: Some(0x113),
                scroll_button_lock: Some(true),
                rotation: Some(270),
                ..pointer_settings()
            };
            reads_back("[input.pointer]", &mouse, &settings);
        }

        let pointer = pointer_settings();
        reads_back(
            "[input.touchpad]",
            &touchpad,
            &touchpad_settings().over(pointer.clone()),
        );
        let others = DeviceSettings {
            accel_profile: custom(Some(curve(&[1.0, 1.0]))),
            middle_emulation: Some(true),
            drag_lock: Some(DragLock::Brief(true)),
            finger_drag: Some(FingerDrag::FourFinger),
            ..touchpad_defaults()
        };
        reads_back("[input.touchpad]", &touchpad, &others.over(pointer));

        let calibration = Calibration([1.02, 1e-7, -1.0 / 3.0, 0.0, 1.0, 0.25]);
        let settings = DeviceSettings {
            calibration: Some(calibration),
            ..DeviceSettings::default()
        };
        let display = DeviceInfo::new(DeviceId(1), "a pen display");
        reads_back(
            "[[input.device]]\nname = 'a pen display'",
            &display,
            &settings,
        );
    }
}
