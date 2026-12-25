// SPDX-License-Identifier: GPL-3.0-or-later
//! What a drawing tablet tells of itself beyond Smithay's device: its size, and whether it is
//! a display.

use std::path::Path;

use smithay::backend::input::Device as _;
use smithay::reexports::input as libinput;

/// A device that may be a drawing tablet.
pub(super) trait TabletDevice {
    /// The size of its active area in millimetres, if it says.
    fn size_mm(&self) -> Option<[f64; 2]>;
    /// Whether its tool touches the picture it draws on.
    fn is_display(&self) -> bool;
}

impl TabletDevice for libinput::Device {
    fn size_mm(&self) -> Option<[f64; 2]> {
        self.size()
            .map(|(w, h)| [w, h])
            .filter(|size| size.iter().all(|mm| mm.is_finite() && *mm > 0.0))
    }

    fn is_display(&self) -> bool {
        self.syspath()
            .and_then(|event| properties(&event))
            .is_some_and(|properties| is_direct(&properties))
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
    use super::{is_direct, properties};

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
}
