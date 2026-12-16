// SPDX-License-Identifier: GPL-3.0-or-later
//! The heavy effects' trial markers across a session that died on trial (ADR-027 decision 13,
//! ADR-021 decision 10; m4-plan G8's e2e `nested_trial_marker`): kokewm, given a state
//! directory of the test's own (`--state-dir`, never the user's), writes the fisheye's marker
//! as the lens first goes on; killed (SIGKILL, by its pid) before the trial is proven, it
//! leaves the marker behind. The next session on that state directory quarantines the
//! fisheye: the marker goes, `trial/quarantined` has it, `effects status` says so and
//! Ctrl+Super+F puts no lens on, until `effects reset` lets it be tried again.
//!
//! The lens shows as the window's white past its edges (the pointer on its middle; see
//! `nested_post`).

use std::fs;
use std::path::Path;
use std::time::Duration;

use koke_ipc::{Request, Response, reply};
use kokewm_core::testkit::input_codes::{KEY_F, KEY_LEFTCTRL, KEY_LEFTMETA};
use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::headless::ask;
use crate::image::{Rect, RgbImage};
use crate::input_client::InputClient;
use crate::nested_input::session_with_input;
use crate::nested_session::{EXIT_TIMEOUT, NestedSession};
use crate::screen;

const WHITE: [u8; 3] = [255; 3];
/// The whole output.
const WHOLE: Rect = Rect {
    x: 0,
    y: 0,
    w: 1920,
    h: 1080,
};
/// The window, at the top left, and the pointer on its middle.
const WINDOW: (i32, i32) = (400, 300);
const WINDOW_RECT: Rect = Rect {
    x: 0,
    y: 0,
    w: WINDOW.0 as u32,
    h: WINDOW.1 as u32,
};
const MIDDLE: (f64, f64) = (WINDOW.0 as f64 / 2.0, WINDOW.1 as f64 / 2.0);
/// The white pixels outside the window's rest that the lens shows at least (`nested_post`).
const MIN_LENSED_WHITE: usize = 5_000;
/// How long the lens has to show, or the marker to be written.
const TIMEOUT: Duration = Duration::from_secs(10);
/// How long a lens that does not go on is given to show anyway: longer than its 300 ms
/// smoothing.
const NO_LENS_WAIT: Duration = Duration::from_millis(1_000);
const POLL: Duration = Duration::from_millis(20);
/// The fisheye's name (its marker's file name and kokectl's).
const FISHEYE: &str = "fisheye";

/// A session on the state directory `state`, the window mapped, the pointer on its middle.
fn session_on(name: &str, state: &str) -> (NestedSession, InputClient) {
    let mut s = session_with_input(Artifacts::new(name), &["--state-dir", state]);
    let mut c = InputClient::connect(&s.kokewm);
    c.map(WINDOW);
    s.sway
        .input()
        .pointer_at(MIDDLE.0, MIDDLE.1)
        .expect("a motion");
    (s, c)
}

fn ctrl_super_f(s: &mut NestedSession) {
    s.sway
        .input()
        .key_combo(&[KEY_LEFTCTRL, KEY_LEFTMETA, KEY_F])
        .expect("Ctrl+Super+F");
}

/// The white pixels of `screen` outside the window's rest.
fn white_outside(screen: &RgbImage) -> usize {
    screen.count_where(WHOLE, |p| p == WHITE) - screen.count_where(WINDOW_RECT, |p| p == WHITE)
}

/// Waits until the lens shows, keeping the last capture as `<name>.ppm` if it does not.
fn expect_lens(s: &NestedSession, name: &str) {
    let lensed = screen::wait_until(&s.sway, TIMEOUT, |screen| {
        white_outside(screen) >= MIN_LENSED_WHITE
    });
    if let Err(last) = &lensed {
        s.artifacts.write(&format!("{name}.ppm"), last.to_ppm());
    }
    assert!(
        lensed.is_ok(),
        "the lens does not show: see {}",
        s.artifacts.dir().display()
    );
}

/// What kokewm's `effects status` (or `reset`) says of the fisheye's trial.
fn fisheye_trial(response: Response) -> String {
    let Response::Ok(payload) = response else {
        panic!("the effects' status was refused: {response:?}");
    };
    reply::decode::<reply::Effects>(payload)
        .expect("the effects' status")
        .effects
        .into_iter()
        .find(|e| e.name == FISHEYE)
        .map(|e| e.trial)
        .expect("the fisheye is a heavy effect")
}

/// Waits until `path` is there.
fn wait_for_file(path: &Path, what: &str) {
    let there = poll(TIMEOUT, POLL, || path.exists().then_some(()));
    assert!(there.is_some(), "{what}: no {}", path.display());
}

/// G8: the lens goes on in a session on the test's state directory, which writes the
/// fisheye's marker; kokewm killed then leaves it. The next session quarantines the fisheye
/// (the marker goes, the quarantine records it, `effects status` says so) and puts no lens
/// on; `effects reset fisheye` lets it be tried again: the lens goes on, its marker written
/// anew.
#[test]
fn nested_trial_marker() {
    let state_dir = Artifacts::new("nested_trial_marker-state").path("state");
    fs::create_dir_all(&state_dir).expect("the state directory");
    let state = state_dir.to_str().expect("a UTF-8 path").to_owned();
    let marker = state_dir.join("trial").join(FISHEYE);
    let quarantined = state_dir.join("trial").join("quarantined");

    let (mut s, _c) = session_on("nested_trial_marker", &state);
    ctrl_super_f(&mut s);
    wait_for_file(&marker, "the lens's trial");
    expect_lens(&s, "lensed");
    assert_eq!(
        fisheye_trial(ask(&s.sway, &s.kokewm, &Request::EffectsStatus)),
        "trying"
    );
    s.kokewm.signal(Signal::SIGKILL);
    let killed = poll(EXIT_TIMEOUT, POLL, || s.kokewm.poll_exit());
    assert!(killed.is_some(), "kokewm did not die");
    assert!(marker.exists(), "the killed session left its marker");
    drop(s);

    let (mut s, _c) = session_on("nested_trial_marker-next", &state);
    assert!(!marker.exists(), "the next session takes the marker");
    let records = fs::read_to_string(&quarantined).expect("the quarantine's records");
    assert!(
        records.lines().any(|l| l.starts_with("fisheye ")),
        "the fisheye is quarantined: {records:?}"
    );
    assert_eq!(
        fisheye_trial(ask(&s.sway, &s.kokewm, &Request::EffectsStatus)),
        "quarantined"
    );
    ctrl_super_f(&mut s);
    std::thread::sleep(NO_LENS_WAIT);
    let screen = screen::capture(&s.sway);
    if white_outside(&screen) > 0 {
        s.artifacts.write("quarantined.ppm", screen.to_ppm());
    }
    assert_eq!(
        white_outside(&screen),
        0,
        "a quarantined fisheye puts a lens on: see {}",
        s.artifacts.dir().display()
    );
    assert!(!marker.exists(), "a quarantined effect is not tried");

    let reset = ask(
        &s.sway,
        &s.kokewm,
        &Request::EffectsReset {
            effect: Some(FISHEYE.to_owned()),
        },
    );
    assert_eq!(fisheye_trial(reset), "untried");
    ctrl_super_f(&mut s);
    wait_for_file(&marker, "the lens's new trial");
    expect_lens(&s, "tried-again");
    ctrl_super_f(&mut s);
    s.close_from_host();
}
