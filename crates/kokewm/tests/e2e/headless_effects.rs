// SPDX-License-Identifier: GPL-3.0-or-later
//! The effects' heavy runs on kokewm's headless backend (m4-plan 2.1 の 5 and 9, 6.3; the
//! S8 gate's 3-output load and 8-hour soak). Both are `#[ignore]`d and in no tier: they run
//! only through `scripts/effects-run.sh`, with the user's permission, at a time the user
//! chose (the soak holds the e2e lock and a GPU slot for its hours).
//!
//! The outputs stand for the user's: HDMI-A-2 (1920x1080 at 60 Hz), DP-2 (3840x2160 at
//! 144 Hz, scale 1.5) and DP-4 (1920x1080 at 60 Hz), left to right (`HEADLESS-1` to 3). The
//! load, without an input device:
//!
//! - a video: a fullscreen window on DP-2 that draws a whole new frame in its buffer, of the
//!   size its configure gave (DP-2's logical size), every tick;
//! - the windows' churn on HDMI-A-2: a window opens every 500 ms (Wayfire's zoom) and closes
//!   a second later (its ghost: zap), and every 2 s one opens, is minimized a second later
//!   (squeezimize) and closes a second after that;
//! - grim's capture of DP-2 every 2 s of wall time, as a child the ticks do not wait for (a
//!   capture still running when the next is due skips it).
//!
//! A tick is due every 16 ms of wall time, and the ticks count on across the phases of a run
//! (the churn's windows live on from one phase into the next). How far the test client fell
//! behind its pace, and what each phase did (its ticks, the video's frames, the churn's
//! windows opened, minimized and closed, the captures), is kept in the artifact
//! `client-ticks.txt`: a phase short of its plan, or two phases of unlike loads, make the load
//! no measurement (CP-M4-R1 S3-4: [`effects_verdict::load_outcome`]).
//!
//! The load and the soak start on a state directory that holds the declared copy a session
//! of the C# default host wrote (`nested_effects_source::default_package_copy`, as
//! `nested_effects` does): with no host and no copy, kokeWM's transitions are at once (M7's
//! emergency path) and the load would measure no effect (J-6322).
//!
//! The wobbly drag and expo need the pointer and the keyboard: S8's s8-load drives them with
//! the user. The verdicts are [`effects_verdict`](crate::effects_verdict)'s.

use std::fs;
use std::path::Path;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use koke_ipc::{Request, Response, reply};
use kokewm_core::testkit::client::{ClientToplevel, ShmContents, TestClient};
use kokewm_core::testkit::sandbox::SandboxDir;
use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::{output_within, poll};
use crate::effects_verdict::{self, LoadDone, LoadOutcome, LoadPhase, LoadPlan, SoakSample};
use crate::headless::{HeadlessSession, ask};
use crate::image::RgbImage;
use crate::kokewm::{Kokewm, Launch, Sandboxed as _};
use crate::nested_effects_source::default_package_copy;
use crate::stats_log::{self, TtyFrameLine};
use crate::sway::STILL_ANIMATIONS;

/// HDMI-A-2, DP-2 and DP-4, left to right.
const OUTPUTS: &str = "1920x1080@60,3840x2160@144:1.5,1920x1080@60";
/// The output that stands for DP-2.
const DP2: &str = "HEADLESS-2";
/// The variables that set how long each phase of the load runs (default 120 s), and how many
/// hours the soak runs (default 8).
const LOAD_SECS_VAR: &str = "KOKEWM_EFFECTS_LOAD_SECS";
const SOAK_HOURS_VAR: &str = "KOKEWM_EFFECTS_SOAK_HOURS";
/// The soak's quiets: every 30 minutes, 5 s long.
const QUIET_EVERY: Duration = Duration::from_secs(30 * 60);
const QUIET: Duration = Duration::from_secs(5);
/// One step of the load: about a frame of the 60 Hz outputs.
const TICK: Duration = Duration::from_millis(16);
/// How often grim captures DP-2 under the load.
const CAPTURE_EVERY: Duration = Duration::from_secs(2);
const EXIT_TIMEOUT: Duration = Duration::from_secs(30);
const GRIM_TIMEOUT: Duration = Duration::from_secs(10);
/// kokewm's configuration with the effects at their defaults (Wayfire's values).
const EFFECTS: &str = "[ime]\nenabled = false\n";
/// The video's frames, opaque white and gray in turn (B, G, R, A), each drawn whole in the
/// same buffer, as a video player reuses its buffers (a new buffer a tick would keep every
/// one alive in the test client until the window goes).
const VIDEO_PIXELS: [[u8; 4]; 2] = [[0x60, 0x60, 0x60, 0xff], [0xff, 0xff, 0xff, 0xff]];

/// The 3-output load: two phases of the same load, with the effects at their defaults and
/// then with none (the configuration reloaded), on one kokewm.
#[test]
#[ignore = "the 3-output load: scripts/effects-run.sh load, with the user's permission"]
fn headless_effects_budget_3out() {
    let secs = env_number(LOAD_SECS_VAR, 120);
    let phase = Duration::from_secs(secs);
    let state = default_package_copy("headless_effects_budget_3out.copy");
    let artifacts = Artifacts::new("headless_effects_budget_3out");
    let mut run = Run::start(
        &artifacts,
        phase * 2 + Duration::from_secs(300),
        Some(&state),
    );

    let effects = run.load_for(phase);
    run.set_config(&(EFFECTS.to_owned() + STILL_ANIMATIONS));
    let still = run.load_for(phase);
    let lines = run.end();

    let dp2 = |(from, to): (u64, u64)| -> Vec<TtyFrameLine> {
        lines
            .iter()
            .filter(|l| l.output.as_deref() == Some(DP2))
            .filter(|l| (from..to).contains(&l.frame.t_render))
            .cloned()
            .collect()
    };
    let plan = load_plan(phase);
    let frames = (
        LoadPhase::of(&dp2(effects.span)),
        LoadPhase::of(&dp2(still.span)),
    );
    let outcome =
        effects_verdict::load_outcome(&plan, (&effects.done, &still.done), (&frames.0, &frames.1));
    let head = match &outcome {
        LoadOutcome::Passed => "passed".to_owned(),
        LoadOutcome::Failed(failed) => format!("failed: {}", failed.join("; ")),
        LoadOutcome::Invalid(why) => format!("invalid, no measurement: {}", why.join("; ")),
    };
    artifacts.write(
        "verdict.txt",
        format!(
            "{head}\n\
             planned per phase: {plan:?}\n\
             with the effects: p99 {:?} ns, {:.2} GPU misses per 10k ({} due); the client: \
             {}; {:?}\n\
             without: p99 {:?} ns, {:.2} GPU misses per 10k ({} due); the client: {}; {:?}\n",
            frames.0.p99_ns(),
            frames.0.misses_per_10k(),
            frames.0.due,
            effects.pace,
            effects.done,
            frames.1.p99_ns(),
            frames.1.misses_per_10k(),
            frames.1.due,
            still.pace,
            still.done,
        ),
    );
    match outcome {
        LoadOutcome::Passed => {}
        LoadOutcome::Failed(failed) => panic!(
            "the load failed: {failed:#?}; see {}",
            artifacts.dir().display()
        ),
        LoadOutcome::Invalid(why) => panic!(
            "the load is no measurement (it fell short of its plan, or its phases differ): \
             {why:#?}; see {}",
            artifacts.dir().display()
        ),
    }
}

/// The 8-hour soak: the load with the effects at their defaults, with a quiet every 30
/// minutes in which the census and kokewm's resident memory are sampled. Its `verdict.txt`
/// names its length (a shorter one as not the gate's soak) and how it ended.
#[test]
#[ignore = "the 8-hour soak: scripts/effects-run.sh soak, with the user's permission"]
#[expect(
    clippy::disallowed_methods,
    reason = "the soak runs for hours of wall time; nothing is injected into kokewm"
)]
fn headless_effects_soak() {
    let hours = env_number(SOAK_HOURS_VAR, 8);
    let length = Duration::from_secs(hours * 3600);
    let state = default_package_copy("headless_effects_soak.copy");
    let artifacts = Artifacts::new("headless_effects_soak");
    let mut run = Run::start(&artifacts, length + Duration::from_secs(1800), Some(&state));
    let began = Instant::now();
    let mut samples = Vec::new();
    while began.elapsed() < length {
        let _ = run.load_for(QUIET_EVERY.min(length.saturating_sub(began.elapsed())));
        run.load.close_all();
        std::thread::sleep(QUIET);
        let sample = SoakSample {
            at: began.elapsed(),
            rss_kib: run
                .kokewm
                .rss_kib()
                .expect("kokewm's resident memory (VmRSS in its /proc status)"),
            census: run.census(),
        };
        artifacts.write(
            &format!("sample-{:03}.txt", samples.len()),
            format!("{sample:?}\n"),
        );
        samples.push(sample);
    }
    let _lines = run.end();
    let verdict = effects_verdict::soak_verdict(&samples);
    artifacts.write(
        "verdict.txt",
        format!(
            "{}; {} samples; {}\n",
            effects_verdict::soak_length(hours),
            samples.len(),
            match &verdict {
                Ok(()) => "passed".to_owned(),
                Err(failed) => format!("failed: {}", failed.join("; ")),
            }
        ),
    );
    if let Err(failed) = verdict {
        panic!(
            "the soak failed: {failed:#?}; see {}",
            artifacts.dir().display()
        );
    }
}

/// CP-M4-4's R5-2: the load's video is a fullscreen window on DP-2 that draws its whole
/// frame anew each tick (m4-plan 6.3: the stand-in of mpv's testsrc2), so that the load
/// uploads, damages and draws the whole output: after a tick, grim's capture of DP-2 changes
/// at its center and at its four corners (after half a second of the whole load, which keeps
/// its pace in `client-ticks.txt`). Not ignored: it is short, and it keeps the load what the
/// plan asks for.
#[test]
fn headless_effects_video_covers_dp2() {
    let artifacts = Artifacts::new("headless_effects_video_covers_dp2");
    let mut run = Run::start(&artifacts, Duration::from_secs(120), None);
    let configure = run
        .load
        .video
        .last_configure(run.load.video_window)
        .expect("the video's configure");
    assert!(
        configure.fullscreen && configure.size.0 > 0 && configure.size.1 > 0,
        "the video is told to cover DP-2: {configure:?}"
    );
    let ran = run.load_for(Duration::from_millis(500));
    assert!(ran.pace.ticks > 0, "the load ran: {}", ran.pace);
    let before = run.screen("before.ppm");
    let (w, h) = (before.width(), before.height());
    let points = [
        (w / 2, h / 2),
        (0, 0),
        (w - 1, 0),
        (0, h - 1),
        (w - 1, h - 1),
    ];
    run.load.tick();
    let unchanged = |after: &RgbImage| -> Vec<(u32, u32)> {
        points
            .into_iter()
            .filter(|&(x, y)| after.pixel(x, y) == before.pixel(x, y))
            .collect()
    };
    let changed = poll(Duration::from_secs(10), Duration::from_millis(100), || {
        unchanged(&run.screen("after.ppm")).is_empty().then_some(())
    });
    if changed.is_none() {
        let after = run.screen("after.ppm");
        panic!(
            "the video's frame left DP-2 unchanged at {:?} (of {w}x{h}); see {}",
            unchanged(&after),
            artifacts.dir().display()
        );
    }
    let _lines = run.end();
}

/// `var`'s number, or `default` when it is unset.
fn env_number(var: &str, default: u64) -> u64 {
    std::env::var(var).map_or(default, |v| {
        v.parse()
            .unwrap_or_else(|e| panic!("{var}={v} is no number: {e}"))
    })
}

/// kokewm on its headless backend with the user's three outputs, and the load's clients.
struct Run<'a> {
    artifacts: &'a Artifacts,
    session: HeadlessSession,
    kokewm: Kokewm,
    load: Load,
}

impl<'a> Run<'a> {
    /// Starts kokewm with the effects at their defaults, the validation layer off (a timing
    /// measurement), frame statistics, and a watchdog of `longest`; on the state directory
    /// `state` if given (one holding the default host's declared copy runs the effects with no
    /// host: without it, the transitions are at once, J-5683), else the session's own.
    fn start(artifacts: &'a Artifacts, longest: Duration, state: Option<&Path>) -> Self {
        let session = HeadlessSession::start();
        let config = session
            .sandbox()
            .dir(SandboxDir::Config)
            .join("kokewm/config.toml");
        fs::write(&config, EFFECTS).expect("kokewm's configuration");
        let stats = artifacts.path("stats.log");
        let mut args = vec![
            "--backend",
            "headless",
            "--outputs",
            OUTPUTS,
            "--stats",
            stats.to_str().expect("a UTF-8 artifact path"),
        ];
        if let Some(state) = state {
            args.extend(["--state-dir", state.to_str().expect("a UTF-8 path")]);
        }
        let launch = Launch {
            watchdog: longest,
            wire_log: false,
            commit_trace: false,
            validation: "off",
            ..Launch::default()
        };
        let kokewm = Kokewm::start(&session, artifacts, &args, launch);
        let load = Load::start(&kokewm);
        Self {
            artifacts,
            session,
            kokewm,
            load,
        }
    }

    /// Runs the load for `length`, a tick due every [`TICK`] and a capture of DP-2 every
    /// [`CAPTURE_EVERY`] (a child the ticks do not wait for); returns the span of kokewm's
    /// clock it ran in (ns), the test client's pace and what the phase did, which it also adds
    /// to the artifact `client-ticks.txt`.
    #[expect(
        clippy::disallowed_methods,
        reason = "the load runs for a length of wall time; nothing is injected into kokewm"
    )]
    fn load_for(&mut self, length: Duration) -> PhaseRun {
        let from = monotonic_ns();
        let began = Instant::now();
        let mut pace = TickPace::default();
        let mut captures = Captures::new(began);
        let counted = self.load.done;
        let mut due = began;
        while began.elapsed() < length {
            let start = Instant::now();
            self.load.tick();
            captures.poll(self, start);
            let ended = Instant::now();
            due = pace.next(due, ended, ended - start);
            std::thread::sleep(due.saturating_duration_since(ended));
        }
        let captured = captures.finish();
        let span = (from, monotonic_ns());
        let done = LoadDone {
            ticks: pace.ticks,
            captures: captured.done,
            ..self.load.done.since(&counted)
        };
        let mut kept =
            fs::read_to_string(self.artifacts.path("client-ticks.txt")).unwrap_or_default();
        kept.push_str(&format!(
            "{pace}; {done:?}, {} captures skipped\n",
            captured.skipped
        ));
        self.artifacts.write("client-ticks.txt", kept);
        PhaseRun { span, pace, done }
    }

    /// grim, to capture DP-2 into the artifact `name`.
    fn grim(&self, name: &str) -> std::process::Command {
        let mut command = self.session.command(std::ffi::OsStr::new("grim"));
        command.env("WAYLAND_DISPLAY", self.kokewm.socket()).args([
            "-t",
            "ppm",
            "-o",
            DP2,
            &self.artifacts.path(name).to_string_lossy(),
        ]);
        command
    }

    /// grim's capture of DP-2 into the artifact `name`, waited for.
    fn capture(&self, name: &str) {
        let out = output_within(&mut self.grim(name), GRIM_TIMEOUT)
            .unwrap_or_else(|e| panic!("grim: {e}"));
        assert!(out.status.success(), "grim failed ({})", out.status);
    }

    /// grim's capture of DP-2, kept as the artifact `name`.
    fn screen(&self, name: &str) -> RgbImage {
        self.capture(name);
        let bytes = fs::read(self.artifacts.path(name)).expect("grim's capture");
        RgbImage::from_ppm(&bytes).unwrap_or_else(|e| panic!("grim's capture {name}: {e}"))
    }

    /// Writes kokewm's configuration and has it read again.
    fn set_config(&self, text: &str) {
        let config = self
            .session
            .sandbox()
            .dir(SandboxDir::Config)
            .join("kokewm/config.toml");
        fs::write(&config, text).expect("kokewm's configuration");
        let response = ask(&self.session, &self.kokewm, &Request::ConfigReload);
        assert!(
            matches!(response, Response::Ok(_)),
            "the reload: {response:?}"
        );
    }

    /// Each census kind's count now.
    fn census(&self) -> std::collections::BTreeMap<String, u64> {
        let Response::Ok(payload) = ask(&self.session, &self.kokewm, &Request::DebugCensus) else {
            panic!("the census was refused");
        };
        reply::decode::<reply::Census>(payload)
            .expect("the census")
            .kinds
            .into_iter()
            .map(|k| (k.name, k.count))
            .collect()
    }

    /// Ends the load and kokewm (SIGTERM, exit 0 without a failed exit check), and returns
    /// the frame lines.
    fn end(mut self) -> Vec<TtyFrameLine> {
        self.load.close_all();
        drop(self.load);
        self.kokewm.signal(Signal::SIGTERM);
        self.kokewm.expect_exit(0, EXIT_TIMEOUT);
        let failures = self.kokewm.exit_check_failures();
        assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
        let text = fs::read_to_string(self.artifacts.path("stats.log")).expect("the stats");
        stats_log::parse_tty(&text).unwrap_or_else(|e| panic!("{e}"))
    }
}

/// CLOCK_MONOTONIC in ns: kokewm's clock, which its frame lines' times are of.
fn monotonic_ns() -> u64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    u64::try_from(t.tv_sec).expect("a time after boot") * 1_000_000_000
        + u64::try_from(t.tv_nsec).expect("nanoseconds")
}

/// What a phase of `length` is planned to do: a tick every [`TICK`], and a capture every
/// [`CAPTURE_EVERY`], each from the phase's start ([`Captures`]).
fn load_plan(length: Duration) -> LoadPlan {
    let every = |period: Duration| {
        u64::try_from(length.as_nanos().div_ceil(period.as_nanos())).expect("a count")
    };
    LoadPlan {
        ticks: every(TICK),
        captures: every(CAPTURE_EVERY),
    }
}

/// A phase of the load as it ran: the span of kokewm's clock (ns), the test client's pace,
/// and what the load did.
struct PhaseRun {
    span: (u64, u64),
    pace: TickPace,
    done: LoadDone,
}

/// grim's captures of DP-2 under the load, every [`CAPTURE_EVERY`] of wall time from the
/// phase's start, each a child the ticks look at but do not wait for (the load's capture is
/// kept as the artifact `dp2.ppm` only while it is the latest).
struct Captures {
    next: Instant,
    running: Option<(Child, Instant)>,
    done: u64,
    skipped: u64,
}

/// What the captures of a phase did.
struct Captured {
    done: u64,
    skipped: u64,
}

impl Captures {
    fn new(began: Instant) -> Self {
        Self {
            next: began,
            running: None,
            done: 0,
            skipped: 0,
        }
    }

    /// At `now`: counts the running capture once it ended (a failed one fails the run), and
    /// starts the next when it is due (skipped while one still runs).
    fn poll(&mut self, run: &Run<'_>, now: Instant) {
        self.reap(false);
        if !self.due(now) {
            return;
        }
        let child = run
            .grim("dp2.ppm")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("grim: {e}"));
        self.running = Some((child, now));
    }

    /// Whether a capture is to start at `now`: one is due (and the next then scheduled), and
    /// none still runs (one due while one runs is skipped, and counted).
    fn due(&mut self, now: Instant) -> bool {
        if now < self.next {
            return false;
        }
        while self.next <= now {
            self.next += CAPTURE_EVERY;
        }
        if self.running.is_some() {
            self.skipped += 1;
            return false;
        }
        true
    }

    /// Waits for the running capture, if any, and returns what the phase's captures did.
    fn finish(mut self) -> Captured {
        self.reap(true);
        Captured {
            done: self.done,
            skipped: self.skipped,
        }
    }

    /// Counts the running capture if it ended (waiting for it if `wait`); one that runs past
    /// [`GRIM_TIMEOUT`] is killed and fails the run.
    fn reap(&mut self, wait: bool) {
        let Some((child, started)) = &mut self.running else {
            return;
        };
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    assert!(status.success(), "grim failed ({status})");
                    self.done += 1;
                    self.running = None;
                    return;
                }
                Ok(None) if started.elapsed() > GRIM_TIMEOUT => {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("grim did not end within {GRIM_TIMEOUT:?}");
                }
                Ok(None) if wait => std::thread::sleep(Duration::from_millis(5)),
                Ok(None) => return,
                Err(e) => panic!("grim: {e}"),
            }
        }
    }
}

/// The load's clients (see the module documentation).
struct Load {
    video: TestClient,
    video_window: ClientToplevel,
    /// The video's buffer, whole (`[0, 0, width, height]`): its configure's size.
    video_frame: [i32; 4],
    churn: TestClient,
    /// The churn's windows and when they are minimized and closed.
    plan: ChurnPlan<ClientToplevel>,
    /// What the load did so far, over the phases (the captures and the ticks apart).
    done: LoadDone,
}

impl Load {
    fn start(kokewm: &Kokewm) -> Self {
        let mut video = kokewm.connect();
        video.roundtrip_blocking().expect("the outputs");
        let video_window = video
            .create_toplevel_without_commit()
            .expect("the video's window");
        video
            .set_fullscreen_on(video_window, DP2)
            .expect("fullscreen on DP-2");
        video.commit(video_window).expect("the initial commit");
        while !video.is_configured(video_window) {
            video.roundtrip_blocking().expect("a round trip");
        }
        let configure = video
            .last_configure(video_window)
            .expect("the video's configure");
        let (width, height) = configure.size;
        assert!(
            configure.fullscreen && width > 0 && height > 0,
            "the video is told to cover DP-2: {configure:?}"
        );
        video
            .ack_configure_and_attach_shm(video_window, ShmContents::White { width, height })
            .expect("the video's first frame");
        Self {
            video,
            video_window,
            video_frame: [0, 0, width, height],
            churn: kokewm.connect(),
            plan: ChurnPlan::new(),
            done: LoadDone::default(),
        }
    }

    /// The load's next tick (returned): the video's next frame, and the churn's
    /// ([`ChurnPlan`]).
    fn tick(&mut self) -> u64 {
        let churn = &mut self.churn;
        let opened = &mut self.done.opened;
        let due = self.plan.advance(|| {
            *opened += 1;
            churn.create_toplevel().expect("a window")
        });
        let pixel = VIDEO_PIXELS[usize::from(due.tick % 2 == 1)];
        self.video
            .fill(self.video_window, pixel, self.video_frame)
            .expect("the video's next frame");
        self.done.video_frames += 1;
        self.done.minimized += due.minimize.len() as u64;
        self.done.closed += due.close.len() as u64;
        for window in self.plan.windows() {
            if churn.is_configured(window) && churn.shm_buffer(window).is_none() {
                churn
                    .ack_configure_and_attach_shm(
                        window,
                        ShmContents::White {
                            width: 400,
                            height: 300,
                        },
                    )
                    .expect("the window's buffer");
            }
        }
        for window in due.minimize {
            churn.set_minimized(window).expect("minimized");
        }
        for window in due.close {
            close(churn, window);
        }
        self.video
            .roundtrip_blocking()
            .expect("the video's round trip");
        self.churn
            .roundtrip_blocking()
            .expect("the churn's round trip");
        due.tick
    }

    /// Closes the churn's windows (the soak's quiet; the end).
    fn close_all(&mut self) {
        for window in self.plan.close_all() {
            close(&mut self.churn, window);
        }
        self.churn
            .roundtrip_blocking()
            .expect("the churn's round trip");
    }
}

/// Closes `window` as a client does: unmapped, then destroyed with its surface and buffer, so
/// that hours of churn leave nothing behind in the client or in kokewm.
fn close(churn: &mut TestClient, window: ClientToplevel) {
    churn.unmap(window).expect("unmapped");
    churn.destroy_toplevel(window).expect("destroyed");
}

/// The churn's schedule over the load's ticks, which it counts on across the phases of a run
/// (a window open at the end of one is minimized and closed at its times in the next): a
/// window opens every 31 ticks (500 ms) and closes 62 ticks (a second) later, but the one of
/// each 125 ticks (2 s) that opens first, which is minimized after 62 ticks and closes after
/// 125.
struct ChurnPlan<W> {
    next_tick: u64,
    open: Vec<Churned<W>>,
}

/// A window of the churn, with the tick it opened at and whether it is minimized before it
/// closes.
struct Churned<W> {
    window: W,
    opened: u64,
    minimized: bool,
}

/// A tick of the churn, and the windows to minimize and to close at it.
#[derive(Debug, PartialEq, Eq)]
struct ChurnDue<W> {
    tick: u64,
    minimize: Vec<W>,
    close: Vec<W>,
}

impl<W: Copy> ChurnPlan<W> {
    fn new() -> Self {
        Self {
            next_tick: 0,
            open: Vec::new(),
        }
    }

    /// The churn's next tick: the open windows whose time to be minimized or closed it is
    /// (the closed ones are forgotten); a window opens through `open` when it is time for
    /// one.
    fn advance(&mut self, open: impl FnOnce() -> W) -> ChurnDue<W> {
        let tick = self.next_tick;
        self.next_tick += 1;
        let mut due = ChurnDue {
            tick,
            minimize: Vec::new(),
            close: Vec::new(),
        };
        self.open.retain(|churned| {
            let age = tick - churned.opened;
            if churned.minimized && age == 62 {
                due.minimize.push(churned.window);
            }
            let closes_at = if churned.minimized { 125 } else { 62 };
            if age >= closes_at {
                due.close.push(churned.window);
                return false;
            }
            true
        });
        if tick.is_multiple_of(31) {
            self.open.push(Churned {
                window: open(),
                opened: tick,
                minimized: tick % 125 < 31,
            });
        }
        due
    }

    /// The open windows.
    fn windows(&self) -> impl Iterator<Item = W> + '_ {
        self.open.iter().map(|churned| churned.window)
    }

    /// Forgets the open windows, and returns them to be closed.
    fn close_all(&mut self) -> Vec<W> {
        self.open.drain(..).map(|churned| churned.window).collect()
    }
}

/// The test client's pace: a tick due every [`TICK`] of wall time, and how far it fell
/// behind.
#[derive(Debug, Default)]
struct TickPace {
    ticks: u64,
    /// Ticks that ended after the next one was due.
    late: u64,
    work: Duration,
    longest: Duration,
}

impl TickPace {
    /// After a tick that was due at `due`, ended at `ended` and took `work`: when the next
    /// one is due. A tick that ends after that is late, and the next begins at once, the pace
    /// counted from it (the load does not burst to catch up).
    fn next(&mut self, due: Instant, ended: Instant, work: Duration) -> Instant {
        self.ticks += 1;
        self.work += work;
        self.longest = self.longest.max(work);
        let next = due + TICK;
        if ended > next {
            self.late += 1;
            ended
        } else {
            next
        }
    }
}

impl std::fmt::Display for TickPace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mean = self
            .work
            .checked_div(u32::try_from(self.ticks).unwrap_or(u32::MAX))
            .unwrap_or_default();
        write!(
            f,
            "{} ticks, {} late, the longest {:?}, {:?} on average",
            self.ticks, self.late, self.longest, mean
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the churn did to a window, and at which of the load's ticks (counted on from the
    /// first phase's first).
    #[derive(Debug, PartialEq, Eq)]
    enum Done {
        Opened(u64),
        Minimized(u64),
        Closed(u64),
    }

    /// Runs a phase of `ticks` ticks of the load, as `Run::load_for` does, and notes what the
    /// churn did to each window (a window is its index in `done`).
    fn phase(plan: &mut ChurnPlan<usize>, ticks: u64, at: &mut u64, done: &mut Vec<Vec<Done>>) {
        for _ in 0..ticks {
            let due = plan.advance(|| {
                done.push(vec![Done::Opened(*at)]);
                done.len() - 1
            });
            for window in due.minimize {
                done[window].push(Done::Minimized(*at));
            }
            for window in due.close {
                done[window].push(Done::Closed(*at));
            }
            assert_eq!(due.tick, *at, "the ticks count on");
            *at += 1;
        }
    }

    /// CP-M4-4's R5-1: the load's second phase follows the first on the same kokewm without
    /// closing the churn's windows, so the windows open at the end of the first are minimized
    /// and closed at their times in the second (the ticks count on), and the churn goes on.
    #[test]
    fn the_churn_keeps_its_times_across_the_phases() {
        let mut plan = ChurnPlan::new();
        let (mut at, mut done) = (0, Vec::new());
        phase(&mut plan, 7010, &mut at, &mut done);
        let open: Vec<usize> = plan.windows().collect();
        assert!(!open.is_empty(), "windows are open at the end of the phase");
        phase(&mut plan, 7010, &mut at, &mut done);
        for (window, done) in done.iter().enumerate() {
            let Done::Opened(opened) = done[0] else {
                panic!("{window}: {done:?}");
            };
            let expected = if opened % 125 < 31 {
                vec![
                    Done::Opened(opened),
                    Done::Minimized(opened + 62),
                    Done::Closed(opened + 125),
                ]
            } else {
                vec![Done::Opened(opened), Done::Closed(opened + 62)]
            };
            if opened + 125 < at {
                assert_eq!(*done, expected, "window {window}");
            }
        }
        assert!(
            done.iter()
                .any(|d| d[0] == Done::Opened(7006) && d.contains(&Done::Closed(7131))),
            "the minimized window open at the phase's end closes in the next: {done:?}",
        );
        assert!(
            done.iter().any(|d| d[0] == Done::Opened(7037)),
            "the churn goes on in the next phase"
        );
    }

    /// CP-M4-R1 S3-4 (review): a phase that keeps its pace does all of its plan, captures
    /// included: the captures are due from the phase's start, every [`CAPTURE_EVERY`], so a
    /// short phase is no measurement only when it falls short, not by its length.
    #[test]
    #[expect(clippy::disallowed_methods, reason = "a base for the ticks' instants")]
    fn a_phase_at_its_pace_does_its_whole_plan() {
        for secs in [120, 30, 20, 4] {
            let phase = Duration::from_secs(secs);
            let plan = load_plan(phase);
            let t0 = Instant::now();
            let mut captures = Captures::new(t0);
            let (mut ticks, mut due) = (0, 0);
            let mut at = t0;
            while at - t0 < phase {
                ticks += 1;
                if captures.due(at) {
                    due += 1;
                }
                at += TICK;
            }
            assert_eq!(
                LoadPlan {
                    ticks,
                    captures: due
                },
                plan,
                "a phase of {secs} s"
            );
        }
    }

    /// A tick that ends before the next is due keeps the pace; one that ends after it is late,
    /// and the pace goes on from its end.
    #[test]
    #[expect(clippy::disallowed_methods, reason = "a base for the pace's instants")]
    fn the_pace_counts_the_late_ticks_and_does_not_burst() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut pace = TickPace::default();
        let due = pace.next(t0, t0 + ms(5), ms(5));
        assert_eq!(due, t0 + TICK);
        let due = pace.next(due, t0 + ms(40), ms(24));
        assert_eq!(due, t0 + ms(40), "late: the next begins at once");
        let due = pace.next(due, due + ms(1), ms(1));
        assert_eq!(due, t0 + ms(40) + TICK, "and the pace counts from it");
        assert_eq!((pace.ticks, pace.late, pace.longest), (3, 1, ms(24)));
        assert_eq!(
            pace.to_string(),
            "3 ticks, 1 late, the longest 24ms, 10ms on average"
        );
    }
}
