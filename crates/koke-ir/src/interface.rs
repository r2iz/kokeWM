// SPDX-License-Identifier: GPL-3.0-or-later
//! What the caller expects of a program: its inputs, its slots and its entries.

use std::collections::HashSet;
use std::ops::Range;

use crate::{IrError, Ty};

/// When an input's value is known: once when the program's use starts, or anew every time
/// a per-frame entry runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InputClass {
    Start,
    Frame,
}

/// One input of a program, by its place in the interface.
#[derive(Debug, Clone)]
pub struct Input {
    pub(crate) name: String,
    pub(crate) class: InputClass,
}

impl Input {
    /// An input fixed for the run (an effect's start symbol, a config value, a start output):
    /// start entries may read it.
    pub fn start(name: &str) -> Input {
        Input {
            name: name.into(),
            class: InputClass::Start,
        }
    }

    /// An input that changes from frame to frame (time, a driven value): start entries
    /// may not read it.
    pub fn frame(name: &str) -> Input {
        Input {
            name: name.into(),
            class: InputClass::Frame,
        }
    }
}

/// One slot of a program's state or outputs, by its place.
#[derive(Debug, Clone)]
pub struct Slot {
    pub(crate) name: String,
    pub(crate) ty: Ty,
}

impl Slot {
    /// A slot holding values of `ty`.
    pub fn new(name: &str, ty: Ty) -> Slot {
        Slot {
            name: name.into(),
            ty,
        }
    }
}

/// When an entry runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Once, when the program's use starts: it may read only start inputs and the slots no
    /// frame entry stores, so that what it gives never depends on a per-frame value.
    Start,
    /// Any number of times (every frame, every simulation step, every event).
    Frame,
}

/// What an entry does with the slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stores {
    /// The slots are its outputs: it stores every one exactly once and loads none.
    EverySlot,
    /// The slots are a state: it loads any and stores some, each at most once.
    AnySlot,
}

/// An entry the caller may run: its name in the program and its rules.
#[derive(Debug, Clone)]
pub struct EntrySpec {
    pub(crate) name: String,
    pub(crate) phase: Phase,
    pub(crate) stores: Stores,
    pub(crate) cost_cap: u32,
    pub(crate) required: bool,
    /// The slots whose stored f64 values must be finite.
    pub(crate) watch: Range<usize>,
}

impl EntrySpec {
    /// A required entry whose stored f64 values must be finite, costing at most `cost_cap`
    /// units (the crate's weights).
    pub fn new(name: &str, phase: Phase, stores: Stores, cost_cap: u32) -> EntrySpec {
        EntrySpec {
            name: name.into(),
            phase,
            stores,
            cost_cap,
            required: true,
            watch: 0..usize::MAX,
        }
    }

    /// The program may leave the entry out.
    pub fn optional(mut self) -> EntrySpec {
        self.required = false;
        self
    }

    /// The entry stores NaN and infinities as they come instead of faulting on them.
    pub fn without_finite_watch(mut self) -> EntrySpec {
        self.watch = 0..0;
        self
    }

    /// Only the entry's stores to `slots` must be finite; it stores NaN and infinities in the
    /// other slots as they come (a value the caller passes on unread, say, whose use is
    /// watched where it is used).
    pub fn watch_slots(mut self, slots: Range<usize>) -> EntrySpec {
        self.watch = slots;
        self
    }
}

/// The shape a program must have: the caller's inputs, slots and entries. Names are for
/// diagnostics and must be distinct (an input and a slot may not share one either).
#[derive(Debug, Clone)]
pub struct Interface {
    pub(crate) inputs: Vec<Input>,
    pub(crate) slots: Vec<Slot>,
    pub(crate) entries: Vec<EntrySpec>,
}

/// KIR1's counts are u16 and an entry's name is at most 255 bytes.
const MAX_NAME: usize = 255;
const MAX_COUNT: usize = u16::MAX as usize;

impl Interface {
    /// Checks the names: each 1..=255 bytes, inputs and slots all distinct, entries distinct.
    pub fn new(
        inputs: Vec<Input>,
        slots: Vec<Slot>,
        entries: Vec<EntrySpec>,
    ) -> Result<Interface, IrError> {
        let values = inputs
            .iter()
            .map(|i| &i.name)
            .chain(slots.iter().map(|s| &s.name));
        distinct(values)?;
        distinct(entries.iter().map(|e| &e.name))?;
        if inputs.len() > MAX_COUNT || slots.len() > MAX_COUNT {
            return Err(IrError::TooMany);
        }
        Ok(Interface {
            inputs,
            slots,
            entries,
        })
    }

    pub(crate) fn spec(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.name == name)
    }
}

fn distinct<'a>(names: impl Iterator<Item = &'a String>) -> Result<(), IrError> {
    let mut seen = HashSet::new();
    for name in names {
        if name.is_empty() || name.len() > MAX_NAME {
            return Err(IrError::BadName(name.clone()));
        }
        if !seen.insert(name.as_str()) {
            return Err(IrError::DuplicateName(name.clone()));
        }
    }
    Ok(())
}
