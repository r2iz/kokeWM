// SPDX-License-Identifier: GPL-3.0-or-later
//! The solver: a safe match loop over a checked entry (no JIT, no unsafe; J-5443).

use thiserror::Error;

use crate::hypot::hypot;
use crate::math::{add, clamp, div, flush, int, max, min, mul, rem_euclid, sub, truth};
use crate::{Entry, Program};

/// A checked value instruction; operands are registers (earlier instructions' values).
#[derive(Debug, Clone, Copy)]
pub(crate) enum X {
    /// A constant, already flushed.
    Value(f64),
    LoadF(u16),
    LoadI(u16),
    LoadB(u16),
    Input(u16),
    AddF(u16, u16),
    SubF(u16, u16),
    MulF(u16, u16),
    DivF(u16, u16),
    NegF(u16),
    AddI(u16, u16),
    SubI(u16, u16),
    MulI(u16, u16),
    NegI(u16),
    DivI(u16, i32),
    RemI(u16, i32),
    Lt(u16, u16),
    Le(u16, u16),
    Eq(u16, u16),
    Ne(u16, u16),
    And(u16, u16),
    Or(u16, u16),
    Not(u16),
    Select(u16, u16, u16),
    Sqrt(u16),
    Hypot(u16, u16),
    Abs(u16),
    Min(u16, u16),
    Max(u16, u16),
    Floor(u16),
    Sin(u16),
    Cos(u16),
    Exp(u16),
    Tan(u16),
    Atan2(u16, u16),
    RoundEven(u16),
    RoundAway(u16),
    RemEuclid(u16, u16),
    Clamp(u16, u16, u16),
    I2F(u16),
}

/// Why a run did not complete. A run that faults writes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Fault {
    /// The entry is not one of this program's.
    #[error("the entry is not one of this program's")]
    UnknownEntry,
    /// The state is not of the program's shape.
    #[error("the state has {found} slots; the program has {expected}")]
    StateLength {
        /// The program's.
        expected: usize,
        /// The state's.
        found: usize,
    },
    /// The inputs are not as many as the program reads.
    #[error("{found} inputs given; the program has {expected}")]
    InputLength {
        /// The program's.
        expected: usize,
        /// The given ones'.
        found: usize,
    },
    /// A watched entry would store NaN or an infinity in a watched slot.
    #[error("slot {slot} would hold a value that is not finite")]
    NonFinite {
        /// The first such slot, in the program's store order.
        slot: u16,
    },
}

/// Runs entries; keeps its registers between runs, so that a warm solver allocates nothing.
#[derive(Debug, Default)]
pub struct Solver {
    registers: Vec<f64>,
}

impl Solver {
    /// Runs `entry` once: its loads read `state` as it is now, its inputs are `inputs` (in
    /// the interface's order), and its stores write `state` at the end. Every f64 result,
    /// constant, input and load is flushed to 0 when it is subnormal. A watched entry that
    /// would store NaN or an infinity in a watched slot faults and leaves `state` as it was.
    pub fn run(
        &mut self,
        program: &Program,
        entry: Entry,
        state: &mut [f64],
        inputs: &[f64],
    ) -> Result<(), Fault> {
        let e = program.checked(entry).ok_or(Fault::UnknownEntry)?;
        if state.len() != program.slots().len() {
            return Err(Fault::StateLength {
                expected: program.slots().len(),
                found: state.len(),
            });
        }
        if inputs.len() != program.inputs() {
            return Err(Fault::InputLength {
                expected: program.inputs(),
                found: inputs.len(),
            });
        }
        if self.registers.len() < e.code.len() {
            self.registers.resize(e.code.len(), 0.0);
        }
        let r = &mut self.registers[..e.code.len()];
        for (i, x) in e.code.iter().enumerate() {
            r[i] = eval(*x, r, state, inputs);
        }
        if let Some(&(slot, _)) = e.watched.iter().find(|(_, v)| !r[*v as usize].is_finite()) {
            return Err(Fault::NonFinite { slot });
        }
        for &(slot, v) in &e.stores {
            state[slot as usize] = r[v as usize];
        }
        Ok(())
    }
}

/// One instruction's value from the registers before it (the check put every operand there).
#[inline(always)]
fn eval(x: X, r: &[f64], state: &[f64], inputs: &[f64]) -> f64 {
    let g = |i: u16| r[i as usize];
    match x {
        X::Value(v) => v,
        X::LoadF(s) => flush(state[s as usize]),
        X::LoadI(s) => f64::from(int(state[s as usize])),
        X::LoadB(s) => truth(state[s as usize] != 0.0),
        X::Input(i) => flush(inputs[i as usize]),
        X::AddF(a, b) => add(g(a), g(b)),
        X::SubF(a, b) => sub(g(a), g(b)),
        X::MulF(a, b) => mul(g(a), g(b)),
        X::DivF(a, b) => div(g(a), g(b)),
        X::NegF(a) => -g(a),
        X::AddI(a, b) => f64::from(int(g(a)).wrapping_add(int(g(b)))),
        X::SubI(a, b) => f64::from(int(g(a)).wrapping_sub(int(g(b)))),
        X::MulI(a, b) => f64::from(int(g(a)).wrapping_mul(int(g(b)))),
        X::NegI(a) => f64::from(int(g(a)).wrapping_neg()),
        X::DivI(a, d) => f64::from(int(g(a)).checked_div(d).unwrap_or(0)),
        X::RemI(a, d) => f64::from(int(g(a)).checked_rem(d).unwrap_or(0)),
        X::Lt(a, b) => truth(g(a) < g(b)),
        X::Le(a, b) => truth(g(a) <= g(b)),
        X::Eq(a, b) => truth(g(a) == g(b)),
        X::Ne(a, b) => truth(g(a) != g(b)),
        X::And(a, b) => truth(g(a) != 0.0 && g(b) != 0.0),
        X::Or(a, b) => truth(g(a) != 0.0 || g(b) != 0.0),
        X::Not(a) => truth(g(a) == 0.0),
        X::Select(c, a, b) => {
            if g(c) != 0.0 {
                g(a)
            } else {
                g(b)
            }
        }
        X::Sqrt(a) => g(a).sqrt(),
        X::Hypot(a, b) => flush(hypot(g(a), g(b))),
        X::Abs(a) => g(a).abs(),
        X::Min(a, b) => min(g(a), g(b)),
        X::Max(a, b) => max(g(a), g(b)),
        X::Floor(a) => g(a).floor(),
        X::Sin(a) => flush(g(a).sin()),
        X::Cos(a) => flush(g(a).cos()),
        X::Exp(a) => flush(g(a).exp()),
        X::Tan(a) => flush(g(a).tan()),
        X::Atan2(a, b) => flush(g(a).atan2(g(b))),
        X::RoundEven(a) => g(a).round_ties_even(),
        X::RoundAway(a) => g(a).round(),
        X::RemEuclid(a, b) => flush(rem_euclid(g(a), g(b))),
        X::Clamp(a, lo, hi) => clamp(g(a), g(lo), g(hi)),
        X::I2F(a) => g(a),
    }
}
