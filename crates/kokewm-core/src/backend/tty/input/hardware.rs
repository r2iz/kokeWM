// SPDX-License-Identifier: GPL-3.0-or-later
//! What a device tells of itself beyond Smithay's: its size, whether it is a part of the
//! machine, and whether a drawing tablet is a display.

use std::path::Path;

use smithay::backend::input::Device as _;
use smithay::reexports::input as libinput;
use smithay::reexports::udev;

use crate::input::Integration;
use crate::input::switch::Switch;

/// A device that knows its hardware.
pub(super) trait HardwareDevice {
    /// The size of its active area in millimetres, if it says.
    fn size_mm(&self) -> Option<[f64; 2]>;
    fn integration(&self) -> Integration;
    /// Whether what touches it touches the picture on it.
    fn is_display(&self) -> bool;
    fn has_switch(&self, switch: Switch) -> bool;
}

impl HardwareDevice for libinput::Device {
    fn size_mm(&self) -> Option<[f64; 2]> {
        self.size()
            .map(|(w, h)| [w, h])
            .filter(|size| size.iter().all(|mm| mm.is_finite() && *mm > 0.0))
    }

    fn integration(&self) -> Integration {
        let says = self
            .syspath()
            .and_then(|event| udev::Device::from_syspath(&event).ok())
            .and_then(|device| {
                Some(
                    device
                        .property_value("ID_INTEGRATION")?
                        .to_str()?
                        .to_owned(),
                )
            });
        integration(says.as_deref(), self.id_bustype())
    }

    fn is_display(&self) -> bool {
        self.syspath()
            .and_then(|event| properties(&event))
            .is_some_and(|properties| is_direct(&properties))
    }

    fn has_switch(&self, switch: Switch) -> bool {
        self.switch_has_switch(match switch {
            Switch::Lid => libinput::event::switch::Switch::Lid,
            Switch::TabletMode => libinput::event::switch::Switch::TabletMode,
        }) == Ok(true)
    }
}

/// What udev `says` (`ID_INTEGRATION`, which systemd has only lately), else what the `bus`
/// tells (the kernel's `BUS_*`). USB alone tells nothing: laptops have devices on it.
fn integration(says: Option<&str>, bus: u32) -> Integration {
    const BLUETOOTH: u32 = 0x05;
    const I8042: u32 = 0x11;
    const RS232: u32 = 0x13;
    const I2C: u32 = 0x18;
    const HOST: u32 = 0x19;
    const SPI: u32 = 0x1c;
    const RMI: u32 = 0x1d;
    match (says, bus) {
        (Some("internal"), _) => Integration::Internal,
        (Some("external"), _) | (_, BLUETOOTH) => Integration::External,
        (_, I8042 | RS232 | I2C | HOST | SPI | RMI) => Integration::Internal,
        _ => Integration::Unknown,
    }
}

/// The kernel's properties of the input device whose event node is at `event` in sysfs.
fn properties(event: &Path) -> Option<String> {
    std::fs::read_to_string(event.parent()?.join("properties")).ok()
}

/// Whether `properties` (a bitmap in hexadecimal words, the lowest last) has
/// `INPUT_PROP_DIRECT` (1).
fn is_direct(properties: &str) -> bool {
    properties
        .split_whitespace()
        .next_back()
        .and_then(|word| u64::from_str_radix(word, 16).ok())
        .is_some_and(|bits| bits & (1 << 1) != 0)
}

#[cfg(test)]
mod tests {
    use super::{Integration, integration, is_direct, properties};

    #[test]
    fn the_kernels_direct_property_makes_a_display() {
        for (text, direct) in [
            ("2\n", true),
            ("3", true),
            ("1", false),
            ("0 2", true),
            ("2 0", false),
            ("", false),
            ("x", false),
        ] {
            assert_eq!(is_direct(text), direct, "{text:?}");
        }
    }

    #[test]
    fn the_properties_are_beside_the_event_node() {
        let dir = tempfile::tempdir().expect("a directory");
        std::fs::write(dir.path().join("properties"), "2\n").expect("written");
        assert_eq!(
            properties(&dir.path().join("event5")).as_deref(),
            Some("2\n")
        );
        assert_eq!(properties(&dir.path().join("none/event5")), None);
    }

    #[test]
    fn udev_says_what_is_a_part_of_the_machine_and_else_the_bus() {
        for (says, bus, is) in [
            (Some("internal"), 0x03, Integration::Internal),
            (Some("external"), 0x18, Integration::External),
            (Some("maybe"), 0x03, Integration::Unknown),
            (None, 0x03, Integration::Unknown),
            (None, 0x05, Integration::External),
            (None, 0x18, Integration::Internal),
            (None, 0x13, Integration::Internal),
            (None, 0x06, Integration::Unknown),
        ] {
            assert_eq!(integration(says, bus), is, "{says:?} on {bus:#x}");
        }
    }
}
