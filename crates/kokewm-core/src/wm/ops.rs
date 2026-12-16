// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window manager does to its windows (m2-plan 3.10): the operations `wm`
//! applies, made from the policy's checked commands (`app::policy::bridge`) and by the app.
//! In kokeWM's own terms: no contract types here.

use koke_geom::{GlobalLogical, Rect};

use super::WindowId;
use super::groups::GroupId;
use crate::input::OutputId;

/// The size mode of a window.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WindowMode {
    Normal,
    Maximized,
    Fullscreen,
}

/// One operation on the windows.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum WmOp {
    /// Moves a window's frame (its geometry, with kokeWM's decoration if it has one) to
    /// `rect`; a different size also resizes it.
    Place(WindowId, Rect<f64, GlobalLogical>),
    /// Focuses a window, or no window.
    Focus(Option<WindowId>),
    /// Puts a window in front.
    Raise(WindowId),
    /// Puts a window at the back.
    Lower(WindowId),
    /// Hides a window for the policy (another workspace, say), or shows it again.
    SetHidden(WindowId, bool),
    /// Minimizes a window, or restores it.
    SetMinimized(WindowId, bool),
    /// Sets a window's size mode.
    SetMode(WindowId, WindowMode),
    /// Puts a window into a group of the policy's, or into none.
    SetGroup(WindowId, Option<GroupId>),
    /// An output shows a group of the policy's, or none.
    ShowGroup(OutputId, Option<GroupId>),
    /// A window's output shows the window's group, if that group hides the window (the
    /// policy allowed it to be activated). If the output may not show that group (another
    /// connected monitor's: `Groups::may_show`), the window joins the group the output shows
    /// instead, and the output keeps it.
    ShowGroupOf(WindowId),
}
