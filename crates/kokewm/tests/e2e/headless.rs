// SPDX-License-Identifier: GPL-3.0-or-later
//! kokewm's headless backend (m3-plan R2) without any host compositor: a session that is
//! only a sandbox ([`HeadlessSession`]), and kokewm in it with `--backend headless
//! --outputs …`, run with the validation layer fatal, the census check at exit and frame
//! statistics; grim capturing an output through ext-image-copy-capture (m3-plan C2); and a
//! hidden window captured at its own pace (m3-plan C3).

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use koke_ipc::{LineCodec, Request, Response, reply};
use kokewm_core::testkit::GpuSlot;
use kokewm_core::testkit::client::{CaptureFrameState, ShmContents};
use kokewm_core::testkit::sandbox::{Sandbox, SandboxDir};
use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::{Deadline, output_within, poll};
use crate::image::RgbImage;
use crate::kokewm::{Kokewm, Launch, Sandboxed};
use crate::pattern_window::{BACKGROUND, BUFFER, PatternWindow};
use crate::stats_log::{self, Outcome, TtyFrameLine};
use crate::sway::{kill_session_processes, new_sandbox, take_e2e_lock};

/// How long kokewm may take to exit once asked to.
const EXIT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long foot may take to start and make its window.
const FOOT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long kokewm may take to answer over its IPC socket.
const IPC_TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);
/// The outputs of the smoke: a 60 Hz one, and one at 30 Hz and scale 1.5 right of it.
const OUTPUTS: &str = "1920x1080@60,1280x720@30:1.5";
/// The time between two vblanks of `HEADLESS-1` (60 Hz, to the nanosecond as kokewm takes it).
const REFRESH_60_NS: u64 = 1_000_000_000_000 / 60_000;
/// The pattern window's frames the smoke waits for.
const FRAMES: usize = 30;

/// A session without a display host: the sandbox (HOME and the XDG base directories under
/// `target/e2e-rt/`, kokewm's configuration of the e2e), the e2e lock and a GPU slot. Its
/// processes get a cleared environment, without a Wayland display. Dropping it kills what
/// is left of the processes started in it and removes the sandbox.
#[derive(Debug)]
pub(crate) struct HeadlessSession {
    runtime_dir: PathBuf,
    sandbox: Sandbox,
    _gpu: GpuSlot,
    _e2e_lock: File,
}

impl HeadlessSession {
    /// The session's sandbox (its daemons start in it).
    pub(crate) fn sandbox(&self) -> &Sandbox {
        &self.sandbox
    }

    /// Takes `$KOKEWM_LOCK_DIR/e2e.lock` and a GPU slot, and creates the sandbox.
    ///
    /// # Panics
    /// If `KOKEWM_LOCK_DIR` is unset (run e2e through `scripts/check-gpu.sh`), or a lock stays
    /// taken for 10 minutes.
    pub(crate) fn start() -> Self {
        let e2e_lock = take_e2e_lock();
        let gpu = GpuSlot::acquire();
        let sandbox = new_sandbox();
        Self {
            runtime_dir: sandbox.dir(SandboxDir::Runtime),
            sandbox,
            _gpu: gpu,
            _e2e_lock: e2e_lock,
        }
    }
}

impl Sandboxed for HeadlessSession {
    fn command(&self, program: &OsStr) -> Command {
        let mut command = self.sandbox.command(program);
        command.stdin(Stdio::null());
        command
    }

    fn runtime_dir(&self) -> &Path {
        &self.runtime_dir
    }

    fn assert_in_sandbox(&self, command: &Command) {
        if let Err(e) = self.sandbox.check(command) {
            panic!("{e}");
        }
        assert!(
            command
                .get_envs()
                .all(|(name, _)| name != "WAYLAND_DISPLAY" && name != "WAYLAND_SOCKET"),
            "a headless session has no Wayland display to connect to"
        );
    }
}

impl Drop for HeadlessSession {
    fn drop(&mut self) {
        // What runs in groups of its own: kokewm's clients when kokewm could not end them.
        kill_session_processes(self.sandbox.root());
    }
}

/// kokewm's answer to `request` over its IPC socket in `session`, as kokectl asks.
pub(crate) fn ask(session: &impl Sandboxed, kokewm: &Kokewm, request: &Request) -> Response {
    exchange(session, kokewm, request)
        .unwrap_or_else(|e| panic!("{request:?} over kokewm's IPC: {e}"))
}

fn exchange(session: &impl Sandboxed, kokewm: &Kokewm, request: &Request) -> io::Result<Response> {
    let path = koke_ipc::address::socket_path(
        Some(session.runtime_dir().as_os_str()),
        kokewm.socket().as_ref(),
    )
    .map_err(io::Error::other)?;
    let mut stream = UnixStream::connect(&path)?;
    stream.set_read_timeout(Some(IPC_TIMEOUT))?;
    let line = LineCodec::default()
        .encode(request)
        .expect("the request is encoded");
    stream.write_all(&line)?;
    let mut answer = LineCodec::default();
    let mut buffer = [0; 4096];
    loop {
        if let Some(response) = answer
            .next_value::<Response>()
            .expect("kokewm's answer is a response")
        {
            return Ok(response);
        }
        let n = stream.read(&mut buffer)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        answer.push(&buffer[..n]);
    }
}

/// The live count of the census kind `name`, over IPC.
pub(crate) fn census_count(session: &impl Sandboxed, kokewm: &Kokewm, name: &str) -> u64 {
    census(session, kokewm).get(name).copied().unwrap_or(0)
}

/// kokewm's census over IPC, as `kokectl debug census` asks for it: the count of each kind
/// with live resources.
pub(crate) fn census(
    session: &impl Sandboxed,
    kokewm: &Kokewm,
) -> std::collections::BTreeMap<String, u64> {
    let response = ask(session, kokewm, &Request::DebugCensus);
    let Response::Ok(payload) = response else {
        panic!("the census was refused: {response:?}");
    };
    reply::decode::<reply::Census>(payload)
        .expect("a census")
        .kinds
        .into_iter()
        .map(|kind| (kind.name, kind.count))
        .collect()
}

/// The smoke of the headless backend: kokewm starts without sway, with two offscreen outputs
/// as `--outputs` asks (kokectl's `outputs`), serves a test client's window and foot, paces
/// the window's frames by the vblanks of `HEADLESS-1`'s 60 Hz grid (the stats' flips are
/// whole refreshes apart), and exits with 0 on SIGTERM without a failed exit check.
///
/// foot (a `--run` client) waits for the window's frames to end before it starts: its
/// window, mapped over the test's, would hide the frames the stats count.
#[test]
fn headless_serves_clients_on_its_outputs_without_a_host() {
    let artifacts = Artifacts::new("headless_serves_clients_on_its_outputs_without_a_host");
    let session = HeadlessSession::start();
    let stats = artifacts.path("stats.log");
    let start_foot = artifacts.path("start-foot");
    let foot = format!(
        "while [ ! -e '{}' ]; do sleep 0.05; done; exec foot --config=/dev/null sleep 600 >'{}' 2>&1",
        start_foot.display(),
        artifacts.path("foot.log").display()
    );
    let args = [
        "--backend",
        "headless",
        "--outputs",
        OUTPUTS,
        "--validation",
        "fatal",
        "--census-check",
        "--stats",
        stats.to_str().expect("a UTF-8 artifact path"),
        "--run",
        &foot,
    ];
    let launch = Launch {
        wire_log: false,
        commit_trace: false,
        ..Launch::default()
    };
    let mut kokewm = Kokewm::start(&session, &artifacts, &args, launch);

    let response = ask(&session, &kokewm, &Request::Outputs);
    let Response::Ok(payload) = response else {
        panic!("the outputs were refused: {response:?}");
    };
    let outputs: Vec<_> = reply::decode::<reply::Outputs>(payload)
        .expect("the outputs")
        .outputs
        .into_iter()
        .map(|o| {
            let m = o.mode;
            (
                o.name,
                (m.width, m.height, m.refresh_mhz),
                o.scale,
                (o.x, o.y),
            )
        })
        .collect();
    assert_eq!(
        outputs,
        [
            (
                "HEADLESS-1".to_owned(),
                (1920, 1080, Some(60_000)),
                1.0,
                (0, 0)
            ),
            (
                "HEADLESS-2".to_owned(),
                (1280, 720, Some(30_000)),
                1.5,
                (1920, 0)
            ),
        ]
    );

    let mut window = PatternWindow::open(&kokewm, 1);
    for _ in 0..FRAMES {
        window.commit_again();
        window.wait_for_frame();
    }
    File::create(&start_foot).expect("foot's start");
    let foot_mapped = poll(FOOT_TIMEOUT, POLL, || {
        (census_count(&session, &kokewm, "toplevels") >= 2).then_some(())
    });
    assert!(foot_mapped.is_some(), "foot made no window");

    drop(window);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");

    let text = std::fs::read_to_string(&stats).expect("the stats");
    let lines = stats_log::parse_tty(&text).unwrap_or_else(|e| panic!("{e}"));
    let flips = flips_of(&lines, "HEADLESS-1");
    assert!(
        flips.len() > FRAMES,
        "HEADLESS-1 flipped {} frames, fewer than the window's {FRAMES}",
        flips.len()
    );
    for pair in flips.windows(2) {
        let [(t0, seq0), (t1, seq1)] = [pair[0], pair[1]];
        assert!(seq1 > seq0, "the vblanks of the flips grow: {pair:?}");
        assert_eq!(
            t1 - t0,
            (seq1 - seq0) * REFRESH_60_NS,
            "flips at the vblanks of the grid: {pair:?}"
        );
    }
    assert!(
        !flips_of(&lines, "HEADLESS-2").is_empty(),
        "HEADLESS-2 flipped its first frame"
    );
}

/// The flips of `output`'s submitted frames in the stats: each its vblank's time and
/// sequence number.
fn flips_of(lines: &[TtyFrameLine], output: &str) -> Vec<(u64, u64)> {
    lines
        .iter()
        .filter(|l| l.output.as_deref() == Some(output) && l.frame.outcome == Outcome::Submitted)
        .filter_map(|l| Some((l.frame.t_frame_done?, u64::from(l.flip.vblank_seq?))))
        .collect()
}

/// How long grim may take to capture an output.
const GRIM_TIMEOUT: Duration = Duration::from_secs(20);

/// grim's capture of `output` of `kokewm` (no cursor), as a PPM: grim is a client of kokewm
/// in the session's sandbox.
pub(crate) fn grim(
    session: &HeadlessSession,
    kokewm: &Kokewm,
    artifacts: &Artifacts,
    name: &str,
) -> RgbImage {
    let mut command = session.command(OsStr::new("grim"));
    command
        .env("WAYLAND_DISPLAY", kokewm.socket())
        .args(["-t", "ppm", "-o", "HEADLESS-1", "-"]);
    let out = output_within(&mut command, GRIM_TIMEOUT).unwrap_or_else(|e| panic!("grim: {e}"));
    assert!(
        out.status.success(),
        "grim failed ({}): {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::write(artifacts.path(name), &out.stdout).expect("the capture is kept");
    RgbImage::from_ppm(&out.stdout).unwrap_or_else(|e| panic!("grim's capture: {e}"))
}

/// Whether `screen` shows `picture` exactly, and nothing else (the background around it).
fn shows_only(screen: &RgbImage, picture: &RgbImage) -> Result<(), String> {
    let drawn = screen
        .bounding_box(BACKGROUND)
        .ok_or("the capture is all background")?;
    if (drawn.w, drawn.h) != (picture.width(), picture.height()) {
        return Err(format!(
            "the drawn part is {drawn:?}, not the window's {BUFFER:?}"
        ));
    }
    let diff = screen.diff_at(picture, (drawn.x, drawn.y));
    if diff.is_exact() {
        Ok(())
    } else {
        Err(format!("at {drawn:?}: {diff:?}"))
    }
}

/// m3-plan C2 (ADR-010; R2's capture e2e): grim captures `HEADLESS-1` through
/// ext-image-copy-capture into shm, and its picture is the pattern window, pixel for pixel,
/// on the background; after the window changes, a new capture shows the change. kokewm exits
/// with 0 without a failed exit check (its census of the capture sessions, frames, buffers
/// and readbacks back to zero).
#[test]
fn headless_capture() {
    let artifacts = Artifacts::new("headless_capture");
    let session = HeadlessSession::start();
    let args = [
        "--backend",
        "headless",
        "--outputs",
        "640x480@60",
        "--validation",
        "fatal",
        "--census-check",
    ];
    let launch = Launch {
        wire_log: false,
        commit_trace: false,
        ..Launch::default()
    };
    let mut kokewm = Kokewm::start(&session, &artifacts, &args, launch);
    let mut window = PatternWindow::open(&kokewm, 1);
    window.wait_for_frame();

    let first = grim(&session, &kokewm, &artifacts, "first.ppm");
    assert_eq!((first.width(), first.height()), (640, 480));
    if let Err(e) = shows_only(&first, &window.picture()) {
        panic!("the first capture: {e}");
    }

    window.damage_corner();
    window.wait_for_frame();
    let second = grim(&session, &kokewm, &artifacts, "second.ppm");
    if let Err(e) = shows_only(&second, &window.picture()) {
        panic!("the capture after the change: {e}");
    }
    assert_eq!(census_count(&session, &kokewm, "capture.frames"), 0);

    drop(window);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}

/// How long `headless_capture_toplevel` measures the window's commits and the captures.
const MEASURED: Duration = Duration::from_secs(2);
/// How long the window and the capture run before they are measured.
const WARM_UP: Duration = Duration::from_millis(500);

/// The first pixel of a frame of the stamped window: its number in the color bytes (B, G,
/// R), opaque.
fn stamp_of(n: u32) -> [u8; 4] {
    let [b, g, r, _] = n.to_le_bytes();
    [b, g, r, 255]
}

/// The number a stamped frame's first pixel shows.
fn stamp_number(pixel: &[u8]) -> u32 {
    u32::from_le_bytes([pixel[0], pixel[1], pixel[2], 0])
}

/// m3-plan C3's e2e (`nested_capture_toplevel` of the plan, on the headless backend: no host
/// is needed) and C4: a window that no output shows (minimized: no policy runs here to put
/// it on another workspace; both hide it the same way) is captured through
/// ext-image-copy-capture by another client that asks for each next frame as soon as one is
/// ready, while the window draws a new frame (its number in its first pixel) at each frame
/// callback. The capture's clock answers the window at 60 Hz: it commits at least 55 times a
/// second, and each capture shows the frame after the one before (no number is skipped),
/// none failing. `kokectl debug capture` lists the session with this process's pid and its
/// delivered frames, no title. kokewm exits with 0 without a failed exit check (the
/// census of the sessions, frames and offscreens back to zero).
#[test]
fn headless_capture_toplevel() {
    let artifacts = Artifacts::new("headless_capture_toplevel");
    let session = HeadlessSession::start();
    let args = [
        "--backend",
        "headless",
        "--outputs",
        "640x480@60",
        "--validation",
        "fatal",
        "--census-check",
    ];
    let launch = Launch {
        wire_log: false,
        commit_trace: false,
        ..Launch::default()
    };
    let mut kokewm = Kokewm::start(&session, &artifacts, &args, launch);
    let mut app = kokewm.connect();
    let toplevel = app.create_toplevel().expect("a toplevel");
    app.set_title(toplevel, "a secret title")
        .expect("the title");
    let configured = poll(IPC_TIMEOUT, POLL, || {
        app.roundtrip_blocking().expect("the window's connection");
        app.is_configured(toplevel).then_some(())
    });
    assert!(configured.is_some(), "the window is not configured");
    let (width, height) = (64, 48);
    app.ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the window's buffer");
    app.set_minimized(toplevel).expect("the minimize request");
    app.roundtrip_blocking().expect("the window's connection");

    let mut grim = kokewm.connect();
    grim.bind_toplevel_list().expect("the toplevel list");
    let listed = poll(IPC_TIMEOUT, POLL, || {
        grim.roundtrip_blocking().expect("the capture's connection");
        (!grim.foreign_toplevels().is_empty()).then_some(())
    });
    assert!(listed.is_some(), "the toplevel list tells of no window");
    let capture = grim.capture_foreign_toplevel(0).expect("a capture session");
    let constrained = poll(IPC_TIMEOUT, POLL, || {
        grim.roundtrip_blocking().expect("the capture's connection");
        grim.capture_constraints(capture)
            .is_some_and(|c| c.dones > 0)
            .then_some(())
    });
    assert!(constrained.is_some(), "the session is told no buffers");
    assert_eq!(
        grim.capture_constraints(capture).and_then(|c| c.size),
        Some((64, 48))
    );

    let mut stamped = 0u32;
    app.stamp(toplevel, stamp_of(stamped)).expect("a frame");
    let mut done = app.frames_done(toplevel);
    let mut frame = grim
        .capture_frame(capture, width, height)
        .expect("a capture frame");
    let measured = Deadline::after(WARM_UP);
    let end = Deadline::after(WARM_UP + MEASURED);
    let mut commits = 0u32;
    let mut captured: Vec<u32> = Vec::new();
    let mut failed = 0;
    while !end.passed() {
        app.roundtrip_blocking().expect("the window's connection");
        if app.frames_done(toplevel) > done {
            done = app.frames_done(toplevel);
            stamped += 1;
            app.stamp(toplevel, stamp_of(stamped)).expect("a frame");
            if measured.passed() {
                commits += 1;
            }
        }
        grim.roundtrip_blocking().expect("the capture's connection");
        match grim.capture_frame_state(frame) {
            Some(CaptureFrameState::Pending) | None => continue,
            Some(CaptureFrameState::Ready) => {
                let pixels = grim.capture_frame_pixels(frame).expect("the buffer");
                if measured.passed() {
                    captured.push(stamp_number(&pixels[..4]));
                }
            }
            Some(CaptureFrameState::Failed(reason)) => {
                eprintln!("a capture frame failed: reason {reason}");
                failed += 1;
            }
        }
        grim.destroy_capture_frame(frame);
        frame = grim
            .capture_frame(capture, width, height)
            .expect("a capture frame");
    }
    let rate = f64::from(commits) / MEASURED.as_secs_f64();
    let gaps: Vec<(u32, u32)> = captured
        .windows(2)
        .filter(|w| w[1] != w[0] + 1)
        .map(|w| (w[0], w[1]))
        .collect();
    std::fs::write(
        artifacts.path("captured.txt"),
        format!("commits/s {rate}\nfailed {failed}\ncaptured {captured:?}\n"),
    )
    .expect("the record is kept");
    assert!(rate >= 55.0, "the window commits {rate} times a second");
    assert_eq!(failed, 0, "failed capture frames");
    assert!(
        captured.len() as f64 >= 55.0 * MEASURED.as_secs_f64(),
        "{} captures in {MEASURED:?}",
        captured.len()
    );
    assert_eq!(gaps, [], "frames the captures skipped");

    let response = ask(&session, &kokewm, &Request::DebugCapture);
    let Response::Ok(payload) = response else {
        panic!("debug capture was refused: {response:?}");
    };
    assert!(!payload.to_string().contains("secret"), "{payload}");
    let listed = reply::decode::<reply::Captures>(payload).expect("the capture sessions");
    let [listed] = &listed.sessions[..] else {
        panic!("one session: {listed:?}");
    };
    assert_eq!(
        (listed.source.as_str(), listed.sink.as_str(), listed.pid),
        ("toplevel", "image-copy", Some(std::process::id()))
    );
    assert!(listed.frames as usize >= captured.len(), "{listed:?}");

    grim.destroy_capture_frame(frame);
    grim.destroy_capture(capture);
    grim.roundtrip_blocking().expect("the capture's connection");
    drop(grim);
    drop(app);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}
