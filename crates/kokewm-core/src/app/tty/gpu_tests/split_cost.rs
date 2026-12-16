// SPDX-License-Identifier: GPL-3.0-or-later
//! M1b G-R4 after S4: the CPU time of the split path in the TTY mode, which S4's `split` run
//! (`--validation fatal`) found close to a refresh. The TTY mode draws `split`'s debug scene
//! (`--debug-invert 300,200,600,400 --debug-invert-moving 256,256`) at DP-2's mode on a
//! `FakeScanout` for one loop of the scripted path, over a 500x500 window at the origin that
//! is drawn again whole at each of its frame callbacks (vkcube's place and size). Each
//! frame's render→commit (the stats' `t_render` to `t_commit`, as tty_report reads S4's) is
//! reported by where the moving rectangle was, for three sessions: with validation (as S4),
//! without validation, and with validation but no window.

use std::path::Path;
use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_gpu::testing::GpuSlot;
use koke_time::Clock as _;

use super::{LIMITS, Session, since, stats_lines};
use crate::app::clock::MonotonicClock;
use crate::app::debug_scene::scripted_path;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};

/// DP-2's mode (S3), at scale 1 as S4 runs it.
const DP2_MODE: (i32, i32) = (3840, 2160);
/// S4 `split`'s debug flags.
const SPLIT_FLAGS: [&str; 4] = [
    "--debug-invert",
    "300,200,600,400",
    "--debug-invert-moving",
    "256,256",
];
/// One loop of the scripted path at DP-2's mode: around 2880x1620 at 400 px/s.
const PATH_LOOP: f64 = 22.5;
/// How long each session draws: a loop, and the first frames.
const RUN: Duration = Duration::from_millis(23_500);
/// vkcube's window: 500x500 at the origin, where the first window is placed.
const WINDOW_EDGE: i32 = 500;
/// The refresh of DP-2's mode, in milliseconds: a render→commit past it misses a vblank.
const REFRESH_MS: f64 = 1000.0 / 60.0;
/// Where S4's `split` missed 40 vblanks in a row, in seconds since the scene started.
const S4_WINDOW: (f64, f64) = (11.68, 13.01);

/// One frame of a session: when it was drawn (since the scene started), and its
/// render→commit in milliseconds.
struct Frame {
    t: f64,
    render_to_commit: f64,
}

/// The window that stands in for vkcube.
struct StandIn {
    client: TestClient,
    toplevel: ClientToplevel,
    callbacks: usize,
    commits: usize,
}

impl StandIn {
    fn map(s: &mut Session) -> Self {
        let mut client = s.connect();
        let toplevel = client.create_toplevel().expect("a toplevel");
        s.until(&mut client, "the toplevel is configured", |_, c| {
            c.is_configured(toplevel)
        });
        let size = ShmContents::SizedPattern {
            width: WINDOW_EDGE,
            height: WINDOW_EDGE,
        };
        client
            .ack_configure_and_attach_shm(toplevel, size)
            .expect("the buffer commit");
        client.request_frame(toplevel).expect("a frame request");
        Self {
            client,
            toplevel,
            callbacks: 0,
            commits: 1,
        }
    }

    /// Draws the window again whole once its last frame callback is done.
    fn animate(&mut self) {
        let done = self.client.frames_done(self.toplevel);
        if done == self.callbacks {
            return;
        }
        self.callbacks = done;
        self.client
            .request_frame(self.toplevel)
            .expect("a frame request");
        self.client
            .rewrite(self.toplevel, [0, 0, WINDOW_EDGE, WINDOW_EDGE])
            .expect("a buffer commit");
        self.commits += 1;
    }
}

/// Runs `split`'s scene for [`RUN`] with `--validation validation`, over the stand-in window
/// if `window`; returns its frames other than the modeset, and the window's commits.
fn run_split(validation: &str, window: bool, stats: &Path) -> (Vec<Frame>, usize) {
    let stats_arg = stats.to_str().expect("a UTF-8 path");
    let mut args = vec!["--validation", validation, "--stats", stats_arg];
    args.extend(SPLIT_FLAGS);
    let mut s = Session::start_on(&args, LIMITS, DP2_MODE);
    let started = s.app.started.since_origin();
    s.first_frame();
    let mut stand_in = window.then(|| StandIn::map(&mut s));
    let start = MonotonicClock.now();
    while since(start) < RUN {
        s.iterate(stand_in.as_mut().map(|w| &mut w.client));
        if let Some(w) = &mut stand_in {
            w.animate();
        }
    }
    let commits = stand_in.as_ref().map_or(0, |w| w.commits);
    s.end();
    drop(stand_in);

    let nanos = |line: &std::collections::BTreeMap<String, String>, key: &str| {
        let value = line.get(key).map(String::as_str);
        value.and_then(|v| v.parse::<u64>().ok())
    };
    let frames = stats_lines(stats)
        .iter()
        .filter(|line| !line.contains_key("modeset"))
        .filter_map(|line| {
            let render = nanos(line, "t_render")?;
            let commit = nanos(line, "t_commit")?;
            let t = Duration::from_nanos(render).saturating_sub(started);
            Some(Frame {
                t: t.as_secs_f64(),
                render_to_commit: (commit - render) as f64 / 1e6,
            })
        })
        .collect();
    (frames, commits)
}

/// The median, the 99th percentile and the largest of `values`, and how many are past a
/// refresh.
fn spread(values: &[f64]) -> String {
    if values.is_empty() {
        return "no frames".to_owned();
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    let over = v.iter().filter(|&&x| x > REFRESH_MS).count();
    format!(
        "p50 {:6.2}  p99 {:6.2}  max {:6.2} ms  (n {:4}, over a refresh {over})",
        at(0.5),
        at(0.99),
        v[v.len() - 1],
        v.len()
    )
}

/// The moving rectangle's center at `t` seconds.
fn center(t: f64) -> Point<f64, GlobalLogical> {
    let (w, h) = DP2_MODE;
    let area = Rect::new(Point::new(0, 0), Size::new(w, h).expect("a size")).expect("a rect");
    scripted_path(area, Duration::from_secs_f64(t))
}

/// The report of one session.
fn report(name: &str, frames: &[Frame], commits: usize) -> String {
    let of = |keep: &dyn Fn(&Frame) -> bool| -> Vec<f64> {
        frames
            .iter()
            .filter(|f| keep(f))
            .map(|f| f.render_to_commit)
            .collect()
    };
    let edge = |lo: f64, hi: f64| {
        move |f: &Frame| {
            let s = f.t % PATH_LOOP;
            s >= lo && s < hi
        }
    };
    let mut out = format!(
        "{name}: {} frames, {commits} window commits\n  all:              {}\n",
        frames.len(),
        spread(&of(&|_| true))
    );
    for (label, lo, hi) in [
        ("top edge   ", 0.0, 7.2),
        ("right edge ", 7.2, 11.25),
        ("bottom edge", 11.25, 18.45),
        ("left edge  ", 18.45, PATH_LOOP),
    ] {
        out += &format!("  {label}:      {}\n", spread(&of(&edge(lo, hi))));
    }
    out += &format!(
        "  S4's window ({}–{} s): {}\n",
        S4_WINDOW.0,
        S4_WINDOW.1,
        spread(&of(&|f| f.t >= S4_WINDOW.0 && f.t < S4_WINDOW.1))
    );
    for (lo, hi) in [
        (270.0, 675.0),
        (675.0, 1080.0),
        (1080.0, 1485.0),
        (1485.0, 1891.0),
    ] {
        let y = move |f: &Frame| {
            let c = center(f.t).y();
            c >= lo && c < hi
        };
        out += &format!("  center y {lo:4}–{hi:4}: {}\n", spread(&of(&y)));
    }
    out
}

/// See the module. Asserts that without validation every frame's render→commit is within
/// half a refresh: the split path itself fits the frame with room to spare.
#[test]
#[ignore = "a timing measurement: three 4K sessions of 23.5 s; run alone with --run-ignored only"]
fn measure_split_render_to_commit_4k() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let mut result = String::from(
        "measure_split_render_to_commit_4k (M1b G-R4 after S4): S4 split's debug scene at \
         3840x2160 on a FakeScanout (LINEAR XRGB8888), one loop of the path; render→commit \
         in ms\n",
    );
    let mut off = Vec::new();
    for (name, validation, window) in [
        ("validation fatal, window", "fatal", true),
        ("validation off, window", "off", true),
        ("validation fatal, no window", "fatal", false),
    ] {
        let stats = dir.path().join(format!("{validation}-{window}.log"));
        let (frames, commits) = run_split(validation, window, &stats);
        assert!(frames.len() > 300, "{name}: {} frames", frames.len());
        result += &report(name, &frames, commits);
        if validation == "off" {
            off = frames.iter().map(|f| f.render_to_commit).collect();
        }
    }
    println!("{result}");
    let worst = off.iter().copied().fold(0.0, f64::max);
    assert!(
        worst < REFRESH_MS / 2.0,
        "without validation, a frame's render→commit took {worst:.2} ms"
    );
}
