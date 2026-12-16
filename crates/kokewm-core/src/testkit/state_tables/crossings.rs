// SPDX-License-Identifier: GPL-3.0-or-later
//! The crossings (m5a-tables 5.3 (3)) a presenter shows today, with a cursor on the cursor
//! plane, a window on an overlay and a full-screen window on the primary plane: a device
//! rebuild, a VT round trip and DPMS off and on. The decisions after them (which flags the
//! next frames get) are the plane policy's, wired by D3, C1 and D5.

use super::rig::{ALL_FLAGS, Rig, scanned};
use crate::output::drm::refused_for_session;
use crate::output::vrr::VrrTry;
use crate::output::{CursorOutcome, OutputPresenter, PlaneFlags, PlaneOutcome, PrimaryOutcome};
use crate::testkit::scanout_elements::PlaneElement;
use crate::testkit::tty_journal::TtyEntry;

/// Every element of `scene` (the rig's [`on_every_plane`](super::rig::Scene::on_every_plane))
/// on its plane.
fn assert_on_their_planes(planes: &PlaneOutcome, scene: &[PlaneElement], at: &str) {
    assert_eq!(
        planes.primary,
        PrimaryOutcome::Scanout(scanned(&scene[2])),
        "{at}"
    );
    assert_eq!(planes.overlays, [scanned(&scene[1])], "{at}");
    assert_eq!(planes.cursor, CursorOutcome::OnPlane, "{at}");
}

/// A device rebuild (the render state's `rebuild_device`: buffer ages reset and a composited
/// frame owed) with every plane in use and VRR on: the first frame is composited by the new
/// device in full, with no plane (the client buffers and the cursor drawn, a page flip, no
/// modeset); VRR stays as it was, with no try and no change (V-E15); the next frame puts every
/// element on its plane again.
#[test]
fn a_rebuild_composites_one_frame_then_the_planes_take_their_elements_again() {
    let mut rig = Rig::new();
    let scene = rig.scene.on_every_plane();
    rig.settle(&scene, ALL_FLAGS);
    assert_eq!(
        rig.presenter.try_vrr(true).expect("tried"),
        VrrTry::Prepared
    );
    rig.settle(&scene, ALL_FLAGS);
    assert!(rig.chain().vrr_enabled());
    let shown = rig.chain().on_screen_scanned_out();

    rig.presenter.reset_buffer_ages();
    rig.presenter.composite_next();
    let (frame, planes) = rig.queue(&scene, ALL_FLAGS);
    rig.flip();

    assert_eq!(
        rig.chain().drawn_flags().last(),
        Some(&PlaneFlags::COMPOSITE)
    );
    assert!(frame.gpu_work.is_some());
    assert_eq!(planes.primary, PrimaryOutcome::Composited);
    assert_eq!(planes.overlays, []);
    assert_eq!(planes.cursor, CursorOutcome::Composited);
    assert_eq!(rig.cursors_drawn(), 1);
    assert_eq!(rig.chain().on_screen_scanned_out(), []);
    let calls = rig.calls();
    assert!(
        !calls.iter().any(|c| matches!(c, TtyEntry::TryVrr { .. })),
        "{calls:?}"
    );
    assert!(
        calls.contains(&TtyEntry::Queue { modeset: false }),
        "{calls:?}"
    );
    assert_eq!(rig.chain().queued_vrr().last(), Some(&true));

    let planes = rig.show(&scene, ALL_FLAGS);
    assert_on_their_planes(&planes, &scene, "the frame after the composited one");
    assert_eq!(rig.chain().on_screen_scanned_out(), shown);
    assert!(rig.chain().vrr_enabled());
}

/// A VT round trip with every plane in use: while the session is paused a present is refused
/// as the session going away, and the frame shown before the pause stays (H-E12); after the
/// activation (which turned the outputs off) and the presenter's resume, the first frame is a
/// modeset that puts every element on its plane again (H-E13).
#[test]
fn a_vt_round_trip_puts_every_element_on_its_plane_from_the_first_frame() {
    let mut rig = Rig::new();
    let scene = rig.scene.on_every_plane();
    rig.settle(&scene, ALL_FLAGS);
    let shown = rig.chain().on_screen_scanned_out();

    rig.chain_mut().set_active(false);
    let paused = rig.present(&scene, ALL_FLAGS).expect_err("paused");
    assert!(refused_for_session(&paused), "{paused:?}");
    assert!(!rig.presenter.flip_pending());
    assert_eq!(rig.chain().on_screen_scanned_out(), shown);
    rig.chain_mut().turn_outputs_off();
    rig.chain_mut().set_active(true);
    rig.presenter.resume().expect("resumed");
    rig.calls();

    let planes = rig.show(&scene, ALL_FLAGS);

    assert_on_their_planes(&planes, &scene, "the first frame after the resume");
    assert_eq!(
        rig.calls(),
        [
            TtyEntry::Draw { full: false },
            TtyEntry::Queue { modeset: true },
            TtyEntry::Flip
        ]
    );
    assert_eq!(rig.chain().on_screen_scanned_out(), shown);
}

/// DPMS off with every plane in use: the CRTC goes off and shows nothing (H-E8: the turn-off
/// is the evidence that retires the holds); the next frame is the modeset that lights the
/// CRTC with every element on its plane again.
#[test]
fn dpms_off_and_on_puts_every_element_on_its_plane_with_the_modeset() {
    let mut rig = Rig::new();
    let scene = rig.scene.on_every_plane();
    rig.settle(&scene, ALL_FLAGS);
    let shown = rig.chain().on_screen_scanned_out();

    rig.presenter.turn_off().expect("turned off");

    assert_eq!(rig.chain().on_screen_scanned_out(), []);
    assert_eq!(rig.chain().on_screen_cursor(), None);
    rig.calls();
    let planes = rig.show(&scene, ALL_FLAGS);
    assert_on_their_planes(&planes, &scene, "the frame that lights the CRTC");
    assert_eq!(
        rig.calls(),
        [
            TtyEntry::Draw { full: false },
            TtyEntry::Queue { modeset: true },
            TtyEntry::Flip
        ]
    );
    assert_eq!(rig.chain().on_screen_scanned_out(), shown);
    assert_eq!(rig.chain().on_screen_cursor(), Some(scene[0].geometry));
}
