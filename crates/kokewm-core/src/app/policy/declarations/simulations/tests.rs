// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: the declared simulations and their rules as batches change them (m7-stage4-freeze 3's
//! way of applying a batch, as the effects' set has it).

use koke_policy::contract::{
    DeclarationKind, DeclarationRefusal, DeclareSimulation, EffectId, IrProgram, SimulationBody,
    SimulationChoice, SimulationId, SimulationMesh, SimulationRule, WindowMatch,
};
use koke_policy::limits::MAX_SIMULATIONS;
use koke_policy::simulation::{InvalidRule, InvalidSimulation, RefusedRules, SimulationChange};

use super::{ShapeOnly, SimulationCheck, SimulationSet};

/// A simulation `id` whose reach tells versions apart.
pub(crate) fn simulation(id: u32, reach: f32) -> DeclareSimulation {
    let program = || {
        Some(IrProgram {
            code: vec![1, 2, 3],
            inputs: Vec::new(),
        })
    };
    DeclareSimulation {
        id: SimulationId(id),
        body: Some(SimulationBody {
            f64_slots: 64,
            i32_slots: 0,
            mesh: Some(SimulationMesh {
                position: (0..32).collect(),
                velocity: (32..64).collect(),
                velocity_unit: 1.0,
            }),
            init: program(),
            step: program(),
            grab: program(),
            drag: None,
            release: program(),
            resize: None,
            scale: None,
            jump: None,
            reach,
            settle_ms: None,
        }),
        default_package: false,
    }
}

fn declare(index: u32, declare: DeclareSimulation) -> SimulationChange {
    SimulationChange::Declare {
        index,
        declare: Box::new(declare),
    }
}

fn forget(index: u32, id: u32) -> SimulationChange {
    declare(
        index,
        DeclareSimulation {
            id: SimulationId(id),
            body: None,
            default_package: false,
        },
    )
}

fn rule(choice: SimulationChoice) -> SimulationRule {
    SimulationRule {
        window_match: None,
        choice,
        enabled_by_config: None,
    }
}

fn rules(index: u32, rules: Vec<SimulationRule>) -> SimulationChange {
    SimulationChange::Rules { index, rules }
}

fn reach_of(set: &SimulationSet, id: u32) -> Option<f32> {
    set.simulation(SimulationId(id))
        .and_then(|d| d.body.as_ref())
        .map(|b| b.reach)
}

/// Refuses the bodies of reach 13.
struct RefusesThirteen;

impl SimulationCheck for RefusesThirteen {
    fn check(&self, declare: &DeclareSimulation) -> Result<(), String> {
        match declare.body.as_ref().map(|b| b.reach) {
            Some(13.0) => Err("thirteen".into()),
            _ => Ok(()),
        }
    }
}

/// A batch declares, replaces and forgets by id, and sets the rules whole; a reset forgets
/// every simulation and the rules for the commands after it.
#[test]
fn a_batch_declares_replaces_and_forgets_its_simulations_and_sets_the_rules() {
    let applied = SimulationSet::default().apply(
        &[
            declare(0, simulation(1, 10.0)),
            declare(1, simulation(2, 20.0)),
            rules(2, vec![rule(SimulationChoice::Simulation(SimulationId(1)))]),
        ],
        &ShapeOnly,
    );
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let set = applied.set;
    assert_eq!(set.len(), 2);
    assert_eq!(set.rules().len(), 1);
    let applied = set.apply(&[declare(0, simulation(1, 11.0)), forget(1, 2)], &ShapeOnly);
    assert_eq!(reach_of(&applied.set, 1), Some(11.0), "replaced");
    assert_eq!(reach_of(&applied.set, 2), None, "forgotten");
    assert_eq!(applied.set.rules().len(), 1, "the rules stay");
    let reset = applied.set.apply(
        &[SimulationChange::Reset, declare(1, simulation(3, 30.0))],
        &ShapeOnly,
    );
    assert_eq!(
        reset.set.len(),
        1,
        "only what the batch declared after its reset"
    );
    assert_eq!(reach_of(&reset.set, 3), Some(30.0));
    assert!(reset.set.rules().is_empty(), "the reset's: none");
}

/// A body kokeWM cannot run (koke-ir's check, here a stand-in) is refused by its id
/// (INVALID, `declared_id`), and the id keeps its body before the batch (J-6351); a body
/// koke-policy refused keeps it too.
#[test]
fn a_refused_body_keeps_the_ids_body_before_the_batch() {
    let set = SimulationSet::default()
        .apply(&[declare(0, simulation(1, 10.0))], &ShapeOnly)
        .set;
    let applied = set.apply(
        &[
            declare(3, simulation(1, 13.0)),
            declare(4, simulation(2, 13.0)),
            SimulationChange::Refused {
                index: 5,
                id: SimulationId(1),
                why: InvalidSimulation::NoMesh,
            },
        ],
        &RefusesThirteen,
    );
    assert_eq!(reach_of(&applied.set, 1), Some(10.0), "the body before");
    assert_eq!(reach_of(&applied.set, 2), None, "never held");
    let told: Vec<_> = applied
        .refused
        .iter()
        .map(|r| (r.kind, r.index, r.reason, r.declared_id))
        .collect();
    assert_eq!(
        told,
        [
            (
                DeclarationKind::Simulation,
                3,
                Some(DeclarationRefusal::Invalid),
                Some(1)
            ),
            (
                DeclarationKind::Simulation,
                4,
                Some(DeclarationRefusal::Invalid),
                Some(2)
            ),
        ],
        "koke-policy told its own refusal"
    );
}

/// Rules koke-policy refused keep the rules before them.
#[test]
fn refused_rules_keep_the_rules_before() {
    let set = SimulationSet::default()
        .apply(&[rules(0, vec![rule(SimulationChoice::None)])], &ShapeOnly)
        .set;
    let applied = set.apply(
        &[SimulationChange::RulesRefused {
            index: 1,
            why: RefusedRules {
                rule: 0,
                why: InvalidRule::TooMany,
            },
        }],
        &ShapeOnly,
    );
    assert_eq!(applied.set.rules(), [rule(SimulationChoice::None)]);
}

/// Past [`MAX_SIMULATIONS`] across batches, the set before the batch stays whole and each
/// simulation the batch declared is refused (INVALID, its id).
#[test]
fn past_eight_simulations_the_set_before_the_batch_stays() {
    let set = SimulationSet::default()
        .apply(
            &(0..MAX_SIMULATIONS as u32)
                .map(|i| declare(i, simulation(i + 1, 1.0)))
                .collect::<Vec<_>>(),
            &ShapeOnly,
        )
        .set;
    assert_eq!(set.len(), MAX_SIMULATIONS);
    let applied = set.apply(
        &[
            declare(0, simulation(1, 2.0)),
            declare(1, simulation(100, 1.0)),
        ],
        &ShapeOnly,
    );
    assert_eq!(applied.set, set, "the set before");
    let told: Vec<_> = applied.refused.iter().map(|r| r.declared_id).collect();
    assert_eq!(told, [Some(1), Some(100)]);
    let replaced = set.apply(
        &[forget(0, 1), declare(1, simulation(100, 1.0))],
        &ShapeOnly,
    );
    assert!(replaced.refused.is_empty(), "eight again");
    assert_eq!(replaced.set.len(), MAX_SIMULATIONS);
}

/// The default package's mark: a set holds one when one of its simulations has it.
#[test]
fn the_set_knows_the_default_package_s_mark() {
    let mut marked = simulation(1, 1.0);
    marked.default_package = true;
    let set = SimulationSet::default()
        .apply(&[declare(0, simulation(2, 1.0))], &ShapeOnly)
        .set;
    assert!(!set.has_default_package());
    let set = set.apply(&[declare(0, marked)], &ShapeOnly).set;
    assert!(set.has_default_package());
}

/// A rule names what it chooses by id: the set answers what a rule's simulation is, and a
/// rule of an id it does not hold (forgotten, never declared) is no refusal (the rule reads
/// as none when windows move: `app::effects::simulations`).
#[test]
fn a_rule_of_an_id_the_set_does_not_hold_is_no_refusal() {
    let applied = SimulationSet::default().apply(
        &[rules(
            0,
            vec![
                rule(SimulationChoice::Simulation(SimulationId(9))),
                rule(SimulationChoice::Effect(EffectId(4))),
            ],
        )],
        &ShapeOnly,
    );
    assert!(applied.refused.is_empty());
    assert_eq!(applied.set.rules().len(), 2);
    assert!(applied.set.simulation(SimulationId(9)).is_none());
    let matched = SimulationRule {
        window_match: Some(WindowMatch {
            app_id: "foot".into(),
            roles: Vec::new(),
        }),
        ..rule(SimulationChoice::None)
    };
    let set = applied
        .set
        .apply(&[rules(1, vec![matched.clone()])], &ShapeOnly)
        .set;
    assert_eq!(set.rules(), [matched]);
}
