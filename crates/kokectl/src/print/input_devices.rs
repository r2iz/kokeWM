// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokectl prints of the input devices (ADR-049).

use std::fmt::Write as _;

use koke_ipc::reply::{InputDevice, InputDevices, InputMapping};

use super::printable::{printable, toml_string};

/// A block for each device: its name and ids as an `[[input.device]]` takes them, what it is,
/// the entries for it, its settings, and what it spans.
pub(super) fn input_devices(list: &InputDevices) -> String {
    if list.devices.is_empty() {
        return "kokeWM reads no input devices now: it does so on a TTY, while its session is \
                the active one\n"
            .into();
    }
    let blocks: Vec<String> = list.devices.iter().map(block).collect();
    let mut text = blocks.join("\n");
    if list.left_out > 0 {
        let _ = writeln!(text, "\n{} more are not listed", list.left_out);
    }
    text
}

fn block(device: &InputDevice) -> String {
    let mut text = format!("name = {}\n", toml_string(&device.name));
    if device.name.contains('*') {
        text.push_str("  # `*` in `name` matches any text: choose it by vendor and product\n");
    }
    for (key, id) in [("vendor", device.vendor), ("product", device.product)] {
        if let Some(id) = id {
            let _ = writeln!(text, "  {key} = {id:#06x}");
        }
    }
    let mut is: Vec<String> = device.kinds.iter().map(|kind| printable(kind)).collect();
    is.extend(device.integration.as_deref().map(printable));
    is.extend(device.size_mm.map(|[w, h]| format!("{w:.0} x {h:.0} mm")));
    if !is.is_empty() {
        let _ = writeln!(text, "  # {}", is.join(", "));
    }
    if !device.entries.is_empty() {
        let entries = device.entries.iter().map(|i| format!("input.device[{i}]"));
        let entries: Vec<String> = entries.collect();
        let _ = writeln!(text, "  # set by {}", entries.join(", "));
    }
    for setting in &device.settings {
        let (key, value) = (printable(&setting.key), printable(&setting.value));
        let _ = write!(text, "  {key} = {value}");
        if let Some(why) = &setting.refused {
            let _ = write!(text, " # not taken: {}", printable(why));
        }
        text.push('\n');
    }
    if device.waits {
        text.push_str("  # config.toml says something else by now: once nothing touches it\n");
    }
    for switch in &device.switches {
        let (name, on) = match (switch.name.as_str(), switch.on) {
            ("lid", true) => ("the lid".into(), "closed"),
            ("lid", false) => ("the lid".into(), "open"),
            ("tablet-mode", on) => ("the tablet mode".into(), if on { "on" } else { "off" }),
            // A newer kokeWM's.
            (other, on) => (printable(other), if on { "on" } else { "off" }),
        };
        let _ = writeln!(text, "  # {name} is {on}");
    }
    if let Some(mapping) = &device.mapping {
        let _ = writeln!(text, "  # spans {}", spans(mapping));
    }
    text
}

fn spans(mapping: &InputMapping) -> String {
    let output = mapping.output.as_deref().map(printable);
    let on = output.unwrap_or_else(|| "every output".into());
    let why = match mapping.reason.as_str() {
        "configured" => "as configured",
        "focused" => "the output of the focused window",
        "not-connected" => "the configured output is not connected",
        "own-model" => "its own monitor, by the model in its name",
        "own-built-in" => "its own monitor: both are parts of the machine",
        "own-maker" => "its own monitor: the only one of its maker",
        "own-off" => "its own monitor is off or not connected",
        "own-unknown" => "no monitor is known to be its own: set output",
        "own-ambiguous" => "more than one monitor may be its own: set output",
        "no-screen" => "it has no screen of its own",
        "likely-built-in" => "the built-in panel, for no monitor is known to be its own",
        "only-output" => "the only monitor that may be its own",
        "dark" => return "nothing (its monitor is off)".into(),
        "away" => return "nothing (its monitor is not connected)".into(),
        "may-be-away" => {
            return "nothing (a monitor that may be its own went: set output)".into();
        }
        // A newer kokeWM's.
        other => return format!("{on} ({})", printable(other)),
    };
    format!("{on} ({why})")
}

#[cfg(test)]
mod tests {
    use koke_ipc::reply::{InputDevice, InputDevices, InputMapping, InputSetting, InputSwitch};

    use super::input_devices;

    fn setting(key: &str, value: &str, refused: Option<&str>) -> InputSetting {
        InputSetting {
            key: key.into(),
            value: value.into(),
            refused: refused.map(Into::into),
        }
    }

    #[test]
    fn a_device_shows_what_to_write_and_what_it_is_set_to() {
        let mouse = InputDevice {
            name: "Logitech G502".into(),
            vendor: Some(0x046d),
            product: Some(0x8b),
            kinds: vec!["mouse".into()],
            integration: Some("external".into()),
            entries: vec![0, 2],
            settings: vec![
                setting("accel_speed", "0.5", None),
                setting(
                    "natural_scroll",
                    "true",
                    Some("the device does not support it"),
                ),
            ],
            ..InputDevice::default()
        };
        let tablet = InputDevice {
            name: "Wacom Intuos".into(),
            kinds: vec!["tablet".into()],
            size_mm: Some([223.5, 148.0]),
            settings: vec![setting("output", "\"DP-9\"", None)],
            waits: true,
            mapping: Some(InputMapping {
                output: None,
                reason: "not-connected".into(),
            }),
            ..InputDevice::default()
        };
        let list = InputDevices {
            devices: vec![mouse, tablet],
            left_out: 2,
        };
        assert_eq!(
            input_devices(&list),
            "name = \"Logitech G502\"\n\
             \x20 vendor = 0x046d\n\
             \x20 product = 0x008b\n\
             \x20 # mouse, external\n\
             \x20 # set by input.device[0], input.device[2]\n\
             \x20 accel_speed = 0.5\n\
             \x20 natural_scroll = true # not taken: the device does not support it\n\
             \n\
             name = \"Wacom Intuos\"\n\
             \x20 # tablet, 224 x 148 mm\n\
             \x20 output = \"DP-9\"\n\
             \x20 # config.toml says something else by now: once nothing touches it\n\
             \x20 # spans every output (the configured output is not connected)\n\
             \n\
             2 more are not listed\n"
        );
    }

    #[test]
    fn a_laptops_switches_are_told_in_words() {
        let switch = |name: &str, on| InputSwitch {
            name: name.into(),
            on,
        };
        let told = |switches| {
            let list = InputDevices {
                devices: vec![InputDevice {
                    switches,
                    ..InputDevice::default()
                }],
                left_out: 0,
            };
            input_devices(&list)
        };
        assert_eq!(
            told(vec![switch("lid", true), switch("tablet-mode", false)]),
            "name = \"\"\n  # the lid is closed\n  # the tablet mode is off\n"
        );
        assert!(told(vec![switch("lid", false)]).ends_with("# the lid is open\n"));
        assert!(told(vec![switch("a-new-one", true)]).ends_with("# a-new-one is on\n"));
    }

    #[test]
    fn a_reason_of_a_newer_kokewm_is_shown_as_it_is() {
        let device = InputDevice {
            mapping: Some(InputMapping {
                output: Some("DP-2".into()),
                reason: "a-new-one".into(),
            }),
            ..InputDevice::default()
        };
        let list = InputDevices {
            devices: vec![device],
            left_out: 0,
        };
        assert!(input_devices(&list).ends_with("# spans DP-2 (a-new-one)\n"));
    }

    #[test]
    fn a_touch_screen_whose_monitor_is_off_or_away_spans_nothing() {
        let spans = |output: Option<&str>, reason: &str| {
            let device = InputDevice {
                mapping: Some(InputMapping {
                    output: output.map(Into::into),
                    reason: reason.into(),
                }),
                ..InputDevice::default()
            };
            let list = InputDevices {
                devices: vec![device],
                left_out: 0,
            };
            let text = input_devices(&list);
            text.lines().last().expect("a line").to_owned()
        };
        assert_eq!(
            spans(None, "dark"),
            "  # spans nothing (its monitor is off)"
        );
        assert_eq!(
            spans(None, "away"),
            "  # spans nothing (its monitor is not connected)"
        );
        assert_eq!(
            spans(Some("eDP-1"), "only-output"),
            "  # spans eDP-1 (the only monitor that may be its own)"
        );
    }

    /// What a device says is no other line and turns nothing around on a terminal.
    #[test]
    fn a_hostile_name_stays_a_name() {
        let device = InputDevice {
            name: "a\"\n\u{1b}[2J\u{202e}b".into(),
            ..InputDevice::default()
        };
        let list = InputDevices {
            devices: vec![device],
            left_out: 0,
        };
        assert_eq!(
            input_devices(&list),
            "name = \"a\\\"\\u000a\\u001b[2J\\u202eb\"\n"
        );
    }

    #[test]
    fn a_name_that_would_be_a_pattern_is_told() {
        let device = InputDevice {
            name: "A*".into(),
            ..InputDevice::default()
        };
        let list = InputDevices {
            devices: vec![device],
            left_out: 0,
        };
        assert_eq!(
            input_devices(&list),
            "name = \"A*\"\n  # `*` in `name` matches any text: choose it by vendor and product\n"
        );
    }

    #[test]
    fn no_devices_are_said() {
        let none = InputDevices {
            devices: Vec::new(),
            left_out: 0,
        };
        assert!(input_devices(&none).starts_with("kokeWM reads no input devices now"));
    }
}
