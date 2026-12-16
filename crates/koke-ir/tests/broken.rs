// SPDX-License-Identifier: GPL-3.0-or-later
//! Broken input (m7-plan 7's "壊れた入力"; 4.3: kokeWM never trusts the policy's KIR1): bytes
//! that are not a valid program, at random or a valid program's bytes changed, cut or added
//! to, never make the check panic; a program the check takes costs at most its entry's cap
//! (the step budget) and runs without a panic.

mod support;

use koke_ir::{EntrySpec, Input, Interface, Phase, Program, Slot, Solver, Stores, Ty};
use proptest::prelude::*;
use support::*;

/// The step entry's cap: a little above the base program's cost, so that a change that makes
/// it heavier is past the cap.
const CAP: u32 = 80;

fn interface() -> Interface {
    Interface::new(
        vec![Input::start("rest.left"), Input::frame("time")],
        vec![
            Slot::new("x", Ty::F64),
            Slot::new("n", Ty::I32),
            Slot::new("b", Ty::Bool),
        ],
        vec![EntrySpec::new("step", Phase::Frame, Stores::AnySlot, CAP)],
    )
    .unwrap()
}

/// A valid program over every slot type and most kinds of operand: a sine, a clamp, an i32
/// add, a not and a select.
fn base() -> Vec<u8> {
    base_kir().bytes()
}

/// [`base`] as instructions, so that a change to them keeps KIR1's counts and reaches the type
/// checks and the cost.
fn base_kir() -> Kir {
    let mut k = Kir {
        slots: vec![F64, I32, BOOL],
        inputs: 2,
        ..Kir::default()
    };
    let half = k.f(0.5);
    let one = k.bits(1);
    let e = k.entry("step");
    let x = e.load(F64, 0);
    let t = e.input(1);
    let s = e.bin(ADD, F64, x, t);
    let h = e.konst(F64, half);
    let m = e.bin(MUL, F64, s, h);
    let sine = e.un(SIN, F64, m);
    let clamped = e.op(CLAMP, F64, sine, h, m);
    let n = e.load(I32, 1);
    let o = e.konst(I32, one);
    let next = e.bin(ADD, I32, n, o);
    let b = e.load(BOOL, 2);
    let not = e.un(NOT, BOOL, b);
    let chosen = e.op(SELECT, F64, not, clamped, x);
    e.store(F64, 0, chosen);
    e.store(I32, 1, next);
    e.store(BOOL, 2, not);
    k
}

/// Checks `bytes`; a program it takes is within its cap and runs.
fn check_and_run(bytes: &[u8]) {
    let Ok(program) = Program::check(bytes, &interface()) else {
        return;
    };
    let step = program.entry("step").expect("the interface's entry");
    assert!(
        program.cost(step) <= u64::from(CAP),
        "cost {} past the cap",
        program.cost(step)
    );
    let mut state = program.new_state();
    let inputs = vec![0.25; program.inputs()];
    let mut solver = Solver::default();
    for _ in 0..3 {
        let _ = solver.run(&program, step, &mut state, &inputs);
    }
}

#[test]
fn the_base_program_checks_within_its_cap() {
    let program = Program::check(&base(), &interface()).expect("the base program");
    let cost = program.cost(program.entry("step").unwrap());
    assert!(
        cost <= u64::from(CAP) && cost + 16 > u64::from(CAP),
        "{cost}"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    /// Any bytes, with the magic in front or not.
    #[test]
    fn arbitrary_bytes_never_panic(
        magic in any::<bool>(),
        bytes in prop::collection::vec(any::<u8>(), 0..512),
    ) {
        let mut code = if magic { b"KIR1".to_vec() } else { Vec::new() };
        code.extend(bytes);
        check_and_run(&code);
    }

    /// The base program with bytes replaced, flipped, added or taken away, then cut.
    #[test]
    fn a_changed_program_never_panics_and_keeps_its_cap(
        changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>(), 0u8..5), 1..8),
        cut in prop::option::of(any::<prop::sample::Index>()),
    ) {
        let mut code = base();
        for (index, value, kind) in changes {
            let i = index.index(code.len());
            match kind {
                0 => code[i] = value,
                1 => code[i] ^= 1 << (value % 8),
                2 => code[i] = value % 72,
                3 => code.insert(i, value),
                _ => {
                    code.remove(i);
                }
            }
            if code.is_empty() {
                code.push(value);
            }
        }
        if let Some(cut) = cut {
            code.truncate(cut.index(code.len() + 1));
        }
        check_and_run(&code);
    }

    /// The base program with instructions' opcodes, types or operands changed, or well-typed
    /// f64 operations added before its stores (their values may stay unused), written whole:
    /// the changes reach the type checks and the cost, and a program the check takes keeps its
    /// cap however many operations are added.
    #[test]
    fn a_changed_instruction_list_never_panics_and_keeps_its_cap(
        changes in prop::collection::vec(
            (
                0u8..5,
                any::<prop::sample::Index>(),
                any::<prop::sample::Index>(),
                0u16..72,
                0u16..24,
            ),
            1..16,
        ),
    ) {
        const UNARY: [u8; 8] = [NEG, SQRT, ABS, FLOOR, SIN, COS, EXP, TAN];
        const BINARY: [u8; 7] = [ADD, MUL, DIV, MIN, MAX, HYPOT, ATAN2];
        let mut k = base_kir();
        let ins = &mut k.entries[0].ins;
        let mut f64s: Vec<u16> = (0..ins.len() as u16)
            .filter(|&r| {
                let [op, ty, ..] = ins[usize::from(r)];
                ty == u16::from(F64) && op != u16::from(STORE)
            })
            .collect();
        for (kind, at, pick, op, operand) in changes {
            let i = at.index(ins.len());
            match kind {
                0 => ins[i][0] = op,
                1 => ins[i][1] = op % 4,
                2 => ins[i][2 + usize::from(op % 3)] = operand,
                _ => {
                    let first_store = ins
                        .iter()
                        .position(|x| x[0] == u16::from(STORE))
                        .unwrap_or(ins.len());
                    let usable: Vec<u16> =
                        f64s.iter().copied().filter(|&r| usize::from(r) < first_store).collect();
                    if usable.is_empty() {
                        continue;
                    }
                    let a = *pick.get(&usable);
                    let b = usable[(pick.index(usable.len()) + 1) % usable.len()];
                    let new = if kind == 3 {
                        [u16::from(*at.get(&UNARY)), u16::from(F64), a, 0, 0]
                    } else {
                        [u16::from(*at.get(&BINARY)), u16::from(F64), a, b, 0]
                    };
                    ins.insert(first_store, new);
                    f64s.push(first_store as u16);
                }
            }
        }
        check_and_run(&k.bytes());
    }
}
