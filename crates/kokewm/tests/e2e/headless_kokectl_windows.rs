// SPDX-License-Identifier: GPL-3.0-or-later
//! `kokectl toplevel move|send|maximize` and `kokectl session exit` on a headless kokewm with
//! two outputs and no policy host (ADR-020 decisions 13 to 16), the kokectl of
//! `KOKEWM_E2E_KOKECTL` (which check-gpu.sh builds): what `toplevel list --json` tells is where
//! the window was put, a refusal exits 1 and says why, and the exit is answered before kokewm
//! ends as on the exit binding: with status 0, its exit checks and census passed.

use std::process::Output;
use std::time::Duration;

use koke_ipc::reply::{self, Geometry};
use koke_ipc::{LineCodec, Value};
use kokewm_core::testkit::client::DecorationMode;

use crate::artifacts::Artifacts;
use crate::deadline::{output_within, poll};
use crate::headless::HeadlessSession;
use crate::input_client::InputClient;
use crate::kokewm::{Kokewm, Launch, Sandboxed};

/// The variable that names the kokectl under test.
const KOKECTL_VAR: &str = "KOKEWM_E2E_KOKECTL";
/// 960x720 and 640x480 logical, side by side.
const OUTPUTS: &str = "960x720@60:1,640x480@60:1";
const WINDOW: (i32, i32) = (200, 120);
const APP_ID: &str = "kokewm-e2e-windows";
const TIMEOUT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(50);

/// kokectl's output of `args` against `kokewm` of `session`, in its sandbox.
fn kokectl(session: &HeadlessSession, kokewm: &Kokewm, args: &[&str]) -> Output {
    let Some(bin) = std::env::var_os(KOKECTL_VAR) else {
        panic!("{KOKECTL_VAR} is not set: run e2e through scripts/check-gpu.sh");
    };
    let socket = koke_ipc::address::socket_path(
        Some(session.runtime_dir().as_os_str()),
        kokewm.socket().as_ref(),
    )
    .expect("the IPC socket's path");
    let mut command = session.command(&bin);
    command.args(args).env("KOKEWM_SOCKET", socket);
    session.assert_in_sandbox(&command);
    output_within(&mut command, TIMEOUT).unwrap_or_else(|e| panic!("kokectl {args:?}: {e}"))
}

/// The standard output of kokectl's `args`, which must exit 0.
fn done(session: &HeadlessSession, kokewm: &Kokewm, args: &[&str]) -> String {
    let output = kokectl(session, kokewm, args);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "kokectl {args:?}: {stderr}");
    String::from_utf8(output.stdout).expect("UTF-8")
}

/// The JSON kokectl's `args` print, one line.
fn json(session: &HeadlessSession, kokewm: &Kokewm, args: &[&str]) -> Value {
    let mut lines = LineCodec::default();
    lines.push(done(session, kokewm, args).as_bytes());
    lines.next_value().expect("JSON").expect("a whole line")
}

/// The one window, as `toplevel list --json` tells it.
fn listed(session: &HeadlessSession, kokewm: &Kokewm) -> Option<reply::ListedToplevel> {
    let list = json(session, kokewm, &["toplevel", "list", "--json"]);
    let list = reply::decode::<reply::ToplevelList>(list).expect("a list");
    list.toplevels.into_iter().find(|t| t.info.app_id == APP_ID)
}

#[test]
fn headless_kokectl_moves_a_window_and_ends_the_session() {
    let artifacts = Artifacts::new("headless_kokectl_moves_a_window_and_ends_the_session");
    let session = HeadlessSession::start();
    let args = [
        "--backend",
        "headless",
        "--outputs",
        OUTPUTS,
        "--validation",
        "fatal",
        "--census-check",
    ];
    let launch = Launch {
        wire_log: false,
        commit_trace: false,
        ..Launch::default()
    };
    let mut kokewm = Kokewm::start(&session, &artifacts, &args, launch);
    let mut client = InputClient::connect(&kokewm);
    client.map_with(WINDOW, |c, t| {
        c.decorate(t, Some(DecorationMode::Client))
            .expect("a decoration");
        c.set_app_id(t, APP_ID).expect("an app_id");
    });
    let window = poll(TIMEOUT, POLL, || listed(&session, &kokewm)).expect("kokewm lists it");
    let id = window.info.id.as_str();
    let (first, second) = {
        let outputs = json(&session, &kokewm, &["outputs", "--json"]);
        let outputs = reply::decode::<reply::Outputs>(outputs).expect("the outputs");
        let mut names = outputs.outputs.into_iter().map(|o| o.name);
        (names.next().expect("one"), names.next().expect("another"))
    };
    let at = |x, y| Geometry {
        x,
        y,
        width: f64::from(WINDOW.0),
        height: f64::from(WINDOW.1),
    };

    done(&session, &kokewm, &["toplevel", "move", id, "40", "30"]);
    let moved = listed(&session, &kokewm).expect("listed");
    assert_eq!(moved.geometry, Some(at(40.0, 30.0)));
    assert_eq!(moved.info.output.as_deref(), Some(first.as_str()));

    let send = ["toplevel", "send", id, "--output", &second, "--json"];
    assert_eq!(done(&session, &kokewm, &send), "null\n");
    let sent = listed(&session, &kokewm).expect("listed");
    assert_eq!(sent.geometry, Some(at(1000.0, 30.0)));
    assert_eq!(sent.info.output.as_deref(), Some(second.as_str()));

    done(&session, &kokewm, &["toplevel", "maximize", id, "on"]);
    let refused = kokectl(&session, &kokewm, &["toplevel", "move", id, "0", "0"]);
    assert_eq!(refused.status.code(), Some(1));
    let why = String::from_utf8_lossy(&refused.stderr);
    assert!(why.contains("maximize"), "{why}");

    // Nothing to press twice; the answer comes before the end.
    assert_eq!(done(&session, &kokewm, &["session", "exit"]), "");
    drop(client);
    kokewm.expect_exit(0, TIMEOUT);
    assert_eq!(kokewm.exit_check_failures(), [""; 0]);
    let log = kokewm.log();
    assert!(log.contains("exiting on kokectl's request"), "{log}");
}
