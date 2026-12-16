// SPDX-License-Identifier: GPL-3.0-or-later
//! m3-plan Z14: the headless baseline of the missed vblanks by cause (3 の 52). The TTY mode
//! drives DP-2 at 3840x2160, 144 Hz and scale 1.5 (S7a's DP-2) on a `FakeScanout` whose flips
//! come at a paced display's vblanks, as the kernel's would: a frame flips at the first
//! vblank at which it is queued and the GPU has finished it, and the vblanks between pass.
//! Two windows load it as S7a's s7a-baseline does (m3-plan 7.1): a terminal under a flood of
//! output (a 1920x1080 shm buffer committed whole again at each frame callback) and a 60 fps
//! video (a 1280x720 shm buffer committed whole every 16.7 ms, whatever the callbacks).
//!
//! The session writes its stats to `KOKEWM_BASELINE_STATS` (an absolute path; a temporary
//! file without it), which tty_report's `stats_baseline` reads into the baseline tables
//! (`KOKEWM_STATS=<that path>`). `KOKEWM_BASELINE_SECONDS` (at most 55, the session's
//! `--exit-after` being 60 s) sets how long it runs, 50 s unless given. Built with the session
//! profile (`--cargo-profile session`) its CPU times are the session build's; the GPU, the
//! shm uploads and the scheduling are the real ones, the display is not: no scanout, and the
//! vblank is looked at by this loop, within about a millisecond of its time.

use std::path::PathBuf;
use std::time::Duration;

use koke_gpu::testing::GpuSlot;
use koke_time::{Clock as _, MonoTime};
use smithay::backend::drm::DrmEventTime;

use super::{LIMITS, Session, stats_lines, test_head_at};
use crate::app::cli::ValidationMode;
use crate::app::clock::MonotonicClock;
use crate::app::stop::Stop;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
use crate::testkit::paced_display::PacedDisplay;

/// DP-2's mode as S7a drives it.
const MODE: (i32, i32) = (3840, 2160);
const REFRESH_MHZ: u32 = 144_000;
/// The terminal's and the video's buffers.
const TERMINAL: (i32, i32) = (1920, 1080);
const VIDEO: (i32, i32) = (1280, 720);
/// The video's frame period: 60 fps.
const VIDEO_PERIOD: Duration = Duration::from_nanos(16_666_667);
/// The longest wait for an event between two looks at the display.
const LOOK: Duration = Duration::from_millis(1);
const SECONDS_VAR: &str = "KOKEWM_BASELINE_SECONDS";
const STATS_VAR: &str = "KOKEWM_BASELINE_STATS";
const DEFAULT_SECONDS: u64 = 50;
/// A flip this loop delivered later than this after its vblank is named: a miss right
/// after it may be the loop's, not kokeWM's.
const LATE_DELIVERY: Duration = Duration::from_millis(2);
const MAX_SECONDS: u64 = 55;

/// A window of `client` showing a `size` shm buffer.
fn map(s: &mut Session, client: &mut TestClient, (width, height): (i32, i32)) -> ClientToplevel {
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::SizedPattern { width, height })
        .expect("the buffer commit");
    s.settle(client);
    toplevel
}

/// How long the baseline runs.
fn seconds() -> u64 {
    std::env::var(SECONDS_VAR).map_or(DEFAULT_SECONDS, |v| {
        let n: u64 = v.parse().expect("whole seconds");
        assert!(
            (1..=MAX_SECONDS).contains(&n),
            "{SECONDS_VAR}={n}: 1 to {MAX_SECONDS}"
        );
        n
    })
}

#[test]
#[ignore = "a measurement of 50 s (m3-plan Z14), read by tty_report's stats_baseline"]
fn headless_baseline() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let path =
        std::env::var_os(STATS_VAR).map_or_else(|| dir.path().join("stats.log"), PathBuf::from);
    assert!(
        path.is_absolute(),
        "{STATS_VAR} is an absolute path: {}",
        path.display()
    );
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("the stats file's directory");
    }
    let args = [
        "--validation",
        "off",
        "--tty-scale",
        "1.5",
        "--stats",
        path.to_str().expect("a UTF-8 path"),
    ];
    let mut s = Session::start_heads(&args, LIMITS, vec![test_head_at(MODE, REFRESH_MHZ)]);
    s.first_frame();
    let mut client = s.connect();
    let terminal = map(&mut s, &mut client, TERMINAL);
    let video = map(&mut s, &mut client, VIDEO);

    s.auto_flip = false;
    let refresh = Duration::from_nanos(1_000_000_000_000 / u64::from(REFRESH_MHZ));
    let clock = MonotonicClock;
    let start = clock.now();
    let end = start
        .checked_add(Duration::from_secs(seconds()))
        .expect("the end");
    let mut display = PacedDisplay::new(
        start.checked_add(refresh).expect("the first vblank"),
        refresh,
        s.vblank_seq,
    );
    let mut next_video = start;
    let mut terminal_frames = client.frames_done(terminal);
    client
        .redraw(terminal, [0, 0, TERMINAL.0, TERMINAL.1])
        .expect("the terminal draws");
    // How late after its vblank this loop delivered each flip: kokeWM sees the flip then.
    let mut delivered: Vec<(u32, Duration)> = Vec::new();
    loop {
        let now = clock.now();
        if now >= end {
            break;
        }
        if let Some(vblank) = display.take(now)
            && s.flip_pending()
            && s.gpu_done()
        {
            s.vblank_seq = vblank.seq;
            s.deliver_vblank(DrmEventTime::Monotonic(vblank.time.since_origin()));
            delivered.push((vblank.seq, now.saturating_duration_since(vblank.time)));
        }
        if client.frames_done(terminal) > terminal_frames {
            terminal_frames = client.frames_done(terminal);
            client
                .redraw(terminal, [0, 0, TERMINAL.0, TERMINAL.1])
                .expect("the terminal draws");
        }
        if now >= next_video {
            client
                .redraw(video, [0, 0, VIDEO.0, VIDEO.1])
                .expect("the video draws");
            while next_video <= now {
                next_video = next_video.checked_add(VIDEO_PERIOD).expect("a time");
            }
        }
        let wake: MonoTime = display.next_at().min(next_video);
        let wait = wake.saturating_duration_since(clock.now()).min(LOOK);
        s.iterate_for(Some(&mut client), wait);
    }

    s.auto_flip = true;
    s.until(&mut client, "the last flip", |s, _| !s.flip_pending());
    s.app.stop.stop(Stop::Requested);
    drop(client);
    s.exit(false, ValidationMode::Off).expect("a clean exit");

    let lines = stats_lines(&path);
    let flipped: Vec<_> = lines
        .iter()
        .filter(|l| l.get("outcome").map(String::as_str) == Some("submitted"))
        .filter(|l| l.contains_key("t_frame_done"))
        .collect();
    let timed = flipped
        .iter()
        .filter(|l| l.contains_key("gpu_scene"))
        .count();
    println!(
        "baseline: {} s, {} flips at the display's vblanks, {} flipped frames in {} ({timed} \
         with their GPU times)",
        seconds(),
        delivered.len(),
        flipped.len(),
        path.display()
    );
    let mut lateness: Vec<Duration> = delivered.iter().map(|&(_, late)| late).collect();
    lateness.sort_unstable();
    if let Some(last) = lateness.len().checked_sub(1) {
        let at = |p: usize| lateness[(p * last + 50) / 100];
        let late: Vec<u32> = delivered
            .iter()
            .filter(|&&(_, late)| late > LATE_DELIVERY)
            .map(|&(seq, _)| seq)
            .collect();
        println!(
            "the flips' delivery after their vblank: p50 {:?}, p99 {:?}, max {:?}; later than \
             {LATE_DELIVERY:?} at vblank_seq {late:?}",
            at(50),
            at(99),
            lateness[last]
        );
    }
    // At least a 60 Hz client's worth of frames, nearly all with their GPU times.
    assert!(
        flipped.len() as u64 >= 60 * seconds(),
        "{} flips",
        flipped.len()
    );
    assert!(
        timed * 100 >= flipped.len() * 99,
        "{timed} of {} timed",
        flipped.len()
    );
}
