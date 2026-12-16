// SPDX-License-Identifier: GPL-3.0-or-later
//! The atoms' case table: exactly 2^atoms cases, distinct masks, a lookup that cannot panic.

use koke_ir::{CaseError, CaseTable};

#[test]
fn every_combination_of_the_atoms_finds_its_case() {
    let table = CaseTable::new(2, &[3, 0, 2, 1]).unwrap();
    assert_eq!(table.atoms(), 2);
    assert_eq!(table.case(0), Some(1));
    assert_eq!(table.case(1), Some(3));
    assert_eq!(table.case(2), Some(2));
    assert_eq!(table.case(3), Some(0));
    // A combination past the atoms has no case (and no panic).
    assert_eq!(table.case(4), None);
    assert_eq!(table.case(u32::MAX), None);
}

#[test]
fn no_atoms_means_one_case() {
    let table = CaseTable::new(0, &[0]).unwrap();
    assert_eq!(table.case(0), Some(0));
    assert_eq!(table.case(1), None);
    assert_eq!(
        CaseTable::new(0, &[]).unwrap_err(),
        CaseError::Count {
            atoms: 0,
            expected: 1,
            found: 0
        }
    );
}

#[test]
fn the_cases_must_be_exactly_two_to_the_atoms_with_distinct_masks_in_range() {
    assert_eq!(
        CaseTable::new(2, &[0, 1, 2]).unwrap_err(),
        CaseError::Count {
            atoms: 2,
            expected: 4,
            found: 3
        }
    );
    assert_eq!(
        CaseTable::new(1, &[0, 1, 1]).unwrap_err(),
        CaseError::Count {
            atoms: 1,
            expected: 2,
            found: 3
        }
    );
    assert_eq!(
        CaseTable::new(1, &[1, 1]).unwrap_err(),
        CaseError::Duplicate(1)
    );
    assert_eq!(
        CaseTable::new(1, &[0, 2]).unwrap_err(),
        CaseError::MaskRange(2)
    );
    assert_eq!(
        CaseTable::new(32, &[]).unwrap_err(),
        CaseError::TooManyAtoms(32)
    );
    // The count is checked before anything is allocated for the atoms.
    assert!(matches!(
        CaseTable::new(31, &[0]).unwrap_err(),
        CaseError::Count { .. }
    ));
}

#[test]
fn eight_atoms_take_256_cases() {
    let masks: Vec<u32> = (0..256).rev().collect();
    let table = CaseTable::new(8, &masks).unwrap();
    for holds in 0..256 {
        assert_eq!(table.case(holds), Some(255 - holds as usize));
    }
}
