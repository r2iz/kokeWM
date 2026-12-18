// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 tests of `DrmPresenter` atomic async page-flip gating, acceptance vs request tracking,
//! same-frame ordinary fallback, failure handling, and incompatible-plane rejection.

use rustix::io::Errno;
use smithay::backend::renderer::element::{Element as _, Id, Kind};
use smithay::utils::Rectangle;

use super::{BLUE, H, OnPlanes, Rig, ScanoutDepth, W};
use crate::output::drm::AsyncFlipRequest;
use crate::output::vrr::VrrTry;
use crate::output::{
    OutputPresenter as _, PlaneFlags, PresentError, PresentOutcome, PrimaryOutcome,
};
use crate::testkit::fake_scanout::{CommitFailure, DrawFailure, FakePlanes};
use crate::testkit::log_capture::capture;
use crate::testkit::scanout_elements::PlaneElement;

#[test]
fn a_decline_replaces_an_arm_and_reports_its_reason_for_one_frame() {
    let mut rig = Rig::warm();
    rig.chain().set_async_capable(true);
    let totals = rig.presenter.async_totals();
    rig.part.recolor();
    rig.presenter.arm_async_next(AsyncFlipRequest {
        owner: rig.part.id.clone(),
    });
    rig.presenter.decide_async_next(Err("no_new_buffer"));
    rig.presenter
        .resolve_async_owner(|_| panic!("no owner to map"));
    let (_, log) = capture(|| rig.present().unwrap());
    let frame = rig.flip();
    assert_eq!(rig.presenter.last_queued(), Some(frame));
    assert_eq!(frame.async_reason, "no_new_buffer");
    assert_eq!(
        log.lines("queued")[0].field("async_reason"),
        Some(frame.async_reason)
    );
    assert!(!frame.armed_async && !frame.requested_async && !frame.async_flip);
    assert_eq!(rig.presenter.async_totals(), totals);

    rig.part.recolor();
    rig.present().unwrap();
    assert_eq!(rig.flip().async_reason, "not_armed");
}

#[test]
fn a_new_authorization_replaces_a_decline_and_maps_the_owner() {
    let mut rig = Rig::warm();
    rig.chain().set_async_capable(true);
    rig.part.recolor();
    rig.presenter.decide_async_next(Err("source_baseline"));
    rig.presenter
        .decide_async_next(Ok(AsyncFlipRequest { owner: Id::new() }));
    rig.presenter
        .resolve_async_owner(|_| Some(rig.part.id.clone()));
    rig.present().unwrap();
    let frame = rig.flip();
    assert!(frame.armed_async && frame.requested_async && frame.async_flip);
    assert_eq!(frame.async_reason, "accepted");
}

#[test]
fn a_skip_or_pending_flip_consumes_the_decline() {
    let mut rig = Rig::warm();
    let last = rig.presenter.last_queued();
    rig.presenter.decide_async_next(Err("no_new_buffer"));
    assert_eq!(rig.present().unwrap(), PresentOutcome::Skipped);
    assert_eq!(rig.presenter.last_queued(), last);
    rig.part.recolor();
    rig.present().unwrap();
    rig.presenter.decide_async_next(Err("no_new_buffer"));
    assert!(matches!(rig.present(), Err(PresentError::Kms(_))));
    assert_eq!(rig.flip().async_reason, "not_armed");

    rig.part.recolor();
    rig.present().unwrap();
    assert_eq!(rig.flip().async_reason, "not_armed");
}

#[test]
fn a_draw_or_queue_error_consumes_the_decline() {
    let mut rig = Rig::warm();
    rig.part.recolor();
    rig.chain().fail_next_draw(DrawFailure::Exhausted);
    rig.presenter.decide_async_next(Err("no_new_buffer"));
    assert!(matches!(
        rig.present(),
        Err(PresentError::SwapchainExhausted)
    ));
    rig.present().unwrap();
    assert_eq!(rig.flip().async_reason, "not_armed");

    let last = rig.presenter.last_queued();
    rig.part.recolor();
    rig.chain().fail_next_queue(CommitFailure::Errno(Errno::IO));
    rig.presenter.decide_async_next(Err("no_new_buffer"));
    assert!(matches!(rig.present(), Err(PresentError::Kms(_))));
    assert_eq!(rig.presenter.last_queued(), last);
    rig.present().unwrap();
    assert_eq!(rig.flip().async_reason, "not_armed");
}

#[test]
fn disarming_or_resetting_the_baseline_clears_either_decision() {
    let resets: [fn(&mut Rig); 4] = [
        |rig| rig.presenter.disarm_async_next(),
        |rig| rig.presenter.composite_next(),
        |rig| rig.presenter.resume().unwrap(),
        |rig| rig.presenter.set_format(ScanoutDepth::Bits10).unwrap(),
    ];
    for reset in resets {
        for armed in [false, true] {
            let mut rig = Rig::warm();
            rig.chain().set_async_capable(true);
            let decision = if armed {
                Ok(AsyncFlipRequest {
                    owner: rig.part.id.clone(),
                })
            } else {
                Err("no_new_buffer")
            };
            rig.presenter.decide_async_next(decision);
            reset(&mut rig);
            rig.part.recolor();
            rig.present().unwrap();
            let frame = rig.flip();
            assert_eq!(frame.async_reason, "not_armed");
            assert!(!frame.armed_async && !frame.requested_async && !frame.async_flip);
        }
    }
}

#[test]
fn async_totals_count_only_successfully_queued_non_repeat_frames() {
    let mut rig = Rig::warm();
    rig.chain().set_async_capable(true);
    rig.presenter.try_vrr(true).unwrap();
    rig.present().unwrap();
    rig.flip();
    assert_eq!(rig.presenter.async_totals().requested, 0);
    assert_eq!(rig.presenter.async_totals().accepted, 0);

    let request = AsyncFlipRequest {
        owner: rig.part.id.clone(),
    };
    rig.chain().reject_next_async();
    rig.part.recolor();
    rig.presenter.arm_async_next(request.clone());
    rig.present().unwrap();
    assert_eq!(rig.presenter.async_totals().requested, 1);
    assert_eq!(rig.presenter.async_totals().accepted, 0);
    assert!(!rig.flip().async_flip);

    rig.part.recolor();
    rig.presenter.arm_async_next(request.clone());
    rig.present().unwrap();
    let totals = rig.presenter.async_totals();
    assert_eq!((totals.requested, totals.accepted), (2, 1));
    let accepted = rig.flip();
    assert!(accepted.async_flip);
    assert!(rig.presenter.repeat_current().unwrap());
    assert!(!rig.flip().async_flip);
    assert_eq!(rig.presenter.last_queued(), Some(accepted));
    assert_eq!(rig.presenter.async_totals(), totals);

    rig.part.recolor();
    rig.presenter.arm_async_next(request);
    rig.chain().reject_next_async();
    rig.chain().fail_next_queue(CommitFailure::Errno(Errno::IO));
    assert!(rig.present().is_err());
    assert_eq!(rig.presenter.last_queued(), Some(accepted));
    assert_eq!(rig.presenter.async_totals(), totals);
    rig.present().unwrap();
    let retry = rig.flip();
    assert!(!retry.requested_async && !retry.async_flip);
    assert_eq!(rig.presenter.async_totals(), totals);
}

#[test]
fn unsupported_modifier_keeps_sync_on_both_paths_and_recovery_requires_acceptance() {
    for direct in [false, true] {
        let mut rig = if direct {
            Rig::on_planes(OnPlanes::Scanout)
        } else {
            Rig::warm()
        };
        rig.chain().set_async_capable(true);
        let current = rig.presenter.swapchain_format().unwrap();
        let owner = if direct {
            rig.window.as_ref().unwrap().id().clone()
        } else {
            rig.part.id.clone()
        };
        rig.chain().set_async_formats(Default::default());
        for n in 0..4 {
            if n == 2 {
                rig.chain()
                    .set_async_formats([current].into_iter().collect());
                rig.chain().reject_next_async();
            }
            if direct {
                rig.change_on_plane(OnPlanes::Scanout);
            } else {
                rig.part.recolor();
            }
            rig.presenter.arm_async_next(AsyncFlipRequest {
                owner: owner.clone(),
            });
            let PresentOutcome::Queued(_, planes) = rig.present().unwrap() else {
                panic!()
            };
            assert_eq!(matches!(planes.primary, PrimaryOutcome::Scanout(_)), direct);
            let frame = rig.flip();
            assert_eq!(frame.requested_async, n >= 2);
            assert_eq!(frame.async_flip, n == 3);
            assert_eq!(rig.presenter.async_pacing_ready(), n == 3);
            assert_eq!(
                frame.async_reason,
                [
                    "unsupported_modifier",
                    "unsupported_modifier",
                    "sync_fallback",
                    "accepted"
                ][n]
            );
        }
    }
}

#[test]
fn known_synchronous_frames_keep_the_vrr_limiter_after_async_acceptance() {
    let mut rig = Rig::warm();
    rig.chain().set_async_capable(true);
    rig.part.recolor();
    rig.presenter.arm_async_next(AsyncFlipRequest {
        owner: rig.part.id.clone(),
    });
    rig.present().unwrap();
    assert!(rig.flip().async_flip);
    assert!(rig.presenter.async_pacing_ready());
    rig.presenter.composite_due = true;
    assert!(!rig.presenter.async_pacing_ready());
    rig.presenter.composite_due = false;
    rig.presenter.try_vrr(true).unwrap();
    assert!(!rig.presenter.async_pacing_ready());
}

#[test]
fn unsupported_capability_never_requests_async() {
    let mut rig = Rig::on_planes(OnPlanes::Scanout);
    assert!(!rig.presenter.supports_async_page_flip());

    let owner = rig.window.as_ref().expect("window").id().clone();
    rig.change_on_plane(OnPlanes::Scanout);
    rig.presenter.arm_async_next(AsyncFlipRequest { owner });
    let outcome = rig.present().expect("ordinary flip succeeds");
    assert!(matches!(outcome, PresentOutcome::Queued(..)));

    let queued = rig.presenter.last_queued().expect("queued");
    assert!(!queued.requested_async);
    assert!(!queued.async_flip);
    let flipped = rig.presenter.flipped().expect("flip").expect("pending");
    assert!(!flipped.async_flip);
    assert_eq!(rig.presenter.flipped().expect("no duplicate"), None);
}

#[test]
fn compatible_direct_scanout_requests_and_accepts_async_with_single_completion() {
    let mut rig = Rig::on_planes(OnPlanes::Scanout);
    rig.chain().set_async_capable(true);
    assert!(rig.presenter.supports_async_page_flip());

    let owner = rig.window.as_ref().expect("window").id().clone();
    rig.change_on_plane(OnPlanes::Scanout);
    rig.presenter.arm_async_next(AsyncFlipRequest { owner });
    let outcome = rig.present().expect("async flip succeeds");
    let PresentOutcome::Queued(frame, planes) = outcome else {
        panic!("expected queued frame: {outcome:?}");
    };
    assert!(matches!(planes.primary, PrimaryOutcome::Scanout(_)));

    let queued = rig.presenter.last_queued().expect("queued");
    assert_eq!(queued.frame, frame);
    assert!(queued.requested_async);
    assert!(queued.async_flip);
    assert!(!queued.modeset);
    assert!(!queued.vrr);
    let totals = rig.presenter.async_totals();
    assert_eq!((totals.requested, totals.accepted), (1, 1));

    let flipped = rig
        .presenter
        .flipped()
        .expect("flip")
        .expect("one pending flip");
    assert_eq!(flipped.frame, frame);
    assert!(flipped.async_flip);
    assert_eq!(rig.presenter.flipped().expect("second flip is stale"), None);
}

#[test]
fn rejected_async_falls_back_to_ordinary_on_same_frame_and_reports_ordinary_acceptance() {
    let mut rig = Rig::on_planes(OnPlanes::Scanout);
    rig.chain().set_async_capable(true);
    rig.chain().reject_next_async();

    let owner = rig.window.as_ref().expect("window").id().clone();
    rig.change_on_plane(OnPlanes::Scanout);
    let queued_before = rig.chain().queued().len();
    rig.presenter.arm_async_next(AsyncFlipRequest { owner });
    let outcome = rig.present().expect("ordinary fallback succeeds");
    let PresentOutcome::Queued(frame, _) = outcome else {
        panic!("expected queued frame: {outcome:?}");
    };

    assert_eq!(
        rig.chain().queued().len(),
        queued_before + 1,
        "one submitted frame without an extra retry loop"
    );
    let queued = rig.presenter.last_queued().expect("queued");
    assert_eq!(queued.frame, frame);
    assert!(queued.armed_async);
    assert!(queued.requested_async, "async was requested");
    assert!(!queued.async_flip, "ordinary path was accepted");

    let flipped = rig.presenter.flipped().expect("flip").expect("pending");
    assert_eq!(flipped.frame, frame);
    assert!(!flipped.async_flip);
    assert_eq!(rig.presenter.flipped().expect("no duplicate"), None);
}

#[test]
fn rejected_async_whose_ordinary_fallback_fails_leaves_nothing_pending_and_recovers() {
    for errno in [Errno::IO, Errno::BUSY] {
        let mut rig = Rig::on_planes(OnPlanes::Scanout);
        rig.chain().set_async_capable(true);
        rig.chain().reject_next_async();
        rig.chain().fail_next_queue(CommitFailure::Errno(errno));

        let owner = rig.window.as_ref().expect("window").id().clone();
        rig.change_on_plane(OnPlanes::Scanout);
        rig.presenter.arm_async_next(AsyncFlipRequest { owner });
        let err = rig.present().expect_err("failed queue surfaces as error");
        assert!(matches!(err, PresentError::Kms(_)), "{err:?}");
        assert!(!rig.presenter.flip_pending());
        assert_eq!(rig.presenter.flipped().expect("nothing pending"), None);

        // Next frame presents cleanly and does not inherit the spent async arm.
        rig.change_on_plane(OnPlanes::Scanout);
        let outcome = rig.present().expect("recovery frame succeeds");
        assert!(matches!(outcome, PresentOutcome::Queued(..)));
        let queued = rig.presenter.last_queued().expect("queued");
        assert!(!queued.armed_async);
        assert!(!queued.requested_async);
        assert!(!queued.async_flip);
        rig.flip();
    }
}

#[test]
fn composited_fullscreen_allows_async_only_when_rendered_and_path_is_established() {
    let mut rig = Rig::warm();
    rig.chain().set_async_capable(true);
    let owner = rig.part.id.clone();

    rig.part.recolor();
    rig.presenter.arm_async_next(AsyncFlipRequest { owner });
    let outcome = rig.present().expect("composited async");
    let PresentOutcome::Queued(frame, planes) = outcome else {
        panic!("expected queued: {outcome:?}");
    };
    assert!(frame.gpu_work.is_some());
    assert!(matches!(planes.primary, PrimaryOutcome::Composited));
    let queued = rig.presenter.last_queued().expect("queued");
    assert!(queued.requested_async);
    assert!(queued.async_flip);
    rig.flip();

    // Unrelated owner id cannot request async on composited path.
    rig.part.recolor();
    rig.presenter
        .arm_async_next(AsyncFlipRequest { owner: Id::new() });
    let outcome = rig.present().expect("ordinary flip");
    assert!(matches!(outcome, PresentOutcome::Queued(..)));
    let queued = rig.presenter.last_queued().expect("queued");
    assert!(!queued.requested_async);
    assert!(!queued.async_flip);
    rig.flip();
}

#[test]
fn primary_path_transition_rejects_async() {
    let mut rig = Rig::on_planes(OnPlanes::Scanout);
    rig.chain().set_async_capable(true);
    let owner = rig.window.as_ref().expect("window").id().clone();
    rig.flags = PlaneFlags::COMPOSITE;
    rig.change_on_plane(OnPlanes::Scanout);
    rig.presenter.arm_async_next(AsyncFlipRequest { owner });
    let outcome = rig.present().expect("transition flips ordinarily");
    assert!(matches!(outcome, PresentOutcome::Queued(..)));
    assert!(!rig.presenter.last_queued().expect("queued").requested_async);
    rig.flip();
}

#[test]
fn direct_scanout_must_show_the_authorized_surface() {
    let mut rig = Rig::on_planes(OnPlanes::Scanout);
    rig.chain().set_async_capable(true);
    rig.change_on_plane(OnPlanes::Scanout);
    rig.presenter
        .arm_async_next(AsyncFlipRequest { owner: Id::new() });
    assert!(matches!(rig.present(), Ok(PresentOutcome::Queued(..))));
    assert!(!rig.presenter.last_queued().expect("queued").requested_async);
    rig.flip();
}

#[test]
fn vrr_switch_flips_synchronously() {
    let mut rig = Rig::on_planes(OnPlanes::Scanout);
    rig.chain().set_async_capable(true);
    let owner = rig.window.as_ref().expect("window").id().clone();
    assert_eq!(rig.presenter.try_vrr(true).unwrap(), VrrTry::Prepared);
    rig.change_on_plane(OnPlanes::Scanout);
    rig.presenter.arm_async_next(AsyncFlipRequest { owner });
    assert!(matches!(rig.present(), Ok(PresentOutcome::Queued(..))));
    let queued = rig.presenter.last_queued().expect("queued");
    assert!(queued.vrr);
    assert!(!queued.requested_async);
    rig.flip();
}

#[test]
fn moving_only_the_cursor_cannot_flip_async() {
    let mut rig = Rig::on_planes(OnPlanes::Scanout);
    rig.chain().set_async_capable(true);
    rig.chain().set_planes(FakePlanes {
        primary: true,
        overlays: 0,
        cursor: true,
    });
    rig.flags.cursor = true;
    rig.cursor = Some(PlaneElement::new(
        Kind::Cursor,
        Rectangle::new((4, 4).into(), (8, 8).into()),
        BLUE,
    ));
    rig.settle();
    let owner = rig.window.as_ref().expect("window").id().clone();
    rig.change_on_plane(OnPlanes::Cursor);
    rig.presenter.arm_async_next(AsyncFlipRequest { owner });
    assert!(matches!(rig.present(), Ok(PresentOutcome::Queued(..))));
    let queued = rig.presenter.last_queued().expect("queued");
    assert!(!queued.async_flip);
    rig.flip();
}

#[test]
fn active_overlay_rejects_async() {
    let mut rig = Rig::warm();
    rig.chain().set_async_capable(true);
    rig.chain().set_planes(FakePlanes {
        primary: false,
        overlays: 1,
        cursor: false,
    });
    rig.flags.overlay = true;
    let overlay_buf = rig.buffers.buffer();
    rig.window = Some(PlaneElement::client(
        Rectangle::new((W / 2, H / 2).into(), (W / 2, H / 2).into()),
        overlay_buf,
    ));
    rig.settle();
    rig.part.recolor();
    rig.presenter.arm_async_next(AsyncFlipRequest {
        owner: rig.part.id.clone(),
    });
    let PresentOutcome::Queued(frame, planes) = rig.present().expect("visible damage") else {
        panic!("expected a redraw behind the overlay");
    };
    assert!(frame.gpu_work.is_some());
    assert_eq!(planes.overlays.len(), 1);
    assert!(!rig.presenter.last_queued().expect("queued").requested_async);
    rig.flip();
}

#[test]
fn forced_composition_rejects_async() {
    let mut rig = Rig::on_planes(OnPlanes::Scanout);
    rig.chain().set_async_capable(true);
    let owner = rig.window.as_ref().expect("window").id().clone();
    rig.presenter.composite_next();
    rig.change_on_plane(OnPlanes::Scanout);
    rig.presenter.arm_async_next(AsyncFlipRequest { owner });
    assert!(matches!(rig.present(), Ok(PresentOutcome::Queued(..))));
    let queued = rig.presenter.last_queued().expect("queued");
    assert!(queued.armed_async);
    assert_eq!(queued.async_reason, "forced_composite");
    assert!(!queued.requested_async);
    assert_eq!(rig.presenter.async_totals().requested, 0);
    assert!(!queued.async_flip);
    rig.flip();
}
