// SPDX-License-Identifier: GPL-3.0-or-later
//! Which monitor is a device's own picture (ADR-049): a pen display or a touch screen says
//! nothing of its monitor, but its name, its maker and its place in the machine do. A device is
//! given a monitor only when one alone can be meant; a wrong guess is worse than none.
//!
//! What contradicts a monitor counts before what speaks for it: a laptop's own digitizer is
//! never on an external monitor, nor a 13-inch pen display on a 27-inch monitor. A size only
//! contradicts: monitors of all makers share sizes, and the device's own may be the one that is
//! not connected.
//!
//! Fingers are never meant for every output: where no monitor is known to be theirs, there is
//! a likely one ([`likely_screen`]).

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
    /// It is the only one that nothing contradicts: likely, for fingers.
    Only,
    /// It is the panel of the machine, of which the device may be a part: likely, for fingers.
    Panel,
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
    /// More than one may be, and not all of those are connected.
    SomeAway,
    /// It is one that is not connected.
    Away,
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
        // Plugged into a laptop that shows on its own panel alone.
        let away = device.integration == Integration::External
            && !monitors.is_empty()
            && monitors.iter().all(|monitor| monitor.built_in);
        return Err(if away {
            Unsure::Away
        } else {
            Unsure::NoneKnown
        });
    };
    let mut own = seen.iter().filter(|(_, sign)| sign.shows() == Some(surest));
    let (Some(&(at, _)), None) = (own.next(), own.next()) else {
        return Err(Unsure::Several);
    };
    // The digitizer in a laptop is of the same maker, and on none of its monitors.
    if surest == Evidence::Maker && seen.iter().any(|(_, sign)| *sign == Sign::Open) {
        return Err(Unsure::Several);
    }
    Ok((at, surest))
}

/// Which of `monitors` a touch screen is likely on that [`own_screen`] knows none of, and why.
pub(crate) fn likely_screen(
    device: &DeviceInfo,
    monitors: &[Monitor<'_>],
) -> Option<(usize, Evidence)> {
    let the_only = |is: &dyn Fn(&Monitor<'_>) -> bool| {
        let mut those = (monitors.iter().enumerate()).filter(|(_, monitor)| is(monitor));
        let (at, _) = those.next()?;
        those.next().is_none().then_some(at)
    };
    let panel = the_only(&|monitor| monitor.built_in)
        .filter(|_| device.integration != Integration::External)
        .map(|at| (at, Evidence::Panel));
    panel.or_else(|| {
        let at = the_only(&|monitor| may_be_on(device, monitor))?;
        Some((at, Evidence::Only))
    })
}

/// Whether nothing contradicts that `monitor` is the picture under `device`.
pub(crate) fn may_be_on(device: &DeviceInfo, monitor: &Monitor<'_>) -> bool {
    sign(device, monitor) != Sign::Not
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
    let far = sizes_are_far_apart(device.size_mm, monitor.size_mm);
    if elsewhere || makers == Makers::Differ || far {
        Sign::Not
    } else if has_model(device.name.as_str(), monitor.model) {
        Sign::Shows(Evidence::Model)
    } else if device.integration == Integration::Internal {
        Sign::Shows(Evidence::BuiltIn)
    } else if makers == Makers::Same {
        Sign::Shows(Evidence::Maker)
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

/// Whether two areas, of sides in millimetres, are not one: far beyond what an EDID that rounds
/// to centimetres or a digitizer wider than its picture makes. Not if one is not told.
fn sizes_are_far_apart(device: Option<[f64; 2]>, monitor: [f64; 2]) -> bool {
    const APART: f64 = 0.2;
    let told = |[w, h]: [f64; 2]| {
        (w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0).then(|| [w.max(h), w.min(h)])
    };
    let (Some(device), Some(monitor)) = (device.and_then(told), told(monitor)) else {
        return false;
    };
    let mut sides = device.into_iter().zip(monitor);
    sides.any(|(a, b)| (a - b).abs() > APART * a.max(b))
}

#[cfg(test)]
mod tests {
    use super::{Evidence, Monitor, Unsure, likely_screen, own_screen};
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

    /// `device`, which does not tell whether it is a part of the machine.
    fn unsaid(device: DeviceInfo) -> DeviceInfo {
        DeviceInfo {
            integration: Integration::Unknown,
            ..device
        }
    }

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
                "the maker's only one, beside the panel of the laptop it is plugged into",
                cintiq(),
                vec![panel("LGD", CINTIQ_16), monitor("WAC", "0x3A5B", CINTIQ_16)],
                (1, Evidence::Maker),
            ),
            (
                "the maker's only one, for a device that may be in the laptop but is not of \
                 its panel's size",
                unsaid(cintiq()),
                vec![
                    panel("LGD", [256.0, 160.0]),
                    monitor("WAC", "0x3A5B", CINTIQ_16),
                ],
                (1, Evidence::Maker),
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
                "its size alone, which other monitors have too: its own may be unplugged",
                huion(),
                vec![dell(), monitor("AUS", "MB13", [294.0, 165.0])],
                Unsure::NoneKnown,
            ),
            (
                "its maker's, for a device that may be the laptop's: its panel is of that size",
                unsaid(digitizer()),
                vec![
                    panel("LGD", [286.0, 179.0]),
                    monitor("WAC", "Cintiq 13", [294.0, 165.0]),
                ],
                Unsure::Several,
            ),
            (
                "its maker's, for a device that may be the laptop's, whose panel tells no size",
                unsaid(digitizer()),
                vec![
                    panel("LGD", [0.0, 0.0]),
                    monitor("WAC", "Cintiq 13", [294.0, 165.0]),
                ],
                Unsure::Several,
            ),
            (
                "the laptop's panel, for a device plugged into it",
                huion(),
                vec![panel("LGD", [294.0, 165.0])],
                Unsure::Away,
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
    fn fingers_are_likely_on_the_panel_or_the_only_monitor_they_can_be_on() {
        let dell = || monitor("DEL", "DELL U2720Q", DESK);
        let kamvas = || monitor("HAT", "Kamvas", [294.0, 165.0]);
        let mb13 = || monitor("AUS", "MB13", [294.0, 165.0]);
        let lgd = || panel("LGD", [294.0, 165.0]);
        for (what, device, monitors, likely) in [
            (
                "the panel, for one that may be the laptop's",
                unsaid(huion()),
                vec![dell(), lgd()],
                Some((1, Evidence::Panel)),
            ),
            (
                "the only monitor",
                unsaid(huion()),
                vec![kamvas()],
                Some((0, Evidence::Only)),
            ),
            (
                "the only one of about its size",
                huion(),
                vec![dell(), lgd(), kamvas()],
                Some((2, Evidence::Only)),
            ),
            ("two of its size", huion(), vec![kamvas(), mb13()], None),
            (
                "one of its size beside one that tells none",
                huion(),
                vec![kamvas(), monitor("", "", [294.0, 0.0])],
                None,
            ),
            (
                "none of its size",
                huion(),
                vec![dell(), monitor("DEL", "DELL U2720Q", DESK)],
                None,
            ),
            (
                "never the panel, for one plugged into the laptop",
                huion(),
                vec![lgd()],
                None,
            ),
            (
                "a laptop with two panels",
                unsaid(huion()),
                vec![lgd(), lgd()],
                None,
            ),
            ("no monitor", huion(), vec![], None),
        ] {
            assert_eq!(likely_screen(&device, &monitors), likely, "{what}");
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
