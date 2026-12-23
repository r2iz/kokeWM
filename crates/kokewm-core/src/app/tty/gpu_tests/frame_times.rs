// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU pass times of the TTY mode's frames on the real GPU (m3-plan Z3): the stats lines
//! carry each frame's passes and its first damage, and `kokectl debug frames` names each
//! head's latest frames with their passes.

use std::time::Duration;

use koke_gpu::testing::GpuSlot;
use koke_ipc::{Request, Response, reply};
use koke_time::Clock;

use super::{DISPATCH, Session, stats_lines};
use crate::app::cli::ValidationMode;
use crate::app::clock::MonotonicClock;
use crate::app::ipc::answer;
use crate::app::stop::Stop;

/// The passes of a stats line, in nanoseconds.
const PASSES: [&str; 4] = ["gpu_upload", "gpu_scene", "gpu_backdrop", "gpu_encode"];

/// Every submitted frame's line has the GPU time of each pass (its flip came after the GPU
/// finished), with the encode above zero (a frame in a single pass has no scene time: its pass
/// is timed as its target's encode); the frames drawn for a window's commits have the time of
/// their first damage, no later than their render.
#[test]
fn stats_lines_carry_the_damage_and_the_gpu_pass_times() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("stats.log");
    let mut s = Session::start(&["--stats", path.to_str().expect("a UTF-8 path")]);
    s.first_frame();
    let mut client = s.connect();
    s.map_window(&mut client);
    s.app.stop.stop(Stop::Requested);
    drop(client);
    s.exit(false, ValidationMode::On).expect("a clean exit");

    let lines = stats_lines(&path);
    let flipped: Vec<_> = lines
        .iter()
        .filter(|l| l.get("outcome").map(String::as_str) == Some("submitted"))
        .filter(|l| l.contains_key("t_frame_done"))
        .collect();
    assert!(flipped.len() >= 2, "{lines:?}");
    for line in &flipped {
        let ns = |key: &str| -> u64 {
            line.get(key)
                .unwrap_or_else(|| panic!("no {key}: {line:?}"))
                .parse()
                .expect("nanoseconds")
        };
        let passes = PASSES.map(ns);
        assert!(passes[3] > 0, "{line:?}");
        assert_eq!(line.get("gpu"), None, "{line:?}");
    }
    let damaged: Vec<_> = flipped
        .iter()
        .filter(|l| l.contains_key("t_damage"))
        .collect();
    assert!(!damaged.is_empty(), "the window's frames: {lines:?}");
    for line in damaged {
        let t = |key: &str| -> u64 { line[key].parse().expect("a time") };
        assert!(t("t_damage") <= t("t_render"), "{line:?}");
    }
}

/// What the loop does after a dispatch in [`t_damage_is_when_the_commit_came`]: longer than a
/// frame of the work that follows the dispatch.
const AFTER_DISPATCH: Duration = Duration::from_millis(20);

/// C2-02 (m3-plan 3 の 52): a frame's `t_damage` is when its commit came, not when the
/// iteration's work after the dispatch was done: the time the loop spends between the two
/// is kokeWM's, not the client's lateness.
#[test]
fn t_damage_is_when_the_commit_came() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("stats.log");
    let mut s = Session::start(&["--stats", path.to_str().expect("a UTF-8 path")]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);

    client.redraw(toplevel, [0, 0, 1, 1]).expect("a redraw");
    client.flush().expect("the client flushes");
    s.event_loop
        .dispatch(Some(DISPATCH), &mut s.app)
        .expect("the loop dispatches");
    let dispatched = MonotonicClock.now();
    std::thread::sleep(AFTER_DISPATCH);
    s.app.after_iteration();
    s.settle(&mut client);
    s.app.stop.stop(Stop::Requested);
    drop(client);
    s.exit(false, ValidationMode::On).expect("a clean exit");

    let dispatched = dispatched.since_origin().as_nanos();
    let lines = stats_lines(&path);
    let t = |line: &std::collections::BTreeMap<String, String>, key: &str| -> u128 {
        line.get(key)
            .unwrap_or_else(|| panic!("no {key}: {line:?}"))
            .parse()
            .expect("nanoseconds")
    };
    let redrawn = lines
        .iter()
        .find(|l| t(l, "t_render") >= dispatched)
        .unwrap_or_else(|| panic!("the redraw's frame: {lines:?}"));
    assert!(
        t(redrawn, "t_damage") <= dispatched,
        "dispatched at {dispatched}: {redrawn:?}"
    );
}

/// `debug frames` answers the head's output by its connector name, with its frames oldest
/// first: every frame whose flip came has the GPU time of its passes.
#[test]
fn debug_frames_name_the_heads_frames_with_their_pass_times() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    s.map_window(&mut client);
    s.settle(&mut client);
    let name = s
        .app
        .runtime
        .state()
        .outputs
        .first()
        .expect("the head's output")
        .identity
        .connector
        .clone();
    let frames: reply::Frames = match answer(&mut s.app, Request::DebugFrames) {
        Response::Ok(value) => reply::decode(value).expect("frames"),
        error => panic!("{error:?}"),
    };
    assert_eq!(frames.outputs.len(), 1, "{frames:?}");
    let output = &frames.outputs[0];
    assert_eq!(output.name, name);
    assert!(output.frames.len() >= 2, "{frames:?}");
    assert!(
        output.frames.windows(2).all(|f| f[0].frame < f[1].frame),
        "oldest first, by their ids: {frames:?}"
    );
    assert!(
        output.frames.iter().all(|f| f.frame.is_some()),
        "{frames:?}"
    );
    for frame in &output.frames {
        match frame.gpu {
            // No scene time for a frame in a single pass.
            reply::GpuTime::Measured { encode_ns, .. } => assert!(encode_ns > 0, "{frame:?}"),
            other => panic!("the output is idle, its frames' times are read: {other:?}"),
        }
    }
    drop(client);
    s.end();
}
