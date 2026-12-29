// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings of the seat's input devices (ADR-049): each device is set as the
//! configuration says when it is added, and again when a reload says something else for it.
//! What each took is kept for `kokectl input-devices`.

use std::collections::BTreeMap;

use crate::app::input::report::{DeviceReport, DeviceReports, SettingReport};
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
    /// The configuration changed since.
    behind: bool,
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
            behind: false,
        }
    }
}

/// The seat's devices, set by a configuration.
pub(super) struct Devices {
    set: BTreeMap<DeviceId, Set>,
    /// The configuration they are to be set by.
    config: InputConfig,
}

impl Devices {
    pub(super) fn new(config: InputConfig) -> Self {
        Self {
            set: BTreeMap::new(),
            config,
        }
    }

    /// Sets the device that was added as `config` says, which a reload may have made another one
    /// since [`Self::follow`]: the app sets what is its own of the device by the same one.
    pub(super) fn added(
        &mut self,
        info: &DeviceInfo,
        config: &InputConfig,
        seat: &mut impl SetsDevices,
    ) {
        let settings = config.device_settings(info);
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

    pub(super) fn has_a_lid(&self) -> bool {
        self.set.values().any(|set| set.info.lid)
    }

    /// Whether `switch` of any device is on.
    pub(super) fn is_on(&self, switch: Switch) -> bool {
        self.set.values().any(|set| set.on.contains(&switch))
    }

    /// Sets the devices again for which `config` says something else than before. One that is
    /// touched is set once it no longer is: a stroke would jump.
    pub(super) fn follow(
        &mut self,
        config: &InputConfig,
        is_touched: impl Fn(DeviceId) -> bool,
        seat: Option<&mut impl SetsDevices>,
    ) {
        if *config != self.config {
            self.config = config.clone();
            for set in self.set.values_mut() {
                set.behind = true;
            }
        }
        let Some(seat) = seat else {
            return;
        };
        for (id, set) in &mut self.set {
            if !set.behind || is_touched(*id) {
                continue;
            }
            set.behind = false;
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

    /// The first `most` devices and what each took, in the order they were added.
    pub(super) fn reports(&self, most: usize) -> DeviceReports {
        let first = (self.set.values().take(most))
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
                waits: set.behind && self.config.device_settings(&set.info) != set.settings,
            })
            .collect();
        DeviceReports {
            first,
            more: self.set.len().saturating_sub(most),
        }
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
    #[cfg(feature = "testkit")]
    use crate::input::InputEvent;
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
        devices.added(&mouse(1, "one"), &Config::default().input, &mut seat);
        devices.added(&mouse(2, "two"), &Config::default().input, &mut seat);
        assert_eq!(seat.speeds(), [(1, Some(0.0)), (2, Some(0.0))]);

        devices.follow(&input(FOR_ONE), |_| true, Some(&mut seat));
        assert_eq!(seat.speeds(), [], "not in a stroke");
        let waits = |devices: &Devices| [0, 1].map(|at| devices.reports(2).first[at].waits);
        assert_eq!(waits(&devices), [true, false]);
        devices.follow(&input(FOR_ONE), |_| false, Some(&mut seat));
        assert_eq!(seat.speeds(), [(1, Some(0.5))], "the other's are the same");
        assert_eq!(waits(&devices), [false, false]);
        devices.follow(&input(FOR_ONE), |_| false, Some(&mut seat));
        assert_eq!(seat.speeds(), []);

        devices.removed(DeviceId(1));
        devices.added(&mouse(3, "one"), &input(FOR_ONE), &mut seat);
        assert_eq!(seat.speeds(), [(3, Some(0.5))], "plugged in again");

        devices.follow(&Config::default().input, |_| false, Some(&mut seat));
        assert_eq!(seat.speeds(), [(3, Some(0.0))], "the entry is gone");
    }

    /// A stroke on one device keeps the settings of no other waiting, and its own are not
    /// forgotten.
    #[test]
    fn a_device_that_is_touched_is_set_once_it_no_longer_is() {
        let mut seat = FakeSeat::default();
        let mut devices = Devices::new(Config::default().input);
        devices.added(&mouse(1, "one"), &Config::default().input, &mut seat);
        devices.added(&mouse(2, "two"), &Config::default().input, &mut seat);
        seat.speeds();
        let all = |speed: f64| input(&format!("[input.pointer]\naccel_speed = {speed}"));
        let (first, then) = (all(0.25), all(0.75));
        let one = |id| id == DeviceId(1);
        devices.follow(&first, one, Some(&mut seat));
        assert_eq!(seat.speeds(), [(2, Some(0.25))]);
        devices.follow(&first, one, Some(&mut seat));
        assert_eq!(seat.speeds(), []);
        devices.follow(&then, one, Some(&mut seat));
        assert_eq!(seat.speeds(), [(2, Some(0.75))]);
        devices.follow(&then, |_| false, Some(&mut seat));
        assert_eq!(seat.speeds(), [(1, Some(0.75))], "once, and the last");
        devices.follow(&then, |_| false, Some(&mut seat));
        assert_eq!(seat.speeds(), []);
    }

    /// A tablet and a touch screen, each with a stroke on it: down, on and up.
    #[cfg(feature = "testkit")]
    fn strokes() -> [(DeviceInfo, [InputEvent; 3]); 2] {
        use crate::input::tablet::{TabletInfo, ToolAction, ToolAxes, ToolEvent};
        use crate::input::touch::{FingerAction, FingerChange, TouchFrame};
        use smithay::backend::input::{
            TabletToolCapabilities, TabletToolDescriptor, TabletToolType,
        };

        let id = DeviceId(1);
        let pen = |action| {
            InputEvent::Tablet(Box::new(ToolEvent {
                tablet: id,
                tool: TabletToolDescriptor {
                    tool_type: TabletToolType::Pen,
                    hardware_serial: 1,
                    hardware_id_wacom: 0,
                    capabilities: TabletToolCapabilities::PRESSURE,
                },
                action,
                at: [0.5, 0.5],
                delta: [0.0, 0.0],
                axes: ToolAxes::default(),
                wheel: (0.0, 0),
                time_us: 0,
            }))
        };
        let finger = |action| {
            let changes = vec![FingerChange { slot: 0, action }];
            let screen = id;
            InputEvent::Touch(TouchFrame {
                screen,
                changes,
                time_us: 0,
            })
        };
        let tablet = DeviceInfo {
            tablet: Some(TabletInfo::default()),
            ..DeviceInfo::new(id, "a tablet")
        };
        let screen = DeviceInfo {
            touch: true,
            ..DeviceInfo::new(id, "a screen")
        };
        let at = [0.5, 0.5];
        [
            (
                tablet,
                [
                    ToolAction::Tip(true),
                    ToolAction::Axis,
                    ToolAction::Tip(false),
                ]
                .map(pen),
            ),
            (
                screen,
                [
                    FingerAction::Down(at),
                    FingerAction::Motion(at),
                    FingerAction::Up,
                ]
                .map(finger),
            ),
        ]
    }

    /// A press waits for the policy's answer as a reload changes the calibration: the tablet
    /// has the new one once the stroke is over, and never within it.
    #[cfg(feature = "testkit")]
    #[test]
    fn a_stroke_that_waits_for_the_policy_has_one_calibration() {
        use crate::app::input::release_held;
        use crate::testkit::fixture::Fixture;

        let moved = "calibration = [1.0, 0.0, 0.1, 0.0, 1.0, 0.0]";
        let text = format!(
            "[[input.device]]\nname = 'a tablet'\n{moved}\n\
             [[input.device]]\nname = 'a screen'\n{moved}"
        );
        for (info, [down, moves, up]) in strokes() {
            let mut f = Fixture::new().expect("a fixture");
            let mut seat = FakeSeat::default();
            let mut devices = Devices::new(Config::default().input);
            devices.added(&info, &f.state().config().input, &mut seat);
            f.inject(InputEvent::DeviceAdded(info));
            seat.0.clear();
            let config = parse(&text).expect("valid");
            let mut set_after = |f: &mut Fixture| {
                let state = f.state();
                let is_touched = |id| state.is_touched(id);
                devices.follow(&state.config().input, is_touched, Some(&mut seat));
                std::mem::take(&mut seat.0).len()
            };
            let awaited = f.state_mut().policy.pretend_awaiting();
            f.inject(down);
            f.use_config(config);
            assert_eq!(set_after(&mut f), 0, "it waits");
            f.state_mut().policy.pretend_answered(awaited);
            release_held(f.state_mut());
            assert_eq!(set_after(&mut f), 0, "delivered");
            f.inject(moves);
            assert_eq!(set_after(&mut f), 0);
            f.inject(up);
            assert_eq!(set_after(&mut f), 1, "over");
        }
    }

    /// The device comes, is touched, and the configuration says something else of it, all as the
    /// policy is awaited: its calibration and what it spans are of one configuration.
    #[cfg(feature = "testkit")]
    #[test]
    fn a_device_that_comes_in_a_wait_has_the_settings_of_one_configuration() {
        use crate::app::input::release_held;
        use crate::input::device::Calibration;
        use crate::testkit::fixture::Fixture;

        let settings = |x: f64, output: &str| {
            let calibration = format!("calibration = [1.0, 0.0, {x:?}, 0.0, 1.0, 0.0]");
            let text = format!(
                "[[input.device]]\nname = 'a tablet'\n{calibration}\n\
                 tablet = {{ output = '{output}' }}\n\
                 [[input.device]]\nname = 'a screen'\n{calibration}\n\
                 touch = {{ output = '{output}' }}"
            );
            parse(&text).expect("valid")
        };
        for (info, [down, _, up]) in strokes() {
            let id = info.id;
            let mut f = Fixture::new().expect("a fixture");
            f.use_config(settings(0.1, "layout"));
            let mut seat = FakeSeat::default();
            // The iteration of the reload that said so has not ended.
            let mut devices = Devices::new(Config::default().input);
            let awaited = f.state_mut().policy.pretend_awaiting();
            devices.added(&info, &f.state().config().input, &mut seat);
            f.inject(InputEvent::DeviceAdded(info));
            f.inject(down);
            // The end of the iteration of a reload, then of others.
            let mut follow = |f: &mut Fixture| {
                let state = f.state_mut();
                state.follow_placed_devices();
                let is_touched = |id| state.is_touched(id);
                devices.follow(&state.config().input, is_touched, Some(&mut seat));
                let report = state.tablet_report(id).or_else(|| state.touch_report(id));
                let output = report.and_then(|report| {
                    let mut settings = report.settings.into_iter();
                    Some(settings.find(|(key, _)| *key == "output")?.1)
                });
                let [.., (_, set)] = &seat.0[..] else {
                    panic!("it was set");
                };
                (set.calibration, output)
            };
            let [first, then] = [(0.1, "layout"), (0.2, "focused")].map(|(x, output)| {
                let calibration = Calibration([1.0, 0.0, x, 0.0, 1.0, 0.0]);
                (Some(calibration), Some(format!("{output:?}")))
            });
            assert_eq!(follow(&mut f), first);
            f.use_config(settings(0.2, "focused"));
            assert_eq!(follow(&mut f), first, "it is touched");
            f.state_mut().policy.pretend_answered(awaited);
            release_held(f.state_mut());
            assert_eq!(follow(&mut f), first, "it is touched still");
            f.inject(up);
            assert_eq!(follow(&mut f), then);
        }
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
        devices.added(&lid, &Config::default().input, &mut seat);
        assert!(!devices.is_on(Switch::Lid), "open unless it says so");
        assert_eq!(devices.reports(1).first[0].switches, [(Switch::Lid, false)]);

        devices.turned(turned(true));
        devices.turned(turned(true));
        assert!(devices.is_on(Switch::Lid));
        assert!(!devices.is_on(Switch::TabletMode));
        assert_eq!(devices.reports(1).first[0].switches, [(Switch::Lid, true)]);
        devices.follow(&input(FOR_ONE), |_| false, Some(&mut seat));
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
        devices.follow(&input(FOR_ONE), |_| false, None::<&mut FakeSeat>);
        devices.added(&mouse(1, "one"), &input(FOR_ONE), &mut seat);
        assert_eq!(seat.speeds(), [(1, Some(0.5))]);
    }

    #[test]
    fn a_report_says_what_a_device_took_and_what_it_refused() {
        let mut seat = FakeSeat::default();
        let mut devices = Devices::new(input(FOR_ONE));
        devices.added(&mouse(1, "one"), &input(FOR_ONE), &mut seat);
        devices.added(&mouse(2, "two"), &input(FOR_ONE), &mut seat);
        let reports = devices.reports(1);
        let ([report], 1) = (&reports.first[..], reports.more) else {
            panic!("the first of two devices");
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
