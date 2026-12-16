// SPDX-License-Identifier: GPL-3.0-or-later
//! KIR1's ops: their codes, the types each takes and how many operands it reads.

use crate::Ty;

/// An op of KIR1 (an instruction's first byte; the codes are frozen with stage 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    Const,
    Load,
    Input,
    Store,
    Add,
    Sub,
    Mul,
    Div,
    Neg,
    Rem,
    Lt,
    Le,
    Eq,
    Ne,
    And,
    Or,
    Not,
    Select,
    Sqrt,
    Hypot,
    Abs,
    Min,
    Max,
    Floor,
    Sin,
    Cos,
    Exp,
    Tan,
    Atan2,
    RoundEven,
    RoundAway,
    RemEuclid,
    Clamp,
    I2F,
}

impl Op {
    pub(crate) fn from_code(code: u8) -> Option<Op> {
        use Op::*;
        Some(match code {
            1 => Const,
            2 => Load,
            3 => Input,
            4 => Store,
            10 => Add,
            11 => Sub,
            12 => Mul,
            13 => Div,
            14 => Neg,
            15 => Rem,
            20 => Lt,
            21 => Le,
            22 => Eq,
            23 => Ne,
            30 => And,
            31 => Or,
            32 => Not,
            40 => Select,
            50 => Sqrt,
            51 => Hypot,
            52 => Abs,
            53 => Min,
            54 => Max,
            55 => Floor,
            56 => Sin,
            57 => Cos,
            58 => Exp,
            59 => Tan,
            60 => Atan2,
            61 => RoundEven,
            62 => RoundAway,
            63 => RemEuclid,
            64 => Clamp,
            70 => I2F,
            _ => return None,
        })
    }

    /// Whether an instruction of this op may have type `ty` (its result's type; a store's
    /// is the slot's).
    pub(crate) fn takes(self, ty: Ty) -> bool {
        use Op::*;
        match self {
            Const | Load | Store | Select => true,
            Input | Sqrt | Hypot | Abs | Min | Max | Floor | Sin | Cos | Exp | Tan | Atan2
            | RoundEven | RoundAway | RemEuclid | Clamp | I2F => ty == Ty::F64,
            Add | Sub | Mul | Div | Neg => ty != Ty::Bool,
            Rem => ty == Ty::I32,
            Lt | Le | Eq | Ne | And | Or | Not => ty == Ty::Bool,
        }
    }

    /// How many of the three operand fields the op reads (the others must be 0).
    pub(crate) fn arity(self) -> usize {
        use Op::*;
        match self {
            Const | Load | Input | Neg | Not | Sqrt | Abs | Floor | Sin | Cos | Exp | Tan
            | RoundEven | RoundAway | I2F => 1,
            Store | Add | Sub | Mul | Div | Rem | Lt | Le | Eq | Ne | And | Or | Hypot | Min
            | Max | Atan2 | RemEuclid => 2,
            Select | Clamp => 3,
        }
    }
}
