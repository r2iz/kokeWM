// SPDX-License-Identifier: GPL-3.0-or-later
//! The caps of a tree (m6-plan 4.3, 4.3a) and where its layout runs (the user's answer of
//! 2026-10-23: 4096 nodes from the start; trees of up to 256 nodes are laid out in the
//! frame, larger ones on the layout worker; J-4253: so are deep or costly ones, however few
//! their nodes).
//!
//! [`MAX_NODES`] is the number kokeWM announces to the host at the handshake, so that it can
//! be raised later without breaking a host (lowering it would break one).

use std::ops::RangeInclusive;
use std::time::Duration;

/// The most nodes of one tree (a slot's, and a window's after its diff). Announced to the
/// host at the handshake.
pub const MAX_NODES: usize = 4096;
/// The most nodes a tree may lay out with in the frame; a tree of more is laid out on the
/// [`LayoutWorker`](crate::LayoutWorker) (P0: 256 nodes of the shapes it measured took at
/// most 0.85 ms).
pub const SYNC_LAYOUT_NODES: usize = 256;
/// The most a tree's layout may cost in the frame, each node costing its depth up to
/// [`LAYOUT_COST_DEPTH`]; a tree that costs more is laid out on the
/// [`LayoutWorker`](crate::LayoutWorker) however few its nodes (J-4253's safety net). Chosen for
/// the main loop's UI share of 500 µs, which a loop's layout and its publication share, with a
/// margin of a fifth (J-5994, J-4260's method): the costliest shape measured within it (chains
/// of seven nested boxes that grow with rows and columns alternating and a text at their foot,
/// cost 347) took at most about 330 µs to lay out and publish on the main loop at a quiet time in
/// a release build, a millisecond between loops. That was measured for one lane: a window's two
/// lanes during a configure are two units, the second waiting for the next loop when it does not
/// fit (L1-2, J-5925; two lanes of the costliest shape in one unit took about 554–578 µs). A tree
/// of 256 nodes costs at least 511 (a flat one): past it, as 256 nodes three deep (cost 749,
/// J-4260's 768).
pub const SYNC_LAYOUT_COST: usize = 384;
/// The depth from which a node costs no more (a nested box asks its child for about as many
/// sizes from there down).
pub const LAYOUT_COST_DEPTH: usize = 8;
/// The deepest a tree goes (its root is at depth 1).
pub const MAX_DEPTH: usize = 64;
/// The longest literal text of one node, in bytes.
pub const MAX_LITERAL: usize = 4096;
/// The most bytes of literal text of one tree.
pub const MAX_TREE_TEXT: usize = 64 * 1024;
/// The longest font family name, in bytes.
pub const MAX_FONT_NAME: usize = 64;
/// The most operations of one patch.
pub const MAX_OPS: usize = 1024;
/// The widest inset, in logical px (wider ones are clamped).
pub const MAX_INSET: u32 = 256;
/// The widest band of a resize edge, in logical px (wider ones are clamped).
pub const MAX_EDGE_BAND: u32 = 32;
/// A resize edge's band when the node names none, in logical px.
pub const DEFAULT_EDGE_BAND: u32 = 4;
/// How far along an edge from a corner its band is the corner's, in logical px (or the
/// band's width, when that is wider).
pub const CORNER_REACH: f32 = 16.0;
/// The most atoms of a state space (256 combinations).
pub const MAX_ATOMS: usize = 8;
/// The most cases of one node.
pub const MAX_CASES: usize = 16;
/// The most insets cases of one decoration.
pub const MAX_INSETS_CASES: usize = 16;
/// The longest pattern of a matcher, in bytes.
pub const MAX_PATTERN: usize = 256;
/// The fewest and the most stops of a gradient.
pub const STOPS: RangeInclusive<usize> = 2..=8;
/// The most shadows of one style.
pub const MAX_SHADOWS: usize = 4;
/// The most text shadows of one style (m8-plan 3.1; the contract's, m8-stage5-freeze 1.6:
/// this and the three below mirror `koke_policy::ui::limits`, kept equal by an L0 in
/// kokewm-core).
pub const MAX_TEXT_SHADOWS: usize = 4;
/// A text shadow's largest radius, logical px (larger ones are clamped; the contract's).
pub const MAX_TEXT_SHADOW_RADIUS: f32 = 64.0;
/// A text shadow's largest spread, logical px (larger ones are clamped; the contract's).
pub const MAX_TEXT_SHADOW_SPREAD: f32 = 16.0;
/// A text shadow's farthest offset either way, logical px (farther ones are clamped; the
/// contract's).
pub const MAX_TEXT_SHADOW_OFFSET: f32 = 64.0;
/// The most nodes of one tree (a window's, after its diff) with a backdrop in any of their
/// styles.
pub const MAX_BACKDROP_NODES: usize = 4;
/// The most bytes of a window's title a decoration reads (m4-plan 3.29).
pub const TITLE_BYTES: usize = 512;
/// The most layouts the [`LayoutWorker`](crate::LayoutWorker) holds waiting (one a key).
pub const MAX_WAITING_LAYOUTS: usize = 1024;
/// The longest a spring moves: one that has not landed by then jumps to its target (m6-plan
/// 4.3a; so that a frame is never asked for without end).
pub const MAX_SPRING: Duration = Duration::from_secs(10);
/// The longest wait and the longest move of a track's segment, and a timed animation's
/// duration, in ms (longer ones are clamped).
pub const MAX_SEGMENT_MS: u32 = 5000;
/// The most rounds of a track (more are clamped; `None` and 0 are one).
pub const MAX_REPEAT: u32 = 16;
/// How far back an input's velocity looks (m6-plan 4.3a; inferred).
pub const VELOCITY_WINDOW: Duration = Duration::from_millis(100);
/// The fastest an input moves on an axis, in logical px a second (faster is clamped).
pub const MAX_INPUT_SPEED: f64 = 20_000.0;
/// The slowest the pointer goes, in logical px a second, for its velocity to have a direction
/// (an angle's dead zone: slower keeps the angle before; m8-stage5-freeze 1.6, inferred until
/// S13's feel, J-8408).
pub const ANGLE_DEAD_SPEED: f64 = 60.0;
/// The nearest a press's offset is to its origin, in logical px, for it to have a direction
/// (an angle's dead zone: nearer keeps the angle before; m8-stage5-freeze 1.6, inferred until
/// S13's feel, J-8408).
pub const ANGLE_DEAD_OFFSET: f64 = 4.0;
/// How far, in degrees, an angle's value unwinds from 0 before it winds back by whole turns: 9
/// turns, which a spin back keeps (it never reaches the rotation's ±3600; m8-stage5-freeze 1.6,
/// J-8433, judgment-log 132.3's J-9050; inferred until S13's feel, J-8408).
pub const MAX_UNWOUND_ANGLE: f64 = 3240.0;
