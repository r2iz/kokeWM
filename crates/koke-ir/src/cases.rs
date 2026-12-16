// SPDX-License-Identifier: GPL-3.0-or-later
//! The atoms' cases: one per combination of the discrete facts a declaration branches on.

use thiserror::Error;

/// Why a declaration's cases do not cover its atoms.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CaseError {
    /// Not exactly 2^atoms cases.
    #[error("{atoms} atoms take {expected} cases; there are {found}")]
    Count {
        /// The atoms.
        atoms: u32,
        /// 2^atoms.
        expected: usize,
        /// The cases given.
        found: usize,
    },
    /// A mask names an atom past the last.
    #[error("the mask {0:#x} names an atom past the last")]
    MaskRange(u32),
    /// Two cases have one mask.
    #[error("the mask {0:#x} comes twice")]
    Duplicate(u32),
    /// More atoms than a u32 mask holds.
    #[error("{0} atoms do not fit a mask")]
    TooManyAtoms(u32),
}

/// Which case each combination of the atoms runs (bit i of a combination: atom i holds).
#[derive(Debug, Clone)]
pub struct CaseTable {
    atoms: u32,
    by_mask: Vec<usize>,
}

impl CaseTable {
    /// Takes the cases' masks in their order: exactly 2^`atoms` of them, each below 2^`atoms`
    /// and distinct, so that every combination has exactly one case.
    pub fn new(atoms: u32, masks: &[u32]) -> Result<CaseTable, CaseError> {
        if atoms >= u32::BITS {
            return Err(CaseError::TooManyAtoms(atoms));
        }
        let expected = 1usize << atoms;
        if masks.len() != expected {
            return Err(CaseError::Count {
                atoms,
                expected,
                found: masks.len(),
            });
        }
        let mut by_mask = vec![usize::MAX; expected];
        for (case, &mask) in masks.iter().enumerate() {
            let at = by_mask
                .get_mut(mask as usize)
                .ok_or(CaseError::MaskRange(mask))?;
            if *at != usize::MAX {
                return Err(CaseError::Duplicate(mask));
            }
            *at = case;
        }
        Ok(CaseTable { atoms, by_mask })
    }

    /// The number of atoms.
    pub fn atoms(&self) -> u32 {
        self.atoms
    }

    /// The case (its place in the order given) for the atoms that hold; `None` when
    /// `holds` names an atom past the last.
    pub fn case(&self, holds: u32) -> Option<usize> {
        self.by_mask.get(holds as usize).copied()
    }
}
