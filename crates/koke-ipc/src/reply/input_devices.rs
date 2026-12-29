// SPDX-License-Identifier: GPL-3.0-or-later
//! The input devices plugged in, and what each is set to (ADR-049).

use serde::{Deserialize, Serialize};

/// The payload of [`Request::InputDevices`](crate::Request::InputDevices).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputDevices {
    /// The devices, in the order they were plugged in. Empty where kokeWM reads no devices
    /// itself (nested, headless) and while its session is not the active one.
    pub devices: Vec<InputDevice>,
    /// How many devices are not listed: there are very many.
    #[serde(default)]
    pub left_out: usize,
}

/// One input device.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InputDevice {
    /// Its name, as `name` of `[[input.device]]` matches it. The device gives it, so do not
    /// trust what it says.
    pub name: String,
    /// Its USB or Bluetooth vendor.
    #[serde(default)]
    pub vendor: Option<u32>,
    /// Its USB or Bluetooth product.
    #[serde(default)]
    pub product: Option<u32>,
    /// What it is: `mouse`, `touchpad`, `tablet`, `touchscreen` and `keyboard`, which `kind` of
    /// `[[input.device]]` matches, and `tablet-pad` and `switch`.
    pub kinds: Vec<String>,
    /// `internal` (a part of the machine) or `external`, if it is known.
    #[serde(default)]
    pub integration: Option<String>,
    /// The size of its active area in millimetres, if it says.
    #[serde(default)]
    pub size_mm: Option<[f64; 2]>,
    /// The entries of `[[input.device]]` that are for it, by their places in the file (from
    /// 0). The first that has a setting decides it.
    pub entries: Vec<usize>,
    /// What it is set to.
    pub settings: Vec<InputSetting>,
    /// The configuration says something else for it by now, which it is set to once nothing
    /// touches it.
    #[serde(default)]
    pub waits: bool,
    /// The switches of a laptop it has.
    #[serde(default)]
    pub switches: Vec<InputSwitch>,
    /// What it spans on the desktop, if it points at places.
    #[serde(default)]
    pub mapping: Option<InputMapping>,
}

/// One setting of a device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputSetting {
    /// Its key in `config.toml`.
    pub key: String,
    /// Its value, as `config.toml` has it.
    pub value: String,
    /// Why the device did not take it.
    #[serde(default)]
    pub refused: Option<String>,
}

/// One switch of a laptop.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputSwitch {
    /// `lid` (on while it is closed) or `tablet-mode` (on while the laptop is folded to a
    /// tablet). Later versions may have more.
    pub name: String,
    /// Whether it is on: the lid is closed, or the laptop is used as a tablet.
    pub on: bool,
}

/// What a device spans on the desktop, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputMapping {
    /// The connector of the output (the mirror, where it shows another's image); every output
    /// without one.
    #[serde(default)]
    pub output: Option<String>,
    /// - `configured` (by `output`), `focused` (the output of the window with the focus) or
    ///   `not-connected` (the output of the configuration is away);
    /// - its own monitor, found by `own-model` (the monitor's model is in its name),
    ///   `own-built-in` (both are parts of the machine) or `own-maker`;
    /// - every output, for its own monitor is off or not connected (`own-off`), none is known
    ///   to be its own (`own-unknown`) or more than one may be (`own-ambiguous`), or it has no
    ///   screen (`no-screen`);
    /// - for a touch screen of which no monitor is known to be its own: the panel of the machine
    ///   (`likely-built-in`) or the only monitor that may be (`only-output`);
    /// - nothing, though no output is given: a touch screen whose monitor is off (`dark`) or not
    ///   connected (`away`), or may be one that went (`may-be-away`).
    ///
    /// Later versions may have more.
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_device_is_read_from_its_documented_json() {
        let list = InputDevices {
            devices: vec![InputDevice {
                name: "Wacom Cintiq 16 Pen".into(),
                vendor: Some(0x056a),
                product: Some(0x0390),
                kinds: vec!["tablet".into()],
                integration: Some("external".into()),
                size_mm: Some([344.5, 193.5]),
                entries: vec![0, 2],
                settings: vec![InputSetting {
                    key: "natural_scroll".into(),
                    value: "true".into(),
                    refused: Some("the device does not support it".into()),
                }],
                waits: true,
                switches: vec![InputSwitch {
                    name: "lid".into(),
                    on: true,
                }],
                mapping: Some(InputMapping {
                    output: Some("DP-2".into()),
                    reason: "configured".into(),
                }),
            }],
            left_out: 0,
        };
        let value = json!({
            "devices": [{
                "name": "Wacom Cintiq 16 Pen",
                "vendor": 1386,
                "product": 912,
                "kinds": ["tablet"],
                "integration": "external",
                "size_mm": [344.5, 193.5],
                "entries": [0, 2],
                "settings": [{
                    "key": "natural_scroll",
                    "value": "true",
                    "refused": "the device does not support it",
                }],
                "waits": true,
                "switches": [{ "name": "lid", "on": true }],
                "mapping": { "output": "DP-2", "reason": "configured" },
            }],
            "left_out": 0,
        });
        assert_eq!(serde_json::to_value(&list).unwrap(), value);
        assert_eq!(crate::reply::decode::<InputDevices>(value).unwrap(), list);
    }
}
