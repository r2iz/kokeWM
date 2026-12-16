// SPDX-License-Identifier: GPL-3.0-or-later
//! m5a-tables 5.2's H01–H08: the crossings no pair of levels brings, in the TTY loop on the
//! fakes, each run without and with a device loss injected in its middle and compared as the
//! pairwise rows are (`run_with`). Each starts from a fullscreen window's dmabuf scanned out
//! on DP-2 (at 1.5, its cursor the theme's on the cursor plane), with VRR applied where the
//! row asks for it.
//!
//! H08 runs in two forms: the off commit KMS refuses as a head is powered off (DPMS: the head
//! stays on, still showing what its planes hold, and the next power off retires them), and
//! the one it refuses as the head's connector goes (m5a-tables 3.2's H-E10: what the planes
//! held stays held, `Unproven`, until a commit sets the CRTC anew, H-E11; ADR-028's addendum
//! of wave 4's F2, 1).

use koke_gpu::testing::GpuSlot;

use super::rig::{Run, Shown};
use super::run_with;
use crate::app::census_keys::SCANOUT_HOLDS;
use crate::app::scanout_holds::HoldState;
use crate::output::CursorOutcome;
use crate::testkit::combinations::{
    Color, Combination, CursorSource, Head, Look, LossPoint, Offer, PlaneFault, Riding, Source,
    Turn, Vrr,
};
use crate::testkit::fake_scanout::CommitFailure;

/// A fullscreen window's 8-bit dmabuf on DP-2, SDR, its cursor `cursor`, VRR `vrr`; no
/// capture, lock, effect, transform or fault. (The loss point is the row's own.)
const fn on_dp2(id: &'static str, vrr: Vrr, cursor: CursorSource) -> Combination {
    Combination {
        id,
        head: Head::Dp2,
        riding: Riding::None,
        offer: Offer::Fullscreen,
        color: Color::Sdr8,
        vrr,
        cursor,
        turn: Turn::Normal,
        look: Look::Identity,
        invert: false,
        locked: false,
        source: Source::Rgb8,
        fault: PlaneFault::None,
        loss: LossPoint::BeforeReplace,
    }
}

const H01: Combination = on_dp2("H01", Vrr::Throttled, CursorSource::Theme);
/// H02 hides the cursor: one composited in front of the window would keep it off the
/// primary plane.
const H02: Combination = on_dp2("H02", Vrr::Off, CursorSource::Hidden);
const H03: Combination = Combination {
    offer: Offer::None,
    ..on_dp2("H03", Vrr::Off, CursorSource::Theme)
};
const H04: Combination = on_dp2("H04", Vrr::Throttled, CursorSource::Theme);
const H05: Combination = on_dp2("H05", Vrr::Throttled, CursorSource::Theme);
const H06: Combination = on_dp2("H06", Vrr::Off, CursorSource::Theme);
const H07: Combination = on_dp2("H07", Vrr::Throttled, CursorSource::Theme);
const H08: Combination = on_dp2("H08", Vrr::Off, CursorSource::Theme);

/// H01: a capture (cursor as metadata) starts while the window is scanned out, its cursor on
/// the cursor plane and VRR applied: the next frame is composited in full and the cursor stays
/// on its plane, VRR stays; the loss comes while it rides; its end scans the window out again.
#[test]
fn h01_a_capture_starts_and_ends_over_a_scanout_with_vrr_and_the_cursor_plane() {
    run_with(&H01, None, |run, expected| {
        let riding = Shown::expected(&Combination {
            riding: Riding::NoCursor,
            ..run.c
        });
        let from = run.journal_len();
        run.start_capture(false);
        run.expect_shown(&riding, "a capture rides");
        assert_eq!(
            run.first_draw_since(from),
            Some(true),
            "{}",
            run.label("the next frame is drawn in full")
        );
        run.inject();
        run.recover();
        run.expect_shown(&riding, "a capture rides, after the loss");
        run.stop_capture();
        run.expect_shown(expected, "the capture ended");
    });
}

/// H02: the window's buffer reaches past DP-2's edge onto DP-4 (its client drew it wider
/// than told): DP-2 scans it out, DP-4 composites what shows of it; the buffer before is
/// let go only once both heads showed the next one.
#[test]
fn h02_one_buffer_scanned_out_on_one_head_and_composited_on_another() {
    run_with(&H02, Some(Head::Dp4), |run, expected| {
        let dp4 = run.second.expect("DP-4");
        let before = run.commit_wider(64);
        run.settle();
        let (dp2_planes, _) = run.planes_of(run.head());
        let Some(scanned) = dp2_planes.primary else {
            panic!("{}: {dp2_planes:?}", run.label("scanned out on DP-2"));
        };
        let (dp4_planes, _) = run.planes_of(dp4);
        assert!(
            matches!(
                dp4_planes.elements.get(&scanned),
                Some(crate::output::ElementOutcome::Rendering(_))
            ),
            "{}: {dp4_planes:?}",
            run.label("composited on DP-4")
        );

        run.set_auto_flip(false);
        run.commit_wider(64);
        let dp2 = run.head();
        run.until("both heads queued the next buffer", |r| {
            r.flip_pending_on(dp2) && r.flip_pending_on(dp4)
        });
        run.flip_head_of(dp4);
        for _ in 0..5 {
            run.iterate();
        }
        assert!(
            !run.window().is_dmabuf_released(before),
            "{}",
            run.label("DP-2 still shows the buffer")
        );
        run.flip_head_of(dp2);
        run.set_auto_flip(true);
        run.until("the buffer is let go", |r| {
            r.window().is_dmabuf_released(before)
        });

        run.inject();
        run.recover();
        run.expect_shown(expected, "after the loss");
    });
}

/// H03: the theme's cursor across the seam of DP-2 (1.5) and DP-4 (1.0), on the cursor
/// plane of each in an image of each output's size; again after the loss.
#[test]
fn h03_a_cursor_across_two_heads_on_both_cursor_planes() {
    run_with(&H03, Some(Head::Dp4), |run, _| {
        let dp4 = run.second.expect("DP-4");
        let at_the_seam = |run: &mut Run, phase: &str| {
            run.pointer_at(398.0, 100.0);
            run.settle();
            run.pointer_at(397.0, 100.0);
            run.settle();
            let dp2 = run.head();
            let widths: Vec<i32> = [dp2, dp4]
                .into_iter()
                .map(|head| {
                    let (planes, cursor) = run.planes_of(head);
                    assert_eq!(
                        planes.cursor,
                        CursorOutcome::OnPlane,
                        "{}",
                        run.label(phase)
                    );
                    cursor.expect("a cursor on the plane").size.w
                })
                .collect();
            assert_eq!(
                widths,
                [36, 24],
                "{}: each head's own image",
                run.label(phase)
            );
        };
        at_the_seam(run, "at the seam");
        run.inject();
        run.recover();
        at_the_seam(run, "at the seam, after the loss");
    });
}

/// H04: the session locks with a fullscreen lock surface of a dmabuf: the window is no
/// candidate, the lock surface is (the primary plane scans it out), no overlay, the theme's
/// cursor on its plane, and VRR is forbidden (it leaves); the loss comes while locked; the
/// unlock brings the window's scanout and VRR back.
#[test]
fn h04_a_lock_surface_is_scanned_out_with_the_themes_cursor_and_vrr_leaves() {
    run_with(&H04, None, |run, expected| {
        let locked = Shown {
            primary: true,
            overlays: 0,
            cursor_plane: true,
            cursor_tiles: 0,
            holds: 1,
            vrr: false,
        };
        run.lock_with_dmabuf();
        run.expect_shown(&locked, "locked");
        run.inject();
        run.recover();
        run.expect_shown(&locked, "locked, after the loss");
        run.unlock();
        run.expect_shown(expected, "unlocked");
    });
}

/// H05: from the window's scanout with VRR applied, a switch to HDR: the switch forbids VRR
/// while it lasts, the loss comes in its middle, and the head then shows HDR: composited
/// (the encode), the cursor composited (an HDR output), VRR applied again; the switch back to
/// SDR scans the window out again.
#[test]
fn h05_a_switch_to_hdr_from_a_scanout_with_vrr() {
    run_with(&H05, None, |run, expected| {
        let hdr = Shown::expected(&Combination {
            color: Color::Hdr,
            ..run.c
        });
        run.set_hdr(true);
        run.iterate();
        assert!(!run.vrr_wanted(), "{}", run.label("the switch forbids VRR"));
        run.inject();
        run.until_switched();
        run.recover();
        run.expect_shown(&hdr, "HDR");
        run.set_hdr(false);
        run.until_switched();
        run.expect_shown(expected, "SDR again");
    });
}

/// H06: the head powered off while its window is scanned out: what it held retires
/// (`Disabled`, none counted), the loss comes while it is off, and powered on it scans the
/// window out again.
#[test]
fn h06_dpms_off_and_on_during_a_scanout() {
    run_with(&H06, None, |run, expected| {
        run.power(false).expect("powered off");
        run.settle();
        assert_eq!(run.hold_states(), [], "{}", run.label("off"));
        assert_eq!(run.census(SCANOUT_HOLDS), 0, "{}", run.label("off"));
        run.inject();
        for _ in 0..3 {
            run.iterate();
        }
        run.power(true).expect("powered on");
        run.recover();
        run.expect_shown(expected, "powered on again");
    });
}

/// H07: a VT round trip during the window's scanout with VRR applied: the pause keeps what
/// the head holds and forbids VRR, the loss comes while paused, the activation's first flip
/// retires the old hold, and VRR comes back after its cooldown.
#[test]
fn h07_a_vt_round_trip_during_a_scanout_with_vrr() {
    run_with(&H07, None, |run, expected| {
        let before = run.hold_states();
        assert!(
            matches!(before[..], [HoldState::OnScreen(_)]),
            "{}: {before:?}",
            run.label("scanned out")
        );
        run.pause();
        assert_eq!(run.hold_states(), before, "{}", run.label("paused"));
        assert!(!run.vrr_wanted(), "{}", run.label("paused"));
        run.inject();
        for _ in 0..3 {
            run.iterate();
        }
        run.activate();
        run.recover();
        let after = run.hold_states();
        assert!(
            !after.iter().any(|state| before.contains(state)),
            "{}: {after:?}",
            run.label("the activation's first flip retired the old hold")
        );
        run.expect_shown(expected, "after the round trip");
    });
}

/// H08: KMS refuses the off commit of the head scanning the window out: the head stays on and
/// keeps what it holds; the loss comes then; the next power off retires every hold.
#[test]
fn h08_a_refused_off_commit_keeps_the_holds_until_the_next_one() {
    run_with(&H08, None, |run, expected| {
        run.chain().fail_next_turn_off(CommitFailure::Kms);
        assert!(run.power(false).is_err(), "{}", run.label("refused"));
        let held = run.hold_states();
        assert!(
            matches!(held[..], [HoldState::OnScreen(_)]),
            "{}: {held:?}",
            run.label("still shown")
        );
        run.inject();
        run.recover();
        run.expect_shown(expected, "after the loss");
        run.power(false).expect("powered off");
        run.settle();
        assert_eq!(run.hold_states(), [], "{}", run.label("off"));
        assert_eq!(run.census(SCANOUT_HOLDS), 0, "{}", run.label("off"));
        run.power(true).expect("powered on");
        run.expect_shown(expected, "powered on again");
    });
}

/// H08 as m5a-tables 5.2 has it (H-E10, then H-E11): KMS refuses to turn off the CRTC of
/// DP-2, scanning the window out, as DP-2's connector goes; what its planes held stays held
/// (the buffer may still show) while the window moves to DP-4; the loss comes then, and the
/// rebuild lets go of none of it; DP-2 plugged in again is driven on that CRTC, whose first
/// frame retires what stayed held, and scans the window out again.
#[test]
fn h08_an_unplugged_heads_refused_off_commit_keeps_its_holds_until_its_crtc_is_set() {
    run_with(&H08, Some(Head::Dp4), |run, expected| {
        assert_eq!(run.parked_holds(), 0, "{}", run.label("scanned out"));
        run.chain().fail_next_turn_off(CommitFailure::Kms);
        run.plug(false);
        run.settle();
        assert_eq!(
            run.parked_holds(),
            1,
            "{}",
            run.label("H-E10: the buffer may still show")
        );
        run.inject();
        for _ in 0..3 {
            run.iterate();
        }
        assert_eq!(
            run.parked_holds(),
            1,
            "{}",
            run.label("the rebuild lets go of nothing")
        );
        run.plug(true);
        run.recover();
        run.expect_shown(expected, "plugged in again");
        assert_eq!(
            run.parked_holds(),
            0,
            "{}",
            run.label("H-E11: the CRTC set anew retired it")
        );
    });
}

/// H01's other half (ADR-028 decision 12, J-1334; F1's leftover): while the window is scanned
/// out, the persistent scene is stale (it still has what showed before, here a white square
/// of a subsurface since unmapped), so the scanout leaves it unknown
/// (`InvalidateReason::PlanePath`): no capture-only encode answers from it. A screenshot
/// rides the output's next frame without a capture session before it to stop the scanout:
/// that frame draws the output whole, and the shot is written.
#[test]
fn h01_a_screenshot_over_a_scanout_is_drawn_whole_not_from_the_stale_scene() {
    let _slot = GpuSlot::acquire();
    let c = on_dp2("H01-shot", Vrr::Off, CursorSource::Theme);
    let scanned_out = Shown::expected(&c);
    let mut run = Run::start_with(&c, false, None);
    run.expect_shown(&scanned_out, "scanned out");
    let square = run.white_square();
    run.expect_shown(
        &Shown {
            primary: false,
            holds: 0,
            ..scanned_out.clone()
        },
        "composited under the square",
    );
    assert!(
        run.scene_known(),
        "{}",
        run.label("the scene has the square")
    );
    run.unmap(square);
    run.expect_shown(&scanned_out, "scanned out again");
    assert!(
        !run.scene_known(),
        "{}",
        run.label("the scanout left the stale scene unknown")
    );

    let from = run.journal_len();
    let shot = run.screenshot();

    assert_eq!(
        run.first_draw_since(from),
        Some(true),
        "{}",
        run.label("the screenshot's frame draws the output whole")
    );
    assert!(shot.is_file(), "{}", shot.display());
    run.end();
}
