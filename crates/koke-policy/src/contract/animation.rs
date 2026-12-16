// SPDX-License-Identifier: GPL-3.0-or-later
//! How kokeWM animates a change on its own, every frame (ADR-022 decisions 8, 9; version 2):
//! the policy declares an [`AnimationSpec`] with a command or a rule, never per frame.

use super::{EffectId, Rect};

/// A built-in effect. User shaders are not in the contract.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Effect {
    /// Not specified: kokeWM goes on to its rules and its configuration (the wire's 0, the
    /// one enum value of the contract that is accepted).
    Unspecified,
    /// No animation: at once.
    None,
    /// The window fades.
    Fade,
    /// Wayfire's zoom (open).
    Zoom,
    /// Wayfire's zap (close).
    Zap,
    /// Wayfire's squeezimize (minimize).
    Squeezimize,
    /// A group switch that slides (vswitch).
    Slide,
    /// The old and the new contents cross-fade (grid).
    Crossfade,
}

/// A damped spring from 0 to 1.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Spring {
    /// Above 0.
    pub stiffness: f64,
    /// Above 0.
    pub damping: f64,
    /// Above 0.
    pub mass: f64,
}

/// From (0, 0) to (1, 1) through (x1, y1) and (x2, y2), as CSS's cubic-bezier.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CubicBezier {
    /// 0 to 1.
    pub x1: f64,
    /// Any finite value.
    pub y1: f64,
    /// 0 to 1.
    pub x2: f64,
    /// Any finite value.
    pub y2: f64,
}

/// How the progress of an animation goes with its time.
#[derive(Clone, Debug, PartialEq)]
pub enum Curve {
    /// A spring.
    Spring(Spring),
    /// A cubic Bézier curve.
    Bezier(CubicBezier),
    /// The progress at evenly spaced times from start to end: 2 to 64 values.
    Lut(Vec<f32>),
}

/// Wayfire's zoom: the window grows (or shrinks) from `from_scale` of its size.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ZoomParams {
    /// Above 0, at most 1.
    pub from_scale: f64,
}

/// A group switch that slides.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SlideParams {
    /// Logical pixels between the old group and the new as they slide; 0: none.
    pub gap_px: u32,
}

/// Wayfire's squeezimize.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SqueezimizeParams {
    /// Where the window squeezes into; `None`: the bottom middle of the window's output.
    pub target: Option<Rect>,
}

/// An effect's own parameters.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum EffectParams {
    /// For [`Effect::Zoom`].
    Zoom(ZoomParams),
    /// For [`Effect::Slide`].
    Slide(SlideParams),
    /// For [`Effect::Squeezimize`].
    Squeezimize(SqueezimizeParams),
}

/// How kokeWM animates a change.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationSpec {
    /// The effect; [`Effect::Unspecified`] goes on to kokeWM's rules and configuration.
    pub effect: Effect,
    /// How long it takes, clamped to kokeWM's cap; 0: at once. For a spring, the longest it
    /// may take.
    pub duration_ms: u32,
    /// `None`: linear.
    pub curve: Option<Curve>,
    /// The effect's own parameters (those of another effect refuse the spec); `None`:
    /// kokeWM's configuration.
    pub params: Option<EffectParams>,
    /// An effect the policy declared instead of `effect` (which a session of a lower version,
    /// and a forgotten or refused id, take); `None`: `effect` alone. Unread in a UI's timed
    /// animation. Version 4.
    pub user_effect: Option<EffectId>,
}

impl AnimationSpec {
    /// The version of the contract that has this spec: 4 when it names a declared effect,
    /// else 2.
    pub fn version(&self) -> u32 {
        if self.user_effect.is_some() { 4 } else { 2 }
    }
}

/// A window's role, for [`WindowMatch`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum WindowRole {
    /// A window without a parent.
    Normal,
    /// A window with a parent ([`WindowInfo::parent`](super::WindowInfo::parent)).
    Dialog,
}

/// Which windows a rule is for: those that match every part given.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WindowMatch {
    /// Empty: any app id.
    pub app_id: String,
    /// Empty: any role.
    pub roles: Vec<WindowRole>,
}

/// What kokeWM animates on its own, without asking the policy.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AnimationTrigger {
    /// The window's surface went: kokeWM animates its last picture.
    Close,
    /// The client asked to minimize the window.
    Minimize,
    /// The client asked to maximize or fullscreen the window, or to leave either (a taskbar's
    /// request for it too, and the maximize button of kokeWM's decoration).
    State,
    /// The window's first commit after it maps. Version 4.
    Open,
    /// Its output switches its group. Version 4.
    GroupSwitch,
    /// It comes back from minimized. Version 4.
    Restore,
}

impl AnimationTrigger {
    /// The version of the contract that has this trigger.
    pub fn version(self) -> u32 {
        match self {
            Self::Close | Self::Minimize | Self::State => 2,
            Self::Open | Self::GroupSwitch | Self::Restore => 4,
        }
    }
}

/// A rule of how kokeWM animates what it does on its own.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationRule {
    /// When it applies.
    pub trigger: AnimationTrigger,
    /// To which windows; `None`: every window.
    pub window_match: Option<WindowMatch>,
    /// How.
    pub spec: AnimationSpec,
}

impl AnimationRule {
    /// The version of the contract that has this rule: the later of its trigger's and its
    /// spec's.
    pub fn version(&self) -> u32 {
        self.trigger.version().max(self.spec.version())
    }
}
