// SPDX-License-Identifier: GPL-3.0-or-later
//! Test support: a KIR1 writer, so that the tests state programs as instructions (the
//! format's producer is the C# SDK's `IrBuilder`; this is its Rust twin for tests only).
#![allow(dead_code)]

pub const CONST: u8 = 1;
pub const LOAD: u8 = 2;
pub const INPUT: u8 = 3;
pub const STORE: u8 = 4;
pub const ADD: u8 = 10;
pub const SUB: u8 = 11;
pub const MUL: u8 = 12;
pub const DIV: u8 = 13;
pub const NEG: u8 = 14;
pub const REM: u8 = 15;
pub const LT: u8 = 20;
pub const LE: u8 = 21;
pub const EQ: u8 = 22;
pub const NE: u8 = 23;
pub const AND: u8 = 30;
pub const OR: u8 = 31;
pub const NOT: u8 = 32;
pub const SELECT: u8 = 40;
pub const SQRT: u8 = 50;
pub const HYPOT: u8 = 51;
pub const ABS: u8 = 52;
pub const MIN: u8 = 53;
pub const MAX: u8 = 54;
pub const FLOOR: u8 = 55;
pub const SIN: u8 = 56;
pub const COS: u8 = 57;
pub const EXP: u8 = 58;
pub const TAN: u8 = 59;
pub const ATAN2: u8 = 60;
pub const ROUND_EVEN: u8 = 61;
pub const ROUND_AWAY: u8 = 62;
pub const REM_EUCLID: u8 = 63;
pub const CLAMP: u8 = 64;
pub const I2F: u8 = 70;

pub const F64: u8 = 0;
pub const I32: u8 = 1;
pub const BOOL: u8 = 2;

/// The mnemonics of the semantics table (`testdata/kir1-semantics.txt`) and the op table
/// (`data/kir1-ops.txt`).
pub fn op_by_name(name: &str) -> Option<u8> {
    Some(match name {
        "const" => CONST,
        "load" => LOAD,
        "input" => INPUT,
        "store" => STORE,
        "add" => ADD,
        "sub" => SUB,
        "mul" => MUL,
        "div" => DIV,
        "neg" => NEG,
        "rem" => REM,
        "lt" => LT,
        "le" => LE,
        "eq" => EQ,
        "ne" => NE,
        "and" => AND,
        "or" => OR,
        "not" => NOT,
        "select" => SELECT,
        "sqrt" => SQRT,
        "hypot" => HYPOT,
        "abs" => ABS,
        "min" => MIN,
        "max" => MAX,
        "floor" => FLOOR,
        "sin" => SIN,
        "cos" => COS,
        "exp" => EXP,
        "tan" => TAN,
        "atan2" => ATAN2,
        "round_even" => ROUND_EVEN,
        "round_away" => ROUND_AWAY,
        "rem_euclid" => REM_EUCLID,
        "clamp" => CLAMP,
        "i2f" => I2F,
        _ => return None,
    })
}

pub fn ty_by_name(name: &str) -> Option<u8> {
    Some(match name {
        "f64" => F64,
        "i32" => I32,
        "bool" => BOOL,
        _ => return None,
    })
}

/// One entry's instructions, in order; `op` returns the new instruction's register.
#[derive(Default, Clone)]
pub struct Code {
    pub name: String,
    pub ins: Vec<[u16; 5]>,
}

impl Code {
    pub fn op(&mut self, op: u8, ty: u8, a: u16, b: u16, c: u16) -> u16 {
        self.ins.push([op as u16, ty as u16, a, b, c]);
        (self.ins.len() - 1) as u16
    }
    pub fn konst(&mut self, ty: u8, index: u16) -> u16 {
        self.op(CONST, ty, index, 0, 0)
    }
    pub fn input(&mut self, index: u16) -> u16 {
        self.op(INPUT, F64, index, 0, 0)
    }
    pub fn load(&mut self, ty: u8, slot: u16) -> u16 {
        self.op(LOAD, ty, slot, 0, 0)
    }
    pub fn store(&mut self, ty: u8, slot: u16, value: u16) {
        self.op(STORE, ty, slot, value, 0);
    }
    pub fn un(&mut self, op: u8, ty: u8, a: u16) -> u16 {
        self.op(op, ty, a, 0, 0)
    }
    pub fn bin(&mut self, op: u8, ty: u8, a: u16, b: u16) -> u16 {
        self.op(op, ty, a, b, 0)
    }
}

/// A whole KIR1 program.
#[derive(Default, Clone)]
pub struct Kir {
    pub slots: Vec<u8>,
    pub inputs: u16,
    pub consts: Vec<i64>,
    pub entries: Vec<Code>,
}

impl Kir {
    /// Adds a constant (its bits) and returns its index; equal bits share one.
    pub fn bits(&mut self, bits: i64) -> u16 {
        if let Some(at) = self.consts.iter().position(|&b| b == bits) {
            return at as u16;
        }
        self.consts.push(bits);
        (self.consts.len() - 1) as u16
    }
    pub fn f(&mut self, v: f64) -> u16 {
        self.bits(v.to_bits() as i64)
    }
    pub fn entry(&mut self, name: &str) -> &mut Code {
        self.entries.push(Code {
            name: name.into(),
            ins: Vec::new(),
        });
        self.entries.last_mut().unwrap()
    }
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = b"KIR1".to_vec();
        out.extend((self.slots.len() as u16).to_le_bytes());
        out.extend(&self.slots);
        out.extend(self.inputs.to_le_bytes());
        out.extend((self.consts.len() as u32).to_le_bytes());
        for c in &self.consts {
            out.extend(c.to_le_bytes());
        }
        out.extend((self.entries.len() as u16).to_le_bytes());
        for e in &self.entries {
            out.push(e.name.len() as u8);
            out.extend(e.name.as_bytes());
            out.extend((e.ins.len() as u32).to_le_bytes());
            for [op, ty, a, b, c] in &e.ins {
                out.push(*op as u8);
                out.push(*ty as u8);
                out.extend(a.to_le_bytes());
                out.extend(b.to_le_bytes());
                out.extend(c.to_le_bytes());
            }
        }
        out
    }
}
