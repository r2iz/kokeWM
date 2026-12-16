// SPDX-License-Identifier: GPL-3.0-or-later
//! A tiny KIR1 writer for the tests (koke-ir's format: its crate documentation): programs of
//! one entry whose slots and inputs are all f64.

/// One entry's instructions, its slots, inputs and constants.
pub(crate) struct Kir {
    slots: u16,
    inputs: u16,
    constants: Vec<f64>,
    code: Vec<[u16; 4]>,
}

impl Kir {
    /// An entry of `slots` slots reading `inputs` inputs.
    pub(crate) fn new(slots: u16, inputs: u16) -> Self {
        Self {
            slots,
            inputs,
            constants: Vec::new(),
            code: Vec::new(),
        }
    }

    fn push(&mut self, op: u16, a: u16, b: u16, c: u16) -> u16 {
        self.code.push([op, a, b, c]);
        u16::try_from(self.code.len() - 1).expect("a short program")
    }

    /// Input `i`'s register.
    pub(crate) fn input(&mut self, i: u16) -> u16 {
        self.push(3, i, 0, 0)
    }

    /// A constant's register.
    pub(crate) fn constant(&mut self, value: f64) -> u16 {
        self.constants.push(value);
        let at = u16::try_from(self.constants.len() - 1).expect("few constants");
        self.push(1, at, 0, 0)
    }

    /// `a + b`'s register.
    pub(crate) fn add(&mut self, a: u16, b: u16) -> u16 {
        self.push(10, a, b, 0)
    }

    /// `a - b`'s register.
    pub(crate) fn sub(&mut self, a: u16, b: u16) -> u16 {
        self.push(11, a, b, 0)
    }

    /// `a * b`'s register.
    pub(crate) fn mul(&mut self, a: u16, b: u16) -> u16 {
        self.push(12, a, b, 0)
    }

    /// `sin(a)`'s register.
    pub(crate) fn sin(&mut self, a: u16) -> u16 {
        self.push(56, a, 0, 0)
    }

    /// Stores register `value` in `slot` (stores come last).
    pub(crate) fn store(&mut self, slot: u16, value: u16) {
        self.push(4, slot, value, 0);
    }

    /// The program's bytes, its entry named `entry`.
    pub(crate) fn bytes(&self, entry: &str) -> Vec<u8> {
        let mut out = b"KIR1".to_vec();
        out.extend(self.slots.to_le_bytes());
        out.extend(std::iter::repeat_n(0u8, usize::from(self.slots)));
        out.extend(self.inputs.to_le_bytes());
        out.extend(u32::try_from(self.constants.len()).unwrap().to_le_bytes());
        for c in &self.constants {
            out.extend(c.to_bits().to_le_bytes());
        }
        out.extend(1u16.to_le_bytes());
        out.push(u8::try_from(entry.len()).unwrap());
        out.extend(entry.as_bytes());
        out.extend(u32::try_from(self.code.len()).unwrap().to_le_bytes());
        for [op, a, b, c] in &self.code {
            out.push(u8::try_from(*op).unwrap());
            out.push(0);
            for v in [a, b, c] {
                out.extend(v.to_le_bytes());
            }
        }
        out
    }
}
