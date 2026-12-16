// SPDX-License-Identifier: GPL-3.0-or-later
//! The check of a read program against an interface (m7-plan 4.3's list), which also turns
//! it into the solver's code.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::cost::weight;
use crate::format::{self, RawEntry, RawIns, RawProgram};
use crate::interface::{EntrySpec, InputClass, Interface, Phase, Stores};
use crate::math::flush;
use crate::op::Op;
use crate::solve::X;
use crate::{IrError, Problem, Ty};

/// Each checked program's identity, so that an [`Entry`] runs only in its own program (a
/// clone is the same program).
static NEXT_PROGRAM: AtomicU64 = AtomicU64::new(0);

/// A checked program: every entry the interface allows, typed, bounded by its cap.
#[derive(Debug, Clone)]
pub struct Program {
    id: u64,
    slots: Vec<Ty>,
    inputs: usize,
    entries: Vec<CheckedEntry>,
}

/// One of a program's entries, to run with [`Solver::run`](crate::Solver::run). It belongs
/// to the program that gave it: another program (a reloaded one too) refuses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    program: u64,
    at: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct CheckedEntry {
    name: String,
    /// The value instructions; instruction i's value is register i.
    pub(crate) code: Vec<X>,
    /// (slot, register), in the program's order.
    pub(crate) stores: Vec<(u16, u16)>,
    /// The stores whose values must be finite, in the program's order.
    pub(crate) watched: Vec<(u16, u16)>,
    cost: u64,
}

impl Program {
    /// Reads KIR1 and checks it against `interface`: known ops of known types, operands that
    /// are earlier values of the types the op takes, constants, inputs and slots in range,
    /// stores last and once per slot, the entries the interface names (each once, the
    /// required ones there), start entries reading no per-frame value, output entries
    /// storing every slot, i32 divisions by constants other than 0 and -1, and each entry's
    /// weighted cost within its cap.
    pub fn check(code: &[u8], interface: &Interface) -> Result<Program, IrError> {
        let raw = format::read(code)?;
        if raw.slots.len() != interface.slots.len()
            || raw
                .slots
                .iter()
                .zip(&interface.slots)
                .any(|(&t, s)| t != s.ty)
        {
            return Err(IrError::SlotMismatch);
        }
        if raw.inputs != interface.inputs.len() {
            return Err(IrError::InputCount {
                expected: interface.inputs.len(),
                found: raw.inputs,
            });
        }
        let mut specs = Vec::with_capacity(raw.entries.len());
        let mut present = vec![false; interface.entries.len()];
        for entry in &raw.entries {
            let at = interface
                .spec(&entry.name)
                .ok_or_else(|| IrError::UnknownEntry(entry.name.clone()))?;
            if std::mem::replace(&mut present[at], true) {
                return Err(IrError::DuplicateEntry(entry.name.clone()));
            }
            specs.push(&interface.entries[at]);
        }
        if let Some(missing) = interface
            .entries
            .iter()
            .zip(&present)
            .find(|(spec, here)| spec.required && !**here)
        {
            return Err(IrError::MissingEntry(missing.0.name.clone()));
        }
        let mut frame_stored = vec![false; raw.slots.len()];
        for (entry, spec) in raw.entries.iter().zip(&specs) {
            if spec.phase == Phase::Frame {
                for ins in entry.ins.iter().filter(|i| i.op == STORE) {
                    if let Some(s) = frame_stored.get_mut(ins.abc[0] as usize) {
                        *s = true;
                    }
                }
            }
        }
        let entries = raw
            .entries
            .iter()
            .zip(&specs)
            .map(|(entry, spec)| {
                EntryCheck {
                    raw: &raw,
                    interface,
                    spec,
                    frame_stored: &frame_stored,
                    code: Vec::with_capacity(entry.ins.len()),
                    types: Vec::with_capacity(entry.ins.len()),
                    stores: Vec::new(),
                    stored: vec![false; raw.slots.len()],
                }
                .run(entry)
            })
            .collect::<Result<_, _>>()?;
        Ok(Program {
            id: NEXT_PROGRAM.fetch_add(1, Ordering::Relaxed),
            slots: raw.slots,
            inputs: raw.inputs,
            entries,
        })
    }

    /// The entry of this name, if the program has it.
    pub fn entry(&self, name: &str) -> Option<Entry> {
        self.entries
            .iter()
            .position(|e| e.name == name)
            .map(|at| Entry {
                program: self.id,
                at,
            })
    }

    /// The entry's weighted cost in units (0 for an entry of another program).
    pub fn cost(&self, entry: Entry) -> u64 {
        self.checked(entry).map_or(0, |e| e.cost)
    }

    /// The entry's checked code, if it is one of this program's.
    pub(crate) fn checked(&self, entry: Entry) -> Option<&CheckedEntry> {
        if entry.program == self.id {
            self.entries.get(entry.at)
        } else {
            None
        }
    }

    /// The slots' types (the interface's).
    pub fn slots(&self) -> &[Ty] {
        &self.slots
    }

    /// How many inputs a run takes.
    pub fn inputs(&self) -> usize {
        self.inputs
    }

    /// A state of the program's shape with every slot 0 (false, 0, +0).
    pub fn new_state(&self) -> Vec<f64> {
        vec![0.0; self.slots.len()]
    }
}

const STORE: u8 = 4;

struct EntryCheck<'a> {
    raw: &'a RawProgram,
    interface: &'a Interface,
    spec: &'a EntrySpec,
    frame_stored: &'a [bool],
    code: Vec<X>,
    types: Vec<Ty>,
    stores: Vec<(u16, u16)>,
    stored: Vec<bool>,
}

impl EntryCheck<'_> {
    fn run(mut self, entry: &RawEntry) -> Result<CheckedEntry, IrError> {
        let fail = |at: usize, problem: Problem| IrError::Instruction {
            entry: entry.name.clone(),
            at,
            problem,
        };
        let mut cost = 0u64;
        for (at, ins) in entry.ins.iter().enumerate() {
            let (op, ty) = known(ins).map_err(|p| fail(at, p))?;
            self.instruction(op, ty, ins).map_err(|p| fail(at, p))?;
            cost += u64::from(weight(op, ty));
        }
        if self.spec.stores == Stores::EverySlot
            && let Some(slot) = self.stored.iter().position(|s| !s)
        {
            return Err(IrError::MissingStore {
                entry: entry.name.clone(),
                slot: self.interface.slots[slot].name.clone(),
            });
        }
        if cost > u64::from(self.spec.cost_cap) {
            return Err(IrError::OverCost {
                entry: entry.name.clone(),
                cost,
                cap: self.spec.cost_cap,
            });
        }
        let watched = self
            .stores
            .iter()
            .copied()
            .filter(|&(slot, _)| self.spec.watch.contains(&usize::from(slot)))
            .collect();
        Ok(CheckedEntry {
            name: entry.name.clone(),
            code: self.code,
            stores: self.stores,
            watched,
            cost,
        })
    }

    fn instruction(&mut self, op: Op, ty: Ty, ins: &RawIns) -> Result<(), Problem> {
        if !self.stores.is_empty() && op != Op::Store {
            return Err(Problem::AfterStore);
        }
        if ins.abc[op.arity()..].iter().any(|&v| v != 0) {
            return Err(Problem::UnusedOperand);
        }
        let [a, b, c] = ins.abc;
        let x = match op {
            Op::Store => return self.store(ty, a, b),
            Op::Const => self.constant(ty, a)?,
            Op::Load => self.load(ty, a)?,
            Op::Input => self.input(a)?,
            Op::Add | Op::Sub | Op::Mul if ty == Ty::I32 => {
                self.operands(&[(a, Ty::I32), (b, Ty::I32)])?;
                match op {
                    Op::Add => X::AddI(a, b),
                    Op::Sub => X::SubI(a, b),
                    _ => X::MulI(a, b),
                }
            }
            Op::Div | Op::Rem if ty == Ty::I32 => {
                self.operands(&[(a, Ty::I32), (b, Ty::I32)])?;
                let d = self.divisor(b)?;
                if op == Op::Div {
                    X::DivI(a, d)
                } else {
                    X::RemI(a, d)
                }
            }
            Op::Neg if ty == Ty::I32 => {
                self.operands(&[(a, Ty::I32)])?;
                X::NegI(a)
            }
            Op::Lt | Op::Le | Op::Eq | Op::Ne => {
                let t = self.value(a)?;
                let ordered = matches!(op, Op::Lt | Op::Le);
                if ordered && t == Ty::Bool {
                    return Err(Problem::OperandType);
                }
                self.operands(&[(b, t)])?;
                match op {
                    Op::Lt => X::Lt(a, b),
                    Op::Le => X::Le(a, b),
                    Op::Eq => X::Eq(a, b),
                    _ => X::Ne(a, b),
                }
            }
            Op::And | Op::Or => {
                self.operands(&[(a, Ty::Bool), (b, Ty::Bool)])?;
                if op == Op::And {
                    X::And(a, b)
                } else {
                    X::Or(a, b)
                }
            }
            Op::Not => {
                self.operands(&[(a, Ty::Bool)])?;
                X::Not(a)
            }
            Op::Select => {
                self.operands(&[(a, Ty::Bool), (b, ty), (c, ty)])?;
                X::Select(a, b, c)
            }
            Op::I2F => {
                self.operands(&[(a, Ty::I32)])?;
                X::I2F(a)
            }
            Op::Clamp => {
                self.operands(&[(a, Ty::F64), (b, Ty::F64), (c, Ty::F64)])?;
                X::Clamp(a, b, c)
            }
            _ if op.arity() == 2 => {
                self.operands(&[(a, Ty::F64), (b, Ty::F64)])?;
                match op {
                    Op::Add => X::AddF(a, b),
                    Op::Sub => X::SubF(a, b),
                    Op::Mul => X::MulF(a, b),
                    Op::Div => X::DivF(a, b),
                    Op::Hypot => X::Hypot(a, b),
                    Op::Min => X::Min(a, b),
                    Op::Max => X::Max(a, b),
                    Op::Atan2 => X::Atan2(a, b),
                    _ => X::RemEuclid(a, b),
                }
            }
            _ => {
                self.operands(&[(a, Ty::F64)])?;
                match op {
                    Op::Neg => X::NegF(a),
                    Op::Sqrt => X::Sqrt(a),
                    Op::Abs => X::Abs(a),
                    Op::Floor => X::Floor(a),
                    Op::Sin => X::Sin(a),
                    Op::Cos => X::Cos(a),
                    Op::Exp => X::Exp(a),
                    Op::Tan => X::Tan(a),
                    Op::RoundEven => X::RoundEven(a),
                    _ => X::RoundAway(a),
                }
            }
        };
        self.code.push(x);
        self.types.push(ty);
        Ok(())
    }

    /// The type of register `r`, which must be an earlier value.
    fn value(&self, r: u16) -> Result<Ty, Problem> {
        self.types
            .get(r as usize)
            .copied()
            .ok_or(Problem::NotEarlier(r))
    }

    fn operands(&self, wanted: &[(u16, Ty)]) -> Result<(), Problem> {
        for &(r, ty) in wanted {
            if self.value(r)? != ty {
                return Err(Problem::OperandType);
            }
        }
        Ok(())
    }

    fn constant(&self, ty: Ty, index: u16) -> Result<X, Problem> {
        let bits = *self
            .raw
            .consts
            .get(index as usize)
            .ok_or(Problem::ConstIndex(index))?;
        let value = match ty {
            Ty::F64 => flush(f64::from_bits(bits as u64)),
            Ty::I32 => f64::from(i32::try_from(bits).map_err(|_| Problem::ConstValue(index))?),
            Ty::Bool => match bits {
                0 => 0.0,
                1 => 1.0,
                _ => return Err(Problem::ConstValue(index)),
            },
        };
        Ok(X::Value(value))
    }

    fn load(&self, ty: Ty, slot: u16) -> Result<X, Problem> {
        if self.spec.stores == Stores::EverySlot {
            return Err(Problem::LoadInOutputEntry);
        }
        let slot_ty = *self
            .raw
            .slots
            .get(slot as usize)
            .ok_or(Problem::SlotIndex(slot))?;
        if slot_ty != ty {
            return Err(Problem::SlotType(slot));
        }
        if self.spec.phase == Phase::Start && self.frame_stored[slot as usize] {
            return Err(Problem::StartReadsFrame);
        }
        Ok(match ty {
            Ty::F64 => X::LoadF(slot),
            Ty::I32 => X::LoadI(slot),
            Ty::Bool => X::LoadB(slot),
        })
    }

    fn input(&self, index: u16) -> Result<X, Problem> {
        let input = self
            .interface
            .inputs
            .get(index as usize)
            .ok_or(Problem::InputIndex(index))?;
        if self.spec.phase == Phase::Start && input.class == InputClass::Frame {
            return Err(Problem::StartReadsFrame);
        }
        Ok(X::Input(index))
    }

    fn store(&mut self, ty: Ty, slot: u16, value: u16) -> Result<(), Problem> {
        let slot_ty = *self
            .raw
            .slots
            .get(slot as usize)
            .ok_or(Problem::SlotIndex(slot))?;
        if slot_ty != ty {
            return Err(Problem::SlotType(slot));
        }
        if self.stored[slot as usize] {
            return Err(Problem::StoredTwice(slot));
        }
        self.operands(&[(value, ty)])?;
        self.stored[slot as usize] = true;
        self.stores.push((slot, value));
        Ok(())
    }

    /// An i32 divisor: a constant instruction's value other than 0 and -1 (-1 would let
    /// i32::MIN / -1 through at run time, where C# throws).
    fn divisor(&self, r: u16) -> Result<i32, Problem> {
        match self.code[r as usize] {
            X::Value(v) => {
                let d = v as i32;
                if d == 0 || d == -1 {
                    Err(Problem::DivisorRefused(d))
                } else {
                    Ok(d)
                }
            }
            _ => Err(Problem::DivisorNotConstant),
        }
    }
}

fn known(ins: &RawIns) -> Result<(Op, Ty), Problem> {
    let unknown = Problem::UnknownOp {
        op: ins.op,
        ty: ins.ty,
    };
    let op = Op::from_code(ins.op).ok_or(unknown)?;
    let ty = Ty::from_code(ins.ty).ok_or(unknown)?;
    if op.takes(ty) {
        Ok((op, ty))
    } else {
        Err(unknown)
    }
}
