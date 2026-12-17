// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 tests of `DrmPresenter` atomic async page-flip gating, acceptance vs request tracking,
//! same-frame ordinary fallback, failure handling, and incompatible-plane rejection.

use rustix::io::Errno;
use smithay::backend::renderer::element::{Element as _, Id, Kind};
use smithay::utils::Rectangle;

use super::{BLUE, H, OnPlanes, Rig, W};
use crate::output::drm::AsyncFlipRequest;
use crate::output::vrr::VrrTry;
use crate::output::{
    OutputPresenter as _, PlaneFlags, PresentError, PresentOutcome, PrimaryOutcome,
};
use crate::testkit::fake_scanout::{CommitFailure, FakePlanes};
use crate::testkit::scanout_elements::PlaneElement;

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
    assert!(!queued.requested_async);
    assert!(!queued.async_flip);
    rig.flip();
}
