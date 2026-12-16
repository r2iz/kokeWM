// SPDX-License-Identifier: GPL-3.0-or-later
//! The start of the renders in the headless loop (m5a-plan T2; cp-m5a-4-review G1): a start
//! that passes while another output draws still wakes the loop; the estimate counts a frame
//! from its start, its scene's making with it; and the stats line of the frame that drew a
//! commit let go during the iteration tells that commit.

use std::path::Path;
use std::time::Duration;

use koke_gpu::testing::GpuTestEnv;
use koke_time::{Clock as _, MonoTime};
use koke_timing::{ClockEvent, CostClass, ESTIMATE_WINDOW, FrameClock as _};

use super::Session;
use crate::app::clock::MonotonicClock;
use crate::app::ipc::IpcTarget as _;
use crate::testkit::client::ShmContents;

/// What making each scene costs in these tests: more than a frame's own work here.
const SCENE_COST: Duration = Duration::from_millis(25);

/// The lines of the stats file at `path`, each as its fields.
fn stats_lines(path: &Path) -> Vec<Vec<(String, String)>> {
    std::fs::read_to_string(path)
        .expect("the stats file")
        .lines()
        .map(|line| {
            line.split(' ')
                .map(|field| {
                    let (key, value) = field.split_once('=').expect("key=value");
                    (key.to_owned(), value.to_owned())
                })
                .collect()
        })
        .collect()
}

/// The value of `key` in `line`.
fn field<'a>(line: &'a [(String, String)], key: &str) -> Option<&'a str> {
    line.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// Makes output `index`'s estimate of composites warm: frames of a millisecond each, the
/// whole of its window (`ESTIMATE_WINDOW`), so that the frames before (the first ones, slow
/// on a GPU that other tests share) are out of it.
fn warm(s: &mut Session, index: usize) {
    let starts = &mut s.app.heads[index].starts;
    for _ in 0..ESTIMATE_WINDOW {
        let now = MonotonicClock.now();
        let ready = now.checked_add(Duration::from_millis(1)).expect("a time");
        starts.queued(CostClass::Composite, now, ready, false);
        starts.flipped(ready, None, None);
    }
}

/// A frame of output `index` that took `cost`, as the first frames may on a GPU that other
/// tests share.
fn slow_frame(s: &mut Session, index: usize, cost: Duration) {
    let starts = &mut s.app.heads[index].starts;
    let now = MonotonicClock.now();
    let ready = now.checked_add(cost).expect("a time");
    starts.queued(CostClass::Composite, now, ready, false);
    starts.flipped(ready, None, None);
}

/// Damage on output `index`: its clock asks for a render, which its starts plan.
fn damage(s: &mut Session, index: usize) {
    let now = s.app.runtime.now();
    let decision = s.app.heads[index].clock.handle(ClockEvent::Damage, now);
    s.app.apply(index, decision);
}

/// cp-m5a-4-review G1-1: the first output (60 Hz) waits for its planned start; the second
/// draws at once (cold), and its scene takes longer than the first's wait. The first's start
/// passed while the second drew: the start timer is armed for it (at a time passed, so that
/// the next dispatch draws it), not disarmed.
#[test]
fn a_start_that_passes_while_another_output_draws_arms_the_start_timer() {
    let env =
        GpuTestEnv::new("a_start_that_passes_while_another_output_draws_arms_the_start_timer");
    let mut s = Session::start(&env, &[]);
    s.until_alone("each output shows its first frame", Session::settled);

    // The first frames' cost does not count: the warm frames alone are the estimate.
    slow_frame(&mut s, 0, Duration::from_millis(20));
    warm(&mut s, 0);
    let mut waits = None;
    for _ in 0..20 {
        damage(&mut s, 0);
        waits = s.app.heads[0].starts.waits_until(s.app.runtime.now());
        if waits.is_some() {
            break;
        }
        // Its target was too close for a later start: the next one.
        s.app.heads[0].starts.withdrawn();
        std::thread::sleep(Duration::from_millis(3));
    }
    let start = waits.unwrap_or_else(|| {
        panic!(
            "the first output waits for its start: {:?}",
            s.app.heads[0].starts
        )
    });
    damage(&mut s, 1);
    let now = s.app.runtime.now();
    assert!(
        s.app.heads[1].starts.due(now).is_some(),
        "the second output starts at once"
    );
    assert!(start.saturating_duration_since(now) < SCENE_COST);

    s.app.runtime.set_scene_cost(SCENE_COST);
    s.app.render_due();
    s.app.runtime.set_scene_cost(Duration::ZERO);
    assert!(
        s.app.runtime.now() > start,
        "the start passed while the second drew"
    );
    assert!(
        s.app.heads[0].render_target.is_some(),
        "the first output was not drawn yet"
    );
    assert!(
        s.app.start_timer.is_armed(),
        "the start timer wakes the loop for the first output"
    );

    s.until_alone("the outputs settle", Session::settled);
    s.end();
    env.finish();
}

/// cp-m5a-4-review G1-2: a frame's cost counts from its start, its scene's making with it
/// (the estimate's definition): with scenes that take [`SCENE_COST`] to make, the estimate
/// is at least that.
#[test]
fn the_estimate_counts_the_making_of_the_scene() {
    let env = GpuTestEnv::new("the_estimate_counts_the_making_of_the_scene");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);

    s.app.runtime.set_scene_cost(SCENE_COST);
    for _ in 0..70 {
        s.present_again(&mut client, toplevel);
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
    drop(client);
    s.end();
    env.finish();
}

/// cp-m5a-4-review G1-4: a commit held for its time is let go by the answer of the frame
/// callbacks that the iteration's damage gives (its callbacks were due), after the iteration
/// took its redraw requests, and the frame the iteration draws shows it: that frame's stats
/// line tells it as the commit it shows first (`t_client_commit=`), and no other does.
#[test]
fn a_commit_let_go_during_the_iteration_is_told_by_the_frame_that_shows_it() {
    let env =
        GpuTestEnv::new("a_commit_let_go_during_the_iteration_is_told_by_the_frame_that_shows_it");
    let dir = tempfile::tempdir().expect("a directory");
    let stats = dir.path().join("stats.log");
    let stats_arg = stats.to_str().expect("a UTF-8 path").to_owned();
    let mut s = Session::start(&env, &["--stats", &stats_arg]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);
    client
        .create_commit_timer(toplevel)
        .expect("a commit timer");
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    // Each frame starts at once: the iteration below draws.
    s.app.runtime.state_mut().set_predictive(false);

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
        |s, _| s.app.heads[0].timer.is_some(),
    );
    let due = s.app.heads[0].timer.expect("the callbacks' time");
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

    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    drop(client);
    s.end();

    let lines: Vec<_> = stats_lines(&stats)
        .into_iter()
        .filter(|l| field(l, "output") == Some("HEADLESS-1"))
        .collect();
    let shown = lines
        .iter()
        .find(|l| field(l, "frame") == Some(frame.as_str()))
        .expect("the frame's line");
    let commit: u64 = field(shown, "t_client_commit")
        .unwrap_or_else(|| panic!("the frame tells the commit: {lines:#?}"))
        .parse()
        .expect("a time");
    let t_render: u64 = field(shown, "t_render")
        .expect("a time")
        .parse()
        .expect("a time");
    assert!(commit <= t_render, "{shown:?}");
    let telling = lines
        .iter()
        .filter(|l| field(l, "t_client_commit") == Some(commit.to_string().as_str()))
        .count();
    assert_eq!(telling, 1, "{lines:#?}");
}

/// CP-M5b-1 H1-1: a flip tells the completion the loop saw of its frame's GPU work (J-2201:
/// the GPU's time from the commit, its wait in the queue included) to the estimate's sample
/// and to the stats line. Each submitted frame (which flips only once the loop saw the GPU
/// complete it: `gpu_done=1`) tells `t_gpu_done`, no earlier than its commit, and its flip
/// told the output's starts the same time with the same commit.
#[test]
fn a_flip_tells_the_completion_seen_to_the_estimate_and_the_stats_line() {
    let env =
        GpuTestEnv::new("a_flip_tells_the_completion_seen_to_the_estimate_and_the_stats_line");
    let dir = tempfile::tempdir().expect("a directory");
    let stats = dir.path().join("stats.log");
    let stats_arg = stats.to_str().expect("a UTF-8 path").to_owned();
    let mut s = Session::start(&env, &["--stats", &stats_arg]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);
    for _ in 0..5 {
        s.present_again(&mut client, toplevel);
    }
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let told = s.app.heads[0].starts.completions_told().to_vec();
    drop(client);
    s.end();
    env.finish();

    let nanos = |t: MonoTime| t.since_origin().as_nanos();
    let lines: Vec<_> = stats_lines(&stats)
        .into_iter()
        .filter(|l| field(l, "output") == Some("HEADLESS-1"))
        .collect();
    let done: Vec<_> = lines
        .iter()
        .filter(|l| field(l, "outcome") == Some("submitted") && field(l, "gpu_done") == Some("1"))
        .collect();
    assert!(done.len() >= 5, "{lines:#?}");
    for line in done {
        let time = |key| -> Option<u128> { field(line, key).map(|v| v.parse().expect("a time")) };
        let t_commit = time("t_commit").expect("a commit");
        let t_gpu_done = time("t_gpu_done")
            .unwrap_or_else(|| panic!("the line tells the completion seen: {line:?}"));
        assert!(t_commit <= t_gpu_done, "{line:?}");
        let flip = told
            .iter()
            .find(|told| nanos(told.committed) == t_commit)
            .unwrap_or_else(|| panic!("the frame's flip told its starts: {line:?}, {told:?}"));
        assert_eq!(flip.seen_done.map(nanos), Some(t_gpu_done), "{line:?}");
    }
}
