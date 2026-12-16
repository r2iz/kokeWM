// SPDX-License-Identifier: GPL-3.0-or-later
//! Why a program or an interface is refused.

use thiserror::Error;

/// A program kokeWM does not take (the reading and the check), or an interface with bad names.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum IrError {
    /// The bytes do not start with `KIR1`.
    #[error("not a KIR1 program")]
    NotKir1,
    /// The bytes end inside a part.
    #[error("the program ends early")]
    Truncated,
    /// Bytes follow the last entry.
    #[error("{0} bytes follow the last entry")]
    TrailingBytes(usize),
    /// A slot's type byte is none of KIR1's.
    #[error("slot {slot} has the unknown type {code}")]
    UnknownSlotType {
        /// The slot's place.
        slot: usize,
        /// Its type byte.
        code: u8,
    },
    /// An entry's name is empty or not UTF-8.
    #[error("an entry's name is empty or not UTF-8")]
    BadEntryName,
    /// The program's slots are not the interface's (in number or type).
    #[error("the program's slots are not the interface's")]
    SlotMismatch,
    /// The program reads another number of inputs than the interface gives.
    #[error("the program has {found} inputs; the interface has {expected}")]
    InputCount {
        /// The interface's.
        expected: usize,
        /// The program's.
        found: usize,
    },
    /// An entry the interface does not name.
    #[error("entry {0} is not one of the interface's")]
    UnknownEntry(String),
    /// An entry comes twice.
    #[error("entry {0} comes twice")]
    DuplicateEntry(String),
    /// A required entry is not there.
    #[error("the required entry {0} is missing")]
    MissingEntry(String),
    /// An instruction breaks a rule.
    #[error("entry {entry}, instruction {at}: {problem}")]
    Instruction {
        /// The entry's name.
        entry: String,
        /// The instruction's place in it.
        at: usize,
        /// The rule.
        problem: Problem,
    },
    /// An output entry does not store one of the slots.
    #[error("entry {entry} does not store {slot}")]
    MissingStore {
        /// The entry's name.
        entry: String,
        /// The slot's name.
        slot: String,
    },
    /// An entry's weighted cost is over its cap.
    #[error("entry {entry} costs {cost} units, over its cap of {cap}")]
    OverCost {
        /// The entry's name.
        entry: String,
        /// Its cost.
        cost: u64,
        /// The interface's cap for it.
        cap: u32,
    },
    /// An interface's name is empty or longer than 255 bytes.
    #[error("the name {0:?} is empty or longer than 255 bytes")]
    BadName(String),
    /// An interface's name is used twice (inputs and slots share one namespace).
    #[error("the name {0} is used twice")]
    DuplicateName(String),
    /// An interface has more than 65,535 inputs or slots.
    #[error("an interface has more than 65535 inputs or slots")]
    TooMany,
}

/// The rule one instruction breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Problem {
    /// The op is none of KIR1's, or it does not take the type.
    #[error("op {op} does not exist with type {ty}")]
    UnknownOp {
        /// The op byte.
        op: u8,
        /// The type byte.
        ty: u8,
    },
    /// An operand is not an earlier instruction's value (a store has none).
    #[error("operand {0} is not an earlier value")]
    NotEarlier(u16),
    /// An operand's type is not the one the op takes.
    #[error("an operand has the wrong type")]
    OperandType,
    /// An operand field the op does not read is not 0.
    #[error("an unused operand field is not 0")]
    UnusedOperand,
    /// The constant does not exist.
    #[error("constant {0} does not exist")]
    ConstIndex(u16),
    /// The constant's bits are no value of the instruction's type.
    #[error("constant {0} is no value of its type")]
    ConstValue(u16),
    /// The input does not exist.
    #[error("input {0} does not exist")]
    InputIndex(u16),
    /// The slot does not exist.
    #[error("slot {0} does not exist")]
    SlotIndex(u16),
    /// The slot has another type.
    #[error("slot {0} has another type")]
    SlotType(u16),
    /// The slot is stored twice.
    #[error("slot {0} is stored twice")]
    StoredTwice(u16),
    /// An instruction that is no store follows a store.
    #[error("an instruction follows a store")]
    AfterStore,
    /// An output entry loads a slot.
    #[error("an output entry loads a slot")]
    LoadInOutputEntry,
    /// A start entry reads a per-frame input or a slot a frame entry stores.
    #[error("a start entry reads a per-frame value")]
    StartReadsFrame,
    /// An i32 division's divisor is not a constant.
    #[error("an i32 divisor is not a constant")]
    DivisorNotConstant,
    /// An i32 division's constant divisor is 0 or -1.
    #[error("the i32 divisor {0} is refused")]
    DivisorRefused(i32),
}
