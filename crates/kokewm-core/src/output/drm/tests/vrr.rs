// SPDX-License-Identifier: GPL-3.0-or-later
//! The presenter's VRR (m5a-plan V2, ADR-028 decision 15, m5a-tables 4.4), over the fake
//! chain with the recording renderer (L2): a value prepared without a modeset reaches KMS
//! only with a page flip, which the next present queues also when nothing is damaged (a
//! frame of its own, without GPU work; composited in full where the chain gives none); a
//! modeset made anyway carries the value wanted; the presenter follows the value through
//! the queue and the flip.

use super::{Rig, SETTLE_FRAMES};
use crate::output::PresentOutcome;
use crate::output::drm::ShownAgain;
use crate::output::vrr::{ModesetVrr, VrrState, VrrTry};
use crate::testkit::fake_scanout::CommitFailure;
use crate::testkit::tty_journal::TtyEntry;

/// Presents with nothing damaged: skipped.
fn idle(rig: &mut Rig) {
    assert_eq!(
        rig.present().expect("an unchanged frame is no error"),
        PresentOutcome::Skipped,
        "nothing is damaged"
    );
}

/// Presents and flips until a present has nothing to draw: the buffers whose contents a
/// full composite forgot catch up once each.
///
/// # Panics
/// If the output has not settled within [`SETTLE_FRAMES`] presents.
fn settle(rig: &mut Rig) {
    for _ in 0..SETTLE_FRAMES {
        if rig.present().expect("a catch-up frame") == PresentOutcome::Skipped {
            return;
        }
        rig.flip();
    }
    panic!("the output did not settle within {SETTLE_FRAMES} presents");
}

/// J-1565, decided in V2: with patch 13's `crtc_change` the frame that carries a VRR change
/// on a still output shows the frame on screen again, without GPU work and without the full
/// composite and catch-ups that CP-M5a-P's P3-2 paid.
#[test]
fn a_vrr_change_on_an_output_without_damage_is_carried_by_a_frame_of_its_own() {
    let mut rig = Rig::warm();

    for on in [true, false] {
        idle(&mut rig);
        rig.journal.take();

        assert_eq!(rig.presenter.try_vrr(on).unwrap(), VrrTry::Prepared);
        let outcome = rig.present().expect("the frame carrying the value");
        let PresentOutcome::Queued(frame, _) = outcome else {
            panic!("a frame is queued to carry VRR {on}: {outcome:?}");
        };
        assert_eq!(frame.gpu_work, None, "no GPU work: {frame:?}");
        let queued = rig.presenter.last_queued().expect("queued");
        assert!(!queued.modeset, "a page flip, not a modeset");
        assert_eq!(queued.vrr, on);
        rig.flip();

        assert_eq!(rig.chain().vrr_enabled(), on);
        assert_eq!(
            rig.journal.take(),
            [
                TtyEntry::TryVrr {
                    on,
                    outcome: Some(VrrTry::Prepared)
                },
                TtyEntry::Draw { full: false },
                TtyEntry::Queue { modeset: false },
                TtyEntry::Flip,
            ]
        );
        idle(&mut rig);
    }
}

/// The fallback of P3-2: a chain whose draw gives no frame for a prepared change (Smithay
/// without patch 13's `crtc_change`) gets one composited in full, which carries the value.
#[test]
fn a_chain_that_gives_no_frame_for_a_vrr_change_gets_a_composited_one() {
    let mut rig = Rig::warm();
    rig.chain().give_vrr_frames(false);
    rig.journal.take();

    assert_eq!(rig.presenter.try_vrr(true).unwrap(), VrrTry::Prepared);
    let outcome = rig.present().expect("the frame carrying the value");

    let PresentOutcome::Queued(frame, _) = outcome else {
        panic!("a frame is queued to carry VRR: {outcome:?}");
    };
    assert!(frame.gpu_work.is_some(), "composited: {frame:?}");
    rig.flip();
    assert!(rig.chain().vrr_enabled());
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::TryVrr {
                on: true,
                outcome: Some(VrrTry::Prepared)
            },
            TtyEntry::Draw { full: false },
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: false },
            TtyEntry::Flip,
        ]
    );
    settle(&mut rig);
    idle(&mut rig);
}

#[test]
fn a_vrr_try_that_changes_nothing_queues_no_frame() {
    let mut rig = Rig::warm();

    assert_eq!(rig.presenter.try_vrr(false).unwrap(), VrrTry::Prepared);
    idle(&mut rig);

    rig.chain().set_vrr_needs_modeset(true);
    assert_eq!(rig.presenter.try_vrr(true).unwrap(), VrrTry::Refused);
    idle(&mut rig);

    rig.chain().set_vrr_needs_modeset(false);
    assert_eq!(rig.presenter.try_vrr(true).unwrap(), VrrTry::Prepared);
    assert_eq!(rig.presenter.try_vrr(true).unwrap(), VrrTry::Prepared);
    assert!(matches!(rig.present(), Ok(PresentOutcome::Queued(..))));
    rig.flip();
    assert!(rig.chain().vrr_enabled());
    idle(&mut rig);
    assert_eq!(rig.presenter.try_vrr(true).unwrap(), VrrTry::Prepared);
    idle(&mut rig);
}

#[test]
fn a_vrr_change_tried_while_a_flip_is_pending_is_carried_after_it() {
    let mut rig = Rig::warm();
    rig.part.recolor();
    rig.present().expect("queued");
    rig.flip();
    let catch_up = rig.present().expect("the older buffer catches up");
    assert!(
        matches!(catch_up, PresentOutcome::Queued(..)),
        "{catch_up:?}"
    );

    assert_eq!(rig.presenter.try_vrr(true).unwrap(), VrrTry::Prepared);
    rig.flip();
    assert!(
        !rig.chain().vrr_enabled(),
        "the flip was queued before the try"
    );
    let outcome = rig.present().expect("the frame carrying the value");

    assert!(matches!(outcome, PresentOutcome::Queued(..)), "{outcome:?}");
    rig.flip();
    assert!(rig.chain().vrr_enabled());
    settle(&mut rig);
}

/// m5a-tables V-E5–V-E10: the value the next commit writes (`P`), the one the pending flip
/// carries (`Q`) and the one applied (`A`): `A` changes only with a flip, a refused queue
/// puts `P` back, and a flip given up leaves `A` for the next flip.
#[test]
fn the_presenter_follows_the_value_through_the_queue_and_the_flip() {
    let mut rig = Rig::warm();
    let state = |rig: &mut Rig| rig.presenter.vrr();
    assert_eq!(
        state(&mut rig),
        VrrState {
            prepared: false,
            queued: None,
            applied: Some(false)
        }
    );

    rig.presenter.try_vrr(true).unwrap();
    assert!(state(&mut rig).prepared);
    rig.chain().fail_next_queue(CommitFailure::Kms);
    assert!(rig.present().is_err(), "the queue is refused");
    assert!(!state(&mut rig).prepared, "V-E8: put back");
    assert_eq!(rig.presenter.vrr_carry_refusals(), 1);

    rig.presenter.try_vrr(true).unwrap();
    rig.present().expect("the frame carrying the value");
    let id = rig.presenter.last_queued().expect("queued").frame.id;
    assert_eq!(
        state(&mut rig),
        VrrState {
            prepared: true,
            queued: Some((true, id)),
            applied: Some(false)
        },
        "V-E7: not applied before the flip"
    );
    assert_eq!(rig.presenter.vrr_carry_refusals(), 0, "a carry succeeded");
    rig.presenter.abandon_flip().unwrap();
    assert_eq!(state(&mut rig).applied, Some(false), "V-E10: given up");
    rig.part.recolor();
    rig.present().expect("the next frame");
    rig.flip();

    assert_eq!(
        state(&mut rig),
        VrrState {
            prepared: true,
            queued: None,
            applied: Some(true)
        },
        "V-E9 and V-E10: the next flip applies it"
    );
}

/// m5a-tables V-E11 and V-E14: the value wanted rides on the modesets made anyway (the
/// first frame, the first after DPMS off), and never makes a modeset of its own: a page
/// flip leaves it to a try.
#[test]
fn the_vrr_wanted_rides_on_the_modesets_made_anyway() {
    let mut rig = Rig::new();
    rig.presenter.want_vrr(true);

    rig.present().expect("the first frame");
    let first = rig.flip();
    assert!(first.modeset && first.vrr);
    rig.presenter.want_vrr(false);
    rig.part.recolor();
    rig.present().expect("a page flip");
    let flipped = rig.flip();
    assert!(
        !flipped.modeset && flipped.vrr,
        "a page flip keeps the CRTC's"
    );
    rig.presenter.turn_off().expect("DPMS off");
    rig.presenter.resume().expect("powered on");
    rig.present().expect("the frame lighting it again");
    let lit = rig.flip();

    assert!(lit.modeset && !lit.vrr);
    assert_eq!(rig.presenter.vrr().applied, Some(false));
    let modesets: Vec<_> = rig
        .journal
        .take()
        .into_iter()
        .filter(|e| matches!(e, TtyEntry::ModesetVrr { .. } | TtyEntry::Queue { .. }))
        .collect();
    assert_eq!(
        modesets,
        [
            TtyEntry::ModesetVrr {
                on: true,
                outcome: Some(ModesetVrr::Set)
            },
            TtyEntry::Queue { modeset: true },
            TtyEntry::Queue { modeset: false },
            TtyEntry::ModesetVrr {
                on: false,
                outcome: Some(ModesetVrr::Set)
            },
            TtyEntry::Queue { modeset: true },
        ]
    );
}

#[test]
fn repeat_keeps_the_displayed_planes_and_does_not_draw_or_carry_vrr_changes() {
    let mut rig = Rig::warm();
    assert!(!rig.presenter.repeat_current().unwrap());
    rig.presenter.try_vrr(true).unwrap();
    rig.present().unwrap();
    assert!(!rig.presenter.repeat_current().unwrap());
    rig.flip();
    rig.journal.take();
    let last = rig.presenter.last_queued();
    assert!(rig.presenter.repeat_current().unwrap());
    assert_eq!(rig.presenter.shows_again(), Some(ShownAgain::Repeat));
    assert!(!rig.presenter.repeat_current().unwrap());
    assert!(rig.presenter.flip_pending());
    assert!(rig.present().is_err());
    let repeat = rig.presenter.flipped().unwrap().unwrap();
    assert_eq!(repeat.frame.gpu_work, None);
    assert!(!repeat.armed_async && !repeat.requested_async && !repeat.async_flip);
    assert_eq!(rig.presenter.last_queued(), last);
    assert!(!rig.presenter.flip_pending());
    assert_eq!(rig.presenter.shows_again(), None);
    assert_eq!(rig.journal.take(), [TtyEntry::Queue { modeset: false }]);
    idle(&mut rig);
    rig.presenter.try_vrr(false).unwrap();
    assert!(!rig.presenter.repeat_current().unwrap());
}

#[test]
fn vrr_repeat_refusal_and_abandon_leave_the_displayed_frame_in_place() {
    let mut rig = Rig::warm();
    rig.presenter.try_vrr(true).unwrap();
    rig.present().unwrap();
    rig.flip();
    let last = rig.presenter.last_queued();
    rig.chain().fail_next_queue(CommitFailure::Kms);
    assert!(rig.presenter.repeat_current().is_err());
    assert!(!rig.presenter.flip_pending());
    assert!(rig.presenter.repeat_current().unwrap());
    assert!(rig.presenter.abandon_flip().unwrap().is_some());
    assert_eq!(rig.presenter.shows_again(), None);
    assert_eq!(rig.presenter.flipped().unwrap(), None);
    assert_eq!(rig.presenter.last_queued(), last);
    idle(&mut rig);
}
