// SPDX-License-Identifier: GPL-3.0-or-later
//! What tells an input device from the others (ADR-049): its name, the ids of its maker and
//! model, what it can do, and whether it is a part of the machine. Settings are chosen by it
//! (`config::device`), and a device with a picture under it is mapped by it.

use std::fmt;

use unicode_general_category::{GeneralCategory, get_general_category};

use super::switch::Switch;
use super::{DeviceId, tablet};

/// An input device while it is plugged in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DeviceInfo {
    pub(crate) id: DeviceId,
    pub(crate) name: DeviceName,
    /// Its vendor and product, as on USB and Bluetooth.
    pub(crate) usb_id: Option<(u32, u32)>,
    pub(crate) integration: Integration,
    /// The size of its active area in millimetres, if it says.
    pub(crate) size_mm: Option<[f64; 2]>,
    pub(crate) keyboard: bool,
    pub(crate) pointer: bool,
    pub(crate) touchpad: bool,
    /// Fingers touch the picture on it.
    pub(crate) touch: bool,
    /// The buttons and rings on a drawing tablet.
    pub(crate) pad: bool,
    /// It tells whether a laptop's lid is closed.
    pub(crate) lid: bool,
    /// It tells whether a laptop is folded to a tablet.
    pub(crate) tablet_mode: bool,
    /// What it is as a drawing tablet, if it is one.
    pub(crate) tablet: Option<tablet::TabletInfo>,
}

impl DeviceInfo {
    /// A device that says nothing but its `name`.
    pub(crate) fn new(id: DeviceId, name: &str) -> Self {
        Self {
            id,
            name: DeviceName::new(name),
            usb_id: None,
            integration: Integration::default(),
            size_mm: None,
            keyboard: false,
            pointer: false,
            touchpad: false,
            touch: false,
            pad: false,
            lid: false,
            tablet_mode: false,
            tablet: None,
        }
    }

    /// The switches it has.
    pub(crate) fn switches(&self) -> impl Iterator<Item = Switch> {
        [
            (self.lid, Switch::Lid),
            (self.tablet_mode, Switch::TabletMode),
        ]
        .into_iter()
        .filter_map(|(has, switch)| has.then_some(switch))
    }

    /// Whether it is of `kind`; it may be of more than one (a keyboard with a trackpoint).
    pub(crate) fn is(&self, kind: DeviceKind) -> bool {
        match kind {
            DeviceKind::Mouse => self.pointer && !self.touchpad,
            DeviceKind::Touchpad => self.touchpad,
            DeviceKind::Tablet => self.tablet.is_some(),
            DeviceKind::Touchscreen => self.touch,
            DeviceKind::Keyboard => self.keyboard,
        }
    }
}

/// The kinds of devices that settings can be for. A mouse is every device that moves the
/// pointer and is no touchpad: a trackball and a trackpoint too.
#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
pub(crate) enum DeviceKind {
    Mouse,
    Touchpad,
    Tablet,
    Touchscreen,
    Keyboard,
}

/// Whether a device is a part of the machine.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Integration {
    #[default]
    Unknown,
    Internal,
    External,
}

/// The name a device gives itself, safe to print: anyone can plug in a device of any name, so
/// what would not show as it is (control characters, marks that reorder the text) is
/// [`DeviceName::REPLACED`], and a long one is cut.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct DeviceName(Box<str>);

impl DeviceName {
    /// The kernel cuts the names of virtual devices at 80 bytes.
    const LONGEST: usize = 128;
    const REPLACED: char = '\u{fffd}';

    pub(crate) fn new(raw: &str) -> Self {
        let shown = |c| {
            let hidden = matches!(
                get_general_category(c),
                GeneralCategory::Control
                    | GeneralCategory::Format
                    | GeneralCategory::LineSeparator
                    | GeneralCategory::ParagraphSeparator
            );
            if hidden { Self::REPLACED } else { c }
        };
        let name: String = raw.chars().take(Self::LONGEST).map(shown).collect();
        Self(name.into())
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DeviceName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for DeviceName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

#[cfg(test)]
mod tests {
    use super::{DeviceId, DeviceInfo, DeviceKind, DeviceName};
    use crate::input::tablet::TabletInfo;

    #[test]
    fn a_name_has_nothing_that_would_not_show_as_it_is() {
        for (raw, name) in [
            ("Wacom Cintiq 16 Pen", "Wacom Cintiq 16 Pen"),
            ("ペンタブレット", "ペンタブレット"),
            ("a\u{1b}[2Jb", "a\u{fffd}[2Jb"),
            ("a\nb\u{9b}c\u{7f}", "a\u{fffd}b\u{fffd}c\u{fffd}"),
            ("a\u{202e}b\u{2028}c", "a\u{fffd}b\u{fffd}c"),
        ] {
            assert_eq!(DeviceName::new(raw).as_str(), name, "{raw:?}");
        }
        let long = "x".repeat(1000);
        assert_eq!(DeviceName::new(&long).as_str().len(), 128);
    }

    #[test]
    fn a_device_may_be_of_more_than_one_kind() {
        use DeviceKind::{Keyboard, Mouse, Tablet, Touchpad, Touchscreen};
        let device = || DeviceInfo::new(DeviceId(1), "a device");
        for (device, kinds) in [
            (device(), &[][..]),
            (
                DeviceInfo {
                    pointer: true,
                    ..device()
                },
                &[Mouse],
            ),
            (
                DeviceInfo {
                    pointer: true,
                    touchpad: true,
                    ..device()
                },
                &[Touchpad],
            ),
            (
                DeviceInfo {
                    keyboard: true,
                    pointer: true,
                    ..device()
                },
                &[Mouse, Keyboard],
            ),
            (
                DeviceInfo {
                    tablet: Some(TabletInfo::default()),
                    ..device()
                },
                &[Tablet],
            ),
            (
                DeviceInfo {
                    touch: true,
                    ..device()
                },
                &[Touchscreen],
            ),
        ] {
            let of: Vec<_> = [Mouse, Touchpad, Tablet, Touchscreen, Keyboard]
                .into_iter()
                .filter(|&kind| device.is(kind))
                .collect();
            assert_eq!(of, kinds, "{device:?}");
        }
    }
}
