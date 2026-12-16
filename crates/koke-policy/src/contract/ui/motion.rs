// SPDX-License-Identifier: GPL-3.0-or-later
//! How a node moves (m6-plan 3.57, 3.61, 4.3a; ADR-031 decisions 14-16): draw-only tracks a
//! state change starts, implicit animations of resolved values, and values the user's
//! interaction drives. None of them moves layout, hits or insets.

use super::UiVec2;
use crate::contract::{AnimationSpec, Curve};

/// A node's draw-only tracks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiMotion {
    /// At most 16.
    pub tracks: Vec<UiTrack>,
}

/// Segments of one property that a trigger plays.
#[derive(Clone, Debug, PartialEq)]
pub struct UiTrack {
    /// What starts it.
    pub trigger: UiTrigger,
    /// 1 to 32, all of one property. Each waits its delay after the one before ends and
    /// moves from the value then to its own.
    pub segments: Vec<UiSegment>,
    /// How many times the segments play in all (1 to 16), each from the value the trigger
    /// found; `None`: once. `Some(0)` (an endless loop) refuses the declaration.
    pub repeat: Option<u32>,
}

/// One move of a track.
#[derive(Clone, Debug, PartialEq)]
pub struct UiSegment {
    /// The wait before it, at most 5000 ms.
    pub delay_ms: u32,
    /// How long it takes, at most 5000 ms; 0: a jump.
    pub duration_ms: u32,
    /// Where it goes.
    pub value: UiMotionValue,
    /// How; `None`: linear.
    pub curve: Option<Curve>,
}

/// A value a segment moves to, of one property.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum UiMotionValue {
    /// Logical px (-256 to 256 each), added to the style's.
    Offset(UiVec2),
    /// 0 to 4 each, multiplied.
    Scale(UiVec2),
    /// Degrees clockwise (-3600 to 3600), added.
    Rotation(f32),
    /// 0 to 1, multiplied into the node's and its children's.
    Opacity(f32),
    /// `0xRRGGBBAA`, multiplied into the node and its children, premultiplied.
    Tint(u32),
}

/// What starts a track.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiTrigger {
    /// The node starts to be drawn for its window.
    Appear,
    /// The pointer comes onto it.
    HoverEnter,
    /// The pointer leaves it.
    HoverLeave,
    /// A button is pressed on it.
    Press,
    /// That button is released.
    Release,
    /// The window gains the policy's focus.
    FocusGain,
    /// The window loses it.
    FocusLoss,
    /// A press and a release on it.
    Click,
}

/// How a node's resolved values move when they change.
#[derive(Clone, Debug, PartialEq)]
pub enum UiAnimation {
    /// At once, over an ancestor's.
    None,
    /// A spring.
    Spring(UiSpring),
    /// Version 2's duration and curve (its effect and parameters are not read).
    Timed(AnimationSpec),
}

/// A spring by its feel.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UiSpring {
    /// Seconds, 0.05 to 5.
    pub response: f32,
    /// 0.1 to 2.
    pub damping_fraction: f32,
}

/// The animation of one property.
#[derive(Clone, Debug, PartialEq)]
pub struct UiPropertyAnimation {
    /// The property.
    pub property: UiProperty,
    /// Its animation.
    pub animation: UiAnimation,
}

/// What an implicit animation moves.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiProperty {
    /// The solid color and the gradient stops' colors.
    Fill,
    /// The border's width and color.
    Border,
    /// The color of text and icons.
    Color,
    /// The opacity.
    Opacity,
    /// The corner radius.
    CornerRadius,
    /// The shadows' colors, radii, offsets and spreads (of the same count only).
    Shadows,
    /// Offset, scale and rotation.
    Transform,
    /// The backdrop's blur radius, saturation and tint.
    Backdrop,
    /// The FLIP box, appearing and leaving.
    Layout,
    /// The text shadows' colors and offsets (of the same count and blends only); their radii
    /// and spreads change at once. Version 5.
    TextShadows,
}

/// A draw-only value the user's interaction drives.
#[derive(Clone, Debug, PartialEq)]
pub struct UiBinding {
    /// What it drives.
    pub target: UiBindTarget,
    /// The interaction.
    pub source: UiInteraction,
    /// Which of its values.
    pub component: UiInputComponent,
    /// At most 4, in order.
    pub stages: Vec<UiStage>,
    /// For the `*Mix` targets: the color at 1 (0 is the resolved color).
    pub mix_to: u32,
    /// How the value drawn chases the value read while the source is on (an ANGLE binding's
    /// alone; m8-stage5-freeze 1.4): each input that changes the value read restarts it at the
    /// input's time from the value drawn then, moved by whole turns to the turn nearest the
    /// value read; a timed one carries no velocity, a spring the velocity drawn. With a chase
    /// or a spin back, the source coming on again while the value goes back (a new press, the
    /// pointer back after a cancel) lets the way back go on until the source reads its first
    /// angle. `None` (or [`UiAnimation::None`]): the value read is drawn. Version 5.
    pub chase: Option<UiAnimation>,
    /// How the value goes back once the source is off (a PRESS ANGLE binding's alone): from the
    /// value drawn with all its turns, along this duration and curve (the rest of the spec is
    /// not read), with no velocity carried, over `duration_ms` plus
    /// [`spin_back_ms_per_degree`](Self::spin_back_ms_per_degree) for each degree, at most
    /// kokeWM's cap. `None`: on its property's spring from the turn nearest the declared value.
    /// Version 5.
    pub spin_back: Option<AnimationSpec>,
    /// The milliseconds a spin back adds for each degree it goes back, 0 to 10; 0 without
    /// [`spin_back`](Self::spin_back). Version 5.
    pub spin_back_ms_per_degree: f32,
}

/// What a binding drives.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiBindTarget {
    /// The offset across.
    OffsetX,
    /// The offset down.
    OffsetY,
    /// Both scales.
    Scale,
    /// The scale across.
    ScaleX,
    /// The scale down.
    ScaleY,
    /// The rotation.
    Rotation,
    /// The opacity.
    Opacity,
    /// The fill's color towards `mix_to`.
    FillMix,
    /// The text's and icons' color towards `mix_to`.
    ColorMix,
    /// The shadows' color towards `mix_to`.
    ShadowMix,
    /// The text shadows' color towards `mix_to`. Version 5.
    TextShadowMix,
}

/// What drives a binding.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiInteraction {
    /// While the pointer is on the node or the decoration.
    Pointer,
    /// While a button is held on the node.
    Press,
    /// While the window is moved.
    WindowDrag,
    /// While the window is resized.
    WindowResize,
}

/// Which value of an interaction drives a binding.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UiInputComponent {
    /// Across: -1 to 1 over the node's box from its middle (pointer), else logical px from
    /// the start.
    X,
    /// Down, as `X`.
    Y,
    /// The distance from the start, logical px.
    Length,
    /// Logical px per second across.
    VelocityX,
    /// Logical px per second down.
    VelocityY,
    /// Logical px per second.
    Speed,
    /// Degrees clockwise from +X: the pointer's heading or the heading from the pressed point
    /// (a live cursor's tree alone, driving its rotation; m8-stage5-freeze 1.4). Version 5.
    Angle,
}

/// One step a binding's value goes through.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum UiStage {
    /// A linear map.
    Map(UiMap),
    /// A clamp.
    Clamp(UiClamp),
    /// A rubber band.
    Rubber(UiRubber),
}

/// `in0..in1` to `out0..out1`, linear (`in0 != in1`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UiMap {
    /// The input at `out0`.
    pub in0: f32,
    /// The input at `out1`.
    pub in1: f32,
    /// The output at `in0`.
    pub out0: f32,
    /// The output at `in1`.
    pub out1: f32,
}

/// Kept in `min..=max` (`min <= max`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UiClamp {
    /// The least.
    pub min: f32,
    /// The most.
    pub max: f32,
}

/// Past an end by `d`: `range * (1 - 1 / (1 + d / range))` (`min <= max`, `range > 0`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UiRubber {
    /// The low end.
    pub min: f32,
    /// The high end.
    pub max: f32,
    /// How far it gives.
    pub range: f32,
}
