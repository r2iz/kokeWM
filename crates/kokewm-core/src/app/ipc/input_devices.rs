// SPDX-License-Identifier: GPL-3.0-or-later
//! `kokectl input-devices` (ADR-049): the backend's devices with what each took, the entries of
//! the configuration that are for them, and what the drawing tablets and the touch screens span.

use koke_ipc::{LineCodec, MAX_LINE, Response, reply};

use super::answer::IpcTarget;
use crate::app::State;
use crate::app::input::report::{DeviceReport, DeviceReports};
use crate::input::{DeviceInfo, DeviceKind, Integration};

/// How many devices are listed at most.
const MAX_LISTED: usize = 256;

/// The devices, as many of them as the answer has room for on its line.
pub(super) fn input_devices(target: &mut impl IpcTarget) -> reply::InputDevices {
    let DeviceReports { first, more } = target.input_devices(MAX_LISTED);
    let state = target.state_mut();
    let mut list = reply::InputDevices {
        devices: Vec::with_capacity(first.len()),
        left_out: usize::MAX,
    };
    let mut line = written(&Response::ok(&list));
    let mut reports = first.into_iter();
    let mut without_room = 0;
    for report in reports.by_ref() {
        let device = device(state, report);
        line = line.saturating_add(written(&device));
        if line > MAX_LINE {
            without_room = 1;
            break;
        }
        list.devices.push(device);
    }
    list.left_out = more + without_room + reports.len();
    list
}

/// The bytes of `value` on a line, with one to part it from the next.
fn written(value: &impl serde::Serialize) -> usize {
    let line = LineCodec::default().encode(value);
    line.map_or(usize::MAX, |line| line.len())
}

fn device(state: &State, report: DeviceReport) -> reply::InputDevice {
    let DeviceReport {
        info,
        settings,
        switches,
        waits,
    } = report;
    let place = (state.tablet_report(info.id)).or_else(|| state.touch_report(info.id));
    let mut settings: Vec<_> = settings
        .into_iter()
        .map(|setting| reply::InputSetting {
            key: setting.key.into(),
            value: setting.value,
            refused: setting.refused,
        })
        .collect();
    let of_place = place.iter().flat_map(|place| &place.settings);
    settings.extend(of_place.map(|(key, value)| reply::InputSetting {
        key: (*key).into(),
        value: value.clone(),
        refused: None,
    }));
    reply::InputDevice {
        name: info.name.to_string(),
        vendor: info.usb_id.map(|(vendor, _)| vendor),
        product: info.usb_id.map(|(_, product)| product),
        kinds: kinds(&info).map(Into::into).collect(),
        integration: match info.integration {
            Integration::Unknown => None,
            Integration::Internal => Some("internal".into()),
            Integration::External => Some("external".into()),
        },
        size_mm: info.size_mm,
        entries: (state.config().input.rules_for(&info))
            .map(|(place, _)| place)
            .collect(),
        settings,
        waits: waits || place.as_ref().is_some_and(|place| place.waits),
        switches: (switches.into_iter())
            .map(|(switch, on)| reply::InputSwitch {
                name: switch.word().into(),
                on,
            })
            .collect(),
        mapping: place.map(|place| reply::InputMapping {
            output: place.output,
            reason: place.why.into(),
        }),
    }
}

fn kinds(info: &DeviceInfo) -> impl Iterator<Item = &'static str> {
    [
        ("mouse", info.is(DeviceKind::Mouse)),
        ("touchpad", info.is(DeviceKind::Touchpad)),
        ("tablet", info.is(DeviceKind::Tablet)),
        ("touchscreen", info.is(DeviceKind::Touchscreen)),
        ("keyboard", info.is(DeviceKind::Keyboard)),
        ("tablet-pad", info.pad),
        ("switch", info.lid || info.tablet_mode),
    ]
    .into_iter()
    .filter_map(|(kind, is)| is.then_some(kind))
}
