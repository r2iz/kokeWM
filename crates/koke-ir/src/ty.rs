// SPDX-License-Identifier: GPL-3.0-or-later
//! The three value types of KIR1.

/// A value's type. Every value travels in an f64 register: an f64 as itself, an i32 exactly
/// (every i32 is an f64), a bool as 0 or 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ty {
    /// An IEEE double (type byte 0).
    F64,
    /// A 32-bit two's complement integer (type byte 1).
    I32,
    /// A truth value (type byte 2).
    Bool,
}

impl Ty {
    pub(crate) fn from_code(code: u8) -> Option<Ty> {
        match code {
            0 => Some(Ty::F64),
            1 => Some(Ty::I32),
            2 => Some(Ty::Bool),
            _ => None,
        }
    }
}
