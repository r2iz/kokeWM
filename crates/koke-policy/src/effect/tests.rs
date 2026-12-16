// SPDX-License-Identifier: GPL-3.0-or-later
//! The shape of an effect declaration (m7-stage4-freeze 1.2, 1.7).

use super::{
    EffectChange, InvalidEffect, MAX_ATOMS, MAX_BINDINGS, MAX_KINDS, MAX_REACH, MAX_SEGMENT_MS,
    MAX_VALUES, SEGMENTS, check,
};
use crate::contract::ui::{UiAnimation, UiInputComponent, UiInteraction, UiMap, UiSpring, UiStage};
use crate::contract::{
    Curve, DeclarationKind, DeclarationRefusal, DeclareEffect, Effect, EffectAtom, EffectBinding,
    EffectBody, EffectCase, EffectChannel, EffectId, EffectInput, EffectKind, EffectLook,
    EffectMotion, EffectOutput, EffectPrecision, EffectSegment, EffectSymbol, EffectValue,
    FrameSymbol, IrProgram, IrSymbol, OverviewSymbol, SimulationSymbol, Spring,
};
use crate::contract::{EffectSecond, EffectShader};
use crate::limits::{MAX_PROGRAM_BYTES, MAX_PROGRAM_INPUTS};

fn program(inputs: Vec<IrSymbol>) -> IrProgram {
    IrProgram {
        code: b"KIR1".to_vec(),
        inputs,
    }
}

fn value(channel: EffectChannel) -> EffectValue {
    EffectValue {
        channel,
        from: 0,
        to: 1,
        velocity: None,
        motion: EffectMotion::FromTrigger(UiAnimation::None),
        precision: EffectPrecision::Fraction,
    }
}

const ALPHA: EffectChannel = EffectChannel::Look(EffectLook::Alpha);

fn case(mask: u32) -> EffectCase {
    EffectCase {
        mask,
        start: program(vec![
            IrSymbol::Start(EffectSymbol::Showing),
            IrSymbol::Config("animations.open.duration_ms".into()),
        ]),
        values: vec![value(ALPHA)],
        frame: program(vec![
            IrSymbol::Driven(0),
            IrSymbol::Frame(FrameSymbol::Time),
            IrSymbol::StartOutput(0),
            IrSymbol::Config("effects.wobbly.enabled".into()),
        ]),
        outputs: vec![EffectOutput::Alpha],
    }
}

fn body() -> EffectBody {
    EffectBody {
        kinds: vec![EffectKind::Open, EffectKind::Close],
        atoms: Vec::new(),
        cases: vec![case(0)],
        input: EffectInput::Window,
        reach: 0.0,
        fallback: None,
        shader: None,
        bindings: Vec::new(),
    }
}

/// The default package's fade, in the freeze table's shape.
fn fade() -> DeclareEffect {
    DeclareEffect {
        id: EffectId(1),
        body: Some(body()),
        default_package: true,
        stands_for: Some(Effect::Fade),
    }
}

fn with(edit: impl FnOnce(&mut EffectBody)) -> DeclareEffect {
    let mut declare = fade();
    edit(declare.body.as_mut().expect("a body"));
    declare
}

fn refused(declare: DeclareEffect) -> InvalidEffect {
    check(declare).expect_err("refused")
}

#[test]
fn a_whole_effect_is_taken_as_it_is() {
    assert_eq!(check(fade()), Ok(fade()));
}

#[test]
fn an_effect_without_a_body_forgets_its_id() {
    let forget = DeclareEffect {
        body: None,
        ..fade()
    };
    assert_eq!(check(forget.clone()), Ok(forget));
}

#[test]
fn its_kinds_are_one_to_eight_distinct() {
    assert_eq!(refused(with(|b| b.kinds.clear())), InvalidEffect::Kinds(0));
    assert_eq!(
        refused(with(|b| b.kinds = vec![EffectKind::Open; MAX_KINDS + 1])),
        InvalidEffect::Kinds(MAX_KINDS + 1)
    );
    assert_eq!(
        refused(with(|b| b.kinds = vec![EffectKind::Open, EffectKind::Open])),
        InvalidEffect::KindTwice(EffectKind::Open)
    );
}

fn atoms(n: usize) -> Vec<EffectAtom> {
    [
        EffectAtom::HasTarget,
        EffectAtom::Maximized,
        EffectAtom::Fullscreen,
        EffectAtom::Dialog,
    ]
    .into_iter()
    .cycle()
    .take(n)
    .collect()
}

#[test]
fn its_atoms_are_at_most_eight_distinct_and_its_cases_every_combination() {
    let two = with(|b| {
        b.atoms = atoms(2);
        b.cases = (0..4).rev().map(case).collect();
    });
    assert_eq!(check(two.clone()), Ok(two));
    assert_eq!(
        refused(with(|b| {
            b.atoms = vec![EffectAtom::Dialog; MAX_ATOMS + 1];
        })),
        InvalidEffect::Atoms(MAX_ATOMS + 1)
    );
    assert_eq!(
        refused(with(|b| {
            b.atoms = vec![EffectAtom::Dialog, EffectAtom::Dialog];
            b.cases = (0..4).map(case).collect();
        })),
        InvalidEffect::AtomTwice(EffectAtom::Dialog)
    );
    assert_eq!(
        refused(with(|b| {
            b.atoms = atoms(2);
            b.cases = (0..3).map(case).collect();
        })),
        InvalidEffect::Cases { cases: 3, atoms: 2 }
    );
    assert_eq!(
        refused(with(|b| {
            b.atoms = atoms(1);
            b.cases = vec![case(1), case(1)];
        })),
        InvalidEffect::MaskTwice(1)
    );
    assert_eq!(
        refused(with(|b| {
            b.atoms = atoms(1);
            b.cases = vec![case(0), case(2)];
        })),
        InvalidEffect::MaskPastAtoms(2)
    );
}

#[test]
fn a_case_drives_at_most_sixteen_values_of_distinct_channels() {
    let users = |n: u32| (1..=n).map(|k| value(EffectChannel::User(k))).collect();
    let sixteen = with(|b| b.cases[0].values = users(MAX_VALUES as u32));
    assert_eq!(check(sixteen.clone()), Ok(sixteen));
    assert_eq!(
        refused(with(|b| b.cases[0].values = users(MAX_VALUES as u32 + 1))),
        InvalidEffect::Values(MAX_VALUES + 1)
    );
    assert_eq!(
        refused(with(
            |b| b.cases[0].values = vec![value(ALPHA), value(ALPHA)]
        )),
        InvalidEffect::ChannelTwice(ALPHA)
    );
    assert_eq!(
        refused(with(
            |b| b.cases[0].values = vec![value(EffectChannel::User(0))]
        )),
        InvalidEffect::UserChannelZero
    );
}

fn segment(delay_ms: u32, duration_ms: u32) -> EffectSegment {
    EffectSegment {
        delay_ms,
        duration_ms,
        to: 0,
        curve: None,
    }
}

fn segmented(segments: Vec<EffectSegment>) -> DeclareEffect {
    with(|b| b.cases[0].values[0].motion = EffectMotion::Segments(segments))
}

#[test]
fn segments_are_one_to_thirty_two_of_at_most_five_seconds_each() {
    let most = *SEGMENTS.end();
    let longest = segmented(vec![segment(MAX_SEGMENT_MS, MAX_SEGMENT_MS); most]);
    assert_eq!(check(longest.clone()), Ok(longest));
    assert_eq!(refused(segmented(Vec::new())), InvalidEffect::Segments(0));
    assert_eq!(
        refused(segmented(vec![segment(0, 0); most + 1])),
        InvalidEffect::Segments(most + 1)
    );
    assert_eq!(
        refused(segmented(vec![segment(MAX_SEGMENT_MS + 1, 0)])),
        InvalidEffect::SegmentTooLong(MAX_SEGMENT_MS + 1)
    );
    assert_eq!(
        refused(segmented(vec![segment(0, MAX_SEGMENT_MS + 1)])),
        InvalidEffect::SegmentTooLong(MAX_SEGMENT_MS + 1)
    );
    let bad = Curve::Spring(Spring {
        stiffness: -1.0,
        damping: 1.0,
        mass: 1.0,
    });
    assert!(matches!(
        refused(segmented(vec![EffectSegment {
            curve: Some(bad),
            ..segment(0, 100)
        }])),
        InvalidEffect::BadCurve(_)
    ));
}

#[test]
fn an_animation_is_clamped_as_the_ui_s() {
    let spring = |response| {
        with(|b| {
            b.cases[0].values[0].motion = EffectMotion::Animation(UiAnimation::Spring(UiSpring {
                response,
                damping_fraction: 1.0,
            }));
        })
    };
    assert_eq!(check(spring(9.0)), Ok(spring(5.0)));
    assert!(matches!(
        refused(spring(f32::NAN)),
        InvalidEffect::Animation(_)
    ));
}

#[test]
fn a_program_is_at_most_64_kib_of_at_most_64_inputs() {
    let code = |bytes: usize| with(|b| b.cases[0].frame.code = vec![0; bytes]);
    assert_eq!(check(code(MAX_PROGRAM_BYTES)), Ok(code(MAX_PROGRAM_BYTES)));
    assert_eq!(
        refused(code(MAX_PROGRAM_BYTES + 1)),
        InvalidEffect::ProgramTooLong(MAX_PROGRAM_BYTES + 1)
    );
    let inputs = |n: usize| {
        with(|b| b.cases[0].start.inputs = vec![IrSymbol::Start(EffectSymbol::Scale); n])
    };
    assert_eq!(
        check(inputs(MAX_PROGRAM_INPUTS)),
        Ok(inputs(MAX_PROGRAM_INPUTS))
    );
    assert_eq!(
        refused(inputs(MAX_PROGRAM_INPUTS + 1)),
        InvalidEffect::Inputs(MAX_PROGRAM_INPUTS + 1)
    );
}

#[test]
fn the_start_program_reads_start_symbols_and_config_values_alone() {
    for symbol in [
        IrSymbol::Frame(FrameSymbol::Time),
        IrSymbol::Driven(0),
        IrSymbol::StartOutput(0),
    ] {
        assert_eq!(
            refused(with(|b| b.cases[0].start.inputs = vec![symbol.clone()])),
            InvalidEffect::NotAStartInput(symbol)
        );
    }
}

/// A simulation's symbols (m7-stage4-freeze 1.3) are read by simulation programs alone.
#[test]
fn neither_effect_program_reads_a_simulation_symbol() {
    let symbol = IrSymbol::Simulation(SimulationSymbol::PointerX);
    assert_eq!(
        refused(with(|b| b.cases[0].start.inputs = vec![symbol.clone()])),
        InvalidEffect::NotAStartInput(symbol.clone())
    );
    assert_eq!(
        refused(with(|b| b.cases[0].frame.inputs = vec![symbol.clone()])),
        InvalidEffect::NotAFrameInput(symbol)
    );
}

/// An overview mode's symbols and driven values (m7-stage4-freeze 1.4) are read by overview
/// programs alone.
#[test]
fn neither_effect_program_reads_an_overview_symbol() {
    for symbol in [
        IrSymbol::Overview(OverviewSymbol::Open),
        IrSymbol::OverviewValue(0),
    ] {
        assert_eq!(
            refused(with(|b| b.cases[0].start.inputs = vec![symbol.clone()])),
            InvalidEffect::NotAStartInput(symbol.clone())
        );
        assert_eq!(
            refused(with(|b| b.cases[0].frame.inputs = vec![symbol.clone()])),
            InvalidEffect::NotAFrameInput(symbol)
        );
    }
}

#[test]
fn the_frame_program_reads_no_start_symbol_nor_a_value_the_case_does_not_drive() {
    let symbol = IrSymbol::Start(EffectSymbol::RestLeft);
    assert_eq!(
        refused(with(|b| b.cases[0].frame.inputs = vec![symbol.clone()])),
        InvalidEffect::NotAFrameInput(symbol)
    );
    assert_eq!(
        refused(with(|b| b.cases[0].frame.inputs = vec![IrSymbol::Driven(1)])),
        InvalidEffect::NoSuchValue(1)
    );
}

#[test]
fn a_config_symbol_is_a_known_number_or_bool_and_an_animation_a_known_animation() {
    let config =
        |path: &str| with(|b| b.cases[0].start.inputs = vec![IrSymbol::Config(path.into())]);
    assert_eq!(
        refused(config("animations.open.colour")),
        InvalidEffect::UnknownConfig("animations.open.colour".into())
    );
    assert_eq!(
        refused(config("animations.open")),
        InvalidEffect::ConfigOfAnotherKind("animations.open".into())
    );
    let long = "a".repeat(crate::check::MAX_NAME + 1);
    assert_eq!(
        refused(config(&long)),
        InvalidEffect::ConfigTooLong(long.len())
    );
    let from_config =
        |path: &str| with(|b| b.cases[0].values[0].motion = EffectMotion::FromConfig(path.into()));
    let taken = from_config("animations.close");
    assert_eq!(check(taken.clone()), Ok(taken));
    assert_eq!(
        refused(from_config("animations.close.duration_ms")),
        InvalidEffect::ConfigOfAnotherKind("animations.close.duration_ms".into())
    );
}

#[test]
fn a_frame_output_is_named_once() {
    assert_eq!(
        refused(with(
            |b| b.cases[0].outputs = vec![EffectOutput::Alpha, EffectOutput::Alpha]
        )),
        InvalidEffect::OutputTwice(EffectOutput::Alpha)
    );
}

fn binding(channel: EffectChannel) -> EffectBinding {
    EffectBinding {
        channel,
        source: UiInteraction::WindowDrag,
        component: UiInputComponent::X,
        stages: vec![UiStage::Map(UiMap {
            in0: 0.0,
            in1: 100.0,
            out0: 0.0,
            out1: 1.0,
        })],
    }
}

fn moving(edit: impl FnOnce(&mut EffectBody)) -> DeclareEffect {
    with(|b| {
        b.kinds = vec![EffectKind::Move];
        b.bindings = vec![binding(ALPHA)];
        edit(b);
    })
}

#[test]
fn a_continuing_effect_binds_at_most_four_distinct_channels_its_cases_drive() {
    let taken = moving(|_| {});
    assert_eq!(check(taken.clone()), Ok(taken));
    assert_eq!(
        refused(moving(|b| {
            b.bindings = (1..=5).map(|k| binding(EffectChannel::User(k))).collect();
        })),
        InvalidEffect::Bindings(MAX_BINDINGS + 1)
    );
    assert_eq!(
        refused(moving(|b| b.bindings.push(binding(ALPHA)))),
        InvalidEffect::BoundTwice(ALPHA)
    );
    let scale = EffectChannel::Look(EffectLook::Scale);
    assert_eq!(
        refused(moving(|b| b.bindings = vec![binding(scale)])),
        InvalidEffect::NotDriven(scale)
    );
    assert_eq!(
        refused(moving(|b| b.bindings[0].source = UiInteraction::Pointer)),
        InvalidEffect::NotAWindowInteraction(UiInteraction::Pointer)
    );
    assert!(matches!(
        refused(moving(
            |b| b.bindings[0].stages = vec![b.bindings[0].stages[0]; 5]
        )),
        InvalidEffect::Binding(_)
    ));
    assert_eq!(
        refused(with(|b| b.bindings = vec![binding(ALPHA)])),
        InvalidEffect::BindingsWithoutMove
    );
}

/// m8-stage5-freeze 1.3, 1.5: the angle is a live cursor's tree's alone: an effect's binding
/// of it is refused (of a window's drag as of its resize).
#[test]
fn an_effect_s_binding_of_the_angle_is_refused() {
    for source in [UiInteraction::WindowDrag, UiInteraction::WindowResize] {
        assert_eq!(
            refused(moving(|b| {
                b.bindings[0].source = source;
                b.bindings[0].component = UiInputComponent::Angle;
            })),
            InvalidEffect::Binding(crate::ui::InvalidUi::Angle("outside a live cursor's tree")),
            "{source:?}"
        );
    }
}

#[test]
fn its_reach_is_finite_and_clamped() {
    let reach = |reach| with(|b| b.reach = reach);
    assert_eq!(check(reach(MAX_REACH + 1.0)), Ok(reach(MAX_REACH)));
    assert_eq!(check(reach(-1.0)), Ok(reach(0.0)));
    assert_eq!(refused(reach(f32::NAN)), InvalidEffect::ReachNotFinite);
}

#[test]
fn it_stands_for_a_built_in_effect_only_in_the_default_package() {
    let alone = DeclareEffect {
        default_package: false,
        ..fade()
    };
    assert_eq!(
        refused(alone),
        InvalidEffect::StandsForOutsideTheDefaultPackage
    );
    for effect in [Effect::Unspecified, Effect::None] {
        assert_eq!(
            refused(DeclareEffect {
                stands_for: Some(effect),
                ..fade()
            }),
            InvalidEffect::StandsFor(effect)
        );
    }
}

/// A refused effect is told as the effect's (kind EFFECT, INVALID) at its command's place,
/// with its id.
#[test]
fn a_refused_effect_is_told_by_its_place_and_its_id() {
    let change = EffectChange::Refused {
        index: 3,
        id: EffectId(9),
        why: InvalidEffect::ReachNotFinite,
    };
    let told = change.told().expect("a refusal");
    assert_eq!(told.kind, DeclarationKind::Effect);
    assert_eq!(told.index, 3);
    assert_eq!(told.reason, Some(DeclarationRefusal::Invalid));
    assert_eq!(told.declared_id, Some(9));
    assert!(!told.detail.is_empty());
    assert_eq!(EffectChange::Reset.told(), None);
}

fn shader(params: usize) -> EffectShader {
    EffectShader {
        key: vec![9; 32],
        params: vec![0.5; params],
        second: None,
    }
}

fn shader_params(n: usize) -> Vec<EffectOutput> {
    vec![EffectOutput::ShaderParam; n]
}

/// m7-stage4-freeze 1.2, 1.5: an effect names a shader by its key, and its user values (static
/// params, then each case's SHADER_PARAM outputs, which may repeat) are at most 16 together; the
/// mesh's 4 is the app's, which knows the shader's kind by its key.
#[test]
fn an_effect_with_a_shader_and_its_user_values_is_taken() {
    let shaded = with(|b| {
        b.shader = Some(shader(12));
        b.cases[0].outputs.extend(shader_params(4));
    });
    assert_eq!(check(shaded.clone()), Ok(shaded));
}

#[test]
fn its_shader_s_user_values_are_sixteen_at_most_together() {
    assert_eq!(
        refused(with(|b| {
            b.shader = Some(shader(12));
            b.cases[0].outputs.extend(shader_params(5));
        })),
        InvalidEffect::ShaderParams(17)
    );
    assert_eq!(
        refused(with(|b| b.shader = Some(shader(17)))),
        InvalidEffect::ShaderParams(17)
    );
}

#[test]
fn its_shader_s_key_is_32_bytes_and_its_params_finite() {
    assert_eq!(
        refused(with(|b| {
            let mut s = shader(1);
            s.key.pop();
            b.shader = Some(s);
        })),
        InvalidEffect::ShaderKeyLength(31)
    );
    assert_eq!(
        refused(with(|b| {
            let mut s = shader(1);
            s.params[0] = f32::NAN;
            b.shader = Some(s);
        })),
        InvalidEffect::ShaderParamNotFinite
    );
}

#[test]
fn shader_params_need_a_shader() {
    assert_eq!(
        refused(with(|b| b.cases[0].outputs.extend(shader_params(1)))),
        InvalidEffect::ShaderParamWithoutShader
    );
}

#[test]
fn the_old_content_is_read_by_an_effect_of_the_old_and_the_new_alone() {
    let old = |input| {
        with(|b| {
            b.input = input;
            b.shader = Some(EffectShader {
                second: Some(EffectSecond::Old),
                ..shader(0)
            });
        })
    };
    assert_eq!(
        refused(old(EffectInput::Window)),
        InvalidEffect::OldWithoutOldContent
    );
    assert!(check(old(EffectInput::OldAndNew)).is_ok());
    let backdrop = with(|b| {
        b.shader = Some(EffectShader {
            second: Some(EffectSecond::Backdrop),
            ..shader(0)
        });
    });
    assert!(check(backdrop).is_ok());
}
