// SPDX-License-Identifier: GPL-3.0-or-later
//! What the user sends the policy, and the overlays the policy shows for a time (version 8;
//! ADR-047).

use super::PolicyOutputId;
use super::ui::{UiNode, UiVec2};

/// What the user sent the policy (`kokectl policy message`): input the policy does not trust,
/// within the bounds of [`crate::message`]. Version 8.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyMessage {
    /// What it is about, by the policy's own names.
    pub name: String,
    /// Its content, by the policy's own rule; may be empty.
    pub body: String,
}

/// An overlay of the policy's: its own number, under which it shows the overlay again.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OverlayId(pub u32);

/// Which part of its output an overlay lies at: the middle, the middle of an edge, or a corner.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum OverlayAnchor {
    /// The middle of the output.
    Center,
    /// The middle of the top edge.
    Top,
    /// The middle of the bottom edge.
    Bottom,
    /// The middle of the left edge.
    Left,
    /// The middle of the right edge.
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

/// What an overlay shows, where, and for how long.
#[derive(Clone, Debug, PartialEq)]
pub struct Overlay {
    /// What it shows: its root's width and height, in px, are its size.
    pub tree: UiNode,
    /// The output it lies on; `None`: the one the pointer is on, else kokeWM's first.
    pub output: Option<PolicyOutputId>,
    /// The part of the output it lies at.
    pub anchor: OverlayAnchor,
    /// Logical pixels inwards from the edges it is anchored to; along an axis without one, to
    /// the right or down from the middle.
    pub margin: UiVec2,
    /// How long it is shown before it fades, in milliseconds; 0: kokeWM's own.
    pub duration_ms: u32,
}

/// Shows an overlay for a time, above everything of its output and on it alone, or lets it go
/// now. It takes no input and no focus, and is no declaration: checked after its batch
/// ([`crate::overlay`]). Version 8.
#[derive(Clone, Debug, PartialEq)]
pub struct ShowOverlay {
    /// The overlay.
    pub id: OverlayId,
    /// What it shows from now on; `None`: it goes now.
    pub overlay: Option<Overlay>,
}
