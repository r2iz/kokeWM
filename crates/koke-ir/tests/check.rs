// SPDX-License-Identifier: GPL-3.0-or-later
//! The reading and the check of KIR1 against an interface (m7-plan 4.3's check list).

mod support;

use koke_ir::{EntrySpec, Input, Interface, IrError, Phase, Problem, Program, Slot, Stores, Ty};
use support::*;

/// An effect's frame program: one per-frame input, one start-class input, two outputs.
fn frame_interface(cap: u32) -> Interface {
    Interface::new(
        vec![Input::frame("time"), Input::start("rest.left")],
        vec![Slot::new("alpha", Ty::F64), Slot::new("left", Ty::F64)],
        vec![EntrySpec::new(
            "frame",
            Phase::Frame,
            Stores::EverySlot,
            cap,
        )],
    )
    .unwrap()
}

fn frame_program() -> Kir {
    let mut k = Kir {
        slots: vec![F64, F64],
        inputs: 2,
        ..Kir::default()
    };
    let half = k.f(0.5);
    let e = k.entry("frame");
    let t = e.input(0);
    let l = e.input(1);
    let h = e.konst(F64, half);
    let a = e.bin(MUL, F64, t, h);
    let x = e.bin(ADD, F64, l, a);
    e.store(F64, 0, a);
    e.store(F64, 1, x);
    k
}

fn problem(result: Result<Program, IrError>) -> Problem {
    match result {
        Err(IrError::Instruction { problem, .. }) => problem,
        other => panic!("not an instruction's problem: {:?}", other.map(|_| ())),
    }
}

#[test]
fn a_well_formed_program_checks_and_reports_its_cost() {
    let program = Program::check(&frame_program().bytes(), &frame_interface(4096)).unwrap();
    let frame = program.entry("frame").unwrap();
    // 3 reads, a mul, an add, 2 stores: one unit each.
    assert_eq!(program.cost(frame), 7);
    assert_eq!(program.slots(), &[Ty::F64, Ty::F64]);
    assert_eq!(program.inputs(), 2);
    assert!(program.entry("start").is_none());
}

#[test]
fn the_reader_refuses_a_wrong_magic_a_short_program_and_trailing_bytes() {
    let good = frame_program().bytes();
    let i = frame_interface(4096);
    let mut magic = good.clone();
    magic[3] = b'2';
    assert_eq!(Program::check(&magic, &i).unwrap_err(), IrError::NotKir1);
    for cut in [0, 3, 4, 7, 20, good.len() - 1] {
        assert_eq!(
            Program::check(&good[..cut], &i).unwrap_err(),
            IrError::Truncated,
            "{cut}"
        );
    }
    let mut long = good.clone();
    long.extend([0, 0]);
    assert_eq!(
        Program::check(&long, &i).unwrap_err(),
        IrError::TrailingBytes(2)
    );
}

#[test]
fn the_reader_refuses_an_unknown_slot_type_and_a_bad_entry_name() {
    let i = frame_interface(4096);
    let mut k = frame_program();
    k.slots[1] = 3;
    assert_eq!(
        Program::check(&k.bytes(), &i).unwrap_err(),
        IrError::UnknownSlotType { slot: 1, code: 3 }
    );
    let mut k = frame_program();
    k.entries[0].name = String::new();
    assert_eq!(
        Program::check(&k.bytes(), &i).unwrap_err(),
        IrError::BadEntryName
    );
    let mut bytes = frame_program().bytes();
    let at = bytes.windows(5).position(|w| w == b"frame").unwrap();
    bytes[at] = 0xff;
    assert_eq!(
        Program::check(&bytes, &i).unwrap_err(),
        IrError::BadEntryName
    );
}

#[test]
fn the_program_must_have_the_interfaces_slots_and_inputs() {
    let i = frame_interface(4096);
    let mut k = frame_program();
    k.slots[1] = I32;
    assert_eq!(
        Program::check(&k.bytes(), &i).unwrap_err(),
        IrError::SlotMismatch
    );
    let mut k = frame_program();
    k.slots.push(F64);
    assert_eq!(
        Program::check(&k.bytes(), &i).unwrap_err(),
        IrError::SlotMismatch
    );
    let mut k = frame_program();
    k.inputs = 3;
    assert_eq!(
        Program::check(&k.bytes(), &i).unwrap_err(),
        IrError::InputCount {
            expected: 2,
            found: 3
        }
    );
}

#[test]
fn unknown_ops_and_types_are_refused() {
    let i = frame_interface(4096);
    for (op, ty) in [
        (9, F64),
        (71, F64),
        (255, F64),
        (ADD, BOOL),
        (SIN, I32),
        (REM, F64),
        (AND, F64),
        (I2F, I32),
        (ADD, 3),
    ] {
        let mut k = frame_program();
        k.entries[0].ins[3] = [op as u16, ty as u16, 0, 2, 0];
        assert_eq!(
            problem(Program::check(&k.bytes(), &i)),
            Problem::UnknownOp { op, ty },
            "op {op} ty {ty}"
        );
    }
}

#[test]
fn operands_must_be_earlier_values_of_the_right_type() {
    let i = frame_interface(4096);
    // Itself, a later one, one past the end.
    for bad in [3, 4, 400] {
        let mut k = frame_program();
        k.entries[0].ins[3] = [MUL as u16, F64 as u16, 0, bad, 0];
        assert_eq!(
            problem(Program::check(&k.bytes(), &i)),
            Problem::NotEarlier(bad)
        );
    }
    // A store is no value.
    let mut k = frame_program();
    k.entries[0].ins[6] = [STORE as u16, F64 as u16, 1, 5, 0];
    assert_eq!(
        problem(Program::check(&k.bytes(), &i)),
        Problem::NotEarlier(5)
    );
    // An i32 operand of an f64 add.
    let mut k = frame_program();
    let one = k.bits(1);
    let e = &mut k.entries[0];
    e.ins.insert(0, [CONST as u16, I32 as u16, one, 0, 0]);
    e.ins[4] = [MUL as u16, F64 as u16, 0, 3, 0];
    e.ins[5] = [ADD as u16, F64 as u16, 2, 4, 0];
    e.ins[6] = [STORE as u16, F64 as u16, 0, 4, 0];
    e.ins[7] = [STORE as u16, F64 as u16, 1, 5, 0];
    assert_eq!(
        problem(Program::check(&k.bytes(), &i)),
        Problem::OperandType
    );
}

#[test]
fn an_unused_operand_must_be_zero() {
    let i = frame_interface(4096);
    for (at, field) in [(0, 3), (0, 4), (3, 4), (5, 4)] {
        let mut k = frame_program();
        k.entries[0].ins[at][field] = 1;
        assert_eq!(
            problem(Program::check(&k.bytes(), &i)),
            Problem::UnusedOperand,
            "{at}/{field}"
        );
    }
}

#[test]
fn reads_must_be_in_range() {
    let i = frame_interface(4096);
    let mut k = frame_program();
    k.entries[0].ins[2] = [CONST as u16, F64 as u16, 9, 0, 0];
    assert_eq!(
        problem(Program::check(&k.bytes(), &i)),
        Problem::ConstIndex(9)
    );
    let mut k = frame_program();
    k.entries[0].ins[1] = [INPUT as u16, F64 as u16, 2, 0, 0];
    assert_eq!(
        problem(Program::check(&k.bytes(), &i)),
        Problem::InputIndex(2)
    );
    let mut k = frame_program();
    k.entries[0].ins[1] = [INPUT as u16, I32 as u16, 1, 0, 0];
    assert_eq!(
        problem(Program::check(&k.bytes(), &i)),
        Problem::UnknownOp { op: INPUT, ty: I32 }
    );
}

#[test]
fn constants_must_be_values_of_their_type() {
    let i = frame_interface(4096);
    for (ty, bits, ok) in [
        (I32, i32::MAX as i64, true),
        (I32, i32::MIN as i64, true),
        (I32, i32::MAX as i64 + 1, false),
        (I32, i32::MIN as i64 - 1, false),
        (BOOL, 0, true),
        (BOOL, 1, true),
        (BOOL, 2, false),
        (BOOL, -1, false),
        (F64, f64::NAN.to_bits() as i64, true),
        (F64, -1, true),
    ] {
        let mut k = frame_program();
        let c = k.bits(bits);
        k.entries[0]
            .ins
            .insert(0, [CONST as u16, ty as u16, c, 0, 0]);
        // Shift the operands of the rest by one.
        for ins in &mut k.entries[0].ins[1..] {
            match ins[0] as u8 {
                MUL | ADD => {
                    ins[2] += 1;
                    ins[3] += 1;
                }
                STORE => ins[3] += 1,
                _ => {}
            }
        }
        let result = Program::check(&k.bytes(), &i);
        if ok {
            result.unwrap();
        } else {
            assert_eq!(problem(result), Problem::ConstValue(c), "{ty} {bits}");
        }
    }
}

#[test]
fn stores_come_last_once_per_slot_with_the_slots_type() {
    let i = frame_interface(4096);
    let mut k = frame_program();
    let e = &mut k.entries[0];
    e.ins.swap(4, 5);
    e.ins[4] = [STORE as u16, F64 as u16, 0, 3, 0];
    e.ins[5] = [ADD as u16, F64 as u16, 1, 3, 0];
    e.ins[6] = [STORE as u16, F64 as u16, 1, 5, 0];
    assert_eq!(problem(Program::check(&k.bytes(), &i)), Problem::AfterStore);
    let mut k = frame_program();
    k.entries[0].ins[6] = [STORE as u16, F64 as u16, 0, 4, 0];
    assert_eq!(
        problem(Program::check(&k.bytes(), &i)),
        Problem::StoredTwice(0)
    );
    let mut k = frame_program();
    k.entries[0].ins[6] = [STORE as u16, F64 as u16, 2, 4, 0];
    assert_eq!(
        problem(Program::check(&k.bytes(), &i)),
        Problem::SlotIndex(2)
    );
    let mut k = frame_program();
    k.entries[0].ins[6] = [STORE as u16, I32 as u16, 1, 4, 0];
    assert_eq!(
        problem(Program::check(&k.bytes(), &i)),
        Problem::SlotType(1)
    );
}

#[test]
fn an_output_entry_stores_every_slot_and_loads_none() {
    let i = frame_interface(4096);
    let mut k = frame_program();
    k.entries[0].ins.pop();
    assert_eq!(
        Program::check(&k.bytes(), &i).unwrap_err(),
        IrError::MissingStore {
            entry: "frame".into(),
            slot: "left".into()
        }
    );
    let mut k = frame_program();
    k.entries[0].ins[0] = [LOAD as u16, F64 as u16, 0, 0, 0];
    assert_eq!(
        problem(Program::check(&k.bytes(), &i)),
        Problem::LoadInOutputEntry
    );
}

/// A simulation-like program: state slots, a required and an optional entry.
fn state_interface() -> Interface {
    Interface::new(
        vec![Input::frame("dt")],
        vec![
            Slot::new("x", Ty::F64),
            Slot::new("n", Ty::I32),
            Slot::new("held", Ty::Bool),
        ],
        vec![
            EntrySpec::new("step", Phase::Frame, Stores::AnySlot, 4096),
            EntrySpec::new("grab", Phase::Frame, Stores::AnySlot, 8192).optional(),
        ],
    )
    .unwrap()
}

fn state_program() -> Kir {
    let mut k = Kir {
        slots: vec![F64, I32, BOOL],
        inputs: 1,
        ..Kir::default()
    };
    let one = k.bits(1);
    let e = k.entry("step");
    let x = e.load(F64, 0);
    let dt = e.input(0);
    let nx = e.bin(ADD, F64, x, dt);
    let n = e.load(I32, 1);
    let c = e.konst(I32, one);
    let nn = e.bin(ADD, I32, n, c);
    e.store(F64, 0, nx);
    e.store(I32, 1, nn);
    k
}

#[test]
fn a_state_entry_may_load_and_store_some_slots() {
    let program = Program::check(&state_program().bytes(), &state_interface()).unwrap();
    assert!(program.entry("step").is_some());
    assert!(program.entry("grab").is_none());
}

#[test]
fn entries_must_be_the_interfaces_once_each_and_the_required_ones_there() {
    let i = state_interface();
    let mut k = state_program();
    k.entries[0].name = "jump".into();
    assert_eq!(
        Program::check(&k.bytes(), &i).unwrap_err(),
        IrError::UnknownEntry("jump".into())
    );
    let mut k = state_program();
    k.entries.push(k.entries[0].clone());
    assert_eq!(
        Program::check(&k.bytes(), &i).unwrap_err(),
        IrError::DuplicateEntry("step".into())
    );
    let mut k = state_program();
    k.entries[0].name = "grab".into();
    assert_eq!(
        Program::check(&k.bytes(), &i).unwrap_err(),
        IrError::MissingEntry("step".into())
    );
}

/// One program with a start entry and a frame entry over shared slots (`seed` is stored
/// by the start entry only, `phase` by the frame entry).
fn phased(start_reads: impl FnOnce(&mut Code)) -> (Kir, Interface) {
    let interface = Interface::new(
        vec![Input::start("from"), Input::frame("time")],
        vec![Slot::new("seed", Ty::F64), Slot::new("phase", Ty::F64)],
        vec![
            EntrySpec::new("start", Phase::Start, Stores::AnySlot, 4096),
            EntrySpec::new("frame", Phase::Frame, Stores::AnySlot, 4096),
        ],
    )
    .unwrap();
    let mut k = Kir {
        slots: vec![F64, F64],
        inputs: 2,
        ..Kir::default()
    };
    start_reads(k.entry("start"));
    let f = k.entry("frame");
    let s = f.load(F64, 0);
    let t = f.input(1);
    let p = f.bin(ADD, F64, s, t);
    f.store(F64, 1, p);
    (k, interface)
}

#[test]
fn start_outputs_never_depend_on_per_frame_values() {
    // Reading a start-class input and a slot no frame entry stores is fine.
    let (k, i) = phased(|e| {
        let a = e.input(0);
        let s = e.load(F64, 0);
        let v = e.bin(ADD, F64, a, s);
        e.store(F64, 0, v);
    });
    Program::check(&k.bytes(), &i).unwrap();
    // A per-frame input.
    let (k, i) = phased(|e| {
        let a = e.input(0);
        let t = e.input(1);
        let v = e.bin(ADD, F64, a, t);
        e.store(F64, 0, v);
    });
    assert_eq!(
        problem(Program::check(&k.bytes(), &i)),
        Problem::StartReadsFrame
    );
    // A slot the frame entry stores: what the last frame left there.
    let (k, i) = phased(|e| {
        let p = e.load(F64, 1);
        e.store(F64, 0, p);
    });
    assert_eq!(
        problem(Program::check(&k.bytes(), &i)),
        Problem::StartReadsFrame
    );
}

#[test]
fn an_i32_division_takes_a_constant_divisor_other_than_0_and_minus_1() {
    for (op, divisor, expect) in [
        (DIV, 3, None),
        (DIV, -3, None),
        (REM, 7, None),
        (DIV, 0, Some(Problem::DivisorRefused(0))),
        (DIV, -1, Some(Problem::DivisorRefused(-1))),
        (REM, 0, Some(Problem::DivisorRefused(0))),
        (REM, -1, Some(Problem::DivisorRefused(-1))),
    ] {
        let mut k = state_program();
        let d = k.bits(divisor);
        let e = &mut k.entries[0];
        // n / d stored into n.
        e.ins.truncate(6);
        e.ins[4] = [CONST as u16, I32 as u16, d, 0, 0];
        e.ins[5] = [op as u16, I32 as u16, 3, 4, 0];
        e.store(F64, 0, 2);
        e.store(I32, 1, 5);
        let result = Program::check(&k.bytes(), &state_interface());
        match expect {
            None => {
                result.unwrap();
            }
            Some(p) => assert_eq!(problem(result), p, "{op} {divisor}"),
        }
    }
    // A divisor loaded from the state.
    let mut k = state_program();
    let e = &mut k.entries[0];
    e.ins[5] = [DIV as u16, I32 as u16, 3, 3, 0];
    assert_eq!(
        problem(Program::check(&k.bytes(), &state_interface())),
        Problem::DivisorNotConstant
    );
}

#[test]
fn the_weighted_cost_is_bounded_by_the_entrys_cap() {
    // frame_program costs 7 units.
    Program::check(&frame_program().bytes(), &frame_interface(7)).unwrap();
    assert_eq!(
        Program::check(&frame_program().bytes(), &frame_interface(6)).unwrap_err(),
        IrError::OverCost {
            entry: "frame".into(),
            cost: 7,
            cap: 6
        }
    );
}

#[test]
fn the_interface_refuses_names_used_twice_or_shared_between_inputs_and_slots() {
    let dup = |inputs: Vec<Input>, slots: Vec<Slot>, entries: Vec<EntrySpec>| {
        Interface::new(inputs, slots, entries).unwrap_err()
    };
    let e = || vec![EntrySpec::new("frame", Phase::Frame, Stores::EverySlot, 1)];
    assert_eq!(
        dup(vec![Input::frame("a"), Input::start("a")], vec![], e()),
        IrError::DuplicateName("a".into())
    );
    assert_eq!(
        dup(
            vec![],
            vec![Slot::new("b", Ty::F64), Slot::new("b", Ty::I32)],
            e()
        ),
        IrError::DuplicateName("b".into())
    );
    assert_eq!(
        dup(vec![Input::frame("c")], vec![Slot::new("c", Ty::F64)], e()),
        IrError::DuplicateName("c".into())
    );
    let mut twice = e();
    twice.extend(e());
    assert_eq!(
        dup(vec![], vec![], twice),
        IrError::DuplicateName("frame".into())
    );
    assert_eq!(
        dup(vec![Input::frame("")], vec![], e()),
        IrError::BadName(String::new())
    );
    let long = "x".repeat(256);
    assert_eq!(
        dup(
            vec![],
            vec![],
            vec![EntrySpec::new(&long, Phase::Frame, Stores::AnySlot, 1)]
        ),
        IrError::BadName(long)
    );
}
