// SPDX-License-Identifier: GPL-3.0-or-later
//! The pictures of `Shell.Screenshot` on a headless kokewm of two outputs (m6-plan 3 の 56;
//! X3's rows): an area across outputs of the scales 1 and 1.5 is a PNG at 1.5 whose pixels
//! of the first output are resampled linearly (its window's edges take the colors in
//! between), transparent where no output is; and the picture's limits at their edge (a side
//! of 16,384 pixels is taken, 16,385 is the call's error before anything is drawn).
//!
//! `ScreenshotArea` and `Screenshot` make their pictures with the same composition as an
//! `InteractiveScreenshot` (`app::screenshot`), whose pick needs a pointer: the headless
//! backend has none, and the nested one a single output (`nested_screenshot_pick`).

use std::fs;
use std::path::Path;
use std::time::Duration;

use kokewm_core::testkit::daemons::{BusKind, PrivateBus};
use kokewm_core::testkit::sandbox::SandboxDir;
use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::headless::HeadlessSession;
use crate::input_client::InputClient;
use crate::kokewm::{Kokewm, Launch};
use crate::nested_screenshot::read_rgba;

const SCREENSHOT: &str = "org.gnome.Shell.Screenshot";
const SCREENSHOT_PATH: &str = "/org/gnome/Shell/Screenshot";
const PORTAL_BACKEND: &str = "org.freedesktop.impl.portal.desktop.gnome";
/// kokewm's configuration: its Mutter faces, nothing animated (a window's opening would
/// still be on its way in the picture).
const CONFIG: &str = concat!(
    "[ime]\nenabled = false\n\n[portal]\nmutter = true\n",
    crate::sway::still_animations!()
);
const TIMEOUT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(20);
const EXIT_TIMEOUT: Duration = Duration::from_secs(20);

/// A headless kokewm of `outputs` with its Mutter faces on a private session bus, and the
/// portal backend's connection to that bus once the screenshot face is there.
fn start(
    name: &str,
    outputs: &str,
) -> (
    Artifacts,
    HeadlessSession,
    PrivateBus,
    Kokewm,
    zbus::blocking::Connection,
) {
    let artifacts = Artifacts::new(name);
    let session = HeadlessSession::start();
    let bus = PrivateBus::start(session.sandbox(), BusKind::Session, &[]).expect("a private bus");
    let config = session
        .sandbox()
        .dir(SandboxDir::Config)
        .join("kokewm/config.toml");
    fs::write(config, CONFIG).expect("kokewm's configuration");
    let args = [
        "--backend",
        "headless",
        "--outputs",
        outputs,
        "--validation",
        "fatal",
        "--census-check",
    ];
    let launch = Launch {
        wire_log: false,
        commit_trace: false,
        ..Launch::default()
    };
    let kokewm = Kokewm::start(&session, &artifacts, &args, launch);
    let address = bus.address().to_str().expect("UTF-8").to_owned();
    let conn = zbus::blocking::connection::Builder::address(address.as_str())
        .and_then(|b| b.build())
        .expect("a connection to the private bus");
    let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).expect("the bus's proxy");
    let published = poll(TIMEOUT, POLL, || {
        dbus.name_has_owner(SCREENSHOT.try_into().ok()?)
            .ok()
            .filter(|owned| *owned)
    });
    assert!(published.is_some(), "kokewm publishes {SCREENSHOT}");
    conn.request_name(PORTAL_BACKEND)
        .expect("the backend's name");
    (artifacts, session, bus, kokewm, conn)
}

/// The answer of `method` with `body` on `conn`, or its error's name and message.
fn shot<B>(
    conn: &zbus::blocking::Connection,
    method: &str,
    body: &B,
) -> Result<(bool, String), String>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    conn.call_method(
        Some(SCREENSHOT),
        SCREENSHOT_PATH,
        Some(SCREENSHOT),
        method,
        body,
    )
    .and_then(|reply| reply.body().deserialize())
    .map_err(|e| match e {
        zbus::Error::MethodError(name, message, _) => {
            format!("{name}: {}", message.unwrap_or_default())
        }
        e => format!("failed: {e}"),
    })
}

/// The RGBA of the picture's pixel `(x, y)`.
fn rgba((width, _, bytes): &(u32, u32, Vec<u8>), x: u32, y: u32) -> [u8; 4] {
    let at = ((y * width + x) * 4) as usize;
    bytes[at..at + 4].try_into().expect("a pixel")
}

/// Ends kokewm as a session's end does, cleanly.
fn stop(mut kokewm: Kokewm) {
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}

/// m6-plan X3 (e2e; 3 の 56): an area across a 640x480 output at scale 1 and a 600x480 one
/// at 1.5 right of it (400x320 logical) is a picture at 1.5 (900x450 for 600x300 logical):
/// the white window at the first output's top left as it is, its edges resampled to the
/// grays in between; the second output's black opaque; transparent below the second output,
/// where no output is.
#[test]
fn headless_screenshot_area_across_scales() {
    let (artifacts, _session, _bus, kokewm, conn) = start(
        "headless_screenshot_area_across_scales",
        "640x480@60,600x480@60:1.5",
    );
    let mut window = InputClient::connect(&kokewm);
    window.map((300, 200));

    let (taken, path) = shot(
        &conn,
        "ScreenshotArea",
        &(200, 100, 600, 300, false, "Screenshot"),
    )
    .expect("the area's picture");
    assert!(taken);
    fs::copy(&path, artifacts.path("area.png")).expect("kept");
    let picture = read_rgba(Path::new(&path));
    assert_eq!((picture.0, picture.1), (900, 450), "600x300 logical at 1.5");
    // A picture pixel's centre is the desktop's (200 + (x + 0.5) / 1.5, 100 + (y + 0.5) / 1.5).
    assert_eq!(
        rgba(&picture, 75, 75),
        [255; 4],
        "the window, at (250, 150)"
    );
    assert_eq!(
        rgba(&picture, 450, 300),
        [0, 0, 0, 255],
        "the first output's black"
    );
    assert_eq!(
        rgba(&picture, 750, 100),
        [0, 0, 0, 255],
        "the second output's black"
    );
    assert_eq!(
        rgba(&picture, 750, 375),
        [0; 4],
        "no output below the second"
    );
    assert_eq!(rgba(&picture, 700, 400), [0; 4], "nor at (667, 367)");
    let edge: Vec<[u8; 4]> = (140..160).map(|x| rgba(&picture, x, 75)).collect();
    assert!(
        edge.iter().any(|p| p[0] > 0 && p[0] < 255 && p[3] == 255),
        "the window's right edge (300 logical) is resampled: {edge:?}"
    );
    assert!(
        edge.iter().all(|p| p[0] == p[1] && p[1] == p[2]),
        "grays: {edge:?}"
    );
    drop(window);
    drop(conn);
    stop(kokewm);
}

/// m6-plan 3 の 56 at its edge (e2e): on a desktop 16,385 logical pixels wide at scale 1
/// (outputs of 16,000 and 385 side by side), an area 16,384 wide is a picture of 16,384
/// pixels, and the whole screen (16,385) is the call's error, refused before anything is
/// drawn; kokewm answers the next shot as before.
#[test]
fn headless_screenshot_limits_at_their_edge() {
    let (_artifacts, _session, _bus, kokewm, conn) = start(
        "headless_screenshot_limits_at_their_edge",
        "16000x4@60,385x4@60",
    );
    let (taken, path) = shot(
        &conn,
        "ScreenshotArea",
        &(0, 0, 16_384, 4, false, "Screenshot"),
    )
    .expect("a picture 16,384 wide");
    assert!(taken);
    let picture = read_rgba(Path::new(&path));
    assert_eq!((picture.0, picture.1), (16_384, 4));
    assert!(
        picture.2.as_chunks::<4>().0.iter().all(|p| p[3] == 255),
        "both outputs show it"
    );

    let refused = shot(&conn, "Screenshot", &(false, false, "Screenshot"));
    let error = refused.expect_err("a picture 16,385 wide is refused");
    assert!(
        error.starts_with("org.freedesktop.DBus.Error.Failed: ") && error.contains("16384"),
        "{error}"
    );
    let again = shot(
        &conn,
        "ScreenshotArea",
        &(16_000, 0, 385, 4, false, "Screenshot"),
    )
    .expect("the next shot");
    assert_eq!(read_rgba(Path::new(&again.1)).0, 385);
    drop(conn);
    stop(kokewm);
}
