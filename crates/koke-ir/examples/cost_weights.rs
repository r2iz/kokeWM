// SPDX-License-Identifier: GPL-3.0-or-later
//! E0's cost-weight measurement (m7-plan 4.3, J-5497): times hostile KIR1 chains in the
//! solver, op by op, and checks that the crate's weights bound each one's time per unit.
//! Run in release: `cargo run --release -p koke-ir --example cost_weights`; with `--check` it
//! only checks the patterns' arguments (below) and times nothing.
//!
//! Every pattern is a dependent chain (each block reads the one before), so that the time
//! is the ops' latency, the worst the solver's sequential loop can see. A block is
//! `t = x * 0; t = t + A; x = f(t, B, C)`: `x * 0` ties the block to the last without
//! changing the argument `A`, so that one argument (a huge sin's, a subnormal-making mul's)
//! is met by every block. `carrier` is the same block with `f` an add; an op's own time is
//! its block's less the carrier's, plus one add. A result that is not finite cannot carry
//! the chain (`NaN * 0` is NaN, and no op but a compare turns NaN finite), so a pattern whose
//! result is NaN carries it through its argument instead (`Shape::OffChain`), and times the
//! op beside the chain; `--check` holds every pattern to the argument its name gives.

#![allow(
    clippy::disallowed_methods,
    reason = "a measurement reads wall time; there is no Clock to inject"
)]

#[path = "../tests/support/mod.rs"]
mod support;

use std::hint::black_box;
use std::time::Instant;

use koke_ir::{EntrySpec, Interface, Phase, Program, Slot, Solver, Stores, Ty};
use support::*;

const BLOCKS: usize = 4096;
const WARM: usize = 30;
const RUNS: usize = 300;
const ROUNDS: usize = 3;
const CAPS: [u32; 2] = [4096, 8192];

#[derive(Clone, Copy)]
enum Shape {
    /// `t = x * 0; t = t + A; x = f(t, B, C)` (f64).
    Carried,
    /// `t = x * 0; t = t + A; f(t); x = t`: the chain runs through the finite argument and the
    /// op's result (NaN) is left beside it (CX2-3: carried, NaN made every later argument NaN).
    OffChain,
    /// `x = f(x, B)` on an i32 chain (B a constant).
    Int,
    /// `i = i + 1; x = i2f(i)`; the i32 add is the carrier.
    IntToFloat,
    /// `t = x * 0; t = t + A; x = select(f(t, B), t, B)`: a bool op back to f64.
    Compare,
    /// `x = f(x, A)` straight (the P0-4 chains).
    Straight,
    /// Adds of two random earlier registers (the solver's register reads all over).
    Scattered,
    /// `t = x * 0; t = t + A; c = const; x = f(...)` with `c` a random constant per block, so
    /// that the op's comparisons go either way (select: a random bool; min, max: a random
    /// value against t; clamp: a random low bound).
    Random,
}

struct Pattern {
    name: &'static str,
    op: u8,
    args: [f64; 3],
    shape: Shape,
}

const fn p(name: &'static str, op: u8, a: f64, b: f64, c: f64) -> Pattern {
    Pattern {
        name,
        op,
        args: [a, b, c],
        shape: Shape::Carried,
    }
}

const fn s(name: &'static str, op: u8, a: f64, shape: Shape) -> Pattern {
    Pattern {
        name,
        op,
        args: [a, 0.0, 0.0],
        shape,
    }
}

fn patterns() -> Vec<Pattern> {
    vec![
        s("add (x + 1)", ADD, 1.0, Shape::Straight),
        p("carrier (add)", ADD, 1.5, 0.0, 0.0),
        p("sub", SUB, 1.5, 0.25, 0.0),
        p("mul", MUL, 1.5, 1.25, 0.0),
        p("div", DIV, 1.0, 3.0, 0.0),
        p("neg", NEG, 1.5, 0.0, 0.0),
        p("sqrt 2", SQRT, 2.0, 0.0, 0.0),
        s("sqrt -1 (NaN, off the chain)", SQRT, -1.0, Shape::OffChain),
        p("abs", ABS, -1.5, 0.0, 0.0),
        p("min", MIN, 1.5, 2.0, 0.0),
        p("max", MAX, 1.5, 2.0, 0.0),
        p("clamp", CLAMP, 1.5, 0.0, 1.0),
        p("floor -2.5", FLOOR, -2.5, 0.0, 0.0),
        p("floor 1e300", FLOOR, 1e300, 0.0, 0.0),
        p("round_even 2.5", ROUND_EVEN, 2.5, 0.0, 0.0),
        p("round_even 1e300", ROUND_EVEN, 1e300, 0.0, 0.0),
        p("round_away 2.5", ROUND_AWAY, 2.5, 0.0, 0.0),
        p("round_away 1e300", ROUND_AWAY, 1e300, 0.0, 0.0),
        p("sin 1", SIN, 1.0, 0.0, 0.0),
        p("sin 1e6", SIN, 1e6, 0.0, 0.0),
        p("sin 1e22", SIN, 1e22, 0.0, 0.0),
        p("sin 1e300 (huge argument)", SIN, 1e300, 0.0, 0.0),
        p("cos 1", COS, 1.0, 0.0, 0.0),
        p("cos 1e300 (huge argument)", COS, 1e300, 0.0, 0.0),
        p("tan 1", TAN, 1.0, 0.0, 0.0),
        p("tan near pi/2", TAN, std::f64::consts::FRAC_PI_2, 0.0, 0.0),
        p("tan 1e300 (huge argument)", TAN, 1e300, 0.0, 0.0),
        p("exp 1", EXP, 1.0, 0.0, 0.0),
        p("exp 700", EXP, 700.0, 0.0, 0.0),
        p("exp -740 (subnormal result)", EXP, -740.0, 0.0, 0.0),
        p("hypot 3 4", HYPOT, 3.0, 4.0, 0.0),
        p("hypot 1e300 1e300", HYPOT, 1e300, 1e300, 0.0),
        p("hypot 1e-300 1e-300", HYPOT, 1e-300, 1e-300, 0.0),
        p("atan2 1 1", ATAN2, 1.0, 1.0, 0.0),
        p("atan2 1e300 1e-300", ATAN2, 1e300, 1e-300, 0.0),
        p(
            "atan2 1e-300 1e10 (subnormal result)",
            ATAN2,
            1e-300,
            1e10,
            0.0,
        ),
        p("rem_euclid -7 3", REM_EUCLID, -7.0, 3.0, 0.0),
        p("rem_euclid 1e300 3", REM_EUCLID, 1e300, 3.0, 0.0),
        p(
            "rem_euclid max min-normal (widest exponent gap)",
            REM_EUCLID,
            f64::MAX,
            f64::MIN_POSITIVE,
            0.0,
        ),
        p(
            "rem_euclid 3e-308 2.5e-308 (subnormal remainder)",
            REM_EUCLID,
            3e-308,
            2.5e-308,
            0.0,
        ),
        p("rem_euclid 1e308 1e-300", REM_EUCLID, 1e308, 1e-300, 0.0),
        p("rem_euclid -1e308 1e-300", REM_EUCLID, -1e308, 1e-300, 0.0),
        p(
            "rem_euclid -3e-308 2.5e-308 (negative subnormal remainder)",
            REM_EUCLID,
            -3e-308,
            2.5e-308,
            0.0,
        ),
        p(
            "rem_euclid -1e308 2.3e-308 (long gap, negative subnormal remainder)",
            REM_EUCLID,
            -1e308,
            2.3e-308,
            0.0,
        ),
        p(
            "rem_euclid -max 3.1e-308 (widest gap, negative subnormal remainder)",
            REM_EUCLID,
            -f64::MAX,
            3.1e-308,
            0.0,
        ),
        p("sin max", SIN, f64::MAX, 0.0, 0.0),
        p("tan 1e22", TAN, 1e22, 0.0, 0.0),
        p(
            "hypot min-normal min-normal",
            HYPOT,
            f64::MIN_POSITIVE,
            f64::MIN_POSITIVE,
            0.0,
        ),
        p(
            "rem_euclid -1e300 7 (negative: + |b|)",
            REM_EUCLID,
            -1e300,
            7.0,
            0.0,
        ),
        p(
            "exp -708.398 (subnormal-result window)",
            EXP,
            -708.398,
            0.0,
            0.0,
        ),
        p(
            "mul 1e-160 1e-160 (subnormal result)",
            MUL,
            1e-160,
            1e-160,
            0.0,
        ),
        p(
            "mul in the underflow band (2^-511 x 1.5 2^-512)",
            MUL,
            1.4916681462400413e-154,
            1.118751109680031e-154,
            0.0,
        ),
        p(
            "mul at the MIN_POSITIVE tie (the fma path)",
            MUL,
            f64::MIN_POSITIVE,
            0.9999999999999999,
            0.0,
        ),
        p(
            "div at the MIN_POSITIVE tie (the fma path)",
            DIV,
            1.9999999999999998,
            8.98846567431158e307,
            0.0,
        ),
        p("div 1e-300 1e10 (subnormal result)", DIV, 1e-300, 1e10, 0.0),
        p(
            "add 3e-308 -2.5e-308 (subnormal result)",
            ADD,
            3e-308,
            -2.5e-308,
            0.0,
        ),
        s(
            "mul chain x * 0.5 from a subnormal (P0-4's)",
            MUL,
            0.5,
            Shape::Straight,
        ),
        s("lt + select", LT, 2.0, Shape::Compare),
        s("eq + select", EQ, 2.0, Shape::Compare),
        s("i32 add", ADD, 7.0, Shape::Int),
        s("i32 sub", SUB, 7.0, Shape::Int),
        s("i32 mul", MUL, 7.0, Shape::Int),
        s("i32 div", DIV, 7.0, Shape::Int),
        s("i32 rem", REM, 7.0, Shape::Int),
        s("i32 neg", NEG, 0.0, Shape::Int),
        s("i2f (after an i32 add)", I2F, 0.0, Shape::IntToFloat),
        s(
            "add of random earlier registers",
            ADD,
            1.0,
            Shape::Scattered,
        ),
        s("select on random conditions", SELECT, 0.5, Shape::Random),
        s("min against random values", MIN, 0.5, Shape::Random),
        s("max against random values", MAX, 0.5, Shape::Random),
        s("clamp with random low bounds", CLAMP, 0.5, Shape::Random),
    ]
}

impl Pattern {
    /// The argument every block meets, `A`, for the shapes that give each block one (flushed,
    /// as the solver reads a constant).
    fn argument(&self) -> Option<f64> {
        match self.shape {
            Shape::Carried | Shape::Compare | Shape::Random | Shape::OffChain => {
                let a = self.args[0];
                Some(if a.is_subnormal() { 0.0 } else { a })
            }
            _ => None,
        }
    }
}

/// CX2-3: each pattern is named for the argument its blocks meet, so the second block must
/// meet it as the first does (a NaN result carried as `x * 0` made every later argument NaN).
/// Panics, naming the pattern, when one does not.
fn check_arguments(pats: &[Pattern]) {
    let mut solver = Solver::default();
    for pat in pats {
        let Some(want) = pat.argument() else {
            continue;
        };
        let program = program_probed(pat, 2, true);
        let mut state = program.new_state();
        solver
            .run(&program, program.entry("run").unwrap(), &mut state, &[])
            .unwrap();
        assert_eq!(
            state[0].to_bits(),
            want.to_bits(),
            "{}: the second block's argument is {:e}, not {want:e}",
            pat.name,
            state[0]
        );
    }
}

/// The pattern's program: `blocks` blocks after the constants, the last value stored.
fn program(pat: &Pattern, blocks: usize) -> Program {
    program_probed(pat, blocks, false)
}

/// As [`program`]; `probe`: the last block's argument stored instead of its value.
fn program_probed(pat: &Pattern, blocks: usize, probe: bool) -> Program {
    let mut k = Kir {
        slots: vec![F64],
        ..Kir::default()
    };
    let zero = k.f(0.0);
    let one = k.bits(1);
    let consts: Vec<u16> = pat.args.iter().map(|&v| k.f(v)).collect();
    let int_arg = k.bits(7);
    let subnormal = k.f(1e-310);
    let mut e = Code {
        name: "run".into(),
        ..Code::default()
    };
    let z = e.konst(F64, zero);
    let [a, b, c] = [0, 1, 2].map(|i| e.konst(F64, consts[i]));
    let mut x = match pat.shape {
        Shape::Straight if pat.op == MUL => e.konst(F64, subnormal),
        Shape::Random if pat.op == CLAMP => {
            let one = k.f(1.0);
            e.konst(F64, one)
        }
        Shape::Int | Shape::IntToFloat => e.konst(I32, one),
        _ => z,
    };
    let ic = e.konst(I32, int_arg);
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut argument = None;
    for _ in 0..blocks {
        x = match pat.shape {
            Shape::Straight => e.bin(pat.op, F64, x, a),
            Shape::Int => {
                if pat.op == NEG {
                    e.un(NEG, I32, x)
                } else {
                    e.bin(pat.op, I32, x, ic)
                }
            }
            Shape::IntToFloat => {
                let i = e.bin(ADD, I32, x, ic);
                e.un(I2F, F64, i);
                i
            }
            Shape::Scattered => {
                let n = e.ins.len() as u64;
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let j = (seed % n) as u16;
                let k = ((seed >> 32) % n) as u16;
                let pick = |r: u16| {
                    if e.ins[r as usize][1] == F64 as u16 {
                        r
                    } else {
                        z
                    }
                };
                let (j, k) = (pick(j), pick(k));
                e.bin(ADD, F64, j, k)
            }
            Shape::Random => {
                let t = e.bin(MUL, F64, x, z);
                let t = e.bin(ADD, F64, t, a);
                argument = Some(t);
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let r = if pat.op == SELECT {
                    let bit = k.bits((seed & 1) as i64);
                    e.konst(BOOL, bit)
                } else {
                    let v = k.f((seed >> 11) as f64 / (1u64 << 53) as f64);
                    e.konst(F64, v)
                };
                match pat.op {
                    SELECT => e.op(SELECT, F64, r, t, z),
                    CLAMP => e.op(CLAMP, F64, t, r, b),
                    op => e.bin(op, F64, t, r),
                }
            }
            Shape::OffChain => {
                let t = e.bin(MUL, F64, x, z);
                let t = e.bin(ADD, F64, t, a);
                argument = Some(t);
                e.un(pat.op, F64, t);
                t
            }
            Shape::Carried | Shape::Compare => {
                let t = e.bin(MUL, F64, x, z);
                let t = e.bin(ADD, F64, t, a);
                argument = Some(t);
                if let Shape::Compare = pat.shape {
                    let cond = e.bin(pat.op, BOOL, t, b);
                    e.op(SELECT, F64, cond, t, b)
                } else {
                    match pat.op {
                        CLAMP => e.op(CLAMP, F64, t, b, c),
                        op if [ADD, SUB, MUL, DIV, MIN, MAX, HYPOT, ATAN2, REM_EUCLID]
                            .contains(&op) =>
                        {
                            e.bin(op, F64, t, b)
                        }
                        op => e.un(op, F64, t),
                    }
                }
            }
        };
    }
    let last = match argument {
        Some(t) if probe => t,
        _ => e.ins.len() as u16 - 1,
    };
    let (ty, value) = if e.ins[last as usize][1] == I32 as u16 {
        (I32, last)
    } else {
        (F64, last)
    };
    k.slots = vec![ty];
    e.store(ty, 0, value);
    k.entries.push(e);
    let slot_ty = if ty == I32 { Ty::I32 } else { Ty::F64 };
    let interface = Interface::new(
        vec![],
        vec![Slot::new("x", slot_ty)],
        vec![EntrySpec::new("run", Phase::Frame, Stores::AnySlot, u32::MAX).without_finite_watch()],
    )
    .unwrap();
    Program::check(&k.bytes(), &interface).unwrap()
}

/// The median and the 99th percentile of `RUNS` timed runs, in ns per run.
fn time(program: &Program, solver: &mut Solver, cold: Option<&mut Vec<u8>>) -> (f64, f64) {
    let entry = program.entry("run").unwrap();
    let mut state = program.new_state();
    for _ in 0..WARM {
        solver.run(program, entry, &mut state, &[]).unwrap();
    }
    let mut times = Vec::with_capacity(RUNS);
    let mut evict = cold;
    for _ in 0..RUNS {
        if let Some(buffer) = evict.as_deref_mut() {
            for chunk in buffer.chunks_mut(64) {
                chunk[0] = chunk[0].wrapping_add(1);
            }
            black_box(&buffer);
        }
        let start = Instant::now();
        solver
            .run(black_box(program), entry, black_box(&mut state), &[])
            .unwrap();
        times.push(start.elapsed().as_nanos() as f64);
    }
    black_box(&state);
    times.sort_by(f64::total_cmp);
    (times[RUNS / 2], times[RUNS * 99 / 100])
}

fn main() {
    let pats = patterns();
    check_arguments(&pats);
    if std::env::args().any(|a| a == "--check") {
        println!("the {} patterns' arguments hold", pats.len());
        return;
    }
    let mut solver = Solver::default();
    println!(
        "# koke-ir cost weights ({} blocks per program, {RUNS} runs after {WARM}, {ROUNDS} rounds)",
        BLOCKS
    );
    if let Ok(load) = std::fs::read_to_string("/proc/loadavg") {
        println!("loadavg at start: {}", load.trim());
    }
    // Per pattern, each round's median ns per block.
    let mut per_block = vec![Vec::with_capacity(ROUNDS); pats.len()];
    let mut p99_block = vec![0.0f64; pats.len()];
    let mut units = vec![0u64; pats.len()];
    for _ in 0..ROUNDS {
        for (i, pat) in pats.iter().enumerate() {
            let program = program(pat, BLOCKS);
            let entry = program.entry("run").unwrap();
            units[i] = program.cost(entry);
            let (median, p99) = time(&program, &mut solver, None);
            per_block[i].push(median / BLOCKS as f64);
            p99_block[i] = p99_block[i].max(p99 / BLOCKS as f64);
        }
    }
    let worst = |i: usize| per_block[i].iter().copied().fold(0.0, f64::max);
    let add = worst(0);
    let carrier = worst(1);
    println!();
    println!(
        "unit (the add chain x = x + 1): {add:.3} ns (rounds: {})",
        fmt_rounds(&per_block[0])
    );
    println!("carrier block (x * 0, + A, + 0): {carrier:.3} ns");
    println!();
    println!(
        "| pattern | ns per block (worst round median) | p99 | op ns (block - carrier + add) | op in units | block units (crate weights) | ns per unit |"
    );
    println!("|---|---|---|---|---|---|---|");
    for (i, pat) in pats.iter().enumerate() {
        let block = worst(i);
        let op = match pat.shape {
            Shape::Carried | Shape::Compare | Shape::OffChain => block - carrier + add,
            // Less the carrier and the constant (about an add).
            Shape::Random => block - carrier,
            _ => block,
        };
        let block_units = units[i] as f64 / BLOCKS as f64;
        println!(
            "| {} | {block:.2} | {:.2} | {op:.2} | {:.1} | {block_units:.2} | {:.3} |",
            pat.name,
            p99_block[i],
            op / add,
            block / block_units
        );
    }
    // The bound: each pattern filled to a cap by the crate's weights, timed whole.
    println!();
    println!("## programs filled to the caps (crate weights)");
    println!();
    println!("| pattern | cap | blocks | units | median µs | p99 µs | ns per unit |");
    println!("|---|---|---|---|---|---|---|");
    let mut worst_unit = (0.0f64, "");
    for &cap in &CAPS {
        for pat in &pats {
            let one = program(pat, 1);
            let two = program(pat, 2);
            let per = two.cost(two.entry("run").unwrap()) - one.cost(one.entry("run").unwrap());
            let fixed = one.cost(one.entry("run").unwrap()) - per;
            let blocks = ((u64::from(cap) - fixed) / per) as usize;
            let program = program(pat, blocks);
            let cost = program.cost(program.entry("run").unwrap());
            assert!(cost <= u64::from(cap));
            let (median, p99) = time(&program, &mut solver, None);
            let per_unit = median / cost as f64;
            if per_unit > worst_unit.0 {
                worst_unit = (per_unit, pat.name);
            }
            println!(
                "| {} | {cap} | {blocks} | {cost} | {:.2} | {:.2} | {per_unit:.3} |",
                pat.name,
                median / 1e3,
                p99 / 1e3
            );
        }
    }
    println!();
    println!(
        "worst ns per unit at a cap: {:.3} ({})",
        worst_unit.0, worst_unit.1
    );
    // Cold: the cache evicted (32 MiB written) before each run.
    println!();
    println!("## cold (32 MiB written between runs), filled to 4096 units");
    println!();
    println!("| pattern | median µs | p99 µs |");
    println!("|---|---|---|");
    let mut buffer = vec![0u8; 32 << 20];
    for pat in pats.iter().filter(|p| {
        p.name.starts_with("add") || p.name.contains("huge") || p.name.contains("widest")
    }) {
        let one = program(pat, 1);
        let two = program(pat, 2);
        let per = two.cost(two.entry("run").unwrap()) - one.cost(one.entry("run").unwrap());
        let fixed = one.cost(one.entry("run").unwrap()) - per;
        let blocks = ((4096 - fixed) / per) as usize;
        let program = program(pat, blocks);
        let (median, p99) = time(&program, &mut solver, Some(&mut buffer));
        println!("| {} | {:.2} | {:.2} |", pat.name, median / 1e3, p99 / 1e3);
    }
    // The check's own time on the largest program a 64 KiB code holds.
    println!();
    let mut k = Kir {
        slots: vec![F64],
        ..Kir::default()
    };
    let one = k.f(1.0);
    let e = k.entry("run");
    let mut x = e.konst(F64, one);
    for _ in 0..8000 {
        x = e.bin(ADD, F64, x, x);
    }
    e.store(F64, 0, x);
    let code = k.bytes();
    let interface = Interface::new(
        vec![],
        vec![Slot::new("x", Ty::F64)],
        vec![EntrySpec::new(
            "run",
            Phase::Frame,
            Stores::AnySlot,
            u32::MAX,
        )],
    )
    .unwrap();
    let mut checks = Vec::new();
    for _ in 0..200 {
        let start = Instant::now();
        black_box(Program::check(black_box(&code), &interface).unwrap());
        checks.push(start.elapsed().as_nanos() as f64);
    }
    checks.sort_by(f64::total_cmp);
    println!(
        "check of an 8,002-instruction program ({} B): median {:.1} µs, p99 {:.1} µs",
        code.len(),
        checks[100] / 1e3,
        checks[198] / 1e3
    );
    if let Ok(load) = std::fs::read_to_string("/proc/loadavg") {
        println!("loadavg at end: {}", load.trim());
    }
}

fn fmt_rounds(v: &[f64]) -> String {
    v.iter()
        .map(|x| format!("{x:.3}"))
        .collect::<Vec<_>>()
        .join(", ")
}
