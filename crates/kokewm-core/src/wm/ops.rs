// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window manager does to its windows (m2-plan 3.10): the operations `wm`
//! applies, made from the policy's checked commands (`app::policy::bridge`) and by the app.
//! In kokeWM's own terms: no contract types here.

use koke_geom::{GlobalLogical, Rect};

use super::groups::GroupId;
use super::{Desk, WindowId};
use crate::input::OutputId;

/// The size mode of a window.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WindowMode {
    Normal,
    Maximized,
    Fullscreen,
}

/// The edges of a window that its client is told are tiled (xdg-shell's `tiled_*`): they
/// touch a neighbour or the edge of the window's area.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TiledEdges {
    pub(crate) left: bool,
    pub(crate) right: bool,
    pub(crate) top: bool,
    pub(crate) bottom: bool,
}

impl TiledEdges {
    pub(crate) const NONE: Self = Self {
        left: false,
        right: false,
        top: false,
        bottom: false,
    };
}

/// One operation on the windows.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum WmOp {
    /// Moves a window's frame (its geometry, with kokeWM's decoration if it has one) to
    /// `rect`; a different size also resizes it. It stays on the desk it goes to already.
    Place(WindowId, Rect<f64, GlobalLogical>),
    /// [`Self::Place`], onto a desk.
    PlaceOn(WindowId, Rect<f64, GlobalLogical>, Desk),
    /// Focuses a window, or no window.
    Focus(Option<WindowId>),
    /// Focuses a window the user activated or clicked, or the modal dialog that stands for it
    /// (`Windows::modal_front`), which goes in front of the window's other dialogs. The focus
    /// goes back from it along the windows it is a dialog of.
    FocusFront(WindowId),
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

impl WmOp {
    /// The window it places, and where, if it places one.
    pub(crate) fn placed(&self) -> Option<(WindowId, Rect<f64, GlobalLogical>)> {
        match *self {
            Self::Place(id, rect) | Self::PlaceOn(id, rect, _) => Some((id, rect)),
            _ => None,
        }
    }

    /// Whether it places window `id`.
    pub(crate) fn places(&self, id: WindowId) -> bool {
        self.placed().is_some_and(|(placed, _)| placed == id)
    }
}
