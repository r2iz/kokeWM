// SPDX-License-Identifier: GPL-3.0-or-later
//! Snap zones (ADR-022 decision 11; version 2): where a move's drop snaps a window, as the
//! policy declares them; kokeWM tests the pointer against them every step of the move.

use super::{AnimationSpec, HeadIdentity};

/// Identifies a snap zone the policy declared; the policy numbers them.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SnapZoneId(pub u32);

/// An edge, or a corner, of an output's usable area.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SnapEdge {
    /// The top edge.
    Top,
    /// The bottom edge.
    Bottom,
    /// The left edge.
    Left,
    /// The right edge.
    Right,
    /// The top left corner.
    TopLeft,
    /// The top right corner.
    TopRight,
    /// The bottom left corner.
    BottomLeft,
    /// The bottom right corner.
    BottomRight,
}

/// Where a move's pointer snaps: a band along an edge (or two, at a corner) of an output's
/// usable area.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SnapTrigger {
    /// The edge or the corner.
    pub edge: SnapEdge,
    /// Logical pixels into the usable area from the edge; the part of the output outside the
    /// usable area (a panel) counts too.
    pub depth: f64,
    /// At a corner: how far along each edge.
    pub corner: f64,
    /// Snaps at an edge where another output lies past it too; false: no zone snaps there.
    pub inner_edges: bool,
}

/// A rectangle as parts (0 to 1) of an output's usable area.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FractionRect {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// Above 0.
    pub width: f64,
    /// Above 0.
    pub height: f64,
}

/// Where a snapped window goes.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum SnapResult {
    /// It is maximized on that output.
    Maximize,
    /// It goes there (normal state), and back to its size when moved again.
    Rect(FractionRect),
}

/// A snap zone the policy declares.
#[derive(Clone, Debug, PartialEq)]
pub struct SnapZone {
    /// The zone.
    pub id: SnapZoneId,
    /// The outputs it is on, by monitor (a head matches on its non-empty fields); empty:
    /// every output.
    pub outputs: Vec<HeadIdentity>,
    /// Where the pointer snaps.
    pub trigger: SnapTrigger,
    /// Where the window goes.
    pub result: SnapResult,
    /// How it goes there; `None`: not specified (at once by default).
    pub transition: Option<AnimationSpec>,
}
