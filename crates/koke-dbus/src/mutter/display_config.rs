// SPDX-License-Identifier: GPL-3.0-or-later
//! `org.gnome.Mutter.DisplayConfig` (m3-plan P3, 3 の 19): the monitors and their layout,
//! read only. `GetCurrentState` answers from the compositor's outputs; `MonitorsChanged`
//! follows each change of them; `ApplyMonitorsConfig` is refused (the outputs are
//! configured by kokeWM's `outputs.toml` and kokectl until M6). The other methods of
//! Mutter's interface are not offered (xdg-desktop-portal-gnome 50 does not call them).
//!
//! The signature of `GetCurrentState` is the one X5 recorded from mutter 50.5:
//! `(u a((ssss)a(siiddada{sv})a{sv}) a(iiduba(ssss)a{sv}) a{sv})`.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use zbus::fdo;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedValue, Str};

use super::{
    DisplayState, LogicalMonitor, Monitor, MonitorId, MonitorMode, MutterBackend, Transform,
    call_error,
};

type Props = HashMap<String, OwnedValue>;
type WireMonitorId = (String, String, String, String);
type WireMode = (String, i32, i32, f64, f64, Vec<f64>, Props);
type WireMonitor = (WireMonitorId, Vec<WireMode>, Props);
type WireLogical = (i32, i32, f64, u32, bool, Vec<WireMonitorId>, Props);
type WireState = (u32, Vec<WireMonitor>, Vec<WireLogical>, Props);
type WireApplied = (i32, i32, f64, u32, bool, Vec<(String, String, Props)>);

/// Mutter's layout mode of logical monitors placed in logical pixels (kokeWM's layout).
const LAYOUT_MODE_LOGICAL: u32 = 1;

/// The `DisplayConfig` face's object.
pub(crate) struct DisplayConfigFace {
    backend: Arc<dyn MutterBackend>,
    deadline: Duration,
    /// The serial of the current state: one more for each change the compositor told of.
    serial: Arc<AtomicU32>,
}

impl DisplayConfigFace {
    /// The face of `backend`'s monitors, waiting `deadline` for each answer, numbering the
    /// states with `serial`.
    pub(crate) fn new(
        backend: Arc<dyn MutterBackend>,
        deadline: Duration,
        serial: Arc<AtomicU32>,
    ) -> Self {
        Self {
            backend,
            deadline,
            serial,
        }
    }

    async fn state(&self) -> fdo::Result<DisplayState> {
        self.backend
            .display_state()
            .wait(self.deadline)
            .await
            .map_err(call_error)
    }
}

#[zbus::interface(name = "org.gnome.Mutter.DisplayConfig")]
impl DisplayConfigFace {
    /// The monitors, their modes and their layout.
    #[zbus(out_args("serial", "monitors", "logical_monitors", "properties"))]
    async fn get_current_state(&self) -> fdo::Result<WireState> {
        let state = self.state().await?;
        Ok(wire_state(self.serial.load(Ordering::Relaxed), &state))
    }

    /// Refused: the outputs are kokeWM's configuration's (m3-plan 3 の 19).
    async fn apply_monitors_config(
        &self,
        _serial: u32,
        _method: u32,
        _logical_monitors: Vec<WireApplied>,
        _properties: Props,
    ) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported(
            "kokeWM's outputs are configured by outputs.toml and kokectl".into(),
        ))
    }

    /// The monitors or their layout changed.
    #[zbus(signal)]
    pub(crate) async fn monitors_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    /// Displays are on (kokeWM's power saving is its own, not this face's).
    #[zbus(property)]
    fn power_save_mode(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn panel_orientation_managed(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn apply_monitors_config_allowed(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn night_light_supported(&self) -> bool {
        false
    }

    /// A monitor that is not built in shows the desktop (false when the compositor does
    /// not answer).
    #[zbus(property)]
    async fn has_external_monitor(&self) -> bool {
        self.state()
            .await
            .is_ok_and(|state| state.monitors.iter().any(|m| !m.builtin))
    }

    /// No backlight is controlled through this face.
    #[zbus(property)]
    fn backlight(&self) -> (u32, Vec<Props>) {
        (0, Vec::new())
    }
}

/// `state`, numbered `serial`, as `GetCurrentState` returns it.
fn wire_state(serial: u32, state: &DisplayState) -> WireState {
    let monitors = state.monitors.iter().map(wire_monitor).collect();
    let logical = state.logical_monitors.iter().map(wire_logical).collect();
    let properties = props([
        ("layout-mode", OwnedValue::from(LAYOUT_MODE_LOGICAL)),
        ("supports-changing-layout-mode", OwnedValue::from(false)),
    ]);
    (serial, monitors, logical, properties)
}

fn wire_monitor(monitor: &Monitor) -> WireMonitor {
    let modes = monitor.modes.iter().map(wire_mode).collect();
    let properties = props([
        ("display-name", text(&monitor.display_name)),
        ("is-builtin", OwnedValue::from(monitor.builtin)),
    ]);
    (wire_id(&monitor.id), modes, properties)
}

/// A mode: Mutter names it `WIDTHxHEIGHT@HZ`, the rate with three decimals, and marks the
/// current and the preferred ones (the keys are absent otherwise).
fn wire_mode(mode: &MonitorMode) -> WireMode {
    let hz = f64::from(mode.refresh_mhz) / 1000.0;
    let name = format!("{}x{}@{hz:.3}", mode.width, mode.height);
    let marks = [
        ("is-current", mode.current),
        ("is-preferred", mode.preferred),
    ];
    let properties = props(
        marks
            .into_iter()
            .filter(|&(_, set)| set)
            .map(|(key, _)| (key, OwnedValue::from(true))),
    );
    (
        name,
        mode.width,
        mode.height,
        hz,
        mode.preferred_scale,
        mode.supported_scales.clone(),
        properties,
    )
}

fn wire_logical(logical: &LogicalMonitor) -> WireLogical {
    (
        logical.x,
        logical.y,
        logical.scale,
        wire_transform(logical.transform),
        logical.primary,
        logical.monitors.iter().map(wire_id).collect(),
        Props::new(),
    )
}

fn wire_id(id: &MonitorId) -> WireMonitorId {
    (
        id.connector.clone(),
        id.vendor.clone(),
        id.product.clone(),
        id.serial.clone(),
    )
}

/// Mutter's numbering of the transforms (that of `wl_output.transform`).
fn wire_transform(transform: Transform) -> u32 {
    match transform {
        Transform::Normal => 0,
        Transform::Rotate90 => 1,
        Transform::Rotate180 => 2,
        Transform::Rotate270 => 3,
        Transform::Flipped => 4,
        Transform::Flipped90 => 5,
        Transform::Flipped180 => 6,
        Transform::Flipped270 => 7,
    }
}

fn text(value: &str) -> OwnedValue {
    OwnedValue::from(Str::from(value.to_owned()))
}

fn props<'a>(entries: impl IntoIterator<Item = (&'a str, OwnedValue)>) -> Props {
    entries
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mutter::{FakeAnswers, FakeMutterBackend};

    fn monitor(connector: &str, serial: &str, builtin: bool) -> Monitor {
        Monitor {
            id: MonitorId {
                connector: connector.into(),
                vendor: "GSM".into(),
                product: "27GN950".into(),
                serial: serial.into(),
            },
            instance: 1,
            display_name: "GSM 27GN950".into(),
            builtin,
            modes: vec![MonitorMode {
                width: 3840,
                height: 2160,
                refresh_mhz: 59_997,
                preferred_scale: 1.5,
                supported_scales: vec![1.5],
                current: true,
                preferred: false,
            }],
        }
    }

    fn state() -> DisplayState {
        let dp2 = monitor("DP-2", "S1", false);
        DisplayState {
            logical_monitors: vec![LogicalMonitor {
                x: 0,
                y: 0,
                scale: 1.5,
                transform: Transform::Rotate270,
                primary: true,
                monitors: vec![dp2.id.clone()],
            }],
            monitors: vec![dp2],
        }
    }

    fn face(answers: FakeAnswers, deadline: Duration) -> DisplayConfigFace {
        let backend = FakeMutterBackend::new(state(), answers);
        DisplayConfigFace::new(Arc::new(backend), deadline, Arc::new(AtomicU32::new(7)))
    }

    fn get<'a, T: TryFrom<&'a OwnedValue>>(props: &'a Props, key: &str) -> Option<T> {
        props.get(key).and_then(|v| T::try_from(v).ok())
    }

    /// The shape xdg-desktop-portal-gnome reads (X5's contract-calls.txt): the monitor's
    /// four ids, its modes named WxH@Hz, the logical monitor naming it by the same ids.
    #[test]
    fn the_current_state_is_the_compositors_in_mutters_shape() {
        let face = face(FakeAnswers::Answer, Duration::from_secs(5));
        let (serial, monitors, logical, properties) =
            async_io::block_on(face.get_current_state()).expect("an answer");

        assert_eq!(serial, 7);
        let id = (
            "DP-2".to_owned(),
            "GSM".to_owned(),
            "27GN950".to_owned(),
            "S1".to_owned(),
        );
        let [(monitor_id, modes, monitor_props)] = &monitors[..] else {
            panic!("one monitor: {monitors:?}");
        };
        assert_eq!(monitor_id, &id);
        assert_eq!(
            get::<&str>(monitor_props, "display-name"),
            Some("GSM 27GN950")
        );
        assert_eq!(get::<bool>(monitor_props, "is-builtin"), Some(false));
        let [(name, w, h, hz, preferred_scale, scales, mode_props)] = &modes[..] else {
            panic!("one mode: {modes:?}");
        };
        assert_eq!(name, "3840x2160@59.997");
        assert_eq!((*w, *h), (3840, 2160));
        assert!((hz - 59.997).abs() < 1e-9, "{hz}");
        assert_eq!((*preferred_scale, scales.clone()), (1.5, vec![1.5]));
        assert_eq!(get::<bool>(mode_props, "is-current"), Some(true));
        assert!(
            !mode_props.contains_key("is-preferred"),
            "absent unless set"
        );

        let [(x, y, scale, transform, primary, shown, logical_props)] = &logical[..] else {
            panic!("one logical monitor: {logical:?}");
        };
        assert_eq!((*x, *y, *scale, *transform, *primary), (0, 0, 1.5, 3, true));
        assert_eq!(shown, &[id]);
        assert!(logical_props.is_empty());
        assert_eq!(get::<u32>(&properties, "layout-mode"), Some(1));
        assert_eq!(
            get::<bool>(&properties, "supports-changing-layout-mode"),
            Some(false)
        );
    }

    #[test]
    fn the_transforms_are_numbered_as_wl_output_numbers_them() {
        let all = [
            Transform::Normal,
            Transform::Rotate90,
            Transform::Rotate180,
            Transform::Rotate270,
            Transform::Flipped,
            Transform::Flipped90,
            Transform::Flipped180,
            Transform::Flipped270,
        ];
        let numbers: Vec<u32> = all.into_iter().map(wire_transform).collect();
        assert_eq!(numbers, [0, 1, 2, 3, 4, 5, 6, 7]);
    }

    /// A compositor that does not answer fails the call at the deadline (TimedOut); one
    /// that dropped the question fails it at once.
    #[test]
    fn an_unanswered_question_fails_the_call() {
        let silent = face(FakeAnswers::Never, Duration::from_millis(20));
        let e = async_io::block_on(silent.get_current_state()).expect_err("no answer");
        assert!(matches!(e, fdo::Error::TimedOut(_)), "{e:?}");

        let dropped = face(FakeAnswers::Drop, Duration::from_secs(5));
        let e = async_io::block_on(dropped.get_current_state()).expect_err("dropped");
        assert!(matches!(e, fdo::Error::Failed(_)), "{e:?}");
    }

    /// m3-plan 3 の 19: read only.
    #[test]
    fn applying_a_configuration_is_refused() {
        let face = face(FakeAnswers::Answer, Duration::from_secs(5));
        let e = async_io::block_on(face.apply_monitors_config(7, 1, Vec::new(), Props::new()))
            .expect_err("refused");
        assert!(matches!(e, fdo::Error::NotSupported(_)), "{e:?}");
        assert!(!face.apply_monitors_config_allowed());
    }

    #[test]
    fn an_external_monitor_is_one_that_is_not_built_in() {
        let face = face(FakeAnswers::Answer, Duration::from_secs(5));
        assert!(async_io::block_on(face.has_external_monitor()));

        let mut builtin = state();
        builtin.monitors[0].builtin = true;
        let backend = FakeMutterBackend::new(builtin, FakeAnswers::Answer);
        let face = DisplayConfigFace::new(
            Arc::new(backend),
            Duration::from_secs(5),
            Arc::new(AtomicU32::new(1)),
        );
        assert!(!async_io::block_on(face.has_external_monitor()));
    }
}
