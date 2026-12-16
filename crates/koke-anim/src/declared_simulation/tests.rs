// SPDX-License-Identifier: GPL-3.0-or-later
//! The check's rows (the module's table), one refusal each, and its clamps.

use koke_ir::IrError;

use crate::test_programs::{costing, hand, jelly, jelly4_golden, still};
use crate::{DeclaredSimulation, SimEntry, SimInput, SimSymbol, SimulationError, SimulationParts};

fn checked(parts: SimulationParts) -> Result<DeclaredSimulation, SimulationError> {
    DeclaredSimulation::check(parts)
}

#[test]
fn the_goldens_jelly4_and_the_twins_are_taken_within_their_caps() {
    let golden = checked(jelly4_golden()).expect("the golden's Jelly4");
    assert_eq!(golden.slots(), 66);
    for entry in [
        SimEntry::Init,
        SimEntry::Step,
        SimEntry::Grab,
        SimEntry::Drag,
    ] {
        assert!(golden.has(entry), "{entry:?}");
        assert!(golden.cost(entry) <= u64::from(entry.cost_cap()));
    }
    assert!(!golden.has(SimEntry::Jump));
    for side in [4, 8] {
        let twin = checked(jelly(side)).unwrap_or_else(|e| panic!("Jelly{side}: {e}"));
        assert!(
            twin.cost(SimEntry::Step) <= 4096,
            "{}",
            twin.cost(SimEntry::Step)
        );
    }
}

#[test]
fn each_required_entry_is_needed() {
    for missing in [
        SimEntry::Init,
        SimEntry::Step,
        SimEntry::Grab,
        SimEntry::Release,
    ] {
        let parts = hand(still().into_iter().filter(|(e, _)| *e != missing), 1.0);
        assert_eq!(
            checked(parts).err(),
            Some(SimulationError::MissingEntry(missing))
        );
    }
    let taken = checked(hand(still(), 1.0)).expect("the four required entries");
    for left_out in [
        SimEntry::Drag,
        SimEntry::Resize,
        SimEntry::Scale,
        SimEntry::Jump,
    ] {
        assert!(!taken.has(left_out));
        assert_eq!(taken.cost(left_out), 0);
    }
}

#[test]
fn a_step_over_4096_units_is_refused() {
    let with_step = |units| {
        let mut parts = hand(still(), 1.0);
        let (entry, program) = costing(SimEntry::Step, units);
        parts.entries.insert(entry, program);
        checked(parts)
    };
    assert_eq!(
        with_step(4096).expect("at the cap").cost(SimEntry::Step),
        4096
    );
    assert_eq!(
        with_step(4097).err(),
        Some(SimulationError::OverCost {
            entry: SimEntry::Step,
            cost: 4097,
            cap: 4096
        })
    );
}

#[test]
fn an_event_entry_over_8192_units_is_refused() {
    for event in [
        SimEntry::Init,
        SimEntry::Grab,
        SimEntry::Drag,
        SimEntry::Release,
        SimEntry::Resize,
        SimEntry::Scale,
        SimEntry::Jump,
    ] {
        let with = |units| {
            let mut parts = hand(still(), 1.0);
            let (entry, program) = costing(event, units);
            parts.entries.insert(entry, program);
            checked(parts)
        };
        assert_eq!(with(8192).expect("at the cap").cost(event), 8192);
        assert_eq!(
            with(8193).err(),
            Some(SimulationError::OverCost {
                entry: event,
                cost: 8193,
                cap: 8192
            }),
            "{event:?}"
        );
    }
}

#[test]
fn more_than_1024_slots_are_refused() {
    let mut parts = hand(still(), 1.0);
    parts.i32_slots = 1024 - 72 + 1;
    assert_eq!(
        checked(parts).err(),
        Some(SimulationError::TooManySlots(1025))
    );
}

#[test]
fn the_mesh_names_32_f64_slots_each_way() {
    let mut short = hand(still(), 1.0);
    short.mesh.velocity.pop();
    assert_eq!(
        checked(short).err(),
        Some(SimulationError::MeshPoints {
            position: 32,
            velocity: 31
        })
    );
    let mut out_of_range = hand(still(), 1.0);
    out_of_range.mesh.position[5] = 9000;
    assert_eq!(
        checked(out_of_range).err(),
        Some(SimulationError::MeshSlot(9000))
    );
    let mut not_f64 = hand(still(), 1.0);
    not_f64.mesh.velocity[0] = 72;
    assert_eq!(checked(not_f64).err(), Some(SimulationError::MeshSlot(72)));
}

#[test]
fn the_velocity_unit_is_finite_and_above_0() {
    for unit in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(
            matches!(
                checked(hand(still(), unit)).err(),
                Some(SimulationError::VelocityUnit(_))
            ),
            "{unit}"
        );
    }
    assert!(checked(hand(still(), 1e-9)).is_ok());
}

#[test]
fn the_reach_and_the_settle_time_are_clamped_and_a_reach_must_be_a_number() {
    let with = |reach, settle_ms| {
        let mut parts = hand(still(), 1.0);
        parts.reach = reach;
        parts.settle_ms = settle_ms;
        checked(parts)
    };
    assert_eq!(with(f64::NAN, None).err(), Some(SimulationError::Reach));
    let sim = with(2000.0, Some(5000)).expect("clamped");
    assert_eq!(
        (sim.reach(), sim.settle_ms()),
        (2000.0, 3000),
        "U3 (J-6424): reach up to 2,048 logical px"
    );
    let sim = with(2100.0, None).expect("clamped");
    assert_eq!((sim.reach(), sim.settle_ms()), (2048.0, 3000));
    let sim = with(-5.0, None).expect("clamped");
    assert_eq!((sim.reach(), sim.settle_ms()), (0.0, 3000));
    let sim = with(f64::INFINITY, Some(1500)).expect("clamped");
    assert_eq!((sim.reach(), sim.settle_ms()), (2048.0, 1500));
}

#[test]
fn a_program_koke_ir_refuses_is_refused_with_its_entry() {
    let mut parts = hand(still(), 1.0);
    // The step reads one input more than it names.
    let (entry, mut program) = crate::test_programs::echo(SimEntry::Step);
    program.inputs.pop();
    parts.entries.insert(entry, program);
    assert!(matches!(
        checked(parts).err(),
        Some(SimulationError::Program {
            entry: SimEntry::Step,
            error: IrError::InputCount { .. }
        })
    ));
    // A grab program over another state.
    let mut parts = hand(still(), 1.0);
    let wrong = jelly(4).entries.remove(&SimEntry::Grab).expect("a grab");
    parts.entries.insert(SimEntry::Grab, wrong);
    assert_eq!(
        checked(parts).err(),
        Some(SimulationError::Program {
            entry: SimEntry::Grab,
            error: IrError::SlotMismatch
        })
    );
    // An input named twice.
    let mut parts = hand(still(), 1.0);
    let (entry, mut program) = crate::test_programs::echo(SimEntry::Release);
    program.inputs[1] = SimInput::Symbol(SimSymbol::RestLeft);
    parts.entries.insert(entry, program);
    assert!(matches!(
        checked(parts).err(),
        Some(SimulationError::Program {
            entry: SimEntry::Release,
            error: IrError::DuplicateName(_)
        })
    ));
}
