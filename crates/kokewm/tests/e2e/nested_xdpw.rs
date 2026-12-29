// SPDX-License-Identifier: GPL-3.0-or-later
//! m3-plan P1's e2e: the interim screen cast path, xdg-desktop-portal-wlr (xdpw 0.8.4) over
//! kokeWM's ext-image-copy-capture, behind xdg-desktop-portal 1.22.1, all on the private
//! session bus of a headless sway with kokewm nested in it and a private PipeWire. The test
//! plays the application: it asks the ScreenCast portal for a session of a monitor (xdpw
//! picks kokewm's only output without a chooser: its configuration in the sandbox), and a
//! consumer of its own (koke-pipewire's test reader) links itself to the node the portal
//! gives and reads the frames: their sequence numbers (xdpw's) have no gap. Nothing reaches
//! the user's bus, portal or PipeWire.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use koke_pipewire::testing::{ReadFrame, Reader};
use koke_pipewire::{
    ARGB8888, ClientConfig, FormatOffer, PipeWire, PipeWireRemote, StreamOffer, XRGB8888,
};
use kokewm_core::testkit::daemons::PrivatePipeWire;
use kokewm_core::testkit::sandbox::SandboxDir;
use nix::sys::signal::Signal;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Str};

use crate::artifacts::Artifacts;
use crate::deadline::{Deadline, poll};
use crate::kokewm::{Kokewm, Launch};
use crate::sway::{HeadlessSway, HostRenderer};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SCREEN_CAST: &str = "org.freedesktop.portal.ScreenCast";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
/// The portals' choice in the sandbox: xdpw for the screen capture, nothing else.
const PORTALS_CONF: &str = "[preferred]\ndefault=none\n\
    org.freedesktop.impl.portal.ScreenCast=wlr\norg.freedesktop.impl.portal.Screenshot=wlr\n";
/// xdpw's configuration: no chooser, kokewm's nested output.
const XDPW_CONF: &str = "[screencast]\nchooser_type=none\noutput_name=nested-1\nmax_fps=60\n";
/// How long a portal request may take (the portal and xdpw are activated by the first).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the reader reads.
const READ: Duration = Duration::from_secs(5);
/// The frames read at least (the output's content changes at each frame of its debug
/// scene; xdpw copies at most 60 a second).
const AT_LEAST: usize = 60;
const EXIT_TIMEOUT: Duration = Duration::from_secs(20);

type Props = HashMap<String, OwnedValue>;

/// The portal stack the session bus activates: the frontend, xdpw and the permission store.
fn portal_services() -> Vec<(String, String)> {
    [
        (
            "org.freedesktop.portal.Desktop",
            "/usr/lib/xdg-desktop-portal",
        ),
        (
            "org.freedesktop.impl.portal.desktop.wlr",
            "/usr/lib/xdg-desktop-portal-wlr",
        ),
        (
            "org.freedesktop.impl.portal.PermissionStore",
            "/usr/lib/xdg-permission-store",
        ),
    ]
    .map(|(name, exec)| (name.to_owned(), exec.to_owned()))
    .to_vec()
}

/// The application's side of the portal, on the session's bus.
struct App {
    conn: zbus::blocking::Connection,
    /// The request paths' sender part: the unique name, `:` dropped and `.` as `_`.
    sender: String,
    tokens: u32,
}

impl App {
    fn connect(address: &str) -> Self {
        let conn = zbus::blocking::connection::Builder::address(address)
            .and_then(|b| b.build())
            .expect("a connection to the private bus");
        let sender = conn
            .unique_name()
            .expect("a unique name")
            .trim_start_matches(':')
            .replace('.', "_");
        Self {
            conn,
            sender,
            tokens: 0,
        }
    }

    /// Calls the ScreenCast portal's `method` with `body` (its options last, which this
    /// call gives a fresh `handle_token`), and waits for its request's `Response`: the
    /// results, if it succeeded.
    fn request<B>(&mut self, method: &str, body: impl FnOnce(Props) -> B) -> Props
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        self.tokens += 1;
        let token = format!("kokewm{}", self.tokens);
        let path = format!("{PORTAL_PATH}/request/{}/{token}", self.sender);
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(REQUEST)
            .and_then(|r| r.member("Response"))
            .and_then(|r| r.path(ObjectPath::try_from(path.as_str())?))
            .expect("a match rule")
            .build();
        let mut responses = zbus::blocking::MessageIterator::for_match_rule(rule, &self.conn, None)
            .expect("the request's response");
        let options: Props = [("handle_token".to_owned(), text(&token))].into();
        self.conn
            .call_method(
                Some(PORTAL),
                PORTAL_PATH,
                Some(SCREEN_CAST),
                method,
                &body(options),
            )
            .unwrap_or_else(|e| panic!("ScreenCast.{method}: {e}"));
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let response = responses
                .next()
                .map(|m| m.and_then(|m| m.body().deserialize::<(u32, Props)>()));
            let _ = tx.send(response);
        });
        let (code, results) = match rx.recv_timeout(REQUEST_TIMEOUT) {
            Ok(Some(Ok(response))) => response,
            other => panic!("no response to ScreenCast.{method}: {other:?}"),
        };
        assert_eq!(code, 0, "ScreenCast.{method} was refused: {results:?}");
        results
    }
}

fn text(value: &str) -> OwnedValue {
    OwnedValue::from(Str::from(value.to_owned()))
}

/// m3-plan P1: xdpw's screen cast of kokewm's output reaches a private consumer, every
/// frame in sequence.
#[test]
#[ignore = "full tier (the portal stack, xdpw and a sway): scripts/check-gpu.sh --tier full"]
fn nested_xdpw_screencast() {
    let artifacts = Artifacts::new("nested_xdpw_screencast");
    let mut sway =
        HeadlessSway::start_with_services(HostRenderer::Gles2, 1280, 720, 1.0, &portal_services());
    sway.keep_logs_in(artifacts.dir());
    let pipewire = PrivatePipeWire::start(sway.sandbox()).expect("a private PipeWire");
    let config = sway.dir(SandboxDir::Config);
    for (file, text) in [
        ("xdg-desktop-portal/kokewm-portals.conf", PORTALS_CONF),
        ("xdg-desktop-portal-wlr/kokeWM", XDPW_CONF),
    ] {
        let path = config.join(file);
        fs::create_dir_all(path.parent().expect("a directory")).expect("the directory");
        fs::write(&path, text).expect("the configuration");
    }
    let launch = Launch {
        wire_log: false,
        commit_trace: false,
        ..Launch::default()
    };
    let mut kokewm = Kokewm::start(
        &sway,
        &artifacts,
        &[
            "--backend",
            "nested",
            "--debug-invert-moving",
            "256,256",
            "--validation",
            "fatal",
        ],
        launch,
    );

    let address = sway
        .sandbox()
        .bus_address()
        .into_string()
        .expect("a UTF-8 address");
    let mut app = App::connect(&address);
    // What kokeWM's environment import gives the portals in a session (m3-plan P7), here
    // by hand: kokewm's display, the desktop's name and the sandbox's PipeWire.
    let mut activation: HashMap<String, String> = [
        ("WAYLAND_DISPLAY", kokewm.socket().to_owned()),
        ("XDG_CURRENT_DESKTOP", "kokeWM".to_owned()),
        ("XDG_SESSION_TYPE", "wayland".to_owned()),
    ]
    .map(|(k, v)| (k.to_owned(), v))
    .into();
    for (var, value) in pipewire.env() {
        activation.insert(var.to_owned(), value.into_string().expect("UTF-8"));
    }
    zbus::blocking::fdo::DBusProxy::new(&app.conn)
        .expect("the bus's proxy")
        .update_activation_environment(
            activation
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect(),
        )
        .expect("the activation environment");

    let results = app.request("CreateSession", |mut options| {
        options.insert("session_handle_token".to_owned(), text("kokewm"));
        (options,)
    });
    let session: String = results
        .get("session_handle")
        .and_then(|v| <&str>::try_from(v).ok())
        .expect("a session handle")
        .to_owned();
    let session_path = OwnedObjectPath::try_from(session.clone()).expect("a path");
    app.request("SelectSources", |mut options| {
        options.insert("types".to_owned(), OwnedValue::from(1_u32));
        (session_path.clone(), options)
    });
    let results = app.request("Start", |options| (session_path.clone(), "", options));
    let streams: Vec<(u32, Props)> = results
        .get("streams")
        .and_then(|v| v.try_clone().ok())
        .and_then(|v| Vec::<(u32, Props)>::try_from(v).ok())
        .expect("the streams");
    let node = streams.first().expect("a stream").0;

    let remote = PipeWireRemote::new(pipewire.remote()).expect("an absolute socket");
    let client_config = client_config(&pipewire);
    let reader = thread::spawn(move || read(remote, client_config, node));
    let frames = reader.join().expect("the reader");
    let seqs: Vec<u64> = frames
        .iter()
        .map(|f| f.seq.expect("xdpw's header"))
        .collect();
    let gaps = seqs.windows(2).filter(|w| w[1] != w[0] + 1).count();
    assert_eq!(gaps, 0, "{seqs:?}");
    assert!(seqs.len() >= AT_LEAST, "{} frames", seqs.len());
    // CP-M3-2 F2-7: the frames are kokewm's output, which the moving scene changes.
    let size = frames[0].size;
    assert!(
        size >= 1280 * 4 * 720 && frames.iter().all(|f| f.size == size),
        "each frame fills its buffer: {size} bytes"
    );
    assert!(
        frames.iter().all(|f| f.sample.is_some()),
        "the reader maps every frame"
    );
    let mut samples: Vec<u64> = frames.iter().filter_map(|f| f.sample).collect();
    samples.sort_unstable();
    samples.dedup();
    assert!(samples.len() >= 2, "the moving scene changes the frames");

    app.conn
        .call_method(Some(PORTAL), session.as_str(), Some(SESSION), "Close", &())
        .expect("the session closes");
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    assert!(pipewire.devices().expect("its descriptors").is_empty());
}

/// The clients' configuration of `pipewire`.
fn client_config(pipewire: &PrivatePipeWire) -> PathBuf {
    let dir: OsString = pipewire
        .env()
        .into_iter()
        .find(|(var, _)| *var == "PIPEWIRE_CONFIG_DIR")
        .map(|(_, dir)| dir)
        .expect("the clients' configuration");
    Path::new(&dir).join("client.conf")
}

/// Reads the stream of `node` for [`READ`]: each frame.
fn read(remote: PipeWireRemote, config: PathBuf, node: u32) -> Vec<ReadFrame> {
    let pipewire = PipeWire::connect(&remote, &ClientConfig::File(config)).expect("a PipeWire");
    let accepts = StreamOffer {
        width: 1280,
        height: 720,
        sizes: None,
        max_fps: 60,
        formats: [XRGB8888, ARGB8888]
            .map(|fourcc| FormatOffer {
                fourcc,
                modifiers: Vec::new(),
            })
            .to_vec(),
        cursor: false,
    };
    let mut reader =
        Reader::new(&pipewire, "kokewm-e2e-reader", &accepts, false).expect("a reader");
    let placed = poll(Duration::from_secs(10), Duration::from_millis(1), || {
        pipewire.dispatch().expect("a dispatch");
        reader.node()
    });
    assert!(placed.is_some(), "the reader's node is not placed");
    reader.link(node).expect("a link");
    let deadline = Deadline::after(READ);
    let mut frames = Vec::new();
    while !deadline.passed() && reader.ended().is_none() {
        pipewire.dispatch().expect("a dispatch");
        frames.extend(reader.take_frames());
        thread::sleep(Duration::from_millis(1));
    }
    assert!(reader.ended().is_none(), "{:?}", reader.ended());
    frames
}
