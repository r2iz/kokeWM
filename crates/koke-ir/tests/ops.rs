// SPDX-License-Identifier: GPL-3.0-or-later
//! The shared op table (`data/kir1-ops.txt`): the reader takes exactly its ops and types, reads
//! exactly its operand fields, and weighs each instruction as it says, so that the C# SDK (which
//! reads the same file for its `IrBuilder`'s codes and its weighted cost) agrees with koke-ir.

mod support;

use koke_ir::{EntrySpec, Input, Interface, IrError, Phase, Problem, Program, Slot, Stores, Ty};
use support::*;

const TABLE: &str = include_str!("../data/kir1-ops.txt");

struct Row {
    mnemonic: &'static str,
    code: u8,
    operands: usize,
    weights: Vec<(u8, u64)>,
}

fn rows() -> Vec<Row> {
    TABLE
        .lines()
        .map(|line| line.split('#').next().unwrap().trim())
        .filter(|line| !line.is_empty())
        .map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let [mnemonic, code, operands, weights @ ..] = &words[..] else {
                panic!("a row: {line}");
            };
            Row {
                mnemonic,
                code: code.parse().unwrap_or_else(|_| panic!("a code: {line}")),
                operands: operands
                    .parse()
                    .unwrap_or_else(|_| panic!("operands: {line}")),
                weights: weights
                    .iter()
                    .map(|pair| {
                        let (ty, weight) = pair.split_once(':').expect("type:weight");
                        (
                            ty_by_name(ty).unwrap_or_else(|| panic!("a type: {line}")),
                            weight.parse().expect("a weight"),
                        )
                    })
                    .collect(),
            }
        })
        .collect()
}

fn interface() -> Interface {
    Interface::new(
        vec![Input::frame("x")],
        vec![Slot::new("out", Ty::F64)],
        vec![EntrySpec::new("e", Phase::Frame, Stores::AnySlot, u32::MAX)],
    )
    .unwrap()
}

/// What the reader says of an entry whose only instruction is `[op, ty, a, b, c]`.
fn alone(ins: [u16; 5]) -> Result<(), Problem> {
    let mut k = Kir {
        slots: vec![F64],
        inputs: 1,
        ..Kir::default()
    };
    k.entry("e").ins.push(ins);
    match Program::check(&k.bytes(), &interface()) {
        Ok(_) => Ok(()),
        Err(IrError::Instruction { problem, .. }) => Err(problem),
        Err(other) => panic!("{ins:?}: {other}"),
    }
}

#[test]
fn the_table_names_each_op_and_code_once_as_the_semantics_table_does() {
    let rows = rows();
    for (i, row) in rows.iter().enumerate() {
        assert!(
            rows[..i]
                .iter()
                .all(|r| r.mnemonic != row.mnemonic && r.code != row.code),
            "{} twice",
            row.mnemonic
        );
        assert_eq!(op_by_name(row.mnemonic), Some(row.code), "{}", row.mnemonic);
        assert!((1..=3).contains(&row.operands), "{}", row.mnemonic);
        assert!(!row.weights.is_empty(), "{}", row.mnemonic);
    }
    assert!(rows.len() >= 34);
}

#[test]
fn the_reader_knows_exactly_the_tables_ops_and_types() {
    let rows = rows();
    for code in 0..=u8::MAX {
        for ty in 0..=3u8 {
            let listed = rows
                .iter()
                .any(|r| r.code == code && r.weights.iter().any(|&(t, _)| t == ty));
            let unknown = matches!(
                alone([code.into(), ty.into(), 0, 0, 0]),
                Err(Problem::UnknownOp { .. })
            );
            assert_eq!(listed, !unknown, "op {code} type {ty}");
        }
    }
}

#[test]
fn the_reader_reads_exactly_the_tables_operand_fields() {
    for row in rows() {
        for &(ty, _) in &row.weights {
            let mut ins = [row.code.into(), ty.into(), 0, 0, 0];
            if row.operands < 3 {
                ins[2 + row.operands] = 1;
                assert_eq!(
                    alone(ins),
                    Err(Problem::UnusedOperand),
                    "{} {ty}",
                    row.mnemonic
                );
                ins[2 + row.operands] = 0;
            }
            ins[1 + row.operands] = 1;
            assert_ne!(
                alone(ins),
                Err(Problem::UnusedOperand),
                "{} {ty}",
                row.mnemonic
            );
        }
    }
}

/// The cost of one instruction of `op` with type `ty` (a valid entry around it, less what the
/// entry adds: its operands' instructions and the store, each one unit).
fn cost_of(mnemonic: &str, op: u8, ty: u8) -> u64 {
    let mut k = Kir {
        slots: vec![if op == STORE || op == LOAD { ty } else { F64 }],
        inputs: 1,
        ..Kir::default()
    };
    let three = k.bits(3);
    let one = k.bits(1);
    let mut e = Code {
        name: "e".into(),
        ins: Vec::new(),
    };
    let operand = |e: &mut Code, t: u8| match t {
        F64 => e.input(0),
        I32 => e.konst(I32, three),
        _ => e.konst(BOOL, one),
    };
    let value = match mnemonic {
        "const" => e.konst(ty, if ty == BOOL { one } else { three }),
        "load" => e.load(ty, 0),
        "input" => e.input(0),
        "store" => {
            let v = operand(&mut e, ty);
            e.store(ty, 0, v);
            k.entries.push(e);
            return total(&k, ty) - 1;
        }
        "lt" | "le" | "eq" | "ne" => {
            let (a, b) = (operand(&mut e, F64), operand(&mut e, F64));
            e.bin(op, ty, a, b)
        }
        "and" | "or" => {
            let (a, b) = (operand(&mut e, BOOL), operand(&mut e, BOOL));
            e.bin(op, ty, a, b)
        }
        "not" => {
            let a = operand(&mut e, BOOL);
            e.un(op, ty, a)
        }
        "select" => {
            let (c, a, b) = (
                operand(&mut e, BOOL),
                operand(&mut e, ty),
                operand(&mut e, ty),
            );
            e.op(op, ty, c, a, b)
        }
        "i2f" => {
            let a = operand(&mut e, I32);
            e.un(op, ty, a)
        }
        _ => {
            let row = rows().into_iter().find(|r| r.code == op).unwrap();
            let regs: Vec<u16> = (0..row.operands).map(|_| operand(&mut e, ty)).collect();
            let r = |i: usize| regs.get(i).copied().unwrap_or(0);
            e.op(op, ty, r(0), r(1), r(2))
        }
    };
    let reads = e.ins.len() as u64 - 1;
    let stored_ty = k.slots[0];
    let stored = if ty == stored_ty {
        value
    } else if ty == I32 {
        e.un(I2F, F64, value)
    } else {
        let (one, zero) = (k.f(1.0), k.f(0.0));
        let (one, zero) = (e.konst(F64, one), e.konst(F64, zero));
        e.op(SELECT, F64, value, one, zero)
    };
    let conversion = e.ins.len() as u64 - reads - 1;
    e.store(stored_ty, 0, stored);
    k.entries.push(e);
    total(&k, stored_ty) - reads - conversion - 1
}

fn total(k: &Kir, slot_ty: u8) -> u64 {
    let ty = match slot_ty {
        F64 => Ty::F64,
        I32 => Ty::I32,
        _ => Ty::Bool,
    };
    let interface = Interface::new(
        vec![Input::frame("x")],
        vec![Slot::new("out", ty)],
        vec![EntrySpec::new("e", Phase::Frame, Stores::AnySlot, u32::MAX)],
    )
    .unwrap();
    let program = Program::check(&k.bytes(), &interface).unwrap_or_else(|e| panic!("{e}"));
    program.cost(program.entry("e").unwrap())
}

#[test]
fn every_instruction_weighs_what_the_table_says() {
    for row in rows() {
        for &(ty, weight) in &row.weights {
            assert_eq!(
                cost_of(row.mnemonic, row.code, ty),
                weight,
                "{} {ty}",
                row.mnemonic
            );
        }
    }
}
