// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings of the seat's input devices (ADR-049): each device is set as the
//! configuration says when it is added, and again when a reload says something else for it.
//! What each took is kept for `kokectl input-devices`.

use std::collections::BTreeMap;

use crate::app::input::report::{DeviceReport, SettingReport};
use crate::backend::tty::input::LibinputSeat;
use crate::backend::tty::input::configure::{Outcome, SettingError};
use crate::config::InputConfig;
use crate::input::device::DeviceSettings;
use crate::input::switch::{Switch, SwitchTurned};
use crate::input::{DeviceId, DeviceInfo};

/// What sets the devices: libinput's seat, or a test's fake.
pub(super) trait SetsDevices {
    /// Sets device `id` as `settings` say; returns what was asked of it.
    fn set(&mut self, id: DeviceId, settings: &DeviceSettings) -> Vec<Outcome>;
}

impl SetsDevices for LibinputSeat {
    fn set(&mut self, id: DeviceId, settings: &DeviceSettings) -> Vec<Outcome> {
        self.configure(id, settings)
    }
}

/// A device as it was set last.
struct Set {
    info: DeviceInfo,
    settings: DeviceSettings,
    outcomes: Vec<Outcome>,
    /// Its switches that are on.
    on: Vec<Switch>,
}

impl Set {
    fn new(info: DeviceInfo, settings: DeviceSettings, seat: &mut impl SetsDevices) -> Self {
        let outcomes = seat.set(info.id, &settings);
        log_refused(&info, &outcomes);
        Self {
            info,
            settings,
            outcomes,
            on: Vec::new(),
        }
    }
}

/// The seat's devices, set by a configuration.
pub(super) struct Devices {
    set: BTreeMap<DeviceId, Set>,
    /// The configuration they were set by.
    config: InputConfig,
}

impl Devices {
    pub(super) fn new(config: InputConfig) -> Self {
        Self {
            set: BTreeMap::new(),
            config,
        }
    }

    /// Sets the device that was added.
    pub(super) fn added(&mut self, info: &DeviceInfo, seat: &mut impl SetsDevices) {
        let settings = self.config.device_settings(info);
        self.set
            .insert(info.id, Set::new(info.clone(), settings, seat));
    }

    pub(super) fn removed(&mut self, id: DeviceId) {
        self.set.remove(&id);
    }

    /// Keeps that a switch was turned.
    pub(super) fn turned(&mut self, turned: SwitchTurned) {
        if let Some(set) = self.set.get_mut(&turned.device) {
            set.on.retain(|switch| *switch != turned.switch);
            if turned.on {
                set.on.push(turned.switch);
            }
        }
    }

    /// Whether `switch` of any device is on.
    pub(super) fn is_on(&self, switch: Switch) -> bool {
        self.set.values().any(|set| set.on.contains(&switch))
    }

    /// Sets the devices again for which `config` says something else than before. While
    /// something `touches` one, none is: a stroke would jump.
    pub(super) fn follow(
        &mut self,
        config: &InputConfig,
        touches: bool,
        seat: Option<&mut impl SetsDevices>,
    ) {
        if touches || *config == self.config {
            return;
        }
        self.config = config.clone();
        let Some(seat) = seat else {
            return;
        };
        for set in self.set.values_mut() {
            let settings = config.device_settings(&set.info);
            if settings != set.settings {
                let on = std::mem::take(&mut set.on);
                *set = Set {
                    on,
                    ..Set::new(set.info.clone(), settings, seat)
                };
            }
        }
    }

    /// The devices and what each took, in the order they were added.
    pub(super) fn reports(&self) -> Vec<DeviceReport> {
        self.set
            .values()
            .map(|set| DeviceReport {
                info: set.info.clone(),
                settings: set
                    .outcomes
                    .iter()
                    .map(|(setting, taken)| SettingReport {
                        key: setting.key(),
                        value: setting.value(),
                        refused: taken.err().map(|e| e.to_string()),
                    })
                    .collect(),
                switches: (set.info.switches())
                    .map(|switch| (switch, set.on.contains(&switch)))
                    .collect(),
            })
            .collect()
    }
}

/// Logs the settings `device` did not take: a refused value is a warning, a setting the
/// device does not have (natural scrolling on a mouse without it) is not.
fn log_refused(device: &DeviceInfo, outcomes: &[Outcome]) {
    for (setting, taken) in outcomes {
        match taken {
            Ok(()) => {}
            Err(e @ SettingError::Unsupported) => {
                tracing::debug!(name = %device.name, ?setting, %e, "an input device setting");
            }
            Err(e @ SettingError::Invalid) => {
                tracing::warn!(name = %device.name, ?setting, %e, "an input device setting");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Devices, SetsDevices};
    use crate::backend::tty::input::configure::{Outcome, Setting, SettingError};
    use crate::config::{Config, InputConfig, parse};
    use crate::input::device::DeviceSettings;
    use crate::input::switch::{Switch, SwitchTurned};
    use crate::input::{DeviceId, DeviceInfo};

    /// A seat whose devices take a speed, but refuse natural scrolling.
    #[derive(Default)]
    struct FakeSeat(Vec<(DeviceId, DeviceSettings)>);

    impl SetsDevices for FakeSeat {
        fn set(&mut self, id: DeviceId, settings: &DeviceSettings) -> Vec<Outcome> {
            self.0.push((id, settings.clone()));
            let speed = settings.accel_speed.map(Setting::AccelSpeed);
            let scroll = settings.natural_scroll.map(Setting::NaturalScroll);
            speed
                .map(|setting| (setting, Ok(())))
                .into_iter()
                .chain(scroll.map(|setting| (setting, Err(SettingError::Unsupported))))
                .collect()
        }
    }

    impl FakeSeat {
        /// The devices set since the last call, and the speed each was given.
        fn speeds(&mut self) -> Vec<(u64, Option<f64>)> {
            let set = std::mem::take(&mut self.0);
            set.iter()
                .map(|(id, settings)| (id.0, settings.accel_speed))
                .collect()
        }
    }

    fn mouse(id: u64, name: &str) -> DeviceInfo {
        DeviceInfo {
            pointer: true,
            ..DeviceInfo::new(DeviceId(id), name)
        }
    }

    fn input(text: &str) -> InputConfig {
        parse(text).expect("valid").input
    }

    const FOR_ONE: &str = "[[input.device]]\nname = 'one'\npointer = { accel_speed = 0.5 }";

    #[test]
    fn a_device_is_set_when_it_comes_and_when_its_own_settings_change() {
        let mut seat = FakeSeat::default();
        let mut devices = Devices::new(Config::default().input);
        devices.added(&mouse(1, "one"), &mut seat);
        devices.added(&mouse(2, "two"), &mut seat);
        assert_eq!(seat.speeds(), [(1, Some(0.0)), (2, Some(0.0))]);

        devices.follow(&input(FOR_ONE), true, Some(&mut seat));
        assert_eq!(seat.speeds(), [], "not in a stroke");
        devices.follow(&input(FOR_ONE), false, Some(&mut seat));
        assert_eq!(seat.speeds(), [(1, Some(0.5))], "the other's are the same");
        devices.follow(&input(FOR_ONE), false, Some(&mut seat));
        assert_eq!(seat.speeds(), []);

        devices.removed(DeviceId(1));
        devices.added(&mouse(3, "one"), &mut seat);
        assert_eq!(seat.speeds(), [(3, Some(0.5))], "plugged in again");

        devices.follow(&Config::default().input, false, Some(&mut seat));
        assert_eq!(seat.speeds(), [(3, Some(0.0))], "the entry is gone");
    }

    #[test]
    fn a_switch_is_on_until_it_is_turned_off_or_its_device_goes() {
        let turned = |on| SwitchTurned {
            device: DeviceId(1),
            switch: Switch::Lid,
            on,
        };
        let lid = DeviceInfo {
            lid: true,
            ..mouse(1, "one")
        };
        let mut seat = FakeSeat::default();
        let mut devices = Devices::new(Config::default().input);
        devices.added(&lid, &mut seat);
        assert!(!devices.is_on(Switch::Lid), "open unless it says so");
        assert_eq!(devices.reports()[0].switches, [(Switch::Lid, false)]);

        devices.turned(turned(true));
        devices.turned(turned(true));
        assert!(devices.is_on(Switch::Lid));
        assert!(!devices.is_on(Switch::TabletMode));
        assert_eq!(devices.reports()[0].switches, [(Switch::Lid, true)]);
        devices.follow(&input(FOR_ONE), false, Some(&mut seat));
        assert!(devices.is_on(Switch::Lid), "whatever the settings");

        devices.turned(turned(false));
        assert!(!devices.is_on(Switch::Lid));

        devices.turned(turned(true));
        devices.removed(DeviceId(1));
        assert!(!devices.is_on(Switch::Lid));
        devices.turned(turned(true));
        assert!(!devices.is_on(Switch::Lid), "of a device that went");
    }

    /// A reload before the seat is attached is what its devices are set by.
    #[test]
    fn a_configuration_without_a_seat_waits_for_the_devices() {
        let mut seat = FakeSeat::default();
        let mut devices = Devices::new(Config::default().input);
        devices.follow(&input(FOR_ONE), false, None::<&mut FakeSeat>);
        devices.added(&mouse(1, "one"), &mut seat);
        assert_eq!(seat.speeds(), [(1, Some(0.5))]);
    }

    #[test]
    fn a_report_says_what_a_device_took_and_what_it_refused() {
        let mut seat = FakeSeat::default();
        let mut devices = Devices::new(input(FOR_ONE));
        devices.added(&mouse(1, "one"), &mut seat);
        let [report] = &devices.reports()[..] else {
            panic!("one device");
        };
        assert_eq!(report.info.name.as_str(), "one");
        let said: Vec<_> = report
            .settings
            .iter()
            .map(|s| (s.key, s.value.as_str(), s.refused.as_deref()))
            .collect();
        assert_eq!(
            said,
            [
                ("accel_speed", "0.5", None),
                (
                    "natural_scroll",
                    "false",
                    Some("the device does not support it")
                ),
            ]
        );
    }
}
