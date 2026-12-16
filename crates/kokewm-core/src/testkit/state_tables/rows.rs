// SPDX-License-Identifier: GPL-3.0-or-later
//! The rows of the tables, in m5a-tables 5.3's order. A row's case is m5a-tables' (3.2 for
//! the holds, 4.4 for VRR, 5.3 for the rest), shortened.

use super::Source::{
    AppVrr, AtomicPlan, ChainPlanes, ChainVrr, Configuration, Crossings, CursorFacts, DeviceTest,
    Failures, FakeKms, HeadVrr, HoldsL2, HoldsNever, HoldsTable, IpcAnswer, KmsOrder,
    KmsOrderCells, KmsOrderL2, MultiOutput, OutputPlanes, PlanePolicy, Presenter, PresenterCursor,
    PresenterVrr, RenderCursor, RenderStarts, TtyArbitration, TtyCombinations, TtyDeviceLost,
    TtyScanout, TtyStateTables, TtyVrr, TtyVrrPacing, TtyWake,
};
use super::{Proof, Row, Table, proof};

/// H1's table of events and states, every cell but `—`.
const HOLDS_CELLS: Proof = proof(HoldsTable, "every_cell_of_the_table_of_events_and_states");

/// A row of the holds' table that H1's table test shows.
const fn holds_cell(id: &'static str, case: &'static str) -> Row {
    Row {
        id,
        table: Table::Holds,
        case,
        proofs: &[HOLDS_CELLS],
    }
}

const SCANOUT_TABLE: &[Proof] = &[proof(
    PlanePolicy,
    "each_row_of_the_output_scanout_table_alone",
)];
const CURSOR_TABLE: &[Proof] = &[proof(PlanePolicy, "each_row_of_the_cursor_table_alone")];

const REBUILD: Proof = proof(
    Crossings,
    "a_rebuild_composites_one_frame_then_the_planes_take_their_elements_again",
);
const VT: Proof = proof(
    Crossings,
    "a_vt_round_trip_puts_every_element_on_its_plane_from_the_first_frame",
);
const DPMS: Proof = proof(
    Crossings,
    "dpms_off_and_on_puts_every_element_on_its_plane_with_the_modeset",
);
const REFUSED_QUEUE: Proof = proof(
    Failures,
    "a_refused_queue_drops_its_frame_and_puts_back_what_it_carried",
);
const CURSOR_POINTS: &[Proof] = &[
    proof(ChainPlanes, "the_cursor_plane_fails_at_each_injected_point"),
    proof(
        Failures,
        "the_cursor_not_taken_at_each_point_is_composited_once_by_the_same_present",
    ),
    proof(
        RenderCursor,
        "a_cursor_the_plane_refuses_is_drawn_by_the_same_frame_wherever_it_fails",
    ),
    proof(
        RenderCursor,
        "two_refusals_within_ten_frames_rest_the_cursor_plane",
    ),
];
/// A test of the TTY heads' rows on the GPU rig (F2's wave 4).
const fn tty(test: &'static str) -> Proof {
    proof(TtyStateTables, test)
}

const LET_GO: Proof = tty("a_head_let_go_retires_its_holds_with_its_turn_off");
const LET_GO_REFUSED: Proof = tty(
    "a_head_let_go_whose_turn_off_kms_refuses_keeps_its_holds_until_a_configuration_sets_its_crtc",
);
const LET_GO_PAUSED: Proof = tty("a_head_let_go_while_paused_keeps_its_holds_until_the_activation");
const LET_GO_FLIP_PENDING: Proof = tty(
    "a_head_let_go_while_its_flip_is_pending_keeps_its_holds_until_a_configuration_sets_its_crtc",
);
const VT_PRIMARY: Proof =
    tty("a_vt_round_trip_keeps_the_primary_planes_hold_until_the_first_flip_after_it");
const VT_OVERLAY: Proof =
    tty("a_vt_round_trip_keeps_an_overlay_planes_hold_until_the_first_flip_after_it");
const LOSS_PRIMARY: Proof =
    tty("a_loss_keeps_the_primary_planes_hold_until_the_rebuilds_composited_frame_flips");
const LOSS_OVERLAY: Proof =
    tty("a_loss_keeps_an_overlay_planes_hold_until_the_rebuilds_composited_frame_flips");
const DPMS_PRIMARY: Proof =
    tty("a_head_powered_on_scans_out_on_the_primary_plane_again_and_tries_the_cursor_plane");
const DPMS_OVERLAY: Proof =
    tty("a_head_powered_on_scans_out_on_an_overlay_plane_again_and_tries_the_cursor_plane");
const LOCK_PRIMARY: Proof =
    tty("the_lock_surface_is_scanned_out_in_place_of_the_windows_primary_plane");
const LOCK_OVERLAY: Proof =
    tty("the_lock_surface_is_scanned_out_in_place_of_the_windows_overlay_plane");
const COLOR_PRIMARY: Proof =
    tty("a_color_switch_composites_the_primary_plane_and_the_cursor_and_sdr_brings_them_back");
const COLOR_OVERLAY: Proof =
    tty("a_color_switch_composites_an_overlay_plane_and_the_cursor_and_sdr_brings_them_back");
const HOTPLUG_PRIMARY: Proof =
    tty("a_hotplug_of_another_head_changes_nothing_of_this_heads_primary_and_cursor_planes");
const HOTPLUG_OVERLAY: Proof =
    tty("a_hotplug_of_another_head_changes_nothing_of_this_heads_overlay_and_cursor_planes");
/// The render state's cursor plane, tried again once KMS drives the CRTC anew.
const CURSOR_DRIVEN_ANEW: Proof = proof(
    RenderCursor,
    "the_crtc_driven_anew_ends_the_rest_from_the_cursor_plane",
);

const KMS_ORDER_CELLS: &[Proof] = &[proof(KmsOrderCells, "every_cell_of_the_kms_order_table")];
const RESUME_DROPS_VRR: Proof = proof(
    ChainVrr,
    "a_resume_or_dpms_off_drops_a_value_no_flip_carried",
);

/// Every row of the five tables.
pub(super) const ROWS: &[Row] = &[
    // (1) The holds (m5a-tables 3.2).
    holds_cell(
        "H-E1",
        "drawn: a new Prep in place of the frame drawn before",
    ),
    holds_cell("H-E2", "queued: Prep becomes Queued(n)"),
    holds_cell(
        "H-E3",
        "the queue refused, or not queued: Prep is dropped unsent",
    ),
    holds_cell(
        "H-E4",
        "n's flip: Queued(n) on screen, earlier holds ReplacedBy(n)",
    ),
    holds_cell(
        "H-E5",
        "n's flip without the plane: earlier holds ReplacedBy(n)",
    ),
    Row {
        id: "H-E6",
        table: Table::Holds,
        case: "a late event of a flip abandoned changes nothing",
        proofs: &[
            HOLDS_CELLS,
            proof(HoldsTable, "unknown_holds_wait_for_the_next_flip"),
        ],
    },
    holds_cell(
        "H-E7",
        "abandon_flip (or suspend and wake): Queued and OnScreen become Unknown",
    ),
    Row {
        id: "H-E8",
        table: Table::Holds,
        case: "DPMS off done: every hold Disabled",
        proofs: &[
            HOLDS_CELLS,
            proof(HoldsL2, "turning_the_crtc_off_retires_every_hold"),
        ],
    },
    Row {
        id: "H-E9",
        table: Table::Holds,
        case: "the unplugged head turned off, or every output: every hold Disabled",
        proofs: &[HOLDS_CELLS, LET_GO],
    },
    Row {
        id: "H-E10",
        table: Table::Holds,
        case: "the turn-off refused or the connector lost: Queued is Unknown, the rest stays",
        proofs: &[
            HOLDS_CELLS,
            proof(
                HoldsL2,
                "a_refused_turn_off_keeps_the_holds_until_the_next_configuration",
            ),
            LET_GO_REFUSED,
            LET_GO_PAUSED,
            LET_GO_FLIP_PENDING,
        ],
    },
    Row {
        id: "H-E11",
        table: Table::Holds,
        case: "after H-E10, a configuration that sets the CRTC went through: Disabled",
        proofs: &[
            HOLDS_CELLS,
            proof(
                HoldsL2,
                "a_refused_turn_off_keeps_the_holds_until_the_next_configuration",
            ),
            LET_GO_REFUSED,
            LET_GO_PAUSED,
            LET_GO_FLIP_PENDING,
        ],
    },
    Row {
        id: "H-E12",
        table: Table::Holds,
        case: "VT pause: every hold stays (Unproven)",
        proofs: &[VT, HOLDS_CELLS, VT_PRIMARY, VT_OVERLAY],
    },
    holds_cell(
        "H-E13",
        "the first flip after the activation and resume: ReplacedBy(m)",
    ),
    holds_cell(
        "H-E14",
        "a color switch's commit: not evidence; Prep dropped unsent",
    ),
    Row {
        id: "H-E15",
        table: Table::Holds,
        case: "a device rebuild (LostRetired): every hold stays (KMS's side)",
        proofs: &[proof(HoldsL2, "a_rebuild_keeps_the_scanout_holds")],
    },
    Row {
        id: "H-E16",
        table: Table::Holds,
        case: "LostUnproven: nothing is let go",
        proofs: &[
            proof(HoldsL2, "a_rebuild_keeps_the_scanout_holds"),
            proof(
                TtyDeviceLost,
                "an_unproven_driver_loss_exits_1_and_releases_nothing",
            ),
            tty("an_unproven_loss_lets_go_of_no_hold_until_the_exit"),
        ],
    },
    holds_cell("H-E17", "a clean end: every hold Disabled"),
    Row {
        id: "H-E18",
        table: Table::Holds,
        case: "Stop::Fatal: the holds go with the fd",
        proofs: &[proof(HoldsTable, "dropping_the_holds_drops_every_copy")],
    },
    Row {
        id: "H-E19",
        table: Table::Holds,
        case: "the surface destroyed, the client gone: the holds keep their copies",
        proofs: &[proof(
            HoldsL2,
            "a_client_gone_while_scanned_out_is_let_go_of_on_the_flip",
        )],
    },
    Row {
        id: "H-never-queued",
        table: Table::Holds,
        case: "the `—` of Queued(n): no draw, queue, turn-off or color commit while a flip \
               is pending (H-E1, H-E2, H-E3, H-E8, H-E9, H-E14); H-E5's is n's own flip. A \
               configuration does run then (`configure_now` takes its turn at once): the head \
               it lets go cannot turn off and parks its holds (H-E10, Queued is Unknown), \
               which H-E11 retires",
        proofs: &[
            proof(
                HoldsNever,
                "while_a_flip_is_pending_no_hold_event_reaches_the_chain",
            ),
            LET_GO_FLIP_PENDING,
            HOLDS_CELLS,
        ],
    },
    Row {
        id: "H-never-prep",
        table: Table::Holds,
        case: "the `—` of Prep: a frame drawn is queued or dropped by the present that drew \
               it (H-E4, H-E5, H-E7, H-E11, H-E12, H-E13)",
        proofs: &[proof(
            HoldsNever,
            "a_present_leaves_no_frame_drawn_and_unqueued",
        )],
    },
    // (1) VRR's four stages (m5a-tables 4.4).
    Row {
        id: "V-E1",
        table: Table::Vrr,
        case: "D changed: a try asked of KmsOrder when D differs from A and nothing is queued",
        proofs: &[
            proof(HeadVrr, "vrr_is_applied_only_after_the_flip"),
            proof(
                HeadVrr,
                "a_try_asked_while_a_flip_is_pending_is_made_after_it",
            ),
            proof(AppVrr, "the_modes_ask_as_their_table_says"),
            proof(
                AppVrr,
                "a_time_line_of_forbids_and_flashes_switches_only_as_the_debounce_says",
            ),
            proof(
                TtyVrr,
                "a_fullscreen_window_enters_vrr_and_its_end_leaves_it_500_ms_later",
            ),
        ],
    },
    Row {
        id: "V-E2",
        table: Table::Vrr,
        case: "a flip pending on the CRTC: Busy, tried after the flip",
        proofs: &[
            proof(KmsOrderCells, "every_cell_of_the_kms_order_table"),
            proof(
                KmsOrderL2,
                "a_color_switch_and_a_vrr_try_asked_together_run_after_the_flip_in_order",
            ),
            proof(
                PresenterVrr,
                "a_vrr_change_tried_while_a_flip_is_pending_is_carried_after_it",
            ),
            proof(
                HeadVrr,
                "a_try_asked_while_a_flip_is_pending_is_made_after_it",
            ),
        ],
    },
    Row {
        id: "V-E3",
        table: Table::Vrr,
        case: "Smithay's current differs from pending (a modeset waits): Busy",
        proofs: &[
            proof(ChainVrr, "a_try_before_the_first_modeset_is_busy"),
            proof(HeadVrr, "a_vt_round_trip_keeps_the_vrr_wanted"),
        ],
    },
    Row {
        id: "V-E4",
        table: Table::Vrr,
        case: "the device inactive: nothing changes, tried after the activation",
        proofs: &[
            proof(
                ChainVrr,
                "an_inactive_device_refuses_the_try_and_keeps_the_value",
            ),
            proof(
                KmsOrderL2,
                "a_vrr_try_asked_during_a_pause_is_made_after_the_activation",
            ),
            proof(HeadVrr, "a_vt_round_trip_keeps_the_vrr_wanted"),
        ],
    },
    Row {
        id: "V-E5",
        table: Table::Vrr,
        case: "the TEST without a modeset passed: P = x",
        proofs: &[
            proof(
                ChainVrr,
                "a_value_kms_takes_without_a_modeset_rides_on_the_next_page_flip",
            ),
            proof(
                PresenterVrr,
                "the_presenter_follows_the_value_through_the_queue_and_the_flip",
            ),
            proof(HeadVrr, "vrr_is_applied_only_after_the_flip"),
        ],
    },
    Row {
        id: "V-E6",
        table: Table::Vrr,
        case: "the TEST without a modeset refused: nothing changes; the first refusal records NeedsModeset and takes 4.1's fall-back",
        proofs: &[
            proof(
                ChainVrr,
                "a_value_refused_without_a_modeset_changes_nothing_and_reserves_no_modeset",
            ),
            proof(
                HeadVrr,
                "a_value_refused_without_a_modeset_changes_nothing_and_rides_on_the_next_modeset",
            ),
            proof(TtyVrr, "a_monitor_that_needs_a_modeset_runs_as_always"),
        ],
    },
    Row {
        id: "V-E7",
        table: Table::Vrr,
        case: "the queue of frame n carrying P went through: Q = (x, n)",
        proofs: &[
            proof(
                ChainVrr,
                "a_value_kms_takes_without_a_modeset_rides_on_the_next_page_flip",
            ),
            proof(
                PresenterVrr,
                "a_vrr_change_on_an_output_without_damage_is_carried_by_a_frame_of_its_own",
            ),
            proof(
                PresenterVrr,
                "the_presenter_follows_the_value_through_the_queue_and_the_flip",
            ),
        ],
    },
    Row {
        id: "V-E8",
        table: Table::Vrr,
        case: "that queue refused: P = A, no Q, tried again at the next chance",
        proofs: &[
            proof(ChainVrr, "a_refused_queue_puts_the_prepared_value_back"),
            REFUSED_QUEUE,
            proof(
                PresenterVrr,
                "the_presenter_follows_the_value_through_the_queue_and_the_flip",
            ),
            proof(
                HeadVrr,
                "a_refused_commit_puts_the_value_back_and_it_is_tried_again",
            ),
        ],
    },
    Row {
        id: "V-E9",
        table: Table::Vrr,
        case: "n's flip: A = x, no Q; the estimate's window and the clock's history cut",
        proofs: &[
            proof(
                PresenterVrr,
                "the_presenter_follows_the_value_through_the_queue_and_the_flip",
            ),
            proof(HeadVrr, "vrr_is_applied_only_after_the_flip"),
            proof(RenderStarts, "a_change_of_the_vrr_applied_cuts_the_window"),
            proof(
                TtyVrrPacing,
                "applied_vrr_paces_the_head_and_tells_its_frames_at_a_variable_refresh",
            ),
            proof(
                TtyVrrPacing,
                "the_flips_that_change_the_vrr_applied_cut_the_heads_estimate",
            ),
        ],
    },
    Row {
        id: "V-E10",
        table: Table::Vrr,
        case: "n's abandon_flip: Q stays; any next flip sets A = x",
        proofs: &[proof(
            PresenterVrr,
            "the_presenter_follows_the_value_through_the_queue_and_the_flip",
        )],
    },
    Row {
        id: "V-E11",
        table: Table::Vrr,
        case: "DPMS off: A kept as recorded; the modeset that lights the CRTC carries D",
        proofs: &[
            RESUME_DROPS_VRR,
            proof(
                PresenterVrr,
                "the_vrr_wanted_rides_on_the_modesets_made_anyway",
            ),
            proof(
                HeadVrr,
                "a_wish_changed_while_dpms_is_off_rides_on_the_modeset_lighting_it",
            ),
        ],
    },
    Row {
        id: "V-E12",
        table: Table::Vrr,
        case: "VT pause and activate: no try while paused; the first flip after the resume \
               sets A to Smithay's current",
        proofs: &[
            RESUME_DROPS_VRR,
            proof(
                KmsOrderL2,
                "a_vrr_try_asked_during_a_pause_is_made_after_the_activation",
            ),
            proof(ChainVrr, "a_resume_reads_the_crtcs_value_back"),
            proof(HeadVrr, "a_vt_round_trip_keeps_the_vrr_wanted"),
        ],
    },
    Row {
        id: "V-E13",
        table: Table::Vrr,
        case: "a color switch's modeset: banned during it; its read-back compared with A after",
        proofs: &[
            proof(
                FakeKms,
                "the_crtcs_vrr_is_recorded_and_read_back_by_a_color_write",
            ),
            proof(
                HeadVrr,
                "a_color_switch_and_a_try_run_in_order_and_the_wish_holds_after_the_switch",
            ),
            proof(
                HeadVrr,
                "a_color_commit_reading_back_another_value_gets_a_frame_that_writes_it_again",
            ),
        ],
    },
    Row {
        id: "V-E14",
        table: Table::Vrr,
        case: "a configuration's modeset: its end state carries D; A = D after its flip",
        proofs: &[
            proof(AtomicPlan, "three_heads_are_planned_as_the_table_says"),
            proof(
                PresenterVrr,
                "the_vrr_wanted_rides_on_the_modesets_made_anyway",
            ),
            tty("a_mode_change_carries_the_vrr_wanted_and_applies_it_at_its_flip"),
        ],
    },
    Row {
        id: "V-E15",
        table: Table::Vrr,
        case: "a device rebuild: no value change and no try",
        proofs: &[REBUILD, proof(HeadVrr, "a_rebuild_changes_no_vrr_value")],
    },
    // (1) KmsOrder (m5a-tables 5.3 (1)): each operation's four columns.
    kms_order(
        "K-present",
        "refused while its flip is pending or the device inactive; runs otherwise",
    ),
    kms_order(
        "K-try_vrr",
        "after the flip, after the activation (stale then), Stale when old",
    ),
    kms_order("K-switch_color", "after the flip; Inactive while inactive"),
    kms_order("K-turn_off", "after the flip; refused while inactive"),
    Row {
        id: "K-test",
        table: Table::KmsOrder,
        case: "after every flip; Unavailable while inactive; Stale when old",
        proofs: &[
            proof(KmsOrderCells, "every_cell_of_the_kms_order_table"),
            proof(
                KmsOrder,
                "a_configuration_waits_for_every_flip_and_holds_the_device",
            ),
        ],
    },
    kms_order(
        "K-apply",
        "right after the TEST, nothing in between; the generation goes on",
    ),
    // (2) The failure points.
    Row {
        id: "F-prepare-format",
        table: Table::Failures,
        case: "prepare without a format (the fake's plane formats empty): PrepareError, nothing turned off, no modeset",
        proofs: &[proof(
            Configuration,
            "a_primary_plane_without_the_buffers_refuses_the_preparation",
        )],
    },
    Row {
        id: "F-prepare-export",
        table: Table::Failures,
        case: "prepare's FB export failing (FakeKms): PrepareError, what was prepared let go, no modeset",
        proofs: &[proof(
            Configuration,
            "a_framebuffer_the_device_cannot_make_refuses_the_preparation",
        )],
    },
    Row {
        id: "F-test-refused",
        table: Table::Failures,
        case: "TEST refused (the fake KMS's refusal rules): Refused { errno }, no modeset, the configuration before kept",
        proofs: &[
            proof(FakeKms, "a_configuration_test_follows_the_refusal_table"),
            proof(
                DeviceTest,
                "a_configuration_kms_refuses_is_refused_with_its_errno",
            ),
            proof(
                Configuration,
                "a_configuration_kms_refuses_makes_no_modeset",
            ),
        ],
    },
    Row {
        id: "F-test-unavailable",
        table: Table::Failures,
        case: "TEST on an inactive device or without the master: Unavailable, not Refused",
        proofs: &[
            proof(
                FakeKms,
                "a_configuration_test_without_the_master_is_refused",
            ),
            proof(KmsOrderCells, "every_cell_of_the_kms_order_table"),
            proof(DeviceTest, "a_paused_device_is_not_tested"),
            proof(DeviceTest, "a_test_refused_for_the_master_is_unavailable"),
            proof(Configuration, "a_paused_device_is_unavailable"),
        ],
    },
    Row {
        id: "F-queue-eacces",
        table: Table::Failures,
        case: "queue refused with EACCES: H-E3, Prep dropped, presentation discarded, V-E8",
        proofs: &[
            REFUSED_QUEUE,
            proof(
                Presenter,
                "a_refusal_for_a_lost_master_is_the_session_going_away",
            ),
            tty("a_queue_refused_with_eacces_holds_nothing_of_its_frame"),
        ],
    },
    Row {
        id: "F-queue-ebusy",
        table: Table::Failures,
        case: "queue refused with EBUSY (the fake's other KMS failure): as EACCES, not the session going away",
        proofs: &[
            REFUSED_QUEUE,
            proof(
                Presenter,
                "a_queue_failure_is_a_kms_error_and_forces_a_full_frame",
            ),
            tty("a_queue_refused_with_ebusy_holds_nothing_of_its_frame"),
        ],
    },
    Row {
        id: "F-queue-inactive",
        table: Table::Failures,
        case: "queue refused for an inactive device: as EACCES",
        proofs: &[
            REFUSED_QUEUE,
            proof(Presenter, "an_inactive_device_is_the_session_going_away"),
            tty("a_queue_refused_for_an_inactive_device_holds_nothing_of_its_frame"),
        ],
    },
    Row {
        id: "F-flip-never",
        table: Table::Failures,
        case: "the flip never comes: abandon_flip after the wake's three refreshes (H-E7, V-E10)",
        proofs: &[
            proof(
                TtyWake,
                "a_flip_whose_event_never_comes_is_abandoned_and_the_watchdog_does_not_end_the_session",
            ),
            proof(
                Failures,
                "an_abandoned_flip_and_its_late_event_change_nothing_more",
            ),
            proof(
                OutputPlanes,
                "an_abandoned_flip_keeps_the_hold_and_a_turn_off_retires_it",
            ),
            proof(
                PresenterVrr,
                "the_presenter_follows_the_value_through_the_queue_and_the_flip",
            ),
        ],
    },
    Row {
        id: "F-flip-late",
        table: Table::Failures,
        case: "the flip's event comes late, stamped before the abandon: H-E6, ignored",
        proofs: &[
            proof(
                TtyWake,
                "a_flip_whose_event_comes_late_is_taken_and_not_abandoned",
            ),
            proof(HoldsTable, "unknown_holds_wait_for_the_next_flip"),
            tty("a_flip_event_after_the_abandon_changes_no_hold_and_the_next_flip_retires_them"),
        ],
    },
    Row {
        id: "F-flip-after-abandon",
        table: Table::Failures,
        case: "the event comes after abandon_flip: nothing changes, the next queue does not end early",
        proofs: &[
            proof(
                TtyWake,
                "the_late_event_of_an_abandoned_flip_does_not_complete_the_next_frame",
            ),
            proof(
                Failures,
                "an_abandoned_flip_and_its_late_event_change_nothing_more",
            ),
            tty("a_flip_event_after_the_abandon_changes_no_hold_and_the_next_flip_retires_them"),
        ],
    },
    cursor_point("F-cursor-claim", "no cursor plane claimed"),
    cursor_point("F-cursor-allocate", "the cursor's BO not allocated"),
    cursor_point("F-cursor-export", "the cursor's FB not made"),
    cursor_point("F-cursor-copy", "the cursor not copied into its BO"),
    cursor_point("F-cursor-test", "the cursor refused in a TEST_ONLY commit"),
    Row {
        id: "F-overlay-all",
        table: Table::Failures,
        case: "every overlay refused (FakeScanout): composited, the draw path changes (4.12), the overlay's holds retire by H-E5",
        proofs: &[
            proof(
                ChainPlanes,
                "client_buffers_go_to_the_overlay_planes_the_fake_has",
            ),
            proof(
                OutputPlanes,
                "a_video_moving_shrinking_or_going_off_its_overlay_invalidates_the_render_state",
            ),
            tty("a_video_every_overlay_refuses_is_composited_and_its_hold_retires_at_the_flip"),
        ],
    },
    Row {
        id: "F-apply-midway",
        table: Table::Failures,
        case: "the apply refused at the second head (the fake KMS): ApplyError { head, stage }, each head put back",
        proofs: &[
            proof(
                Configuration,
                "a_head_refused_while_applied_brings_the_heads_back",
            ),
            proof(
                Configuration,
                "a_first_frame_refused_while_applied_is_its_stage",
            ),
        ],
    },
    Row {
        id: "F-rollback",
        table: Table::Failures,
        case: "the put-back refused too: RollbackFailed, logged and told to kokectl",
        proofs: &[
            proof(
                Configuration,
                "a_rollback_kms_refuses_names_the_heads_left_off",
            ),
            proof(IpcAnswer, "a_change_the_backend_does_not_make_says_why"),
            proof(
                TtyArbitration,
                "a_change_whose_put_back_kms_refuses_names_the_head_left_off",
            ),
        ],
    },
    // (3) The crossings.
    Row {
        id: "X-capture/primary",
        table: Table::Crossings,
        case: "capture starts: the next frame composited in full; ends: back the frame after",
        proofs: &[
            SCANOUT_TABLE[0],
            proof(
                OutputPlanes,
                "a_capture_composites_the_next_frame_and_its_end_scans_out_again",
            ),
            proof(
                TtyScanout,
                "a_fullscreen_dmabuf_is_scanned_out_held_and_a_capture_composites_it_again",
            ),
        ],
    },
    Row {
        id: "X-capture/overlay",
        table: Table::Crossings,
        case: "as the primary plane",
        proofs: &[
            SCANOUT_TABLE[0],
            proof(
                OutputPlanes,
                "a_video_back_to_composition_is_released_after_the_gpu_reads_it",
            ),
            proof(
                TtyScanout,
                "a_video_subsurface_is_scanned_out_on_an_overlay_plane_of_the_head",
            ),
        ],
    },
    Row {
        id: "X-capture/cursor",
        table: Table::Crossings,
        case: "embedded: composited; metadata or hidden: on the plane",
        proofs: &[
            CURSOR_TABLE[0],
            proof(
                RenderCursor,
                "an_embedded_capture_composites_the_cursor_until_it_ends",
            ),
            proof(
                RenderCursor,
                "a_frame_carrying_an_embedding_capture_never_offers_the_cursor",
            ),
            proof(OutputPlanes, "riding_captures_and_the_stronger_stop"),
        ],
    },
    Row {
        id: "X-capture/vrr",
        table: Table::Crossings,
        case: "unchanged: capture bans no VRR",
        proofs: &[
            proof(AppVrr, "the_first_row_of_the_table_that_holds_wins"),
            tty("a_capture_of_the_output_leaves_its_vrr_applied"),
        ],
    },
    Row {
        id: "X-lock/primary",
        table: Table::Crossings,
        case: "windows are no candidates, the lock surface is; back after the unlock",
        proofs: &[
            SCANOUT_TABLE[0],
            proof(
                OutputPlanes,
                "effects_layers_and_the_lock_keep_the_window_off_the_planes",
            ),
            LOCK_PRIMARY,
        ],
    },
    Row {
        id: "X-lock/overlay",
        table: Table::Crossings,
        case: "stopped, back after the unlock",
        proofs: &[SCANOUT_TABLE[0], LOCK_OVERLAY],
    },
    Row {
        id: "X-lock/cursor",
        table: Table::Crossings,
        case: "the theme's cursor stays on the plane",
        proofs: &[CURSOR_TABLE[0], LOCK_PRIMARY, LOCK_OVERLAY],
    },
    Row {
        id: "X-lock/vrr",
        table: Table::Crossings,
        case: "banned: out at once; after the unlock the triggers and the cooldown",
        proofs: &[proof(
            AppVrr,
            "the_lock_leaves_at_once_and_vrr_comes_back_after_the_cooldown",
        )],
    },
    Row {
        id: "X-color/primary",
        table: Table::Crossings,
        case: "SDR to HDR: stopped (Encode); back after HDR to SDR",
        proofs: &[
            SCANOUT_TABLE[0],
            proof(
                OutputPlanes,
                "the_output_decides_whether_the_candidate_is_offered",
            ),
            COLOR_PRIMARY,
        ],
    },
    Row {
        id: "X-color/overlay",
        table: Table::Crossings,
        case: "as the primary plane",
        proofs: &[SCANOUT_TABLE[0], COLOR_OVERLAY],
    },
    Row {
        id: "X-color/cursor",
        table: Table::Crossings,
        case: "composited for HdrOutput; back after",
        proofs: &[
            CURSOR_TABLE[0],
            proof(RenderCursor, "hdr_and_rotated_outputs_composite_the_cursor"),
            proof(
                CursorFacts,
                "a_cursor_across_two_outputs_is_on_the_plane_of_each",
            ),
            COLOR_PRIMARY,
            COLOR_OVERLAY,
        ],
    },
    Row {
        id: "X-color/vrr",
        table: Table::Crossings,
        case: "banned during the switch; its modeset carries the wish; compared after (V-E13)",
        proofs: &[
            proof(
                HeadVrr,
                "a_color_switch_and_a_try_run_in_order_and_the_wish_holds_after_the_switch",
            ),
            proof(
                HeadVrr,
                "a_color_commit_reading_back_another_value_gets_a_frame_that_writes_it_again",
            ),
        ],
    },
    Row {
        id: "X-rebuild/primary",
        table: Table::Crossings,
        case: "holds untouched; the first frame composited; the facts from the next",
        proofs: &[
            REBUILD,
            proof(HoldsL2, "a_rebuild_keeps_the_scanout_holds"),
            proof(
                Presenter,
                "a_device_rebuild_keeps_the_pending_flip_and_queues_no_modeset",
            ),
            LOSS_PRIMARY,
        ],
    },
    Row {
        id: "X-rebuild/overlay",
        table: Table::Crossings,
        case: "as the primary plane",
        proofs: &[REBUILD, LOSS_OVERLAY],
    },
    Row {
        id: "X-rebuild/cursor",
        table: Table::Crossings,
        case: "the first frame composited, the plane from the next",
        proofs: &[
            REBUILD,
            proof(
                PresenterCursor,
                "composite_next_draws_the_cursor_on_the_primary_plane",
            ),
            proof(
                RenderCursor,
                "the_composited_frame_after_a_device_rebuild_draws_the_cursor",
            ),
        ],
    },
    Row {
        id: "X-rebuild/vrr",
        table: Table::Crossings,
        case: "no value change and no extra try",
        proofs: &[REBUILD, proof(HeadVrr, "a_rebuild_changes_no_vrr_value")],
    },
    Row {
        id: "X-vt/primary",
        table: Table::Crossings,
        case: "H-E12, H-E13",
        proofs: &[VT, HOLDS_CELLS, VT_PRIMARY],
    },
    Row {
        id: "X-vt/overlay",
        table: Table::Crossings,
        case: "as the primary plane",
        proofs: &[VT, VT_OVERLAY],
    },
    Row {
        id: "X-vt/cursor",
        table: Table::Crossings,
        case: "tried again from the first frame after the activation",
        proofs: &[
            VT,
            CURSOR_DRIVEN_ANEW,
            tty("the_cursor_plane_is_tried_again_from_the_first_frame_after_a_vt_round_trip"),
        ],
    },
    Row {
        id: "X-vt/vrr",
        table: Table::Crossings,
        case: "banned while inactive; V-E12 after the activation",
        proofs: &[
            RESUME_DROPS_VRR,
            proof(
                KmsOrderL2,
                "a_vrr_try_asked_during_a_pause_is_made_after_the_activation",
            ),
            proof(HeadVrr, "a_vt_round_trip_keeps_the_vrr_wanted"),
            proof(
                TtyVrr,
                "vrr_wanted_of_a_capable_head_rides_on_a_page_flip_and_comes_back_after_a_vt_round_trip",
            ),
            proof(
                TtyVrr,
                "after_a_vt_round_trip_past_the_cooldown_the_activations_modeset_carries_vrr",
            ),
        ],
    },
    Row {
        id: "X-dpms/primary",
        table: Table::Crossings,
        case: "H-E8; back after the power-on",
        proofs: &[
            DPMS,
            proof(HoldsL2, "turning_the_crtc_off_retires_every_hold"),
            proof(
                OutputPlanes,
                "an_abandoned_flip_keeps_the_hold_and_a_turn_off_retires_it",
            ),
            proof(
                TtyScanout,
                "a_head_powered_off_while_paused_lets_its_holds_go_at_the_activation",
            ),
            DPMS_PRIMARY,
        ],
    },
    Row {
        id: "X-dpms/overlay",
        table: Table::Crossings,
        case: "as the primary plane",
        proofs: &[DPMS, DPMS_OVERLAY],
    },
    Row {
        id: "X-dpms/cursor",
        table: Table::Crossings,
        case: "tried after the power-on",
        proofs: &[DPMS, CURSOR_DRIVEN_ANEW, DPMS_PRIMARY, DPMS_OVERLAY],
    },
    Row {
        id: "X-dpms/vrr",
        table: Table::Crossings,
        case: "banned while off; the power-on's modeset carries the wish",
        proofs: &[
            RESUME_DROPS_VRR,
            proof(
                HeadVrr,
                "a_wish_changed_while_dpms_is_off_rides_on_the_modeset_lighting_it",
            ),
        ],
    },
    Row {
        id: "X-hotplug/primary",
        table: Table::Crossings,
        case: "that head: H-E9 or H-E10; the other heads unchanged",
        proofs: &[
            proof(
                HoldsL2,
                "a_refused_turn_off_keeps_the_holds_until_the_next_configuration",
            ),
            HOLDS_CELLS,
            HOTPLUG_PRIMARY,
            LET_GO,
            LET_GO_REFUSED,
        ],
    },
    Row {
        id: "X-hotplug/overlay",
        table: Table::Crossings,
        case: "as the primary plane",
        proofs: &[HOLDS_CELLS, HOTPLUG_OVERLAY],
    },
    Row {
        id: "X-hotplug/cursor",
        table: Table::Crossings,
        case: "the other heads unchanged",
        proofs: &[
            proof(
                CursorFacts,
                "a_cursor_across_two_outputs_is_on_the_plane_of_each",
            ),
            HOTPLUG_PRIMARY,
            HOTPLUG_OVERLAY,
        ],
    },
    Row {
        id: "X-hotplug/vrr",
        table: Table::Crossings,
        case: "the generation goes on; a VrrTry waiting is Stale and tried again",
        proofs: &[
            proof(
                KmsOrder,
                "an_operation_prepared_in_an_older_generation_is_stale",
            ),
            proof(KmsOrderCells, "every_cell_of_the_kms_order_table"),
            proof(
                HeadVrr,
                "a_try_waiting_through_a_hotplug_is_stale_and_asked_again",
            ),
            proof(
                TtyVrr,
                "a_mode_change_leaves_the_new_chains_first_flip_pending_in_the_kms_order",
            ),
        ],
    },
    // (4) Several outputs.
    Row {
        id: "M-same-buffer",
        table: Table::MultiOutput,
        case: "one buffer scanned out on one output and composited on another (H02): held per output, released after both",
        proofs: &[
            proof(
                MultiOutput,
                "one_buffer_scanned_out_on_one_output_and_composited_on_another",
            ),
            proof(HoldsL2, "a_buffer_on_two_outputs_is_released_after_both"),
            proof(
                OutputPlanes,
                "a_buffer_scanned_out_on_one_output_and_composited_on_another_waits_for_both",
            ),
            tty("a_video_across_two_heads_is_scanned_out_on_one_and_composited_on_the_other"),
        ],
    },
    Row {
        id: "M-window-across",
        table: Table::MultiOutput,
        case: "a window across outputs: a candidate only where it is the top full-screen surface",
        proofs: &[tty(
            "a_window_across_two_heads_is_no_candidate_and_a_fullscreen_one_only_on_its_head",
        )],
    },
    Row {
        id: "M-cursor-across",
        table: Table::MultiOutput,
        case: "a cursor across outputs at scales 1.5 and 1.0 (H03), on both planes: each \
               output's image size, the visible part exactly once",
        proofs: &[proof(
            CursorFacts,
            "a_cursor_across_two_outputs_is_on_the_plane_of_each",
        )],
    },
    // (5) The IPC loss injection and the census.
    Row {
        id: "I-before-prepare",
        table: Table::Injection,
        case: "before a configuration's prepare: the device rebuilt first, prepared with the new renderer's formats",
        proofs: &[
            proof(TtyCombinations, "combination_p01"),
            proof(TtyCombinations, "combination_p12"),
            proof(TtyCombinations, "combination_p15"),
            proof(TtyCombinations, "combination_p27"),
            proof(TtyCombinations, "combination_p30"),
        ],
    },
    Row {
        id: "I-before-queue",
        table: Table::Injection,
        case: "after a draw, before its queue: Prep dropped (H-E3), the next frame composited in full. A present draws and queues in one call, so the IPC reaches the head between presents only",
        proofs: &[
            proof(HoldsNever, "a_present_leaves_no_frame_drawn_and_unqueued"),
            proof(
                Presenter,
                "the_frame_after_composite_next_is_drawn_by_the_gpu_in_full",
            ),
            LOSS_PRIMARY,
        ],
    },
    Row {
        id: "I-after-queue",
        table: Table::Injection,
        case: "Queued(n): H-E15 keeps it; on screen at n's flip",
        proofs: &[
            proof(
                Presenter,
                "a_device_rebuild_keeps_the_pending_flip_and_queues_no_modeset",
            ),
            proof(HoldsL2, "a_rebuild_keeps_the_scanout_holds"),
            tty("a_loss_with_a_flip_pending_keeps_the_queued_hold_until_its_flip"),
        ],
    },
    Row {
        id: "I-before-replace",
        table: Table::Injection,
        case: "OnScreen(k) before the frame that replaces it: held until the replacing flip",
        proofs: &[
            proof(HoldsL2, "a_rebuild_keeps_the_scanout_holds"),
            REBUILD,
            LOSS_PRIMARY,
            LOSS_OVERLAY,
        ],
    },
    Row {
        id: "I-during-pause",
        table: Table::Injection,
        case: "VT paused: H-E12 and H-E15; retired by the first flip after the activation",
        proofs: &[
            HOLDS_CELLS,
            proof(HoldsL2, "a_rebuild_keeps_the_scanout_holds"),
            proof(
                TtyDeviceLost,
                "a_loss_while_paused_rebuilds_and_the_resume_redraws",
            ),
            tty("a_loss_while_paused_keeps_the_holds_until_the_first_flip_after_the_activation"),
        ],
    },
    Row {
        id: "I-during-dpms-off",
        table: Table::Injection,
        case: "during turn_off: H-E8, or the holds as they were if the turn-off is not done",
        proofs: &[
            HOLDS_CELLS,
            tty("a_loss_while_a_head_turns_off_keeps_its_holds_until_the_turn_off"),
        ],
    },
    Row {
        id: "I-census-20",
        table: Table::Injection,
        case: "app.scanout_holds, FBs, cursor BOs, DRM and dmabuf fds flat over 20 rebuilds",
        proofs: &[
            tty("twenty_rebuilds_while_scanning_out_leave_the_census_and_the_fds_flat"),
            proof(
                TtyDeviceLost,
                "a_hundred_rebuilds_with_a_layer_surface_that_never_commits",
            ),
        ],
    },
];

/// A row of `KmsOrder`'s table: an operation's four columns, cell by cell.
const fn kms_order(id: &'static str, case: &'static str) -> Row {
    Row {
        id,
        table: Table::KmsOrder,
        case,
        proofs: KMS_ORDER_CELLS,
    }
}

/// A row of the cursor's failure points (m5a-tables 2.3): composited before the same
/// present, exactly once; resting after two in a row.
const fn cursor_point(id: &'static str, case: &'static str) -> Row {
    Row {
        id,
        table: Table::Failures,
        case,
        proofs: CURSOR_POINTS,
    }
}
