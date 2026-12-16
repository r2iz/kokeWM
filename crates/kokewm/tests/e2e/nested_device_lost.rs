// SPDX-License-Identifier: GPL-3.0-or-later
//! The GPU device-loss recovery in a nested session (m3-plan Z2, ADR-021; the rebuild wave's
//! plan, C1–C3): kokewm launched with `--debug-allow-gpu-lost` takes `kokectl debug gpu-lost`
//! (`Request::DebugGpuLost`), rebuilds its Vulkan device in the process and goes on, its
//! clients connected; the flag selects the debug guard limits (3 losses within 2 s give up,
//! exit code 1). Without the flag the request is refused and nothing happens.
//!
//! The effects' GPU things (m4-plan 6.1, ADR-027 decision 14) go through a loss too:
//! `nested_effects_device_lost` injects one in the middle of each effect that holds its own,
//! seen running at the loss in kokewm's log (`effects at the loss`), and after each the census
//! is back to its baseline (m4-plan 2.1 の 5's ledger, `kokewm_core::testkit::ledger`).
//!
//! `nested_color_device_lost` (m5b-plan E2, 6.1's full tier) injects losses while a client
//! shows a PQ window and a window of an NV12 dmabuf: the new device imports the NV12 buffer
//! again, and the client is told nothing and keeps its buffer (4.10).
//!
//! The tests wait on kokewm's log marks of ADR-021 and the rebuild plan (section 3.2, step 8;
//! C1, C2): `gpu recovered n=<n>` after the n-th rebuild, and `gpu lost too often` at the
//! give-up. Between two losses they leave at least [`SPACING`], so that the debug window of
//! 2 s never holds three.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use koke_ipc::{ErrorCode, LineCodec, Request, Response, Value, reply};

use kokewm_core::testkit::YcbcrExport;
use kokewm_core::testkit::client::{
    BufferState, ClientToplevel, DmabufCreate, OutputColorEvent, ParamsRequest, SeatEvent,
    ShmContents, TestClient,
};
use kokewm_core::testkit::input_codes::{BTN_LEFT, KEY_E, KEY_ESC, KEY_LEFTMETA, KEY_RIGHT};
use kokewm_core::testkit::ledger::{Counts, Ledger};

use crate::artifacts::Artifacts;
use crate::commit_trace;
use crate::deadline::{Deadline, poll};
use crate::image::{Rect, RgbImage};
use crate::nested_ime::{COMMITTED, FOOT_TIMEOUT, Skk, SkkOptions, wait_for_lines};
use crate::nested_overview::{MARGIN, OVERVIEW_BACKGROUND};
use crate::nested_policy::{CsPolicy, CsSetup, WINDOW};
use crate::nested_session::{EXIT_TIMEOUT, Host, NestedSession};
use crate::screen;
use crate::sway::HostRenderer;

/// The flag that lets `debug gpu-lost` in.
pub(crate) const ALLOW: &str = "--debug-allow-gpu-lost";
/// How many losses the smoke injects.
const LOSSES: usize = 10;
/// The least time between two injections: the debug guard gives up at the third loss
/// within 2 s.
const SPACING: Duration = Duration::from_millis(1100);
/// How long a rebuild may take, to its log mark and the next frame on the host: the quiesce
/// waits 2 s at most, the first flip 10 s.
const RECOVER_TIMEOUT: Duration = Duration::from_secs(15);
/// How long the clients may take to show (gtk4-demo starts slowly).
const SHOW_TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);
/// swaybg's wallpaper, a layer surface that commits once and never again.
const WALLPAPER: &str = "#ff00ff";
const MAGENTA: [u8; 3] = [255, 0, 255];
const BLACK: [u8; 3] = [0, 0, 0];

/// The log mark of the `n`-th rebuild.
fn recovered_mark(n: usize) -> String {
    format!("gpu recovered n={n}")
}

/// The `timeline_from` of the `n`-th rebuild's mark in `log` (the last point of the lost
/// device: the frames of the new one come after it), once the mark is there.
fn rebuilt_from(log: &str, n: usize) -> Option<u64> {
    let mark = recovered_mark(n);
    log.lines().find_map(|l| {
        let (_, rest) = l.split_once(&mark)?;
        if !rest.is_empty() && !rest.starts_with(' ') {
            return None;
        }
        rest.split_whitespace()
            .find_map(|pair| pair.strip_prefix("timeline_from=")?.parse().ok())
    })
}

/// The give-up's log mark.
const TOO_OFTEN: &str = "gpu lost too often";

/// kokewm's answer to `request` over its IPC socket, as kokectl asks.
fn ask(s: &NestedSession, request: &Request) -> Response {
    exchange(s, request).unwrap_or_else(|e| panic!("{request:?} over kokewm's IPC: {e}"))
}

/// kokewm's answer to `request`, or the error of a socket kokewm does not answer on: it is
/// not there, or it closed the connection before answering.
fn exchange(s: &NestedSession, request: &Request) -> io::Result<Response> {
    let path = koke_ipc::address::socket_path(
        Some(s.sway.runtime_dir().as_os_str()),
        s.kokewm.socket().as_ref(),
    )
    .map_err(io::Error::other)?;
    let mut stream = UnixStream::connect(&path)?;
    stream.set_read_timeout(Some(RECOVER_TIMEOUT))?;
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

/// kokewm's census over IPC: the count of each kind with live resources.
fn census(s: &NestedSession) -> BTreeMap<String, u64> {
    let response = ask(s, &Request::DebugCensus);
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

/// A `--run` command that keeps its pid in the artifact `name.pid` and its output in
/// `name.log`, then runs `command`.
fn client(artifacts: &Artifacts, name: &str, command: &str) -> String {
    format!(
        "echo $$ >'{}'; exec {command} >'{}' 2>&1",
        artifacts.path(&format!("{name}.pid")).display(),
        artifacts.path(&format!("{name}.log")).display()
    )
}

/// The pid a client of [`client`] kept, once it did.
fn pid_of(artifacts: &Artifacts, name: &str) -> u32 {
    let path = artifacts.path(&format!("{name}.pid"));
    poll(SHOW_TIMEOUT, POLL, || {
        fs::read_to_string(&path).ok()?.trim().parse().ok()
    })
    .unwrap_or_else(|| panic!("{name} did not start: no {}", path.display()))
}

fn alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

/// Injects a loss and waits for its rebuild, the `n`-th, and for a frame of the new device
/// on the host (its point after the rebuild's `timeline_from`: the rebuild's own redraw may
/// reach the host before the mark is read, and an idle session draws nothing more); returns
/// when the next injection may come.
pub(crate) fn lose_and_recover(s: &NestedSession, n: usize) -> Deadline {
    assert_eq!(
        ask(s, &Request::DebugGpuLost),
        Response::Ok(Value::Null),
        "loss {n}: debug gpu-lost"
    );
    let next = Deadline::after(SPACING);
    let recovered = poll(RECOVER_TIMEOUT, POLL, || rebuilt_from(&s.kokewm.log(), n));
    let Some(from) = recovered else {
        let log = s.kokewm.log();
        let tail: Vec<&str> = log.lines().rev().take(30).collect();
        panic!(
            "loss {n}: no `{}` within {RECOVER_TIMEOUT:?}; the log's end, last first:\n{}",
            recovered_mark(n),
            tail.join("\n")
        );
    };
    let drawn = poll(RECOVER_TIMEOUT, POLL, || {
        commit_trace::buffer_commits(&s.kokewm.log())
            .into_iter()
            .flatten()
            .any(|commit| commit.gpu_point > from)
            .then_some(())
    });
    assert!(
        drawn.is_some(),
        "loss {n}: no frame of the new device (a point after {from}) reached the host within \
         {RECOVER_TIMEOUT:?}"
    );
    next
}

/// C1 (smoke): ten injected losses in a session with foot, gtk4-demo and swaybg's wallpaper
/// (a layer surface that never commits again), each rebuilt: its log mark, a frame on the host
/// after it, one device left (`gpu.devices`), every client alive. At the end the clients
/// still map, the screen shows the wallpaper and windows that are not black, and kokewm exits
/// with 0 without a failed exit check (validation, census).
#[test]
fn nested_device_lost() {
    let artifacts = Artifacts::new("nested_device_lost");
    let foot = client(&artifacts, "foot", "foot --config=/dev/null sleep 600");
    let gtk = client(&artifacts, "gtk4-demo", "env GTK_A11Y=none gtk4-demo");
    let swaybg = client(&artifacts, "swaybg", &format!("swaybg -c '{WALLPAPER}'"));
    let mut s = NestedSession::start(
        artifacts,
        Host::full_hd(HostRenderer::Gles2, 1.0),
        &[ALLOW, "--run", &swaybg, "--run", &foot, "--run", &gtk],
    );
    let pids: Vec<(&str, u32)> = ["foot", "gtk4-demo", "swaybg"]
        .into_iter()
        .map(|name| (name, pid_of(&s.artifacts, name)))
        .collect();
    let mapped = |s: &NestedSession| {
        let kinds = census(s);
        kinds.get("toplevels").copied().unwrap_or(0) >= 2
            && kinds.get("app.layers").copied().unwrap_or(0) >= 1
    };
    let ready = poll(SHOW_TIMEOUT, POLL, || mapped(&s).then_some(()));
    assert!(ready.is_some(), "the clients did not map: {:?}", census(&s));
    let shows = shows_wallpaper_and_windows;
    assert!(
        screen::wait_until(&s.sway, SHOW_TIMEOUT, shows).is_ok(),
        "the wallpaper and the windows did not show"
    );

    let mut next = Deadline::after(Duration::ZERO);
    for n in 1..=LOSSES {
        std::thread::sleep(next.remaining());
        next = lose_and_recover(&s, n);
        let kinds = census(&s);
        assert_eq!(kinds.get("gpu.devices"), Some(&1), "loss {n}: {kinds:?}");
        for &(name, pid) in &pids {
            assert!(alive(pid), "loss {n}: {name} ({pid}) is gone");
        }
    }

    assert!(
        mapped(&s),
        "the clients map after the losses: {:?}",
        census(&s)
    );
    let last = screen::wait_until(&s.sway, SHOW_TIMEOUT, shows);
    if let Err(screen) = &last {
        s.artifacts.write("last.ppm", screen.to_ppm());
    }
    assert!(
        last.is_ok(),
        "after the losses the screen does not show the wallpaper and the windows: see {}",
        s.artifacts.dir().display()
    );
    s.close_from_host();
}

/// Whether `screen` shows swaybg's wallpaper and, over it, windows that are not black.
fn shows_wallpaper_and_windows(screen: &RgbImage) -> bool {
    let (mut wallpaper, mut drawn) = (0, 0);
    for y in 0..screen.height() {
        for x in 0..screen.width() {
            match screen.pixel(x, y) {
                MAGENTA => wallpaper += 1,
                BLACK => {}
                _ => drawn += 1,
            }
        }
    }
    wallpaper > 0 && drawn > 0
}

/// C2: three losses within the debug window of 2 s give up: kokewm logs `gpu lost too often`
/// and exits with 1.
#[test]
fn nested_device_lost_too_often_exits_1() {
    let artifacts = Artifacts::new("nested_device_lost_too_often_exits_1");
    let mut s = NestedSession::start(artifacts, Host::full_hd(HostRenderer::Gles2, 1.0), &[ALLOW]);
    for n in 1..=3 {
        // A loss may come while the one before is still being rebuilt, or after kokewm gave
        // up and closed its socket.
        if s.kokewm.poll_exit().is_some() {
            break;
        }
        let answer = try_ask(&s, &Request::DebugGpuLost);
        assert!(
            matches!(answer, None | Some(Response::Ok(_))),
            "loss {n}: {answer:?}"
        );
    }
    s.kokewm.expect_exit(1, EXIT_TIMEOUT);
    let log = s.kokewm.log();
    assert!(log.contains(TOO_OFTEN), "no `{TOO_OFTEN}` in kokewm's log");
}

/// [`ask`], or `None` if kokewm is not there to answer any more: it gave up and closed its
/// socket, or the connection, before answering.
fn try_ask(s: &NestedSession, request: &Request) -> Option<Response> {
    exchange(s, request).ok()
}

/// C2 (full tier): a loss right after `ime restart` (the Supervisor restarting fcitx5): the
/// rebuild and the restart both complete, and fcitx5-skk commits 日本語 into foot before and
/// after.
#[test]
#[ignore = "full tier (fcitx5-skk loads its large dictionary twice): \
            `scripts/check-gpu.sh --tier full`"]
fn nested_device_lost_during_an_ime_restart() {
    let artifacts = Artifacts::new("nested_device_lost_during_an_ime_restart");
    let ready = artifacts.path("ready");
    let typed = artifacts.path("typed.txt");
    let foot_log = artifacts.path("foot.log");
    let foot = format!(
        "WAYLAND_DEBUG=client foot --config=/dev/null -e sh -c 'touch \"{}\"; while IFS= read -r line; do printf \"%s\\n\" \"$line\" >> \"{}\"; done' >'{}' 2>&1",
        ready.display(),
        typed.display(),
        foot_log.display()
    );
    let mut skk = Skk::start(
        artifacts,
        SkkOptions {
            args: &[ALLOW, "--run", &foot],
            log: None,
            wire: false,
        },
    );
    let found = poll(FOOT_TIMEOUT, POLL, || ready.exists().then_some(()));
    assert!(found.is_some(), "foot did not start");
    skk.wait_for_grab(0);
    skk.type_nihongo_into_foot(&foot_log, 1);
    assert_eq!(wait_for_lines(&typed, 1), [COMMITTED]);

    let activations = skk.activations();
    skk.restart_over_ipc();
    lose_and_recover(&skk.s, 1);
    skk.wait_for_starts(2);
    skk.wait_for_grab(activations);
    assert_eq!(census(&skk.s).get("gpu.devices"), Some(&1));
    skk.type_nihongo_into_foot(&foot_log, 2);
    assert_eq!(wait_for_lines(&typed, 2), [COMMITTED, COMMITTED]);
    skk.s.close_from_host();
}

/// C3 (the first wave's regression): without `--debug-allow-gpu-lost`, `debug gpu-lost` is
/// refused as unsupported, naming the flag; nothing is lost, and the session goes on and ends
/// with 0.
#[test]
fn nested_gpu_lost_is_refused_without_the_flag() {
    let artifacts = Artifacts::new("nested_gpu_lost_is_refused_without_the_flag");
    let mut s = NestedSession::start(artifacts, Host::full_hd(HostRenderer::Gles2, 1.0), &[]);
    let response = ask(&s, &Request::DebugGpuLost);
    let Response::Error { code, message } = response else {
        panic!("debug gpu-lost was not refused: {response:?}");
    };
    assert_eq!(code, ErrorCode::Unsupported, "{message}");
    assert!(message.contains(ALLOW), "names the flag: {message}");
    let census = census(&s);
    assert_eq!(census.get("gpu.devices"), Some(&1), "{census:?}");
    let log = s.kokewm.log();
    assert!(!log.contains("gpu lost"), "nothing was lost");
    s.close_from_host();
}

/// The animations of `nested_effects_device_lost`: Wayfire's zap on close, lengthened to
/// [`CLOSE`] so that the loss comes in its middle, and its wobbly windows (the default),
/// nothing else animated.
const LOST_EFFECTS: &str = "\n[animations]\nopen = \"none\"\nminimize = \"none\"\n\
                            close = { effect = \"zap\", duration_ms = 5000, curve = \"linear\" }\n\
                            group_switch = \"none\"\nlayer_fade = \"none\"\nstartup = \"none\"\n";
/// How long the zap of [`LOST_EFFECTS`] lasts.
const CLOSE: Duration = Duration::from_secs(5);
/// Where the windows of the test could show: all but the bottom 80 pixels, where the pointer
/// waits.
const WINDOWS_AREA: Rect = Rect {
    x: 0,
    y: 0,
    w: 1920,
    h: 1000,
};
/// Where the pointer waits while the screen is checked.
const POINTER_ASIDE: (f64, f64) = (100.0, 1060.0);
const WHITE: [u8; 3] = [255; 3];
/// How long a snapshot of an effect is looked for once it started: the zap lasts 5 s, the
/// crossfade 300 ms.
const SNAPSHOT_WAIT: Duration = Duration::from_millis(200);
/// How long the census may take to come back to its baseline after an effect ended: the
/// pool lets go of an image 2 s after its last use, at its next maintenance (every second).
const LEDGER_WAIT: Duration = Duration::from_secs(15);
/// How long the census must keep still to be the baseline.
const STILL_FOR: Duration = Duration::from_millis(3500);
/// kokewm's log mark of what was under way at a loss (`State::effects_device_lost`).
const AT_THE_LOSS: &str = "effects at the loss";
/// Where the wobbly drag takes hold of the window, and where it lets go of it.
const GRIP: (f64, f64) = (50.0, 50.0);
const DROP: (f64, f64) = (450.0, 300.0);

/// Whether `screen` shows only the white window at `rect` (within [`WINDOWS_AREA`]).
fn shows_only(screen: &RgbImage, rect: Rect) -> bool {
    screen.count_not(WHITE, rect) == 0
        && screen.count_not(BLACK, WINDOWS_AREA) == (rect.w * rect.h) as usize
}

/// Waits until a snapshot of an effect is live (`gpu.image.snapshot`).
fn wait_for_a_snapshot(s: &NestedSession, what: &str) {
    let live = poll(SNAPSHOT_WAIT, Duration::from_millis(5), || {
        (census(s).get("gpu.image.snapshot") > Some(&0)).then_some(())
    });
    assert!(live.is_some(), "{what}: no snapshot while it runs");
}

/// What was under way at the `n`-th loss, by kokewm's log ([`AT_THE_LOSS`]): its fields
/// (`ghosts`, `crossfades`, `wobbling`, `overview`), once the mark is there.
fn at_the_loss(log: &str, n: usize) -> Option<BTreeMap<String, String>> {
    let line = log.lines().filter(|l| l.contains(AT_THE_LOSS)).nth(n - 1)?;
    let (_, fields) = line.split_once(AT_THE_LOSS)?;
    Some(
        fields
            .split_whitespace()
            .filter_map(|pair| pair.split_once('='))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
    )
}

/// Checks that at the `n`-th loss `field` was `value` in kokewm's log: the loss came in the
/// middle of `what`.
fn expect_at_the_loss(s: &NestedSession, n: usize, field: &str, value: &str, what: &str) {
    let fields = at_the_loss(&s.kokewm.log(), n)
        .unwrap_or_else(|| panic!("loss {n}: no `{AT_THE_LOSS}` in kokewm's log"));
    assert_eq!(
        fields.get(field).map(String::as_str),
        Some(value),
        "loss {n} came in the middle of {what}: {fields:?}"
    );
}

/// The census once it kept still for [`STILL_FOR`] (the baseline of the ledger).
fn census_at_rest(s: &NestedSession) -> Counts {
    let mut last = census(s);
    let mut still = Deadline::after(STILL_FOR);
    let rest = poll(SHOW_TIMEOUT, Duration::from_millis(250), || {
        let now = census(s);
        if now != last {
            last = now;
            still = Deadline::after(STILL_FOR);
            return None;
        }
        still.passed().then(|| last.clone())
    });
    rest.unwrap_or_else(|| panic!("the census did not keep still: {last:?}"))
}

/// Waits until the census is back to `ledger`'s baseline after loss `n` (m4-plan 2.1 の 5).
fn expect_back(s: &NestedSession, ledger: &Ledger, n: usize) {
    let mut changes = Vec::new();
    let back = poll(LEDGER_WAIT, Duration::from_millis(250), || {
        changes = ledger.changes(&census(s));
        changes.is_empty().then_some(())
    });
    let named: Vec<String> = changes.iter().map(ToString::to_string).collect();
    assert!(
        back.is_some(),
        "after loss {n} the census is not back to its baseline within {LEDGER_WAIT:?}:\n{}",
        named.join("\n")
    );
}

/// Waits until the screen `shows` what `what` says, keeping the last capture as
/// `<name>.ppm` if it does not.
fn expect_screen(s: &NestedSession, what: &str, name: &str, shows: impl FnMut(&RgbImage) -> bool) {
    let result = screen::wait_until(&s.sway, SHOW_TIMEOUT, shows);
    if let Err(last) = &result {
        s.artifacts.write(&format!("{name}.ppm"), last.to_ppm());
    }
    assert!(
        result.is_ok(),
        "{what}: see {}",
        s.artifacts.dir().display()
    );
}

/// The pointer takes hold of window `a` at `from` (its client asks to be moved with the
/// press), drags it to `to` in 12 motions and lets it go.
fn drag(p: &mut CsPolicy, a: ClientToplevel, from: (f64, f64), to: (f64, f64)) {
    take_and_move(p, a, from, to);
    let_go(p);
}

/// The pointer takes hold of window `a` at `from` and drags it to `to` in 12 motions, the
/// button still held.
fn take_and_move(p: &mut CsPolicy, a: ClientToplevel, from: (f64, f64), to: (f64, f64)) {
    let input = p.s.sway.input();
    input.pointer_at(from.0, from.1).expect("a motion");
    let _ = p.c.client().take_seat_events();
    input.button(BTN_LEFT, true).expect("the press");
    p.c.until("the client gets the press", |c| {
        c.seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::Button { pressed: true, .. }))
    });
    p.c.client().request_move(a).expect("the move request");
    p.c.client()
        .roundtrip_blocking()
        .expect("kokewm takes the move request");
    for step in 1..=12 {
        let along = f64::from(step) / 12.0;
        p.s.sway
            .input()
            .pointer_at(
                from.0 + (to.0 - from.0) * along,
                from.1 + (to.1 - from.1) * along,
            )
            .expect("a motion");
    }
}

/// The pointer lets go of the window it holds.
fn let_go(p: &mut CsPolicy) {
    p.s.sway
        .input()
        .button(BTN_LEFT, false)
        .expect("the release");
}

/// The theme images kokewm's cursor keeps (`cursor.images`, the census).
fn cursor_images(s: &NestedSession) -> u64 {
    census(s).get("cursor.images").copied().unwrap_or(0)
}

/// Waits, the button held, until a frame of the move drew the move cursor: the cursor keeps
/// more theme images than `before` (J-2868). The cursor keeps the image of every shape a
/// frame drew, and whether a frame comes between a grab and its release depends on how the
/// host's input and kokewm's frames interleave; so the baseline holds the move cursor only
/// once the warm-up waited for it, and a later loss whose rebuild draws it (the IPC's
/// injection overtaking the host's release) changes nothing.
fn wait_for_the_move_cursor(s: &NestedSession, before: u64) {
    let drawn = poll(SHOW_TIMEOUT, POLL, || {
        (cursor_images(s) > before).then_some(())
    });
    assert!(
        drawn.is_some(),
        "no frame of the drag drew the move cursor: {:?}",
        census(s)
    );
}

/// m4-plan 6.1, ADR-027 decision 14 (`nested_effects_device_lost`): a loss injected in the
/// middle of each effect that holds GPU things of its own, with the C# default host (whose
/// groups the expo shows and whose grid cross-fades) and the heavy effects' trials bypassed:
/// a closing window's zap (its ghost, from a snapshot; 5 s long), a dragged window's wobble,
/// the open expo (the C# default package's mode 1, its miniatures) and the grid's crossfade
/// (from a snapshot). kokewm's log
/// shows each effect under way at its loss (CP-M4-R1 S3-5). After each rebuild one device is
/// left and the effect ends where it would have: the ghost is gone before its zap would have
/// ended, the wobbly window rests where it was dropped, the expo is closed (and opens and
/// closes again), the window shows whole in its new slot; then the census is back to its
/// baseline, taken at rest after a first loss (the warm-up). kokewm exits with 0 and its exit
/// checks pass.
#[test]
fn nested_effects_device_lost() {
    let setup = CsSetup {
        animations: LOST_EFFECTS,
        args: &[ALLOW, "--debug-no-trial-markers"],
        ..CsSetup::default_host()
    };
    let mut p =
        CsPolicy::start_set_up(Artifacts::new("nested_effects_device_lost"), &setup, |_| {});
    let a = p.c.map(WINDOW);
    p.expect_corner(a, (0.0, 0.0));
    let aside = |p: &mut CsPolicy| {
        p.s.sway
            .input()
            .pointer_at(POINTER_ASIDE.0, POINTER_ASIDE.1)
            .expect("a motion");
    };
    let at = |(x, y): (f64, f64)| Rect {
        x: x as u32,
        y: y as u32,
        w: WINDOW.0 as u32,
        h: WINDOW.1 as u32,
    };
    let devices = |p: &CsPolicy, n: usize| {
        let kinds = census(&p.s);
        assert_eq!(kinds.get("gpu.devices"), Some(&1), "loss {n}: {kinds:?}");
    };

    // The warm-up: a loss at rest, and a drag there and back (the move cursor, drawn by a
    // frame while the button is held, and frames on each of the host's buffers), then the
    // baseline at rest.
    aside(&mut p);
    let next = lose_and_recover(&p.s, 1);
    devices(&p, 1);
    let there = (GRIP.0 + 100.0, GRIP.1);
    let images = cursor_images(&p.s);
    take_and_move(&mut p, a, GRIP, there);
    wait_for_the_move_cursor(&p.s, images);
    let_go(&mut p);
    drag(&mut p, a, there, GRIP);
    aside(&mut p);
    expect_screen(&p.s, "the window rests where it was", "warm-up", |screen| {
        shows_only(screen, at((0.0, 0.0)))
    });
    let ledger = Ledger::new(census_at_rest(&p.s));

    // 1. The zap's ghost.
    std::thread::sleep(next.remaining());
    let ghost = p.c.map(WINDOW);
    p.expect_corner(ghost, (32.0, 32.0));
    aside(&mut p);
    p.c.client()
        .destroy_toplevel(ghost)
        .expect("the window goes");
    let zap_ends = Deadline::after(CLOSE);
    p.c.client().roundtrip_blocking().expect("a round trip");
    wait_for_a_snapshot(&p.s, "the zap");
    let next = lose_and_recover(&p.s, 2);
    devices(&p, 2);
    expect_at_the_loss(&p.s, 2, "ghosts", "1", "the zap");
    let gone = screen::wait_until(&p.s.sway, zap_ends.remaining(), |screen| {
        shows_only(screen, at((0.0, 0.0)))
    });
    if let Err(last) = &gone {
        p.s.artifacts.write("ghost.ppm", last.to_ppm());
    }
    assert!(
        gone.is_ok() && !zap_ends.passed(),
        "the loss ended the ghost before its zap would have: see {}",
        p.s.artifacts.dir().display()
    );
    expect_back(&p.s, &ledger, 2);

    // 2. The wobble.
    std::thread::sleep(next.remaining());
    drag(&mut p, a, GRIP, DROP);
    let next = lose_and_recover(&p.s, 3);
    devices(&p, 3);
    expect_at_the_loss(&p.s, 3, "wobbling", "1", "the wobble");
    let dropped = (DROP.0 - GRIP.0, DROP.1 - GRIP.1);
    aside(&mut p);
    expect_screen(
        &p.s,
        "the window rests where it was dropped",
        "wobble",
        |screen| shows_only(screen, at(dropped)),
    );
    expect_back(&p.s, &ledger, 3);

    // 3. The open expo.
    std::thread::sleep(next.remaining());
    p.s.sway
        .input()
        .key_combo(&[KEY_LEFTMETA, KEY_E])
        .expect("Super+E");
    let margin = |screen: &RgbImage| screen.pixel(MARGIN.0, MARGIN.1);
    expect_screen(&p.s, "the expo opens", "expo", |screen| {
        margin(screen) == OVERVIEW_BACKGROUND
    });
    let next = lose_and_recover(&p.s, 4);
    devices(&p, 4);
    expect_at_the_loss(&p.s, 4, "overview", "Some(Declared(1))", "the open expo");
    expect_screen(&p.s, "the loss ends the expo", "expo-ended", |screen| {
        shows_only(screen, at(dropped))
    });
    p.s.sway
        .input()
        .key_combo(&[KEY_LEFTMETA, KEY_E])
        .expect("Super+E");
    expect_screen(&p.s, "the expo opens again", "expo-again", |screen| {
        margin(screen) == OVERVIEW_BACKGROUND
    });
    p.s.sway.input().key_combo(&[KEY_ESC]).expect("Escape");
    expect_screen(&p.s, "and closes", "expo-closed", |screen| {
        shows_only(screen, at(dropped))
    });
    expect_back(&p.s, &ledger, 4);

    // 4. The grid's crossfade.
    std::thread::sleep(next.remaining());
    p.s.sway
        .input()
        .key_combo(&[KEY_LEFTMETA, KEY_RIGHT])
        .expect("Super+Right");
    p.c.until("the right half's configure", |c| {
        c.last_configure(a)
            .is_some_and(|cfg| cfg.size == (960, 1080))
    });
    p.c.client()
        .ack_configure_and_attach_shm(
            a,
            ShmContents::White {
                width: 960,
                height: 1080,
            },
        )
        .expect("the window takes the half's size");
    p.c.client().roundtrip_blocking().expect("a round trip");
    wait_for_a_snapshot(&p.s, "the crossfade");
    lose_and_recover(&p.s, 5);
    devices(&p, 5);
    expect_at_the_loss(&p.s, 5, "crossfades", "1", "the crossfade");
    let half = Rect {
        x: 960,
        y: 0,
        w: 960,
        h: 1000,
    };
    expect_screen(
        &p.s,
        "the window shows whole in its slot",
        "crossfade",
        |screen| shows_only(screen, half),
    );
    expect_back(&p.s, &ledger, 5);
    assert_eq!(p.missed(), 0, "the host answered every request in time");
    p.s.close_from_host();
}

/// How many losses `nested_color_device_lost` injects after its warm-up.
const COLOR_LOSSES: usize = 5;
/// The size of `nested_color_device_lost`'s windows.
const COLOR_WINDOW: (u32, u32) = (64, 48);

/// Round trips with `client` until `done` holds; a protocol error fails the test.
fn client_until(client: &mut TestClient, what: &str, done: impl Fn(&TestClient) -> bool) {
    let reached = poll(SHOW_TIMEOUT, POLL, || {
        client
            .roundtrip_blocking()
            .unwrap_or_else(|e| panic!("{what}: the connection to kokewm failed: {e:?}"));
        done(client).then_some(())
    });
    assert!(reached.is_some(), "{what}: not within {SHOW_TIMEOUT:?}");
}

/// The census count of `key`, 0 if the census does not list it.
fn count(s: &NestedSession, key: &str) -> u64 {
    census(s).get(key).copied().unwrap_or(0)
}

/// m5b-plan E2's e2e (6.1's full tier; 4.10, 2.1 の 14): losses injected while a client of
/// the nested kokewm shows a PQ window (BT.2020) and a window of an NV12 dmabuf (filled by a
/// device of the test's own, as a decoder fills one), with a feedback object on the PQ
/// window and a color object of the output. After a warm-up loss and the census at rest as
/// the baseline, each loss is rebuilt with one device left, and the new device imports the
/// NV12 buffer again (its two plane views, `gpu.image.plane_views`, alone); the client keeps
/// its NV12 buffer (not released), is told nothing (no event of its descriptions or its
/// feedback, no output description change) and never ends with a protocol error; the census
/// comes back to its baseline. kokewm exits with 0 and its exit checks pass.
#[test]
fn nested_color_device_lost() {
    let mut s = NestedSession::start(
        Artifacts::new("nested_color_device_lost"),
        Host::full_hd(HostRenderer::Vulkan, 1.0),
        &[ALLOW],
    );
    let mut client = s.kokewm.connect();
    let manager = client.bind_color_manager(2).expect("a color manager");
    // st2084_pq on bt2020
    let creator = client.create_params(manager).expect("a creator");
    for request in [ParamsRequest::TfNamed(11), ParamsRequest::PrimariesNamed(6)] {
        client.params(creator, request).expect("a request");
    }
    let pq = client.create_from_params(creator).expect("a description");
    client_until(&mut client, "the description is ready", |c| {
        !c.image_description_events(pq).is_empty()
    });

    let (width, height) = COLOR_WINDOW;
    let pq_window = client.create_toplevel().expect("the PQ window");
    client_until(&mut client, "the PQ window's configure", |c| {
        c.is_configured(pq_window)
    });
    let color = client
        .get_color_surface(manager, pq_window)
        .expect("a color object");
    client.set_surface_description(color, pq, 0).expect("a set");
    client
        .ack_configure_and_attach_shm(
            pq_window,
            ShmContents::White {
                width: width as i32,
                height: height as i32,
            },
        )
        .expect("the PQ window's commit");

    let nv12 = YcbcrExport::nv12(COLOR_WINDOW);
    let buffer = client
        .create_dmabuf_with(nv12.spec(), DmabufCreate::Immediate)
        .expect("an NV12 dmabuf");
    let yuv_window = client.create_toplevel().expect("the NV12 window");
    client_until(&mut client, "the NV12 window's configure", |c| {
        c.is_configured(yuv_window)
    });
    client
        .ack_configure_and_attach_buffer(yuv_window, buffer)
        .expect("the NV12 commit");

    let feedback = client
        .get_color_feedback(manager, pq_window)
        .expect("a feedback");
    let preferred = client.get_preferred(feedback, false).expect("preferred");
    client.get_color_output(manager, 0).expect("a color output");
    let shown = poll(SHOW_TIMEOUT, POLL, || {
        client.roundtrip_blocking().expect("no protocol error");
        (count(&s, "gpu.image.plane_views") == 2
            && client.buffer_state(buffer) == Some(BufferState::Created))
        .then_some(())
    });
    assert!(
        shown.is_some(),
        "the NV12 window is not drawn: {:?}",
        census(&s)
    );
    let told = |c: &TestClient| {
        (
            [pq, preferred].map(|d| c.image_description_events(d).to_vec()),
            c.preferred_events(feedback).to_vec(),
        )
    };
    let before = told(&client);
    client.take_output_color_log();

    // The warm-up, then the baseline at rest.
    let mut next = lose_and_recover(&s, 1);
    let ledger = Ledger::new(census_at_rest(&s));
    for n in 2..=COLOR_LOSSES + 1 {
        std::thread::sleep(next.remaining());
        next = lose_and_recover(&s, n);
        assert_eq!(count(&s, "gpu.devices"), 1, "loss {n}: {:?}", census(&s));
        let imported = poll(RECOVER_TIMEOUT, POLL, || {
            (count(&s, "gpu.image.plane_views") == 2).then_some(())
        });
        assert!(
            imported.is_some(),
            "loss {n}: the new device does not import the NV12 buffer: {:?}",
            census(&s)
        );
        client.roundtrip_blocking().expect("no protocol error");
        assert_eq!(
            told(&client),
            before,
            "loss {n}: the client was told nothing"
        );
        let changed: Vec<_> = client
            .take_output_color_log()
            .into_iter()
            .filter(|e| matches!(e, OutputColorEvent::Changed(_)))
            .collect();
        assert!(changed.is_empty(), "loss {n}: {changed:?}");
        assert!(
            !client.is_dmabuf_released(buffer),
            "loss {n}: the NV12 buffer on the screen is released"
        );
        expect_back(&s, &ledger, n);
    }

    drop(client);
    s.close_from_host();
    drop(nv12);
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "\
2026-10-09T01:00:00.000000Z  WARN kokewm_core::app::recovery: gpu lost cause=Injected
2026-10-09T01:00:00.010000Z  INFO kokewm_core::app::recovery: gpu recovered n=1 epoch=1 timeline_from=7 outcome=idle devices=1
2026-10-09T01:00:01.000000Z  WARN kokewm_core::app::recovery: gpu lost cause=Injected
2026-10-09T01:00:01.010000Z  INFO kokewm_core::app::recovery: gpu recovered n=10 epoch=10 timeline_from=40 outcome=idle devices=1
";

    /// S3-5: the `n`-th `effects at the loss` mark gives what was under way at the `n`-th
    /// loss.
    #[test]
    fn the_marks_at_the_losses_give_what_was_under_way() {
        let log = "\
2026-10-15T01:00:00.000000Z  INFO kokewm_core::app::effects: effects at the loss ghosts=0 crossfades=0 wobbling=0 overview=None
2026-10-15T01:00:01.000000Z  INFO kokewm_core::app::effects: effects at the loss ghosts=1 crossfades=0 wobbling=0 overview=None
2026-10-15T01:00:02.000000Z  INFO kokewm_core::app::effects: effects at the loss ghosts=0 crossfades=0 wobbling=0 overview=Some(Declared(1))
";
        let field = |n, name: &str| at_the_loss(log, n).and_then(|f| f.get(name).cloned());
        assert_eq!(field(2, "ghosts").as_deref(), Some("1"));
        assert_eq!(field(1, "ghosts").as_deref(), Some("0"));
        assert_eq!(field(3, "overview").as_deref(), Some("Some(Declared(1))"));
        assert_eq!(at_the_loss(log, 4), None, "no fourth loss yet");
    }

    #[test]
    fn a_rebuild_mark_gives_the_last_point_of_the_lost_device() {
        assert_eq!(rebuilt_from(LOG, 1), Some(7));
        assert_eq!(rebuilt_from(LOG, 10), Some(40));
        assert_eq!(rebuilt_from(LOG, 2), None, "n=2 is not n=1 or n=10");
    }
}
