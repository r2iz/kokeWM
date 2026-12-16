// SPDX-License-Identifier: GPL-3.0-or-later
//! The weighted cost that bounds an entry's time (m7-plan 4.3, J-5497): one unit is about one
//! f64 add of the solver, and each op weighs its worst measured time in units
//! (`docs/research/evidence/m7-e0/`, measured by `examples/cost_weights.rs` in release).

use crate::Ty;
use crate::op::Op;

/// The op's weight in units.
pub(crate) fn weight(op: Op, ty: Ty) -> u32 {
    use Op::*;
    match op {
        Add | Sub | Mul | Neg if ty == Ty::I32 => 3,
        Div if ty == Ty::I32 => 5,
        Rem => 6,
        Const | Load | Input | Store | Add | Sub | Mul | Neg | Lt | Le | Eq | Ne | And | Or
        | Not | Select | Abs | Clamp | I2F => 1,
        Div | Min | Max | Floor | RoundEven => 2,
        Sqrt | RoundAway => 3,
        Hypot => 12,
        Exp => 21,
        Atan2 => 23,
        RemEuclid => 34,
        Sin | Cos | Tan => 56,
    }
}
