// SPDX-License-Identifier: GPL-3.0-or-later
//! M2 F2 and F3 in the TTY loop: a client's presentation feedback is presented with the
//! flip's vblank time and sequence, and a commit waiting for a fifo barrier applies at the
//! flip of the frame that latched the barrier's content.

use std::time::Duration;

use koke_gpu::testing::GpuSlot;
use koke_time::Clock;
use smithay::backend::drm::DrmEventTime;

use super::Session;
use crate::app::clock::MonotonicClock;
use crate::testkit::client::{FeedbackEvent, PresentedFeedback, ShmContents};

/// The output's refresh at 60 Hz, as the TTY mode computes it from the mode's millihertz.
const REFRESH_60: Duration = Duration::from_nanos(16_666_666);

/// The feedback of a commit is presented by the vblank of the flip that shows it, not
/// before: with the vblank's time and sequence, the output's refresh, the vsync, hardware
/// clock and hardware completion flags, and the output synced.
#[test]
fn a_clients_presentation_feedback_is_presented_at_its_flip() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.auto_flip = false;

    let queued = s.queued();
    let feedback = client
        .request_presentation_feedback(toplevel)
        .expect("a feedback");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    s.until(&mut client, "the frame is queued", |s, _| {
        s.queued() > queued
    });
    for _ in 0..5 {
        s.iterate(Some(&mut client));
    }
    assert_eq!(client.feedback_event(feedback), None, "the flip is pending");

    s.wait_for_the_gpu();
    let seq = s.vblank_seq;
    let time = MonotonicClock.now().since_origin();
    s.deliver_vblank(DrmEventTime::Monotonic(time));
    s.until(&mut client, "the feedback is told", |_, c| {
        c.feedback_event(feedback).is_some()
    });
    assert_eq!(
        client.feedback_event(feedback),
        Some(&FeedbackEvent::Presented(PresentedFeedback {
            time,
            refresh: REFRESH_60,
            seq: seq.into(),
            flags: 0b111,
            outputs: vec!["DP-2".into()],
        }))
    );
    s.end();
}

/// A commit that waits for the fifo barrier of the commit before applies at the flip of the
/// frame that drew the commit before: the frame callback it carries is answered.
#[test]
fn a_fifo_commit_applies_after_the_redraw_of_the_one_before() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    client.create_fifo(toplevel).expect("a fifo");

    client.fifo(toplevel, true, false).expect("set a barrier");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    client.fifo(toplevel, true, true).expect("wait for it");
    client.request_frame(toplevel).expect("a frame request");
    s.until(&mut client, "the waiting commit applies", |_, c| {
        c.frames_done(toplevel) == 1
    });
    s.end();
}
