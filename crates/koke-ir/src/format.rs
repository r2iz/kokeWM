// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading KIR1's bytes into its parts, before any meaning is checked.

use crate::{IrError, Ty};

/// One instruction as written: op, type, three operands.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RawIns {
    pub op: u8,
    pub ty: u8,
    pub abc: [u16; 3],
}

pub(crate) struct RawEntry {
    pub name: String,
    pub ins: Vec<RawIns>,
}

pub(crate) struct RawProgram {
    pub slots: Vec<Ty>,
    pub inputs: usize,
    pub consts: Vec<i64>,
    pub entries: Vec<RawEntry>,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], IrError> {
        if self.0.len() < n {
            return Err(IrError::Truncated);
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], IrError> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, IrError> {
        Ok(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, IrError> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, IrError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    /// `count` records of `size` bytes, taken whole before anything is allocated for them
    /// (a count the bytes cannot hold is a short program, not an allocation).
    fn records(&mut self, count: usize, size: usize) -> Result<&'a [u8], IrError> {
        self.take(count.checked_mul(size).ok_or(IrError::Truncated)?)
    }
}

fn le16(low: u8, high: u8) -> u16 {
    u16::from_le_bytes([low, high])
}

/// Splits KIR1 into its header, constants and entries (m7-plan 4.3; the layout is in the
/// crate's documentation).
pub(crate) fn read(code: &[u8]) -> Result<RawProgram, IrError> {
    let mut r = Reader(code);
    if r.take(4)? != b"KIR1" {
        return Err(IrError::NotKir1);
    }
    let slot_count = r.u16()? as usize;
    let slots = r
        .take(slot_count)?
        .iter()
        .enumerate()
        .map(|(slot, &code)| Ty::from_code(code).ok_or(IrError::UnknownSlotType { slot, code }))
        .collect::<Result<Vec<_>, _>>()?;
    let inputs = r.u16()? as usize;
    let const_count = r.u32()? as usize;
    let consts = r
        .records(const_count, 8)?
        .as_chunks::<8>()
        .0
        .iter()
        .map(|&c| i64::from_le_bytes(c))
        .collect();
    let entry_count = r.u16()? as usize;
    let mut entries = Vec::new();
    for _ in 0..entry_count {
        let len = r.u8()? as usize;
        let name = std::str::from_utf8(r.take(len)?)
            .ok()
            .filter(|n| !n.is_empty())
            .ok_or(IrError::BadEntryName)?
            .to_owned();
        let count = r.u32()? as usize;
        let ins = r
            .records(count, 8)?
            .as_chunks::<8>()
            .0
            .iter()
            .map(|i| RawIns {
                op: i[0],
                ty: i[1],
                abc: [le16(i[2], i[3]), le16(i[4], i[5]), le16(i[6], i[7])],
            })
            .collect();
        entries.push(RawEntry { name, ins });
    }
    if !r.0.is_empty() {
        return Err(IrError::TrailingBytes(r.0.len()));
    }
    Ok(RawProgram {
        slots,
        inputs,
        consts,
        entries,
    })
}
