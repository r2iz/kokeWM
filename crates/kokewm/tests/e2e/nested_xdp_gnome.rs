// SPDX-License-Identifier: GPL-3.0-or-later
//! m3-plan P7's e2e through xdg-desktop-portal-gnome (xdp-gnome): kokewm nested in a headless
//! sway serves its Mutter faces on the sandbox's session bus, which activates the portal stack
//! (xdg-desktop-portal, xdp-gnome and the permission store) with `data/kokewm-portals.conf`,
//! and kokewm casts to the sandbox's private PipeWire. The test plays the application, as
//! X5's scenario did against the fake Mutter
//! (`docs/research/evidence/m3-x5/contract/contract-app.txt`), and the user: it answers
//! xdp-gnome's dialog, which kokewm shows focused (a `PORTAL_DIALOG` connection's window,
//! ADR-024 decision 18), on the sway's virtual keyboard. Nothing reaches the user's bus,
//! portal, permission store or PipeWire.
//!
//! - `nested_xdp_gnome_window_cast` (CP-M3-2 F2-6): a window shared in the dialog is cast
//!   through `RecordWindow`; its frames reach a consumer in sequence, showing the window's
//!   new frames.
//! - `nested_xdp_gnome_switchable_share` (ADR-051): the item of the switchable share, last in
//!   the dialog's list of windows, casts black, then the two windows kokectl's requests turn
//!   it to, then black again, all in one stream.
//! - `nested_xdp_gnome_virtual_monitor` (ADR-051): the dialog's virtual monitor is an output of
//!   the size its consumer takes, there while it is shared; a window sent to it is in the
//!   frames, and is back on the monitor at the end.
//! - `nested_xdp_gnome_virtual_monitor_refused` (ADR-051): unless the configuration turns them
//!   on, a virtual monitor picked in the dialog fails the application's Start, also one
//!   remembered from when they were on, whose dialog comes again; the next share works.
//! - `nested_xdp_gnome_contract`: the calls of X5's record, with its outcomes: a ScreenCast
//!   through the dialog, again with its restore token and no dialog, a screenshot the
//!   permission store allows, and an interactive one the user cancels on kokewm's pick
//!   (m6-plan X1: xdp-gnome answers a cancel as it answered the refusal before, code 2).
//! - `nested_portal_restore_token`: m3-plan 2.2 の 3, three times each: the restore token
//!   outlives the application's restart (OBS's: a new connection), kokewm's restart (the
//!   monitor is matched by its make, model and serial: ADR-024 decision 7) and the portals'
//!   restart that follows it (decision 19), and once the permission store's, which reads it
//!   back from its file in the sandbox; the last restored cast reaches a consumer, every
//!   frame in sequence.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use koke_ipc::{Request, Response, WindowSelector, reply};
use koke_pipewire::PipeWireRemote;
use koke_pipewire::testing::ReadFrame;
use kokewm_core::testkit::client::{ClientToplevel, ShmContents, TestClient};
use kokewm_core::testkit::daemons::PrivatePipeWire;
use kokewm_core::testkit::input_codes::{KEY_DOWN, KEY_ESC, KEY_LEFTSHIFT, KEY_SPACE, KEY_TAB};
use kokewm_core::testkit::sandbox::SandboxDir;
use nix::sys::signal::Signal;
use rustix::process::{PidfdFlags, pidfd_open, pidfd_send_signal};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Str};

use crate::artifacts::Artifacts;
use crate::deadline::{Deadline, poll};
use crate::headless::ask;
use crate::kokewm::{Kokewm, Launch, Sandboxed};
use crate::screencast::{Accepts, Read, assert_no_gap, read_cast_as, stamp_of};
use crate::sway::{HeadlessSway, HostRenderer};
use crate::xdp_gnome::portal_services;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SCREEN_CAST: &str = "org.freedesktop.portal.ScreenCast";
const SCREENSHOT: &str = "org.freedesktop.portal.Screenshot";
const REQUEST: &str = "org.freedesktop.portal.Request";
const SESSION: &str = "org.freedesktop.portal.Session";
const BACKEND: &str = "org.freedesktop.impl.portal.desktop.gnome";
const PERMISSION_STORE: &str = "org.freedesktop.impl.portal.PermissionStore";
const PERMISSION_STORE_PATH: &str = "/org/freedesktop/impl/portal/PermissionStore";
const MUTTER_SCREEN_CAST: &str = "org.gnome.Mutter.ScreenCast";
/// The app_id of xdp-gnome's dialogs.
const DIALOG_APP: &str = "xdg-desktop-portal-gnome";
/// kokewm's configuration: its Mutter faces on the session bus, no input method.
const CONFIG: &str = concat!(
    "[ime]\nenabled = false\n\n[portal]\nmutter = true\n",
    crate::sway::still_animations!()
);
/// [`CONFIG`], with virtual monitors for the shares.
const WITH_VIRTUAL_MONITORS: &str = concat!(
    "[ime]\nenabled = false\n\n[portal]\nmutter = true\n\n[capture]\nvirtual_monitor = true\n",
    crate::sway::still_animations!()
);
/// How long a portal request may take: the activation of the portal stack, xdp-gnome's
/// start, the dialog.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// How long xdp-gnome's dialog may take to show, and a name to be taken or let go.
const TIMEOUT: Duration = Duration::from_secs(20);
/// How long a dialog is looked for where none should show.
const NO_DIALOG: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(50);
/// How long the restored cast is read, and the frames it shows at least.
const READ: Duration = Duration::from_secs(3);
const AT_LEAST: usize = 30;
/// How many times each restart is restored from (m3-plan 2.2 の 3: e2e で各 3 回).
const RESTARTS: u32 = 3;
/// The kokewm restart after which the permission store restarts too.
const STORE_RESTART: u32 = 2;
const EXIT_TIMEOUT: Duration = Duration::from_secs(20);

type Props = HashMap<String, OwnedValue>;

/// A headless sway whose session bus activates the GNOME portal stack, with a private
/// PipeWire, the portals' sample and kokewm's configuration in its sandbox. Dropped in field
/// order: PipeWire, then the session.
struct GnomeSession {
    pipewire: PrivatePipeWire,
    sway: HeadlessSway,
}

impl GnomeSession {
    fn start(artifacts: &Artifacts) -> Self {
        let mut sway = HeadlessSway::start_with_services(
            HostRenderer::Gles2,
            1280,
            720,
            1.0,
            &portal_services(),
        );
        sway.keep_logs_in(artifacts.dir());
        sway.add_input_devices();
        let pipewire = PrivatePipeWire::start(sway.sandbox())
            .unwrap_or_else(|e| panic!("the private PipeWire: {e}"));
        let config = sway.dir(SandboxDir::Config);
        let portals = config.join("xdg-desktop-portal");
        fs::create_dir_all(&portals).expect("the portals' configuration directory");
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/kokewm-portals.conf"),
            portals.join("kokewm-portals.conf"),
        )
        .expect("the portals' sample, installed");
        let session = Self { pipewire, sway };
        session.configure(CONFIG);
        session
    }

    /// kokewm's configuration is `text`, once it starts or reads it again.
    fn configure(&self, text: &str) {
        let config = self.sway.dir(SandboxDir::Config);
        fs::write(config.join("kokewm/config.toml"), text).expect("kokewm's configuration");
    }

    /// The running `kokewm` takes `text` as its configuration.
    fn reconfigure(&self, kokewm: &Kokewm, text: &str) {
        self.configure(text);
        let response = ask(self, kokewm, &Request::ConfigReload);
        assert!(matches!(response, Response::Ok(_)), "{response:?}");
    }

    /// Starts kokewm nested in the sway, its output's content changing at every frame (so
    /// that a cast has frames to send).
    fn start_kokewm(&self, artifacts: &Artifacts) -> Kokewm {
        let launch = Launch {
            wire_log: false,
            commit_trace: false,
            ..Launch::default()
        };
        let args = [
            "--backend",
            "nested",
            "--validation",
            "fatal",
            "--census-check",
            "--debug-invert-moving",
            "256,256",
        ];
        Kokewm::start(self, artifacts, &args, launch)
    }

    /// Reads the cast on `node` for `length`, a consumer of memfds of `size` at first that
    /// looks for [`COLORS`].
    fn read(&self, node: u32, size: (u32, u32), length: Duration) -> thread::JoinHandle<Read> {
        let config = (self.pipewire.env().into_iter())
            .find(|(var, _)| *var == "PIPEWIRE_CONFIG_DIR")
            .map(|(_, dir)| PathBuf::from(dir).join("client.conf"))
            .expect("the clients' configuration");
        let remote = PipeWireRemote::new(self.pipewire.remote()).expect("an absolute socket");
        let accepts = (Accepts::Memfd, false);
        read_cast_as(remote, config, node, size, accepts, length, &COLORS)
    }

    fn address(&self) -> String {
        self.sway
            .sandbox()
            .bus_address()
            .into_string()
            .expect("a UTF-8 address")
    }

    /// What kokeWM's environment import gives the portals in a session (m3-plan P7), here by
    /// hand: `kokewm`'s display, the desktop's name, the session type and the sandbox's
    /// PipeWire.
    fn activate(&self, conn: &zbus::blocking::Connection, kokewm: &Kokewm) {
        let mut env: HashMap<String, String> = [
            ("WAYLAND_DISPLAY", kokewm.socket()),
            ("XDG_CURRENT_DESKTOP", "kokeWM"),
            ("XDG_SESSION_TYPE", "wayland"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .into();
        for (var, value) in self.pipewire.env() {
            env.insert(var.to_owned(), value.into_string().expect("UTF-8"));
        }
        zbus::blocking::fdo::DBusProxy::new(conn)
            .expect("the bus's proxy")
            .update_activation_environment(
                env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect(),
            )
            .expect("the activation environment");
    }

    /// Ends the process that owns `name` on the session bus, one the bus activated in the
    /// sandbox: through a pidfd, after its environment is checked to be the sandbox's; then
    /// waits for the name to be let go. A name nobody owns is left as it is.
    fn end_service(&self, conn: &zbus::blocking::Connection, name: &str) {
        let bus = zbus::blocking::fdo::DBusProxy::new(conn).expect("the bus's proxy");
        let Ok(pid) = bus.get_connection_unix_process_id(name.try_into().expect("a bus name"))
        else {
            return;
        };
        let pid =
            rustix::process::Pid::from_raw(i32::try_from(pid).expect("a pid")).expect("not pid 0");
        let pidfd = pidfd_open(pid, PidfdFlags::empty()).expect("a pidfd of the service");
        let mut runtime_dir = b"XDG_RUNTIME_DIR=".to_vec();
        runtime_dir.extend_from_slice(self.sway.runtime_dir().as_os_str().as_bytes());
        let environ = fs::read(format!("/proc/{}/environ", pid.as_raw_nonzero()))
            .expect("the service's environment");
        assert!(
            environ.split(|&b| b == 0).any(|v| v == runtime_dir),
            "{name}'s owner is not a process of the sandbox"
        );
        pidfd_send_signal(&pidfd, rustix::process::Signal::TERM).expect("the service is ended");
        wait_for_name(conn, name, false);
    }

    /// Ends `kokewm` with SIGTERM, which must exit cleanly and let go of its Mutter faces,
    /// and starts it again, until its faces are back on the bus of `conn`.
    fn restart_kokewm(
        &self,
        artifacts: &Artifacts,
        mut kokewm: Kokewm,
        conn: &zbus::blocking::Connection,
    ) -> Kokewm {
        kokewm.signal(Signal::SIGTERM);
        kokewm.expect_exit(0, EXIT_TIMEOUT);
        let failures = kokewm.exit_check_failures();
        assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
        wait_for_name(conn, MUTTER_SCREEN_CAST, false);
        drop(kokewm);
        let kokewm = self.start_kokewm(artifacts);
        wait_for_name(conn, MUTTER_SCREEN_CAST, true);
        kokewm
    }

    /// Waits until the permission store's file in the sandbox (`flatpak/db/screencast`)
    /// holds the restore data of `token` (its id), so that a permission store started again
    /// reads it back.
    fn expect_kept(&self, token: &str) {
        let store = self
            .sway
            .dir(SandboxDir::Data)
            .join("flatpak/db/screencast");
        let kept = poll(TIMEOUT, POLL, || {
            let db = fs::read(&store).ok()?;
            db.windows(token.len())
                .any(|w| w == token.as_bytes())
                .then_some(())
        });
        assert!(
            kept.is_some(),
            "{} does not hold the restore token {token}",
            store.display()
        );
    }
}

impl Sandboxed for GnomeSession {
    fn command(&self, program: &OsStr) -> Command {
        let mut command = self.sway.command(program);
        command.envs(self.pipewire.env());
        command
    }

    fn runtime_dir(&self) -> &Path {
        self.sway.runtime_dir()
    }

    fn assert_in_sandbox(&self, command: &Command) {
        self.sway.assert_in_sandbox(command);
    }
}

/// Waits until `name` is owned on the bus of `conn` (`owned`), or nobody owns it.
fn wait_for_name(conn: &zbus::blocking::Connection, name: &str, owned: bool) {
    let bus = zbus::blocking::fdo::DBusProxy::new(conn).expect("the bus's proxy");
    let reached = poll(TIMEOUT, POLL, || {
        bus.name_has_owner(name.try_into().ok()?)
            .ok()
            .filter(|now| *now == owned)
    });
    assert!(
        reached.is_some(),
        "{name} is {}owned",
        if owned { "not " } else { "still " }
    );
}

/// kokewm's toplevels (only the focused one, if `focused`).
fn toplevels(session: &GnomeSession, kokewm: &Kokewm, focused: bool) -> Vec<reply::Toplevel> {
    match ask(session, kokewm, &Request::DebugToplevels { focused }) {
        Response::Ok(payload) => {
            reply::decode::<reply::Toplevels>(payload)
                .expect("toplevels")
                .toplevels
        }
        Response::Error { .. } => Vec::new(),
    }
}

/// The user shares the only monitor in xdp-gnome's ScreenCast dialog, or its only virtual one:
/// it shows in kokewm with the keyboard's focus; it opens with the monitor selected and the
/// focus on "Remember this selection", and Shift+Tab reaches Share (X5's README,
/// "ダイアログ", "仮想モニターと、ウィンドウでない項目").
fn share_in_dialog(session: &mut GnomeSession, kokewm: &Kokewm) {
    let focused = poll(TIMEOUT, POLL, || {
        toplevels(session, kokewm, true)
            .into_iter()
            .find(|t| t.app_id == DIALOG_APP)
    });
    assert!(
        focused.is_some(),
        "xdp-gnome's dialog has not the focus; kokewm's toplevels: {:?}",
        toplevels(session, kokewm, false)
    );
    // GTK lays the dialog out and sets its focus after it maps.
    thread::sleep(Duration::from_secs(1));
    for combo in [&[KEY_LEFTSHIFT, KEY_TAB][..], &[KEY_SPACE]] {
        session
            .sway
            .input()
            .key_combo(combo)
            .unwrap_or_else(|e| panic!("{combo:?}: {e:?}"));
        thread::sleep(Duration::from_millis(150));
    }
}

/// The user cancels kokewm's pick (m6-plan X1) once it started: Escape, and no dialog of
/// xdp-gnome's showed.
fn cancel_pick(session: &mut GnomeSession, kokewm: &Kokewm) {
    let started = poll(TIMEOUT, POLL, || {
        kokewm.log().contains("a pick starts").then_some(())
    });
    assert!(started.is_some(), "kokewm's pick did not start");
    expect_no_dialog(session, kokewm);
    session
        .sway
        .input()
        .key_combo(&[KEY_ESC])
        .unwrap_or_else(|e| panic!("Escape: {e:?}"));
}

/// No dialog of xdp-gnome's shows in kokewm (a restored cast, an interactive screenshot).
fn expect_no_dialog(session: &GnomeSession, kokewm: &Kokewm) {
    let shown = poll(NO_DIALOG, POLL, || {
        toplevels(session, kokewm, false)
            .into_iter()
            .find(|t| t.app_id == DIALOG_APP)
    });
    assert!(shown.is_none(), "xdp-gnome showed a dialog: {shown:?}");
}

fn text(value: &str) -> OwnedValue {
    OwnedValue::from(Str::from(value.to_owned()))
}

fn number(value: &OwnedValue) -> u32 {
    u32::try_from(value).unwrap_or_else(|e| panic!("{value:?} is not a u32: {e}"))
}

/// The application's side of the portal, on the session's bus: the steps it took, named as
/// X5's record names them.
struct App {
    conn: zbus::blocking::Connection,
    /// The request paths' sender part: the unique name, `:` dropped and `.` as `_`.
    sender: String,
    tokens: u32,
    steps: Vec<(String, String)>,
}

/// A ScreenCast session the portal started.
struct Cast {
    session: OwnedObjectPath,
    /// Each stream's node and properties.
    streams: Vec<(u32, Props)>,
    restore_token: Option<String>,
}

impl App {
    fn connect(address: &str) -> Self {
        let conn = zbus::blocking::connection::Builder::address(address)
            .and_then(|b| b.build())
            .expect("a connection to the sandbox's session bus");
        let sender = conn
            .unique_name()
            .expect("a unique name")
            .trim_start_matches(':')
            .replace('.', "_");
        Self {
            conn,
            sender,
            tokens: 0,
            steps: Vec::new(),
        }
    }

    fn step(&mut self, label: &str, step: &str) {
        self.steps.push((label.to_owned(), step.to_owned()));
    }

    /// The portal's property `name` of `interface`.
    fn property(&mut self, label: &str, interface: &str, name: &str) -> u32 {
        self.step(label, &format!("property {name}"));
        let value = zbus::blocking::fdo::PropertiesProxy::builder(&self.conn)
            .destination(PORTAL)
            .and_then(|b| b.path(PORTAL_PATH))
            .and_then(|b| b.build())
            .expect("the portal's properties")
            .get(interface.try_into().expect("an interface"), name)
            .unwrap_or_else(|e| panic!("{interface}.{name}: {e}"));
        number(&value)
    }

    /// Calls the portal's `method` of `interface` with `body` (its options last, which this
    /// call gives a fresh `handle_token`), runs `meanwhile` (the user's part), and waits for
    /// its request's `Response`: its code and results.
    fn request<B>(
        &mut self,
        interface: &str,
        method: &str,
        body: impl FnOnce(Props) -> B,
        meanwhile: impl FnOnce(),
    ) -> (u32, Props)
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
        let handle: OwnedObjectPath = self
            .conn
            .call_method(
                Some(PORTAL),
                PORTAL_PATH,
                Some(interface),
                method,
                &body(options),
            )
            .unwrap_or_else(|e| panic!("{interface}.{method}: {e}"))
            .body()
            .deserialize()
            .expect("a request's path");
        assert_eq!(handle.as_str(), path);
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let response = responses
                .next()
                .map(|m| m.and_then(|m| m.body().deserialize::<(u32, Props)>()));
            let _ = tx.send(response);
        });
        meanwhile();
        match rx.recv_timeout(REQUEST_TIMEOUT) {
            Ok(Some(Ok(response))) => response,
            other => panic!("no response to {interface}.{method}: {other:?}"),
        }
    }

    /// The ScreenCast portal as OBS uses it (X5's `screencast`): a session, a monitor source
    /// with the cursor as metadata, kept (`persist_mode` 2, restored from `restore`), and
    /// Start, during which `user` acts; then the PipeWire remote. Each step must succeed.
    fn screencast(&mut self, label: &str, restore: Option<&str>, user: impl FnOnce()) -> Cast {
        self.screencast_of(label, MONITOR, restore, user)
    }

    /// The first two steps of a screen cast of the source types `types`: its session.
    fn select(&mut self, label: &str, types: u32, restore: Option<&str>) -> OwnedObjectPath {
        assert_eq!(self.property(label, SCREEN_CAST, "version"), 5);
        assert_eq!(
            self.property(label, SCREEN_CAST, "AvailableSourceTypes"),
            7,
            "monitors, windows and virtual monitors"
        );
        assert_eq!(
            self.property(label, SCREEN_CAST, "AvailableCursorModes"),
            7,
            "hidden, embedded and metadata"
        );
        self.step(label, "CreateSession");
        let handle_token = format!("kokewms{}", self.tokens);
        let (code, results) = self.request(
            SCREEN_CAST,
            "CreateSession",
            |mut options| {
                options.insert("session_handle_token".to_owned(), text(&handle_token));
                (options,)
            },
            || {},
        );
        assert_eq!(code, 0, "CreateSession: {results:?}");
        let session = results
            .get("session_handle")
            .and_then(|v| <&str>::try_from(v).ok())
            .and_then(|s| OwnedObjectPath::try_from(s.to_owned()).ok())
            .expect("a session handle");

        self.step(label, "SelectSources");
        let (code, results) = self.request(
            SCREEN_CAST,
            "SelectSources",
            |mut options| {
                options.insert("types".to_owned(), OwnedValue::from(types));
                options.insert("multiple".to_owned(), OwnedValue::from(false));
                options.insert("cursor_mode".to_owned(), OwnedValue::from(2_u32));
                options.insert("persist_mode".to_owned(), OwnedValue::from(2_u32));
                if let Some(token) = restore {
                    options.insert("restore_token".to_owned(), text(token));
                }
                (session.clone(), options)
            },
            || {},
        );
        assert_eq!((code, results.len()), (0, 0), "SelectSources: {results:?}");
        session
    }

    /// Starts the screen cast of `session`, during which `user` acts: its code and results.
    fn start(
        &mut self,
        label: &str,
        session: &OwnedObjectPath,
        user: impl FnOnce(),
    ) -> (u32, Props) {
        self.step(label, "Start");
        let body = |options| (session.clone(), "", options);
        self.request(SCREEN_CAST, "Start", body, user)
    }

    /// As [`Self::screencast`], of the source types `types` (1 monitors, 2 windows, 4 virtual
    /// monitors).
    fn screencast_of(
        &mut self,
        label: &str,
        types: u32,
        restore: Option<&str>,
        user: impl FnOnce(),
    ) -> Cast {
        let session = self.select(label, types, restore);
        if restore.is_none() {
            self.step(label, "dialog");
        }
        let (code, results) = self.start(label, &session, user);
        assert_eq!(code, 0, "Start: {results:?}");
        let streams: Vec<(u32, Props)> = results
            .get("streams")
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| Vec::<(u32, Props)>::try_from(v).ok())
            .expect("the streams");
        let restore_token = results
            .get("restore_token")
            .and_then(|v| <&str>::try_from(v).ok())
            .map(str::to_owned);

        self.step(label, "OpenPipeWireRemote");
        let options = Props::new();
        let reply = self
            .conn
            .call_method(
                Some(PORTAL),
                PORTAL_PATH,
                Some(SCREEN_CAST),
                "OpenPipeWireRemote",
                &(&session, options),
            )
            .expect("OpenPipeWireRemote");
        let fd: zbus::zvariant::OwnedFd = reply.body().deserialize().expect("an fd");
        drop(fd);
        Cast {
            session,
            streams,
            restore_token,
        }
    }

    /// Closes the session of `cast`.
    fn close(&mut self, label: &str, cast: &Cast) {
        self.step(label, "Session.Close");
        self.conn
            .call_method(
                Some(PORTAL),
                cast.session.as_str(),
                Some(SESSION),
                "Close",
                &(),
            )
            .expect("the session closes");
    }

    /// The Screenshot portal (X5's `screenshot`), during which `user` acts: its code and
    /// results.
    fn screenshot(&mut self, label: &str, interactive: bool, user: impl FnOnce()) -> (u32, Props) {
        assert_eq!(self.property(label, SCREENSHOT, "version"), 2);
        self.step(label, "Screenshot");
        self.request(
            SCREENSHOT,
            "Screenshot",
            |mut options| {
                options.insert("interactive".to_owned(), OwnedValue::from(interactive));
                options.insert("modal".to_owned(), OwnedValue::from(true));
                ("", options)
            },
            user,
        )
    }

    /// What the user's "Allow" in an access dialog leaves in the permission store: host
    /// applications may take screenshots unasked.
    fn grant_screenshots(&mut self) {
        self.step(
            "permission-store",
            "SetPermission screenshot/screenshot '' yes",
        );
        self.conn
            .call_method(
                Some(PERMISSION_STORE),
                PERMISSION_STORE_PATH,
                Some(PERMISSION_STORE),
                "SetPermission",
                &("screenshot", true, "screenshot", "", vec!["yes"]),
            )
            .expect("the permission store");
    }
}

/// The steps of X5's record (`contract/contract-app.txt`): each line's label and step.
fn recorded_steps() -> Vec<(String, String)> {
    let record = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/research/evidence/m3-x5/contract/contract-app.txt");
    fs::read_to_string(&record)
        .unwrap_or_else(|e| panic!("{}: {e}", record.display()))
        .lines()
        .map(|line| {
            // ["label", "step", ...]
            let mut parts = line.split('"');
            let label = parts.nth(1).expect("a label");
            let step = parts.nth(1).expect("a step");
            (label.to_owned(), step.to_owned())
        })
        .collect()
}

/// The stream of a monitor cast as X5 recorded it: id "0", the monitor's logical rectangle
/// (here kokewm's only output), a monitor source.
fn assert_monitor_stream(cast: &Cast, session: &GnomeSession, kokewm: &Kokewm) {
    let Response::Ok(payload) = ask(session, kokewm, &Request::Outputs) else {
        panic!("kokewm's outputs");
    };
    let outputs = reply::decode::<reply::Outputs>(payload).expect("outputs");
    let [output] = &outputs.outputs[..] else {
        panic!("one output: {outputs:?}");
    };
    let [(_, props)] = &cast.streams[..] else {
        panic!("one stream: {:?}", cast.streams);
    };
    let pair = |key: &str| {
        props
            .get(key)
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| <(i32, i32)>::try_from(v).ok())
            .unwrap_or_else(|| panic!("the stream's {key}: {props:?}"))
    };
    assert_eq!(
        props.get("id").and_then(|v| <&str>::try_from(v).ok()),
        Some("0")
    );
    assert_eq!(pair("position"), (output.x, output.y));
    assert_eq!(pair("size"), (output.width, output.height));
    assert_eq!(props.get("source_type").map(number), Some(1), "a monitor");
}

/// m3-plan P7 and 3 の 14: X5's contract, with kokewm in the fake Mutter's place.
#[test]
#[ignore = "full tier (the portal stack, xdp-gnome's dialog and a sway): scripts/check-gpu.sh --tier full"]
fn nested_xdp_gnome_contract() {
    let artifacts = Artifacts::new("nested_xdp_gnome_contract");
    let mut session = GnomeSession::start(&artifacts);
    let mut kokewm = session.start_kokewm(&artifacts);
    let mut app = App::connect(&session.address());
    wait_for_name(&app.conn, MUTTER_SCREEN_CAST, true);
    session.activate(&app.conn, &kokewm);

    let cast = app.screencast("screencast", None, || {
        share_in_dialog(&mut session, &kokewm);
    });
    assert_monitor_stream(&cast, &session, &kokewm);
    let token = cast.restore_token.clone().expect("a restore token");
    app.close("screencast", &cast);

    let restored = app.screencast("screencast-restored", Some(&token), || {
        expect_no_dialog(&session, &kokewm);
    });
    assert_monitor_stream(&restored, &session, &kokewm);
    assert!(restored.restore_token.is_some(), "a new restore token");
    app.close("screencast-restored", &restored);

    app.grant_screenshots();
    let (code, results) = app.screenshot("screenshot", false, || {});
    assert_eq!(code, 0, "the screenshot: {results:?}");
    let uri = results
        .get("uri")
        .and_then(|v| <&str>::try_from(v).ok())
        .expect("the screenshot's uri");
    let path = PathBuf::from(uri.strip_prefix("file://").expect("a file uri"));
    assert_eq!(
        path,
        session.sway.dir(SandboxDir::Home).join("Screenshot.png")
    );
    assert!(path.exists(), "{} is written", path.display());
    let (code, results) = app.screenshot("screenshot-interactive", true, || {
        cancel_pick(&mut session, &kokewm);
    });
    assert_eq!(
        (code, results.len()),
        (2, 0),
        "the interactive screenshot is cancelled: {results:?}"
    );

    assert_eq!(app.steps, recorded_steps(), "X5's calls");
    drop(app);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}

/// The restored ScreenCast of `token`: no dialog, kokewm's monitor, and the token to restore
/// it from next time.
fn restore(
    app: &mut App,
    label: &str,
    token: &str,
    session: &GnomeSession,
    kokewm: &Kokewm,
) -> (Cast, String) {
    let restored = app.screencast(label, Some(token), || {
        expect_no_dialog(session, kokewm);
    });
    assert_monitor_stream(&restored, session, kokewm);
    let next = restored
        .restore_token
        .clone()
        .unwrap_or_else(|| panic!("{label}: a new restore token"));
    (restored, next)
}

/// m3-plan 2.2 の 3 and P7 (ADR-024 decisions 7 and 19): a cast kept with `persist_mode` 2
/// is restored with its latest token, without a dialog, three times after the application
/// restarted (a new connection, as OBS's restart opens) and three times after kokewm
/// restarted and the portals with it; the token lives in the sandbox's permission store,
/// whose restart (once) reads it back from its file; the last restored cast's frames reach a
/// consumer in sequence.
#[test]
#[ignore = "full tier (the portal stack, xdp-gnome's dialog and a sway): scripts/check-gpu.sh --tier full"]
fn nested_portal_restore_token() {
    let artifacts = Artifacts::new("nested_portal_restore_token");
    let mut session = GnomeSession::start(&artifacts);
    let mut kokewm = session.start_kokewm(&artifacts);
    let mut app = App::connect(&session.address());
    wait_for_name(&app.conn, MUTTER_SCREEN_CAST, true);
    session.activate(&app.conn, &kokewm);

    let cast = app.screencast("screencast", None, || {
        share_in_dialog(&mut session, &kokewm);
    });
    assert_monitor_stream(&cast, &session, &kokewm);
    let mut token = cast.restore_token.clone().expect("a restore token");
    app.close("screencast", &cast);
    session.expect_kept(&token);

    for round in 1..=RESTARTS {
        drop(app);
        app = App::connect(&session.address());
        let label = format!("app-restart-{round}");
        let (restored, next) = restore(&mut app, &label, &token, &session, &kokewm);
        app.close(&label, &restored);
        token = next;
        session.expect_kept(&token);
    }

    let mut last = None;
    for round in 1..=RESTARTS {
        kokewm = session.restart_kokewm(&artifacts, kokewm, &app.conn);
        // What kokeWM's own session does at its faces' Ready (decision 19): the portals start
        // again, with the new kokewm's environment, at the next request. The permission
        // store, which the session leaves running, restarts once here: it then has only its
        // file.
        session.end_service(&app.conn, BACKEND);
        session.end_service(&app.conn, PORTAL);
        if round == STORE_RESTART {
            session.end_service(&app.conn, PERMISSION_STORE);
        }
        session.activate(&app.conn, &kokewm);
        let label = format!("kokewm-restart-{round}");
        let (restored, next) = restore(&mut app, &label, &token, &session, &kokewm);
        token = next;
        if round == RESTARTS {
            last = Some((label, restored));
        } else {
            app.close(&label, &restored);
            session.expect_kept(&token);
        }
    }

    let (label, restored) = last.expect("the last restored cast");
    let [(node, _)] = restored.streams[..] else {
        panic!("one stream");
    };
    let read = session
        .read(node, (1280, 720), READ)
        .join()
        .expect("the reader");
    assert!(read.ended.is_none(), "the reader ended: {:?}", read.ended);
    let count = assert_no_gap(&read);
    assert!(count >= AT_LEAST, "{count} frames, {AT_LEAST} at least");
    app.close(&label, &restored);

    drop(app);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}

/// The portal's source types.
const MONITOR: u32 = 1;
const WINDOW: u32 = 2;
const VIRTUAL: u32 = 4;
/// The window the tests share.
const SHARED_WINDOW: (i32, i32) = (320, 240);
/// The size a switchable share starts with.
const BLACK_AT_FIRST: (u32, u32) = (1280, 720);
/// How long a switchable share shows each thing it is turned to.
const STEP: Duration = Duration::from_secs(2);

/// The user shares the row `row` (from 0) of xdp-gnome's ScreenCast dialog of windows: the
/// dialog shows in kokewm with the keyboard's focus. The keys assume it opens as the
/// monitor's does, with the focus on "Remember this selection", and that Share is
/// insensitive until a window is selected: Tab moves the focus into the list of windows
/// (its first row), Down to the next ones, Space selects and activates a row, Shift+Tab goes
/// back row by row, then past "Remember this selection" to Share, and Space presses it.
///
/// The keys are not recorded as the monitor's are (X5's README, "ダイアログ"); they pass
/// the full tier. The first guess (Space, Shift+Tab, Space) made Start answer 1
/// (cancelled) there. The likely cause, read from X5's screenshot of the monitor's dialog
/// and not from this dialog, is that Space unticked "Remember this selection" and
/// Shift+Tab skipped the insensitive Share to Cancel. The judgment log records both.
fn share_window_in_dialog(session: &mut GnomeSession, kokewm: &Kokewm, row: usize) {
    let focused = poll(TIMEOUT, POLL, || {
        toplevels(session, kokewm, true)
            .into_iter()
            .find(|t| t.app_id == DIALOG_APP)
    });
    assert!(
        focused.is_some(),
        "xdp-gnome's dialog has not the focus; kokewm's toplevels: {:?}",
        toplevels(session, kokewm, false)
    );
    thread::sleep(Duration::from_secs(1));
    let mut combos: Vec<&[u32]> = vec![&[KEY_TAB]];
    combos.extend(std::iter::repeat_n(&[KEY_DOWN][..], row));
    combos.push(&[KEY_SPACE]);
    combos.extend(std::iter::repeat_n(&[KEY_LEFTSHIFT, KEY_TAB][..], row + 2));
    combos.push(&[KEY_SPACE]);
    for combo in combos {
        session
            .sway
            .input()
            .key_combo(combo)
            .unwrap_or_else(|e| panic!("{combo:?}: {e:?}"));
        thread::sleep(Duration::from_millis(150));
    }
}

/// What the readers look for (B, G, R), in this order in [`ReadFrame::colors`]: black, the
/// window the tests share, and another one of its size.
const COLORS: [[u8; 3]; 3] = [[0; 3], [0x20, 0xd0, 0x30], [0xc0, 0x20, 0x90]];
const BLACK: usize = 0;
const SHARED: usize = 1;
const OTHER: usize = 2;

/// Maps a window of the color `color` of [`COLORS`]. The shared one has no app_id, by which
/// the tests know it.
fn window_of(kokewm: &Kokewm, color: usize) -> (TestClient, ClientToplevel) {
    let mut window = kokewm.connect();
    let toplevel = window.create_toplevel().expect("a toplevel");
    let title = ["", "kokewm-shared", "kokewm-other"][color];
    window.set_title(toplevel, title).expect("the title");
    if color != SHARED {
        window.set_app_id(toplevel, title).expect("the app_id");
    }
    let configured = poll(TIMEOUT, POLL, || {
        window
            .roundtrip_blocking()
            .expect("the window's connection");
        window.is_configured(toplevel).then_some(())
    });
    assert!(configured.is_some(), "the window is not configured");
    let (width, height) = SHARED_WINDOW;
    window
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the window's buffer");
    let [b, g, r] = COLORS[color];
    window
        .fill(toplevel, [b, g, r, 0xff], [0, 0, width, height])
        .expect("the window's color");
    window
        .roundtrip_blocking()
        .expect("the window's connection");
    (window, toplevel)
}

/// The one of [`COLORS`] that `frame` shows alone, all of its pixels, a window's first aside:
/// that is its stamp.
fn shows_alone(frame: &ReadFrame) -> Option<usize> {
    let all = frame.size as usize / 4;
    let whole = |color: usize| if color == BLACK { all } else { all - 1 };
    (0..COLORS.len()).find(|&color| frame.colors[color].pixels == whole(color))
}

/// Draws a new frame of `window`, its number `drawn`, from 1, in its first pixel.
fn draw((window, toplevel): &mut (TestClient, ClientToplevel), drawn: u32) {
    window
        .roundtrip_blocking()
        .expect("the window's connection");
    window.stamp(*toplevel, stamp_of(drawn)).expect("a frame");
}

fn window_size() -> (u32, u32) {
    let (width, height) = SHARED_WINDOW;
    (width.unsigned_abs(), height.unsigned_abs())
}

/// CP-M3-2 F2-6 (m3-plan P5 and P7): the one of two windows of a size that the user shares in
/// xdp-gnome's dialog is cast through kokewm's `RecordWindow` (the id `GetWindows` published):
/// Start gives one window stream of the window's size, and its frames reach a consumer in
/// sequence, showing that window alone and its new frames (it draws one at each frame
/// callback).
#[test]
#[ignore = "full tier (the portal stack, xdp-gnome's dialog and a sway): scripts/check-gpu.sh --tier full"]
fn nested_xdp_gnome_window_cast() {
    let artifacts = Artifacts::new("nested_xdp_gnome_window_cast");
    let mut session = GnomeSession::start(&artifacts);
    let mut kokewm = session.start_kokewm(&artifacts);
    let (mut window, toplevel) = window_of(&kokewm, SHARED);
    let other = window_of(&kokewm, OTHER);

    let mut app = App::connect(&session.address());
    wait_for_name(&app.conn, MUTTER_SCREEN_CAST, true);
    session.activate(&app.conn, &kokewm);
    let cast = app.screencast_of("window-cast", WINDOW, None, || {
        share_window_in_dialog(&mut session, &kokewm, 0);
    });
    let [(node, ref props)] = cast.streams[..] else {
        panic!("one stream: {:?}", cast.streams);
    };
    assert_eq!(
        props.get("source_type").map(number),
        Some(WINDOW),
        "a window"
    );

    let reader = session.read(node, window_size(), READ);
    // The window draws a new frame at each frame callback, its number in its first pixel.
    let mut drawn = 0u32;
    let mut done = window.frames_done(toplevel);
    window.stamp(toplevel, stamp_of(drawn)).expect("a frame");
    while !reader.is_finished() {
        window
            .roundtrip_blocking()
            .expect("the window's connection");
        if window.frames_done(toplevel) > done {
            done = window.frames_done(toplevel);
            drawn += 1;
            window.stamp(toplevel, stamp_of(drawn)).expect("a frame");
        }
        thread::sleep(Duration::from_millis(1));
    }
    let read = reader.join().expect("the reader");
    assert!(read.ended.is_none(), "the reader ended: {:?}", read.ended);
    let count = assert_no_gap(&read);
    assert!(
        count >= AT_LEAST,
        "{count} frames, {AT_LEAST} at least ({drawn} drawn)"
    );
    let mut samples: Vec<u64> = read.frames.iter().filter_map(|f| f.sample).collect();
    samples.sort_unstable();
    samples.dedup();
    assert!(
        samples.len() >= 2,
        "the frames show the window's new frames"
    );
    for (n, frame) in read.frames.iter().enumerate() {
        assert_eq!(shows_alone(frame), Some(SHARED), "frame {n}: {frame:?}");
    }
    app.close("window-cast", &cast);

    drop(app);
    drop(window);
    drop(other);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}

/// ADR-051: the user picks the switchable share, the row after the two windows', in
/// xdp-gnome's dialog; its one stream shows black, each window once a request turns it to
/// that, and black again once turned to nothing. No frame shows anything of another, in any
/// of its pixels.
#[test]
fn nested_xdp_gnome_switchable_share() {
    let artifacts = Artifacts::new("nested_xdp_gnome_switchable_share");
    let mut session = GnomeSession::start(&artifacts);
    let mut kokewm = session.start_kokewm(&artifacts);
    let mut windows = [SHARED, OTHER].map(|color| window_of(&kokewm, color));
    let listed = toplevels(&session, &kokewm, false);
    let share = |other: bool| {
        let id = (listed.iter())
            .find(|t| t.app_id.is_empty() != other)
            .map(|t| t.id.clone())
            .expect("the window's identifier");
        Request::ShareWindow {
            id: WindowSelector::Id(id),
        }
    };

    let mut app = App::connect(&session.address());
    wait_for_name(&app.conn, MUTTER_SCREEN_CAST, true);
    session.activate(&app.conn, &kokewm);
    let cast = app.screencast_of("switchable-share", WINDOW, None, || {
        share_window_in_dialog(&mut session, &kokewm, 2);
    });
    let [(node, ref props)] = cast.streams[..] else {
        panic!("one stream: {:?}", cast.streams);
    };
    assert_eq!(props.get("source_type").map(number), Some(WINDOW));
    let shares = |session: &GnomeSession| {
        let Response::Ok(payload) = ask(session, &kokewm, &Request::ShareStatus) else {
            panic!("what the shares show");
        };
        let shares: reply::SwitchableShares = reply::decode(payload).expect("the shares");
        shares.shares
    };
    assert_eq!(shares(&session), [reply::SwitchableShare::Nothing]);

    let reader = session.read(node, BLACK_AT_FIRST, STEP * 4);
    let mut turn = [share(false), share(true), Request::ShareNothing]
        .into_iter()
        .zip(1..)
        .map(|(request, step)| (Deadline::after(STEP * step), request))
        .collect::<Vec<_>>()
        .into_iter()
        .peekable();
    // The windows draw all the while.
    let mut drawn = 1u32;
    while !reader.is_finished() {
        for window in &mut windows {
            draw(window, drawn);
        }
        drawn += 1;
        if let Some((_, request)) = turn.next_if(|(at, _)| at.passed()) {
            let answer = ask(&session, &kokewm, &request);
            assert!(matches!(answer, Response::Ok(_)), "{request:?}: {answer:?}");
        }
        thread::sleep(Duration::from_millis(10));
    }
    let read = reader.join().expect("the reader");
    assert!(read.ended.is_none(), "the reader ended: {:?}", read.ended);
    let rewritten = read.frames.iter().filter(|f| f.rewritten).count();
    assert_eq!(
        rewritten,
        0,
        "of {} while they were read",
        read.frames.len()
    );
    let taken = read.format.map(|f| (f.width, f.height));
    assert_eq!(taken, Some(window_size()));

    let shown: Vec<(usize, (usize, u32))> = (read.frames.iter().enumerate())
        .map(|(n, frame)| {
            let color = shows_alone(frame);
            let color = color.unwrap_or_else(|| panic!("frame {n} mixes: {frame:?}"));
            (n, (color, frame.size / 4))
        })
        .collect();
    let steps: Vec<_> = shown.chunk_by(|a, b| a.1 == b.1).collect();
    let pixels = |(width, height): (u32, u32)| width * height;
    assert_eq!(
        steps.iter().map(|step| step[0].1).collect::<Vec<_>>(),
        [
            (BLACK, pixels(BLACK_AT_FIRST)),
            (SHARED, pixels(window_size())),
            (OTHER, pixels(window_size())),
            (BLACK, pixels(window_size())),
        ]
    );
    for step in &steps[1..3] {
        assert!(step.len() >= AT_LEAST, "{} of a window", step.len());
    }
    assert_eq!(shares(&session), [reply::SwitchableShare::Nothing]);
    app.close("switchable-share", &cast);

    drop(app);
    drop(windows);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}

/// kokewm's outputs.
fn outputs(session: &GnomeSession, kokewm: &Kokewm) -> Vec<reply::Output> {
    let Response::Ok(payload) = ask(session, kokewm, &Request::Outputs) else {
        panic!("the outputs");
    };
    let outputs: reply::Outputs = reply::decode(payload).expect("the outputs");
    outputs.outputs
}

/// How many sessions the ScreenCast face of kokewm has.
fn cast_sessions(conn: &zbus::blocking::Connection) -> usize {
    let nodes = zbus::blocking::fdo::IntrospectableProxy::builder(conn)
        .destination(MUTTER_SCREEN_CAST)
        .and_then(|b| b.path("/org/gnome/Mutter/ScreenCast"))
        .and_then(|b| b.build())
        .and_then(|proxy| Ok(proxy.introspect()?))
        .expect("the face's tree");
    if !nodes.contains("name=\"Session\"") {
        return 0;
    }
    let sessions = zbus::blocking::fdo::IntrospectableProxy::builder(conn)
        .destination(MUTTER_SCREEN_CAST)
        .and_then(|b| b.path("/org/gnome/Mutter/ScreenCast/Session"))
        .and_then(|b| b.build())
        .and_then(|proxy| Ok(proxy.introspect()?))
        .expect("the sessions");
    sessions.matches("<node name=\"u").count()
}

/// What the portal answers a Start that failed.
const FAILED: u32 = 2;

#[test]
fn nested_xdp_gnome_virtual_monitor_refused() {
    let artifacts = Artifacts::new("nested_xdp_gnome_virtual_monitor_refused");
    let mut session = GnomeSession::start(&artifacts);
    let mut kokewm = session.start_kokewm(&artifacts);
    let monitors = outputs(&session, &kokewm);
    let mut app = App::connect(&session.address());
    wait_for_name(&app.conn, MUTTER_SCREEN_CAST, true);
    session.activate(&app.conn, &kokewm);
    let ends = |app: &App| {
        let none = || (cast_sessions(&app.conn) == 0).then_some(());
        assert!(poll(TIMEOUT, POLL, none).is_some(), "a session stays");
    };

    let picked = app.select("off", VIRTUAL, None);
    let (code, results) = app.start("off", &picked, || share_in_dialog(&mut session, &kokewm));
    assert_eq!(code, FAILED, "{results:?}");
    assert_eq!(outputs(&session, &kokewm), monitors);
    ends(&app);
    let cast = app.screencast("a monitor", None, || {
        share_in_dialog(&mut session, &kokewm);
    });
    assert_monitor_stream(&cast, &session, &kokewm);
    app.close("a monitor", &cast);
    ends(&app);

    session.reconfigure(&kokewm, WITH_VIRTUAL_MONITORS);
    let cast = app.screencast_of("on", VIRTUAL, None, || {
        share_in_dialog(&mut session, &kokewm);
    });
    let token = cast.restore_token.clone().expect("a restore token");
    session.reconfigure(&kokewm, CONFIG);
    assert_eq!(cast_sessions(&app.conn), 1, "the share that runs goes on");
    app.close("on", &cast);
    ends(&app);

    // Remembered from then: xdp-gnome cannot start it, and shows its dialog after all.
    let picked = app.select("remembered", VIRTUAL, Some(&token));
    let (code, results) = app.start("remembered", &picked, || {
        share_in_dialog(&mut session, &kokewm);
    });
    assert_eq!(code, FAILED, "{results:?}");
    assert_eq!(outputs(&session, &kokewm), monitors);
    // xdp-gnome forgets the session it made before the dialog, and never stops it.
    assert!(cast_sessions(&app.conn) <= 1, "of the one remembered");
    let cast = app.screencast("a monitor again", None, || {
        share_in_dialog(&mut session, &kokewm);
    });
    assert_monitor_stream(&cast, &session, &kokewm);
    app.close("a monitor again", &cast);
    let log = kokewm.log();
    let refused = "a virtual monitor is refused: [capture] virtual_monitor is off";
    assert_eq!(log.matches(refused).count(), 3, "{log}");

    drop(app);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}

/// The size the consumer of the virtual monitor takes.
const VIRTUAL_SIZE: (u32, u32) = (800, 600);

#[test]
fn nested_xdp_gnome_virtual_monitor() {
    let artifacts = Artifacts::new("nested_xdp_gnome_virtual_monitor");
    let mut session = GnomeSession::start(&artifacts);
    session.configure(WITH_VIRTUAL_MONITORS);
    let mut kokewm = session.start_kokewm(&artifacts);
    let mut windows = [SHARED, OTHER].map(|color| window_of(&kokewm, color));
    let outputs = |session: &GnomeSession| outputs(session, &kokewm);
    let shared = |session: &GnomeSession| {
        let Response::Ok(payload) = ask(session, &kokewm, &Request::ToplevelList) else {
            panic!("the toplevels");
        };
        let list: reply::ToplevelList = reply::decode(payload).expect("the toplevels");
        let mut windows = list.toplevels.into_iter();
        let window = windows.find(|t| t.info.app_id.is_empty());
        window.expect("the shared window")
    };
    let monitors = outputs(&session);
    let [monitor] = &monitors[..] else {
        panic!("one monitor: {monitors:?}");
    };

    let mut app = App::connect(&session.address());
    wait_for_name(&app.conn, MUTTER_SCREEN_CAST, true);
    session.activate(&app.conn, &kokewm);
    let cast = app.screencast_of("virtual-monitor", VIRTUAL, None, || {
        share_in_dialog(&mut session, &kokewm);
    });
    let [(node, ref props)] = cast.streams[..] else {
        panic!("one stream: {:?}", cast.streams);
    };
    assert_eq!(props.get("source_type").map(number), Some(VIRTUAL));
    assert_eq!(outputs(&session), monitors, "no consumer took a size yet");

    let reader = session.read(node, VIRTUAL_SIZE, STEP * 3);
    let made = poll(TIMEOUT, POLL, || {
        outputs(&session).into_iter().find(|o| o.is_virtual)
    });
    let made = made.expect("the virtual monitor");
    let mode = (
        made.mode.width.unsigned_abs(),
        made.mode.height.unsigned_abs(),
    );
    assert_eq!(mode, VIRTUAL_SIZE);
    assert_eq!(outputs(&session)[0], *monitor, "the monitor stays as it is");
    let send = Request::ToplevelSend {
        id: WindowSelector::Id(shared(&session).info.id),
        workspace: None,
        output: Some(made.name.clone()),
    };
    // The empty output is shared for a while first.
    let mut send = Some((Deadline::after(STEP), send));
    let mut drawn = 1u32;
    while !reader.is_finished() {
        for window in &mut windows {
            draw(window, drawn);
        }
        drawn += 1;
        if let Some((_, request)) = send.take_if(|(at, _)| at.passed()) {
            let answer = ask(&session, &kokewm, &request);
            assert!(matches!(answer, Response::Ok(_)), "{answer:?}");
        }
        thread::sleep(Duration::from_millis(10));
    }
    let read = reader.join().expect("the reader");
    assert!(read.ended.is_none(), "the reader ended: {:?}", read.ended);
    let rewritten = read.frames.iter().filter(|f| f.rewritten).count();
    assert_eq!(
        rewritten,
        0,
        "of {} while they were read",
        read.frames.len()
    );
    let taken = read.format.map(|f| (f.width, f.height));
    assert_eq!(taken, Some(VIRTUAL_SIZE));
    // Only the window sent there comes into the frames, whole and where it is said to be.
    assert!(read.frames.len() >= AT_LEAST, "{}", read.frames.len());
    let of_other = read.frames.iter().map(|f| f.colors[OTHER].pixels).max();
    assert_eq!(of_other, Some(0), "the window on the monitor shows");
    assert_eq!(read.frames[0].colors[SHARED].pixels, 0, "it came later");
    let sent = shared(&session);
    assert_eq!(sent.info.output.as_ref(), Some(&made.name));
    let frame = sent.geometry.expect("where the window is");
    let last = read.frames.last().expect("a frame").colors[SHARED];
    let (x, y, width, height) = last.within;
    let (all_width, all_height) = window_size();
    assert_eq!((width, height), (all_width as usize, all_height as usize));
    // A decoration may round its corners.
    assert!(last.pixels * 100 >= width * height * 99, "{last:?}");
    let (left, top) = (frame.x - f64::from(made.x), frame.y - f64::from(made.y));
    assert!(
        left <= x as f64
            && top <= y as f64
            && (x + width) as f64 <= left + frame.width
            && (y + height) as f64 <= top + frame.height,
        "{last:?} is not in {frame:?} on {made:?}"
    );

    app.close("virtual-monitor", &cast);
    let gone = poll(TIMEOUT, POLL, || {
        (outputs(&session) == monitors).then_some(())
    });
    assert!(gone.is_some(), "it goes with its share");
    let back = poll(TIMEOUT, POLL, || {
        (shared(&session).info.output.as_ref() == Some(&monitor.name)).then_some(())
    });
    assert!(back.is_some(), "the window is on {:?}", shared(&session));

    drop(app);
    drop(windows);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}
