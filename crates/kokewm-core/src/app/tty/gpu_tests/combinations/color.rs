// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan 6.3 on M5a's frame (F1's rig: the TTY loop on the fake KMS device and scanout, the
//! real renderer and elements): the surfaces of 6.3 in a fullscreen window on DP-2, each with
//! a capture and VRR of its row, and an HDR10 switch in the middle of each run. What the
//! policy decides for all 336 combinations of 6.3's axes is the L0 table's
//! (`output::planes::tests::color`, J-2991); here the TTY loop's frames show it with the
//! buffers clients send (8-bit RGB, RGB10, FP16 and the YCbCr ones a device exports) drawn by
//! the color elements, and the switch the L0 table cannot see: on SDR only the untagged 8-bit
//! RGB window is scanned out, every other one composited and held by no plane; the switch's
//! frames (from its black one) take no plane and the first draw of the new color is of the
//! whole output (ADR-011 decision 6); in HDR no plane takes a client buffer and the cursor is
//! composited (ADR-009); back in SDR it is as before. A color-managed cursor surface is
//! composited on SDR too, which keeps the window behind it off the primary plane.

use super::rig::{ColorSource, Run, Shown};
use crate::output::{CursorOutcome, PlaneFlags};
use crate::testkit::combinations::{
    Color, Combination, CursorSource, Head, Look, LossPoint, Offer, PlaneFault, Riding, Source,
    Turn, Vrr,
};
use crate::testkit::tty_journal::TtyEntry;
use koke_gpu::testing::GpuSlot;

/// A fullscreen window on DP-2 (SDR, the theme's cursor on its plane), its buffer the row's.
const BASE: Combination = Combination {
    id: "C-color",
    head: Head::Dp2,
    riding: Riding::None,
    offer: Offer::Fullscreen,
    color: Color::Sdr8,
    vrr: Vrr::Off,
    cursor: CursorSource::Theme,
    turn: Turn::Normal,
    look: Look::Identity,
    invert: false,
    locked: false,
    source: Source::Rgb8,
    fault: PlaneFault::None,
    loss: LossPoint::BeforeReplace,
};

/// What `c`'s head shows on SDR with a window of `color`: M5a's for the untagged 8-bit RGB
/// window; for any other the window composited and held by no plane, the cursor as before.
fn sdr_shown(c: &Combination, color: ColorSource) -> Shown {
    let mut shown = Shown::expected(c);
    if color != ColorSource::Untagged {
        shown.primary = false;
        shown.holds = 0;
    }
    shown
}

/// One row: `c` with a window of `color` shows [`sdr_shown`]; a switch to HDR whose frames
/// from its black one take no plane and whose first draw of the new color is of the whole
/// output; HDR as M5a's HDR head (nothing on a plane, the cursor composited); and SDR again
/// as before.
fn color_row(c: &Combination, color: ColorSource) {
    let _slot = GpuSlot::acquire();
    let mut run = Run::start_with(c, false, None);
    run.set_color_source(color);
    let sdr = sdr_shown(c, color);
    run.expect_shown(&sdr, "SDR");

    let queued = run.chain().queued_planes().len();
    let journal = run.journal_len();
    run.set_hdr(true);
    run.until_switched();
    // The switch's frames: from its black frame (an empty scene allowing no plane, ADR-011
    // decision 6) on; the frames queued before it are SDR's.
    let entries = run.journal_since(journal);
    let apply = entries
        .iter()
        .position(|e| matches!(e, TtyEntry::ColorApply(_)))
        .unwrap_or_else(|| panic!("{}: {entries:?}", run.label("the switch writes the color")));
    let frames = run.chain().queued_planes()[queued..].to_vec();
    let black = frames
        .iter()
        .position(|p| p.allowed == PlaneFlags::COMPOSITE && p.elements.is_empty())
        .unwrap_or_else(|| panic!("{}: {frames:?}", run.label("the switch's black frame")));
    for planes in &frames[black..] {
        assert!(
            planes.primary.is_none()
                && planes.overlays.is_empty()
                && planes.cursor != CursorOutcome::OnPlane,
            "{}: {planes:?}; the frames from the black one {:?}; the journal {entries:?}",
            run.label("a frame of the switch takes no plane"),
            frames[black..]
                .iter()
                .map(|p| (p.allowed, p.cursor, p.primary.is_some(), p.overlays.len()))
                .collect::<Vec<_>>()
        );
    }
    let drawn_after = entries[apply..].iter().find_map(|e| match e {
        TtyEntry::Draw { full } => Some(*full),
        _ => None,
    });
    assert_eq!(
        drawn_after,
        Some(true),
        "{}: {entries:?}",
        run.label("the first draw of the new color is of the whole output")
    );
    let hdr = Shown::expected(&Combination {
        color: Color::Hdr,
        ..*c
    });
    run.expect_shown(&hdr, "HDR");

    run.set_hdr(false);
    run.until_switched();
    run.expect_shown(&sdr, "SDR again");
    run.end();
}

#[test]
fn an_untagged_8_bit_window_is_scanned_out_on_sdr_and_composited_in_hdr() {
    color_row(&BASE, ColorSource::Untagged);
}

#[test]
fn an_untagged_8_bit_window_under_a_capture_with_vrr_is_composited() {
    color_row(
        &Combination {
            id: "C-color-capture-vrr",
            riding: Riding::NoCursor,
            vrr: Vrr::Throttled,
            ..BASE
        },
        ColorSource::Untagged,
    );
}

#[test]
fn a_pq_window_of_the_outputs_description_is_composited_with_vrr() {
    color_row(
        &Combination {
            id: "C-color-pq-vrr",
            vrr: Vrr::Throttled,
            ..BASE
        },
        ColorSource::PqAsOutput,
    );
}

#[test]
fn a_pq_window_of_other_luminances_under_a_capture_with_the_cursor_is_composited() {
    color_row(
        &Combination {
            id: "C-color-pq-other-embedded",
            riding: Riding::Embedded,
            ..BASE
        },
        ColorSource::PqOther,
    );
}

#[test]
fn an_scrgb_window_under_a_capture_is_composited() {
    color_row(
        &Combination {
            id: "C-color-scrgb-capture",
            riding: Riding::NoCursor,
            ..BASE
        },
        ColorSource::ScRgb,
    );
}

#[test]
fn an_nv12_window_is_composited() {
    color_row(
        &Combination {
            id: "C-color-nv12",
            ..BASE
        },
        ColorSource::Nv12,
    );
}

#[test]
fn a_p010_window_of_pq_under_a_capture_with_the_cursor_and_vrr_is_composited() {
    color_row(
        &Combination {
            id: "C-color-p010-embedded-vrr",
            riding: Riding::Embedded,
            vrr: Vrr::Throttled,
            ..BASE
        },
        ColorSource::P010,
    );
}

#[test]
fn an_untagged_rgb10_window_under_a_capture_with_vrr_is_composited() {
    color_row(
        &Combination {
            id: "C-color-rgb10-capture-vrr",
            riding: Riding::NoCursor,
            vrr: Vrr::Throttled,
            ..BASE
        },
        ColorSource::Rgb10Sdr,
    );
}

/// The cursor of 6.3 that manages its color (ADR-029 decision 27): a client's cursor surface
/// of PQ on BT.2020 over the untagged 8-bit window is composited on SDR too (drawn once in
/// its tile), so that the window behind it stays off the primary plane; in HDR as any cursor.
#[test]
fn a_color_managed_cursor_is_composited_on_sdr_and_keeps_the_window_off_the_primary_plane() {
    let _slot = GpuSlot::acquire();
    let c = Combination {
        id: "C-color-cursor",
        cursor: CursorSource::ClientUnscaled,
        ..BASE
    };
    let mut run = Run::start_with(&c, false, None);
    run.set_color_source(ColorSource::Untagged);
    run.expect_shown(&Shown::expected(&c), "an untagged cursor surface");
    run.set_cursor_color_pq();
    let composited = Shown {
        primary: false,
        overlays: 0,
        cursor_plane: false,
        cursor_tiles: 1,
        holds: 0,
        vrr: false,
    };
    run.expect_shown(&composited, "a PQ cursor surface on SDR");
    run.set_hdr(true);
    run.until_switched();
    run.expect_shown(&composited, "a PQ cursor surface in HDR");
    run.end();
}
