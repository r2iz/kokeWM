// SPDX-License-Identifier: GPL-3.0-or-later
//! A window the user drags wobbles on the default package's Wobbly (m4-plan E5's
//! `nested_wobbly_drag`; M7's S3 and S4: since S3's JOIN the product runs declared
//! simulations alone, and the built-in wobbly is the tests' reference). Each session runs the
//! C# default host, which speaks the contract's fourth stage and declares the default
//! package: its Wobbly (Compiz's springs on config.toml's `[effects.wobbly]`) and the rule
//! that every window wobbles while `effects.wobbly.enabled` holds. Its heavy effects run
//! without trial markers (`--debug-no-trial-markers`, as `nested_effects`'): the host's
//! pointer presses on a test client's window, the client asks kokeWM to move it from that
//! press, the pointer drags it and lets go.
//!
//! - `nested_wobbly_drag`: kokewm goes on drawing frame after frame without a commit of the
//!   client (the stats' frame lines) until the window rests, and it rests exactly where it
//!   was dropped, as it is (the screen, pixel for pixel, but for kokeWM's cursor, which it
//!   draws where the pointer let go: on the window); `kokectl effects status` tells the
//!   policy's Wobbly, kokeWM's revision 1, running.
//! - `nested_wobbly_disabled`: config.toml's `effects.wobbly.enabled = false` (J-5555): the
//!   host's Wobbly is declared all the same, its rule is passed over, and the dropped window
//!   rests at once, no mesh of it ever forced to rest.
//! - `nested_wobbly_after_give_up`: the host killed each time it starts until kokewm gives up
//!   on it: kokeWM's own declarations hold no simulation, and the declared copy's default
//!   tier (written a second after the host's opening batch) keeps the windows wobbling.
//!
//! The frames after the release are those kokewm began from the moment the test let go
//! (the stats' `t_render`, CLOCK_MONOTONIC), once kokewm answered an IPC request after the
//! drag's motions: neither a stall of the test's nor kokewm's lag moves the boundary (CX8-7).
//! A dropped window wobbled when the release drew a wobble's frames, or when the simulations'
//! catch-up cap jumped its mesh to rest after the release (`kokectl effects status`'s forced
//! rests, read at the barrier and after the rest: only a declared simulation's mesh is
//! capped). The cap rests a mesh whose steps would take more than the frame's share, as a
//! debug subject's may on a loaded machine (J-6520): the test says so on stderr and in
//! `release-frames.txt`, and passes.
//!
//! The host is sway's 1920x1080 output at scale 1, and kokeWM's window fills it at (0, 0):
//! nested kokeWM has one output, so the drag across outputs of 1.5 and 1 of the plan's row is
//! L2's (`app::windows::visual`'s two outputs).

use std::time::Duration;

use kokewm_core::testkit::client::SeatEvent;
use kokewm_core::testkit::input_codes::BTN_LEFT;
use rustix::process::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::host_process::{HostKills, HostProcess};
use crate::image::{Rect, RgbImage};
use crate::nested_policy::{CsPolicy, CsSetup};
use crate::pattern_window::BACKGROUND;
use crate::screen;
use crate::shell_edges::GAVE_UP;
use crate::shell_ipc::Ipc;
use crate::stats_log::{FrameLine, Outcome};
use crate::sway::STILL_ANIMATIONS;

/// The window: white, the first of the cascade at (0, 0).
const WINDOW: (i32, i32) = (200, 150);
/// Where the drag takes hold of it, and how far it takes it.
const GRIP: (f64, f64) = (50.0, 50.0);
const DRAG: (f64, f64) = (400.0, 250.0);
/// The pointer's steps on the way.
const STEPS: u32 = 12;
/// The frames a wobble draws after the release: Wayfire's springs take about a second to
/// rest, 60 frames at 60 Hz; a window that stopped at once would draw one or two (and the
/// drag's own last frames, logged late, a few).
const MIN_WOBBLE_FRAMES: usize = 30;
/// The most frames a window dropped without wobbling draws after the release.
const MAX_STILL_FRAMES: usize = 8;
/// Where kokeWM's cursor may lie around the pointer (a theme's cursor at scale 1 and its
/// hotspot): left out of the window's pixels.
const CURSOR_REACH: u32 = 64;
const SETTLE_TIMEOUT: Duration = Duration::from_secs(10);
const WHITE: [u8; 3] = [255; 3];
/// How long the copy's first write and the Supervisor's GiveUp may take.
const COPY_TIMEOUT: Duration = Duration::from_secs(30);
const GIVE_UP_TIMEOUT: Duration = Duration::from_secs(60);
/// The most hosts the GiveUp kills: the Supervisor gives up at the fifth failure within 20 s.
const MOST_KILLS: usize = 8;
const POLL: Duration = Duration::from_millis(20);

/// The transitions at once (the window maps as it is), and `wobbly` (config.toml's
/// `[effects.wobbly]` table, or nothing: Wayfire's springs, on).
fn animations(wobbly: &str) -> String {
    let still = STILL_ANIMATIONS
        .split("[effects")
        .next()
        .expect("the transitions");
    format!("{still}{wobbly}")
}

/// A session of the default host, its effects as `animations` says, its state and cache in
/// its artifacts.
fn session(artifacts: Artifacts, animations: &str) -> CsPolicy {
    let [state, cache] = [artifacts.path("state"), artifacts.path("cache")]
        .map(|dir| dir.to_str().expect("a UTF-8 path").to_owned());
    let args = [
        "--debug-no-trial-markers",
        "--state-dir",
        state.as_str(),
        "--cache-dir",
        cache.as_str(),
    ];
    let setup = CsSetup {
        animations,
        args: &args,
        ..CsSetup::default_host()
    };
    CsPolicy::start_set_up(artifacts, &setup, |_| {})
}

/// What a drag and drop drew: the frames kokewm drew after the release, and how many
/// declared windows the simulations' catch-up cap jumped to rest from the grab on and from
/// the release on.
#[derive(Copy, Clone, Debug)]
struct Released {
    frames: usize,
    forced_rests: u64,
    forced_after_release: u64,
}

/// Maps a window, drags it from [`GRIP`] by [`DRAG`] and lets it go; waits until it rests as
/// it is where it was dropped, and tells what the release drew.
fn drag_and_drop(p: &mut CsPolicy) -> Released {
    let forced_before = forced_rests(p);
    let window = p.c.map(WINDOW);
    let input = p.s.sway.input();
    input.pointer_at(GRIP.0, GRIP.1).expect("a motion");
    input.button(BTN_LEFT, true).expect("the press");
    p.c.until("the client gets the press", |c| {
        c.seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::Button { pressed: true, .. }))
    });
    p.c.client().request_move(window).expect("the move request");
    p.c.client()
        .roundtrip_blocking()
        .expect("kokewm takes the move request");
    for step in 1..=STEPS {
        let along = f64::from(step) / f64::from(STEPS);
        p.s.sway
            .input()
            .pointer_at(GRIP.0 + DRAG.0 * along, GRIP.1 + DRAG.1 * along)
            .expect("a motion");
    }
    // kokewm took the drag's motions: its IPC answers come from the loop that reads its
    // host's input, and the host sent them before it answered the injector's sync.
    let forced_at_release = forced_rests(p);
    let released_at = monotonic_ns();
    p.s.sway
        .input()
        .button(BTN_LEFT, false)
        .expect("the release");

    let dropped = Rect {
        x: DRAG.0 as u32,
        y: DRAG.1 as u32,
        w: WINDOW.0 as u32,
        h: WINDOW.1 as u32,
    };
    let whole = Rect {
        x: 0,
        y: 0,
        w: 1920,
        h: 1080,
    };
    let pointer = ((GRIP.0 + DRAG.0) as u32, (GRIP.1 + DRAG.1) as u32);
    let cursor = Rect {
        x: pointer.0 - CURSOR_REACH / 2,
        y: pointer.1 - CURSOR_REACH / 2,
        w: CURSOR_REACH * 3 / 2,
        h: CURSOR_REACH * 3 / 2,
    };
    let rests = screen::wait_until(&p.s.sway, SETTLE_TIMEOUT, |screen: &RgbImage| {
        screen.count_not(WHITE, dropped) == screen.count_not(WHITE, cursor)
            && screen.count_not(BACKGROUND, whole) == screen.count_not(BACKGROUND, dropped)
    });
    if let Err(last) = &rests {
        p.s.artifacts.write("dropped.ppm", last.to_ppm());
    }
    assert!(
        rests.is_ok(),
        "the window does not rest as it is where it was dropped: see {}",
        p.s.artifacts.dir().display()
    );
    // The wobble ended before the screen showed the rest: no frame is drawn since.
    std::thread::sleep(Duration::from_millis(500));
    let frames = frames_from(&p.s.stats(), released_at);
    let forced_now = forced_rests(p);
    let released = Released {
        frames,
        forced_rests: forced_now - forced_before,
        forced_after_release: forced_now - forced_at_release,
    };
    p.s.artifacts.write(
        "release-frames.txt",
        format!(
            "{frames} frames after the release, {} forced rests ({} after the release)\n",
            released.forced_rests, released.forced_after_release
        ),
    );
    released
}

/// CLOCK_MONOTONIC now, in ns: the stats' clock.
fn monotonic_ns() -> u64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    u64::try_from(t.tv_sec).expect("a time after boot") * 1_000_000_000
        + u64::try_from(t.tv_nsec).expect("nanoseconds")
}

/// The frames kokewm submitted that it began at `from` or later.
fn frames_from(lines: &[FrameLine], from: u64) -> usize {
    lines
        .iter()
        .filter(|line| line.outcome == Outcome::Submitted && line.t_render >= from)
        .count()
}

/// How many declared windows the simulations' catch-up cap jumped to rest in the session.
fn forced_rests(p: &CsPolicy) -> u64 {
    Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm)
        .effects()
        .forced_rests
}

/// Whether the dropped window wobbled on a declared simulation (the module's rule): the
/// release drew at least [`MIN_WOBBLE_FRAMES`] frames (`Ok(None)`), or the catch-up cap
/// jumped its mesh to rest once it was let go (`Ok` with the warning to give); else the
/// failure.
fn wobbled(released: Released) -> Result<Option<String>, String> {
    let Released {
        frames,
        forced_after_release,
        ..
    } = released;
    if frames >= MIN_WOBBLE_FRAMES {
        return Ok(None);
    }
    if forced_after_release > 0 {
        return Ok(Some(format!(
            "the catch-up cap jumped the dropped window to rest ({forced_after_release} forced \
             rests after the release, {frames} frames after it)"
        )));
    }
    Err(format!(
        "the release drew {frames} frames, fewer than {MIN_WOBBLE_FRAMES}, and no mesh was \
         forced to rest after it"
    ))
}

/// The dropped window wobbled ([`wobbled`]).
fn assert_wobbled(p: &CsPolicy, released: Released) {
    let see = p.s.artifacts.dir().display();
    match wobbled(released) {
        Ok(None) => {}
        Ok(Some(warning)) => eprintln!("warning: {warning}: see {see}"),
        Err(failure) => panic!("{failure}: see {see}"),
    }
}

/// One simulation as `kokectl effects status` tells it: its id, kokeWM's revision, whether it
/// is the default package's, and why it is stopped.
type Told = (u32, u64, bool, Option<String>);

/// What `kokectl effects status` tells of the simulations: where they come from, and each.
fn simulations(p: &CsPolicy) -> (String, Vec<Told>) {
    let effects = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm).effects();
    (
        effects.simulation_source,
        effects
            .simulations
            .into_iter()
            .map(|s| (s.id, s.revision, s.default_package, s.stopped))
            .collect(),
    )
}

#[test]
fn nested_wobbly_drag() {
    let mut p = session(Artifacts::new("nested_wobbly_drag"), &animations(""));
    assert_eq!(
        simulations(&p),
        ("declared".into(), vec![(1, 1, true, None)]),
        "the host's default Wobbly"
    );
    let released = drag_and_drop(&mut p);
    assert_wobbled(&p, released);
    p.s.close_from_host();
}

#[test]
fn nested_wobbly_disabled() {
    let mut p = session(
        Artifacts::new("nested_wobbly_disabled"),
        &animations("\n[effects.wobbly]\nenabled = false\n"),
    );
    assert_eq!(
        simulations(&p),
        ("declared".into(), vec![(1, 1, true, None)]),
        "the host's default Wobbly is declared: its rule is what is passed over"
    );
    let Released {
        frames,
        forced_rests,
        ..
    } = drag_and_drop(&mut p);
    assert!(
        frames <= MAX_STILL_FRAMES && forced_rests == 0,
        "the release drew {frames} frames (at most {MAX_STILL_FRAMES} without a wobble), and \
         {forced_rests} meshes were forced to rest: see {}",
        p.s.artifacts.dir().display()
    );
    p.s.close_from_host();
}

#[test]
fn nested_wobbly_after_give_up() {
    let mut p = session(
        Artifacts::new("nested_wobbly_after_give_up"),
        &animations(""),
    );
    let ipc = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm);
    let written = poll(COPY_TIMEOUT, POLL, || {
        ipc.effects().copy.filter(|copy| copy.writes > 0).map(drop)
    });
    assert!(written.is_some(), "the declared copy's first write");
    let mut kills = HostKills::default();
    let mut killed = 0;
    let gave_up = poll(GIVE_UP_TIMEOUT, POLL, || {
        if p.count(|l| l.contains(GAVE_UP)) > 0 {
            return Some(());
        }
        for &pid in kills.due(&p.host_pids()) {
            assert!(
                killed < MOST_KILLS,
                "the Supervisor did not give up after {MOST_KILLS} kills"
            );
            if let Some(host) = HostProcess::of(pid, p.s.kokewm.pid()) {
                host.signal(Signal::KILL);
            }
            killed += 1;
        }
        None
    });
    assert!(gave_up.is_some(), "no `{GAVE_UP}` after {killed} kills");
    assert_eq!(
        simulations(&p),
        ("default".into(), vec![(1, 1, true, None)]),
        "the copy's default tier"
    );
    let released = drag_and_drop(&mut p);
    assert_wobbled(&p, released);
    p.s.close_from_host();
}

/// CX8-7: the frames after the release are counted by when kokewm began them, not by how many
/// lines the stats held when the test looked: frames logged before a late look count, and a
/// drag's frame begun before the release does not, however late it is logged.
#[test]
fn the_release_s_frames_are_counted_by_when_kokewm_began_them() {
    let line = |seq: u64, t_render: u64, outcome: Outcome| FrameLine {
        seq,
        t_render,
        t_commit: None,
        t_frame_done: None,
        outcome,
        ack: None,
        work_at_done: None,
        in_flight: None,
        wakeups: 0,
    };
    let lines = [
        line(1, 900, Outcome::Submitted),
        line(2, 999, Outcome::Submitted),
        line(3, 1_000, Outcome::Submitted),
        line(4, 1_016, Outcome::Skipped),
        line(5, 1_033, Outcome::Submitted),
    ];
    assert_eq!(frames_from(&lines, 1_000), 2);
    assert_eq!(frames_from(&lines, 2_000), 0);
}

/// Only a forced rest once the window was let go stands for the release's wobble: one in the
/// drag (the grabbed mesh caught up, and was grabbed again) says nothing of the release.
#[test]
fn only_a_forced_rest_after_the_release_stands_for_its_wobble() {
    let released = |frames, forced_rests, forced_after_release| Released {
        frames,
        forced_rests,
        forced_after_release,
    };
    assert_eq!(wobbled(released(MIN_WOBBLE_FRAMES, 0, 0)), Ok(None));
    assert!(matches!(wobbled(released(3, 1, 1)), Ok(Some(_))));
    assert!(
        wobbled(released(3, 1, 0)).is_err(),
        "a forced rest in the drag alone"
    );
    assert!(wobbled(released(3, 0, 0)).is_err());
}
