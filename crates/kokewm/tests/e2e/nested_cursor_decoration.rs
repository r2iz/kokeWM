// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's decoration cursors on a nested kokewm (m6-plan 4.8, C5, 付録 C の C-31;
//! cp-m6-4-review H3-3; judgment-log J-4751, J-4834): the C# sample `policy/samples/ui-cursor`
//! (C5's SDK) as a user's `[policy] source` declares two cursors, a cross-hair image that
//! replaces the plain cursor over foot's windows and a ring that decorates it everywhere else.
//! kokewm draws them on the composed path (the nested backend has no cursor plane: the cursor
//! is in the frame it gives the host, which sway's screen shows).
//!
//! - Over a window of app id `foot` the screen shows the cross-hair pixel for pixel and nothing
//!   of the plain cursor; over the background, the ring about the pointer.
//! - The host is killed and started again offering the contract's second stage alone (the
//!   tier switch 3 → 2 of `nested_stages::nested_tier_switch_3_2_3`, of a host that declares
//!   cursors): the Welcome of a host without version 3 drops the declarations, so the plain
//!   cursor shows over the foot window, no ring over the background, and no image of the
//!   policy's is pinned any more.
//! - Killed again and started offering the third stage: the cross-hair and the ring come back,
//!   the plain cursor drawn over the ring as it was drawn alone (a decoration is behind it).
//! - Meanwhile, at the first stage 3, S11's test client captures the cursor as a screencast's
//!   metadata mode does (`shell_client cursor-capture`, m6-s11 2's s11-cursor): its frames,
//!   over foot (the cross-hair on the screen) and over the background (the ring), are the
//!   plain cursor's alone, of one size and one image.
//!
//! The host is sway's 1920x1080 output at scale 1, which kokeWM's window fills at (0, 0); the
//! sample's images are of scale 1, so a cursor's pixels are the output's. The launcher puts a
//! source on trial until it has run 10 seconds and answered a request: the test waits until the
//! markers name it the last good one before it kills the host (else the kill would put the
//! source aside), and each start after runs it trusted.

use std::fs;
use std::path::Path;
use std::time::Duration;

use kokewm_core::testkit::client::ClientToplevel;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::image::RgbImage;
use crate::kokewm::Launch;
use crate::nested_policy::{
    CsPolicy, CsSetup, FALLBACK, ON_TRIAL, SwitcherKeys, launcher_dll, repository_data,
};
use crate::policy_source::repository_file;
use crate::screen;
use crate::shell_ipc::Ipc;
use crate::sway::STILL_ANIMATIONS;

/// The sample, from the repository's root.
pub(crate) const SAMPLE: &str = "policy/samples/ui-cursor/UiCursor.cs";
/// The app id the sample's cross-hair replaces the plain cursor over.
const FOOT: &str = "foot";
/// kokewm's log filter: the info lines, the policy link's debug lines, and the cursors' (which
/// say when a declaration of the policy's is left out).
pub(crate) const CURSOR_LOG: &str =
    "info,kokewm_core::app::policy=debug,kokewm_core::app::cursor=debug,kokewm_core::app::ui=debug";
/// What kokewm logs (debug) of a cursor it leaves out, an image it refuses, a command it refuses.
pub(crate) const NOT_TAKEN: [&str; 3] = [
    "leaving out a cursor of the policy's",
    "refusing an image the policy declared",
    "refusing a policy command",
];
/// The census kind of the policy's pinned images.
const PINNED: &str = "policy.images.pinned";
/// The test window's size: the cross-hair and the plain cursor fit inside it about its middle.
const WINDOW: (i32, i32) = (400, 300);
/// Where the pointer looks for the window first (the cascade's first place is the top left).
const FIND_AT: (f64, f64) = (40.0, 40.0);
/// Where the pointer is over the background, far from the window.
pub(crate) const BACKGROUND_AT: (u32, u32) = (1500, 800);
/// The cross-hair's half side and the ring's radius to its border's middle (the sample's).
const CROSS_HALF: i32 = 8;
pub(crate) const RING_IN: u32 = 13;
/// How far about the pointer the plain cursor may reach (a theme's cursor of size 24 and its
/// hotspot).
const REACH: u32 = 24;
const SCREEN_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the launcher may take to trust its source (10 seconds of running and a request).
const TRUST_TIMEOUT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(100);

#[test]
fn nested_cursor_decoration() {
    let artifacts = Artifacts::new("nested_cursor_decoration");
    let policy = artifacts.path("config/policy");
    fs::create_dir_all(&policy).expect("the configuration's policy directory");
    fs::copy(repository_file(SAMPLE), policy.join("UiCursor.cs")).expect("the sample's copy");
    let highest = artifacts.path("highest-version");
    fs::write(&highest, "3").expect("the host's highest version");
    let state = artifacts.path("state");
    let [state_arg, cache] = [state.clone(), artifacts.path("cache")]
        .map(|dir| dir.to_str().expect("a UTF-8 path").to_owned());
    let data = repository_data();
    let data = data.to_str().expect("a UTF-8 path");
    let args = [
        "--state-dir",
        &state_arg,
        "--cache-dir",
        &cache,
        "--data-dir",
        data,
    ];
    let setup = CsSetup {
        dll: launcher_dll(),
        policy: "source = \"policy\"\n",
        animations: STILL_ANIMATIONS,
        highest_version: Some(&highest),
        args: &args,
        launch: Launch {
            log: Some(CURSOR_LOG),
            ..Launch::default()
        },
        switcher_keys: SwitcherKeys::Policy,
    };
    let host_log = artifacts.path("policy-host.log");
    let mut p = CsPolicy::start_set_up(artifacts, &setup, |_| {});
    p.wait_for_host_line("the sample's trial", 1, |l| l.contains(ON_TRIAL));
    let runs = source_runs(&host_log);
    let ipc = Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm);

    let foot = p.c.map_with(WINDOW, |c, t| {
        c.set_app_id(t, FOOT).expect("an app id");
    });
    let over_foot = pointer_over(&mut p, foot);
    expect_screen(&p, "the cross-hair over foot", "cross-hair", |s| {
        crosshair_at(s, over_foot) && !plain_cursor_about(s, over_foot, Ground::Window)
    });
    pointer_to(&mut p, BACKGROUND_AT);
    expect_screen(&p, "the ring over the background", "ring", |s| {
        ring_at(s, BACKGROUND_AT)
    });
    assert!(
        ipc.kind(PINNED).count >= 1,
        "the cross-hair's image is pinned while declared"
    );
    let frames = metadata_frames(&mut p, over_foot);
    let looks: std::collections::BTreeSet<(String, String)> = frames
        .iter()
        .filter_map(|r| Some((r.get("size")?.to_string(), r.get("digest")?.to_string())))
        .collect();
    assert!(
        !frames.is_empty() && looks.len() == 1,
        "the metadata mode's frames are the plain cursor's alone: {frames:?}"
    );
    assert!(
        !looks
            .iter()
            .any(|(size, _)| size == "[17,17]" || size == "[28,28]"),
        "not the cross-hair's nor the ring's: {looks:?}"
    );
    wait_until_trusted(&p, &state, &runs);

    switch_host(&mut p, &highest, "2", 2);
    p.wait_for_host_line("the sample at the second stage", 2, |l| l.contains(&runs));
    pointer_to(&mut p, over_foot);
    expect_screen(&p, "the plain cursor over foot", "plain-foot", |s| {
        plain_cursor_about(s, over_foot, Ground::Window) && !crosshair_at(s, over_foot)
    });
    pointer_to(&mut p, BACKGROUND_AT);
    let plain = expect_screen(&p, "no ring at the second stage", "plain", |s| {
        !ring_at(s, BACKGROUND_AT) && plain_cursor_about(s, BACKGROUND_AT, Ground::Background)
    });
    let unpinned = poll(SCREEN_TIMEOUT, POLL, || {
        (ipc.kind(PINNED).count == 0).then_some(())
    });
    assert!(
        unpinned.is_some(),
        "no image of the policy's is pinned at the second stage: {:?}",
        ipc.kind(PINNED)
    );

    switch_host(&mut p, &highest, "3", 3);
    p.wait_for_host_line("the sample at the third stage again", 3, |l| {
        l.contains(&runs)
    });
    pointer_to(&mut p, over_foot);
    expect_screen(
        &p,
        "the cross-hair back over foot",
        "cross-hair-back",
        |s| crosshair_at(s, over_foot) && !plain_cursor_about(s, over_foot, Ground::Window),
    );
    pointer_to(&mut p, BACKGROUND_AT);
    expect_screen(
        &p,
        "the ring back under the plain cursor",
        "ring-back",
        |s| ring_at(s, BACKGROUND_AT) && plain_cursor_over(s, &plain, BACKGROUND_AT),
    );

    let log = p.s.kokewm.log();
    let not_taken: Vec<&str> = log
        .lines()
        .filter(|l| NOT_TAKEN.iter().any(|w| l.contains(w)))
        .collect();
    assert!(
        not_taken.is_empty(),
        "kokewm took every cursor: {not_taken:#?}"
    );
    p.s.close_from_host();
}

/// The frames of S11's test client capturing the cursor as metadata (`run_cursor_capture`, the
/// example's `cursor-capture`) on kokewm's output while the pointer goes over the foot window
/// at `over_foot` and back to the background twice, a second each.
fn metadata_frames(p: &mut CsPolicy, over_foot: (u32, u32)) -> Vec<koke_ipc::Value> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};

    use kokewm_core::testkit::shell_client::{
        CursorCaptureArgs, Ended, connect_to_kokewm, run_cursor_capture,
    };

    let socket = p.s.kokewm.socket_path().to_owned();
    let enough = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&enough);
    let (tx, rx) = mpsc::channel();
    let capture = std::thread::spawn(move || {
        let mut client = connect_to_kokewm(&socket).expect("kokewm's socket");
        client.roundtrip_blocking().expect("a round trip");
        let output = client
            .output_names()
            .into_iter()
            .next()
            .expect("kokewm's output");
        tx.send(()).expect("ready");
        let now_ms = || {
            let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
            u64::try_from(now.tv_sec).unwrap_or(0) * 1000
                + u64::try_from(now.tv_nsec).unwrap_or(0) / 1_000_000
        };
        let mut out = Vec::new();
        let args = CursorCaptureArgs { output, wait: None };
        let ended = run_cursor_capture(
            &mut client,
            &args,
            now_ms,
            || !flag.load(Ordering::Relaxed),
            &mut out,
        )
        .expect("the capture runs");
        (ended, out)
    });
    rx.recv_timeout(SCREEN_TIMEOUT).expect("the capture binds");
    for _ in 0..2 {
        pointer_to(p, over_foot);
        std::thread::sleep(Duration::from_secs(1));
        pointer_to(p, BACKGROUND_AT);
        std::thread::sleep(Duration::from_secs(1));
    }
    enough.store(true, Ordering::Relaxed);
    let (ended, out) = capture.join().expect("the capture's thread");
    assert_eq!(ended, Ended::Done);
    let mut codec = koke_ipc::LineCodec::default();
    codec.push(&out);
    let mut frames = Vec::new();
    while let Some(record) = codec.next_value::<koke_ipc::Value>().expect("JSON records") {
        if record.get("event").and_then(koke_ipc::Value::as_str) == Some("cursor") {
            frames.push(record);
        }
    }
    frames
}

/// What the launcher logs each time the sample's generation runs (`(<hash>) runs`), read from
/// its first trial's line in the host's output `host_log`.
pub(crate) fn source_runs(host_log: &Path) -> String {
    let output = fs::read_to_string(host_log).expect("the host's output");
    let line = output
        .lines()
        .find(|l| l.contains(ON_TRIAL))
        .unwrap_or_else(|| panic!("no trial's line in {}", host_log.display()));
    let (head, _) = line.split_once(" runs").expect("a generation's line");
    let hash = head.rsplit_once('(').map(|(_, h)| h).expect("its hash");
    format!("({hash} runs")
}

/// Waits until the launcher's markers (a file `state` under the state directory) name the
/// sample's source the last good one.
pub(crate) fn wait_until_trusted(p: &CsPolicy, state: &Path, runs: &str) {
    let hash = runs
        .trim_start_matches('(')
        .split_once(')')
        .map(|(h, _)| h.to_owned())
        .expect("the hash");
    let trusted = poll(TRUST_TIMEOUT, POLL, || {
        markers(state)
            .lines()
            .any(|l| {
                l.strip_prefix("last-good ")
                    .is_some_and(|h| h.starts_with(&hash))
            })
            .then_some(())
    });
    assert!(
        trusted.is_some(),
        "the launcher trusts the sample within {TRUST_TIMEOUT:?}\n{}",
        p.host_tail()
    );
}

/// The launcher's markers under `dir`: the text of each file named `state`.
fn markers(dir: &Path) -> String {
    let Ok(entries) = fs::read_dir(dir) else {
        return String::new();
    };
    entries
        .flatten()
        .map(|e| {
            let path = e.path();
            if path.is_dir() {
                markers(&path)
            } else if e.file_name() == "state" {
                fs::read_to_string(&path).unwrap_or_default()
            } else {
                String::new()
            }
        })
        .collect()
}

/// Kills the latest host and lets the Supervisor start the `n`th, offering versions up to
/// `version` (as `nested_stages`' switch does).
fn switch_host(p: &mut CsPolicy, file: &Path, version: &str, n: usize) {
    fs::write(file, version).expect("the next host's highest version");
    p.kill_host(n - 2);
    p.wait_for("FloatingPolicy's turn", n - 1, |l| l.contains(FALLBACK));
    p.wait_for_host(n);
}

/// Moves the pointer onto `window` and gives where it is on the output: the window's middle.
fn pointer_over(p: &mut CsPolicy, window: ClientToplevel) -> (u32, u32) {
    p.s.sway
        .input()
        .pointer_at(FIND_AT.0, FIND_AT.1)
        .expect("a motion");
    let mut local = (0.0, 0.0);
    p.c.until("the pointer is on the foot window", |c| {
        c.pointer_position().is_some_and(|(on, at)| {
            local = at;
            on == Some(window)
        })
    });
    let origin = (FIND_AT.0 - local.0, FIND_AT.1 - local.1);
    let middle = (
        (origin.0 + f64::from(WINDOW.0) / 2.0) as u32,
        (origin.1 + f64::from(WINDOW.1) / 2.0) as u32,
    );
    pointer_to(p, middle);
    let expected = (
        f64::from(middle.0) - origin.0,
        f64::from(middle.1) - origin.1,
    );
    p.c.until("the pointer is on the window's middle", |c| {
        c.pointer_position().is_some_and(|(on, at)| {
            on == Some(window)
                && (at.0 - expected.0).abs() < 1.0 / 256.0
                && (at.1 - expected.1).abs() < 1.0 / 256.0
        })
    });
    middle
}

/// Moves the host's pointer to `at`.
pub(crate) fn pointer_to(p: &mut CsPolicy, at: (u32, u32)) {
    p.s.sway
        .input()
        .pointer_at(f64::from(at.0), f64::from(at.1))
        .expect("a motion");
}

/// Waits until the host's screen `shows` what `what` says, keeping the last capture as
/// `<name>.ppm` if it does not; gives the capture.
pub(crate) fn expect_screen(
    p: &CsPolicy,
    what: &str,
    name: &str,
    shows: impl FnMut(&RgbImage) -> bool,
) -> RgbImage {
    match screen::wait_until(&p.s.sway, SCREEN_TIMEOUT, shows) {
        Ok(screen) => screen,
        Err(last) => {
            p.s.artifacts.write(&format!("{name}.ppm"), last.to_ppm());
            panic!("{what}: see {}", p.s.artifacts.dir().display());
        }
    }
}

fn white([r, g, b]: [u8; 3]) -> bool {
    r >= 215 && g >= 215 && b >= 215
}

fn black([r, g, b]: [u8; 3]) -> bool {
    r <= 40 && g <= 40 && b <= 40
}

/// Whether `screen` shows the sample's cross-hair over a white window with its hotspot at `at`:
/// the white lines through the middle, their dark outline beside them, the gap at the hotspot.
fn crosshair_at(screen: &RgbImage, at: (u32, u32)) -> bool {
    (-CROSS_HALF..=CROSS_HALF).all(|dy| {
        (-CROSS_HALF..=CROSS_HALF).all(|dx| {
            let across = dx.abs().min(dy.abs());
            let gap = dx.abs() + dy.abs() <= 1;
            let outline = across == 1 && !gap;
            let pixel = screen.pixel(at.0.wrapping_add_signed(dx), at.1.wrapping_add_signed(dy));
            if outline { black(pixel) } else { white(pixel) }
        })
    })
}

/// What is under a cursor about the pointer.
#[derive(Clone, Copy)]
enum Ground {
    /// The white test window.
    Window,
    /// kokeWM's black background.
    Background,
}

/// Whether `screen` shows a cursor about `at` outside the cross-hair's square, over `ground`:
/// a pixel there that is not the ground's colour.
fn plain_cursor_about(screen: &RgbImage, at: (u32, u32), ground: Ground) -> bool {
    let half = CROSS_HALF.unsigned_abs();
    (at.1 - REACH..at.1 + REACH).any(|y| {
        (at.0 - REACH..at.0 + REACH).any(|x| {
            let in_cross = x.abs_diff(at.0) <= half && y.abs_diff(at.1) <= half;
            let pixel = screen.pixel(x, y);
            !in_cross
                && match ground {
                    Ground::Window => !white(pixel),
                    Ground::Background => !black(pixel),
                }
        })
    })
}

/// Whether `[r, g, b]` is the ring's blue over the black background.
pub(crate) fn blue([r, _, b]: [u8; 3]) -> bool {
    b >= 120 && b >= r.saturating_add(60)
}

/// Whether `screen` shows the sample's ring about `at` over the background: its border to the
/// left of the pointer and above it, where the plain cursor does not reach.
pub(crate) fn ring_at(screen: &RgbImage, at: (u32, u32)) -> bool {
    blue(screen.pixel(at.0 - RING_IN, at.1)) && blue(screen.pixel(at.0, at.1 - RING_IN))
}

/// Whether `screen` shows the plain cursor about `at` as `plain` shows it alone: every white
/// pixel of it (its opaque fill or outline) is white in `screen` too, over the ring.
fn plain_cursor_over(screen: &RgbImage, plain: &RgbImage, at: (u32, u32)) -> bool {
    let mut opaque = 0;
    for y in at.1 - REACH..at.1 + REACH {
        for x in at.0 - REACH..at.0 + REACH {
            let [r, g, b] = plain.pixel(x, y);
            if r >= 240 && g >= 240 && b >= 240 {
                opaque += 1;
                if !white(screen.pixel(x, y)) {
                    return false;
                }
            }
        }
    }
    opaque > 0
}
