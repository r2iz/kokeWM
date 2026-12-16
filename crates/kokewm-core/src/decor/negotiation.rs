// SPDX-License-Identifier: GPL-3.0-or-later
//! Who decorates a window (m2-plan 3.31, the user's decision 5): the client's wish when it
//! states one, else the policy's choice for the window, else the configuration's
//! preference (client-side by default). A client that speaks no decoration protocol for
//! the window (neither xdg-decoration nor KDE's) draws its own: kokeWM could not tell it to
//! stop.

/// Who draws a window's decorations.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Mode {
    /// The client draws them (or none).
    Client,
    /// kokeWM draws them.
    Server,
}

/// The mode of a window whose client speaks a decoration protocol for it (`supported`),
/// asked for `wish` (if it did), and that the policy decorated as `chosen` (if it was
/// asked); `preferred` decides when neither does.
pub(crate) fn negotiate(
    supported: bool,
    wish: Option<Mode>,
    chosen: Option<Mode>,
    preferred: Mode,
) -> Mode {
    if !supported {
        return Mode::Client;
    }
    wish.or(chosen).unwrap_or(preferred)
}
