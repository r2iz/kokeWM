// SPDX-License-Identifier: GPL-3.0-or-later
//! The state-transition and failure-point tables of M5a (m5a-plan F2, m5a-tables 5.3): every
//! row of the five tables, each with the tests that run it.
//!
//! The tables: (1) the transitions of the scanout holds (m5a-tables 3.2), of the four stages
//! of VRR (4.4) and of `KmsOrder` (5.3 (1)); (2) the failure points (prepare, TEST, queue,
//! flip, the cursor's `NotTaken`, overlays); (3) the crossings of capture, lock, color, a
//! device rebuild, a VT round trip, DPMS and a hotplug with the planes and VRR; (4) one
//! buffer on several outputs; (5) the six points of the IPC loss injection and the census
//! over 20 rebuilds.
//!
//! Every row runs: the tests a row names show all it expects (M5a's close, J-2187; until
//! then a row could run in part, or wait, for the M5a items that built what its test
//! needed). A proof names a test by its file and its name (the tests of this module's files,
//! and tests that other items wrote), and the table's own tests check that each named test
//! exists, that every cell of the five tables has its row, that a row has a test of the gate
//! without the GPU (but the few only the TTY loop shows), and that every test of this module
//! proves a row.
//!
//! This module's tests (L2: the real `DrmPresenter` over `FakeScanout`, and `KmsOrder`) use
//! only the fakes' injection points as D1 left them; the holds' cells are the holds' own
//! tests (H1), and the cells that cannot happen (`—`) are shown here by the presenter's
//! refusals. Since wave 2 (C1, C2, D3, V2) and wave 3 (V3, V4, D5, X1) the rows that waited
//! for those items name their tests. F2's wave 4 wrote what only the TTY loop shows (a
//! head's holds and cursor plane through the loop's events, the IPC's loss injection at its
//! points, two heads deciding from one scene) on the GPU rig, in its own file
//! (`app/tty/gpu_tests/state_tables.rs`: `TtyApp` holds a Vulkan renderer, so no L2 builds
//! it). The rows that waited for the other items of wave 4 name their tests since M5a's close:
//! F1's combinations, T2's estimate cut and X2's configurations in the TTY loop.

mod checks;
mod crossings;
mod failures;
mod holds_never;
mod kms_order_cells;
mod multi_output;
mod rig;
mod rows;

/// One of the five tables of m5a-tables 5.3 (the first split in three).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Table {
    /// (1) The scanout holds' events and states (m5a-tables 3.2).
    Holds,
    /// (1) The four stages of VRR (m5a-tables 4.4).
    Vrr,
    /// (1) `KmsOrder`'s operations and states (m5a-tables 5.3 (1)).
    KmsOrder,
    /// (2) The failure points.
    Failures,
    /// (3) The crossings with the planes and VRR.
    Crossings,
    /// (4) Several outputs.
    MultiOutput,
    /// (5) The IPC loss injection and the census.
    Injection,
}

/// A row of a table: a cell, or a few cells that one event or operation shares.
#[derive(Debug)]
pub(crate) struct Row {
    /// The row's name: the table's own id where it has one (`H-E4`, `V-E8`).
    pub(crate) id: &'static str,
    pub(crate) table: Table,
    /// The case and what it expects, after m5a-tables.
    pub(crate) case: &'static str,
    /// The tests that show all the row expects.
    pub(crate) proofs: &'static [Proof],
}

/// A test that shows (part of) a row.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Proof {
    pub(crate) source: Source,
    /// The test function's name.
    pub(crate) test: &'static str,
}

/// A test in `source` named `test`.
pub(crate) const fn proof(source: Source, test: &'static str) -> Proof {
    Proof { source, test }
}

/// Where the gate runs a test.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Gate {
    /// `scripts/check.sh` (no GPU).
    Check,
    /// `scripts/check-gpu.sh` (the `gpu-tests` feature).
    Gpu,
}

/// A file of tests that proofs name.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// H1's table of events and states (`app/scanout_holds/tests.rs`).
    HoldsTable,
    /// H1's L2 scenarios (`app/scanout_holds/tests/l2.rs`).
    HoldsL2,
    /// The DRM presenter's L2 (`output/drm/tests.rs`).
    Presenter,
    /// The presenter's VRR tries (`output/drm/tests/vrr.rs`).
    PresenterVrr,
    /// The presenter's cursor plane (`output/drm/tests/cursor_plane.rs`).
    PresenterCursor,
    /// The fake chain's VRR switch (`output/vrr/tests.rs`).
    ChainVrr,
    /// A TTY head's VRR on the fakes, as the app drives it (`app/tty/vrr/tests.rs`; V2).
    HeadVrr,
    /// The planes' wiring through a real render state (`app/output_planes/tests.rs`; D3).
    OutputPlanes,
    /// The render state's cursor plane (`output/render_state/cursor_plane_tests.rs`; C1, C2).
    RenderCursor,
    /// The cursor's facts and its planes across outputs (`app/cursor/plane_tests.rs`; C1, C2).
    CursorFacts,
    /// The fake chain's planes (`testkit/fake_scanout/plane_tests.rs`).
    ChainPlanes,
    /// The plane policy's L0 (`output/planes/tests.rs`).
    PlanePolicy,
    /// The fake KMS device (`testkit/fake_tty.rs`).
    FakeKms,
    /// `KmsOrder`'s L0 (`app/tty/kms_order/tests.rs`).
    KmsOrder,
    /// `KmsOrder`'s L2 (`app/tty/kms_order/l2_tests.rs`).
    KmsOrderL2,
    /// The atomic plan's L0 (`backend/tty/atomic_plan/tests.rs`).
    AtomicPlan,
    /// The TTY's wakes on the GPU (`app/tty/gpu_tests/wake.rs`).
    TtyWake,
    /// The TTY's device losses on the GPU (`app/tty/gpu_tests/device_lost.rs`).
    TtyDeviceLost,
    /// The TTY's scanout on the GPU (`app/tty/gpu_tests/scanout.rs`; D3).
    TtyScanout,
    /// The TTY's VRR on the GPU (`app/tty/gpu_tests/vrr.rs`; V2).
    TtyVrr,
    /// The TTY's VRR pacing on the GPU (`app/tty/gpu_tests/vrr_pacing.rs`; V4).
    TtyVrrPacing,
    /// The TTY's configurations TESTed and applied on the GPU
    /// (`app/tty/gpu_tests/arbitration.rs`; X2).
    TtyArbitration,
    /// The pairwise combinations in the TTY loop on the GPU
    /// (`app/tty/gpu_tests/combinations.rs`; F1).
    TtyCombinations,
    /// VRR's policy: its table, debounce and cooldown (`app/vrr/tests.rs`; V3).
    AppVrr,
    /// The configuration's prepare, TEST and apply (`app/tty/outputs/configuration/tests.rs`;
    /// X1).
    Configuration,
    /// kokectl's answers (`app/ipc/answer.rs`).
    IpcAnswer,
    /// The planned starts of the renders (`app/render_starts/tests.rs`; T2).
    RenderStarts,
    /// The device's TEST of a configuration (`backend/tty/device_test.rs`; X1).
    DeviceTest,
    /// This module's rows of the TTY heads, on the GPU (`app/tty/gpu_tests/state_tables.rs`).
    TtyStateTables,
    /// This module's cells that never happen (`state_tables/holds_never.rs`).
    HoldsNever,
    /// This module's `KmsOrder` grid (`state_tables/kms_order_cells.rs`).
    KmsOrderCells,
    /// This module's failure points (`state_tables/failures.rs`).
    Failures,
    /// This module's crossings (`state_tables/crossings.rs`).
    Crossings,
    /// This module's outputs sharing a buffer (`state_tables/multi_output.rs`).
    MultiOutput,
}

impl Source {
    /// Every source.
    pub(crate) const ALL: [Self; 34] = [
        Self::HoldsTable,
        Self::HoldsL2,
        Self::Presenter,
        Self::PresenterVrr,
        Self::PresenterCursor,
        Self::ChainVrr,
        Self::HeadVrr,
        Self::OutputPlanes,
        Self::RenderCursor,
        Self::CursorFacts,
        Self::ChainPlanes,
        Self::PlanePolicy,
        Self::FakeKms,
        Self::KmsOrder,
        Self::KmsOrderL2,
        Self::AtomicPlan,
        Self::TtyWake,
        Self::TtyDeviceLost,
        Self::TtyScanout,
        Self::TtyVrr,
        Self::TtyVrrPacing,
        Self::TtyArbitration,
        Self::TtyCombinations,
        Self::AppVrr,
        Self::Configuration,
        Self::IpcAnswer,
        Self::RenderStarts,
        Self::DeviceTest,
        Self::TtyStateTables,
        Self::HoldsNever,
        Self::KmsOrderCells,
        Self::Failures,
        Self::Crossings,
        Self::MultiOutput,
    ];

    /// The file's text, as built.
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::HoldsTable => include_str!("../app/scanout_holds/tests.rs"),
            Self::HoldsL2 => include_str!("../app/scanout_holds/tests/l2.rs"),
            Self::Presenter => include_str!("../output/drm/tests.rs"),
            Self::PresenterVrr => include_str!("../output/drm/tests/vrr.rs"),
            Self::PresenterCursor => include_str!("../output/drm/tests/cursor_plane.rs"),
            Self::ChainVrr => include_str!("../output/vrr/tests.rs"),
            Self::HeadVrr => include_str!("../app/tty/vrr/tests.rs"),
            Self::OutputPlanes => include_str!("../app/output_planes/tests.rs"),
            Self::RenderCursor => include_str!("../output/render_state/cursor_plane_tests.rs"),
            Self::CursorFacts => include_str!("../app/cursor/plane_tests.rs"),
            Self::ChainPlanes => include_str!("fake_scanout/plane_tests.rs"),
            Self::PlanePolicy => include_str!("../output/planes/tests.rs"),
            Self::FakeKms => include_str!("fake_tty.rs"),
            Self::KmsOrder => include_str!("../app/tty/kms_order/tests.rs"),
            Self::KmsOrderL2 => include_str!("../app/tty/kms_order/l2_tests.rs"),
            Self::AtomicPlan => include_str!("../backend/tty/atomic_plan/tests.rs"),
            Self::TtyWake => include_str!("../app/tty/gpu_tests/wake.rs"),
            Self::TtyDeviceLost => include_str!("../app/tty/gpu_tests/device_lost.rs"),
            Self::TtyScanout => include_str!("../app/tty/gpu_tests/scanout.rs"),
            Self::TtyVrr => include_str!("../app/tty/gpu_tests/vrr.rs"),
            Self::TtyVrrPacing => include_str!("../app/tty/gpu_tests/vrr_pacing.rs"),
            Self::TtyArbitration => include_str!("../app/tty/gpu_tests/arbitration.rs"),
            Self::TtyCombinations => include_str!("../app/tty/gpu_tests/combinations.rs"),
            Self::AppVrr => include_str!("../app/vrr/tests.rs"),
            Self::Configuration => include_str!("../app/tty/outputs/configuration/tests.rs"),
            Self::IpcAnswer => include_str!("../app/ipc/answer.rs"),
            Self::RenderStarts => include_str!("../app/render_starts/tests.rs"),
            Self::DeviceTest => include_str!("../backend/tty/device_test.rs"),
            Self::TtyStateTables => include_str!("../app/tty/gpu_tests/state_tables.rs"),
            Self::HoldsNever => include_str!("state_tables/holds_never.rs"),
            Self::KmsOrderCells => include_str!("state_tables/kms_order_cells.rs"),
            Self::Failures => include_str!("state_tables/failures.rs"),
            Self::Crossings => include_str!("state_tables/crossings.rs"),
            Self::MultiOutput => include_str!("state_tables/multi_output.rs"),
        }
    }

    /// Where the gate runs the file's tests.
    pub(crate) fn gate(self) -> Gate {
        match self {
            Self::TtyWake
            | Self::TtyDeviceLost
            | Self::TtyScanout
            | Self::TtyVrr
            | Self::TtyVrrPacing
            | Self::TtyArbitration
            | Self::TtyCombinations
            | Self::TtyStateTables => Gate::Gpu,
            _ => Gate::Check,
        }
    }

    /// Whether the file is this module's own.
    pub(crate) fn is_own(self) -> bool {
        matches!(
            self,
            Self::HoldsNever
                | Self::KmsOrderCells
                | Self::Failures
                | Self::Crossings
                | Self::MultiOutput
                | Self::TtyStateTables
        )
    }

    /// The names of the file's test functions: each `fn` whose line follows a `#[test]` line.
    pub(crate) fn tests(self) -> Vec<&'static str> {
        let mut tests = Vec::new();
        let mut after_test = false;
        for line in self.text().lines().map(str::trim) {
            if let Some(name) = line
                .strip_prefix("fn ")
                .and_then(|rest| rest.split_once('('))
                .map(|(name, _)| name)
                .filter(|_| after_test)
            {
                tests.push(name);
            }
            after_test = line == "#[test]";
        }
        tests
    }
}
