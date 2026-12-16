// SPDX-License-Identifier: GPL-3.0-or-later
//! The outputs' counts of what the loop asked them and what their attempts ended in
//! (judgment-log 146.3) on the headless mode's two outputs: every iteration counts once on
//! each (146.4), and a commit of a window on the first asks and attempts the first alone,
//! one across both asks and attempts both (146.5); a capture of an output that shows
//! nothing new is one captured attempt; the counts reach `debug frames`.

use koke_gpu::testing::GpuTestEnv;
use koke_ipc::{Request, Response, reply};

use super::{MAX_ITERATIONS, Session, WINDOW, finish_capture};
use koke_geom::{Point, Rect};

use crate::app::frame_counts::{Attempt, FrameCounts};
use crate::app::ipc::IpcTarget as _;
use crate::app::policy::bridge::Effect;
use crate::app::redraw::DamageCause;
use crate::testkit::client::{CaptureFrameState, ShmContents};
use crate::wm::ops::WmOp;

/// The iterations with nothing to do that `each_iteration_counts_once_on_every_output`
/// makes before the commit.
const IDLE_ITERATIONS: u64 = 3;
/// The commits `a_commit_on_one_output_asks_and_attempts_that_output_alone` measures.
const COMMITS: u64 = 3;

/// Each output's counts now, in the order of `--outputs`.
fn counts(s: &Session) -> Vec<FrameCounts> {
    s.app.frame_counts().into_iter().map(|(_, c)| c).collect()
}

/// What `attempt` rose by from `before` to `after`.
fn rose(before: &FrameCounts, after: &FrameCounts, attempt: Attempt) -> u64 {
    after.attempts(attempt) - before.attempts(attempt)
}

/// The commits of the window that damage counts.
fn commits(c: &FrameCounts) -> u64 {
    c.damaged_by(DamageCause::Commit)
}

/// What every cause but a commit rose by from `before` to `after`, summed.
fn other_causes(before: &FrameCounts, after: &FrameCounts) -> u64 {
    DamageCause::ALL
        .into_iter()
        .filter(|&cause| cause != DamageCause::Commit)
        .map(|cause| after.damaged_by(cause) - before.damaged_by(cause))
        .sum()
}

/// Iterates until each output has shown a frame of its own (so that what its screen shows is
/// known: judgment-log 146.5) and the outputs settle.
pub(super) fn each_output_showed(s: &mut Session, client: &mut crate::testkit::client::TestClient) {
    s.until(client, "each output showed a frame of its own", |s, _| {
        s.settled()
            && counts(s)
                .iter()
                .all(|c| c.attempts(Attempt::Submitted) >= 1)
    });
}

/// Judgment-log 146.4 (CC-05a): every iteration counts once on each output (an iteration with
/// nothing to do too); the window's one commit counts once on HEADLESS-1, its output, as an
/// iteration with damage by a commit, and not on HEADLESS-2 (146.5): from the outputs at
/// rest, a few iterations with nothing to do, then the commit, iterated until HEADLESS-1
/// counts it.
#[test]
fn each_iteration_counts_once_on_every_output() {
    let env = GpuTestEnv::new("each_iteration_counts_once_on_every_output");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);
    each_output_showed(&mut s, &mut client);
    s.until(&mut client, "nothing is left to draw", |s, _| {
        s.settled() && !s.app.runtime.state().redraw_pending()
    });
    let before = counts(&s);

    for _ in 0..IDLE_ITERATIONS {
        s.iterate(Some(&mut client));
    }
    let (width, height) = WINDOW;
    client
        .attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the buffer commit");
    let mut iterations = IDLE_ITERATIONS;
    while commits(&counts(&s)[0]) == commits(&before[0]) {
        assert!(
            iterations < IDLE_ITERATIONS + MAX_ITERATIONS as u64,
            "the commit is handed out"
        );
        s.iterate(Some(&mut client));
        iterations += 1;
    }

    let after = counts(&s);
    let (b, a) = (&before[0], &after[0]);
    assert_eq!(
        (
            a.iterations() - b.iterations(),
            a.damaged() - b.damaged(),
            commits(a) - commits(b)
        ),
        (iterations, 1, 1),
        "HEADLESS-1 (iterations, damaged, by a commit): {b:?} {a:?}"
    );
    let (b, a) = (&before[1], &after[1]);
    assert_eq!(
        (a.iterations() - b.iterations(), commits(a) - commits(b)),
        (iterations, 0),
        "HEADLESS-2 (iterations, by a commit): {b:?} {a:?}"
    );
    assert!(
        a.damaged() - b.damaged() <= other_causes(b, a),
        "HEADLESS-2 is damaged by other causes alone: {b:?} {a:?}"
    );
    drop(client);
    s.end();
    env.finish();
}

/// Judgment-log 146.5 (P4's red, as P3 foresaw): the window's commits on HEADLESS-1 ask and
/// attempt HEADLESS-1 alone: three commits, each handed out and settled, raise HEADLESS-1's
/// commits by three and submit; HEADLESS-2's commits and every outcome of its attempts stay,
/// while its iterations go on.
#[test]
fn a_commit_on_one_output_asks_and_attempts_that_output_alone() {
    let env = GpuTestEnv::new("a_commit_on_one_output_asks_and_attempts_that_output_alone");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);
    assert_eq!(client.entered_output_names(toplevel), ["HEADLESS-1"]);
    each_output_showed(&mut s, &mut client);
    let (width, height) = WINDOW;
    let before = counts(&s);

    for n in 1..=COMMITS {
        client
            .attach_shm(toplevel, ShmContents::White { width, height })
            .expect("the buffer commit");
        s.until(&mut client, "the commit is handed out", |s, _| {
            commits(&counts(s)[0]) >= commits(&before[0]) + n
        });
        s.until(&mut client, "the outputs settle", |s, _| s.settled());
    }

    let after = counts(&s);
    assert_eq!(commits(&after[0]) - commits(&before[0]), COMMITS);
    assert!(rose(&before[0], &after[0], Attempt::Submitted) >= 1);
    assert_eq!(commits(&after[1]) - commits(&before[1]), 0, "HEADLESS-2");
    assert_eq!(
        Attempt::ALL.map(|attempt| rose(&before[1], &after[1], attempt)),
        [0; 4],
        "HEADLESS-2 attempts nothing"
    );
    assert!(after[1].iterations() > before[1].iterations());
    drop(client);
    s.end();
    env.finish();
}

/// Judgment-log 146.5: a window across the seam (HEADLESS-1 ends at x = 320) is drawn on
/// both: its commit asks and attempts both.
#[test]
fn a_window_across_both_outputs_asks_and_attempts_both() {
    let env = GpuTestEnv::new("a_window_across_both_outputs_asks_and_attempts_both");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);
    let state = s.app.runtime.state_mut();
    let id = state
        .windows()
        .iter()
        .map(|(id, _)| id)
        .next()
        .expect("the window");
    let size = state.windows().rect(id).expect("placed").size();
    let across = Rect::new(Point::new(290.0, 10.0), size).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(id, across)));
    s.until(&mut client, "the window enters HEADLESS-2", |_, c| {
        c.entered_output_names(toplevel).len() == 2
    });
    each_output_showed(&mut s, &mut client);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let before = counts(&s);

    let (width, height) = WINDOW;
    client
        .attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the buffer commit");
    s.until(&mut client, "the commit is handed out", |s, _| {
        commits(&counts(s)[1]) > commits(&before[1])
    });
    s.until(&mut client, "the outputs settle", |s, _| s.settled());

    let after = counts(&s);
    for (b, a) in before.iter().zip(&after) {
        assert_eq!(commits(a) - commits(b), 1, "{b:?} {a:?}");
        assert!(rose(b, a, Attempt::Submitted) >= 1, "{b:?} {a:?}");
    }
    drop(client);
    s.end();
    env.finish();
}

/// A capture of an output that shows nothing new is drawn without a frame (as
/// `a_capture_without_a_frame_shows_its_gpu_time_in_debug_frames` sets it up): the output's
/// attempts rise by one captured attempt alone.
#[test]
fn a_capture_alone_counts_as_captured() {
    let env = GpuTestEnv::new("a_capture_alone_counts_as_captured");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let capture = client
        .capture_output("HEADLESS-1", false)
        .expect("a capture session");
    s.until(&mut client, "the session is told its buffers", |_, c| {
        c.capture_constraints(capture).is_some_and(|k| k.dones > 0)
    });
    let warm_up = client.capture_frame(capture, 320, 240).expect("a frame");
    assert_eq!(
        finish_capture(&mut s, &mut client, warm_up),
        CaptureFrameState::Ready
    );
    let second = client
        .capture_output("HEADLESS-1", false)
        .expect("a capture session");
    s.until(&mut client, "the session is told its buffers", |_, c| {
        c.capture_constraints(second).is_some_and(|k| k.dones > 0)
    });
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let before = counts(&s);

    let frame = client.capture_frame(second, 320, 240).expect("a frame");
    assert_eq!(
        finish_capture(&mut s, &mut client, frame),
        CaptureFrameState::Ready
    );

    let after = counts(&s);
    assert_eq!(
        Attempt::ALL.map(|attempt| rose(&before[0], &after[0], attempt)),
        [0, 0, 1, 0],
        "(submitted, skipped, captured, failed)"
    );
    drop(client);
    s.end();
    env.finish();
}

/// `debug frames` tells each output's counts as its head keeps them, by its connector name
/// with its number in the run, and the `wl_output`s its one client holds (one each).
#[test]
fn the_counts_reach_debug_frames() {
    let env = GpuTestEnv::new("the_counts_reach_debug_frames");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);

    let Response::Ok(payload) = crate::app::ipc::answer(&mut s.app, Request::DebugFrames) else {
        panic!("debug frames answers");
    };
    let frames: reply::Frames = reply::decode(payload).expect("the documented reply");
    let kept = s.app.frame_counts();
    let told: Vec<(&str, reply::OutputCounts)> = frames
        .outputs
        .iter()
        .map(|o| (o.name.as_str(), o.counts.expect("the output's counts")))
        .collect();
    let names: Vec<&str> = told.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["HEADLESS-1", "HEADLESS-2"]);
    for ((_, told), (id, c)) in told.iter().zip(&kept) {
        assert_eq!(told.output_id, id.0);
        assert_eq!(told.iterations, c.iterations());
        assert_eq!(told.asks.damaged, c.damaged());
        assert_eq!(told.asks.commit, c.damaged_by(DamageCause::Commit));
        assert_eq!(
            [
                told.attempts.submitted,
                told.attempts.skipped,
                told.attempts.captured,
                told.attempts.failed
            ],
            Attempt::ALL.map(|attempt| c.attempts(attempt))
        );
        assert!(told.attempts.submitted >= 1, "the first frame: {told:?}");
        assert_eq!(told.wl_outputs, 1, "the one client's");
    }
    drop(client);
    s.end();
    env.finish();
}
