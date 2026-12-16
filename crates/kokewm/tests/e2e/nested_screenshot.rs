// SPDX-License-Identifier: GPL-3.0-or-later
//! `org.gnome.Shell.Screenshot` of a nested kokewm on its sandbox's session bus (m3-plan
//! P6a, 3 の 46; the golden of the screen in a PNG): the portal backend's shot is written
//! into a new file under HOME (the sandbox has no pictures directory) and shows the
//! screen pixel for pixel (the pattern window at the origin, nothing else); another caller
//! is refused; a second shot is a new file.
//!
//! And the whole path of an application's screenshot (m3-plan P6a, P7, 6.1's
//! `nested_screenshot_portal`): xdg-desktop-portal and xdg-desktop-portal-gnome, activated
//! on the sandbox's bus with the environment kokewm gives its children (its session's
//! `XDG_SESSION_TYPE` and `XDG_CURRENT_DESKTOP`) and `data/kokewm-portals.conf`, take a
//! non-interactive screenshot the permission store allows through kokewm's faces.
//!
//! Both wait for the pattern on the gles2 host's screen first: a wait that misses passes only
//! as a host composite anomaly (`recomposite`'s diagnosis, as `nested_pattern`'s; J-6523's
//! black screen), and the screenshots themselves are compared exactly either way.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::Path;
use std::time::Duration;

use kokewm_core::testkit::sandbox::SandboxDir;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use crate::anomaly_log::AnomalyLog;
use crate::artifacts::Artifacts;
use crate::capture_log::CaptureLog;
use crate::deadline::poll;
use crate::image::RgbImage;
use crate::kokewm::Launch;
use crate::nested_session::{Host, NestedSession};
use crate::pattern_window::{self, PatternWindow, Shown, shows_exactly};
use crate::recomposite;
use crate::sway::STILL_ANIMATIONS;
use crate::sway::{HeadlessSway, HostRenderer};
use crate::xdp_gnome::portal_services;

const SCREENSHOT: &str = "org.gnome.Shell.Screenshot";
const SCREENSHOT_PATH: &str = "/org/gnome/Shell/Screenshot";
const PORTAL_BACKEND: &str = "org.freedesktop.impl.portal.desktop.gnome";
const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(50);

/// The PNG at `path` (RGBA, m6-plan 3 の 56), as an RGB image: every pixel of it opaque
/// (each is an output's).
pub(crate) fn read_png(path: &Path) -> RgbImage {
    let (width, height, rgba) = read_rgba(path);
    assert!(
        rgba.as_chunks::<4>().0.iter().all(|p| p[3] == u8::MAX),
        "{}: an output shows every pixel",
        path.display()
    );
    RgbImage::from_fn(width, height, |x, y| {
        let at = ((y * width + x) * 4) as usize;
        [rgba[at], rgba[at + 1], rgba[at + 2]]
    })
}

/// The PNG at `path`: its size and its RGBA rows.
pub(crate) fn read_rgba(path: &Path) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(BufReader::new(File::open(path).expect("the PNG")));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut buf = vec![0; reader.output_buffer_size().expect("a size")];
    let info = reader.next_frame(&mut buf).expect("its picture");
    assert_eq!(info.color_type, png::ColorType::Rgba);
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

/// A connection to the session bus at `address`.
fn connect(address: &str) -> zbus::blocking::Connection {
    zbus::blocking::connection::Builder::address(address)
        .and_then(|b| b.build())
        .expect("a connection to the sandbox's session bus")
}

/// `Shell.Screenshot.Screenshot(false, true, name)` on `conn`: the answer, or its error's
/// name.
fn screenshot(conn: &zbus::blocking::Connection, name: &str) -> Result<(bool, String), String> {
    conn.call_method(
        Some(SCREENSHOT),
        SCREENSHOT_PATH,
        Some(SCREENSHOT),
        "Screenshot",
        &(false, true, name),
    )
    .and_then(|reply| reply.body().deserialize())
    .map_err(|e| match e {
        zbus::Error::MethodError(name, _, _) => name.to_string(),
        e => format!("failed: {e}"),
    })
}

/// Waits until the host's screen shows the pattern `expected` at the origin, pixel for pixel,
/// and nothing else (every capture in `captures.log`): the screen. A wait that misses only
/// passes as a host composite anomaly, as `nested_pattern`'s does
/// ([`recomposite::tolerate`]): the recomposited screen.
///
/// # Panics
/// With the diagnosis, in every other case.
fn shows_pattern(s: &NestedSession, expected: &RgbImage) -> RgbImage {
    let mut captures = CaptureLog::new(&s.artifacts, "captures.log");
    let shows = |screen: &RgbImage| shows_exactly(screen, expected, (0, 0));
    recomposite::wait_counting(s, TIMEOUT, &mut captures, "show", shows).unwrap_or_else(|missed| {
        s.artifacts.write("screen.ppm", missed.last.to_ppm());
        let failure = format!(
            "the pattern is not shown: {}",
            Shown::of(&missed.last, expected)
        );
        let see = s.artifacts.dir().display();
        let diagnosed = recomposite::diagnose(s, &missed, &mut captures, shows)
            .unwrap_or_else(|e| panic!("{failure}; the recomposite failed: {e}; see {see}"));
        recomposite::tolerate(s, &failure, diagnosed, &AnomalyLog::shared())
            .unwrap_or_else(|report| panic!("{report}; see {see}"))
    })
}

#[test]
fn nested_shell_screenshot_golden() {
    let artifacts = Artifacts::new("nested_shell_screenshot_golden");
    let config = artifacts.path("config");
    fs::create_dir(&config).expect("kokewm's configuration directory");
    fs::write(
        config.join("config.toml"),
        format!("[ime]\nenabled = false\n\n[portal]\nmutter = true\n{STILL_ANIMATIONS}"),
    )
    .expect("kokewm's configuration");
    let config = config.to_str().expect("a UTF-8 path").to_owned();
    let mut s = NestedSession::start(
        artifacts,
        Host::full_hd(HostRenderer::Gles2, 1.0),
        &["--config-dir", &config],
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

    let _window = PatternWindow::open(&s.kokewm, 1);
    let expected = pattern_window::expected();
    let shown = shows_pattern(&s, &expected);

    let other = connect(&address);
    assert_eq!(
        screenshot(&other, "Screenshot"),
        Err("org.freedesktop.DBus.Error.AccessDenied".to_owned()),
        "only the portal backend is answered"
    );
    backend
        .request_name(PORTAL_BACKEND)
        .expect("the portal backend's name");
    let home = s.sway.dir(SandboxDir::Home);
    let first = screenshot(&backend, "Screenshot").expect("a screenshot");
    assert_eq!(
        first,
        (
            true,
            home.join("Screenshot.png")
                .to_str()
                .expect("UTF-8")
                .to_owned()
        )
    );
    let shot = read_png(Path::new(&first.1));
    assert_eq!(
        (shot.width(), shot.height()),
        (shown.width(), shown.height()),
        "kokewm's output fills the host's"
    );
    assert!(
        shows_exactly(&shot, &expected, (0, 0)),
        "the screenshot is not the screen: {}",
        Shown::of(&shot, &expected)
    );
    fs::copy(&first.1, s.artifacts.path("Screenshot.png")).expect("kept");
    let second = screenshot(&backend, "Screenshot.png").expect("a second screenshot");
    assert_eq!(
        second.1,
        home.join("Screenshot-1.png").to_str().expect("UTF-8")
    );
    assert_eq!(
        screenshot(&backend, "../Screenshot"),
        Err("org.freedesktop.DBus.Error.InvalidArgs".to_owned())
    );
    drop(backend);
    s.close_from_host();
}

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const PORTAL_SCREENSHOT: &str = "org.freedesktop.portal.Screenshot";
const PERMISSION_STORE: &str = "org.freedesktop.impl.portal.PermissionStore";
const PERMISSION_STORE_PATH: &str = "/org/freedesktop/impl/portal/PermissionStore";
/// How long the portal may take: its activation, xdp-gnome's start, and the shot.
const PORTAL_TIMEOUT: Duration = Duration::from_secs(60);

/// Waits until `name` has an owner on `bus`.
fn wait_for_name(bus: &zbus::blocking::fdo::DBusProxy<'_>, name: &str) {
    let owned = poll(TIMEOUT, POLL, || {
        bus.name_has_owner(name.try_into().expect("a name"))
            .ok()
            .filter(|owned| *owned)
    });
    assert!(owned.is_some(), "{name} has no owner");
}

#[test]
fn nested_screenshot_portal() {
    let artifacts = Artifacts::new("nested_screenshot_portal");
    let mut sway =
        HeadlessSway::start_with_services(HostRenderer::Gles2, 1920, 1080, 1.0, &portal_services());
    sway.keep_logs_in(artifacts.dir());
    let portals = sway.dir(SandboxDir::Config).join("xdg-desktop-portal");
    fs::create_dir_all(&portals).expect("the portals' configuration directory");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/kokewm-portals.conf"),
        portals.join("kokewm-portals.conf"),
    )
    .expect("the portals' sample, installed");
    let config = artifacts.path("config");
    fs::create_dir(&config).expect("kokewm's configuration directory");
    fs::write(
        config.join("config.toml"),
        format!("[ime]\nenabled = false\n\n[portal]\nmutter = true\n{STILL_ANIMATIONS}"),
    )
    .expect("kokewm's configuration");
    let config = config.to_str().expect("a UTF-8 path").to_owned();
    let activated = artifacts.path("activated");
    // kokewm's child passes its own session's variables on to the bus's activations, as the
    // import does in kokeWM's own session.
    let activate = format!(
        "dbus-update-activation-environment WAYLAND_DISPLAY XDG_CURRENT_DESKTOP \
         XDG_SESSION_TYPE && touch '{}'",
        activated.display()
    );
    let mut s = NestedSession::start_in(
        sway,
        artifacts,
        &["--config-dir", &config, "--run", &activate],
        Launch::default(),
    );
    let address = s
        .sway
        .sandbox()
        .bus_address()
        .into_string()
        .expect("a UTF-8 address");
    let app = connect(&address);
    let bus = zbus::blocking::fdo::DBusProxy::new(&app).expect("the bus");
    wait_for_name(&bus, SCREENSHOT);
    let done = poll(TIMEOUT, POLL, || activated.exists().then_some(()));
    assert!(
        done.is_some(),
        "kokewm's child updated the activation environment"
    );

    let _window = PatternWindow::open(&s.kokewm, 1);
    let expected = pattern_window::expected();
    shows_pattern(&s, &expected);

    // What the user's "Allow" leaves: host applications may take screenshots unasked.
    app.call_method(
        Some(PERMISSION_STORE),
        PERMISSION_STORE_PATH,
        Some(PERMISSION_STORE),
        "SetPermission",
        &("screenshot", true, "screenshot", "", vec!["yes"]),
    )
    .expect("the permission store");

    let sender = app
        .unique_name()
        .expect("a unique name")
        .trim_start_matches(':')
        .replace('.', "_");
    let token = "kokewm_e2e_1";
    let request = format!("{PORTAL_PATH}/request/{sender}/{token}");
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .and_then(|b| b.member("Response"))
        .and_then(|b| b.path(request.as_str()))
        .expect("a match rule")
        .build();
    let mut responses = zbus::blocking::MessageIterator::for_match_rule(rule, &app, None)
        .expect("the request's responses");
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("handle_token", Value::from(token));
    options.insert("interactive", Value::from(false));
    let handle: OwnedObjectPath = app
        .call_method(
            Some(PORTAL),
            PORTAL_PATH,
            Some(PORTAL_SCREENSHOT),
            "Screenshot",
            &("", options),
        )
        .expect("the portal's Screenshot")
        .body()
        .deserialize()
        .expect("a request");
    assert_eq!(handle.as_str(), request);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let answer = responses.next().map(|message| {
            message.map_err(|e| e.to_string()).and_then(|m| {
                m.body()
                    .deserialize::<(u32, HashMap<String, OwnedValue>)>()
                    .map_err(|e| e.to_string())
            })
        });
        let _ = tx.send(answer);
    });
    let (code, results) = rx
        .recv_timeout(PORTAL_TIMEOUT)
        .expect("a Response within the timeout")
        .expect("a Response")
        .expect("its body");
    assert_eq!(code, 0, "the screenshot succeeds: {results:?}");
    let uri: String = results
        .get("uri")
        .and_then(|v| String::try_from(v.clone()).ok())
        .expect("the screenshot's uri");
    let home = s.sway.dir(SandboxDir::Home);
    let path = uri.strip_prefix("file://").expect("a file uri");
    assert_eq!(Path::new(path), home.join("Screenshot.png"));
    let shot = read_png(Path::new(path));
    assert!(
        shows_exactly(&shot, &expected, (0, 0)),
        "the portal's screenshot is not the screen: {}",
        Shown::of(&shot, &expected)
    );
    fs::copy(path, s.artifacts.path("Screenshot.png")).expect("kept");
    drop(app);
    s.close_from_host();
}
