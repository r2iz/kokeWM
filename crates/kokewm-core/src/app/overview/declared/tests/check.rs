// SPDX-License-Identifier: GPL-3.0-or-later
//! The check refuses what the freeze table refuses (1.4, 1.7), one row each, at and around
//! the caps.

use koke_ir::{IrError, Problem};
use koke_ui::Animation;
use koke_ui::animate::Precision;

use super::super::check::{DeclaredMode, ModeError, PROGRAM_COST, ProgramName, TOTAL_COST};
use super::super::mode::{
    Action, Drag, Input, ModeInput, ModeParts, On, Paging, Send, SendTo, SendWindow, SnapTo,
    Source, Symbol, ValueParts, View, Wheel,
};
use super::{
    Configured, OUTPUTS, Out, costing, free_node, parts, target_costing, target_program, template,
};

fn check(parts: ModeParts) -> Result<DeclaredMode, ModeError> {
    DeclaredMode::check(7, 3, parts)
}

fn value(target: super::ProgramParts) -> ValueParts {
    ValueParts {
        target,
        animation: Animation::None,
        precision: Precision::Fraction,
    }
}

fn one_grid_template() -> ModeParts {
    parts(
        Source::GroupGrid,
        vec![template(View::Group, true)],
        free_node(),
    )
}

#[test]
fn a_mode_of_one_template_checks_with_its_id_revision_and_cost() {
    let mode = check(one_grid_template()).expect("it checks");
    assert_eq!((mode.id, mode.revision), (7, 3));
    // 4 inputs, 8 constants, 12 stores: 24 units, 64 times.
    assert_eq!(mode.frame.cost, 24);
    assert_eq!(mode.total_cost, 64 * 24);
}

/// koke-ir's refusals come through as they are: an op KIR1 lacks here.
#[test]
fn a_program_koke_ir_refuses_is_refused() {
    let mut parts = one_grid_template();
    // The first instruction's op byte: the 24 instructions of 8 bytes end the program.
    let code = &mut parts.frame.code;
    let at = code.len() - 24 * 8;
    code[at] = 99;
    assert_eq!(
        check(parts).map(|_| ()),
        Err(ModeError::Program {
            program: ProgramName::Frame,
            error: IrError::Instruction {
                entry: "frame".into(),
                at: 0,
                problem: Problem::UnknownOp { op: 99, ty: 0 },
            },
        })
    );
}

#[test]
fn a_program_over_8192_units_is_refused_at_8193() {
    let at = |cost: u32| {
        let parts = parts(
            Source::GroupGrid,
            vec![template(View::Group, false)],
            costing(cost, OUTPUTS as u16),
        );
        check(parts).map(|m| m.frame.cost)
    };
    assert_eq!(at(PROGRAM_COST), Ok(u64::from(PROGRAM_COST)));
    assert_eq!(
        at(PROGRAM_COST + 1),
        Err(ModeError::Cost {
            program: ProgramName::Frame,
            cost: u64::from(PROGRAM_COST) + 1,
            cap: PROGRAM_COST,
        })
    );
    let mut over_target = one_grid_template();
    over_target.mode_values = vec![value(target_costing(PROGRAM_COST + 1, 1))];
    assert_eq!(
        check(over_target).map(|_| ()),
        Err(ModeError::Cost {
            program: ProgramName::ModeValue(0),
            cost: u64::from(PROGRAM_COST) + 1,
            cap: PROGRAM_COST,
        })
    );
}

/// The interface each program's place takes: the frame program's driven values in range, a
/// target one output and no driven value, the entry `frame` (a target's `target`), f64
/// outputs, the templates' places within the outputs.
#[test]
fn the_wrong_interface_is_refused() {
    let interface = |parts: ModeParts| match check(parts) {
        Err(ModeError::Interface { program, .. }) => Some(program),
        Err(ModeError::Template { template, .. }) => Some(ProgramName::ModeValue(100 + template)),
        other => panic!("{other:?}"),
    };
    let mut reads_value = one_grid_template();
    reads_value.mode_values = vec![value(target_program(vec![Input::Value(0)], &[Out::In(0)]))];
    assert_eq!(interface(reads_value), Some(ProgramName::ModeValue(0)));

    let mut two_outputs = one_grid_template();
    two_outputs.item_values = vec![value(target_costing(10, 2))];
    assert_eq!(interface(two_outputs), Some(ProgramName::ItemValue(0)));

    let mut value_past = one_grid_template();
    value_past.mode_values = vec![value(target_costing(10, 1))];
    value_past.frame.inputs[0] = Input::Value(1);
    assert_eq!(interface(value_past), Some(ProgramName::Frame));
    let mut value_in = one_grid_template();
    value_in.mode_values = vec![value(target_costing(10, 1))];
    value_in.frame.inputs[0] = Input::Value(0);
    assert!(check(value_in).is_ok(), "a driven value in range");

    let mut past_outputs = one_grid_template();
    past_outputs.templates[0].depth = Some(OUTPUTS);
    assert_eq!(interface(past_outputs), Some(ProgramName::ModeValue(100)));
    let mut tint_past = one_grid_template();
    tint_past.templates[0].tint = Some(OUTPUTS - 1);
    assert_eq!(interface(tint_past), Some(ProgramName::ModeValue(100)));

    let mut no_path = one_grid_template();
    no_path.frame.inputs[0] = Input::Config(String::new());
    assert_eq!(interface(no_path), Some(ProgramName::Frame));

    let mut entry = one_grid_template();
    let name = entry.frame.code.len() - 24 * 8 - 4 - 5;
    entry.frame.code[name..name + 5].copy_from_slice(b"start");
    assert_eq!(
        check(entry).map(|_| ()),
        Err(ModeError::Program {
            program: ProgramName::Frame,
            error: IrError::UnknownEntry("start".into()),
        })
    );
    // A target's entry is `target` (the SDK's), not the frame's.
    let mut frame_entry = one_grid_template();
    frame_entry.mode_values = vec![value(costing(10, 1))];
    assert_eq!(
        check(frame_entry).map(|_| ()),
        Err(ModeError::Program {
            program: ProgramName::ModeValue(0),
            error: IrError::UnknownEntry("frame".into()),
        })
    );

    let mut inputs = one_grid_template();
    inputs.frame.inputs.pop();
    assert!(matches!(
        check(inputs),
        Err(ModeError::Program {
            program: ProgramName::Frame,
            error: IrError::InputCount { .. }
        })
    ));
}

/// CX2-11: per template the frame program's cost, 64 times for a `for_each`; each mode
/// value's target once and each item value's 64 times; at most 65,536.
#[test]
fn the_expanded_cost_is_refused_past_65536() {
    let total = |frame: u32, mode: &[u32], item: &[u32], once: usize| {
        let mut templates = vec![template(View::Group, true)];
        templates.extend((0..once).map(|_| template(View::Group, false)));
        let mut parts = parts(Source::GroupGrid, templates, costing(frame, OUTPUTS as u16));
        parts.mode_values = mode.iter().map(|&c| value(target_costing(c, 1))).collect();
        parts.item_values = item.iter().map(|&c| value(target_costing(c, 1))).collect();
        check(parts).map(|m| m.total_cost)
    };
    let over = |cost: u64| {
        Err(ModeError::TotalCost {
            cost,
            cap: TOTAL_COST,
        })
    };
    assert_eq!(total(1024, &[], &[], 0), Ok(65_536));
    assert_eq!(total(1025, &[], &[], 0), over(65_600));
    assert_eq!(total(1023, &[64], &[], 0), Ok(65_536));
    assert_eq!(total(1023, &[65], &[], 0), over(65_537));
    assert_eq!(total(1000, &[], &[24], 0), Ok(65_536));
    assert_eq!(total(1000, &[], &[25], 0), over(65_600));
    assert_eq!(total(1008, &[], &[], 1), Ok(65 * 1008));
    assert_eq!(total(1009, &[], &[], 1), over(65 * 1009));
    assert_eq!(total(1000, &[30, 34], &[11, 12], 0), Ok(65_536));
    assert_eq!(total(1000, &[30, 35], &[11, 12], 0), over(65_537));
}

#[test]
fn the_counts_and_ranges_are_refused_past_their_caps() {
    let too_many = |parts: ModeParts| match check(parts) {
        Err(ModeError::TooMany { what, count, cap }) => (what, count, cap),
        other => panic!("{other:?}"),
    };
    let mut values = one_grid_template();
    values.mode_values = (0..9).map(|_| value(target_costing(3, 1))).collect();
    assert_eq!(too_many(values), ("mode values", 9, 8));
    let mut items = one_grid_template();
    items.item_values = (0..5).map(|_| value(target_costing(3, 1))).collect();
    assert_eq!(too_many(items), ("item values", 5, 4));
    let mut templates = one_grid_template();
    templates.templates = vec![template(View::Group, false); 65];
    assert_eq!(too_many(templates), ("templates", 65, 64));
    let mut inputs = one_grid_template();
    inputs.frame.inputs = vec![Input::Symbol(Symbol::Open); 65];
    assert_eq!(too_many(inputs), ("a program's inputs", 65, 64));
    let mut fine = one_grid_template();
    fine.mode_values = (0..8).map(|_| value(target_costing(3, 1))).collect();
    fine.item_values = (0..4).map(|_| value(target_costing(3, 1))).collect();
    assert!(check(fine).is_ok());

    let range = |parts: ModeParts| matches!(check(parts), Err(ModeError::Range(_)));
    let drag = |snap: SnapTo| Drag {
        scale_x: Configured::constant(0.02),
        scale_y: Configured::constant(0.02),
        edge_y: None,
        snap,
        snap_animation: Configured::constant(Animation::None),
        on_release: Some(Action::ShowGroup),
    };
    for (snap, refused) in [
        (
            SnapTo::Pages(Paging {
                period: 0.0,
                reversed: true,
            }),
            true,
        ),
        (
            SnapTo::Pages(Paging {
                period: f64::INFINITY,
                reversed: true,
            }),
            true,
        ),
        (
            SnapTo::Pages(Paging {
                period: std::f64::consts::TAU,
                reversed: true,
            }),
            false,
        ),
        (SnapTo::Multiple(-1.0), true),
        (SnapTo::Multiple(0.5), false),
        (SnapTo::Nowhere, false),
    ] {
        let mut parts = one_grid_template();
        parts.drag = Some(drag(snap));
        assert_eq!(range(parts), refused, "{snap:?}");
    }
    let mut wheel = one_grid_template();
    wheel.wheel = Some(Wheel {
        step: Configured::constant(0.07),
        min: 10.0,
        max: -1.5,
    });
    assert!(range(wheel));
    let mut click = one_grid_template();
    click.inputs = vec![ModeInput {
        on: On::Click(1),
        action: Action::ShowUnderPointer,
    }];
    assert!(range(click));
    let mut drop = one_grid_template();
    drop.inputs = vec![ModeInput {
        on: On::Drop(1),
        action: Action::Send(Send {
            window: SendWindow::Dragged,
            to: SendTo::UnderPointer,
            follow: false,
        }),
    }];
    assert!(range(drop), "a drop on a template that is not there");
    let mut number = one_grid_template();
    number.inputs = vec![ModeInput {
        on: On::Key("1".into()),
        action: Action::Number(0),
    }];
    assert!(range(number));
}
