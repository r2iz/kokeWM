// SPDX-License-Identifier: GPL-3.0-or-later
//! The presenter's flips for the CRTC's gamma ramp (ADR-046 decision 5), over the fake chain:
//! they show the frame on screen again, without drawing and without touching the planes, and
//! are pending as any flip is.

use std::cell::Cell;

use super::Rig;
use crate::output::drm::ShownAgain;
use crate::output::{OutputPresenter as _, PresentOutcome};
use crate::testkit::fake_scanout::CommitFailure;
use crate::testkit::tty_journal::TtyEntry;

/// Flips the ramp with a commit that goes through; whether the presenter let it.
fn flip_ramp(rig: &mut Rig) -> bool {
    rig.presenter
        .flip_ramp(|| Ok::<(), &str>(()))
        .is_some_and(|written| written.is_ok())
}

#[test]
fn a_ramp_flips_the_frame_on_screen_again_and_nothing_else() {
    let mut rig = Rig::warm();
    let last = rig.presenter.last_queued();
    let vrr = rig.presenter.vrr();
    rig.journal.take();

    assert!(flip_ramp(&mut rig));

    assert_eq!(rig.presenter.shows_again(), Some(ShownAgain::Ramp));
    assert!(rig.presenter.flip_pending());
    assert!(rig.present().is_err(), "one flip pending at most");
    let shown = rig.presenter.flipped().unwrap().expect("the ramp's flip");
    assert_eq!(shown.frame.gpu_work, None);
    assert!(!shown.modeset && !shown.async_flip);
    assert_eq!(rig.presenter.shows_again(), None);
    assert!(!rig.presenter.flip_pending());
    assert_eq!(rig.presenter.last_queued(), last);
    assert_eq!(rig.presenter.vrr(), vrr, "the CRTC keeps its VRR");
    assert_eq!(
        rig.journal.take(),
        [],
        "the chain is not asked for anything"
    );
    assert_eq!(
        rig.present().expect("an unchanged frame is no error"),
        PresentOutcome::Skipped,
        "nothing is owed after it"
    );
}

#[test]
fn a_ramp_waits_for_a_pending_flip_and_for_the_first_frame() {
    let asked = Cell::new(0);
    let write = || {
        asked.set(asked.get() + 1);
        Ok::<(), &str>(())
    };
    let mut rig = Rig::new();
    assert!(rig.presenter.flip_ramp(write).is_none(), "no frame yet");
    rig.present().expect("the first frame");
    assert!(rig.presenter.flip_ramp(write).is_none(), "its flip pends");
    rig.flip();
    assert_eq!(asked.get(), 0, "KMS was not asked");

    assert!(rig.presenter.flip_ramp(write).is_some());
    assert!(rig.presenter.flip_ramp(write).is_none(), "nor two at once");
    assert_eq!(asked.get(), 1);
}

/// A head powered on, or a session that is back, whose first modeset KMS refuses: its CRTC is
/// off still, and KMS would refuse the flip of any ramp.
#[test]
fn a_ramp_waits_for_the_first_frame_after_the_crtc_was_off() {
    let mut rig = Rig::warm();
    rig.presenter.turn_off().expect("turned off");
    assert!(!flip_ramp(&mut rig), "off");

    for lights in ["powered on", "activated"] {
        rig.presenter.resume().expect("resumed");
        rig.presenter.reset_buffer_ages();
        assert!(!flip_ramp(&mut rig), "{lights}: dark still");
        rig.chain().fail_next_queue(CommitFailure::Kms);
        rig.part.recolor();
        rig.present().expect_err("refused");
        assert!(!flip_ramp(&mut rig), "{lights}: dark still");
        rig.part.recolor();
        rig.present().expect("the first frame");
        rig.flip();
        assert!(flip_ramp(&mut rig), "{lights}: lit");
        rig.presenter.flipped().unwrap().expect("the ramp's flip");
    }
}

#[test]
fn a_ramp_kms_refuses_leaves_no_flip_pending() {
    let mut rig = Rig::warm();

    let refused = rig.presenter.flip_ramp(|| Err("busy"));

    assert_eq!(refused, Some(Err("busy")));
    assert!(!rig.presenter.flip_pending());
    assert_eq!(rig.presenter.shows_again(), None);
    assert!(flip_ramp(&mut rig));
}

/// Across a suspend: the chain, which queued nothing, has nothing to abandon.
#[test]
fn a_ramps_flip_is_abandoned_without_the_chain() {
    let mut rig = Rig::warm();
    let last = rig.presenter.last_queued();
    assert!(flip_ramp(&mut rig));
    rig.journal.take();

    assert!(rig.presenter.abandon_flip().unwrap().is_some());

    assert_eq!(rig.journal.take(), [] as [TtyEntry; 0]);
    assert_eq!(rig.presenter.shows_again(), None);
    assert_eq!(rig.presenter.flipped().unwrap(), None);
    assert_eq!(rig.presenter.last_queued(), last);
}
