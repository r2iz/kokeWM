// SPDX-License-Identifier: GPL-3.0-or-later
//! Strategies for version 4's simulations and their rules, of any shape (the wire carries what
//! koke-policy's check would refuse).

use koke_policy::contract::{
    DeclareSimulation, EffectId, IrProgram, IrSymbol, SimulationBody, SimulationChoice,
    SimulationId, SimulationMesh, SimulationRule, SimulationSymbol, WindowMatch, WindowRole,
};
use proptest::collection::vec;
use proptest::option;
use proptest::prelude::*;

use super::text;

pub fn simulation_symbol() -> impl Strategy<Value = SimulationSymbol> {
    use SimulationSymbol::*;
    proptest::sample::select(vec![
        RestLeft,
        RestTop,
        RestRight,
        RestBottom,
        AnchorX,
        AnchorY,
        PointerX,
        PointerY,
        PointerVelocityX,
        PointerVelocityY,
        Dt,
        Scale,
    ])
}

fn program() -> impl Strategy<Value = IrProgram> {
    let symbol = prop_oneof![
        simulation_symbol().prop_map(IrSymbol::Simulation),
        text().prop_map(IrSymbol::Config),
    ];
    (vec(any::<u8>(), 0..16), vec(symbol, 0..4))
        .prop_map(|(code, inputs)| IrProgram { code, inputs })
}

fn mesh() -> impl Strategy<Value = SimulationMesh> {
    (
        vec(any::<u32>(), 0..40),
        vec(any::<u32>(), 0..40),
        prop_oneof![Just(0.0), Just(1.0 / 0.015), -1e3..1e3f64],
    )
        .prop_map(|(position, velocity, velocity_unit)| SimulationMesh {
            position,
            velocity,
            velocity_unit,
        })
}

fn body() -> impl Strategy<Value = SimulationBody> {
    (
        (any::<u32>(), any::<u32>(), option::of(mesh())),
        vec(option::of(program()), 8),
        (
            prop_oneof![Just(0.0f32), -1e3f32..1e3],
            option::of(any::<u32>()),
        ),
    )
        .prop_map(
            |((f64_slots, i32_slots, mesh), mut entries, (reach, settle_ms))| {
                let mut next = || entries.remove(0);
                SimulationBody {
                    f64_slots,
                    i32_slots,
                    mesh,
                    init: next(),
                    step: next(),
                    grab: next(),
                    drag: next(),
                    release: next(),
                    resize: next(),
                    scale: next(),
                    jump: next(),
                    reach,
                    settle_ms,
                }
            },
        )
}

pub fn declare() -> BoxedStrategy<DeclareSimulation> {
    (any::<u32>(), option::of(body()), any::<bool>())
        .prop_map(|(id, body, default_package)| DeclareSimulation {
            id: SimulationId(id),
            body,
            default_package,
        })
        .boxed()
}

pub fn rule() -> impl Strategy<Value = SimulationRule> {
    let role = prop_oneof![Just(WindowRole::Normal), Just(WindowRole::Dialog)];
    let window_match =
        (text(), vec(role, 0..3)).prop_map(|(app_id, roles)| WindowMatch { app_id, roles });
    let choice = prop_oneof![
        any::<u32>().prop_map(|id| SimulationChoice::Simulation(SimulationId(id))),
        any::<u32>().prop_map(|id| SimulationChoice::Effect(EffectId(id))),
        Just(SimulationChoice::None),
    ];
    let enabled = option::of("\\PC{1,8}");
    (option::of(window_match), choice, enabled).prop_map(
        |(window_match, choice, enabled_by_config)| SimulationRule {
            window_match,
            choice,
            enabled_by_config,
        },
    )
}

pub fn rules() -> BoxedStrategy<Vec<SimulationRule>> {
    vec(rule(), 0..4).boxed()
}
