// SPDX-License-Identifier: GPL-3.0-or-later
//! The shape of a simulation declaration and of its rules (m7-stage4-freeze 1.3, 1.7).

use super::{
    InvalidRule, InvalidSimulation, MAX_REACH, MAX_SETTLE_MS, MESH_SLOTS, RefusedRules,
    SimulationChange, check_declaration, check_rules,
};
use crate::check::MAX_NAME;
use crate::contract::{
    DeclarationKind, DeclarationRefusal, DeclareSimulation, EffectId, EffectSymbol, FrameSymbol,
    IrProgram, IrSymbol, OverviewSymbol, SimulationBody, SimulationChoice, SimulationId,
    SimulationMesh, SimulationRule, SimulationSymbol, WindowMatch,
};
use crate::limits::{
    MAX_PROGRAM_BYTES, MAX_PROGRAM_INPUTS, MAX_SIMULATION_RULES, MAX_SIMULATION_SLOTS,
};

fn program(inputs: Vec<IrSymbol>) -> IrProgram {
    IrProgram {
        code: b"KIR1".to_vec(),
        inputs,
    }
}

/// A wobbly's shape: 64 f64 slots (positions, then velocities) and an i32 anchor.
fn mesh() -> SimulationMesh {
    SimulationMesh {
        position: (0..32).collect(),
        velocity: (32..64).collect(),
        velocity_unit: 1.0 / 0.015,
    }
}

fn body() -> SimulationBody {
    let reads = || {
        program(vec![
            IrSymbol::Simulation(SimulationSymbol::RestLeft),
            IrSymbol::Simulation(SimulationSymbol::Dt),
            IrSymbol::Config("effects.wobbly.spring_k".into()),
            IrSymbol::Config("effects.wobbly.enabled".into()),
        ])
    };
    SimulationBody {
        f64_slots: 64,
        i32_slots: 1,
        mesh: Some(mesh()),
        init: Some(reads()),
        step: Some(reads()),
        grab: Some(reads()),
        drag: None,
        release: Some(reads()),
        resize: None,
        scale: None,
        jump: Some(reads()),
        reach: 2048.0,
        settle_ms: None,
    }
}

fn wobbly() -> DeclareSimulation {
    DeclareSimulation {
        id: SimulationId(1),
        body: Some(body()),
        default_package: true,
    }
}

fn with(edit: impl FnOnce(&mut SimulationBody)) -> DeclareSimulation {
    let mut declare = wobbly();
    edit(declare.body.as_mut().expect("a body"));
    declare
}

fn refused(edit: impl FnOnce(&mut SimulationBody)) -> InvalidSimulation {
    check_declaration(with(edit)).expect_err("refused")
}

#[test]
fn the_default_package_s_shape_is_taken_as_it_is() {
    assert_eq!(check_declaration(wobbly()), Ok(wobbly()));
    let forget = DeclareSimulation {
        id: SimulationId(3),
        body: None,
        default_package: false,
    };
    assert_eq!(check_declaration(forget.clone()), Ok(forget));
}

#[test]
fn a_state_of_more_than_1024_slots_is_refused() {
    let at_cap = with(|b| b.i32_slots = MAX_SIMULATION_SLOTS as u32 - 64);
    assert!(check_declaration(at_cap).is_ok());
    assert_eq!(
        refused(|b| b.i32_slots = MAX_SIMULATION_SLOTS as u32 - 63),
        InvalidSimulation::Slots(MAX_SIMULATION_SLOTS as u64 + 1)
    );
    assert_eq!(
        refused(|b| b.i32_slots = u32::MAX),
        InvalidSimulation::Slots(u64::from(u32::MAX) + 64)
    );
}

#[test]
fn the_mesh_is_32_distinct_f64_slots_of_each() {
    assert_eq!(refused(|b| b.mesh = None), InvalidSimulation::NoMesh);
    assert_eq!(
        refused(|b| b
            .mesh
            .as_mut()
            .unwrap()
            .position
            .pop()
            .map(drop)
            .unwrap_or(())),
        InvalidSimulation::MeshSlots {
            which: "position",
            count: MESH_SLOTS - 1
        }
    );
    assert_eq!(
        refused(|b| b.mesh.as_mut().unwrap().velocity.push(1)),
        InvalidSimulation::MeshSlots {
            which: "velocity",
            count: MESH_SLOTS + 1
        }
    );
    assert_eq!(
        refused(|b| b.mesh.as_mut().unwrap().velocity[5] = 64),
        InvalidSimulation::MeshSlotNotF64(64)
    );
    assert_eq!(
        refused(|b| b.mesh.as_mut().unwrap().velocity[0] = 3),
        InvalidSimulation::MeshSlotTwice(3)
    );
}

#[test]
fn the_velocity_unit_is_finite_and_above_0_and_absent_is_1() {
    let absent =
        check_declaration(with(|b| b.mesh.as_mut().unwrap().velocity_unit = 0.0)).expect("taken");
    assert_eq!(absent.body.unwrap().mesh.unwrap().velocity_unit, 1.0);
    for bad in [-1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let why = refused(|b| b.mesh.as_mut().unwrap().velocity_unit = bad);
        assert!(
            matches!(why, InvalidSimulation::VelocityUnit(v) if v.to_bits() == bad.to_bits()),
            "{bad}: {why:?}"
        );
    }
}

#[test]
fn init_step_grab_and_release_are_required_and_the_rest_may_be_left_out() {
    let left_out = with(|b| {
        b.drag = None;
        b.resize = None;
        b.scale = None;
        b.jump = None;
    });
    assert!(check_declaration(left_out).is_ok());
    assert_eq!(
        refused(|b| b.init = None),
        InvalidSimulation::MissingEntry("init")
    );
    assert_eq!(
        refused(|b| b.step = None),
        InvalidSimulation::MissingEntry("step")
    );
    assert_eq!(
        refused(|b| b.grab = None),
        InvalidSimulation::MissingEntry("grab")
    );
    assert_eq!(
        refused(|b| b.release = None),
        InvalidSimulation::MissingEntry("release")
    );
}

#[test]
fn a_program_is_within_the_caps_and_reads_simulation_symbols_and_config_values() {
    let at_cap = with(|b| {
        b.step.as_mut().unwrap().code = vec![0; MAX_PROGRAM_BYTES];
        b.grab.as_mut().unwrap().inputs =
            vec![IrSymbol::Simulation(SimulationSymbol::Scale); MAX_PROGRAM_INPUTS];
    });
    assert!(check_declaration(at_cap).is_ok());
    assert_eq!(
        refused(|b| b.step.as_mut().unwrap().code = vec![0; MAX_PROGRAM_BYTES + 1]),
        InvalidSimulation::ProgramTooLong {
            entry: "step",
            bytes: MAX_PROGRAM_BYTES + 1
        }
    );
    assert_eq!(
        refused(|b| b.jump.as_mut().unwrap().inputs =
            vec![IrSymbol::Simulation(SimulationSymbol::Scale); MAX_PROGRAM_INPUTS + 1]),
        InvalidSimulation::Inputs {
            entry: "jump",
            count: MAX_PROGRAM_INPUTS + 1
        }
    );
    for (symbol, entry) in [
        (IrSymbol::Start(EffectSymbol::RestLeft), "init"),
        (IrSymbol::Frame(FrameSymbol::Time), "init"),
        (IrSymbol::Driven(0), "init"),
        (IrSymbol::StartOutput(0), "init"),
        (IrSymbol::Overview(OverviewSymbol::Open), "init"),
        (IrSymbol::OverviewValue(0), "init"),
    ] {
        assert_eq!(
            refused(|b| b.init.as_mut().unwrap().inputs.push(symbol.clone())),
            InvalidSimulation::NotASimulationInput { entry, symbol }
        );
    }
    assert_eq!(
        refused(|b| b
            .release
            .as_mut()
            .unwrap()
            .inputs
            .push(IrSymbol::Config("effects.wobbly.springiness".into()))),
        InvalidSimulation::UnknownConfig("effects.wobbly.springiness".into())
    );
    assert_eq!(
        refused(|b| b
            .release
            .as_mut()
            .unwrap()
            .inputs
            .push(IrSymbol::Config("animations.open".into()))),
        InvalidSimulation::ConfigOfAnotherKind("animations.open".into())
    );
    let long = "x".repeat(MAX_NAME + 1);
    assert_eq!(
        refused(|b| b
            .release
            .as_mut()
            .unwrap()
            .inputs
            .push(IrSymbol::Config(long.clone()))),
        InvalidSimulation::ConfigTooLong(MAX_NAME + 1)
    );
}

#[test]
fn the_reach_is_clamped_and_settle_ms_held_to_3000() {
    let taken = |edit: fn(&mut SimulationBody)| {
        check_declaration(with(edit))
            .expect("taken")
            .body
            .expect("a body")
    };
    assert_eq!(taken(|b| b.reach = 2000.0).reach, 2000.0, "U3 (J-6424)");
    assert_eq!(taken(|b| b.reach = 2100.0).reach, 2048.0);
    assert_eq!(MAX_REACH, 2048.0);
    assert_eq!(taken(|b| b.reach = -3.0).reach, 0.0);
    assert_eq!(taken(|b| b.reach = 160.0).reach, 160.0);
    assert_eq!(
        refused(|b| b.reach = f32::NAN),
        InvalidSimulation::ReachNotFinite
    );
    assert_eq!(
        refused(|b| b.reach = f32::INFINITY),
        InvalidSimulation::ReachNotFinite
    );
    assert_eq!(
        taken(|b| b.settle_ms = Some(9000)).settle_ms,
        Some(MAX_SETTLE_MS)
    );
    assert_eq!(taken(|b| b.settle_ms = Some(1200)).settle_ms, Some(1200));
    assert_eq!(taken(|b| b.settle_ms = None).settle_ms, None);
}

fn rule(choice: SimulationChoice) -> SimulationRule {
    SimulationRule {
        window_match: None,
        choice,
        enabled_by_config: None,
    }
}

/// The default package's rule: every window wobbles while config.toml's
/// `effects.wobbly.enabled` holds (J-5555).
fn wobbles() -> SimulationRule {
    SimulationRule {
        enabled_by_config: Some("effects.wobbly.enabled".into()),
        ..rule(SimulationChoice::Simulation(SimulationId(1)))
    }
}

#[test]
fn rules_naming_a_known_bool_config_path_are_taken() {
    let rules = vec![
        SimulationRule {
            window_match: Some(WindowMatch {
                app_id: "mpv".into(),
                roles: Vec::new(),
            }),
            ..rule(SimulationChoice::None)
        },
        rule(SimulationChoice::Effect(EffectId(4))),
        wobbles(),
    ];
    assert_eq!(check_rules(rules.clone()), Ok(rules));
    assert_eq!(check_rules(Vec::new()), Ok(Vec::new()));
}

#[test]
fn an_unknown_or_not_bool_path_refuses_the_rules() {
    let named = |path: &str| SimulationRule {
        enabled_by_config: Some(path.into()),
        ..wobbles()
    };
    assert_eq!(
        check_rules(vec![wobbles(), named("effects.wobbly.on")]),
        Err(RefusedRules {
            rule: 1,
            why: InvalidRule::UnknownConfig("effects.wobbly.on".into())
        })
    );
    for not_a_bool in [
        "effects.wobbly.spring_k",
        "animations.open",
        "effects.cube.background",
    ] {
        assert_eq!(
            check_rules(vec![named(not_a_bool)]),
            Err(RefusedRules {
                rule: 0,
                why: InvalidRule::NotABool(not_a_bool.into())
            })
        );
    }
    let long = "x".repeat(MAX_NAME + 1);
    assert_eq!(
        check_rules(vec![named(&long)]),
        Err(RefusedRules {
            rule: 0,
            why: InvalidRule::ConfigTooLong(MAX_NAME + 1)
        })
    );
}

#[test]
fn rules_past_256_or_a_long_app_id_refuse_the_rules() {
    let at_cap = vec![wobbles(); MAX_SIMULATION_RULES];
    assert!(check_rules(at_cap).is_ok());
    assert_eq!(
        check_rules(vec![wobbles(); MAX_SIMULATION_RULES + 1]),
        Err(RefusedRules {
            rule: MAX_SIMULATION_RULES as u32,
            why: InvalidRule::TooMany
        })
    );
    let long = SimulationRule {
        window_match: Some(WindowMatch {
            app_id: "a".repeat(MAX_NAME + 1),
            roles: Vec::new(),
        }),
        ..wobbles()
    };
    assert_eq!(
        check_rules(vec![wobbles(), wobbles(), long]),
        Err(RefusedRules {
            rule: 2,
            why: InvalidRule::AppIdTooLong(MAX_NAME + 1)
        })
    );
}

#[test]
fn a_refusal_is_told_by_its_kind_place_and_id() {
    let declaration = SimulationChange::Refused {
        index: 4,
        id: SimulationId(7),
        why: InvalidSimulation::NoMesh,
    }
    .told()
    .expect("told");
    assert_eq!(
        (
            declaration.kind,
            declaration.index,
            declaration.reason,
            declaration.declared_id
        ),
        (
            DeclarationKind::Simulation,
            4,
            Some(DeclarationRefusal::Invalid),
            Some(7)
        )
    );
    let rules = SimulationChange::RulesRefused {
        index: 5,
        why: RefusedRules {
            rule: 2,
            why: InvalidRule::TooMany,
        },
    }
    .told()
    .expect("told");
    assert_eq!(
        (rules.kind, rules.index, rules.reason, rules.declared_id),
        (
            DeclarationKind::SimulationRule,
            2,
            Some(DeclarationRefusal::Invalid),
            None
        )
    );
    assert_eq!(SimulationChange::Reset.told(), None);
}
