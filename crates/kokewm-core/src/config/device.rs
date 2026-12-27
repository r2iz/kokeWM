// SPDX-License-Identifier: GPL-3.0-or-later
//! `[[input.device]]` (ADR-049): settings for the devices of a name, of a maker and model, or
//! of a kind, over those of `[input.pointer]`, `[input.touchpad]`, `[input.tablet]` and
//! `[input.touch]`.
//!
//! Every entry for a device applies. A setting comes from the first of them in the file that
//! has it, then from the section, then from the default.

use garde::Validate;
use serde::Deserialize;

use super::pattern::{NamePattern, no_nul};
use super::tablet::{TabletConfig, TabletOptions};
use super::touch::{TouchConfig, TouchOptions};
use super::{InputConfig, Problem, validate_section, wire};
use crate::input::device::{
    Calibration, DeviceSettings, Level, PointerOptions, TouchpadOptions, device_settings,
};
use crate::input::{DeviceInfo, DeviceKind};

/// One `[[input.device]]`: which devices it is for (each key it gives matches), and what it
/// sets on them.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Validate)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[cfg_attr(test, schemars(extend(
    "not" = {"properties": {"name": false, "vendor": false, "product": false, "kind": false}},
    // `DeviceRule::useless`.
    "allOf" = [
        {
            "if": {"required": ["kind"], "properties": {"kind": {"const": "mouse"}}},
            "then": {"properties": {
                "touchpad": {"maxProperties": 0}, "tablet": {"maxProperties": 0},
                "touch": {"maxProperties": 0}, "calibration": false
            }}
        },
        {
            "if": {"required": ["kind"], "properties": {"kind": {"enum": ["touchpad", "keyboard"]}}},
            "then": {"properties": {
                "tablet": {"maxProperties": 0}, "touch": {"maxProperties": 0}, "calibration": false
            }}
        },
        {
            "if": {"required": ["kind"], "properties": {"kind": {"const": "touchpad"}}},
            "then": {"properties": {"pointer": {"propertyNames": {
                "enum": ["accel_profile", "accel_speed", "natural_scroll"]
            }}}}
        },
        {
            "if": {"required": ["kind"], "properties": {"kind": {"const": "tablet"}}},
            "then": {"properties": {
                "pointer": {"maxProperties": 0}, "touchpad": {"maxProperties": 0},
                "touch": {"maxProperties": 0}
            }}
        },
        {
            "if": {"required": ["kind"], "properties": {"kind": {"const": "touchscreen"}}},
            "then": {"properties": {
                "pointer": {"maxProperties": 0}, "touchpad": {"maxProperties": 0},
                "tablet": {"maxProperties": 0}
            }}
        }
    ]
)))]
#[serde(default, deny_unknown_fields)]
#[garde(custom(DeviceRule::is_sound))]
pub(crate) struct DeviceRule {
    /// Match the entire name of the device, as `kokectl input-devices` shows it. An asterisk
    /// matches any sequence of characters.
    #[garde(inner(custom(not_empty)))]
    #[cfg_attr(test, schemars(extend("pattern" = r"^[^\u0000]+$")))]
    name: Option<NamePattern>,
    /// Match the USB or Bluetooth vendor (0x056a).
    #[garde(skip)]
    vendor: Option<u16>,
    /// Match the USB or Bluetooth product.
    #[garde(skip)]
    product: Option<u16>,
    /// Match the kind of device. `mouse` is every pointing device that is no touchpad.
    #[garde(skip)]
    kind: Option<DeviceKind>,
    /// Correct where the device points: [a, b, c, d, e, f] turns the place x, y (from 0 to 1
    /// across the device) into a*x + b*y + c, d*x + e*y + f. By default as udev's
    /// LIBINPUT_CALIBRATION_MATRIX says, which this replaces.
    #[garde(inner(custom(sound_calibration)))]
    calibration: Option<Calibration>,
    /// The settings of `[input.pointer]`.
    #[garde(dive)]
    #[serde(deserialize_with = "wire::table")]
    pointer: PointerOptions,
    /// The settings of `[input.touchpad]`.
    #[garde(dive)]
    #[serde(deserialize_with = "wire::table")]
    touchpad: TouchpadOptions,
    /// The settings of `[input.tablet]`.
    #[garde(skip)]
    #[serde(deserialize_with = "wire::table")]
    tablet: TabletOptions,
    /// The settings of `[input.touch]`.
    #[garde(skip)]
    #[serde(deserialize_with = "wire::table")]
    touch: TouchOptions,
}

fn not_empty(pattern: &NamePattern, context: &()) -> garde::Result {
    if pattern.as_str().is_empty() {
        return Err(garde::Error::new("expected a device's name"));
    }
    no_nul(pattern.as_str(), context)
}

fn sound_calibration(calibration: &Calibration, _: &()) -> garde::Result {
    if calibration.is_sound() {
        return Ok(());
    }
    Err(garde::Error::new(
        "expected six numbers that leave some of the device on itself ([1, 0, 0, 0, 1, 0] changes nothing)",
    ))
}

impl DeviceRule {
    /// Refuses an entry for every device.
    fn is_sound(&self, _: &()) -> garde::Result {
        if self.name.is_none()
            && self.vendor.is_none()
            && self.product.is_none()
            && self.kind.is_none()
        {
            return Err(garde::Error::new(
                "an entry needs name, vendor, product or kind (it would be for every device)",
            ));
        }
        Ok(())
    }

    /// The keys of the settings it gives that no device of its kind takes.
    fn useless(&self) -> impl Iterator<Item = &'static str> {
        let taken: &[&str] = match self.kind {
            None => &["pointer", "touchpad", "tablet", "touch", "calibration"],
            Some(DeviceKind::Mouse) => &["pointer"],
            Some(DeviceKind::Touchpad | DeviceKind::Keyboard) => &["pointer", "touchpad"],
            Some(DeviceKind::Tablet) => &["tablet", "calibration"],
            Some(DeviceKind::Touchscreen) => &["touch", "calibration"],
        };
        // A touchpad takes only some of the pointer's settings.
        let pointers_only = matches!(self.kind, Some(DeviceKind::Touchpad))
            && self.pointer.has_settings_of_its_own();
        [
            ("pointer", self.pointer != PointerOptions::default()),
            ("touchpad", self.touchpad != TouchpadOptions::default()),
            ("tablet", self.tablet != TabletOptions::default()),
            ("touch", self.touch != TouchOptions::default()),
            ("calibration", self.calibration.is_some()),
        ]
        .into_iter()
        .filter(move |(key, given)| *given && !taken.contains(key))
        .map(|(key, _)| key)
        .chain(pointers_only.then_some("pointer"))
    }

    pub(super) fn check(&self, index: usize, problems: &mut Vec<Problem>) {
        let path = format!("input.device[{index}]");
        validate_section(&path, self, problems);
        self.tablet.validate(&format!("{path}.tablet"), problems);
        self.touch.validate(&format!("{path}.touch"), problems);
        problems.extend(self.useless().map(|key| Problem {
            path: format!("{path}.{key}"),
            message: "a device of this kind takes no such settings".into(),
        }));
    }

    /// Whether it is for `device`.
    fn is_for(&self, device: &DeviceInfo) -> bool {
        let id = |wanted: Option<u16>, of: fn((u32, u32)) -> u32| {
            wanted.is_none_or(|wanted| device.usb_id.map(of) == Some(u32::from(wanted)))
        };
        self.name
            .as_ref()
            .is_none_or(|name| name.matches(device.name.as_str()))
            && id(self.vendor, |(vendor, _)| vendor)
            && id(self.product, |(_, product)| product)
            && self.kind.is_none_or(|kind| device.is(kind))
    }
}

impl InputConfig {
    /// The entries for `device` with their places in the file, the one that decides first.
    pub(crate) fn rules_for(
        &self,
        device: &DeviceInfo,
    ) -> impl DoubleEndedIterator<Item = (usize, &DeviceRule)> {
        (self.devices.iter().enumerate()).filter(|(_, rule)| rule.is_for(device))
    }

    /// What the backend sets `device` to.
    pub(crate) fn device_settings(&self, device: &DeviceInfo) -> DeviceSettings {
        let entries = self.rules_for(device).map(|(_, rule)| Level {
            calibration: rule.calibration,
            pointer: &rule.pointer,
            touchpad: &rule.touchpad,
        });
        let sections = Level {
            calibration: None,
            pointer: &self.pointer,
            touchpad: &self.touchpad,
        };
        device_settings(device, entries.chain([sections]))
    }

    /// What `device` is set to as a drawing tablet.
    pub(crate) fn tablet_settings(&self, device: &DeviceInfo) -> TabletConfig {
        self.rules_for(device)
            .rev()
            .fold(self.tablet.clone(), |below, (_, rule)| {
                rule.tablet.over(below)
            })
    }

    /// What `device` is set to as a touch screen.
    pub(crate) fn touch_settings(&self, device: &DeviceInfo) -> TouchConfig {
        self.rules_for(device)
            .rev()
            .fold(self.touch.clone(), |below, (_, rule)| {
                rule.touch.over(below)
            })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use crate::config::{Config, ConfigError, parse};
    use crate::input::accel::AccelProfile;
    use crate::input::device::{Calibration, DeviceSettings};
    use crate::input::tablet::TabletInfo;
    use crate::input::{DeviceId, DeviceInfo};

    fn mouse(name: &str, usb_id: (u32, u32)) -> DeviceInfo {
        DeviceInfo {
            pointer: true,
            usb_id: Some(usb_id),
            ..DeviceInfo::new(DeviceId(1), name)
        }
    }

    fn touchpad() -> DeviceInfo {
        DeviceInfo {
            touchpad: true,
            ..mouse("ELAN Touchpad", (0x04f3, 0x31b9))
        }
    }

    fn tablet(name: &str) -> DeviceInfo {
        DeviceInfo {
            usb_id: Some((0x056a, 0x0390)),
            tablet: Some(TabletInfo::default()),
            ..DeviceInfo::new(DeviceId(1), name)
        }
    }

    fn touch_screen(name: &str) -> DeviceInfo {
        DeviceInfo {
            usb_id: Some((0x056a, 0x0391)),
            touch: true,
            ..DeviceInfo::new(DeviceId(1), name)
        }
    }

    fn entries_for(config: &Config, device: &DeviceInfo) -> Vec<usize> {
        config.input.rules_for(device).map(|(i, _)| i).collect()
    }

    #[test]
    fn an_entry_is_for_the_devices_that_match_all_it_gives() {
        let config = parse(
            r#"
            [[input.device]]
            name = "Wacom*"
            [[input.device]]
            vendor = 0x046d
            [[input.device]]
            vendor = 0x046d
            product = 0xc08b
            [[input.device]]
            kind = "touchpad"
            [[input.device]]
            kind = "tablet"
            name = "*Cintiq*"
            [[input.device]]
            kind = "keyboard"
            [[input.device]]
            kind = "touchscreen"
            "#,
        )
        .expect("valid");
        let with_a_trackpoint = DeviceInfo {
            keyboard: true,
            ..mouse("a keyboard", (0, 0))
        };
        for (device, entries) in [
            (mouse("Logitech G502", (0x046d, 0xc08b)), &[1, 2][..]),
            (mouse("Logitech MX", (0x046d, 0xb034)), &[1]),
            (mouse("Another", (0xc08b, 0x046d)), &[]),
            (touchpad(), &[3]),
            (tablet("Wacom Cintiq 16 Pen"), &[0, 4]),
            (tablet("Wacom Intuos Pro M Pen"), &[0]),
            (with_a_trackpoint, &[5]),
            (touch_screen("Wacom Cintiq 16 Finger"), &[0, 6]),
            (DeviceInfo::new(DeviceId(1), "without an id"), &[]),
        ] {
            assert_eq!(entries_for(&config, &device), entries, "{}", device.name);
        }
    }

    /// Setting by setting: the first entry in the file, then the sections. An entry's pointer
    /// settings come before the section of the touchpads.
    #[test]
    fn the_first_entry_that_has_a_setting_decides_it() {
        let config = parse(
            r#"
            [input.pointer]
            accel_profile = "flat"
            [input.touchpad]
            accel_speed = 0.1
            tap = true

            [[input.device]]
            name = "ELAN*"
            pointer = { accel_speed = 0.5 }
            [[input.device]]
            kind = "touchpad"
            pointer = { natural_scroll = true }
            touchpad = { accel_speed = 0.75, tap = false }
            "#,
        )
        .expect("valid");
        assert_eq!(
            config.input.device_settings(&touchpad()),
            DeviceSettings {
                accel_profile: Some(AccelProfile::Flat),
                accel_speed: Some(0.5),
                natural_scroll: Some(true),
                tap: Some(false),
                ..DeviceSettings::default()
            }
        );
        let other = DeviceInfo {
            touchpad: true,
            ..mouse("Synaptics", (0x06cb, 1))
        };
        assert_eq!(
            config.input.device_settings(&other).accel_speed,
            Some(0.75),
            "a touchpad's own before the pointer's in one entry"
        );
        assert_eq!(
            config.input.device_settings(&mouse("a mouse", (1, 1))),
            DeviceSettings {
                accel_profile: Some(AccelProfile::Flat),
                accel_speed: Some(0.0),
                natural_scroll: Some(false),
                ..DeviceSettings::default()
            }
        );
    }

    #[test]
    fn a_tablet_takes_its_entries_over_the_section() {
        let config = parse(
            r#"
            [input.tablet]
            output = "DP-1"
            left_handed = true
            buttons = ["middle", "none", "none"]

            [[input.device]]
            name = "*Cintiq*"
            tablet = { output = "DP-2", relative = false }
            [[input.device]]
            vendor = 0x056a
            tablet = { output = "focused", left_handed = false, pressure_range = [0.1, 0.9] }
            "#,
        )
        .expect("valid");
        let cintiq = config.input.tablet_settings(&tablet("Wacom Cintiq 16 Pen"));
        assert_eq!(cintiq.output, "DP-2");
        assert_eq!(cintiq.relative, Some(false));
        assert!(!cintiq.left_handed);
        assert_eq!(cintiq.pressure_range, [0.1, 0.9]);
        assert_eq!(cintiq.pen_buttons(), [Some(0x112), None, None]);
        let intuos = config.input.tablet_settings(&tablet("Wacom Intuos"));
        assert_eq!(intuos.output, "focused");
        let another = DeviceInfo {
            usb_id: None,
            ..tablet("Another")
        };
        assert_eq!(config.input.tablet_settings(&another), config.input.tablet);
    }

    #[test]
    fn a_touch_screen_takes_its_entries_over_the_section() {
        let config = parse(
            r#"
            [input.touch]
            output = "DP-1"

            [[input.device]]
            name = "*Cintiq*"
            touch = { output = "DP-2" }
            [[input.device]]
            kind = "touchscreen"
            touch = { output = "layout", enabled = false }
            calibration = [0, -1, 1, 1, 0, 0]
            "#,
        )
        .expect("valid");
        let cintiq = touch_screen("Wacom Cintiq 16 Finger");
        let set = config.input.touch_settings(&cintiq);
        assert_eq!((set.enabled, set.output.as_str()), (false, "DP-2"));
        let turned = Calibration([0.0, -1.0, 1.0, 1.0, 0.0, 0.0]);
        let set = config.input.device_settings(&cintiq);
        assert_eq!(set.calibration, Some(turned));
        let set = config
            .input
            .touch_settings(&touch_screen("ELAN Touchscreen"));
        assert_eq!((set.enabled, set.output.as_str()), (false, "layout"));
    }

    #[test]
    fn a_tablet_is_calibrated_by_the_first_entry_that_does() {
        let config = parse(
            r#"
            [[input.device]]
            name = "*Cintiq*"
            tablet = { output = "DP-2" }
            [[input.device]]
            vendor = 0x056a
            calibration = [1, 0, 0.02, 0, 1.5, -0.01]
            [[input.device]]
            kind = "tablet"
            calibration = [0, -1, 1, 1, 0, 0]
            "#,
        )
        .expect("valid");
        let cintiq = config.input.device_settings(&tablet("Wacom Cintiq 16 Pen"));
        let of_wacom = Calibration([1.0, 0.0, 0.02, 0.0, 1.5, -0.01]);
        assert_eq!(cintiq.calibration, Some(of_wacom));
        let mouse = config.input.device_settings(&mouse("a mouse", (1, 1)));
        assert_eq!(mouse.calibration, None);
    }

    #[test]
    fn a_mistake_is_reported_at_its_entry_and_key() {
        for (entry, paths) in [
            ("", &["input.device[1]"][..]),
            ("tap = true", &["input.device[1]", "input.device[1].tap"]),
            ("name = ''", &["input.device[1].name"]),
            ("name = \"a\\u0000b\"", &["input.device[1].name"]),
            ("vendor = 65536", &["input.device[1].vendor"]),
            ("vendor = '056a'", &["input.device[1].vendor"]),
            ("kind = 'trackball'", &["input.device[1].kind"]),
            (
                "name = 'x'\npointer = { accel_speed = 2 }\ntouchpad = { accel_speed = nan }",
                &[
                    "input.device[1].pointer.accel_speed",
                    "input.device[1].touchpad.accel_speed",
                ],
            ),
            (
                "name = 'x'\npointer = { tap = true }",
                &["input.device[1].pointer.tap"],
            ),
            (
                "name = 'x'\ntablet = { area = [0, 0, 2, 1], output = '' }",
                &[
                    "input.device[1].tablet.area",
                    "input.device[1].tablet.output",
                ],
            ),
            (
                "name = 'x'\ncalibration = [1, 0, 0, 0, 1]",
                &["input.device[1].calibration"],
            ),
            (
                "name = 'x'\ncalibration = [1, 0, 0, 1, 0, 0]",
                &["input.device[1].calibration"],
            ),
            (
                "name = 'x'\ncalibration = [1, 0, nan, 0, 1, 0]",
                &["input.device[1].calibration"],
            ),
            (
                "name = 'x'\ncalibration = [1, 0, 1e30, 0, 1, 0]",
                &["input.device[1].calibration"],
            ),
            (
                "name = 'x'\ncalibration = [1e300, 0, 0, 0, 1, 0]",
                &["input.device[1].calibration"],
            ),
            (
                "kind = 'touchpad'\ncalibration = [1, 0, 0, 0, 1, 0]",
                &["input.device[1].calibration"],
            ),
            (
                "kind = 'mouse'\npointer = { accel_speed = 0 }\ntouchpad = { tap = true }",
                &["input.device[1].touchpad"],
            ),
            (
                "kind = 'tablet'\npointer = { accel_speed = 0 }",
                &["input.device[1].pointer"],
            ),
            (
                "kind = 'touchpad'\npointer = { accel_speed = 0, left_handed = true }",
                &["input.device[1].pointer"],
            ),
            (
                "kind = 'touchpad'\ntablet = { left_handed = true }",
                &["input.device[1].tablet"],
            ),
            (
                "kind = 'tablet'\ntouch = { enabled = false }",
                &["input.device[1].touch"],
            ),
            (
                "kind = 'touchscreen'\ntouch = { output = '' }",
                &["input.device[1].touch.output"],
            ),
            (
                "kind = 'touchscreen'\npointer = { accel_speed = 0 }",
                &["input.device[1].pointer"],
            ),
        ] {
            let text = format!("[[input.device]]\nname = 'fine'\n[[input.device]]\n{entry}");
            let Err(ConfigError::Invalid(problems)) = parse(&text) else {
                panic!("{entry} was taken");
            };
            let found: BTreeSet<_> = problems.iter().map(|p| p.path.as_str()).collect();
            assert_eq!(
                found,
                paths.iter().copied().collect(),
                "{entry}: {problems:?}"
            );
        }
    }

    #[test]
    fn an_entry_for_every_device_is_told_what_it_needs_beside_other_mistakes() {
        let Err(ConfigError::Invalid(problems)) = parse("[[input.device]]\ntap = true") else {
            panic!("it was taken");
        };
        assert_eq!(problems[0].path, "input.device[0]");
        assert_eq!(
            problems[0].message,
            "needs one of kind, name, product, vendor"
        );
    }

    #[test]
    fn a_wrong_kind_is_told_the_kinds_there_are() {
        let text = "[[input.device]]\nkind = 'trackball'";
        let Err(ConfigError::Invalid(problems)) = parse(text) else {
            panic!("it was taken");
        };
        for kind in ["mouse", "touchpad", "tablet", "touchscreen", "keyboard"] {
            assert!(problems[0].message.contains(kind), "{problems:?}");
        }
    }
}
