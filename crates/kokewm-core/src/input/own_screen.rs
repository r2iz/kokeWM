// SPDX-License-Identifier: GPL-3.0-or-later
//! Which monitor is a device's own picture (ADR-049): a pen display or a touch screen says
//! nothing of its monitor, but its name, its maker and its size do. A device is given a
//! monitor only when one alone can be meant; a wrong guess is worse than none.
//!
//! What contradicts a monitor counts before what speaks for it: a laptop's own digitizer is
//! never on an external monitor, nor a 13-inch pen display on a 27-inch monitor.

use super::{DeviceInfo, Integration};

/// A connected monitor, as its EDID and its connector tell.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Monitor<'a> {
    /// The three letters of its maker.
    pub(crate) make: &'a str,
    pub(crate) model: &'a str,
    /// 0 for a side it does not tell.
    pub(crate) size_mm: [f64; 2],
    /// It is the panel of the machine.
    pub(crate) built_in: bool,
}

/// What shows that a monitor is a device's own, the surest last.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Evidence {
    /// It is the only one of the device's size.
    Size,
    /// Both are of one maker that makes displays for its own devices alone.
    Maker,
    /// Both are parts of the machine.
    BuiltIn,
    /// The device's name has the monitor's model.
    Model,
}

/// Why no monitor is taken for a device's own.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Unsure {
    /// Nothing speaks for any.
    NoneKnown,
    /// More than one may be.
    Several,
}

/// Which of `monitors` is the picture under `device`, and what shows it.
pub(crate) fn own_screen(
    device: &DeviceInfo,
    monitors: &[Monitor<'_>],
) -> Result<(usize, Evidence), Unsure> {
    let seen: Vec<(usize, Sign)> = (monitors.iter().enumerate())
        .map(|(at, monitor)| (at, sign(device, monitor)))
        .collect();
    let surest = seen.iter().filter_map(|(_, sign)| sign.shows()).max();
    let Some(surest) = surest else {
        return Err(Unsure::NoneKnown);
    };
    let mut own = seen.iter().filter(|(_, sign)| sign.shows() == Some(surest));
    let (Some(&(at, _)), None) = (own.next(), own.next()) else {
        return Err(Unsure::Several);
    };
    // A size tells nothing beside a monitor that may be of that size too.
    if surest == Evidence::Size && seen.iter().any(|(_, sign)| *sign == Sign::Open) {
        return Err(Unsure::Several);
    }
    Ok((at, surest))
}

/// What a monitor's facts say of its being a device's own.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Sign {
    /// It cannot be.
    Not,
    /// Nothing speaks for it or against it.
    Open,
    Shows(Evidence),
}

impl Sign {
    fn shows(self) -> Option<Evidence> {
        match self {
            Self::Shows(evidence) => Some(evidence),
            Self::Not | Self::Open => None,
        }
    }
}

fn sign(device: &DeviceInfo, monitor: &Monitor<'_>) -> Sign {
    let elsewhere = match device.integration {
        Integration::Internal => !monitor.built_in,
        Integration::External => monitor.built_in,
        Integration::Unknown => false,
    };
    let makers = Makers::of(device, monitor);
    let sizes = Sizes::of(device.size_mm, monitor.size_mm);
    if elsewhere || makers == Makers::Differ || sizes == Sizes::Differ {
        Sign::Not
    } else if has_model(device.name.as_str(), monitor.model) {
        Sign::Shows(Evidence::Model)
    } else if device.integration == Integration::Internal {
        Sign::Shows(Evidence::BuiltIn)
    } else if makers == Makers::Same {
        Sign::Shows(Evidence::Maker)
    } else if sizes == Sizes::Same && device.integration == Integration::External {
        Sign::Shows(Evidence::Size)
    } else {
        Sign::Open
    }
}

/// Whether `name` has every word of `model`, one after another. A model without both a letter
/// and a digit ("Display", "2") names no product, nor does the number that stands for a
/// missing one.
fn has_model(name: &str, model: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        (text.split(|c: char| !c.is_alphanumeric()))
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let told = !model.starts_with("0x")
        && model.contains(char::is_alphabetic)
        && model.contains(|c: char| c.is_ascii_digit());
    let model = words(model);
    told && (words(name).windows(model.len().max(1))).any(|part| part == model)
}

/// Whether a device and a monitor are of one maker, for the makers whose devices have
/// displays of their own only.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Makers {
    Unknown,
    Same,
    Differ,
}

impl Makers {
    /// Wacom's vendor on USB and Bluetooth, and its displays' maker.
    const WACOM: (u32, &'static str) = (0x056a, "WAC");

    fn of(device: &DeviceInfo, monitor: &Monitor<'_>) -> Self {
        let (vendor, maker) = Self::WACOM;
        let Some((of_device, _)) = device.usb_id else {
            return Self::Unknown;
        };
        match (of_device == vendor, monitor.make == maker) {
            (true, true) => Self::Same,
            (false, false) => Self::Unknown,
            // The digitizers in other makers' laptops are Wacom's too.
            (true, false) if monitor.built_in => Self::Unknown,
            _ => Self::Differ,
        }
    }
}

/// Whether two areas are one, by their sides in millimetres.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Sizes {
    /// One is not told, or they are neither alike nor far apart.
    Unknown,
    Same,
    Differ,
}

impl Sizes {
    /// An EDID may round to centimetres.
    const ROUNDED_MM: f64 = 5.0;
    const ALIKE: f64 = 0.01;
    /// Beyond what a rounding or a digitizer wider than its picture makes.
    const APART: f64 = 0.2;

    fn of(device: Option<[f64; 2]>, monitor: [f64; 2]) -> Self {
        let told = |[w, h]: [f64; 2]| {
            (w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0).then(|| [w.max(h), w.min(h)])
        };
        let (Some(device), Some(monitor)) = (device.and_then(told), told(monitor)) else {
            return Self::Unknown;
        };
        let sides = || device.into_iter().zip(monitor);
        if sides().any(|(a, b)| (a - b).abs() > Self::APART * a.max(b)) {
            Self::Differ
        } else if sides().all(|(a, b)| (a - b).abs() <= Self::ROUNDED_MM + Self::ALIKE * b) {
            Self::Same
        } else {
            Self::Unknown
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Evidence, Monitor, Unsure, own_screen};
    use crate::input::{DeviceId, DeviceInfo, Integration};

    const CINTIQ_16: [f64; 2] = [344.2, 193.6];

    fn device(name: &str, vendor: u32, integration: Integration, size: [f64; 2]) -> DeviceInfo {
        DeviceInfo {
            usb_id: (vendor != 0).then_some((vendor, 1)),
            integration,
            size_mm: Some(size).filter(|size| size[0] > 0.0),
            ..DeviceInfo::new(DeviceId(1), name)
        }
    }

    fn cintiq() -> DeviceInfo {
        device(
            "Wacom Cintiq 16 Pen",
            0x056a,
            Integration::External,
            CINTIQ_16,
        )
    }

    fn huion() -> DeviceInfo {
        device(
            "Tablet Monitor Pen",
            0x256c,
            Integration::External,
            [293.8, 165.2],
        )
    }

    fn digitizer() -> DeviceInfo {
        device(
            "WACF2200:00 056A:53D5 Stylus",
            0x056a,
            Integration::Internal,
            [286.0, 179.0],
        )
    }

    fn monitor(make: &'static str, model: &'static str, size_mm: [f64; 2]) -> Monitor<'static> {
        Monitor {
            make,
            model,
            size_mm,
            built_in: false,
        }
    }

    fn panel(make: &'static str, size_mm: [f64; 2]) -> Monitor<'static> {
        Monitor {
            built_in: true,
            ..monitor(make, "0x1234", size_mm)
        }
    }

    const DESK: [f64; 2] = [597.0, 336.0];

    #[test]
    fn one_monitor_that_alone_can_be_meant_is_the_devices_own() {
        let dell = || monitor("DEL", "DELL U2720Q", DESK);
        for (what, device, monitors, own) in [
            (
                "its model is in the name",
                cintiq(),
                vec![dell(), monitor("WAC", "Cintiq 16", [344.0, 194.0])],
                (1, Evidence::Model),
            ),
            (
                "two of the maker's, one with its model",
                cintiq(),
                vec![
                    monitor("WAC", "Cintiq Pro 17", [0.0, 0.0]),
                    monitor("WAC", "CINTIQ 16", [0.0, 0.0]),
                ],
                (1, Evidence::Model),
            ),
            (
                "the maker's only one, though it tells no size",
                cintiq(),
                vec![monitor("WAC", "0x3A5B", [0.0, 0.0]), dell()],
                (0, Evidence::Maker),
            ),
            (
                "the only one of its size, rounded to centimetres",
                huion(),
                vec![dell(), monitor("HAT", "Kamvas", [290.0, 170.0])],
                (1, Evidence::Size),
            ),
            (
                "turned in its EDID",
                huion(),
                vec![dell(), monitor("HAT", "Kamvas", [165.0, 294.0])],
                (1, Evidence::Size),
            ),
            (
                "of its size, but the laptop's own",
                huion(),
                vec![
                    panel("LGD", [294.0, 165.0]),
                    monitor("HAT", "Kamvas", [294.0, 165.0]),
                ],
                (1, Evidence::Size),
            ),
            (
                "both in the laptop, whoever made the panel",
                digitizer(),
                vec![dell(), panel("LGD", [286.0, 179.0])],
                (1, Evidence::BuiltIn),
            ),
            (
                "both in the laptop, without a size",
                digitizer(),
                vec![panel("", [0.0, 0.0])],
                (0, Evidence::BuiltIn),
            ),
            (
                "the size tells the panels of a laptop with two apart",
                digitizer(),
                vec![panel("LGD", [286.0, 179.0]), panel("LGD", [286.0, 90.0])],
                (0, Evidence::BuiltIn),
            ),
        ] {
            assert_eq!(own_screen(&device, &monitors), Ok(own), "{what}");
        }
    }

    #[test]
    fn a_device_without_one_monitor_of_its_own_is_given_none() {
        let dell = || monitor("DEL", "DELL U2720Q", DESK);
        let unsaid = |device: DeviceInfo| DeviceInfo {
            integration: Integration::Unknown,
            ..device
        };
        for (what, device, monitors, why) in [
            ("no monitor", cintiq(), vec![], Unsure::NoneKnown),
            (
                "another's monitor alone",
                cintiq(),
                vec![dell()],
                Unsure::NoneKnown,
            ),
            (
                "another's of its size",
                cintiq(),
                vec![monitor("AUS", "MB16AC", CINTIQ_16)],
                Unsure::NoneKnown,
            ),
            (
                "its maker's, but far from its size",
                cintiq(),
                vec![monitor("WAC", "Cintiq Pro 24", [522.0, 294.0])],
                Unsure::NoneKnown,
            ),
            (
                "two of one model",
                cintiq(),
                vec![
                    monitor("WAC", "Cintiq 16", [344.0, 194.0]),
                    monitor("WAC", "Cintiq 16", [344.0, 194.0]),
                ],
                Unsure::Several,
            ),
            (
                "two of its size",
                huion(),
                vec![
                    monitor("HAT", "Kamvas", [294.0, 165.0]),
                    monitor("AUS", "MB13", [294.0, 165.0]),
                ],
                Unsure::Several,
            ),
            (
                "one of its size beside one that tells none",
                huion(),
                vec![
                    monitor("HAT", "Kamvas", [294.0, 165.0]),
                    monitor("", "", [294.0, 0.0]),
                ],
                Unsure::Several,
            ),
            (
                "a size alone, of a device that may be in the laptop",
                unsaid(huion()),
                vec![monitor("HAT", "Kamvas", [294.0, 165.0])],
                Unsure::NoneKnown,
            ),
            (
                "the laptop's panel, for a device plugged into it",
                huion(),
                vec![panel("LGD", [294.0, 165.0])],
                Unsure::NoneKnown,
            ),
            (
                "an external monitor, for a digitizer in the laptop with its panel gone",
                digitizer(),
                vec![monitor("WAC", "Cintiq 13", [286.0, 179.0])],
                Unsure::NoneKnown,
            ),
            (
                "Wacom's monitor, for another's device",
                huion(),
                vec![monitor("WAC", "Cintiq 13", [294.0, 165.0])],
                Unsure::NoneKnown,
            ),
        ] {
            assert_eq!(own_screen(&device, &monitors), Err(why), "{what}");
        }
    }

    #[test]
    fn a_model_is_in_a_name_by_its_whole_words() {
        let own = |name: &str, model: &'static str| {
            let device = device(name, 0, Integration::External, [0.0, 0.0]);
            own_screen(&device, &[monitor("ABC", model, [0.0, 0.0])]).is_ok()
        };
        assert!(own("ABC Kamvas-Pro 13 Pen", "Kamvas Pro 13"));
        for (name, model) in [
            ("Wacom Cintiq 160 Pen", "Cintiq 16"),
            ("Wacom Cintiq Pro 16 Pen", "Cintiq 16"),
            ("ABC Display Pen", "Display"),
            ("ABC 2 Pen", "2"),
            ("ABC 0x1234 Pen", "0x1234"),
            ("ABC Pen", ""),
            ("", "Cintiq 16"),
        ] {
            assert!(!own(name, model), "{name:?} {model:?}");
        }
    }
}
