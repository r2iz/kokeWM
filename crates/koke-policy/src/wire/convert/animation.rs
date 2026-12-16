// SPDX-License-Identifier: GPL-3.0-or-later
//! Animation specs and rules (version 2). `Effect`'s 0 is the one UNSPECIFIED accepted.

use super::super::WireError;
use super::super::pb;
use super::super::pb::{animation_spec, curve};
use super::required;
use crate::contract::{
    AnimationRule, AnimationSpec, AnimationTrigger, CubicBezier, Curve, Effect, EffectParams,
    SlideParams, Spring, SqueezimizeParams, WindowMatch, WindowRole, ZoomParams,
};

impl From<Effect> for pb::Effect {
    fn from(effect: Effect) -> Self {
        match effect {
            Effect::Unspecified => Self::Unspecified,
            Effect::None => Self::None,
            Effect::Fade => Self::Fade,
            Effect::Zoom => Self::Zoom,
            Effect::Zap => Self::Zap,
            Effect::Squeezimize => Self::Squeezimize,
            Effect::Slide => Self::Slide,
            Effect::Crossfade => Self::Crossfade,
        }
    }
}

pub(super) fn effect(value: i32, field: &'static str) -> Result<Effect, WireError> {
    match pb::Effect::try_from(value) {
        Ok(pb::Effect::Unspecified) => Ok(Effect::Unspecified),
        Ok(pb::Effect::None) => Ok(Effect::None),
        Ok(pb::Effect::Fade) => Ok(Effect::Fade),
        Ok(pb::Effect::Zoom) => Ok(Effect::Zoom),
        Ok(pb::Effect::Zap) => Ok(Effect::Zap),
        Ok(pb::Effect::Squeezimize) => Ok(Effect::Squeezimize),
        Ok(pb::Effect::Slide) => Ok(Effect::Slide),
        Ok(pb::Effect::Crossfade) => Ok(Effect::Crossfade),
        Err(_) => Err(WireError::BadEnum { field, value }),
    }
}

impl From<WindowRole> for pb::WindowRole {
    fn from(role: WindowRole) -> Self {
        match role {
            WindowRole::Normal => Self::Normal,
            WindowRole::Dialog => Self::Dialog,
        }
    }
}

fn window_role(value: i32, field: &'static str) -> Result<WindowRole, WireError> {
    match pb::WindowRole::try_from(value) {
        Ok(pb::WindowRole::Normal) => Ok(WindowRole::Normal),
        Ok(pb::WindowRole::Dialog) => Ok(WindowRole::Dialog),
        Ok(pb::WindowRole::Unspecified) | Err(_) => Err(WireError::BadEnum { field, value }),
    }
}

impl From<AnimationTrigger> for pb::AnimationTrigger {
    fn from(trigger: AnimationTrigger) -> Self {
        match trigger {
            AnimationTrigger::Close => Self::Close,
            AnimationTrigger::Minimize => Self::Minimize,
            AnimationTrigger::State => Self::State,
            AnimationTrigger::Open => Self::Open,
            AnimationTrigger::GroupSwitch => Self::GroupSwitch,
            AnimationTrigger::Restore => Self::Restore,
        }
    }
}

fn animation_trigger(value: i32, field: &'static str) -> Result<AnimationTrigger, WireError> {
    match pb::AnimationTrigger::try_from(value) {
        Ok(pb::AnimationTrigger::Close) => Ok(AnimationTrigger::Close),
        Ok(pb::AnimationTrigger::Minimize) => Ok(AnimationTrigger::Minimize),
        Ok(pb::AnimationTrigger::State) => Ok(AnimationTrigger::State),
        Ok(pb::AnimationTrigger::Open) => Ok(AnimationTrigger::Open),
        Ok(pb::AnimationTrigger::GroupSwitch) => Ok(AnimationTrigger::GroupSwitch),
        Ok(pb::AnimationTrigger::Restore) => Ok(AnimationTrigger::Restore),
        Ok(pb::AnimationTrigger::Unspecified) | Err(_) => Err(WireError::BadEnum { field, value }),
    }
}

impl From<Spring> for pb::Spring {
    fn from(
        Spring {
            stiffness,
            damping,
            mass,
        }: Spring,
    ) -> Self {
        Self {
            stiffness,
            damping,
            mass,
        }
    }
}

impl From<pb::Spring> for Spring {
    fn from(
        pb::Spring {
            stiffness,
            damping,
            mass,
        }: pb::Spring,
    ) -> Self {
        Self {
            stiffness,
            damping,
            mass,
        }
    }
}

impl From<CubicBezier> for pb::CubicBezier {
    fn from(CubicBezier { x1, y1, x2, y2 }: CubicBezier) -> Self {
        Self { x1, y1, x2, y2 }
    }
}

impl From<pb::CubicBezier> for CubicBezier {
    fn from(pb::CubicBezier { x1, y1, x2, y2 }: pb::CubicBezier) -> Self {
        Self { x1, y1, x2, y2 }
    }
}

impl From<Curve> for pb::Curve {
    fn from(c: Curve) -> Self {
        let kind = match c {
            Curve::Spring(spring) => curve::Kind::Spring(spring.into()),
            Curve::Bezier(bezier) => curve::Kind::Bezier(bezier.into()),
            Curve::Lut(values) => curve::Kind::Lut(pb::Lut { values }),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::Curve> for Curve {
    type Error = WireError;

    fn try_from(pb::Curve { kind }: pb::Curve) -> Result<Self, WireError> {
        Ok(match required(kind, "Curve.kind")? {
            curve::Kind::Spring(spring) => Self::Spring(spring.into()),
            curve::Kind::Bezier(bezier) => Self::Bezier(bezier.into()),
            curve::Kind::Lut(pb::Lut { values }) => Self::Lut(values),
        })
    }
}

impl From<EffectParams> for animation_spec::Params {
    fn from(params: EffectParams) -> Self {
        match params {
            EffectParams::Zoom(ZoomParams { from_scale }) => {
                Self::Zoom(pb::ZoomParams { from_scale })
            }
            EffectParams::Slide(SlideParams { gap_px }) => Self::Slide(pb::SlideParams { gap_px }),
            EffectParams::Squeezimize(SqueezimizeParams { target }) => {
                Self::Squeezimize(pb::SqueezimizeParams {
                    target: target.map(Into::into),
                })
            }
        }
    }
}

impl From<animation_spec::Params> for EffectParams {
    fn from(params: animation_spec::Params) -> Self {
        match params {
            animation_spec::Params::Zoom(pb::ZoomParams { from_scale }) => {
                Self::Zoom(ZoomParams { from_scale })
            }
            animation_spec::Params::Slide(pb::SlideParams { gap_px }) => {
                Self::Slide(SlideParams { gap_px })
            }
            animation_spec::Params::Squeezimize(pb::SqueezimizeParams { target }) => {
                Self::Squeezimize(SqueezimizeParams {
                    target: target.map(Into::into),
                })
            }
        }
    }
}

impl From<AnimationSpec> for pb::AnimationSpec {
    fn from(
        AnimationSpec {
            effect,
            duration_ms,
            curve,
            params,
            user_effect,
        }: AnimationSpec,
    ) -> Self {
        Self {
            effect: pb::Effect::from(effect) as i32,
            duration_ms,
            curve: curve.map(Into::into),
            params: params.map(Into::into),
            user_effect: user_effect.map(Into::into),
        }
    }
}

impl TryFrom<pb::AnimationSpec> for AnimationSpec {
    type Error = WireError;

    fn try_from(
        pb::AnimationSpec {
            effect: value,
            duration_ms,
            curve,
            params,
            user_effect,
        }: pb::AnimationSpec,
    ) -> Result<Self, WireError> {
        Ok(Self {
            effect: effect(value, "AnimationSpec.effect")?,
            duration_ms,
            curve: curve.map(Curve::try_from).transpose()?,
            params: params.map(Into::into),
            user_effect: user_effect.map(Into::into),
        })
    }
}

/// An optional spec, as the wire carries one.
pub(super) fn spec(spec: Option<pb::AnimationSpec>) -> Result<Option<AnimationSpec>, WireError> {
    spec.map(AnimationSpec::try_from).transpose()
}

impl From<WindowMatch> for pb::WindowMatch {
    fn from(WindowMatch { app_id, roles }: WindowMatch) -> Self {
        Self {
            app_id,
            roles: roles
                .into_iter()
                .map(|role| pb::WindowRole::from(role) as i32)
                .collect(),
        }
    }
}

impl TryFrom<pb::WindowMatch> for WindowMatch {
    type Error = WireError;

    fn try_from(pb::WindowMatch { app_id, roles }: pb::WindowMatch) -> Result<Self, WireError> {
        Ok(Self {
            app_id,
            roles: roles
                .into_iter()
                .map(|role| window_role(role, "WindowMatch.roles"))
                .collect::<Result<_, _>>()?,
        })
    }
}

impl From<AnimationRule> for pb::AnimationRule {
    fn from(
        AnimationRule {
            trigger,
            window_match,
            spec,
        }: AnimationRule,
    ) -> Self {
        Self {
            trigger: pb::AnimationTrigger::from(trigger) as i32,
            r#match: window_match.map(Into::into),
            spec: Some(spec.into()),
        }
    }
}

impl TryFrom<pb::AnimationRule> for AnimationRule {
    type Error = WireError;

    fn try_from(
        pb::AnimationRule {
            trigger,
            r#match,
            spec,
        }: pb::AnimationRule,
    ) -> Result<Self, WireError> {
        Ok(Self {
            trigger: animation_trigger(trigger, "AnimationRule.trigger")?,
            window_match: r#match.map(WindowMatch::try_from).transpose()?,
            spec: required(spec, "AnimationRule.spec")?.try_into()?,
        })
    }
}
