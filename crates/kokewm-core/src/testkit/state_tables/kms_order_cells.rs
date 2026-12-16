// SPDX-License-Identifier: GPL-3.0-or-later
//! `KmsOrder`'s table (m5a-tables 5.3 (1)), cell by cell: each operation on a CRTC with its
//! flip pending, on an idle device, on an inactive device, and prepared in an older
//! configuration generation.

use crate::app::tty::kms_order::{Admission, ConfigGeneration, KmsOp, KmsOrder, Ready};

/// The CRTC the operations touch.
const CRTC: u32 = 51;
/// Another CRTC of the device.
const OTHER: u32 = 79;

/// The columns of the table: the device's state when the operation is asked for.
#[derive(Copy, Clone, Debug)]
enum Column {
    FlipPending,
    Idle,
    Inactive,
    Stale,
}

const COLUMNS: [Column; 4] = [
    Column::FlipPending,
    Column::Idle,
    Column::Inactive,
    Column::Stale,
];

/// An order in `column`'s state, and the generation an operation is prepared in.
fn order_in(column: Column) -> (KmsOrder, ConfigGeneration) {
    let mut order = KmsOrder::new();
    let generation = match column {
        Column::FlipPending => {
            order.flip_queued(CRTC);
            order.generation()
        }
        Column::Idle => order.generation(),
        Column::Inactive => {
            order.paused();
            order.generation()
        }
        Column::Stale => {
            let prepared = order.generation();
            order.hotplugged();
            prepared
        }
    };
    (order, generation)
}

/// What a cell expects of the operation.
#[derive(Copy, Clone, Debug)]
enum Cell {
    /// It runs now.
    Run,
    /// It is turned away with this answer, and nothing is kept.
    Away(Admission),
    /// It is kept until the CRTC's flip, then handed back to run.
    AfterFlip,
    /// It is kept while the device is inactive, and handed back after the activation, stale
    /// (the activation moved the generation on): it is prepared again.
    AfterActivation,
    /// `—`: the operation has no generation; a newer one changes nothing (it runs).
    NoGeneration,
    /// The configuration's turn: it runs (after the flip, if one is pending), and nothing
    /// else does until it ends; an apply moves the generation on.
    Turn,
}

/// An operation, as prepared in a configuration generation.
type Prepared = dyn Fn(ConfigGeneration) -> KmsOp;

/// Every operation the order hands back now, in order.
fn drained(order: &mut KmsOrder) -> Vec<Ready> {
    std::iter::from_fn(|| order.next_ready()).take(16).collect()
}

/// Asks for `op` in `column`'s state and checks `cell`.
fn check(name: &str, op: KmsOp, column: Column, cell: Cell, mut order: KmsOrder) {
    let at = format!("{name} / {column:?}");
    let admission = order.request(op);
    match cell {
        Cell::Run | Cell::NoGeneration => assert_eq!(admission, Admission::Run, "{at}"),
        Cell::Away(away) => {
            assert_eq!(admission, away, "{at}");
            assert!(drained(&mut order).is_empty(), "{at}: nothing kept");
        }
        Cell::AfterFlip => {
            assert_eq!(admission, Admission::Deferred, "{at}");
            assert!(drained(&mut order).is_empty(), "{at}: before the flip");
            order.flip_done(CRTC);
            assert_eq!(drained(&mut order), [Ready::Run(op)], "{at}");
        }
        Cell::AfterActivation => {
            assert_eq!(admission, Admission::Deferred, "{at}");
            assert!(drained(&mut order).is_empty(), "{at}: while inactive");
            order.activated();
            assert_eq!(drained(&mut order), [Ready::Stale(op)], "{at}");
        }
        Cell::Turn => {
            let flip_pending = matches!(column, Column::FlipPending);
            if flip_pending {
                assert_eq!(admission, Admission::Deferred, "{at}");
                assert!(drained(&mut order).is_empty(), "{at}: before the flip");
                order.flip_done(CRTC);
                assert_eq!(drained(&mut order), [Ready::Run(op)], "{at}");
            } else {
                assert_eq!(admission, Admission::Run, "{at}");
            }
            let before = order.generation();
            let present = KmsOp::Present { crtc: CRTC };
            let vrr = KmsOp::TryVrr {
                crtc: OTHER,
                on: true,
                generation: before,
            };
            assert_eq!(order.request(present), Admission::Deferred, "{at}");
            assert_eq!(order.request(vrr), Admission::Deferred, "{at}");
            assert!(drained(&mut order).is_empty(), "{at}: nothing in the turn");
            order.configured(true);
            assert_ne!(order.generation(), before, "{at}: applied");
            assert_eq!(
                drained(&mut order),
                [Ready::Run(present), Ready::Stale(vrr)],
                "{at}: after the turn, in order; prepared before the apply is stale"
            );
        }
    }
}

/// m5a-tables 5.3 (1), every cell. `test` and `apply` are one operation (`Configure`, X0):
/// the `test` row is its admission, the `apply` row its turn, which holds the device from
/// the TEST to the end of the apply.
#[test]
fn every_cell_of_the_kms_order_table() {
    use Cell::{AfterActivation, AfterFlip, Away, NoGeneration, Run, Turn};
    let present = |_: ConfigGeneration| KmsOp::Present { crtc: CRTC };
    let try_vrr = |generation: ConfigGeneration| KmsOp::TryVrr {
        crtc: CRTC,
        on: true,
        generation,
    };
    let switch_color = |_: ConfigGeneration| KmsOp::SwitchColor { crtc: CRTC };
    let turn_off = |_: ConfigGeneration| KmsOp::TurnOff { crtc: CRTC };
    let configure = |generation: ConfigGeneration| KmsOp::Configure { generation };
    let rows: [(&str, &Prepared, [Cell; 4]); 6] = [
        (
            "present",
            &present,
            [
                Away(Admission::FlipPending),
                Run,
                Away(Admission::Inactive),
                NoGeneration,
            ],
        ),
        (
            "try_vrr",
            &try_vrr,
            [AfterFlip, Run, AfterActivation, Away(Admission::Stale)],
        ),
        (
            "switch_color",
            &switch_color,
            [AfterFlip, Run, Away(Admission::Inactive), NoGeneration],
        ),
        (
            "turn_off",
            &turn_off,
            [AfterFlip, Run, Away(Admission::Inactive), NoGeneration],
        ),
        (
            "test",
            &configure,
            [
                AfterFlip,
                Run,
                Away(Admission::Inactive),
                Away(Admission::Stale),
            ],
        ),
        (
            "apply",
            &configure,
            [
                Turn,
                Turn,
                Away(Admission::Inactive),
                Away(Admission::Stale),
            ],
        ),
    ];
    for (name, op, cells) in rows {
        for (column, cell) in COLUMNS.into_iter().zip(cells) {
            let (order, generation) = order_in(column);
            check(name, op(generation), column, cell, order);
        }
    }
}
