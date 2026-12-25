// SPDX-License-Identifier: GPL-3.0-or-later
//! The applications' windows after a restart of kokewm (ADR-038), end to end: two runs of
//! kokewm's headless backend on one state directory. In the first, windows are left as a user
//! leaves them (dragged with the pointer, minimized); in the second, their applications ask
//! for them again: one that restores its session, one that `[[startup]]` starts and that says
//! `launch` as any new program does, and one somebody starts later, which says the same.
//!
//! kokewm runs with FloatingPolicy alone. The application of `[[startup]]` is this test's own
//! program ([`STARTUP_CLIENT`]).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use koke_ipc::{Request, Response, reply};
use kokewm_core::testkit::client::{
    ClientToplevel, SessionEvent, SessionReason, ShmContents, TestClient,
};
use kokewm_core::testkit::input_codes::BTN_LEFT;
use kokewm_core::testkit::sandbox::SandboxDir;
use nix::sys::signal::Signal;
use wayland_client::protocol::wl_pointer::ButtonState;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::headless::{HeadlessSession, ask};
use crate::kokewm::{Kokewm, Launch};

/// The variable that makes the test the application `[[startup]]` starts: its session's id.
const STARTUP_CLIENT: &str = "KOKEWM_E2E_STARTUP_SESSION";
/// The application identifiers of the windows.
const MOVED: &str = "moved";
const STARTED: &str = "started";
const LATER: &str = "later";
const OUTPUT: (u32, u32) = (1920, 1080);
const SIZE: (i32, i32) = (500, 300);
/// Where the user takes the window by, in its own coordinates, and how far they drag it.
const GRIP: (f64, f64) = (40.0, 30.0);
const DRAG: (u32, u32) = (600, 400);
const CONFIG: &str = concat!("[ime]\nenabled = false\n", crate::sway::still_animations!());
const TIMEOUT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(20);

/// An application, with its session and one window, "main" in it.
struct App {
    client: TestClient,
    window: ClientToplevel,
    /// The id it keeps for its next run.
    id: String,
    /// Whether its window was restored.
    restored: bool,
}

impl App {
    /// The application of identifier `app_id` asks for the session `id` (`None`: a new one)
    /// for `reason`, and maps its window, of [`SIZE`] unless it is told another.
    fn start(
        mut client: TestClient,
        app_id: &str,
        reason: SessionReason,
        id: Option<&str>,
    ) -> Self {
        let session = client.get_session(reason, id).expect("the global");
        client.roundtrip_blocking().expect("a round trip");
        let (id, is_known) = match client.session_events(session) {
            [SessionEvent::Created(new)] => (new.clone(), false),
            [SessionEvent::Restored] => (id.expect("the id asked for").to_owned(), true),
            other => panic!("created or restored: {other:?}"),
        };
        let window = client.create_toplevel_without_commit().expect("a toplevel");
        client.set_app_id(window, app_id).expect("a request");
        let named = if is_known {
            client.restore_in_session(session, window, "main")
        } else {
            client.add_to_session(session, window, "main")
        };
        client.commit(window).expect("the first commit");
        until(&mut client, "a configure", |client| {
            client.is_configured(window).then_some(())
        });
        let (serial, configure) = *client.configures(window).last().expect("a configure");
        let (width, height) = match configure.size {
            (0, _) | (_, 0) => SIZE,
            size => size,
        };
        client.ack_configure(window, serial).expect("acked");
        client
            .attach_shm(window, ShmContents::White { width, height })
            .expect("the first buffer");
        client.roundtrip_blocking().expect("a round trip");
        let restored = client.restored_after(named.expect("a toplevel session")) == [0];
        Self {
            client,
            window,
            id,
            restored,
        }
    }

    /// Where on the window the pointer is, once it is on it.
    fn pointer(&mut self) -> (f64, f64) {
        let window = self.window;
        until(&mut self.client, "the pointer on the window", |client| {
            let (on, at) = client.pointer_position()?;
            (on == Some(window)).then_some(at)
        })
    }
}

/// Waits (round trips to kokewm) until `found` finds something in what `client` received.
fn until<T>(client: &mut TestClient, what: &str, found: impl Fn(&TestClient) -> Option<T>) -> T {
    let found = poll(TIMEOUT, POLL, || {
        client.roundtrip_blocking().expect("a round trip");
        found(client)
    });
    found.unwrap_or_else(|| panic!("{what}: not within {TIMEOUT:?}"))
}

/// Starts kokewm on the state directory `state`, with `config` added to its configuration.
fn start(session: &HeadlessSession, artifacts: &Artifacts, state: &Path, config: &str) -> Kokewm {
    let file = session
        .sandbox()
        .dir(SandboxDir::Config)
        .join("kokewm/config.toml");
    fs::write(file, format!("{CONFIG}\n{config}")).expect("kokewm's configuration");
    let args = [
        "--backend",
        "headless",
        "--outputs",
        "1920x1080@60",
        "--validation",
        "fatal",
        "--census-check",
        "--state-dir",
        state.to_str().expect("a UTF-8 artifact path"),
    ];
    let launch = Launch {
        wire_log: false,
        commit_trace: false,
        ..Launch::default()
    };
    Kokewm::start(session, artifacts, &args, launch)
}

/// The states of the window of application `app_id`, once it is mapped.
fn states(session: &HeadlessSession, kokewm: &Kokewm, app_id: &str) -> Vec<String> {
    let found = poll(TIMEOUT, POLL, || {
        let response = ask(session, kokewm, &Request::ToplevelList);
        let Response::Ok(payload) = response else {
            panic!("the windows were refused: {response:?}");
        };
        let list: reply::ToplevelList = reply::decode(payload).expect("the windows");
        let mut windows = list.toplevels.into_iter();
        windows.find(|window| window.info.app_id == app_id)
    });
    let window = found.unwrap_or_else(|| panic!("{app_id}: no window within {TIMEOUT:?}"));
    window.info.state
}

fn is_minimized(states: &[String]) -> bool {
    states.iter().any(|state| state == "minimized")
}

/// The application `[[startup]]` starts: it asks for the session `id` as any program that is
/// started, and lasts as long as kokewm.
fn startup_client(id: &str) {
    let variable = |name| std::env::var_os(name).unwrap_or_else(|| panic!("no {name}"));
    let socket = PathBuf::from(variable("XDG_RUNTIME_DIR")).join(variable("WAYLAND_DISPLAY"));
    let client = TestClient::connect_socket(&socket).expect("a connection");
    let mut app = App::start(client, STARTED, SessionReason::Launch, Some(id));
    while app.client.roundtrip_blocking().is_ok() {
        std::thread::sleep(POLL);
    }
}

#[test]
fn headless_windows_come_back_after_a_restart() {
    if let Ok(id) = std::env::var(STARTUP_CLIENT) {
        return startup_client(&id);
    }
    let artifacts = Artifacts::new("headless_windows_come_back_after_a_restart");
    let session = HeadlessSession::start();
    let state = artifacts.path("state");
    fs::create_dir(&state).expect("the state directory");

    let mut kokewm = start(&session, &artifacts, &state, "");
    let mut moved = App::start(kokewm.connect(), MOVED, SessionReason::Launch, None);
    let pointer = moved.client.virtual_pointer(None).expect("a pointer");
    let go_to = |[x, y]: [u32; 2]| {
        pointer.motion_absolute(0, x, y, OUTPUT.0, OUTPUT.1);
        pointer.frame();
    };
    let from = [100, 100];
    go_to(from);
    let (x, y) = moved.pointer();
    // The window's place on the screen, from the pointer's on the window.
    let origin = (f64::from(from[0]) - x, f64::from(from[1]) - y);
    let grip = [origin.0 + GRIP.0, origin.1 + GRIP.1].map(|at| at as u32);
    go_to(grip);
    assert_eq!(moved.pointer(), GRIP);
    pointer.button(0, BTN_LEFT, ButtonState::Pressed);
    pointer.frame();
    until(&mut moved.client, "the press", TestClient::press_serial);
    let window = moved.window;
    moved.client.request_move(window).expect("a request");
    moved.client.roundtrip_blocking().expect("a round trip");
    let dropped = [grip[0] + DRAG.0, grip[1] + DRAG.1];
    go_to(dropped);
    pointer.button(0, BTN_LEFT, ButtonState::Released);
    pointer.frame();
    assert_eq!(moved.pointer(), GRIP, "the window went along");

    let [started, later] = [STARTED, LATER].map(|app_id| {
        let mut app = App::start(kokewm.connect(), app_id, SessionReason::Launch, None);
        assert!(!is_minimized(&states(&session, &kokewm, app_id)));
        app.client.set_minimized(app.window).expect("a request");
        app.client.roundtrip_blocking().expect("a round trip");
        assert!(is_minimized(&states(&session, &kokewm, app_id)));
        app
    });
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
    drop(kokewm);

    let program = std::env::current_exe().expect("the test's program");
    let this = format!(
        "{}::headless_windows_come_back_after_a_restart",
        module_path!().split_once("::").expect("a module").1
    );
    let command = [
        "env",
        &format!("{STARTUP_CLIENT}={}", started.id),
        program.to_str().expect("a UTF-8 path"),
        &this,
        "--exact",
        "--nocapture",
    ];
    let startup = format!("[[startup]]\ncommand = {command:?}\n");
    let mut kokewm = start(&session, &artifacts, &state, &startup);
    assert!(
        is_minimized(&states(&session, &kokewm, STARTED)),
        "a program of [[startup]] has its window as it was"
    );
    let launched = App::start(
        kokewm.connect(),
        LATER,
        SessionReason::Launch,
        Some(&later.id),
    );
    assert!(launched.restored);
    assert!(
        !is_minimized(&states(&session, &kokewm, LATER)),
        "somebody started this one, to see it"
    );
    let mut again = App::start(
        kokewm.connect(),
        MOVED,
        SessionReason::SessionRestore,
        Some(&moved.id),
    );
    assert!(again.restored);
    let pointer = again.client.virtual_pointer(None).expect("a pointer");
    pointer.motion_absolute(0, dropped[0], dropped[1], OUTPUT.0, OUTPUT.1);
    pointer.frame();
    assert_eq!(again.pointer(), GRIP, "where it was left");
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}
