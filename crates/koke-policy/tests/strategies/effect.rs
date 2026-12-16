// SPDX-License-Identifier: GPL-3.0-or-later
//! Strategies for version 4's effects and the caps of its declarations, of any shape (the
//! wire carries what koke-policy's check would refuse).

use koke_policy::contract::ui::{UiInputComponent, UiInteraction};
use koke_policy::contract::{
    DeclarationLimits, DeclareEffect, EffectAtom, EffectBinding, EffectBody, EffectCase,
    EffectChannel, EffectId, EffectInput, EffectKind, EffectLook, EffectMotion, EffectOutput,
    EffectPrecision, EffectSegment, EffectSymbol, EffectValue, FrameSymbol, IrProgram, IrSymbol,
};
use proptest::collection::vec;
use proptest::option;
use proptest::prelude::*;

use super::ui::{animation, number, stage};
use super::{curve, effect, text};

pub fn declaration_limits() -> impl Strategy<Value = DeclarationLimits> {
    any::<[u32; 19]>().prop_map(
        |[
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
        ]| {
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
            }
        },
    )
}

fn effect_symbol() -> impl Strategy<Value = EffectSymbol> {
    use EffectSymbol::*;
    proptest::sample::select(vec![
        RestLeft,
        RestTop,
        RestRight,
        RestBottom,
        OutputLeft,
        OutputTop,
        OutputRight,
        OutputBottom,
        OriginX,
        OriginY,
        OriginVelocityX,
        OriginVelocityY,
        PointerX,
        PointerY,
        TargetLeft,
        TargetTop,
        TargetRight,
        TargetBottom,
        SwitchDx,
        SwitchDy,
        Scale,
        Showing,
        Duration,
        ZoomFrom,
        SlideGap,
        OldLeft,
        OldTop,
        OldRight,
        OldBottom,
    ])
}

fn frame_symbol() -> impl Strategy<Value = FrameSymbol> {
    use FrameSymbol::*;
    proptest::sample::select(vec![Time, DragX, DragY, DragVelocityX, DragVelocityY])
}

fn symbol() -> impl Strategy<Value = IrSymbol> {
    prop_oneof![
        effect_symbol().prop_map(IrSymbol::Start),
        frame_symbol().prop_map(IrSymbol::Frame),
        any::<u32>().prop_map(IrSymbol::Driven),
        text().prop_map(IrSymbol::Config),
        any::<u32>().prop_map(IrSymbol::StartOutput),
        super::simulation::simulation_symbol().prop_map(IrSymbol::Simulation),
        super::overview::overview_symbol().prop_map(IrSymbol::Overview),
        any::<u32>().prop_map(IrSymbol::OverviewValue),
    ]
}

fn program() -> impl Strategy<Value = IrProgram> {
    (vec(any::<u8>(), 0..16), vec(symbol(), 0..4))
        .prop_map(|(code, inputs)| IrProgram { code, inputs })
}

fn channel() -> impl Strategy<Value = EffectChannel> {
    use EffectLook::*;
    prop_oneof![
        proptest::sample::select(vec![Scale, Alpha, Squeeze, Zap]).prop_map(EffectChannel::Look),
        any::<u32>().prop_map(EffectChannel::User),
    ]
}

fn segment() -> impl Strategy<Value = EffectSegment> {
    (
        any::<u32>(),
        any::<u32>(),
        any::<u32>(),
        option::of(curve()),
    )
        .prop_map(|(delay_ms, duration_ms, to, curve)| EffectSegment {
            delay_ms,
            duration_ms,
            to,
            curve,
        })
}

fn motion() -> impl Strategy<Value = EffectMotion> {
    prop_oneof![
        animation().prop_map(EffectMotion::Animation),
        text().prop_map(EffectMotion::FromConfig),
        animation().prop_map(EffectMotion::FromTrigger),
        vec(segment(), 0..3).prop_map(EffectMotion::Segments),
    ]
}

fn value() -> impl Strategy<Value = EffectValue> {
    use EffectPrecision::*;
    (
        channel(),
        any::<(u32, u32)>(),
        option::of(any::<u32>()),
        motion(),
        proptest::sample::select(vec![Px, Fraction, Degrees, Scale]),
    )
        .prop_map(
            |(channel, (from, to), velocity, motion, precision)| EffectValue {
                channel,
                from,
                to,
                velocity,
                motion,
                precision,
            },
        )
}

fn case() -> impl Strategy<Value = EffectCase> {
    use EffectOutput::*;
    let output = proptest::sample::select(vec![
        DrawnLeft,
        DrawnTop,
        DrawnRight,
        DrawnBottom,
        Alpha,
        Rotation,
        Squeeze,
        Crossfade,
        ShaderParam,
    ]);
    (
        any::<u32>(),
        program(),
        vec(value(), 0..3),
        program(),
        vec(output, 0..3),
    )
        .prop_map(|(mask, start, values, frame, outputs)| EffectCase {
            mask,
            start,
            values,
            frame,
            outputs,
        })
}

fn binding() -> impl Strategy<Value = EffectBinding> {
    let source = prop_oneof![
        Just(UiInteraction::Pointer),
        Just(UiInteraction::Press),
        Just(UiInteraction::WindowDrag),
        Just(UiInteraction::WindowResize),
    ];
    let component = prop_oneof![
        Just(UiInputComponent::X),
        Just(UiInputComponent::Y),
        Just(UiInputComponent::Length),
        Just(UiInputComponent::VelocityX),
        Just(UiInputComponent::VelocityY),
        Just(UiInputComponent::Speed),
    ];
    (channel(), source, component, vec(stage(), 0..3)).prop_map(
        |(channel, source, component, stages)| EffectBinding {
            channel,
            source,
            component,
            stages,
        },
    )
}

fn body() -> impl Strategy<Value = EffectBody> {
    use EffectAtom::*;
    use EffectKind::*;
    (
        vec(
            proptest::sample::select(vec![
                Open,
                Close,
                Minimize,
                Restore,
                State,
                GroupSwitch,
                Move,
            ]),
            0..3,
        ),
        vec(
            proptest::sample::select(vec![HasTarget, Maximized, Fullscreen, Dialog]),
            0..3,
        ),
        vec(case(), 0..3),
        proptest::sample::select(vec![
            EffectInput::Window,
            EffectInput::Snapshot,
            EffectInput::OldAndNew,
        ]),
        number(),
        option::of(any::<u32>().prop_map(EffectId)),
        option::of(super::shader::effect_shader()),
        vec(binding(), 0..2),
    )
        .prop_map(
            |(kinds, atoms, cases, input, reach, fallback, shader, bindings)| EffectBody {
                kinds,
                atoms,
                cases,
                input,
                reach,
                fallback,
                shader,
                bindings,
            },
        )
}

pub fn declare() -> BoxedStrategy<DeclareEffect> {
    (
        any::<u32>().prop_map(EffectId),
        option::of(body()),
        any::<bool>(),
        option::of(effect()),
    )
        .prop_map(|(id, body, default_package, stands_for)| DeclareEffect {
            id,
            body,
            default_package,
            stands_for,
        })
        .boxed()
}
