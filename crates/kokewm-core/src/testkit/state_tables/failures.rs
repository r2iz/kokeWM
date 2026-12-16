// SPDX-License-Identifier: GPL-3.0-or-later
//! The failure points (m5a-tables 5.3 (2)) a presenter shows today: a queue refused with
//! EACCES, EBUSY or an inactive device, a flip given up and its late event, and the cursor
//! plane failing at each of its points.

use super::rig::{ALL_FLAGS, Rig, scanned};
use crate::output::drm::{ScanoutChain, refused_for_session};
use crate::output::vrr::VrrTry;
use crate::output::{CursorOutcome, NotTakenAt};
use crate::testkit::fake_scanout::{CommitFailure, PlaneRefusal};
use crate::testkit::tty_journal::TtyEntry;

/// The queue failures of the table: EACCES (the DRM master lost), EBUSY (any other KMS
/// failure: the fake has no errno of its own for it) and an inactive device.
const QUEUE_FAILURES: [CommitFailure; 3] = [
    CommitFailure::NotMaster,
    CommitFailure::Kms,
    CommitFailure::Inactive,
];

/// A queue refused (EACCES, EBUSY, `Inactive`) leaves nothing pending and the frame on screen
/// as it was: the refused frame's client buffers never reached KMS (H-E3), and the next
/// present scans them out. EACCES and `Inactive` are the session going away, EBUSY is not.
/// A VRR value the refused frame carried is put back (V-E8).
#[test]
fn a_refused_queue_drops_its_frame_and_puts_back_what_it_carried() {
    for failure in QUEUE_FAILURES {
        let mut rig = Rig::new();
        let mut scene = rig.scene.on_every_plane();
        rig.settle(&scene, ALL_FLAGS);
        let shown = rig.chain().on_screen_scanned_out();
        scene[2].commit(rig.buffers.buffer());
        rig.chain_mut().fail_next_queue(failure);

        let refused = rig.present(&scene, ALL_FLAGS).expect_err("refused");

        assert_eq!(
            refused_for_session(&refused),
            failure != CommitFailure::Kms,
            "{failure:?}"
        );
        assert!(!rig.presenter.flip_pending(), "{failure:?}");
        assert_eq!(rig.chain().on_screen_scanned_out(), shown, "{failure:?}");
        rig.show(&scene, ALL_FLAGS);
        assert!(
            rig.chain()
                .on_screen_scanned_out()
                .contains(&scanned(&scene[2])),
            "{failure:?}: the next present scans the new buffer out"
        );

        rig.settle(&scene, ALL_FLAGS);
        assert_eq!(
            rig.presenter.try_vrr(true).expect("tried"),
            VrrTry::Prepared
        );
        rig.chain_mut().fail_next_queue(failure);
        rig.present(&scene, ALL_FLAGS).expect_err("refused");

        assert!(!rig.chain().next_vrr(), "{failure:?}: put back");
        assert!(!rig.chain().vrr_enabled(), "{failure:?}");
        // The put-back value changes nothing, so no frame carries it on its own (V2 took out
        // the full composite of CP-M5a-P's P3-2, J-1804): the next frame with damage does.
        scene[2].commit(rig.buffers.buffer());
        rig.show(&scene, ALL_FLAGS);
        assert_eq!(rig.chain().queued_vrr().last(), Some(&false), "{failure:?}");
    }
}

/// A flip whose event does not come is given up (`abandon_flip`, after the wake's three
/// refreshes): its frame counts as on screen, and its late event finds no flip pending and
/// changes nothing. The next frame queues and flips as any other.
#[test]
fn an_abandoned_flip_and_its_late_event_change_nothing_more() {
    let mut rig = Rig::new();
    let mut scene = rig.scene.on_every_plane();
    rig.settle(&scene, ALL_FLAGS);
    scene[2].commit(rig.buffers.buffer());
    let (queued, _) = rig.queue(&scene, ALL_FLAGS);
    rig.calls();

    let abandoned = rig
        .presenter
        .abandon_flip()
        .expect("no error")
        .expect("the pending flip");
    let late = rig.presenter.flipped().expect("no error");

    assert_eq!(abandoned.frame, queued);
    assert_eq!(late, None, "the late event finds no flip pending");
    assert_eq!(rig.calls(), [TtyEntry::AbandonFlip]);
    assert!(
        rig.chain()
            .on_screen_scanned_out()
            .contains(&scanned(&scene[2])),
        "the frame given up counts as the one on screen"
    );
    scene[2].commit(rig.buffers.buffer());
    let (next, _) = rig.queue(&scene, ALL_FLAGS);
    assert!(next.id > queued.id);
    assert_eq!(rig.flip().frame, next);
}

/// The cursor plane failing at each point of m5a-tables 2.3: the same present composites the
/// cursor, which its frame draws exactly once and no plane shows; the next present puts it
/// on the plane again and draws no cursor.
#[test]
fn the_cursor_not_taken_at_each_point_is_composited_once_by_the_same_present() {
    for at in [
        NotTakenAt::Claim,
        NotTakenAt::Allocate,
        NotTakenAt::Export,
        NotTakenAt::Copy,
        NotTakenAt::Test,
    ] {
        let mut rig = Rig::new();
        let scene = rig.scene.cursor_only();
        rig.settle(&scene, ALL_FLAGS);
        assert!(rig.chain().on_screen_cursor().is_some(), "{at:?}");
        rig.chain_mut().refuse_next(PlaneRefusal::Cursor(at));

        let (frame, planes) = rig.queue(&scene, ALL_FLAGS);
        rig.flip();

        assert_eq!(planes.cursor, CursorOutcome::NotTaken(at));
        assert!(frame.gpu_work.is_some(), "{at:?}: composited at once");
        assert_eq!(rig.cursors_drawn(), 1, "{at:?}: exactly once");
        assert_eq!(rig.chain().on_screen_cursor(), None, "{at:?}");

        let planes = rig.show(&scene, ALL_FLAGS);
        assert_eq!(planes.cursor, CursorOutcome::OnPlane, "{at:?}");
        assert_eq!(rig.cursors_drawn(), 0, "{at:?}");
        assert_eq!(
            rig.chain().on_screen_cursor(),
            Some(scene[0].geometry),
            "{at:?}"
        );
    }
}
