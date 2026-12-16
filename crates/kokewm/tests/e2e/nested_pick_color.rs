// SPDX-License-Identifier: GPL-3.0-or-later
//! `Shell.Screenshot.PickColor` of a nested kokewm on its sandbox's session bus (m6-plan X4,
//! 3 の 40, 2.1 の 13, appendix C's C-27): the portal backend's call opens kokewm's color
//! pick; a click on the pattern window (each of its pixels a known color) answers that
//! pixel's color, `{"color": (r, g, b)}` with each channel its code over 255; Escape cancels
//! the next pick, which is the call's D-Bus error (GNOME Shell's name of GIO's
//! `G_IO_ERROR_CANCELLED`, as for every pick: an `a{sv}` has no room for a cancel). The HDR
//! output's value is checked on the TTY's
//! (`app::tty::gpu_tests::capture_tone::pick_color`): the nested mode has no HDR output.

use std::collections::HashMap;
use std::fs;
use std::sync::mpsc;
use std::time::Duration;

use kokewm_core::testkit::input_codes::KEY_ESC;
use zbus::zvariant::OwnedValue;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::kokewm::Launch;
use crate::nested_input::session_with_input_launched;
use crate::nested_session::NestedSession;
use crate::pattern_window::{self, PatternWindow};
use crate::screen;
use crate::sway::STILL_ANIMATIONS;

const SCREENSHOT: &str = "org.gnome.Shell.Screenshot";
const SCREENSHOT_PATH: &str = "/org/gnome/Shell/Screenshot";
const PORTAL_BACKEND: &str = "org.freedesktop.impl.portal.desktop.gnome";
/// GDBus's name of GIO's `G_IO_ERROR_CANCELLED`: GNOME Shell's answer to a cancelled
/// `PickColor`, as to every cancelled pick (koke-dbus's `PICK_CANCELLED`).
const CANCELLED: &str = "org.gtk.GDBus.UnmappedGError.Quark._g_2dio_2derror_2dquark.Code19";
const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(50);
/// The pattern's pixel the user clicks (the window is at the origin, kokewm at scale 1).
const PIXEL: (u32, u32) = (37, 21);

/// A connection to the session bus at `address`.
fn connect(address: &str) -> zbus::blocking::Connection {
    zbus::blocking::connection::Builder::address(address)
        .and_then(|b| b.build())
        .expect("a connection to the sandbox's session bus")
}

/// What `PickColor` answers: its dictionary, or its error's name.
type ColorAnswer = Result<HashMap<String, OwnedValue>, String>;

/// Calls `Shell.Screenshot.PickColor()` on `conn` on a thread of its own (the call waits for
/// the user): its answer comes on the receiver.
fn pick_color(conn: &zbus::blocking::Connection) -> mpsc::Receiver<ColorAnswer> {
    let conn = conn.clone();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let answer = conn
            .call_method(
                Some(SCREENSHOT),
                SCREENSHOT_PATH,
                Some(SCREENSHOT),
                "PickColor",
                &(),
            )
            .and_then(|reply| reply.body().deserialize())
            .map_err(|e| match e {
                zbus::Error::MethodError(name, _, _) => name.to_string(),
                e => format!("failed: {e}"),
            });
        let _ = tx.send(answer);
    });
    rx
}

/// Waits until kokewm logged its `n`th pick's start.
fn wait_for_pick(s: &NestedSession, n: usize) {
    let started = poll(TIMEOUT, POLL, || {
        (s.kokewm.log().matches("a pick starts").count() >= n).then_some(())
    });
    assert!(started.is_some(), "kokewm's pick {n} did not start");
}

#[test]
fn nested_screenshot_pick_color() {
    let artifacts = Artifacts::new("nested_screenshot_pick_color");
    let config = artifacts.path("config");
    fs::create_dir(&config).expect("kokewm's configuration directory");
    fs::write(
        config.join("config.toml"),
        format!("[ime]\nenabled = false\n\n[portal]\nmutter = true\n{STILL_ANIMATIONS}"),
    )
    .expect("kokewm's configuration");
    let config = config.to_str().expect("a UTF-8 path").to_owned();
    let mut s = session_with_input_launched(
        artifacts,
        &["--config-dir", &config],
        Launch::default(),
        |_| {},
    );
    let address = s
        .sway
        .sandbox()
        .bus_address()
        .into_string()
        .expect("a UTF-8 address");
    let backend = connect(&address);
    let bus = zbus::blocking::fdo::DBusProxy::new(&backend).expect("the bus");
    let published = poll(TIMEOUT, POLL, || {
        bus.name_has_owner(SCREENSHOT.try_into().expect("a name"))
            .ok()
            .filter(|owned| *owned)
    });
    assert!(published.is_some(), "kokewm publishes {SCREENSHOT}");
    backend
        .request_name(PORTAL_BACKEND)
        .expect("the portal backend's name");

    // The cursor stays off the pattern until the click.
    s.sway
        .input()
        .pointer_at(1500.0, 900.0)
        .expect("the pointer away");
    let _window = PatternWindow::open(&s.kokewm, 1);
    let expected = pattern_window::expected();
    // The pattern at the origin, pixel for pixel (the cursor shows elsewhere).
    screen::wait_until(&s.sway, TIMEOUT, |screen| {
        screen.diff_at(&expected, (0, 0)).is_exact()
    })
    .unwrap_or_else(|last| {
        panic!(
            "the pattern is not shown: {}",
            last.diff_at(&expected, (0, 0))
        )
    });

    let answer = pick_color(&backend);
    wait_for_pick(&s, 1);
    let (x, y) = PIXEL;
    s.sway
        .input()
        .click(f64::from(x) + 0.5, f64::from(y) + 0.5)
        .expect("a click");
    let picked = answer
        .recv_timeout(TIMEOUT)
        .expect("PickColor answers")
        .unwrap_or_else(|e| panic!("PickColor failed: {e}"));
    let color: (f64, f64, f64) = picked
        .get("color")
        .cloned()
        .expect("a color")
        .try_into()
        .expect("(ddd)");
    let [r, g, b] = expected.pixel(x, y).map(|c| f64::from(c) / 255.0);
    assert_eq!(color, (r, g, b), "the pixel's codes over 255");
    assert_eq!(picked.len(), 1, "the color alone: {picked:?}");

    let answer = pick_color(&backend);
    wait_for_pick(&s, 2);
    s.sway.input().key_combo(&[KEY_ESC]).expect("Escape");
    let cancelled = answer.recv_timeout(TIMEOUT).expect("PickColor answers");
    assert_eq!(
        cancelled.map(|_| ()),
        Err(CANCELLED.to_owned()),
        "a cancel is the call's error"
    );
    drop(backend);
    s.close_from_host();
}
