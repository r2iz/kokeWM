// SPDX-License-Identifier: GPL-3.0-or-later
//! The solver: loads read the state as it was when the entry started, stores write it last,
//! the finite watch, the shapes it is given.

mod support;

use koke_ir::{EntrySpec, Fault, Input, Interface, Phase, Program, Slot, Solver, Stores, Ty};
use support::*;

/// x' = y, y' = x (a swap through the state): loads must see the state before any store.
fn swap() -> Program {
    let interface = Interface::new(
        vec![Input::frame("dx")],
        vec![
            Slot::new("x", Ty::F64),
            Slot::new("y", Ty::F64),
            Slot::new("n", Ty::I32),
        ],
        vec![EntrySpec::new("step", Phase::Frame, Stores::AnySlot, 4096)],
    )
    .unwrap();
    let mut k = Kir {
        slots: vec![F64, F64, I32],
        inputs: 1,
        ..Kir::default()
    };
    let one = k.bits(1);
    let e = k.entry("step");
    let x = e.load(F64, 0);
    let y = e.load(F64, 1);
    let dx = e.input(0);
    let y2 = e.bin(ADD, F64, y, dx);
    let n = e.load(I32, 2);
    let c = e.konst(I32, one);
    let n2 = e.bin(ADD, I32, n, c);
    e.store(F64, 0, y2);
    e.store(F64, 1, x);
    e.store(I32, 2, n2);
    Program::check(&k.bytes(), &interface).unwrap()
}

#[test]
fn loads_read_the_state_as_it_was_when_the_entry_started() {
    let program = swap();
    let step = program.entry("step").unwrap();
    let mut state = program.new_state();
    assert_eq!(state, vec![0.0; 3]);
    state[0] = 1.0;
    state[1] = 2.0;
    let mut solver = Solver::default();
    solver.run(&program, step, &mut state, &[0.5]).unwrap();
    assert_eq!(state, vec![2.5, 1.0, 1.0]);
    solver.run(&program, step, &mut state, &[0.5]).unwrap();
    assert_eq!(state, vec![1.5, 2.5, 2.0]);
}

#[test]
fn the_solver_refuses_a_state_or_inputs_of_another_shape_and_a_foreign_entry() {
    let program = swap();
    let step = program.entry("step").unwrap();
    let mut solver = Solver::default();
    let mut short = vec![0.0; 2];
    assert_eq!(
        solver.run(&program, step, &mut short, &[0.0]),
        Err(Fault::StateLength {
            expected: 3,
            found: 2
        })
    );
    let mut state = program.new_state();
    assert_eq!(
        solver.run(&program, step, &mut state, &[]),
        Err(Fault::InputLength {
            expected: 1,
            found: 0
        })
    );
    let other = phased_program();
    let second = other.entry("frame").unwrap();
    assert_eq!(
        solver.run(&program, second, &mut state, &[0.0]),
        Err(Fault::UnknownEntry)
    );
}

fn phased_program() -> Program {
    let interface = Interface::new(
        vec![Input::frame("t")],
        vec![Slot::new("out", Ty::F64)],
        vec![
            EntrySpec::new("start", Phase::Start, Stores::EverySlot, 64),
            EntrySpec::new("frame", Phase::Frame, Stores::EverySlot, 64),
        ],
    )
    .unwrap();
    let mut k = Kir {
        slots: vec![F64],
        inputs: 1,
        ..Kir::default()
    };
    let zero = k.f(0.0);
    let s = k.entry("start");
    let z = s.konst(F64, zero);
    s.store(F64, 0, z);
    let f = k.entry("frame");
    let t = f.input(0);
    f.store(F64, 0, t);
    Program::check(&k.bytes(), &interface).unwrap()
}

/// out = select(c, a / b, 1) with every value an input; the watched entry and an unwatched one.
fn watched() -> Program {
    let interface = Interface::new(
        vec![Input::frame("c"), Input::frame("a"), Input::frame("b")],
        vec![Slot::new("out", Ty::F64), Slot::new("n", Ty::I32)],
        vec![
            EntrySpec::new("watched", Phase::Frame, Stores::AnySlot, 64),
            EntrySpec::new("carried", Phase::Frame, Stores::AnySlot, 64).without_finite_watch(),
        ],
    )
    .unwrap();
    let mut k = Kir {
        slots: vec![F64, I32],
        inputs: 3,
        ..Kir::default()
    };
    let one = k.f(1.0);
    let zero = k.f(0.0);
    let seven = k.bits(7);
    for name in ["watched", "carried"] {
        let e = k.entry(name);
        let c = e.input(0);
        let a = e.input(1);
        let b = e.input(2);
        let q = e.bin(DIV, F64, a, b);
        let o = e.konst(F64, one);
        let z = e.konst(F64, zero);
        let cond = e.bin(NE, BOOL, c, z);
        let v = e.op(SELECT, F64, cond, q, o);
        let n = e.konst(I32, seven);
        e.store(F64, 0, v);
        e.store(I32, 1, n);
    }
    Program::check(&k.bytes(), &interface).unwrap()
}

#[test]
fn the_watch_looks_at_stored_values_only_and_a_fault_leaves_the_state_as_it_was() {
    let program = watched();
    let watched = program.entry("watched").unwrap();
    let mut solver = Solver::default();
    let mut state = vec![5.0, 3.0];
    // The untaken side's 1/0 is not seen.
    solver
        .run(&program, watched, &mut state, &[0.0, 1.0, 0.0])
        .unwrap();
    assert_eq!(state, vec![1.0, 7.0]);
    // The taken side's is stored: the run faults and nothing is written.
    let mut state = vec![5.0, 3.0];
    assert_eq!(
        solver.run(&program, watched, &mut state, &[1.0, 1.0, 0.0]),
        Err(Fault::NonFinite { slot: 0 })
    );
    assert_eq!(state, vec![5.0, 3.0]);
    assert_eq!(
        solver.run(&program, watched, &mut state, &[1.0, f64::NAN, 1.0]),
        Err(Fault::NonFinite { slot: 0 })
    );
    // An entry without the watch carries it.
    let carried = program.entry("carried").unwrap();
    solver
        .run(&program, carried, &mut state, &[1.0, -1.0, 0.0])
        .unwrap();
    assert_eq!(state[0], f64::NEG_INFINITY);
}

/// CX2-1: an entry that watches some slots (`EntrySpec::watch_slots`) faults on what it would
/// store there only, and stores NaN and infinities in its other slots as they come.
#[test]
fn an_entry_watches_the_slots_it_names_only() {
    let program = |watch: std::ops::Range<usize>| {
        let interface = Interface::new(
            vec![Input::start("a"), Input::start("b")],
            vec![Slot::new("kept", Ty::F64), Slot::new("passed", Ty::F64)],
            vec![EntrySpec::new("start", Phase::Start, Stores::EverySlot, 64).watch_slots(watch)],
        )
        .unwrap();
        let mut k = Kir {
            slots: vec![F64, F64],
            inputs: 2,
            ..Kir::default()
        };
        let e = k.entry("start");
        let a = e.input(0);
        let b = e.input(1);
        let q = e.bin(DIV, F64, a, b);
        e.store(F64, 0, a);
        e.store(F64, 1, q);
        Program::check(&k.bytes(), &interface).unwrap()
    };
    let mut solver = Solver::default();
    let first = program(0..1);
    let mut state = first.new_state();
    solver
        .run(
            &first,
            first.entry("start").unwrap(),
            &mut state,
            &[1.0, 0.0],
        )
        .unwrap();
    assert_eq!(state, vec![1.0, f64::INFINITY]);
    solver
        .run(
            &first,
            first.entry("start").unwrap(),
            &mut state,
            &[0.0, 0.0],
        )
        .unwrap();
    assert!(state[0] == 0.0 && state[1].is_nan());
    assert_eq!(
        solver.run(
            &first,
            first.entry("start").unwrap(),
            &mut state,
            &[f64::INFINITY, 1.0]
        ),
        Err(Fault::NonFinite { slot: 0 })
    );
    let second = program(1..2);
    let mut state = second.new_state();
    assert_eq!(
        solver.run(
            &second,
            second.entry("start").unwrap(),
            &mut state,
            &[1.0, 0.0]
        ),
        Err(Fault::NonFinite { slot: 1 })
    );
    assert_eq!(state, vec![0.0, 0.0]);
}

#[test]
fn reads_flush_subnormals_and_coerce_to_the_slots_type() {
    // out = x + 0 (an i32 slot and a bool slot copied through).
    let interface = Interface::new(
        vec![Input::frame("v")],
        vec![
            Slot::new("f", Ty::F64),
            Slot::new("i", Ty::I32),
            Slot::new("b", Ty::Bool),
            Slot::new("g", Ty::F64),
        ],
        vec![EntrySpec::new("step", Phase::Frame, Stores::AnySlot, 64)],
    )
    .unwrap();
    let mut k = Kir {
        slots: vec![F64, I32, BOOL, F64],
        inputs: 1,
        ..Kir::default()
    };
    let e = k.entry("step");
    let v = e.input(0);
    let f = e.load(F64, 0);
    let i = e.load(I32, 1);
    let b = e.load(BOOL, 2);
    e.store(F64, 0, v);
    e.store(I32, 1, i);
    e.store(BOOL, 2, b);
    e.store(F64, 3, f);
    let program = Program::check(&k.bytes(), &interface).unwrap();
    let step = program.entry("step").unwrap();
    let mut solver = Solver::default();
    let mut state = vec![-1e-310, 2.75, 0.25, 9.0];
    solver.run(&program, step, &mut state, &[5e-324]).unwrap();
    assert_eq!(state[0].to_bits(), 0.0f64.to_bits());
    assert_eq!(state[1], 2.0);
    assert_eq!(state[2], 1.0);
    assert_eq!(state[3].to_bits(), (-0.0f64).to_bits());
    let mut state = vec![0.0, f64::NAN, 0.0, 0.0];
    solver.run(&program, step, &mut state, &[1.0]).unwrap();
    assert_eq!(state[..3], [1.0, 0.0, 0.0]);
    let mut state = vec![0.0, 1e12, 0.0, 0.0];
    solver.run(&program, step, &mut state, &[1.0]).unwrap();
    assert_eq!(state[1], i32::MAX as f64);
}

#[test]
fn one_solver_runs_programs_of_any_size_in_turn() {
    let small = phased_program();
    let big = swap();
    let mut solver = Solver::default();
    let mut s1 = small.new_state();
    let mut s2 = big.new_state();
    solver
        .run(&big, big.entry("step").unwrap(), &mut s2, &[1.0])
        .unwrap();
    solver
        .run(&small, small.entry("frame").unwrap(), &mut s1, &[3.0])
        .unwrap();
    solver
        .run(&small, small.entry("start").unwrap(), &mut s1, &[3.0])
        .unwrap();
    assert_eq!(s1, vec![0.0]);
    assert_eq!(s2, vec![1.0, 0.0, 1.0]);
}

#[test]
fn an_entry_of_another_program_is_refused_even_when_its_place_is_in_range() {
    // phased_program's entry 0 is its "start"; swap's entry 0 is "step". A handle kept
    // across a reload must not run whatever entry now sits at its place.
    let old = phased_program();
    let new = swap();
    let start = old.entry("start").unwrap();
    let mut solver = Solver::default();
    let mut state = new.new_state();
    assert_eq!(
        solver.run(&new, start, &mut state, &[1.0]),
        Err(Fault::UnknownEntry)
    );
    assert_eq!(state, new.new_state());
    assert_eq!(new.cost(start), 0);
    // A clone is the same program: its entries stay valid.
    let copy = new.clone();
    let step = new.entry("step").unwrap();
    solver.run(&copy, step, &mut state, &[1.0]).unwrap();
}
