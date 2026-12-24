// SPDX-License-Identifier: GPL-3.0-or-later
//! `kokectl screenshot window` on a headless kokewm (judgment-log 149, plan S4), the kokectl of
//! `KOKEWM_E2E_KOKECTL` (which check-gpu.sh builds): a window with kokeWM's emergency frame
//! (no policy host in the sandbox) on an output of scale 1.5, beside one of scale 2, is shot
//! with its frame alone (`--no-shadow`: the frame at 1.5, its translucent fill written
//! straight, its white title drawn, the client white and opaque), then with the frame's
//! shadow (reaching as far as its blur does on every side, further below, transparent
//! corners, only its faint tail at the picture's edges, translucent pixels beside the frame),
//! and to the standard output (the same bytes); a window of no identifier exits 1 and writes
//! nothing; kokeWM's spool holds nothing afterwards, and its log names the window by its
//! identifier alone (judgment-log 149.11: the review's margins, edges and title added).

use std::ffi::OsStr;
use std::fs;
use std::process::Output;
use std::time::Duration;

use koke_ipc::reply::{self, UiInsets};
use koke_ipc::{Request, Response};
use kokewm_core::testkit::client::DecorationMode;
use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::{output_within, poll};
use crate::headless::{HeadlessSession, ask};
use crate::input_client::InputClient;
use crate::kokewm::{Kokewm, Launch, Sandboxed};
use crate::nested_screenshot::read_rgba;

/// The variable that names the kokectl under test.
const KOKECTL_VAR: &str = "KOKEWM_E2E_KOKECTL";
/// The outputs: an unplaced window lands at the first one's top left (scale 1.5); the second,
/// right of it, is at 2, so the window's own output's scale is not the largest.
const OUTPUTS: &str = "960x720@60:1.5,640x480@60:2";
const SCALE: f64 = 1.5;
/// The window's buffer (logical px at scale 1.5).
const WINDOW: (i32, i32) = (200, 121);
/// kokeWM's emergency frame (`app::ui::emergency`): its insets, and its fill focused
/// (`#222222AA`), written straight.
const EMERGENCY: UiInsets = UiInsets {
    top: 28,
    right: 3,
    bottom: 3,
    left: 3,
};
const FILL: [u8; 4] = [0x22, 0x22, 0x22, 0xAA];
/// The run of white opaque pixels that makes a row the client's (its width is 300 px at 1.5).
const CLIENT_RUN: u32 = 100;
/// The emergency frame's shadow (`#00000070`, radius 60, 5 down: sigma 30 px and 7.5 px down
/// at 1.5) leaves an 8-bit alpha out to about 78 px beside the frame, 71 above and 86 below
/// (judgment-log 149.11): the least each margin is, uncut, with room for the rounding.
const SHADOW_BESIDE: u32 = 60;
const SHADOW_ABOVE: u32 = 50;
/// How much further below than above the shadow reaches at the least (about 15).
const SHADOW_LOWER: u32 = 10;
/// The bright pixels of the title's white glyphs in the frame's title bar at the least (its
/// ten or so glyphs at 30 px have hundreds).
const TITLE_PIXELS: usize = 40;
/// A title and an app_id that kokewm's log must not name.
const MARKER: &str = "kokewm-e2e-title-marker-5c1e";
const APP_ID: &str = "kokewm-e2e-app-id-marker-shot-5c1e";
const TIMEOUT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(50);
const EXIT_TIMEOUT: Duration = Duration::from_secs(20);

/// Runs kokectl with `args` against `kokewm` of `session`, in its sandbox.
fn kokectl(session: &HeadlessSession, kokewm: &Kokewm, args: &[&str]) -> Output {
    let Some(bin) = std::env::var_os(KOKECTL_VAR) else {
        panic!("{KOKECTL_VAR} is not set: run e2e through scripts/check-gpu.sh");
    };
    let mut command = session.command(&bin);
    command
        .args(args)
        .env("KOKEWM_SOCKET", ipc_socket(session, kokewm));
    session.assert_in_sandbox(&command);
    output_within(&mut command, TIMEOUT).unwrap_or_else(|e| panic!("kokectl {args:?}: {e}"))
}

/// kokewm's IPC socket in `session`.
fn ipc_socket(session: &HeadlessSession, kokewm: &Kokewm) -> std::path::PathBuf {
    koke_ipc::address::socket_path(
        Some(session.runtime_dir().as_os_str()),
        kokewm.socket().as_ref(),
    )
    .expect("the IPC socket's path")
}

/// kokectl's output of `args`, which must exit 0 and say nothing on the standard error.
fn done(session: &HeadlessSession, kokewm: &Kokewm, args: &[&str]) -> Vec<u8> {
    let output = kokectl(session, kokewm, args);
    assert_eq!(
        output.status.code(),
        Some(0),
        "kokectl {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "",
        "kokectl {args:?}: a dressed and ready picture is told nothing"
    );
    output.stdout
}

/// The payload of kokewm's answer to `request`.
fn payload(session: &HeadlessSession, kokewm: &Kokewm, request: &Request) -> koke_ipc::Value {
    match ask(session, kokewm, request) {
        Response::Ok(payload) => payload,
        refused => panic!("{request:?}: {refused:?}"),
    }
}

/// The identifier of the mapped toplevel of `app_id`.
fn identifier(session: &HeadlessSession, kokewm: &Kokewm, app_id: &str) -> Option<String> {
    let toplevels = payload(session, kokewm, &Request::DebugToplevels { focused: false });
    reply::decode::<reply::Toplevels>(toplevels)
        .expect("the toplevels")
        .toplevels
        .into_iter()
        .find(|t| t.app_id == app_id)
        .map(|t| t.id)
}

/// The RGBA of the picture's pixel `(x, y)`.
fn rgba((width, _, bytes): &(u32, u32, Vec<u8>), x: u32, y: u32) -> [u8; 4] {
    let at = ((y * width + x) * 4) as usize;
    bytes[at..at + 4].try_into().expect("a pixel")
}

/// The box `(x, y, w, h)` of the client: the white opaque pixels of the rows that hold a run
/// of at least [`CLIENT_RUN`] of them (the title's white glyphs hold none so long).
fn white_box(picture: &(u32, u32, Vec<u8>)) -> (u32, u32, u32, u32) {
    let (width, height, _) = *picture;
    let is_white = |x: u32, y: u32| rgba(picture, x, y) == [255; 4];
    let longest_run = |y: u32| {
        (0..width)
            .scan(0, |run, x| {
                *run = if is_white(x, y) { *run + 1 } else { 0 };
                Some(*run)
            })
            .max()
            .unwrap_or(0)
    };
    let white: Vec<(u32, u32)> = (0..height)
        .filter(|&y| longest_run(y) >= CLIENT_RUN)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .filter(|&(x, y)| is_white(x, y))
        .collect();
    let x0 = white.iter().map(|p| p.0).min().expect("white pixels");
    let y0 = white.iter().map(|p| p.1).min().expect("white pixels");
    let x1 = white.iter().map(|p| p.0).max().expect("white pixels");
    let y1 = white.iter().map(|p| p.1).max().expect("white pixels");
    (x0, y0, x1 - x0 + 1, y1 - y0 + 1)
}

/// Whether `value` is within `margin` of `expected`.
fn near(value: u8, expected: u8, margin: u8) -> bool {
    value.abs_diff(expected) <= margin
}

/// judgment-log 149 (T1, T2, T4, T9, T10; plan S4's e2e): the shots of a window with kokeWM's
/// emergency frame, with and without its shadow, to a file and to the standard output, and
/// of no window.
#[test]
fn headless_kokectl_screenshot_window() {
    let artifacts = Artifacts::new("headless_kokectl_screenshot_window");
    let session = HeadlessSession::start();
    let args = [
        "--backend",
        "headless",
        "--outputs",
        OUTPUTS,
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
    let mut client = InputClient::connect(&kokewm);
    client.map_with(WINDOW, |c, t| {
        c.decorate(t, Some(DecorationMode::Server))
            .expect("a decoration");
        c.set_app_id(t, APP_ID).expect("an app_id");
        c.set_title(t, MARKER).expect("a title");
    });
    let id = poll(TIMEOUT, POLL, || identifier(&session, &kokewm, APP_ID))
        .expect("the setup: kokewm lists the window");
    done(&session, &kokewm, &["toplevel", "activate", &id]);
    // No focused window yet is `not_found`: not yet.
    let focused = poll(TIMEOUT, POLL, || {
        let Response::Ok(focused) = ask(
            &session,
            &kokewm,
            &Request::DebugToplevels { focused: true },
        ) else {
            return None;
        };
        let focused = reply::decode::<reply::Toplevels>(focused).expect("the focused toplevel");
        (focused.toplevels.iter().map(|t| &t.id).collect::<Vec<_>>() == [&id]).then_some(())
    });
    assert!(focused.is_some(), "the setup: the window has the focus");
    let framed = poll(TIMEOUT, POLL, || {
        let ui = payload(
            &session,
            &kokewm,
            &Request::DebugUi {
                window: Some(id.as_str().into()),
                text_page: None,
            },
        );
        let ui = reply::decode::<reply::Ui>(ui).expect("the window's decoration");
        ui.windows
            .iter()
            .any(|w| w.id == id && w.shows == "emergency" && w.insets == EMERGENCY)
            .then_some(())
    });
    assert!(
        framed.is_some(),
        "the setup: the window shows kokeWM's emergency frame (no policy host)"
    );

    // The frame alone, at its own output's scale.
    let frame_file = artifacts.path("frame.png");
    let frame_arg = frame_file.to_str().expect("a UTF-8 path");
    let out = done(
        &session,
        &kokewm,
        &[
            "screenshot",
            "window",
            "--no-shadow",
            "--id",
            &id,
            "-o",
            frame_arg,
        ],
    );
    assert!(
        out.is_empty(),
        "nothing on the standard output with -o FILE"
    );
    let frame = read_rgba(&frame_file);
    let logical = (
        f64::from(WINDOW.0) + f64::from(EMERGENCY.left + EMERGENCY.right),
        f64::from(WINDOW.1) + f64::from(EMERGENCY.top + EMERGENCY.bottom),
    );
    for (side, logical) in [(frame.0, logical.0), (frame.1, logical.1)] {
        assert!(
            (f64::from(side) - logical * SCALE).abs() <= 2.0,
            "the frame at 1.5 ({logical} logical px): {side} px"
        );
    }
    let (w, h) = (frame.0, frame.1);
    for (x, y) in [(2, h / 2), (w - 3, h / 2), (w / 2, h - 3)] {
        let p = rgba(&frame, x, y);
        assert!(
            p.iter().zip(FILL).all(|(&c, f)| near(c, f, 2)),
            "the focused fill, straight, at ({x}, {y}): {p:?}"
        );
    }
    // The client starts below the title bar (28 logical px: 42 at 1.5).
    let top = EMERGENCY.top * 3 / 2;
    assert_eq!(
        rgba(&frame, w / 2, top + (h - top) / 2),
        [255; 4],
        "the client, white and opaque"
    );
    // The title (MARKER, white over the fill) is in the picture: its glyphs' bright pixels in
    // the title bar, written straight (the fill alone is 0x22).
    let bright = (0..top)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let [r, g, b, a] = rgba(&frame, x, y);
            r.min(g).min(b) >= 200 && a >= 200
        })
        .count();
    assert!(
        bright >= TITLE_PIXELS,
        "the title's white glyphs in the title bar: {bright} bright pixels"
    );

    // With the frame's shadow.
    let shadow_file = artifacts.path("shadow.png");
    let shadow_arg = shadow_file.to_str().expect("a UTF-8 path");
    done(
        &session,
        &kokewm,
        &["screenshot", "window", "--id", &id, "-o", shadow_arg],
    );
    let shadow = read_rgba(&shadow_file);
    let (fx, fy, fw, fh) = white_box(&frame);
    let (sx, sy, sw, sh) = white_box(&shadow);
    assert_eq!((fw, fh), (sw, sh), "the same client in both");
    let margin = |shadowed: u32, framed: u32| {
        shadowed
            .checked_sub(framed)
            .unwrap_or_else(|| panic!("the shadow's picture is smaller: {shadowed} < {framed}"))
    };
    let (left, above) = (margin(sx, fx), margin(sy, fy));
    let right = margin(margin(shadow.0, frame.0), left);
    let below = margin(margin(shadow.1, frame.1), above);
    assert!(
        left >= SHADOW_BESIDE && right >= SHADOW_BESIDE && above >= SHADOW_ABOVE,
        "the shadow as far as its blur reaches (about 78 px beside the frame, 71 above, 86 \
         below), not cut: left {left}, above {above}, right {right}, below {below}"
    );
    assert!(
        below >= above + SHADOW_LOWER,
        "the shadow 5 px down (7.5 at 1.5) reaches further below than above: above {above}, \
         below {below}"
    );
    let (sw, sh) = (shadow.0, shadow.1);
    let rows = (0..sw).flat_map(|x| [(x, 0), (x, sh - 1)]);
    let columns = (0..sh).flat_map(|y| [(0, y), (sw - 1, y)]);
    let edge = (rows.chain(columns))
        .map(|(x, y)| rgba(&shadow, x, y)[3])
        .max()
        .unwrap_or(0);
    assert!(
        edge <= 2,
        "only the shadow's faint tail at the picture's edges, never a cut: alpha {edge}"
    );
    for (x, y) in [(0, 0), (sw - 1, 0), (0, sh - 1), (sw - 1, sh - 1)] {
        assert_eq!(
            rgba(&shadow, x, y)[3],
            0,
            "a transparent corner at ({x}, {y})"
        );
    }
    let beside = rgba(&shadow, left - 1, above + frame.1 / 2);
    assert!(
        beside[3] > 0 && beside[3] < 255,
        "the shadow beside the frame is translucent: {beside:?}"
    );

    // To the standard output: the same picture.
    let piped = done(
        &session,
        &kokewm,
        &["screenshot", "window", "--id", &id, "-o", "-"],
    );
    assert_eq!(
        piped,
        fs::read(&shadow_file).expect("the shadow's file"),
        "the standard output has the file's bytes"
    );

    // No such window: nothing written.
    let none_file = artifacts.path("none.png");
    let none = kokectl(
        &session,
        &kokewm,
        &[
            "screenshot",
            "window",
            "--id",
            "00000000.999",
            "-o",
            none_file.to_str().expect("a UTF-8 path"),
        ],
    );
    assert_eq!(none.status.code(), Some(1), "{none:?}");
    assert!(!none_file.exists());

    let socket = ipc_socket(&session, &kokewm);
    let stem = socket
        .file_stem()
        .and_then(OsStr::to_str)
        .expect("the socket's name");
    let spool = socket.with_file_name(format!("{stem}-shots"));
    let left_over: Vec<_> = fs::read_dir(&spool)
        .expect("kokewm's spool")
        .map(|e| e.expect("an entry").file_name())
        .collect();
    assert!(left_over.is_empty(), "the spool holds {left_over:?}");
    let log = kokewm.log();
    assert!(log.contains("a window screenshot is asked") && log.contains(&id));
    assert!(!log.contains(MARKER), "a title in kokewm's log");
    assert!(!log.contains(APP_ID), "an app_id in kokewm's log");

    drop(client);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}
