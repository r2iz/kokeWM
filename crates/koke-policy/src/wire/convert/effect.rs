// SPDX-License-Identifier: GPL-3.0-or-later
//! Version 4's effects and the caps of its declarations, to their prost messages and back.

use super::simulation::simulation_symbol;
use super::ui::{ui_input_component, ui_interaction};
use super::{WireError, each, pb, required};
use crate::contract::ui::UiAnimation;
use crate::contract::{
    Curve, DeclarationLimits, DeclareEffect, EffectAtom, EffectBinding, EffectBody, EffectCase,
    EffectChannel, EffectId, EffectInput, EffectKind, EffectLook, EffectMotion, EffectOutput,
    EffectPrecision, EffectSecond, EffectSegment, EffectShader, EffectSymbol, EffectValue,
    FrameSymbol, IrProgram, IrSymbol,
};
use pb::{effect_channel, effect_value, ir_symbol};

wire_enum!(effect_symbol: EffectSymbol <-> EffectSymbol {
    RestLeft, RestTop, RestRight, RestBottom, OutputLeft, OutputTop, OutputRight, OutputBottom,
    OriginX, OriginY, OriginVelocityX, OriginVelocityY, PointerX, PointerY, TargetLeft,
    TargetTop, TargetRight, TargetBottom, SwitchDx, SwitchDy, Scale, Showing, Duration,
    ZoomFrom, SlideGap, OldLeft, OldTop, OldRight, OldBottom
});
wire_enum!(frame_symbol: FrameSymbol <-> FrameSymbol {
    Time, DragX, DragY, DragVelocityX, DragVelocityY
});
wire_enum!(effect_kind: EffectKind <-> EffectKind {
    Open, Close, Minimize, Restore, State, GroupSwitch, Move
});
wire_enum!(effect_atom: EffectAtom <-> EffectAtom { HasTarget, Maximized, Fullscreen, Dialog });
wire_enum!(effect_output: EffectOutput <-> EffectOutput {
    DrawnLeft, DrawnTop, DrawnRight, DrawnBottom, Alpha, Rotation, Squeeze, Crossfade, ShaderParam
});
wire_enum!(effect_second: EffectSecond <-> EffectSecond { Old, Backdrop });
wire_enum!(effect_look: EffectLook <-> EffectLook { Scale, Alpha, Squeeze, Zap });
wire_enum!(pub(super) effect_precision: EffectPrecision <-> EffectPrecision {
    Px, Fraction, Degrees, Scale
});
wire_enum!(effect_input: EffectInput <-> EffectInput { Window, Snapshot, OldAndNew });

/// Each of `values` read by `read`, refusing all of them if one is refused.
fn values<T>(
    values: Vec<i32>,
    read: fn(i32, &'static str) -> Result<T, WireError>,
    field: &'static str,
) -> Result<Vec<T>, WireError> {
    values.into_iter().map(|v| read(v, field)).collect()
}

fn wire_values<C: Into<P>, P: Into<i32>>(values: Vec<C>) -> Vec<i32> {
    values.into_iter().map(|v| v.into().into()).collect()
}

impl From<DeclarationLimits> for pb::DeclarationLimits {
    fn from(
        DeclarationLimits {
            effect_cost,
            concurrent_user_effects,
            effects,
            program_bytes,
            program_inputs,
            simulation_step_cost,
            simulation_event_cost,
            simulations,
            simulation_slots,
            simulation_rules,
            overview_cost,
            overview_total_cost,
            overview_modes,
            overview_inputs,
            shader_bytes,
            shader_instructions,
            shader_samples,
            shaders,
            shader_store_bytes,
        }: DeclarationLimits,
    ) -> Self {
        Self {
            effect_cost,
            concurrent_user_effects,
            effects,
            program_bytes,
            program_inputs,
            simulation_step_cost,
            simulation_event_cost,
            simulations,
            simulation_slots,
            simulation_rules,
            overview_cost,
            overview_total_cost,
            overview_modes,
            overview_inputs,
            shader_bytes,
            shader_instructions,
            shader_samples,
            shaders,
            shader_store_bytes,
        }
    }
}

impl From<pb::DeclarationLimits> for DeclarationLimits {
    fn from(
        pb::DeclarationLimits {
            effect_cost,
            concurrent_user_effects,
            effects,
            program_bytes,
            program_inputs,
            simulation_step_cost,
            simulation_event_cost,
            simulations,
            simulation_slots,
            simulation_rules,
            overview_cost,
            overview_total_cost,
            overview_modes,
            overview_inputs,
            shader_bytes,
            shader_instructions,
            shader_samples,
            shaders,
            shader_store_bytes,
        }: pb::DeclarationLimits,
    ) -> Self {
        Self {
            effect_cost,
            concurrent_user_effects,
            effects,
            program_bytes,
            program_inputs,
            simulation_step_cost,
            simulation_event_cost,
            simulations,
            simulation_slots,
            simulation_rules,
            overview_cost,
            overview_total_cost,
            overview_modes,
            overview_inputs,
            shader_bytes,
            shader_instructions,
            shader_samples,
            shaders,
            shader_store_bytes,
        }
    }
}

impl From<EffectId> for pb::EffectId {
    fn from(EffectId(value): EffectId) -> Self {
        Self { value }
    }
}

impl From<pb::EffectId> for EffectId {
    fn from(pb::EffectId { value }: pb::EffectId) -> Self {
        Self(value)
    }
}

impl From<IrSymbol> for pb::IrSymbol {
    fn from(symbol: IrSymbol) -> Self {
        let kind = match symbol {
            IrSymbol::Start(s) => ir_symbol::Kind::Start(pb::EffectSymbol::from(s) as i32),
            IrSymbol::Frame(s) => ir_symbol::Kind::Frame(pb::FrameSymbol::from(s) as i32),
            IrSymbol::Driven(at) => ir_symbol::Kind::Driven(at),
            IrSymbol::Config(path) => ir_symbol::Kind::Config(path),
            IrSymbol::StartOutput(at) => ir_symbol::Kind::StartOutput(at),
            IrSymbol::Overview(s) => ir_symbol::Kind::Overview(pb::OverviewSymbol::from(s) as i32),
            IrSymbol::OverviewValue(at) => ir_symbol::Kind::OverviewValue(at),
            IrSymbol::Simulation(s) => {
                ir_symbol::Kind::Simulation(pb::SimulationSymbol::from(s) as i32)
            }
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::IrSymbol> for IrSymbol {
    type Error = WireError;

    fn try_from(pb::IrSymbol { kind }: pb::IrSymbol) -> Result<Self, WireError> {
        Ok(match required(kind, "IrSymbol.kind")? {
            ir_symbol::Kind::Start(s) => Self::Start(effect_symbol(s, "IrSymbol.start")?),
            ir_symbol::Kind::Frame(s) => Self::Frame(frame_symbol(s, "IrSymbol.frame")?),
            ir_symbol::Kind::Driven(at) => Self::Driven(at),
            ir_symbol::Kind::Config(path) => Self::Config(path),
            ir_symbol::Kind::StartOutput(at) => Self::StartOutput(at),
            ir_symbol::Kind::Overview(s) => {
                Self::Overview(super::overview::overview_symbol(s, "IrSymbol.overview")?)
            }
            ir_symbol::Kind::OverviewValue(at) => Self::OverviewValue(at),
            ir_symbol::Kind::Simulation(s) => {
                Self::Simulation(simulation_symbol(s, "IrSymbol.simulation")?)
            }
        })
    }
}

impl From<IrProgram> for pb::IrProgram {
    fn from(IrProgram { code, inputs }: IrProgram) -> Self {
        Self {
            code,
            inputs: inputs.into_iter().map(Into::into).collect(),
        }
    }
}

impl TryFrom<pb::IrProgram> for IrProgram {
    type Error = WireError;

    fn try_from(pb::IrProgram { code, inputs }: pb::IrProgram) -> Result<Self, WireError> {
        Ok(Self {
            code,
            inputs: each(inputs)?,
        })
    }
}

impl From<EffectChannel> for pb::EffectChannel {
    fn from(channel: EffectChannel) -> Self {
        let kind = match channel {
            EffectChannel::Look(look) => {
                effect_channel::Kind::Look(pb::EffectLook::from(look) as i32)
            }
            EffectChannel::User(key) => effect_channel::Kind::User(key),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<pb::EffectChannel> for EffectChannel {
    type Error = WireError;

    fn try_from(pb::EffectChannel { kind }: pb::EffectChannel) -> Result<Self, WireError> {
        Ok(match required(kind, "EffectChannel.kind")? {
            effect_channel::Kind::Look(look) => {
                Self::Look(effect_look(look, "EffectChannel.look")?)
            }
            effect_channel::Kind::User(key) => Self::User(key),
        })
    }
}

impl From<EffectSegment> for pb::EffectSegment {
    fn from(
        EffectSegment {
            delay_ms,
            duration_ms,
            to,
            curve,
        }: EffectSegment,
    ) -> Self {
        Self {
            delay_ms,
            duration_ms,
            to,
            curve: curve.map(Into::into),
        }
    }
}

impl TryFrom<pb::EffectSegment> for EffectSegment {
    type Error = WireError;

    fn try_from(
        pb::EffectSegment {
            delay_ms,
            duration_ms,
            to,
            curve,
        }: pb::EffectSegment,
    ) -> Result<Self, WireError> {
        Ok(Self {
            delay_ms,
            duration_ms,
            to,
            curve: curve.map(Curve::try_from).transpose()?,
        })
    }
}

impl From<EffectMotion> for effect_value::Motion {
    fn from(motion: EffectMotion) -> Self {
        match motion {
            EffectMotion::Animation(a) => Self::Animation(a.into()),
            EffectMotion::FromConfig(path) => Self::AnimationFromConfig(path),
            EffectMotion::FromTrigger(a) => Self::AnimationFromTrigger(a.into()),
            EffectMotion::Segments(segments) => Self::Segments(pb::EffectSegments {
                segments: segments.into_iter().map(Into::into).collect(),
            }),
        }
    }
}

impl TryFrom<effect_value::Motion> for EffectMotion {
    type Error = WireError;

    fn try_from(motion: effect_value::Motion) -> Result<Self, WireError> {
        Ok(match motion {
            effect_value::Motion::Animation(a) => Self::Animation(UiAnimation::try_from(a)?),
            effect_value::Motion::AnimationFromConfig(path) => Self::FromConfig(path),
            effect_value::Motion::AnimationFromTrigger(a) => {
                Self::FromTrigger(UiAnimation::try_from(a)?)
            }
            effect_value::Motion::Segments(pb::EffectSegments { segments }) => {
                Self::Segments(each(segments)?)
            }
        })
    }
}

impl From<EffectValue> for pb::EffectValue {
    fn from(
        EffectValue {
            channel,
            from,
            to,
            velocity,
            motion,
            precision,
        }: EffectValue,
    ) -> Self {
        Self {
            channel: Some(channel.into()),
            from,
            to,
            velocity,
            motion: Some(motion.into()),
            precision: pb::EffectPrecision::from(precision) as i32,
        }
    }
}

impl TryFrom<pb::EffectValue> for EffectValue {
    type Error = WireError;

    fn try_from(
        pb::EffectValue {
            channel,
            from,
            to,
            velocity,
            motion,
            precision,
        }: pb::EffectValue,
    ) -> Result<Self, WireError> {
        Ok(Self {
            channel: required(channel, "EffectValue.channel")?.try_into()?,
            from,
            to,
            velocity,
            motion: required(motion, "EffectValue.motion")?.try_into()?,
            precision: effect_precision(precision, "EffectValue.precision")?,
        })
    }
}

impl From<EffectBinding> for pb::EffectBinding {
    fn from(
        EffectBinding {
            channel,
            source,
            component,
            stages,
        }: EffectBinding,
    ) -> Self {
        Self {
            channel: Some(channel.into()),
            source: pb::UiInteraction::from(source) as i32,
            component: pb::UiInputComponent::from(component) as i32,
            stages: stages.into_iter().map(Into::into).collect(),
        }
    }
}

impl TryFrom<pb::EffectBinding> for EffectBinding {
    type Error = WireError;

    fn try_from(
        pb::EffectBinding {
            channel,
            source,
            component,
            stages,
        }: pb::EffectBinding,
    ) -> Result<Self, WireError> {
        Ok(Self {
            channel: required(channel, "EffectBinding.channel")?.try_into()?,
            source: ui_interaction(source, "EffectBinding.source")?,
            component: ui_input_component(component, "EffectBinding.component")?,
            stages: each(stages)?,
        })
    }
}

impl From<EffectCase> for pb::EffectCase {
    fn from(
        EffectCase {
            mask,
            start,
            values,
            frame,
            outputs,
        }: EffectCase,
    ) -> Self {
        Self {
            mask,
            start: Some(start.into()),
            values: values.into_iter().map(Into::into).collect(),
            frame: Some(frame.into()),
            outputs: wire_values::<_, pb::EffectOutput>(outputs),
        }
    }
}

impl TryFrom<pb::EffectCase> for EffectCase {
    type Error = WireError;

    fn try_from(
        pb::EffectCase {
            mask,
            start,
            values: driven,
            frame,
            outputs,
        }: pb::EffectCase,
    ) -> Result<Self, WireError> {
        Ok(Self {
            mask,
            start: required(start, "EffectCase.start")?.try_into()?,
            values: each(driven)?,
            frame: required(frame, "EffectCase.frame")?.try_into()?,
            outputs: values(outputs, effect_output, "EffectCase.outputs")?,
        })
    }
}

impl From<EffectBody> for pb::EffectBody {
    fn from(
        EffectBody {
            kinds,
            atoms,
            cases,
            input,
            reach,
            fallback,
            shader,
            bindings,
        }: EffectBody,
    ) -> Self {
        Self {
            kinds: wire_values::<_, pb::EffectKind>(kinds),
            atoms: wire_values::<_, pb::EffectAtom>(atoms),
            cases: cases.into_iter().map(Into::into).collect(),
            input: pb::EffectInput::from(input) as i32,
            reach,
            fallback: fallback.map(Into::into),
            shader: shader.map(Into::into),
            bindings: bindings.into_iter().map(Into::into).collect(),
        }
    }
}

impl TryFrom<pb::EffectBody> for EffectBody {
    type Error = WireError;

    fn try_from(
        pb::EffectBody {
            kinds,
            atoms,
            cases,
            input,
            reach,
            fallback,
            shader,
            bindings,
        }: pb::EffectBody,
    ) -> Result<Self, WireError> {
        Ok(Self {
            kinds: values(kinds, effect_kind, "EffectBody.kinds")?,
            atoms: values(atoms, effect_atom, "EffectBody.atoms")?,
            cases: each(cases)?,
            input: effect_input(input, "EffectBody.input")?,
            reach,
            fallback: fallback.map(Into::into),
            shader: shader.map(EffectShader::try_from).transpose()?,
            bindings: each(bindings)?,
        })
    }
}

impl From<EffectShader> for pb::EffectShader {
    fn from(
        EffectShader {
            key,
            params,
            second,
        }: EffectShader,
    ) -> Self {
        Self {
            key,
            params,
            second: second.map(|s| pb::EffectSecond::from(s) as i32),
        }
    }
}

impl TryFrom<pb::EffectShader> for EffectShader {
    type Error = WireError;

    fn try_from(
        pb::EffectShader {
            key,
            params,
            second,
        }: pb::EffectShader,
    ) -> Result<Self, WireError> {
        Ok(Self {
            key,
            params,
            second: second
                .map(|s| effect_second(s, "EffectShader.second"))
                .transpose()?,
        })
    }
}

impl From<DeclareEffect> for pb::DeclareEffect {
    fn from(
        DeclareEffect {
            id,
            body,
            default_package,
            stands_for,
        }: DeclareEffect,
    ) -> Self {
        Self {
            id: Some(id.into()),
            body: body.map(Into::into),
            default_package,
            stands_for: stands_for.map(|e| pb::Effect::from(e) as i32),
        }
    }
}

impl TryFrom<pb::DeclareEffect> for DeclareEffect {
    type Error = WireError;

    fn try_from(
        pb::DeclareEffect {
            id,
            body,
            default_package,
            stands_for,
        }: pb::DeclareEffect,
    ) -> Result<Self, WireError> {
        Ok(Self {
            id: required(id, "DeclareEffect.id")?.into(),
            body: body.map(EffectBody::try_from).transpose()?,
            default_package,
            stands_for: stands_for
                .map(|e| super::animation::effect(e, "DeclareEffect.stands_for"))
                .transpose()?,
        })
    }
}
