// SPDX-License-Identifier: GPL-3.0-or-later
//! The switches of a laptop (ADR-049), which tell how it is folded. They are no input.

use super::DeviceId;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Switch {
    /// On while the lid is closed.
    Lid,
    /// On while the laptop is folded to a tablet.
    TabletMode,
}

impl Switch {
    /// Its name in `kokectl input-devices`.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Lid => "lid",
            Self::TabletMode => "tablet-mode",
        }
    }
}

/// `switch` of `device` was turned on or off. A device added comes with its switches off, and
/// those that are on are turned right after it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct SwitchTurned {
    pub(crate) device: DeviceId,
    pub(crate) switch: Switch,
    pub(crate) on: bool,
}
