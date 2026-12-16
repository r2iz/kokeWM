// SPDX-License-Identifier: GPL-3.0-or-later
//! What a taskbar asks of a window (wlr-foreign-toplevel-management; version 3,
//! m6-stage3-freeze 1.2, 3): kokeWM asks the policy ([`RequestKind::Toplevel`]
//! (super::RequestKind::Toplevel)), which answers as it answers an activation.

use super::{PolicyOutputId, PolicyWindowId};

/// Where a taskbar wants a window fullscreen.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FullscreenAction {
    /// Fullscreen, or back from it.
    pub fullscreen: bool,
    /// The output; `None`: the one the window is on (always `None` when `fullscreen` is
    /// false).
    pub output: Option<PolicyOutputId>,
}

/// What a taskbar asks of a window.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ToplevelAction {
    /// Activate it (restore it, switch to its group, raise and focus it).
    Activate,
    /// Ask it to close.
    Close,
    /// Minimize or restore it.
    SetMinimized(bool),
    /// Maximize it, or back from it.
    SetMaximized(bool),
    /// Fullscreen it, or back from it.
    SetFullscreen(FullscreenAction),
}

/// May a taskbar do this to the window? Answered with [`Reply::Allow`](super::Reply::Allow).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ToplevelRequest {
    /// The window.
    pub id: PolicyWindowId,
    /// What the taskbar asks.
    pub action: ToplevelAction,
}
