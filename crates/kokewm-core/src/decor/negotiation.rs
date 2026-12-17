// SPDX-License-Identifier: GPL-3.0-or-later
//! Who decorates a window (m2-plan 3.31, the user's decision 5): the client's wish when it
//! states one, else the policy's choice for the window, else the configuration's
//! preference (client-side by default). A forced preference (`[decoration] force`) wins
//! over both. A client that speaks no decoration protocol for the window (neither
//! xdg-decoration nor KDE's) draws its own, forced or not: kokeWM could not tell it to stop.

/// Who draws a window's decorations.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Mode {
    /// The client draws them (or none).
    Client,
    /// kokeWM draws them.
    Server,
}

/// The configuration's preference.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Preference {
    /// The mode when neither the client nor the policy says, or always when `forced`.
    pub(crate) mode: Mode,
    /// Whether `mode` wins over the client's wish and the policy's choice.
    pub(crate) forced: bool,
}

/// The mode of a window whose client speaks a decoration protocol for it (`supported`),
/// asked for `wish` (if it did), and that the policy decorated as `chosen` (if it was
/// asked); `preference` decides when neither does, or always when it is forced.
pub(crate) fn negotiate(
    supported: bool,
    wish: Option<Mode>,
    chosen: Option<Mode>,
    preference: Preference,
) -> Mode {
    if !supported {
        return Mode::Client;
    }
    if preference.forced {
        return preference.mode;
    }
    wish.or(chosen).unwrap_or(preference.mode)
}
