// SPDX-License-Identifier: GPL-3.0-or-later
//! The weights of the cost (docs/research/evidence/m7-e0/: measured in release by
//! `examples/cost_weights.rs`; one unit is about one f64 add of the solver).

mod support;

use koke_ir::{EntrySpec, Input, Interface, Phase, Program, Slot, Stores, Ty};
use support::*;

/// The weight of one instruction of `op` with type `ty` whose operands are `operands`.
fn weight(op: u8, ty: u8, operands: &[u8]) -> u64 {
    let mut k = Kir {
        slots: vec![if op == LT || op == EQ || op == AND || op == NOT {
            BOOL
        } else {
            ty
        }],
        inputs: 1,
        ..Kir::default()
    };
    let three = k.bits(3);
    let e = k.entry("e");
    let regs: Vec<u16> = operands
        .iter()
        .map(|&t| match t {
            F64 => e.input(0),
            I32 => e.konst(I32, three),
            _ => {
                let x = e.input(0);
                e.bin(LT, BOOL, x, x)
            }
        })
        .collect();
    let r = |i: usize| regs.get(i).copied().unwrap_or(0);
    let v = e.op(op, ty, r(0), r(1), r(2));
    let slot_ty = k.slots[0];
    k.entries[0].store(slot_ty, 0, v);
    let reads = k.entries[0].ins.len() as u64 - 2;
    let interface = Interface::new(
        vec![Input::frame("x")],
        vec![Slot::new(
            "out",
            match slot_ty {
                F64 => Ty::F64,
                I32 => Ty::I32,
                _ => Ty::Bool,
            },
        )],
        vec![EntrySpec::new(
            "e",
            Phase::Frame,
            Stores::EverySlot,
            u32::MAX,
        )],
    )
    .unwrap();
    let program = Program::check(&k.bytes(), &interface).unwrap();
    // The reads (and an lt per bool operand) and the store weigh one each.
    program.cost(program.entry("e").unwrap()) - reads - 1
}

/// Every (op, type) weight of `data/kir1-ops.txt` pinned by its value (T3-8: the table and the
/// match read the same source; only a pin here catches a change to both); `const`, `load`,
/// `input` and `store` in [`const_load_input_and_store_weigh_one`] and
/// [`const_load_and_store_of_every_type_weigh_one`].
#[test]
fn every_op_weighs_its_measured_worst_in_add_units() {
    let f = &[F64][..];
    let ff = &[F64, F64][..];
    let ii = &[I32, I32][..];
    for (name, op, ty, operands, units) in [
        ("add", ADD, F64, ff, 1),
        ("sub", SUB, F64, ff, 1),
        ("mul", MUL, F64, ff, 1),
        ("neg", NEG, F64, f, 1),
        ("abs", ABS, F64, f, 1),
        ("lt", LT, BOOL, ff, 1),
        ("le", LE, BOOL, ff, 1),
        ("eq", EQ, BOOL, ff, 1),
        ("ne", NE, BOOL, ff, 1),
        ("i32 lt", LT, BOOL, ii, 1),
        ("i32 eq", EQ, BOOL, ii, 1),
        ("and", AND, BOOL, &[BOOL, BOOL][..], 1),
        ("or", OR, BOOL, &[BOOL, BOOL][..], 1),
        ("not", NOT, BOOL, &[BOOL][..], 1),
        ("select", SELECT, F64, &[BOOL, F64, F64][..], 1),
        ("i32 select", SELECT, I32, &[BOOL, I32, I32][..], 1),
        ("bool select", SELECT, BOOL, &[BOOL, BOOL, BOOL][..], 1),
        ("clamp", CLAMP, F64, &[F64, F64, F64][..], 1),
        ("i2f", I2F, F64, &[I32][..], 1),
        ("div", DIV, F64, ff, 2),
        ("min", MIN, F64, ff, 2),
        ("max", MAX, F64, ff, 2),
        ("floor", FLOOR, F64, f, 2),
        ("round_even", ROUND_EVEN, F64, f, 2),
        ("sqrt", SQRT, F64, f, 3),
        ("round_away", ROUND_AWAY, F64, f, 3),
        ("i32 add", ADD, I32, ii, 3),
        ("i32 sub", SUB, I32, ii, 3),
        ("i32 mul", MUL, I32, ii, 3),
        ("i32 neg", NEG, I32, &[I32][..], 3),
        ("i32 div", DIV, I32, ii, 5),
        ("i32 rem", REM, I32, ii, 6),
        ("hypot", HYPOT, F64, ff, 12),
        ("exp", EXP, F64, f, 21),
        ("atan2", ATAN2, F64, ff, 23),
        ("rem_euclid", REM_EUCLID, F64, ff, 34),
        ("sin", SIN, F64, f, 56),
        ("cos", COS, F64, f, 56),
        ("tan", TAN, F64, f, 56),
    ] {
        assert_eq!(weight(op, ty, operands), units, "{name}");
    }
}

#[test]
fn const_load_input_and_store_weigh_one() {
    let mut k = Kir {
        slots: vec![F64, F64],
        inputs: 1,
        ..Kir::default()
    };
    let c = k.f(1.0);
    let e = k.entry("e");
    let a = e.konst(F64, c);
    let b = e.load(F64, 0);
    let x = e.input(0);
    e.store(F64, 0, a);
    e.store(F64, 1, b);
    let _ = x;
    let interface = Interface::new(
        vec![Input::frame("x")],
        vec![Slot::new("a", Ty::F64), Slot::new("b", Ty::F64)],
        vec![EntrySpec::new("e", Phase::Frame, Stores::AnySlot, u32::MAX)],
    )
    .unwrap();
    let program = Program::check(&k.bytes(), &interface).unwrap();
    assert_eq!(program.cost(program.entry("e").unwrap()), 5);
}

/// T3-8: `const`, `load` and `store` of i32 and bool weigh one, as of f64.
#[test]
fn const_load_and_store_of_every_type_weigh_one() {
    for (ty, slot) in [(I32, Ty::I32), (BOOL, Ty::Bool)] {
        let mut k = Kir {
            slots: vec![ty, ty],
            inputs: 1,
            ..Kir::default()
        };
        let one = k.bits(1);
        let e = k.entry("e");
        let a = e.konst(ty, one);
        let b = e.load(ty, 0);
        e.store(ty, 0, a);
        e.store(ty, 1, b);
        let interface = Interface::new(
            vec![Input::frame("x")],
            vec![Slot::new("a", slot), Slot::new("b", slot)],
            vec![EntrySpec::new("e", Phase::Frame, Stores::AnySlot, u32::MAX)],
        )
        .unwrap();
        let program = Program::check(&k.bytes(), &interface).unwrap();
        assert_eq!(program.cost(program.entry("e").unwrap()), 4, "{ty}");
    }
}
