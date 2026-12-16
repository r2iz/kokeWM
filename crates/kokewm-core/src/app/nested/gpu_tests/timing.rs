// SPDX-License-Identifier: GPL-3.0-or-later
//! M2 F2 and F3 in the nested loop: a client's presentation feedback is presented with what
//! the host tells of the commit that carried its frame, or at that commit's time when the
//! host does not tell; a commit waiting for a fifo barrier applies at the host's frame done
//! after the frame that latched the barrier's content.

use std::time::Duration;

use koke_gpu::testing::GpuSlot;
use koke_time::Clock;

use super::Session;
use crate::app::clock::MonotonicClock;
use crate::testkit::client::{
    ClientToplevel, FeedbackEvent, PresentedFeedback, ShmContents, TestClient,
};
use crate::testkit::fake_wl_host::{FakeHostConfig, HostScript};

impl Session {
    /// Maps a window once the host has configured the output; the host's frame callbacks
    /// are all done.
    fn map_a_window(&mut self) -> (TestClient, ClientToplevel) {
        self.host.script(HostScript::Enter(0));
        self.host.script(HostScript::Configure {
            width: 0,
            height: 0,
        });
        self.until_host("the first frame is submitted", |s| s.app.stop.frames() == 1);
        let mut client = self.connect();
        let toplevel = client.create_toplevel().expect("a toplevel");
        self.until(&mut client, "the toplevel is configured", |_, c| {
            c.is_configured(toplevel)
        });
        client
            .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
            .expect("the buffer commit");
        self.until(&mut client, "the window maps", |s, _| {
            s.app.runtime.state().windows().world().windows.len() == 1
        });
        self.host.script(HostScript::FrameDone);
        for _ in 0..5 {
            self.iterate(Some(&mut client));
        }
        (client, toplevel)
    }

    /// Commits a new buffer on `toplevel`, and draws it at the host's next frame done, once
    /// the host has read the frames submitted so far (it completes only the frame callbacks
    /// it has read).
    fn draw_a_commit(&mut self, client: &mut TestClient, toplevel: ClientToplevel) {
        self.until_the_host_reads_the_frames(client);
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a buffer commit");
        let frames = self.app.stop.frames();
        self.host.script(HostScript::FrameDone);
        self.until(client, "the frame is submitted", |s, _| {
            s.app.stop.frames() > frames
        });
    }

    /// Iterates until the host has read the buffer commit of every frame submitted.
    fn until_the_host_reads_the_frames(&mut self, client: &mut TestClient) {
        let frames = self.app.stop.frames();
        self.until(client, "the host reads the frames", |s, _| {
            u64::try_from(s.buffer_commits().len()).is_ok_and(|n| n >= frames)
        });
    }
}

/// With a host that tells when kokeWM's commits show, a client's feedback is presented with
/// the host's time, refresh, sequence and flags (but zero-copy: the client's buffer was
/// composited), the nested output synced.
#[test]
fn a_clients_feedback_is_presented_as_the_host_tells() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    let (mut client, toplevel) = s.map_a_window();
    let feedback = client
        .request_presentation_feedback(toplevel)
        .expect("a feedback");
    s.draw_a_commit(&mut client, toplevel);

    let time = MonotonicClock.now().since_origin();
    s.until(&mut client, "the feedback is told", |s, c| {
        // Each step tells the oldest commit's: the earlier frames' first.
        s.host.script(HostScript::PresentFeedback {
            time,
            refresh_ns: 6_944_444,
            seq: 77,
            flags: 0b1111,
        });
        c.feedback_event(feedback).is_some()
    });
    assert_eq!(
        client.feedback_event(feedback),
        Some(&FeedbackEvent::Presented(PresentedFeedback {
            time,
            refresh: Duration::from_nanos(6_944_444),
            seq: 77,
            flags: 0b111,
            outputs: vec!["nested-1".into()],
        }))
    );
    s.end();
}

/// The host discarding the commit that carried a client's frame discards its feedback.
#[test]
fn a_clients_feedback_is_discarded_when_the_host_discards_its_frame() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    let (mut client, toplevel) = s.map_a_window();
    let feedback = client
        .request_presentation_feedback(toplevel)
        .expect("a feedback");
    s.draw_a_commit(&mut client, toplevel);

    s.until(&mut client, "the feedback is told", |s, c| {
        s.host.script(HostScript::DiscardFeedback);
        c.feedback_event(feedback).is_some()
    });
    assert_eq!(
        client.feedback_event(feedback),
        Some(&FeedbackEvent::Discarded)
    );
    s.end();
}

/// The host discarding a newer commit before it presents an older one (the newer one was
/// superseded before the host sampled it, m5a CP-M5a-P P2-1) discards only the newer
/// frame's feedback: the older frame's is presented when the host tells of its commit.
#[test]
fn a_newer_commit_discarded_first_leaves_the_older_frames_feedback() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    let (mut client, toplevel) = s.map_a_window();
    let older = client
        .request_presentation_feedback(toplevel)
        .expect("a feedback");
    s.draw_a_commit(&mut client, toplevel);
    let newer = client
        .request_presentation_feedback(toplevel)
        .expect("a feedback");
    s.draw_a_commit(&mut client, toplevel);
    s.until_the_host_reads_the_frames(&mut client);

    s.host.script(HostScript::DiscardNewestFeedback);
    s.until(&mut client, "the newer feedback is told", |_, c| {
        c.feedback_event(newer).is_some()
    });
    assert_eq!(
        client.feedback_event(newer),
        Some(&FeedbackEvent::Discarded)
    );
    assert_eq!(
        client.feedback_event(older),
        None,
        "the older frame still waits"
    );

    let time = MonotonicClock.now().since_origin();
    s.until(&mut client, "the older feedback is told", |s, c| {
        // Each step tells the oldest commit's: the earlier frames' first.
        s.host.script(HostScript::PresentFeedback {
            time,
            refresh_ns: 6_944_444,
            seq: 78,
            flags: 0b0111,
        });
        c.feedback_event(older).is_some()
    });
    assert_eq!(
        client.feedback_event(older),
        Some(&FeedbackEvent::Presented(PresentedFeedback {
            time,
            refresh: Duration::from_nanos(6_944_444),
            seq: 78,
            flags: 0b111,
            outputs: vec!["nested-1".into()],
        }))
    );
    s.end();
}

/// CP-M5a-1 C1-2 (P2-2): a host that stops telling of its commits leaves at most
/// `HostCommitFrames::CAP` (64) frames waiting; the 65th forgets the oldest, whose client's
/// feedback is discarded then, once. The host telling of that commit late changes nothing,
/// and the newest frame is presented as the host tells; the frames between are not told.
#[test]
fn a_frame_pushed_out_by_the_cap_is_discarded_once_and_the_newest_presented() {
    use crate::app::nested::host_commits::HostCommitFrames;
    use crate::testkit::client::ClientFeedback;

    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    let (mut client, toplevel) = s.map_a_window();
    // The host tells of the commits so far, so that the frames waiting are the test's only.
    s.until_the_host_reads_the_frames(&mut client);
    let time = MonotonicClock.now().since_origin();
    let tell = |seq| HostScript::PresentFeedback {
        time,
        refresh_ns: 6_944_444,
        seq,
        flags: 0b0111,
    };
    for _ in 0..s.host.commits().len() {
        s.host.script(tell(1));
    }
    for _ in 0..5 {
        s.iterate(Some(&mut client));
    }
    let told_before = client.feedback_order().len();
    // Like a real host, release the buffer the latest frame replaced, so that the frames do
    // not run out of host buffers.
    let mut shown = None;
    let mut draw = |s: &mut Session, client: &mut TestClient| {
        s.until_the_host_reads_the_frames(client);
        let latest = s.host.commits().iter().rposition(|c| c.buffer.is_some());
        if let Some(replaced) = std::mem::replace(&mut shown, latest) {
            s.host.script(HostScript::ReleaseCommitted(replaced));
        }
        s.draw_a_commit(client, toplevel);
    };

    let mut feedbacks: Vec<ClientFeedback> = Vec::new();
    for _ in 0..HostCommitFrames::CAP {
        feedbacks.push(
            client
                .request_presentation_feedback(toplevel)
                .expect("a feedback"),
        );
        draw(&mut s, &mut client);
    }
    s.until_the_host_reads_the_frames(&mut client);
    for _ in 0..5 {
        s.iterate(Some(&mut client));
    }
    assert_eq!(
        client.feedback_event(feedbacks[0]),
        None,
        "{} frames wait",
        HostCommitFrames::CAP
    );
    let newest = client
        .request_presentation_feedback(toplevel)
        .expect("a feedback");
    draw(&mut s, &mut client);
    s.until(&mut client, "the oldest feedback is told", |_, c| {
        c.feedback_event(feedbacks[0]).is_some()
    });
    assert_eq!(
        client.feedback_event(feedbacks[0]),
        Some(&FeedbackEvent::Discarded)
    );

    s.until_the_host_reads_the_frames(&mut client);
    // Late: the oldest commit's, then the newest's.
    s.host.script(tell(2));
    s.host.script(HostScript::PresentNewestFeedback {
        time,
        refresh_ns: 6_944_444,
        seq: 79,
        flags: 0b0111,
    });
    s.until(&mut client, "the newest feedback is told", |_, c| {
        c.feedback_event(newest).is_some()
    });
    assert_eq!(
        client.feedback_event(newest),
        Some(&FeedbackEvent::Presented(PresentedFeedback {
            time,
            refresh: Duration::from_nanos(6_944_444),
            seq: 79,
            flags: 0b111,
            outputs: vec!["nested-1".into()],
        }))
    );
    assert_eq!(
        client.feedback_order()[told_before..],
        [feedbacks[0], newest],
        "the oldest told once, the frames between not"
    );
    s.end();
}

/// With a host that does not tell (no wp_presentation), a client's feedback is presented
/// once its frame is committed to the host, at that time, without flags.
#[test]
fn a_clients_feedback_is_presented_at_the_commit_when_the_host_does_not_tell() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_on(
        FakeHostConfig {
            presentation_clock: None,
            ..FakeHostConfig::default()
        },
        &["--nested-size", "320x200"],
    );
    let (mut client, toplevel) = s.map_a_window();
    let feedback = client
        .request_presentation_feedback(toplevel)
        .expect("a feedback");
    let before = MonotonicClock.now().since_origin();
    s.draw_a_commit(&mut client, toplevel);
    let after = MonotonicClock.now().since_origin();

    s.until(&mut client, "the feedback is told", |_, c| {
        c.feedback_event(feedback).is_some()
    });
    let Some(FeedbackEvent::Presented(presented)) = client.feedback_event(feedback) else {
        panic!("presented: {:?}", client.feedback_event(feedback));
    };
    assert!(
        (before..=after).contains(&presented.time),
        "the commit's time"
    );
    assert_eq!(
        (presented.refresh, presented.seq, presented.flags),
        (Duration::ZERO, 0, 0)
    );
    s.end();
}

/// A commit that waits for the fifo barrier of the commit before applies at the host's frame
/// done after the frame that drew the commit before.
#[test]
fn a_fifo_commit_applies_after_the_redraw_of_the_one_before() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    let (mut client, toplevel) = s.map_a_window();
    client.create_fifo(toplevel).expect("a fifo");

    client.fifo(toplevel, true, false).expect("set a barrier");
    s.draw_a_commit(&mut client, toplevel);
    client.fifo(toplevel, true, true).expect("wait for it");
    client.request_frame(toplevel).expect("a frame request");
    s.until(&mut client, "the waiting commit applies", |s, c| {
        s.host.script(HostScript::FrameDone);
        c.frames_done(toplevel) == 1
    });
    s.end();
}
