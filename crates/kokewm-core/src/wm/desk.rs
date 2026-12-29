// SPDX-License-Identifier: GPL-3.0-or-later
//! Which outputs a window can be on (ADR-051). The monitors make one desk together, and a
//! window on it may reach over the edge from one to the next. Each virtual output is a desk of
//! its own: it shows the windows that were put on it, wherever they lie, and no window of
//! another desk, however far that reaches.

use crate::input::OutputId;

/// The desk of a window or an output.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Desk {
    /// The monitors'. Without a monitor its windows are on no output, and wait for one.
    #[default]
    Monitors,
    /// The virtual output's of this id.
    Virtual(OutputId),
}
