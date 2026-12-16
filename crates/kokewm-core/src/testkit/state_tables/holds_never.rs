// SPDX-License-Identifier: GPL-3.0-or-later
//! The cells of the holds' table (m5a-tables 3.2) that never happen (`—`), because the
//! presenter refuses what would make them: while a frame is queued its flip is awaited, and a
//! frame drawn is queued or dropped by the present that drew it.

use super::rig::{ALL_FLAGS, Rig};
use crate::output::PresentOutcome;
use crate::output::drm::{ScanoutDepth, ScanoutError};
use crate::testkit::fake_scanout::{CommitFailure, DrawFailure};
use crate::testkit::tty_journal::TtyEntry;

/// The `—` of the column `Queued(n)`: while a frame that scans a client buffer out is queued,
/// the presenter refuses, without touching the chain, the draw and queue of another frame
/// (H-E1, H-E2, H-E3), turning the CRTC off (H-E8, H-E9) and the color switch's commit and
/// the depth change (H-E14). After the flip each of them reaches the chain.
#[test]
fn while_a_flip_is_pending_no_hold_event_reaches_the_chain() {
    let mut rig = Rig::new();
    let scene = rig.scene.on_every_plane();
    rig.settle(&scene, ALL_FLAGS);
    let mut next = scene.clone();
    next[2].commit(rig.buffers.buffer());
    let (queued, _) = rig.queue(&next, ALL_FLAGS);
    let shown = rig.chain().on_screen_scanned_out();
    rig.calls();

    let present = rig.present(&next, ALL_FLAGS);
    let off = rig.presenter.turn_off();
    let depth = rig.presenter.set_format(ScanoutDepth::Bits10);
    let mut written = false;
    let color = rig.presenter.when_idle(|| written = true);

    assert!(present.is_err(), "{present:?}");
    assert!(matches!(off, Err(ScanoutError::FlipPending)), "{off:?}");
    assert!(matches!(depth, Err(ScanoutError::FlipPending)), "{depth:?}");
    assert!(matches!(color, Err(ScanoutError::FlipPending)), "{color:?}");
    assert!(!written, "the color commit waits for the flip");
    assert!(rig.calls().is_empty(), "the chain is not touched");
    assert_eq!(rig.chain().on_screen_scanned_out(), shown);

    assert_eq!(rig.flip().frame, queued);
    rig.presenter.when_idle(|| written = true).expect("idle");
    rig.presenter.turn_off().expect("turned off");
    assert!(written);
    assert_eq!(rig.calls(), [TtyEntry::Flip, TtyEntry::TurnOff]);
}

/// The `—` of the column `Prep`: a frame drawn lives only inside the present that drew it.
/// Whatever happens to a present (queued, nothing to queue, the draw or the queue failing),
/// its draw is followed by its own queue or by nothing, and the next call that reaches the
/// chain starts a new frame: no flip, abandon, turn-off, pause or resume (H-E4, H-E5, H-E7,
/// H-E11, H-E12, H-E13) ever meets a frame drawn and not queued.
#[test]
fn a_present_leaves_no_frame_drawn_and_unqueued() {
    let mut rig = Rig::new();
    let mut scene = rig.scene.on_every_plane();

    #[derive(Debug)]
    enum Step {
        Show,
        Unchanged,
        DrawFails(DrawFailure),
        QueueFails(CommitFailure),
    }
    let steps = [
        Step::Show,
        Step::Unchanged,
        Step::QueueFails(CommitFailure::NotMaster),
        Step::Show,
        Step::DrawFails(DrawFailure::Exhausted),
        Step::QueueFails(CommitFailure::Kms),
        Step::DrawFails(DrawFailure::Render),
        Step::Show,
        Step::QueueFails(CommitFailure::Inactive),
        Step::Show,
    ];
    for step in steps {
        if !matches!(step, Step::Unchanged) {
            scene[2].commit(rig.buffers.buffer());
        }
        match step {
            Step::DrawFails(failure) => rig.chain_mut().fail_next_draw(failure),
            Step::QueueFails(failure) => rig.chain_mut().fail_next_queue(failure),
            Step::Show | Step::Unchanged => {}
        }
        rig.calls();

        let outcome = rig.present(&scene, ALL_FLAGS);
        let calls = rig.calls();

        match (&step, &outcome) {
            (Step::Show, Ok(PresentOutcome::Queued(..))) | (Step::QueueFails(_), Err(_)) => {
                assert!(
                    matches!(calls[..], [TtyEntry::Draw { .. }, TtyEntry::Queue { .. }]),
                    "{step:?}: {calls:?}"
                )
            }
            (Step::Unchanged, Ok(PresentOutcome::Skipped)) | (Step::DrawFails(_), Err(_)) => {
                assert!(
                    matches!(calls[..], [TtyEntry::Draw { .. }]),
                    "{step:?}: {calls:?}"
                );
            }
            other => panic!("{other:?}"),
        }
        if rig.presenter.flip_pending() {
            rig.flip();
        }
        let abandoned = rig.presenter.abandon_flip().expect("no error");
        assert_eq!(abandoned, None, "{step:?}: nothing waits after a present");
    }
}
