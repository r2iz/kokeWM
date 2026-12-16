// SPDX-License-Identifier: GPL-3.0-or-later
//! The table's own checks: every cell of m5a-tables 5.3 has one row, every row names tests
//! that exist, a row has a test of the gate without the GPU (but the few only the TTY loop
//! shows), and every test of this module proves a row.

use std::collections::BTreeSet;

use super::rows::ROWS;
use super::{Gate, Source, Table};

/// The events of the holds' table (m5a-tables 3.2), and the two kinds of cells that never
/// happen: those of a frame queued (a flip pending) and those of a frame drawn and not queued.
fn holds_ids() -> Vec<String> {
    let mut ids: Vec<String> = (1..=19).map(|n| format!("H-E{n}")).collect();
    ids.extend(["H-never-queued", "H-never-prep"].map(String::from));
    ids
}

/// The events of VRR's four stages (m5a-tables 4.4).
fn vrr_ids() -> Vec<String> {
    (1..=15).map(|n| format!("V-E{n}")).collect()
}

/// `KmsOrder`'s operations (m5a-tables 5.3 (1)); each row covers the operation's four
/// columns.
const KMS_ORDER_OPS: [&str; 6] = [
    "present",
    "try_vrr",
    "switch_color",
    "turn_off",
    "test",
    "apply",
];

/// The failure points (m5a-tables 5.3 (2)), the queue's and the cursor's split by their
/// errors and points.
const FAILURES: [&str; 18] = [
    "F-prepare-format",
    "F-prepare-export",
    "F-test-refused",
    "F-test-unavailable",
    "F-queue-eacces",
    "F-queue-ebusy",
    "F-queue-inactive",
    "F-flip-never",
    "F-flip-late",
    "F-flip-after-abandon",
    "F-cursor-claim",
    "F-cursor-allocate",
    "F-cursor-export",
    "F-cursor-copy",
    "F-cursor-test",
    "F-overlay-all",
    "F-apply-midway",
    "F-rollback",
];

/// The crossing events and the columns they cross (m5a-tables 5.3 (3)).
const CROSSING_EVENTS: [&str; 7] = [
    "capture", "lock", "color", "rebuild", "vt", "dpms", "hotplug",
];
const CROSSING_COLUMNS: [&str; 4] = ["primary", "overlay", "cursor", "vrr"];

/// Several outputs (m5a-tables 5.3 (4)).
const MULTI_OUTPUT: [&str; 3] = ["M-same-buffer", "M-window-across", "M-cursor-across"];

/// The six points of the IPC loss injection and the census (m5a-tables 5.3 (5)).
const INJECTION: [&str; 7] = [
    "I-before-prepare",
    "I-before-queue",
    "I-after-queue",
    "I-before-replace",
    "I-during-pause",
    "I-during-dpms-off",
    "I-census-20",
];

/// The ids every table must have, by table.
fn expected() -> Vec<(Table, Vec<String>)> {
    let crossings = CROSSING_EVENTS
        .iter()
        .flat_map(|e| CROSSING_COLUMNS.iter().map(move |c| format!("X-{e}/{c}")))
        .collect();
    let strings = |ids: &[&str]| ids.iter().map(|&id| id.to_owned()).collect();
    vec![
        (Table::Holds, holds_ids()),
        (Table::Vrr, vrr_ids()),
        (
            Table::KmsOrder,
            KMS_ORDER_OPS.iter().map(|op| format!("K-{op}")).collect(),
        ),
        (Table::Failures, strings(&FAILURES)),
        (Table::Crossings, crossings),
        (Table::MultiOutput, strings(&MULTI_OUTPUT)),
        (Table::Injection, strings(&INJECTION)),
    ]
}

#[test]
fn every_cell_of_the_tables_has_one_row() {
    let mut seen = BTreeSet::new();
    for row in ROWS {
        assert!(seen.insert(row.id), "{} has two rows", row.id);
    }
    for (table, ids) in expected() {
        let rows: BTreeSet<&str> = ROWS
            .iter()
            .filter(|row| row.table == table)
            .map(|row| row.id)
            .collect();
        let ids: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
        assert_eq!(rows, ids, "the rows of {table:?}");
    }
}

#[test]
fn every_row_says_what_it_expects() {
    for row in ROWS {
        assert!(!row.case.trim().is_empty(), "{}", row.id);
    }
}

#[test]
fn every_proof_names_a_test_of_its_file() {
    for row in ROWS {
        assert!(!row.proofs.is_empty(), "{} runs without a test", row.id);
        for proof in row.proofs {
            assert!(
                proof.source.tests().contains(&proof.test),
                "{}: no test {} in {:?}",
                row.id,
                proof.test,
                proof.source
            );
        }
    }
}

/// The rows whose subject only the TTY loop on the GPU rig shows: two heads deciding from
/// one scene, the census over device rebuilds (`TtyApp` holds a Vulkan renderer, so no L2
/// builds it; J-1822), and a configuration's prepare after a loss, which the loop's
/// configuration rebuilds the device before (J-2107; the device's rebuild is the app's).
const GPU_ONLY: [&str; 3] = ["M-window-across", "I-census-20", "I-before-prepare"];

/// A row is shown by the gate run before every commit, not only on the GPU, but for
/// [`GPU_ONLY`]'s rows, which have no such test.
#[test]
fn a_row_has_a_test_without_the_gpu() {
    for id in GPU_ONLY {
        assert!(ROWS.iter().any(|row| row.id == id), "{id} is a row");
    }
    for row in ROWS {
        let checked = row.proofs.iter().any(|p| p.source.gate() == Gate::Check);
        assert_eq!(checked, !GPU_ONLY.contains(&row.id), "{}", row.id);
    }
}

/// Every test of this module's files proves a row: none runs outside the table.
#[test]
fn every_test_of_this_module_proves_a_row() {
    let proved: Vec<(Source, &str)> = ROWS
        .iter()
        .flat_map(|row| row.proofs)
        .map(|p| (p.source, p.test))
        .collect();
    for source in Source::ALL.into_iter().filter(|s| s.is_own()) {
        let tests = source.tests();
        assert!(!tests.is_empty(), "{source:?} has no test");
        for test in tests {
            assert!(
                proved.contains(&(source, test)),
                "{source:?}: {test} proves no row"
            );
        }
    }
}
