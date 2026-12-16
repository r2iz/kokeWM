// SPDX-License-Identifier: GPL-3.0-or-later
//! The interactive screenshots of a nested kokewm on its sandbox's session bus (m6-plan X3,
//! X2; 4.6): the portal backend's `InteractiveScreenshot` waits for the user, who picks with
//! the host's virtual pointer and keyboard on kokewm's cover. Its three forms: an area
//! dragged out and taken with Enter, the window clicked, the screen clicked off every window,
//! each a new PNG at the output's scale (1.5: the host's) that shows the desktop as it was,
//! without the cover the screen shows meanwhile; Escape is `(false, "")`. `SelectArea`
//! answers the area dragged out in logical pixels, and its Escape is GNOME Shell's cancel
//! error.
//!
//! The host is sway's 1920x1080 output at scale 1.5 and kokeWM's window fills it at (0, 0):
//! a point of sway's layout is the same point of kokeWM's output (1280x720 logical). The
//! test window, white, is the built-in policy's first at (0, 0); the rest is kokeWM's black.

use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use kokewm_core::testkit::input_codes::{BTN_LEFT, KEY_ENTER, KEY_ESC};

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::image::{Rect, RgbImage};
use crate::input_client::InputClient;
use crate::kokewm::Launch;
use crate::nested_input::wait_for_host_events;
use crate::nested_screenshot::read_png;
use crate::nested_session::{Host, NestedSession};
use crate::screen;
use crate::sway::{HostRenderer, STILL_ANIMATIONS};

const SCREENSHOT: &str = "org.gnome.Shell.Screenshot";
const SCREENSHOT_PATH: &str = "/org/gnome/Shell/Screenshot";
const PORTAL_BACKEND: &str = "org.freedesktop.impl.portal.desktop.gnome";
/// GDBus's name of GIO's `G_IO_ERROR_CANCELLED`: GNOME Shell's answer to a cancelled
/// `SelectArea` (koke-dbus's `PICK_CANCELLED`).
const CANCELLED: &str = "org.gtk.GDBus.UnmappedGError.Quark._g_2dio_2derror_2dquark.Code19";
const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(50);
/// The host's scale, and so kokeWM's output's.
const SCALE: f64 = 1.5;
/// The test window's size in logical pixels.
const WINDOW: (i32, i32) = (400, 300);
/// Where the pointer waits while the screen is captured, in the output's bottom right
/// corner; kokewm draws its cursor there in the nested mode, inside [`CURSOR_CORNER`].
const ASIDE: (f64, f64) = (1270.0, 714.0);
/// The physical pixels the cursor may cover at [`ASIDE`].
const CURSOR_CORNER: Rect = Rect {
    x: 1890,
    y: 1056,
    w: 30,
    h: 24,
};

/// A connection to the sandbox's session bus that holds the portal backend's name, once
/// kokewm published its screenshot face.
fn portal_backend(s: &NestedSession) -> zbus::blocking::Connection {
    let address = s
        .sway
        .sandbox()
        .bus_address()
        .into_string()
        .expect("a UTF-8 address");
    let conn = zbus::blocking::connection::Builder::address(address.as_str())
        .and_then(|b| b.build())
        .expect("a connection to the sandbox's session bus");
    let bus = zbus::blocking::fdo::DBusProxy::new(&conn).expect("the bus");
    let published = poll(TIMEOUT, POLL, || {
        bus.name_has_owner(SCREENSHOT.try_into().expect("a name"))
            .ok()
            .filter(|owned| *owned)
    });
    assert!(published.is_some(), "kokewm publishes {SCREENSHOT}");
    conn.request_name(PORTAL_BACKEND)
        .expect("the portal backend's name");
    conn
}

/// Calls `method` of `Shell.Screenshot` without arguments on a thread of its own: the
/// call's answer, or its error's name.
fn ask<T>(
    conn: &zbus::blocking::Connection,
    method: &'static str,
) -> thread::JoinHandle<Result<T, String>>
where
    T: serde::de::DeserializeOwned + zbus::zvariant::Type + Send + 'static,
{
    let conn = conn.clone();
    thread::spawn(move || {
        conn.call_method(
            Some(SCREENSHOT),
            SCREENSHOT_PATH,
            Some(SCREENSHOT),
            method,
            &(),
        )
        .and_then(|reply| reply.body().deserialize())
        .map_err(|e| match e {
            zbus::Error::MethodError(name, _, _) => name.to_string(),
            e => format!("failed: {e}"),
        })
    })
}

/// The answer of `call`, which comes within [`TIMEOUT`].
fn answer<T>(call: thread::JoinHandle<T>) -> T {
    let done = poll(TIMEOUT, POLL, || call.is_finished().then_some(()));
    assert!(done.is_some(), "the call is answered");
    call.join().expect("the call's thread")
}

/// The path of a `file://` URI (each `%XX` decoded).
fn path_of(uri: &str) -> PathBuf {
    let encoded = uri.strip_prefix("file://").expect("a file URI");
    let mut bytes = Vec::new();
    let mut rest = encoded.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        if b == b'%' && tail.len() >= 2 {
            let hex = std::str::from_utf8(&tail[..2]).expect("hex");
            bytes.push(u8::from_str_radix(hex, 16).expect("a byte"));
            rest = &tail[2..];
        } else {
            bytes.push(b);
            rest = tail;
        }
    }
    PathBuf::from(String::from_utf8(bytes).expect("a UTF-8 path"))
}

/// The physical pixel of the logical point `(x, y)`.
fn physical((x, y): (f64, f64)) -> (u32, u32) {
    ((x * SCALE) as u32, (y * SCALE) as u32)
}

/// Whether the screen shows the window dimmed (at a point the pointer never comes near):
/// the pick's cover is up.
fn covered(screen: &RgbImage) -> bool {
    let (x, y) = physical((50.0, 250.0));
    let [r, g, b] = screen.pixel(x, y);
    r < 250 && r > 30 && r == g && g == b
}

/// Waits until the screen shows the pick's cover.
fn wait_for_cover(s: &NestedSession, what: &str) {
    let shown = screen::wait_until(&s.sway, TIMEOUT, covered);
    if let Err(last) = &shown {
        s.artifacts.write(&format!("{what}.ppm"), last.to_ppm());
    }
    assert!(shown.is_ok(), "{what}: the cover shows");
}

/// The pixels of `picture` that differ from `expected` at `at` of it, outside `skip` (of
/// `expected`), as `(x, y)` of `picture`.
fn differences(
    picture: &RgbImage,
    expected: &RgbImage,
    at: (u32, u32),
    skip: Option<Rect>,
) -> Vec<(u32, u32)> {
    let skipped = |x: u32, y: u32| {
        skip.is_some_and(|r| (r.x..r.x + r.w).contains(&x) && (r.y..r.y + r.h).contains(&y))
    };
    let mut out = Vec::new();
    for y in 0..picture.height() {
        for x in 0..picture.width() {
            let (ex, ey) = (at.0 + x, at.1 + y);
            if !skipped(ex, ey) && picture.pixel(x, y) != expected.pixel(ex, ey) {
                out.push((x, y));
            }
        }
    }
    out
}

/// A nested session at scale 1.5 with the host's input devices, kokewm's Mutter faces on
/// the sandbox's bus, and the white test window at (0, 0); the pointer aside.
fn session(name: &str) -> (NestedSession, InputClient) {
    let artifacts = Artifacts::new(name);
    let config = artifacts.path("config");
    fs::create_dir(&config).expect("kokewm's configuration directory");
    fs::write(
        config.join("config.toml"),
        format!("[ime]\nenabled = false\n\n[portal]\nmutter = true\n{STILL_ANIMATIONS}"),
    )
    .expect("kokewm's configuration");
    let config = config.to_str().expect("a UTF-8 path").to_owned();
    let mut sway = NestedSession::start_host(&artifacts, Host::full_hd(HostRenderer::Gles2, SCALE));
    sway.add_input_devices();
    let mut s = NestedSession::start_in(
        sway,
        artifacts,
        &["--config-dir", &config],
        Launch::default(),
    );
    wait_for_host_events(
        &s,
        &[("wl_keyboard", "enter", 1), ("wl_pointer", "enter", 1)],
    );
    let mut c = InputClient::connect(&s.kokewm);
    c.map(WINDOW);
    s.sway
        .input()
        .pointer_at(ASIDE.0, ASIDE.1)
        .expect("a motion");
    let window = Rect {
        x: 0,
        y: 0,
        w: 600,
        h: 450,
    };
    let shown = screen::wait_until(&s.sway, TIMEOUT, |screen| {
        screen.count_not([255; 3], window) == 0 && screen.pixel(700, 500) == [0; 3]
    });
    assert!(shown.is_ok(), "the white window shows at (0, 0)");
    (s, c)
}

/// m6-plan X3 (e2e): `InteractiveScreenshot`'s three forms at scale 1.5, each a new PNG of
/// the desktop as it was (no cover in it, though the screen shows it while the user picks),
/// and Escape's `(false, "")`.
#[test]
fn nested_interactive_screenshot_forms() {
    let (mut s, _c) = session("nested_interactive_screenshot_forms");
    let backend = portal_backend(&s);
    let before = screen::capture(&s.sway);
    s.artifacts.write("before.ppm", before.to_ppm());

    // The area: dragged out over the window's right edge, held, taken with Enter.
    let call = ask::<(bool, String)>(&backend, "InteractiveScreenshot");
    wait_for_cover(&s, "area");
    s.sway
        .input()
        .drag(BTN_LEFT, (300.0, 200.0), (500.0, 300.0))
        .expect("a drag");
    s.sway.input().key_combo(&[KEY_ENTER]).expect("Enter");
    let (taken, uri) = answer(call).expect("the area's picture");
    assert!(taken, "the area is taken");
    let area = read_png(&path_of(&uri));
    fs::copy(path_of(&uri), s.artifacts.path("area.png")).expect("kept");
    assert_eq!(
        (area.width(), area.height()),
        (300, 150),
        "200x100 logical pixels at 1.5"
    );
    let off = differences(&area, &before, physical((300.0, 200.0)), None);
    assert!(
        off.is_empty(),
        "the area is the desktop as it was: {} pixels differ, first {:?}",
        off.len(),
        off.first()
    );
    assert_eq!(area.pixel(10, 10), [255; 3], "the window, undimmed");
    assert_eq!(area.pixel(290, 10), [0; 3], "the desktop beside it");

    // The window: framed under the pointer, taken with a click.
    let call = ask::<(bool, String)>(&backend, "InteractiveScreenshot");
    wait_for_cover(&s, "window");
    s.sway.input().pointer_at(200.0, 150.0).expect("a motion");
    let framed = screen::wait_until(&s.sway, TIMEOUT, |screen| {
        !covered(screen) && screen.pixel(700, 500) == [0; 3]
    });
    assert!(framed.is_ok(), "the window under the pointer is undimmed");
    s.sway.input().click(200.0, 150.0).expect("a click");
    let (taken, uri) = answer(call).expect("the window's picture");
    assert!(taken);
    let window = read_png(&path_of(&uri));
    assert_eq!(
        (window.width(), window.height()),
        (600, 450),
        "the window at 1.5"
    );
    let whole = Rect {
        x: 0,
        y: 0,
        w: 600,
        h: 450,
    };
    assert_eq!(window.count_not([255; 3], whole), 0, "the window as it is");

    // The screen: a click off every window takes the output. The pointer leaves the window
    // first (the cover leaves the window under it undimmed, framed).
    s.sway.input().pointer_at(1000.0, 600.0).expect("a motion");
    let call = ask::<(bool, String)>(&backend, "InteractiveScreenshot");
    wait_for_cover(&s, "screen");
    s.sway.input().click(1000.0, 600.0).expect("a click");
    let (taken, uri) = answer(call).expect("the screen's picture");
    assert!(taken);
    let screen_shot = read_png(&path_of(&uri));
    assert_eq!((screen_shot.width(), screen_shot.height()), (1920, 1080));
    let off = differences(&screen_shot, &before, (0, 0), Some(CURSOR_CORNER));
    assert!(
        off.is_empty(),
        "the screen as it was: {} pixels differ, first {:?}",
        off.len(),
        off.first()
    );

    // Escape cancels: `(false, "")`, and the cover goes.
    let call = ask::<(bool, String)>(&backend, "InteractiveScreenshot");
    wait_for_cover(&s, "escape");
    s.sway.input().key_combo(&[KEY_ESC]).expect("Escape");
    assert_eq!(answer(call), Ok((false, String::new())));
    s.sway
        .input()
        .pointer_at(ASIDE.0, ASIDE.1)
        .expect("a motion");
    let uncovered = screen::wait_until(&s.sway, TIMEOUT, |screen| !covered(screen));
    assert!(uncovered.is_ok(), "the cover went");
    drop(backend);
    s.close_from_host();
}

/// m6-plan X2 (e2e): `SelectArea` answers the area dragged out in the desktop's logical
/// pixels (at scale 1.5), and a cancel is the call's error by GNOME Shell's name.
#[test]
fn nested_select_area() {
    let (mut s, _c) = session("nested_select_area");
    let backend = portal_backend(&s);

    let call = ask::<(i32, i32, i32, i32)>(&backend, "SelectArea");
    wait_for_cover(&s, "select");
    s.sway
        .input()
        .drag(BTN_LEFT, (100.0, 50.0), (300.0, 150.0))
        .expect("a drag");
    assert_eq!(answer(call), Ok((100, 50, 200, 100)));

    let call = ask::<(i32, i32, i32, i32)>(&backend, "SelectArea");
    wait_for_cover(&s, "cancel");
    s.sway.input().key_combo(&[KEY_ESC]).expect("Escape");
    assert_eq!(answer(call), Err(CANCELLED.to_owned()));
    drop(backend);
    s.close_from_host();
}
