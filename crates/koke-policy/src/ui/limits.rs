// SPDX-License-Identifier: GPL-3.0-or-later
//! The caps of the UI (m6-plan 4.3, 4.3a) and kokeWM's whole budget of declarations
//! (m6-plan 4.11). A declaration past a cap is refused ([`DeclarationRefusal::Invalid`]
//! (crate::contract::DeclarationRefusal)); a batch that leaves the declarations past the
//! budget is refused ([`DeclarationRefusal::Budget`](crate::contract::DeclarationRefusal)).
//! A number outside its range is clamped (the ranges are in [`super::check`]).

use std::ops::RangeInclusive;

use crate::contract::UiLimits;

/// The caps kokeWM announces at the handshake (`Welcome.ui_limits`, version 3): the ones it
/// checks. Raising one later breaks no host; lowering one would.
pub const fn announced() -> UiLimits {
    UiLimits {
        max_nodes: MAX_NODES as u32,
    }
}

/// The most decoration slots.
pub const MAX_SLOTS: usize = 64;
/// The most nodes of one slot's tree (and of a window's, after its diff).
pub const MAX_NODES: usize = 4096;
/// The deepest a tree goes (its root is at depth 1).
pub const MAX_DEPTH: usize = 64;
/// The longest literal text of one node, in bytes.
pub const MAX_LITERAL: usize = 4096;
/// The most bytes of literal text of one slot.
pub const MAX_SLOT_TEXT: usize = 64 * 1024;
/// The most operations of one patch.
pub const MAX_OPS: usize = 1024;
/// The longest font family name, in bytes.
pub const MAX_FONT_NAME: usize = 64;
/// The widest inset, in logical px.
pub const MAX_INSET: u32 = 256;
/// The widest band of a resize edge, in logical px.
pub const MAX_EDGE_BAND: u32 = 32;
/// The most nodes of a decoration cursor's tree (a small tree: m6-plan 4.8).
pub const MAX_CURSOR_NODES: usize = 64;
/// The most nodes of an overlay's tree (a small tree, laid out on kokeWM's loop: ADR-047).
pub const MAX_OVERLAY_NODES: usize = 64;

/// The most atoms of a slot's state space (256 combinations).
pub const MAX_ATOMS: usize = 8;
/// The most atoms that ask for a rebuild.
pub const MAX_REBUILD_ATOMS: usize = 8;
/// The most cases of one node.
pub const MAX_CASES: usize = 16;
/// The most insets cases of one decoration.
pub const MAX_INSETS_CASES: usize = 16;
/// The longest pattern of a matcher, in bytes.
pub const MAX_PATTERN: usize = 256;

/// The most tracks of one node.
pub const MAX_TRACKS: usize = 16;
/// The fewest and the most segments of one track.
pub const SEGMENTS: RangeInclusive<usize> = 1..=32;
/// The most tracks of one slot.
pub const MAX_SLOT_TRACKS: usize = 4096;
/// The longest wait or move of a segment, in ms.
pub const MAX_SEGMENT_MS: u32 = 5000;
/// The most times a track plays.
pub const MAX_REPEAT: u32 = 16;
/// The longest a track plays in all (every segment, every time), in ms.
pub const MAX_TRACK_MS: u64 = 30_000;

/// The most bindings of one node.
pub const MAX_BINDINGS: usize = 4;
/// The most stages of one binding.
pub const MAX_STAGES: usize = 4;
/// The most bindings of one slot.
pub const MAX_SLOT_BINDINGS: usize = 256;
/// The most milliseconds a binding's spin back adds for each degree it goes back (version 5;
/// m8-stage5-freeze 1.6, judgment-log 132.2).
pub const MAX_SPIN_BACK_MS_PER_DEGREE: f32 = 10.0;

/// The fewest and the most stops of a gradient.
pub const STOPS: RangeInclusive<usize> = 2..=8;
/// The most shadows of one style.
pub const MAX_SHADOWS: usize = 4;
/// The most text shadows of one style (version 5; m8-stage5-freeze 1.6, J-8403).
pub const MAX_TEXT_SHADOWS: usize = 4;
/// A text shadow's largest radius, logical px (m8-stage5-freeze 1.6: P0-T's 64, J-8463,
/// J-8522; the contract's value, which `koke_ui::limits` mirrors for its clamp: an L0 in
/// kokewm-core keeps the four text shadow limits equal).
pub const MAX_TEXT_SHADOW_RADIUS: f32 = 64.0;
/// A text shadow's largest spread, logical px.
pub const MAX_TEXT_SHADOW_SPREAD: f32 = 16.0;
/// A text shadow's farthest offset either way, logical px.
pub const MAX_TEXT_SHADOW_OFFSET: f32 = 64.0;
/// The most nodes with a backdrop in one tree (a window's).
pub const MAX_BACKDROP_NODES: usize = 4;

/// The longest side of a declared image, in pixels.
pub const MAX_IMAGE_SIDE: u32 = 256;
/// The scales an image may be for, in 120ths.
pub const IMAGE_SCALE120: RangeInclusive<u32> = 120..=480;
/// The bytes of an image's key (a SHA-256).
pub const IMAGE_KEY_BYTES: usize = 32;

/// How much of each kind declarations hold, over every slot; [`BUDGET`] is the most kokeWM
/// takes (m6-plan 4.11).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct UiCounts {
    /// Nodes.
    pub nodes: usize,
    /// Bytes of literal text.
    pub text: usize,
    /// Tracks.
    pub tracks: usize,
    /// Segments.
    pub segments: usize,
    /// Cases.
    pub cases: usize,
    /// Bindings.
    pub bindings: usize,
    /// Nodes with Aero paint (a backdrop, a gradient or an image fill).
    pub aero_nodes: usize,
}

/// The budget m6-plan 4.11 gives (its numbers are inferred, to be measured in U5).
pub const BUDGET: UiCounts = UiCounts {
    nodes: 32_768,
    text: 1024 * 1024,
    tracks: 16_384,
    segments: 65_536,
    cases: 65_536,
    bindings: 16_384,
    aero_nodes: 4096,
};
