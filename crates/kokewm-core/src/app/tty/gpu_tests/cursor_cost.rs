// SPDX-License-Identifier: GPL-3.0-or-later
//! What a frame that only its cursor changed costs with a cursor of the policy's (ADR-028
//! decision 8), composited and on the cursor plane: a 198x198 picture (132 logical px at 1.5)
//! on an output of DP-2's mode, moved each frame: a still one in place of the plain cursor, a
//! live one that changes each frame, and that one under the plain cursor. Recorded, not a gate:
//! the test asserts only that the frames on the plane have no work for the GPU, and that the
//! composited ones have.
//!
//! Told of each: the CPU time from the frame's render to its commit, the main thread's CPU
//! time a frame (the input, the scene, the iterations of the harness's loop, and in these
//! tests the live picture's raster, which a session's worker makes), and the GPU time of its
//! passes. The chain is a `FakeScanout` that copies the cursor as Smithay does; what KMS and a
//! GBM buffer for each new picture cost is not in it.

use std::path::Path;
use std::time::Duration;

use koke_geom::Point;
use koke_gpu::testing::GpuSlot;
use koke_policy::contract::ui::{
    UiFill, UiLength, UiMotion, UiMotionValue, UiNode, UiNodeId, UiSegment, UiStyle, UiTrack,
    UiTrigger,
};
use koke_policy::contract::{
    CursorDecl, CursorForm, CursorId, CursorLive, CursorLook, CursorScope, Point as At,
};
use koke_time::Clock as _;

use super::{LIMITS, Session, stats_lines};
use crate::app::clock::MonotonicClock;
use crate::app::cursor::declared::CursorDeclaration;
use crate::app::ui::ui_clock::{CpuTime as _, ThreadCpu};
use crate::config::parse;
use crate::input::InputEvent;
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fake_scanout::FakePlanes;

/// DP-2's mode.
const DP2_MODE: (i32, i32) = (3840, 2160);
/// The picture's side.
const SIDE: u16 = 198;
/// The frames of each phase.
const FRAMES: usize = 120;
/// The A770's cursor plane.
const PLANE: i32 = 256;
/// The passes of a stats line, in nanoseconds.
const PASSES: [&str; 4] = ["gpu_upload", "gpu_scene", "gpu_backdrop", "gpu_encode"];

/// The phases: what each is called, the form of its cursor, and whether that one is live.
const PHASES: [(&str, CursorForm, bool); 3] = [
    ("still picture", CursorForm::Replace, false),
    ("live picture", CursorForm::Replace, true),
    ("live decoration", CursorForm::Decorate, true),
];

/// The policy declares a cursor of `form`: a disc that fades to and fro while it shows if
/// `moving`, else a still one.
fn declare(s: &mut Session, form: CursorForm, moving: bool) {
    let fade = |to| UiSegment {
        delay_ms: 0,
        duration_ms: 500,
        value: UiMotionValue::Opacity(to),
        curve: None,
    };
    let disc = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(f32::from(SIDE))),
            height: Some(UiLength::Px(f32::from(SIDE))),
            fill: Some(UiFill::Solid(0xFF66_AAE0)),
            corner_radius: Some(f32::from(SIDE) / 2.0),
            ..UiStyle::default()
        }),
        motion: moving.then(|| UiMotion {
            tracks: vec![UiTrack {
                trigger: UiTrigger::Appear,
                segments: vec![fade(0.4), fade(1.0)],
                repeat: Some(16),
            }],
        }),
        ..UiNode::new(UiNodeId(1))
    };
    let (root, _) = koke_policy::ui::check::cursor_tree(disc, true).expect("taken");
    let middle = f64::from(SIDE) / 2.0;
    let cursor = CursorDeclaration::of(
        CursorId(1),
        &CursorDecl {
            look: CursorLook::Tree(Box::new(root)),
            hotspot: At {
                x: middle,
                y: middle,
            },
            scope: CursorScope::Everywhere,
            form,
            brightness: 1.0,
            live: Some(CursorLive { buttons: 0 }),
        },
    )
    .expect("a look");
    let state = s.app.runtime.state_mut();
    state.forget_policy_cursors();
    state.declare_policy_cursor(cursor).expect("declared");
}

/// What the frames of a phase took, each.
struct Phase {
    /// The main thread's CPU time a frame.
    thread: Duration,
    /// From the render to the commit, in µs.
    render: Vec<f64>,
    /// The GPU time of the passes, in µs; none for a frame with no GPU work.
    gpu: Vec<f64>,
    /// The frames that changed the picture (told by a new raster).
    rasters: u64,
    /// The harness's looks at the loop, all frames together.
    looks: usize,
}

/// The [`PHASES`] with the cursor plane on or off (`[cursor] plane`).
fn run(plane: bool, stats: &Path) -> Vec<Phase> {
    let stats_arg = stats.to_str().expect("a UTF-8 path");
    let args = ["--validation", "off", "--stats", stats_arg];
    let mut s = Session::start_on(&args, LIMITS, DP2_MODE);
    s.chain().set_planes(FakePlanes {
        cursor: true,
        ..FakePlanes::default()
    });
    s.chain().copy_cursor_like_smithay((PLANE, PLANE).into());
    let state = s.app.runtime.state_mut();
    state.use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    state.use_config(parse(&format!("[cursor]\nplane = {plane}")).expect("a configuration"));
    s.first_frame();
    let mut client = s.connect();
    s.map_window(&mut client);

    let output = s.head().id;
    // How many iterations the move's frame took.
    let move_to = |s: &mut Session, n: usize| {
        let mut looks = 0;
        let queued = s.queued();
        s.app.on_input(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(400.0 + 7.0 * n as f64, 700.0 + (n % 16) as f64),
            time_us: 1_000 * (n as u64 + 1),
        });
        // Not until it flips: while the picture moves, a frame waits for its flip at all times.
        s.until_app("the move's frame is queued", |s| {
            looks += 1;
            s.queued() > queued
        });
        looks
    };
    let mut spans = Vec::new();
    for (_, form, moving) in PHASES {
        declare(&mut s, form, moving);
        for n in 0..8 {
            move_to(&mut s, n);
        }
        let rasters = s.app.runtime.state().cursor_raster_counts().rasters;
        let (from, cpu) = (MonotonicClock.now(), ThreadCpu.taken());
        let looks = (8..8 + FRAMES).map(|n| move_to(&mut s, n)).sum();
        let taken = ThreadCpu.taken() - cpu;
        let rasters = s.app.runtime.state().cursor_raster_counts().rasters - rasters;
        spans.push((from, MonotonicClock.now(), taken, rasters, looks));
    }
    // The GPU's times of a frame are told once later frames went through.
    s.app.runtime.state_mut().forget_policy_cursors();
    for n in 0..4 {
        move_to(&mut s, n);
    }
    s.until_app("the last flips", |s| !s.flip_pending());
    s.end();
    drop(client);

    let lines = stats_lines(stats);
    let ns = |line: &std::collections::BTreeMap<String, String>, key: &str| -> Option<u64> {
        line.get(key)?.parse().ok()
    };
    spans
        .into_iter()
        .map(|(from, to, taken, rasters, looks)| {
            let within = |t: u64| {
                (from.since_origin().as_nanos()..to.since_origin().as_nanos())
                    .contains(&u128::from(t))
            };
            let mut phase = Phase {
                thread: Duration::ZERO,
                render: Vec::new(),
                gpu: Vec::new(),
                rasters,
                looks,
            };
            for line in &lines {
                let (Some(render), Some(commit)) = (ns(line, "t_render"), ns(line, "t_commit"))
                else {
                    continue;
                };
                if !within(render) {
                    continue;
                }
                let replaced = if plane {
                    "plane"
                } else {
                    "composited:Disabled"
                };
                assert_eq!(line["cursor"], replaced, "{line:?}");
                phase.render.push((commit - render) as f64 / 1e3);
                let passes: Vec<u64> = PASSES.iter().filter_map(|p| ns(line, p)).collect();
                if !passes.is_empty() {
                    phase.gpu.push(passes.iter().sum::<u64>() as f64 / 1e3);
                }
            }
            phase.thread = taken / u32::try_from(phase.render.len()).expect("a few frames");
            phase
        })
        .collect()
}

/// The median and the 99th percentile of `values`, in µs.
fn spread(values: &[f64]) -> String {
    if values.is_empty() {
        return "none".to_owned();
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    format!("p50 {:7.1}  p99 {:7.1} µs", at(0.5), at(0.99))
}

/// See the module.
#[test]
fn a_frame_of_the_policys_cursor_composited_and_on_the_plane() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    for plane in [false, true] {
        let phases = run(plane, &dir.path().join(format!("{plane}.log")));
        let path = if plane { "on the plane" } else { "composited" };
        for ((what, _, moving), phase) in PHASES.iter().zip(&phases) {
            let Phase {
                thread,
                render,
                gpu,
                rasters,
                looks,
            } = phase;
            println!(
                "{path:12} {what:15} {:3} frames, {rasters:3} rasters: render to commit {}; \
                 main thread {:6.1} µs a frame in {:.1} iterations; GPU ({} frames) {}",
                render.len(),
                spread(render),
                thread.as_secs_f64() * 1e6,
                *looks as f64 / render.len() as f64,
                gpu.len(),
                spread(gpu),
            );
            assert!(render.len() >= FRAMES, "{path}, {what}");
            let drawn = if plane { 0 } else { render.len() };
            assert_eq!(gpu.len(), drawn, "{path}, {what}: frames the GPU drew");
            // The still one may be drawn late, once.
            assert_eq!(*rasters > 1, *moving, "{path}, {what}: new pictures");
        }
    }
}
