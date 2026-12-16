// SPDX-License-Identifier: GPL-3.0-or-later
//! E0's done criterion (m7-plan 4.3, CX1-6): KIR1's typed-op semantics as an L0 table test.
//! The cases are data (`testdata/kir1-semantics.txt`), so that the C# reference and the SDK's
//! `IrBuilder` folding run the same ones; the file's head says how to read and run them.

mod support;

use koke_ir::{
    EntrySpec, Fault, Input, Interface, IrError, Phase, Program, Slot, Solver, Stores, Ty,
};
use support::*;

const TABLE: &str = include_str!("../testdata/kir1-semantics.txt");

#[derive(Debug, Clone, Copy)]
enum Value {
    F64(f64),
    I32(i32),
    Bool(bool),
    Bits(i64),
}

impl Value {
    fn parse(text: &str) -> Value {
        let (ty, v) = text
            .split_once(':')
            .unwrap_or_else(|| panic!("no type: {text}"));
        match ty {
            "f64" => Value::F64(v.parse().unwrap_or_else(|_| panic!("f64 {v}"))),
            "i32" => Value::I32(v.parse().unwrap_or_else(|_| panic!("i32 {v}"))),
            "bool" => Value::Bool(match v {
                "0" => false,
                "1" => true,
                _ => panic!("bool {v}"),
            }),
            "bits" => Value::Bits(match v.strip_prefix("0x") {
                Some(hex) => u64::from_str_radix(hex, 16).unwrap() as i64,
                None => v.parse().unwrap(),
            }),
            _ => panic!("type {ty}"),
        }
    }
    fn ty(self) -> u8 {
        match self {
            Value::F64(_) => F64,
            Value::I32(_) => I32,
            Value::Bool(_) => BOOL,
            Value::Bits(_) => unreachable!("only a constant's operand"),
        }
    }
    fn bits(self) -> i64 {
        match self {
            Value::F64(v) => v.to_bits() as i64,
            Value::I32(v) => v as i64,
            Value::Bool(v) => v as i64,
            Value::Bits(b) => b,
        }
    }
    fn register(self) -> f64 {
        match self {
            Value::F64(v) => v,
            Value::I32(v) => v as f64,
            Value::Bool(v) => v as u8 as f64,
            Value::Bits(_) => unreachable!(),
        }
    }
}

struct Case {
    line: usize,
    op: u8,
    ty: u8,
    operands: Vec<Value>,
    expected: Option<Value>,
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    for (n, raw) in TABLE.lines().enumerate() {
        let text = raw.split('#').next().unwrap().trim();
        if text.is_empty() {
            continue;
        }
        let (lhs, rhs) = text
            .split_once('=')
            .unwrap_or_else(|| panic!("line {}: no '='", n + 1));
        let mut words = lhs.split_whitespace();
        let head = words.next().unwrap();
        let (op, ty) = head
            .split_once('.')
            .unwrap_or_else(|| panic!("line {}: {head}", n + 1));
        out.push(Case {
            line: n + 1,
            op: op_by_name(op).unwrap_or_else(|| panic!("line {}: op {op}", n + 1)),
            ty: ty_by_name(ty).unwrap_or_else(|| panic!("line {}: type {ty}", n + 1)),
            operands: words.map(Value::parse).collect(),
            expected: match rhs.trim() {
                "refused" => None,
                v => Some(Value::parse(v)),
            },
        });
    }
    out
}

fn slot_ty(ty: u8) -> Ty {
    match ty {
        F64 => Ty::F64,
        I32 => Ty::I32,
        _ => Ty::Bool,
    }
}

/// Builds the case's program: operands as constants (`runtime` false) or as inputs and
/// loads; an i32 divisor is a constant either way. Slot 0 takes the result.
fn build(case: &Case, runtime: bool) -> (Vec<u8>, Vec<Ty>, usize, Vec<f64>, Vec<f64>) {
    let mut k = Kir::default();
    k.slots.push(case.ty);
    let mut inputs = Vec::new();
    let mut state = vec![0.0];
    let mut regs = Vec::new();
    let mut code = Code::default();
    for (at, v) in case.operands.iter().enumerate() {
        let divisor = at == 1 && case.ty == I32 && (case.op == DIV || case.op == REM);
        let r = match v {
            Value::Bits(b) => {
                let c = k.bits(*b);
                code.konst(case.ty, c)
            }
            _ if !runtime || divisor => {
                let c = k.bits(v.bits());
                code.konst(v.ty(), c)
            }
            Value::F64(x) => {
                inputs.push(*x);
                code.input((inputs.len() - 1) as u16)
            }
            _ => {
                k.slots.push(v.ty());
                state.push(v.register());
                code.load(v.ty(), (k.slots.len() - 1) as u16)
            }
        };
        regs.push(r);
    }
    let result = if case.op == CONST {
        regs[0]
    } else {
        let r = |i: usize| regs.get(i).copied().unwrap_or(0);
        code.op(case.op, case.ty, r(0), r(1), r(2))
    };
    code.store(case.ty, 0, result);
    code.name = "case".into();
    k.inputs = inputs.len() as u16;
    k.entries.push(code);
    let slots = k.slots.iter().map(|&t| slot_ty(t)).collect();
    (k.bytes(), slots, inputs.len(), state, inputs)
}

fn interface(slots: &[Ty], inputs: usize, watched: bool) -> Interface {
    let entry = EntrySpec::new("case", Phase::Frame, Stores::AnySlot, u32::MAX);
    Interface::new(
        (0..inputs)
            .map(|i| Input::frame(&format!("in{i}")))
            .collect(),
        slots
            .iter()
            .enumerate()
            .map(|(i, &t)| Slot::new(&format!("s{i}"), t))
            .collect(),
        vec![if watched {
            entry
        } else {
            entry.without_finite_watch()
        }],
    )
    .unwrap()
}

fn same(expected: Value, got: f64) -> bool {
    match expected {
        Value::F64(e) if e.is_nan() => got.is_nan(),
        Value::F64(e) => e.to_bits() == got.to_bits(),
        other => other.register().to_bits() == got.to_bits(),
    }
}

#[test]
fn every_case_of_the_semantics_table_holds_on_constants_and_on_runtime_values() {
    let cases = cases();
    let mut solver = Solver::default();
    let mut failures = Vec::new();
    for case in &cases {
        let modes: &[bool] = if case.op == CONST {
            &[false]
        } else {
            &[false, true]
        };
        for &runtime in modes {
            let (bytes, slots, inputs, state0, input_values) = build(case, runtime);
            for watched in [false, true] {
                let checked = Program::check(&bytes, &interface(&slots, inputs, watched));
                let at = format!(
                    "line {} ({}, {})",
                    case.line,
                    if runtime { "runtime" } else { "constants" },
                    if watched { "watched" } else { "carried" }
                );
                let expected = match (case.expected, checked) {
                    (None, Err(IrError::Instruction { .. })) => continue,
                    (None, other) => {
                        failures.push(format!("{at}: not refused: {:?}", other.map(|_| ())));
                        continue;
                    }
                    (Some(_), Err(e)) => {
                        failures.push(format!("{at}: refused: {e}"));
                        continue;
                    }
                    (Some(v), Ok(p)) => (v, p),
                };
                let (want, program) = expected;
                let mut state = state0.clone();
                let ran = solver.run(
                    &program,
                    program.entry("case").unwrap(),
                    &mut state,
                    &input_values,
                );
                let non_finite = matches!(want, Value::F64(v) if !v.is_finite());
                match ran {
                    Err(Fault::NonFinite { slot: 0 }) if watched && non_finite => {
                        if state != state0 {
                            failures.push(format!("{at}: a faulted run wrote the state"));
                        }
                    }
                    Ok(()) if !(watched && non_finite) => {
                        if !same(want, state[0]) {
                            failures.push(format!("{at}: got {:?}, want {want:?}", state[0]));
                        }
                    }
                    other => failures.push(format!("{at}: ran {other:?}")),
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases fail:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

#[test]
fn the_table_covers_every_op() {
    let cases = cases();
    let names = [
        "const",
        "add",
        "sub",
        "mul",
        "div",
        "neg",
        "rem",
        "lt",
        "le",
        "eq",
        "ne",
        "and",
        "or",
        "not",
        "select",
        "sqrt",
        "hypot",
        "abs",
        "min",
        "max",
        "floor",
        "sin",
        "cos",
        "exp",
        "tan",
        "atan2",
        "round_even",
        "round_away",
        "rem_euclid",
        "clamp",
        "i2f",
    ];
    for name in names {
        let op = op_by_name(name).unwrap();
        assert!(cases.iter().any(|c| c.op == op), "no case for {name}");
    }
    // Every row of m7-plan 4.3's typed table has cases: i32 wrapping, constant division and
    // its refusals, exact i32 -> f64, IEEE compares, the taken side of a select, NaN, signed
    // zeros and infinities, .NET's Min and Max, the subnormal flush, the two roundings.
    assert!(cases.iter().filter(|c| c.expected.is_none()).count() >= 4);
}
