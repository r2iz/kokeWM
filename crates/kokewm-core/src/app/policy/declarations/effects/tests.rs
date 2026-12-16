// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: the declared effects' set as batches change it (CX3-1).

use koke_policy::contract::{
    DeclarationKind, DeclarationRefusal, DeclareEffect, Effect, EffectBody, EffectCase, EffectId,
    EffectInput, EffectKind, IrProgram,
};
use koke_policy::effect::{EffectChange, InvalidEffect};
use koke_policy::limits::MAX_EFFECTS;

use super::{
    DeclaredEffectSet, DeclaredEffects, EffectSet, ProgramCheck, ProgramRefusal, ShapeOnly,
};

/// An effect `id` of one case, closing, whose reach tells versions apart.
pub(crate) fn effect(id: u32, reach: f32) -> DeclareEffect {
    let program = || IrProgram {
        code: vec![1, 2, 3],
        inputs: Vec::new(),
    };
    DeclareEffect {
        id: EffectId(id),
        body: Some(EffectBody {
            kinds: vec![EffectKind::Close],
            atoms: Vec::new(),
            cases: vec![EffectCase {
                mask: 0,
                start: program(),
                values: Vec::new(),
                frame: program(),
                outputs: Vec::new(),
            }],
            input: EffectInput::Snapshot,
            reach,
            fallback: None,
            shader: None,
            bindings: Vec::new(),
        }),
        default_package: false,
        stands_for: None,
    }
}

fn falling_back(id: u32, reach: f32, fallback: u32) -> DeclareEffect {
    let mut declare = effect(id, reach);
    if let Some(body) = &mut declare.body {
        body.fallback = Some(EffectId(fallback));
    }
    declare
}

fn declare(index: u32, declare: DeclareEffect) -> EffectChange {
    EffectChange::Declare {
        index,
        declare: Box::new(declare),
    }
}

fn refused(index: u32, id: u32) -> EffectChange {
    EffectChange::Refused {
        index,
        id: EffectId(id),
        why: InvalidEffect::ReachNotFinite,
    }
}

fn forget(index: u32, id: u32) -> EffectChange {
    declare(
        index,
        DeclareEffect {
            id: EffectId(id),
            body: None,
            default_package: false,
            stands_for: None,
        },
    )
}

/// The ids the rules and the commands may choose (`DeclaredEffects::declares`), of those held.
fn chosen(set: &EffectSet) -> Vec<u32> {
    set.iter()
        .map(|d| d.id)
        .filter(|&id| set.declares(id))
        .map(|id| id.0)
        .collect()
}

/// The reach of each effect held, by id: the version of it the set holds.
fn reaches(set: &EffectSet) -> Vec<(u32, f32)> {
    set.iter()
        .map(|d| (d.id.0, d.body.as_ref().map_or(-1.0, |b| b.reach)))
        .collect()
}

fn ab() -> EffectSet {
    EffectSet::default()
        .apply(
            &[declare(0, effect(1, 1.0)), declare(1, effect(2, 1.0))],
            &ShapeOnly,
        )
        .set
}

/// A batch declares the effects it names, each in place of the id's; its effects are what the
/// set answers by id.
#[test]
fn a_batch_declares_its_effects() {
    let set = ab();
    assert_eq!(reaches(&set), [(1, 1.0), (2, 1.0)]);
    assert!(set.declares(EffectId(2)));
    assert!(!set.declares(EffectId(3)));
    assert_eq!(set.effect(EffectId(1)).map(|d| d.id), Some(EffectId(1)));
}

/// CX3-1 (CP-M7-2's L2): Reset → a new A → a wrong new B: A is the new one, B the one before
/// the batch (not lost), and C, which the batch did not declare again, is forgotten.
#[test]
fn a_refused_id_restores_the_declaration_from_before_the_batch() {
    let before = EffectSet::default()
        .apply(
            &[
                declare(0, effect(1, 1.0)),
                declare(1, effect(2, 1.0)),
                declare(2, effect(3, 1.0)),
            ],
            &ShapeOnly,
        )
        .set;
    let applied = before.apply(
        &[
            EffectChange::Reset,
            declare(1, effect(1, 2.0)),
            refused(2, 2),
        ],
        &ShapeOnly,
    );
    assert_eq!(reaches(&applied.set), [(1, 2.0), (2, 1.0)]);
    assert!(
        applied.refused.is_empty(),
        "koke-policy told the shape's refusal"
    );
}

/// CX3-1 (CP-M7-2's L2: "B is refused, the B before and its references stay"): Reset → a new
/// A → a wrong new B, where the B before falls back to C, which the batch does not declare
/// again: B is the one before the batch, and C stays with it (the set never falls back to
/// nothing, and B is not lost for it), as its reference alone: "the forgotten C cannot be
/// chosen by the rules" (J-6112). An effect the program check refuses keeps its references
/// the same way, and so does one refused for a fallback the batch does not hold.
#[test]
fn a_refused_id_keeps_the_references_of_its_declaration_before() {
    let before = EffectSet::default()
        .apply(
            &[
                declare(0, effect(1, 1.0)),
                declare(1, falling_back(2, 1.0, 3)),
                declare(2, falling_back(3, 1.0, 4)),
                declare(3, effect(4, 1.0)),
            ],
            &ShapeOnly,
        )
        .set;
    let shape = before.apply(
        &[
            EffectChange::Reset,
            declare(1, effect(1, 2.0)),
            refused(2, 2),
        ],
        &ShapeOnly,
    );
    assert_eq!(
        reaches(&shape.set),
        [(1, 2.0), (2, 1.0), (3, 1.0), (4, 1.0)]
    );
    assert!(shape.set.references_closed());
    assert_eq!(
        chosen(&shape.set),
        [1, 2],
        "C and what it falls back to: references"
    );
    assert!(shape.set.effect(EffectId(3)).is_none());

    let unknown = before.apply(
        &[
            EffectChange::Reset,
            declare(1, effect(1, 2.0)),
            declare(2, falling_back(2, 2.0, 9)),
        ],
        &ShapeOnly,
    );
    assert_eq!(
        reaches(&unknown.set),
        [(1, 2.0), (2, 1.0), (3, 1.0), (4, 1.0)]
    );
    assert_eq!(
        unknown
            .refused
            .iter()
            .map(|r| (r.index, r.reason, r.declared_id))
            .collect::<Vec<_>>(),
        [(2, Some(DeclarationRefusal::UnknownEffect), Some(2))]
    );
    assert_eq!(chosen(&unknown.set), [1, 2]);
}

/// An id refused that the set did not hold before the batch is not held after it.
#[test]
fn a_refused_new_id_is_not_held() {
    let applied = ab().apply(&[refused(0, 9)], &ShapeOnly);
    assert_eq!(reaches(&applied.set), [(1, 1.0), (2, 1.0)]);
}

/// The programs kokeWM refuses past their shape (koke-ir's checks, fx's) refuse the id as the
/// shape's refusal does: INVALID, told, the declaration before the batch back.
#[test]
fn programs_kokewm_refuses_restore_the_declaration_before() {
    struct NotReach2;
    impl ProgramCheck for NotReach2 {
        fn check(&self, declare: &DeclareEffect) -> Result<(), ProgramRefusal> {
            if declare
                .body
                .as_ref()
                .is_some_and(|b| (b.reach - 2.0).abs() < f32::EPSILON)
            {
                Err("a cost of 4097 units".into())
            } else {
                Ok(())
            }
        }
    }
    let applied = ab().apply(
        &[declare(0, effect(1, 2.0)), declare(1, effect(2, 3.0))],
        &NotReach2,
    );
    assert_eq!(reaches(&applied.set), [(1, 1.0), (2, 3.0)]);
    let told: Vec<_> = applied
        .refused
        .iter()
        .map(|r| (r.kind, r.index, r.reason, r.declared_id))
        .collect();
    assert_eq!(
        told,
        [(
            DeclarationKind::Effect,
            0,
            Some(DeclarationRefusal::Invalid),
            Some(1)
        )]
    );
}

/// A declaration without a body forgets its id.
#[test]
fn a_declaration_without_a_body_forgets_its_id() {
    let applied = ab().apply(&[forget(0, 1)], &ShapeOnly);
    assert_eq!(reaches(&applied.set), [(2, 1.0)]);
}

/// An effect the batch declares whose fallback the candidate does not hold is refused
/// (UNKNOWN_EFFECT) and its declaration before the batch is back; one whose fallback the same
/// batch declares is taken.
#[test]
fn a_fallback_the_set_does_not_hold_refuses_its_effect() {
    let applied = ab().apply(
        &[
            declare(0, falling_back(1, 2.0, 9)),
            declare(1, falling_back(2, 2.0, 3)),
            declare(2, effect(3, 2.0)),
        ],
        &ShapeOnly,
    );
    assert_eq!(reaches(&applied.set), [(1, 1.0), (2, 2.0), (3, 2.0)]);
    let told: Vec<_> = applied
        .refused
        .iter()
        .map(|r| (r.index, r.reason, r.declared_id))
        .collect();
    assert_eq!(
        told,
        [(0, Some(DeclarationRefusal::UnknownEffect), Some(1))]
    );
    assert!(applied.set.references_closed());
}

/// A refused effect that others fall back to keeps them: its declaration before the batch is
/// back, and theirs resolve to it; with none before, they are refused in turn.
#[test]
fn a_refusal_reaches_the_effects_that_fall_back_to_it() {
    let applied = EffectSet::default().apply(
        &[refused(0, 5), declare(1, falling_back(6, 1.0, 5))],
        &ShapeOnly,
    );
    assert!(applied.set.is_empty(), "{:?}", reaches(&applied.set));
    assert_eq!(applied.refused.len(), 1);
    assert_eq!(applied.refused[0].declared_id, Some(6));
}

/// A candidate over MAX_EFFECTS keeps the set before the batch whole, each effect the batch
/// declared refused INVALID (m7-stage4-freeze 1.7: the effects' count, past its cap).
#[test]
fn over_the_cap_the_set_before_the_batch_stays() {
    let many: Vec<_> = (0..=MAX_EFFECTS as u32)
        .map(|i| declare(i, effect(100 + i, 1.0)))
        .collect();
    let applied = ab().apply(&many, &ShapeOnly);
    assert_eq!(applied.set, ab());
    assert_eq!(applied.refused.len(), MAX_EFFECTS + 1);
    assert!(
        applied
            .refused
            .iter()
            .all(|r| r.reason == Some(DeclarationRefusal::Invalid))
    );
}

/// The default package's effect that stands for a built-in effect is what a rule of the
/// second stage's `Effect` runs; an effect outside the package stands for none.
#[test]
fn the_default_package_s_effect_stands_for_its_built_in_effect() {
    let mut fade = effect(4, 1.0);
    fade.default_package = true;
    fade.stands_for = Some(Effect::Fade);
    let set = ab().apply(&[declare(0, fade)], &ShapeOnly).set;
    assert_eq!(
        set.standing_for(Effect::Fade).map(|d| d.id),
        Some(EffectId(4))
    );
    assert!(set.standing_for(Effect::Zoom).is_none());
    assert!(set.has_default_package());
    assert!(!ab().has_default_package());
}

/// J-6116: a batch that forgets an effect another one (not in the batch) falls back to keeps
/// it as that one's reference alone: the other stays as the policy left it, and the forgotten
/// one is no longer chosen (nothing is dropped silently, and the set the rules choose from is
/// the one the policy declared).
#[test]
fn forgetting_a_fallback_keeps_it_for_what_falls_back_to_it_alone() {
    let before = EffectSet::of([effect(3, 1.0), falling_back(2, 1.0, 3), effect(5, 1.0)]);
    let applied = before.apply(&[forget(0, 3)], &ShapeOnly);
    assert_eq!(reaches(&applied.set), [(2, 1.0), (3, 1.0), (5, 1.0)]);
    assert_eq!(chosen(&applied.set), [2, 5]);
    assert!(applied.set.references_closed());
    assert!(applied.refused.is_empty());

    // Forgetting a reference again changes nothing; forgetting what falls back to it lets it
    // go too.
    let again = applied.set.apply(&[forget(0, 3)], &ShapeOnly);
    assert_eq!(again.set, applied.set);
    let gone = applied.set.apply(&[forget(0, 2)], &ShapeOnly);
    assert_eq!(reaches(&gone.set), [(5, 1.0)]);
    let reset = applied.set.apply(&[EffectChange::Reset], &ShapeOnly);
    assert!(reset.set.is_empty());
}

/// A reference held alone is chosen again once a batch declares it; one the batch declares
/// that falls back to it is refused (the policy forgot it: UNKNOWN_EFFECT), its declaration
/// before the batch back.
#[test]
fn a_reference_held_alone_is_the_policy_s_again_once_declared() {
    let held = EffectSet::of([effect(3, 1.0), falling_back(2, 1.0, 3)])
        .apply(&[forget(0, 3)], &ShapeOnly)
        .set;
    let unknown = held.apply(&[declare(0, falling_back(7, 1.0, 3))], &ShapeOnly);
    assert_eq!(reaches(&unknown.set), [(2, 1.0), (3, 1.0)]);
    assert_eq!(
        unknown
            .refused
            .iter()
            .map(|r| (r.index, r.reason, r.declared_id))
            .collect::<Vec<_>>(),
        [(0, Some(DeclarationRefusal::UnknownEffect), Some(7))]
    );
    let declared = held.apply(&[declare(0, effect(3, 2.0))], &ShapeOnly);
    assert_eq!(reaches(&declared.set), [(2, 1.0), (3, 2.0)]);
    assert_eq!(chosen(&declared.set), [2, 3]);
    // Refused anew, it is back as it was before the batch: a reference alone.
    let wrong = held.apply(&[refused(0, 3)], &ShapeOnly);
    assert_eq!(wrong.set, held);
}

/// The default package's effect held as a reference alone stands for no built-in effect,
/// and does not make the set one of the default package.
#[test]
fn a_reference_held_alone_stands_for_nothing() {
    let mut fade = effect(4, 1.0);
    fade.default_package = true;
    fade.stands_for = Some(Effect::Fade);
    let held = EffectSet::of([fade, falling_back(2, 1.0, 4)])
        .apply(&[forget(0, 4)], &ShapeOnly)
        .set;
    assert_eq!(reaches(&held).len(), 2);
    assert!(held.standing_for(Effect::Fade).is_none());
    assert!(!held.has_default_package());
}

/// Fallbacks may form a cycle (koke-policy refuses none): forgetting one of a cycle keeps it
/// as the other's reference alone, a Reset whose refusal brings one back brings the other as
/// its reference, and forgetting the last of the policy's lets both go (CP-M7-2's checker,
/// J-6363).
#[test]
fn a_cycle_of_fallbacks_keeps_and_lets_go_of_its_references() {
    let cycle = EffectSet::of([falling_back(2, 1.0, 3), falling_back(3, 1.0, 2)]);
    let forgot = cycle.apply(&[forget(0, 3)], &ShapeOnly);
    assert_eq!(reaches(&forgot.set), [(2, 1.0), (3, 1.0)]);
    assert_eq!(chosen(&forgot.set), [2]);
    assert!(forgot.set.references_closed());
    assert!(forgot.refused.is_empty());
    let gone = forgot.set.apply(&[forget(0, 2)], &ShapeOnly);
    assert!(gone.set.is_empty(), "{:?}", reaches(&gone.set));

    let reset = cycle.apply(&[EffectChange::Reset, refused(0, 2)], &ShapeOnly);
    assert_eq!(reaches(&reset.set), [(2, 1.0), (3, 1.0)]);
    assert_eq!(chosen(&reset.set), [2]);
    assert!(reset.set.references_closed());
}

/// The shaders an effect may name (m7-plan 4.7, G3): a key never declared on the connection is
/// UNKNOWN_SHADER naming it; a UI fill's key, or past a mesh shader's 4 user values, INVALID;
/// a plane's key of 16 values and a mesh's of 4 are taken.
#[test]
fn an_effect_s_shader_is_checked_against_the_connection_s_shaders() {
    use koke_policy::contract::{EffectOutput, EffectShader, ShaderKind};

    use super::{KnownShaders, WithShaders};

    struct Declared;
    impl KnownShaders for Declared {
        fn kind_of(&self, key: &[u8]) -> Option<ShaderKind> {
            match key[0] {
                1 => Some(ShaderKind::WindowPlane),
                2 => Some(ShaderKind::WindowMesh),
                3 => Some(ShaderKind::UiFill),
                _ => None,
            }
        }
    }
    let naming = |id: u32, key: u8, statics: usize, animated: usize| {
        let mut declare = effect(id, 1.0);
        let body = declare.body.as_mut().expect("a body");
        body.cases[0].outputs = vec![EffectOutput::ShaderParam; animated];
        body.shader = Some(EffectShader {
            key: vec![key; 32],
            params: vec![0.0; statics],
            second: None,
        });
        declare
    };
    let check = WithShaders {
        programs: &ShapeOnly,
        shaders: &Declared,
    };
    let applied = EffectSet::default().apply(
        &[
            declare(0, naming(1, 1, 10, 6)),
            declare(1, naming(2, 2, 2, 2)),
            declare(2, naming(3, 2, 3, 2)),
            declare(3, naming(4, 3, 0, 0)),
            declare(4, naming(5, 9, 0, 0)),
        ],
        &check,
    );
    assert!(applied.set.declares(EffectId(1)), "a plane's 16 values");
    assert!(applied.set.declares(EffectId(2)), "a mesh's 4 values");
    let told: Vec<_> = applied
        .refused
        .iter()
        .map(|r| (r.declared_id, r.reason, r.shader.first().copied()))
        .collect();
    assert_eq!(
        told,
        [
            (Some(3), Some(DeclarationRefusal::Invalid), None),
            (Some(4), Some(DeclarationRefusal::Invalid), None),
            (Some(5), Some(DeclarationRefusal::UnknownShader), Some(9)),
        ]
    );
}
