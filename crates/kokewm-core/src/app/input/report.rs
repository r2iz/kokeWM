// SPDX-License-Identifier: GPL-3.0-or-later
//! What the backend tells of its input devices, for `kokectl input-devices` (ADR-049).

use crate::input::DeviceInfo;
use crate::input::switch::Switch;

/// The backend's input devices.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DeviceReports {
    /// As many as were asked for, in the order they were added.
    pub(crate) first: Vec<DeviceReport>,
    /// How many there are besides.
    pub(crate) more: usize,
}

/// An input device, and the settings the backend asked it to take.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DeviceReport {
    pub(crate) info: DeviceInfo,
    pub(crate) settings: Vec<SettingReport>,
    /// Its switches, and whether each is on.
    pub(crate) switches: Vec<(Switch, bool)>,
    /// The configuration says something else by now, which waits until nothing touches it.
    pub(crate) waits: bool,
}

/// One setting, in the words of `config.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SettingReport {
    pub(crate) key: &'static str,
    pub(crate) value: String,
    /// Why the device did not take it.
    pub(crate) refused: Option<String>,
}

/// The place on the desktop of a drawing tablet or a touch screen, and its settings, which are
/// the app's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlaceReport {
    /// The connector of the output it spans; every output without one.
    pub(crate) output: Option<String>,
    /// Why, in a word.
    pub(crate) why: &'static str,
    /// The keys and values of `[input.tablet]` or `[input.touch]`.
    pub(crate) settings: Vec<(&'static str, String)>,
    /// The configuration says something else by now, which waits until nothing touches it.
    pub(crate) waits: bool,
}
