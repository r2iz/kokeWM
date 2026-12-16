// SPDX-License-Identifier: GPL-3.0-or-later
//! m5a-plan F1 (6.2; m5a-tables 5.2): the pairwise L2 combinations in the TTY loop, on the
//! fake KMS device and scanout and a capture client of the real engine. Each of P01–P32
//! (`testkit::combinations::PAIRWISE`) runs twice, the same steps without and with a device
//! loss injected at its point (as `kokectl debug gpu-lost` does). Each run shows, once its
//! head settled, what m5a-tables 1.2, 1.3 and 2.1 let the planes take (the flags each frame
//! was drawn with, what the planes took, the holds, `ZERO_COPY`, VRR, and whether the cursor
//! was composited in its tile); the combination's plane fault composites what the plane
//! refused, once; and after the loss point the head shows the same again. The run with the
//! loss ends with one device (`gpu.devices`), as many modesets as the run without it, no
//! more VRR changes or tries, the first frame of the new device composited whatever the
//! wish, and no buffer let go by the rebuild (the holds wait for a flip or a turn-off).
//!
//! The six loss points (m5a-plan 4.9) as the loop reaches them: before a configuration of
//! the head (a mode change right after the loss, before the rebuild), before the queue of
//! the next frame (the window committed, the loop not run: the IPC loss comes between
//! presents, since a present draws and queues at once, m5a-tables 5.3 (5)'s note), after a
//! queue (its flip pending), before the frame on screen is replaced, while the session is
//! paused, and while the head is powered off.
//!
//! The two axes the pairs stand in for in the TTY loop (m5a-tables 5.2's note) have tests of
//! their own: an SDR head whose chain is at 10 bits takes no client buffer on a plane, and a
//! client's dmabuf that is not 8-bit RGB is not imported.

mod color;
mod hand;
mod rig;
mod shell;

use koke_gpu::testing::GpuSlot;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::Id;

use crate::output::drm::ScanoutDepth;
use crate::output::{CursorOutcome, ElementOutcome, NotTakenAt, PlaneFlags, RenderingFallback};
use crate::testkit::combinations::{
    Color, Combination, CursorSource, Head, Look, LossPoint, Offer, PAIRWISE, PlaneFault, Riding,
    Source, Turn, Vrr,
};
use crate::testkit::fake_scanout::QueuedPlanes;
use rig::{LossSeen, Run, Shown};

/// What one run of a combination saw of its device and KMS.
#[derive(Debug)]
struct Seen {
    modesets: usize,
    vrr_tries: usize,
    vrr_changes: Vec<bool>,
    devices: u64,
    loss: LossSeen,
}

/// What a run does once its head settled as its combination asks (and showed so): a pairwise
/// row's fault and loss point, or a hand-written row's crossing.
type Steps = fn(&mut Run, &Shown);

/// One run of `c` (with a second head, if `second`), with the loss or without it: the head
/// settles and shows what [`Shown::expected`] says (and `ZERO_COPY` with it), then `steps`.
fn observe(c: &Combination, second: Option<Head>, lose: bool, steps: Steps) -> Seen {
    let expected = Shown::expected(c);
    let mut run = Run::start_with(c, lose, second);
    run.expect_shown(&expected, "settled");
    if c.offer != Offer::None {
        let zero_copy = expected.primary || expected.overlays > 0;
        assert_eq!(run.zero_copy(), zero_copy, "{}", run.label("ZERO_COPY"));
    }
    steps(&mut run, &expected);
    let flags = run.drawn_flags();
    assert!(
        flags
            .iter()
            .all(|f| !f.skip_cursor_only_updates || f.cursor),
        "{}: {flags:?}",
        run.label("a skip of cursor-only updates wants the cursor plane")
    );
    let seen = Seen {
        modesets: run.modesets(),
        vrr_tries: run.vrr_tries(),
        vrr_changes: run.vrr_changes(),
        devices: run.devices(),
        loss: std::mem::take(&mut run.loss),
    };
    run.end();
    seen
}

/// A pairwise row's steps: its plane fault composites what the plane refused, once, and the
/// head shows the same again; then its loss point, after which the head shows the same.
fn pairwise_steps(run: &mut Run, expected: &Shown) {
    let before = run.last_planes();
    if let Some(faulted) = run.fault() {
        check_fault(run, expected, &before, &faulted);
        run.expect_shown(expected, "after the fault");
    }
    run.lose_at_point();
    run.expect_shown(expected, "after the loss point");
}

/// The frame the plane fault went to composited what the plane refused (cp-m5a-4-review
/// G3-1: by what it drew): what the primary or the overlay planes showed in the frame
/// before (`before`) was tried, refused and drawn; a cursor its plane refused was drawn
/// once by the same frame, and a composited cursor once as before.
fn check_fault(run: &mut Run, expected: &Shown, before: &QueuedPlanes, faulted: &QueuedPlanes) {
    let what = run.label("the faulted frame");
    let refused_and_drawn = |id: &Id| {
        assert_eq!(
            faulted.elements.get(id),
            Some(&ElementOutcome::Rendering(Some(
                RenderingFallback::ScanoutFailed
            ))),
            "{what}: {faulted:?}"
        );
        assert!(faulted.drawn.contains(id), "{what}: {faulted:?}");
    };
    match run.c.fault {
        PlaneFault::None => {}
        PlaneFault::Primary => {
            assert_eq!(faulted.primary, None, "{what}: {faulted:?}");
            // Smithay tries the overlay planes after a primary plane that refused: one may
            // take what the primary plane showed.
            before
                .primary
                .iter()
                .filter(|id| !faulted.overlays.contains(id))
                .for_each(refused_and_drawn);
        }
        PlaneFault::Overlays => {
            assert!(faulted.overlays.is_empty(), "{what}: {faulted:?}");
            before.overlays.iter().for_each(refused_and_drawn);
        }
        PlaneFault::Cursor => {
            if expected.cursor_plane {
                assert_eq!(
                    faulted.cursor,
                    CursorOutcome::NotTaken(NotTakenAt::Test),
                    "{what}: composited in the same frame"
                );
            } else {
                assert_ne!(
                    faulted.cursor,
                    CursorOutcome::OnPlane,
                    "{what}: {faulted:?}"
                );
            }
            let shows = expected.cursor_plane || expected.cursor_tiles > 0;
            assert_eq!(
                run.cursor_tiles(faulted),
                usize::from(shows),
                "{what}: the cursor drawn once: {faulted:?}"
            );
        }
    }
}

/// Runs a pairwise row without the loss and with it, and compares the two.
///
/// No setting drives an SDR head at 10 bits in the TTY loop (its HDR driver shows black when
/// the depth and the color disagree), so an `Sdr10` row runs as SDR at 8 bits; each such
/// row has another axis that keeps the client buffers off the planes, so the head shows what
/// it would at 10 bits (the 10-bit row of m5a-tables 1.2 is the L0 table's and
/// `app::output_planes`'s).
fn run(c: &Combination) {
    if c.color == Color::Sdr10 {
        let at_8_bits = Combination {
            color: Color::Sdr8,
            ..*c
        };
        assert_eq!(
            Shown::expected(c),
            Shown::expected(&at_8_bits),
            "{}: shown as at 8 bits",
            c.id
        );
    }
    run_with(c, None, pairwise_steps);
}

/// Runs `c` (with a second head, if `second`) and `steps` without the loss and with it, and
/// compares the two (m5a-plan 4.9, 6.2): one device; no modeset, VRR change or VRR try for
/// the rebuild alone; the first frame of the new device composited on each head whatever
/// the wish; nothing the head held let go by the rebuild.
fn run_with(c: &Combination, second: Option<Head>, steps: Steps) {
    let _slot = GpuSlot::acquire();
    let kept = observe(c, second, false, steps);
    let lost = observe(c, second, true, steps);
    let id = c.id;
    assert_eq!(kept.devices, 1, "{id}");
    assert_eq!(lost.devices, 1, "{id}: one device after the rebuild");
    assert_eq!(
        lost.modesets, kept.modesets,
        "{id}: no modeset for the rebuild alone"
    );
    assert!(
        lost.vrr_changes.len() <= kept.vrr_changes.len() && lost.vrr_tries <= kept.vrr_tries,
        "{id}: no more VRR changes or tries with the loss: {lost:?} against {kept:?}"
    );
    assert_eq!(
        lost.vrr_changes.last(),
        kept.vrr_changes.last(),
        "{id}: the same VRR in the end"
    );
    let first = lost
        .loss
        .first_after
        .as_ref()
        .unwrap_or_else(|| panic!("{id}: no frame after the rebuild"));
    composited_whatever_the_wish(id, first);
    if second.is_some() {
        let first = lost
            .loss
            .second_first_after
            .as_ref()
            .unwrap_or_else(|| panic!("{id}: no frame of the second head after the rebuild"));
        composited_whatever_the_wish(id, first);
    }
    let at_rebuild = lost
        .loss
        .held_at_rebuild
        .as_ref()
        .unwrap_or_else(|| panic!("{id}: no rebuild seen"));
    for held in &lost.loss.held_before {
        assert!(
            at_rebuild.contains(held),
            "{id}: the rebuild let {held:?} go before a flip or a turn-off retired it"
        );
    }
}

/// The first frame of a new device takes no plane: it is drawn allowing none.
fn composited_whatever_the_wish(id: &str, first: &QueuedPlanes) {
    assert_eq!(
        first.allowed,
        PlaneFlags::COMPOSITE,
        "{id}: the first frame of the new device is composited whatever the wish"
    );
    assert!(
        first.primary.is_none()
            && first.overlays.is_empty()
            && first.cursor != CursorOutcome::OnPlane,
        "{id}: the first frame of the new device takes no plane: {first:?}"
    );
}

#[test]
fn combination_p01() {
    run(&PAIRWISE[0]);
}

#[test]
fn combination_p02() {
    run(&PAIRWISE[1]);
}

#[test]
fn combination_p03() {
    run(&PAIRWISE[2]);
}

#[test]
fn combination_p04() {
    run(&PAIRWISE[3]);
}

#[test]
fn combination_p05() {
    run(&PAIRWISE[4]);
}

#[test]
fn combination_p06() {
    run(&PAIRWISE[5]);
}

#[test]
fn combination_p07() {
    run(&PAIRWISE[6]);
}

#[test]
fn combination_p08() {
    run(&PAIRWISE[7]);
}

#[test]
fn combination_p09() {
    run(&PAIRWISE[8]);
}

#[test]
fn combination_p10() {
    run(&PAIRWISE[9]);
}

#[test]
fn combination_p11() {
    run(&PAIRWISE[10]);
}

#[test]
fn combination_p12() {
    run(&PAIRWISE[11]);
}

#[test]
fn combination_p13() {
    run(&PAIRWISE[12]);
}

#[test]
fn combination_p14() {
    run(&PAIRWISE[13]);
}

#[test]
fn combination_p15() {
    run(&PAIRWISE[14]);
}

#[test]
fn combination_p16() {
    run(&PAIRWISE[15]);
}

#[test]
fn combination_p17() {
    run(&PAIRWISE[16]);
}

#[test]
fn combination_p18() {
    run(&PAIRWISE[17]);
}

#[test]
fn combination_p19() {
    run(&PAIRWISE[18]);
}

#[test]
fn combination_p20() {
    run(&PAIRWISE[19]);
}

#[test]
fn combination_p21() {
    run(&PAIRWISE[20]);
}

#[test]
fn combination_p22() {
    run(&PAIRWISE[21]);
}

#[test]
fn combination_p23() {
    run(&PAIRWISE[22]);
}

#[test]
fn combination_p24() {
    run(&PAIRWISE[23]);
}

#[test]
fn combination_p25() {
    run(&PAIRWISE[24]);
}

#[test]
fn combination_p26() {
    run(&PAIRWISE[25]);
}

#[test]
fn combination_p27() {
    run(&PAIRWISE[26]);
}

#[test]
fn combination_p28() {
    run(&PAIRWISE[27]);
}

#[test]
fn combination_p29() {
    run(&PAIRWISE[28]);
}

#[test]
fn combination_p30() {
    run(&PAIRWISE[29]);
}

#[test]
fn combination_p31() {
    run(&PAIRWISE[30]);
}

#[test]
fn combination_p32() {
    run(&PAIRWISE[31]);
}

/// The fullscreen window's 8-bit dmabuf scanned out on DP-2 (SDR, the theme's cursor on its
/// plane), for the rows of the axes the pairs stand in for.
const SCANNED_OUT: Combination = Combination {
    id: "R-depth-source",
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

/// m5a-tables 1.2's row 5 (`Depth10`; F1's leftover, J-2108) in the TTY loop: no setting
/// drives an SDR head at 10 bits, and a head whose scanout buffers are 10 bits while its
/// color is SDR (the chain's depth set behind the app's back, as a color switch leaves it
/// for a moment) shows the HDR driver's black, composited: no plane takes a client buffer
/// (the flags allow none), and the hold retires at that frame's flip. Back at 8 bits, the
/// window is scanned out again.
#[test]
fn an_sdr_head_at_10_bits_takes_no_client_buffer_on_a_plane() {
    let _slot = GpuSlot::acquire();
    let expected = Shown::expected(&SCANNED_OUT);
    assert!(expected.primary, "the premise: scanned out");
    let mut run = Run::start_with(&SCANNED_OUT, false, None);
    run.expect_shown(&expected, "at 8 bits");

    run.force_depth(ScanoutDepth::Bits10);
    run.commit_content();
    run.settle();
    let planes = run.last_planes();
    assert_eq!(planes.allowed, PlaneFlags::COMPOSITE, "{planes:?}");
    assert!(
        planes.primary.is_none() && planes.overlays.is_empty(),
        "{planes:?}"
    );
    assert_eq!(
        run.hold_states(),
        [],
        "the hold retired at the black frame's flip"
    );

    run.force_depth(ScanoutDepth::Bits8);
    run.expect_shown(&expected, "back at 8 bits");
    run.end();
}

/// m5a-tables 1.3's `Source` row (F1's leftover, J-2109) in the TTY loop, since M5b's D0: a
/// client's 10-bit RGB dmabuf (LINEAR, which the GPU's allocator makes) is imported, for its
/// start-up check passed (`vk_smithay::formats`), and the window stays scanned out in its
/// 8-bit buffer. Such a buffer never reaches a plane: the plane policy composites every
/// dmabuf that is not 8-bit RGB (`output::planes`, the `Source` row), and no scanout tranche
/// offers it (`app::dmabuf::scanout_formats`; ADR-029 decision 27).
#[test]
fn a_client_dmabuf_of_10_bit_rgb_is_imported_and_leaves_the_scanout_alone() {
    let _slot = GpuSlot::acquire();
    let expected = Shown::expected(&SCANNED_OUT);
    let mut run = Run::start_with(&SCANNED_OUT, false, None);
    run.expect_shown(&expected, "8-bit RGB");

    for fourcc in [Fourcc::Xrgb2101010, Fourcc::Argb2101010] {
        let refused = run.ask_dmabuf(fourcc);
        assert_eq!(refused, None, "{fourcc:?} is imported");
    }
    run.expect_shown(&expected, "still the 8-bit buffer");
    run.end();
}
