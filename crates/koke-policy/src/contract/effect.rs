// SPDX-License-Identifier: GPL-3.0-or-later
//! Effects the policy declares and kokeWM evaluates every frame on its own (version 4;
//! ADR-032 decision 4, m7-plan 4.2–4.4, m7-stage4-freeze 1.2): the policy (C#) declares each
//! effect once as programs of kokeWM's intermediate form (KIR1, bytes here) and the driven
//! values between them; there is no per-frame round trip.
//!
//! An effect has a case per combination of its atoms; a case's start program runs once when
//! the effect starts (start symbols and config values in, the driven values' from, to and
//! velocity out), kokeWM animates each driven value (spring, timed or segments), and the frame
//! program gives the window's look every frame (driven values, frame symbols, start outputs
//! and config values in, [`EffectOutput`]s out).

use super::Curve;
use super::Effect;
use super::overview::OverviewSymbol;
use super::simulation::SimulationSymbol;
use super::ui::{UiAnimation, UiInputComponent, UiInteraction, UiStage};

/// Identifies an effect the policy declared; the policy numbers them.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EffectId(pub u32);

/// A program of kokeWM's intermediate form (KIR1; m7-plan 4.3).
#[derive(Clone, Debug, PartialEq)]
pub struct IrProgram {
    /// KIR1's bytes (checked and evaluated by koke-ir, not here).
    pub code: Vec<u8>,
    /// What the program's inputs are, in order.
    pub inputs: Vec<IrSymbol>,
}

/// One input of a program.
#[derive(Clone, Debug, PartialEq)]
pub enum IrSymbol {
    /// A value kokeWM resolves once, when the effect starts.
    Start(EffectSymbol),
    /// A value kokeWM gives every frame.
    Frame(FrameSymbol),
    /// A driven value of the effect, by its place in [`EffectCase::values`].
    Driven(u32),
    /// A config.toml value by its path, a number or a bool ([`crate::config_symbols`]).
    Config(String),
    /// A start output of the same case, by its place.
    StartOutput(u32),
    /// A value kokeWM gives a simulation's entry (simulation programs only).
    Simulation(SimulationSymbol),
    /// An overview mode's frame input (overview programs only).
    Overview(OverviewSymbol),
    /// An overview mode's driven value (its frame program only): its mode values by place,
    /// then the item's values (the mode values' count + place).
    OverviewValue(u32),
}

/// The symbols an effect reads when it starts (m7-plan 4.4).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EffectSymbol {
    /// The window's rest rectangle's left edge, global logical px.
    RestLeft,
    /// Its top edge.
    RestTop,
    /// Its right edge.
    RestRight,
    /// Its bottom edge.
    RestBottom,
    /// The output's logical rectangle's left edge.
    OutputLeft,
    /// Its top edge.
    OutputTop,
    /// Its right edge.
    OutputRight,
    /// Its bottom edge.
    OutputBottom,
    /// The launch origin, px.
    OriginX,
    /// The launch origin, px.
    OriginY,
    /// The pointer's velocity at the press, px/s.
    OriginVelocityX,
    /// The pointer's velocity at the press, px/s.
    OriginVelocityY,
    /// The pointer, px.
    PointerX,
    /// The pointer, px.
    PointerY,
    /// Where a minimize goes: its left edge.
    TargetLeft,
    /// Its top edge.
    TargetTop,
    /// Its right edge.
    TargetRight,
    /// Its bottom edge.
    TargetBottom,
    /// A group switch's step across, logical px.
    SwitchDx,
    /// A group switch's step down, logical px.
    SwitchDy,
    /// The output's scale.
    Scale,
    /// 1 toward shown, 0 toward hidden.
    Showing,
    /// The trigger's resolved duration, seconds.
    Duration,
    /// Zoom's from_scale.
    ZoomFrom,
    /// Slide's gap between outputs, logical px.
    SlideGap,
    /// The rest rectangle before a state change: its left edge.
    OldLeft,
    /// Its top edge.
    OldTop,
    /// Its right edge.
    OldRight,
    /// Its bottom edge.
    OldBottom,
}

/// The symbols an effect reads every frame.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum FrameSymbol {
    /// Seconds since the effect started.
    Time,
    /// The bound channel's mapped reading across.
    DragX,
    /// The bound channel's mapped reading down.
    DragY,
    /// Its rate across, per second.
    DragVelocityX,
    /// Its rate down, per second.
    DragVelocityY,
}

/// What triggers an effect.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EffectKind {
    /// A window opens.
    Open,
    /// A window closes.
    Close,
    /// A window is minimized.
    Minimize,
    /// A window comes back from minimized.
    Restore,
    /// Maximize, fullscreen, tiled and back.
    State,
    /// An output switches its group.
    GroupSwitch,
    /// While the window is moved or resized (a continuing effect).
    Move,
}

/// A discrete fact an effect branches on.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EffectAtom {
    /// A minimize target hint is there.
    HasTarget,
    /// The window is maximized.
    Maximized,
    /// The window is fullscreen.
    Fullscreen,
    /// The window has a parent.
    Dialog,
}

/// A field of the window's look the frame program gives.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EffectOutput {
    /// The drawn rectangle's left edge, global logical px.
    DrawnLeft,
    /// Its top edge.
    DrawnTop,
    /// Its right edge.
    DrawnRight,
    /// Its bottom edge.
    DrawnBottom,
    /// The opacity.
    Alpha,
    /// Radians, added to the window's own rotation.
    Rotation,
    /// The squeeze toward the target: 0 none, 1 all the way.
    Squeeze,
    /// The crossfade from the old content: 0 old, 1 new.
    Crossfade,
    /// A shader's animated value, by place after [`EffectShader::params`] (may be given more
    /// than once, in order). Version 4 (wave G).
    ShaderParam,
}

/// How a driven value moves.
#[derive(Clone, Debug, PartialEq)]
pub enum EffectMotion {
    /// Version 3's spring, timed curve or none (a timed spec's effect, params and user
    /// effect are unread).
    Animation(UiAnimation),
    /// A config.toml animation by its path ([`crate::config_symbols`]).
    FromConfig(String),
    /// The trigger's resolved duration and curve; this when neither the rule nor config.toml
    /// gives one.
    FromTrigger(UiAnimation),
    /// Segments in order.
    Segments(Vec<EffectSegment>),
}

/// One driven value.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectValue {
    /// What it is: an interruption carries a value only on the same channel and precision.
    pub channel: EffectChannel,
    /// The start output it starts from, by place.
    pub from: u32,
    /// The start output it ends at, by place.
    pub to: u32,
    /// The start output of its starting velocity per second, by place; `None`: 0.
    pub velocity: Option<u32>,
    /// How it moves.
    pub motion: EffectMotion,
    /// How it lands, and the channel's unit.
    pub precision: EffectPrecision,
}

/// A driven value's channel.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EffectChannel {
    /// One of the window's look channels.
    Look(EffectLook),
    /// The user's key, 1 or more.
    User(u32),
}

/// The window's look channels of the built-in effects.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EffectLook {
    /// The scale.
    Scale,
    /// The opacity.
    Alpha,
    /// The squeeze.
    Squeeze,
    /// The zap.
    Zap,
}

/// One segment of a driven value's motion.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectSegment {
    /// How long it waits after the one before ends, ms.
    pub delay_ms: u32,
    /// How long it moves, ms; 0: a jump.
    pub duration_ms: u32,
    /// The start output it moves to, by place.
    pub to: u32,
    /// `None`: linear.
    pub curve: Option<Curve>,
}

/// A continuing effect's binding: the channel the interaction drives while it is held.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectBinding {
    /// The driven value's channel.
    pub channel: EffectChannel,
    /// [`UiInteraction::WindowDrag`] or [`UiInteraction::WindowResize`].
    pub source: UiInteraction,
    /// Which of the interaction's values.
    pub component: UiInputComponent,
    /// How it maps, in order.
    pub stages: Vec<UiStage>,
}

/// How a driven value lands, and its unit.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EffectPrecision {
    /// Logical px.
    Px,
    /// A fraction.
    Fraction,
    /// Degrees.
    Degrees,
    /// A scale.
    Scale,
}

/// One combination of the effect's atoms.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectCase {
    /// Bit i: the effect's atom i holds.
    pub mask: u32,
    /// Runs once when the effect starts.
    pub start: IrProgram,
    /// The driven values.
    pub values: Vec<EffectValue>,
    /// Runs every frame.
    pub frame: IrProgram,
    /// What each frame output is, in order.
    pub outputs: Vec<EffectOutput>,
}

/// What an effect draws from.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EffectInput {
    /// The live window.
    Window,
    /// The last picture (close).
    Snapshot,
    /// The old content and the new (state changes).
    OldAndNew,
}

/// An effect's declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectBody {
    /// What triggers it.
    pub kinds: Vec<EffectKind>,
    /// What it branches on.
    pub atoms: Vec<EffectAtom>,
    /// A case per combination of the atoms.
    pub cases: Vec<EffectCase>,
    /// What it draws from.
    pub input: EffectInput,
    /// How far, logical px, the drawn rectangle may go past the hull of the rectangles
    /// kokeWM holds for the effect.
    pub reach: f32,
    /// What runs when kokeWM cannot run this one; `None`: at once.
    pub fallback: Option<EffectId>,
    /// The shader it draws with; `None`: a built-in path.
    pub shader: Option<EffectShader>,
    /// A continuing effect's bindings.
    pub bindings: Vec<EffectBinding>,
}

/// A shader an effect draws with (m7-stage4-freeze 1.2, 1.5).
#[derive(Clone, Debug, PartialEq)]
pub struct EffectShader {
    /// A [`DeclareShader`](super::DeclareShader)'s key, of a window kind.
    pub key: Vec<u8>,
    /// The user values that do not move, first in the push block's `p[]` (`p0` on a mesh);
    /// the case's [`EffectOutput::ShaderParam`] outputs follow them.
    pub params: Vec<f32>,
    /// What binding 1 reads; `None`: nothing.
    pub second: Option<EffectSecond>,
}

/// What an effect's shader reads at binding 1.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EffectSecond {
    /// The old content (an effect of input [`EffectInput::OldAndNew`]).
    Old,
    /// The copy of what is behind the window.
    Backdrop,
}

/// One effect, whole: another of the same id replaces it.
#[derive(Clone, Debug, PartialEq)]
pub struct DeclareEffect {
    /// Its id.
    pub id: EffectId,
    /// `None`: the id is forgotten (the fields below are not read).
    pub body: Option<EffectBody>,
    /// The default package's.
    pub default_package: bool,
    /// The default package's effect for a version 2 built-in.
    pub stands_for: Option<Effect>,
}
