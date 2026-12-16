// SPDX-License-Identifier: GPL-3.0-or-later
//! How a node moves, as declared (m6-plan 3.57, 3.61, 4.3a; ADR-031 decisions 14-16, 34-37):
//! draw-only tracks a state change starts ([`Motion`]), implicit animations of resolved
//! values ([`Animation`]) and values the user's interaction drives ([`Binding`]). None of
//! them moves layout, hits or insets.
//!
//! The tree only carries them. Playing them is the app's: it evaluates them at a frame's
//! target presentation time and hands the values in through [`crate::Animator`] (m6-plan U5).

use koke_anim::Curve;

use crate::style::{Color, Vec2};

/// A node's draw-only tracks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Motion {
    /// At most 16.
    pub tracks: Vec<Track>,
}

/// One track: segments a trigger starts, of one property.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// What starts it.
    pub trigger: Trigger,
    /// 1 to 32, each waiting its delay after the one before.
    pub segments: Vec<Segment>,
    /// How many times it plays in all, `1..=16`; `None`: once.
    pub repeat: Option<u32>,
}

/// One step of a track.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    /// The wait before it, ms (at most 5000).
    pub delay_ms: u32,
    /// How long it moves, ms (at most 5000; 0: a jump).
    pub duration_ms: u32,
    /// Where it moves to.
    pub value: MotionValue,
    /// How; `None`: linear.
    pub curve: Option<Curve>,
}

/// A track's value.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum MotionValue {
    /// Logical px, added to the style's.
    Offset(Vec2),
    /// Multiplied with the style's.
    Scale(Vec2),
    /// Degrees, clockwise, added.
    Rotation(f32),
    /// Multiplied with the node's and its children's.
    Opacity(f32),
    /// Multiplied with the node and its children, premultiplied.
    Tint(Color),
}

/// What starts a track: a state change.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Trigger {
    /// The node starts to be drawn for its window.
    Appear,
    /// The pointer comes onto the node.
    HoverEnter,
    /// The pointer leaves it.
    HoverLeave,
    /// A button is pressed on it.
    Press,
    /// The button is released.
    Release,
    /// The window gains the policy's focus.
    FocusGain,
    /// The window loses it.
    FocusLoss,
    /// A press and a release on the node.
    Click,
}

/// An implicit animation: how a resolved value moves to a new one.
#[derive(Clone, Debug, PartialEq)]
pub enum Animation {
    /// At once, over an ancestor's.
    None,
    /// A spring.
    Spring(SpringSpec),
    /// A duration and a curve.
    Timed {
        /// ms.
        duration_ms: u32,
        /// `None`: linear.
        curve: Option<Curve>,
    },
}

/// A spring as the user writes it (SwiftUI's).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SpringSpec {
    /// Seconds, `0.05..=5`.
    pub response: f32,
    /// `0.1..=2`.
    pub damping_fraction: f32,
}

impl SpringSpec {
    /// No overshoot (the SDK's `Animation.Default`; ADR-031 decision 35, inferred).
    pub const SMOOTH: Self = Self::new(0.5, 1.0);
    /// A little overshoot.
    pub const SNAPPY: Self = Self::new(0.5, 0.85);
    /// A visible bounce.
    pub const BOUNCY: Self = Self::new(0.5, 0.7);

    const fn new(response: f32, damping_fraction: f32) -> Self {
        Self {
            response,
            damping_fraction,
        }
    }

    /// Its numbers clamped to their ranges; one that is not a number is [`Self::SMOOTH`]'s.
    pub fn clamped(self) -> Self {
        let within =
            |v: f32, lo: f32, hi: f32, or: f32| if v.is_nan() { or } else { v.clamp(lo, hi) };
        Self {
            response: within(self.response, 0.05, 5.0, Self::SMOOTH.response),
            damping_fraction: within(
                self.damping_fraction,
                0.1,
                2.0,
                Self::SMOOTH.damping_fraction,
            ),
        }
    }
}

/// The animation of one property.
#[derive(Clone, Debug, PartialEq)]
pub struct PropertyAnimation {
    /// The property.
    pub property: Property,
    /// Its animation.
    pub animation: Animation,
}

/// What an implicit animation moves.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Property {
    /// The solid color and the gradient stops' colors.
    Fill,
    /// The border's width and color.
    Border,
    /// The text's and the icons' color.
    Color,
    /// The opacity.
    Opacity,
    /// The corner radius.
    CornerRadius,
    /// The shadows' colors, radii, offsets and spreads (the same count only).
    Shadows,
    /// Offset, scale and rotation.
    Transform,
    /// The blur's radius, saturation and tint.
    Backdrop,
    /// The FLIP box, appearing and leaving.
    Layout,
    /// The text shadows' colors and offsets (the same count and blends only; their radii and
    /// spreads change at once: m8-plan 3.1).
    TextShadows,
}

/// A value the user's interaction drives: draw-only targets, at most 4 fixed stages.
#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    /// What it drives.
    pub target: BindTarget,
    /// What drives it.
    pub source: BindingSource,
    /// Which of the source's numbers.
    pub component: InputComponent,
    /// At most 4, in order.
    pub stages: Vec<Stage>,
    /// The `*Mix` targets: 0 is the resolved color (of each text shadow: its own), 1 this
    /// one.
    pub mix_to: Color,
    /// How the value drawn chases the value driven while the source is on
    /// ([`Binding::chase`]); [`Animation::None`]: the value driven is drawn.
    pub chase: Animation,
    /// How the value goes back once the source is off ([`Binding::going_back`]); `None`: on
    /// its property's spring from the turn nearest the declared value.
    pub spin_back: Option<SpinBack>,
}

/// A binding's timed way back from the value drawn with all its turns (m8-stage5-freeze 1.4).
#[derive(Clone, Debug, PartialEq)]
pub struct SpinBack {
    /// ms, before the degrees' (at most 5000 in all).
    pub duration_ms: u32,
    /// `None`: linear.
    pub curve: Option<Curve>,
    /// The ms it adds for each degree it goes back.
    pub ms_per_degree: f32,
}

/// What a binding drives.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BindTarget {
    OffsetX,
    OffsetY,
    Scale,
    ScaleX,
    ScaleY,
    Rotation,
    Opacity,
    FillMix,
    ColorMix,
    ShadowMix,
    /// The text shadows' colors toward `mix_to` (m8-plan 3.1).
    TextShadowMix,
}

/// What drives a binding.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BindingSource {
    /// The pointer while it is on the node or the decoration.
    Pointer,
    /// A button held on the node.
    Press,
    /// The window being moved.
    WindowDrag,
    /// The window being resized.
    WindowResize,
}

/// One number of an interaction.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum InputComponent {
    X,
    Y,
    Length,
    VelocityX,
    VelocityY,
    Speed,
    /// The direction, degrees clockwise from +X, as a [`Heading`](crate::animate::Heading)
    /// reads it (a live cursor's tree's alone: m8-stage5-freeze 1.4).
    Angle,
}

/// A fixed step of a binding.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Stage {
    /// Linear, `in0 != in1`.
    Map {
        /// From.
        in0: f32,
        /// From.
        in1: f32,
        /// To.
        out0: f32,
        /// To.
        out1: f32,
    },
    /// `min <= max`.
    Clamp {
        /// The least.
        min: f32,
        /// The most.
        max: f32,
    },
    /// Past an end by `d`: `range * (1 - 1 / (1 + d / range))`.
    Rubber {
        /// The least.
        min: f32,
        /// The most.
        max: f32,
        /// How far it gives, `> 0`.
        range: f32,
    },
}
