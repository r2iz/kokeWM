// SPDX-License-Identifier: GPL-3.0-or-later
//! The start of the renders in the TTY loop (m5a-plan T2; ADR-006 decision 9 and its M5a
//! addenda): once a head's estimate is warm, the frame a client's commit asks for waits for
//! its planned start (the start timer) and is drawn for the clock's target; its stats line
//! tells the plan, the client commit and the input it shows first, and its planes; `debug
//! frames` tells each frame's start; with the prediction off (`kokectl debug scheduler
//! predictive off`) each frame starts at once (`disabled`).

use std::time::Duration;

use koke_gpu::testing::GpuSlot;
use koke_ipc::{Request, Response, reply};
use koke_time::{Clock as _, MonoTime};
use koke_timing::{ClockEvent, CostClass, ESTIMATE_WINDOW, FrameClock as _};

use super::heads::small;
use super::{LIMITS, MODE, Session, stats_lines, test_head};
use crate::app::clock::MonotonicClock;
use crate::app::ipc::{IpcTarget as _, answer};
use crate::app::tty::outputs::HeadFacts;
use crate::output::configure::HeadId;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
use crate::testkit::fake_tty::dp4_connector;

/// What making each scene costs in the tests of cp-m5a-4-review G1: more than a frame's own
/// work here, and than a refresh's wait.
const SCENE_COST: Duration = Duration::from_millis(25);
/// What a head's first frames may cost on a cold GPU (its pipelines made): more than a
/// refresh.
const SLOW_FIRST_FRAME: Duration = Duration::from_millis(20);

/// Commits a new buffer of `toplevel` and iterates until its frame is flipped and the head
/// is idle.
fn commit_and_flip(s: &mut Session, client: &mut TestClient, toplevel: ClientToplevel) {
    let queued = s.queued();
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    s.until(client, "the commit's frame is queued", |s, _| {
        s.queued() > queued
    });
    s.settle(client);
}

/// m5a-plan T2: the frames a client's commits ask for start as planned once the head's
/// estimate is warm, and their stats lines tell it with the client's commit and the planes.
#[test]
fn a_warm_head_starts_its_frames_as_planned_and_its_stats_tell_it() {
    check_warm_head(60_000);
}

/// Exercise the compositor's scheduler with real GPU work and simulated KMS
/// events at the two high refresh modes of the HDMI test output.
#[test]
fn high_refresh_heads_plan_composited_frames() {
    for refresh in [119_998, 143_969] {
        check_warm_head(refresh);
    }
}

fn check_warm_head(refresh: u32) {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let stats = dir.path().join("stats.log");
    let stats_arg = stats.to_str().expect("a UTF-8 path").to_owned();
    let mut s = Session::start_heads(
        &["--stats", &stats_arg],
        LIMITS,
        vec![super::test_head_at(MODE, refresh)],
    );
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    // More frames than the estimate's window (`ESTIMATE_WINDOW`): a frame's cost counts from
    // its start, its scene's making with it (cp-m5a-4-review G1-2), and the window opening's
    // frames, whose scenes draw its crossfade's layers, are left out of it.
    for _ in 0..ESTIMATE_WINDOW + 15 {
        commit_and_flip(&mut s, &mut client, toplevel);
    }
    assert!(
        s.app.runtime.state().predictive(),
        "the prediction is on by default"
    );

    let frames: reply::Frames = match answer(&mut s.app, Request::DebugFrames) {
        Response::Ok(payload) => reply::decode(payload).expect("frames"),
        other => panic!("{other:?}"),
    };
    let starts: Vec<&reply::FrameStart> = frames.outputs[0]
        .frames
        .iter()
        .filter_map(|f| f.start.as_ref())
        .collect();
    assert!(
        starts.iter().any(|start| start.reason == "planned"),
        "a frame started as planned: {starts:?}"
    );

    assert_eq!(
        answer(&mut s.app, Request::DebugSchedulerPredictive { on: false }),
        Response::ok(&reply::Scheduler { predictive: false })
    );
    for _ in 0..3 {
        commit_and_flip(&mut s, &mut client, toplevel);
    }
    s.end();

    let lines = stats_lines(&stats);
    let planned: Vec<_> = lines
        .iter()
        .filter(|l| l.get("start_reason").map(String::as_str) == Some("planned"))
        .collect();
    assert!(!planned.is_empty(), "{lines:#?}");
    for line in &planned {
        let t_render: u64 = line["t_render"].parse().expect("a time");
        let t_client_commit: u64 = line["t_client_commit"].parse().expect("a time");
        assert!(t_client_commit <= t_render, "{line:?}");
        assert!(line.contains_key("start_offset"), "{line:?}");
        assert_eq!(line.get("primary").map(String::as_str), Some("composited"));
        assert!(line.contains_key("overlays") && line.contains_key("cursor"));
    }
    let last: Vec<_> = lines
        .iter()
        .rev()
        .filter(|l| l.contains_key("start_reason"))
        .take(2)
        .collect();
    assert!(
        last.iter()
            .all(|l| l.get("start_reason").map(String::as_str) == Some("disabled")),
        "off: each frame starts at once: {last:?}"
    );
}

/// CP-M5b-1 H1-1: a flip tells the completion the loop saw of its frame's GPU work (J-2201:
/// the GPU's time from the commit, its wait in the queue included) to the estimate's sample
/// and to the stats line. Each submitted frame the GPU had completed at its flip
/// (`gpu_done=1`) tells `t_gpu_done`, no earlier than its commit, and its flip told the head's
/// starts the same time with the same commit.
#[test]
fn a_flip_tells_the_completion_seen_to_the_estimate_and_the_stats_line() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let stats = dir.path().join("stats.log");
    let stats_arg = stats.to_str().expect("a UTF-8 path").to_owned();
    let mut s = Session::start(&["--stats", &stats_arg]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    for _ in 0..5 {
        commit_and_flip(&mut s, &mut client, toplevel);
    }
    let told = s.head().starts.completions_told().to_vec();
    drop(client);
    s.end();

    let nanos = |t: MonoTime| t.since_origin().as_nanos();
    let lines = stats_lines(&stats);
    let done: Vec<_> = lines
        .iter()
        .filter(|l| {
            l.get("outcome").map(String::as_str) == Some("submitted")
                && l.get("gpu_done").map(String::as_str) == Some("1")
        })
        .collect();
    assert!(done.len() >= 5, "{lines:#?}");
    for line in done {
        let t_commit: u128 = line["t_commit"].parse().expect("a time");
        let t_gpu_done: u128 = line
            .get("t_gpu_done")
            .unwrap_or_else(|| panic!("the line tells the completion seen: {line:?}"))
            .parse()
            .expect("a time");
        assert!(t_commit <= t_gpu_done, "{line:?}");
        let flip = told
            .iter()
            .find(|told| nanos(told.committed) == t_commit)
            .unwrap_or_else(|| panic!("the frame's flip told its starts: {line:?}, {told:?}"));
        assert_eq!(flip.seen_done.map(nanos), Some(t_gpu_done), "{line:?}");
    }
}

/// Whether every driven head showed a frame and has nothing pending, to draw or to flip.
fn heads_idle(s: &mut Session) -> bool {
    s.app.heads.ids().into_iter().all(|head| {
        let Some(h) = s.app.heads.get_mut(head) else {
            return true;
        };
        let presenter = h.output.presenter_mut();
        presenter.last_queued().is_some()
            && !presenter.flip_pending()
            && h.render_target.is_none()
            && !h.clock.has_work()
    })
}

/// Damage on `head`: its clock asks for a render, which its starts plan.
fn damage(s: &mut Session, head: HeadId) {
    let now = s.app.runtime.now();
    let h = s.app.heads.get_mut(head).expect("the head");
    let decision = h.clock.handle(ClockEvent::Damage, now);
    s.app.apply(head, decision);
}

/// Fills `head`'s estimate's window with frames of 1 ms after one as slow as a cold GPU's
/// first ones, so that neither it nor the session's first frames are left in it (T3-9), their
/// times read from the session's clock; returns when the last of them started.
fn warm_estimate(s: &mut Session, head: HeadId) -> MonoTime {
    let now = s.app.runtime.now();
    let h = s.app.heads.get_mut(head).expect("the head");
    let ready = now.checked_add(SLOW_FIRST_FRAME).expect("a time");
    h.starts.queued(CostClass::Composite, now, ready, false);
    h.starts.flipped(ready, None, None);
    let mut last = now;
    for _ in 0..ESTIMATE_WINDOW {
        let now = s.app.runtime.now();
        let ready = now.checked_add(Duration::from_millis(1)).expect("a time");
        let h = s.app.heads.get_mut(head).expect("the head");
        h.starts.queued(CostClass::Composite, now, ready, false);
        h.starts.flipped(ready, None, None);
        last = now;
    }
    last
}

/// cp-m5a-4-review G1-1: the first head waits for its planned start; the second draws at
/// once (cold), and its scene takes longer than the first's wait. The first's start passed
/// while the second drew: the start timer is armed for it (at a time passed, so that the
/// next dispatch draws it), not disarmed.
#[test]
fn a_start_that_passes_while_another_head_draws_arms_the_start_timer() {
    let _slot = GpuSlot::acquire();
    let second = HeadFacts::read(small(dp4_connector(), 320, 240), None);
    let mut s = Session::start_heads(&[], LIMITS, vec![test_head(MODE), second]);
    s.until_app("both heads show a frame", |s| {
        s.app.heads.ids().len() == 2 && heads_idle(s)
    });
    let ids = s.app.heads.ids();
    let [waiting, drawing] = ids[..] else {
        panic!("two heads: {ids:?}");
    };

    let mut waits = None;
    let mut at_once = Vec::new();
    for _ in 0..20 {
        // Warmed again before each try, on the session's own clock: a try that a loaded
        // machine held up past the estimate's idle cut (250 ms) would else find it cold for
        // every later try (J-5144).
        let warmed = warm_estimate(&mut s, waiting);
        damage(&mut s, waiting);
        let now = s.app.runtime.now();
        let h = s.app.heads.get_mut(waiting).expect("the head");
        waits = h.starts.waits_until(now);
        if waits.is_some() {
            break;
        }
        // What the plan was, how far its target was, and how long the try took from its
        // warm-up (J-6076's look at a try that did not wait).
        at_once.push(h.starts.due(now).map(|planned| {
            (
                planned.start,
                planned.target.saturating_duration_since(now),
                now.saturating_duration_since(warmed),
            )
        }));
        // Its target was too close for a later start: the next one.
        h.starts.withdrawn();
        std::thread::sleep(Duration::from_millis(3));
    }
    let start = waits.unwrap_or_else(|| {
        panic!("the first head waits for its start: (start, to the target, from the warm-up) {at_once:?}")
    });
    damage(&mut s, drawing);
    let now = s.app.runtime.now();
    let h = s.app.heads.get_mut(drawing).expect("the head");
    assert!(
        h.starts.due(now).is_some(),
        "the second head starts at once"
    );
    assert!(start.saturating_duration_since(now) < SCENE_COST);

    s.app.runtime.set_scene_cost(SCENE_COST);
    s.app.render_due();
    s.app.runtime.set_scene_cost(Duration::ZERO);
    assert!(
        s.app.runtime.now() > start,
        "the start passed while the second drew"
    );
    let h = s.app.heads.get_mut(waiting).expect("the head");
    assert!(
        h.render_target.is_some(),
        "the first head was not drawn yet"
    );
    assert!(
        s.app.start_timer.is_armed(),
        "the start timer wakes the loop for the first head"
    );

    s.until_app("the heads settle", heads_idle);
    s.end();
}

/// cp-m5a-4-review G1-2: a frame's cost counts from its start, its scene's making with it
/// (the estimate's definition): with scenes that take [`SCENE_COST`] to make, the estimate
/// is at least that.
#[test]
fn the_estimate_counts_the_making_of_the_scene() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);

    s.app.runtime.set_scene_cost(SCENE_COST);
    for _ in 0..70 {
        commit_and_flip(&mut s, &mut client, toplevel);
    }
    s.app.runtime.set_scene_cost(Duration::ZERO);

    let recent = s.app.recent_frames();
    let estimates: Vec<Duration> = recent[0]
        .1
        .iter()
        .filter_map(|f| f.start.and_then(|start| start.record.estimate))
        .collect();
    let last = *estimates.last().expect("a warm estimate");
    assert!(last >= SCENE_COST, "{estimates:?}");
    s.end();
}

/// cp-m5a-4-review G1-4: a commit held for its time is let go by the answer of the frame
/// callbacks that the iteration's damage gives (its callbacks were due), after the iteration
/// took its redraw requests, and the frame the iteration draws shows it: that frame's stats
/// line tells it as the commit it shows first (`t_client_commit=`), and no other does.
#[test]
fn a_commit_let_go_during_the_iteration_is_told_by_the_frame_that_shows_it() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let stats = dir.path().join("stats.log");
    let stats_arg = stats.to_str().expect("a UTF-8 path").to_owned();
    let mut s = Session::start(&["--stats", &stats_arg]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    client
        .create_commit_timer(toplevel)
        .expect("a commit timer");
    s.settle(&mut client);
    // Each frame starts at once: the iteration below draws.
    s.app.runtime.state_mut().set_predictive(false);
    assert_eq!(s.head().timer, None);

    let at = MonotonicClock.now().since_origin();
    client
        .set_commit_timestamp(toplevel, at)
        .expect("a timestamp");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    s.until(
        &mut client,
        "the clock waits to answer the commit",
        |s, _| s.head().timer.is_some(),
    );
    let due = s.head().timer.expect("the callbacks' time");
    // Damage before the callbacks' time, whose iteration comes after it: the damage's
    // pacing answers them and lets the commit go.
    s.app.runtime.state_mut().redraw_moved();
    while MonotonicClock.now() <= due {
        std::thread::sleep(Duration::from_millis(1));
    }
    let before = s.app.recent_frames()[0].1.len();
    s.app.after_iteration();
    let recent = s.app.recent_frames();
    let drawn = recent[0].1.get(before..).unwrap_or_default();
    let [frame] = drawn else {
        panic!("one frame drawn: {drawn:?}");
    };
    let frame = frame.frame.expect("a frame").0.to_string();

    s.settle(&mut client);
    drop(client);
    s.end();

    let lines = stats_lines(&stats);
    let shown = lines
        .iter()
        .find(|l| l.get("frame") == Some(&frame))
        .expect("the frame's line");
    let commit = shown
        .get("t_client_commit")
        .unwrap_or_else(|| panic!("the frame tells the commit: {lines:#?}"));
    let t_render: u64 = shown["t_render"].parse().expect("a time");
    assert!(
        commit.parse::<u64>().expect("a time") <= t_render,
        "{shown:?}"
    );
    let telling = lines
        .iter()
        .filter(|l| l.get("t_client_commit") == Some(commit))
        .count();
    assert_eq!(telling, 1, "{lines:#?}");
}
