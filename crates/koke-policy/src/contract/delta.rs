// SPDX-License-Identifier: GPL-3.0-or-later
//! The world as a change (ADR-022 decision 6; version 2).

use super::{GroupDecl, OutputInfo, OwnerKind, PolicyWindowId, WindowInfo};

/// What changed in the world since the one whose serial is `base`: kokeWM sends it, instead
/// of the whole [`World`](super::World), before a request or an event whose world changed,
/// and the host applies it to the world it holds ([`delta`](crate::delta)). A part that is
/// `None` did not change.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldDelta {
    /// The serial of the world it makes.
    pub serial: u64,
    /// The serial of the world it applies to; a host that holds another sends
    /// [`FromPolicy::Resync`](super::FromPolicy::Resync).
    pub base: u64,
    /// The windows mapped or changed since, whole.
    pub windows: Vec<WindowInfo>,
    /// The windows unmapped since.
    pub removed: Vec<PolicyWindowId>,
    /// All the outputs, if they changed.
    pub outputs: Option<Vec<OutputInfo>>,
    /// The whole stack, front to back, if it changed.
    pub stack: Option<Vec<PolicyWindowId>>,
    /// The window focus, if it changed (to `Some(None)`: no window has the focus).
    pub window_focus: Option<Option<PolicyWindowId>>,
    /// What holds the keyboard, if that changed.
    pub keyboard_owner: Option<OwnerKind>,
    /// All the declared groups, if they changed.
    pub groups: Option<Vec<GroupDecl>>,
}
