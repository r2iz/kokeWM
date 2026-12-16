// SPDX-License-Identifier: GPL-3.0-or-later
//! Workspace groups (ADR-022 decision 10; version 2): the policy declares them and owns which
//! window is in which, and which group each output shows; kokeWM shows and draws them.

use super::{AnimationSpec, HeadIdentity};

/// Identifies a group the policy declared; the policy numbers them.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GroupId(pub u32);

/// A place on a grid of groups (Wayfire's workspaces), (0, 0) at the top left.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GridCell {
    /// From the left.
    pub column: u32,
    /// From the top.
    pub row: u32,
}

/// A group the policy declares.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GroupDecl {
    /// The group.
    pub id: GroupId,
    /// For the user (ext-workspace, M6); empty: none.
    pub name: String,
    /// The monitor whose group it is; `None`: any output may show it.
    pub output: Option<HeadIdentity>,
    /// Its place on the grid; `None`: on no grid.
    pub cell: Option<GridCell>,
}

/// Why kokeWM asks to switch an output's group.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum GroupSwitchCause {
    /// The user picked a group in the expo overview.
    Expo,
    /// The user turned the cube to a group.
    Cube,
    /// A client of ext-workspace asked (M6).
    ExtWorkspace,
    /// A key binding of kokeWM's configuration.
    Builtin,
}

/// The policy's answer to [`RequestKind::ActivateGroup`](super::RequestKind::ActivateGroup).
#[derive(Clone, Debug, PartialEq)]
pub struct ActivateGroupReply {
    /// Whether the output switches to the group.
    pub allow: bool,
    /// How the switch goes; `None`: not specified (kokeWM's configuration).
    pub transition: Option<AnimationSpec>,
}
