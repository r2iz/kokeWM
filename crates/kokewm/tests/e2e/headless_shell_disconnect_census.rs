// SPDX-License-Identifier: GPL-3.0-or-later
//! The shell's clients that go leave nothing behind (m6-plan 4.4a's ledger, 4.7, 付録 C の
//! C-22 `shell_clients_disconnect_census`; judgment-log J-4834): on a headless kokewm of two
//! outputs with a window mapped and the C# default host (whose workspaces ext-workspace
//! shows: without a policy there are none to activate), a client binds wlr-foreign-toplevel (version 3),
//! ext-workspace and wlr-output-management (version 4), takes an output-power control of each
//! output, makes a configuration it does not apply and activates a workspace it does not
//! commit, a `kokectl events` subscriber beside it (counted before it goes), and both go without a word (the client's
//! connection closed in the middle of its requests, the subscriber's socket dropped), a
//! thousand times. At every hundredth (the row's ledger at each 100) the shell's census kinds
//! and the subscribers are at zero and the clients, surfaces and toplevels are the window's
//! alone, as before the first; kokewm exits with its census at zero (`--census-check`).
//!
//! F1's `Shape::DisconnectMidway` goes once beside bound clients (`headless_shell_edges`);
//! this one repeats the end alone, so that a leak of one handle a time shows as a count.

use std::fs;
use std::time::Duration;

use kokewm_core::testkit::client::{TestClient, ToldWorkspace, WORKSPACE_ACTIVE};
use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::headless::HeadlessSession;
use crate::input_client::InputClient;
use crate::kokewm::{Kokewm, Launch, Sandboxed as _};
use crate::nested_policy::{CsSetup, WINDOW, kokewm_config};
use crate::shell_bound::SHELL_KINDS;
use crate::shell_ipc::Ipc;

/// The outputs: two, a power control and a head of each.
const OUTPUTS: &str = "1280x720@60,1280x720@60";
/// The clients that go, and how often the census is read.
const ROUNDS: usize = 1000;
const LEDGER_EVERY: usize = 100;
/// The kinds that count the window's client alone between the rounds.
const WINDOW_KINDS: [&str; 3] = ["clients", "surfaces", "toplevels"];
/// How long kokewm may take to let go of what a client that went held, and to exit.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(10);
const EXIT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a client may wait to be told the window, the heads and the policy's workspaces
/// (the host's start, at the first).
const TOLD_TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(10);

#[test]
fn headless_shell_clients_disconnect_census() {
    let artifacts = Artifacts::new("headless_shell_clients_disconnect_census");
    let session = HeadlessSession::start();
    let tmp = artifacts.path("policy-host-tmp");
    fs::create_dir(&tmp).expect("the host's temporary directory");
    let config = artifacts.path("config");
    fs::create_dir_all(&config).expect("kokewm's configuration directory");
    fs::write(
        config.join("config.toml"),
        kokewm_config(
            &CsSetup::default_host().dll,
            &tmp,
            &artifacts.path("policy-host.log"),
            None,
        ),
    )
    .expect("kokewm's configuration");
    let config = config.to_str().expect("a UTF-8 path");
    let args = [
        "--backend",
        "headless",
        "--outputs",
        OUTPUTS,
        "--validation",
        "fatal",
        "--census-check",
        "--config-dir",
        config,
    ];
    let launch = Launch {
        wire_log: false,
        commit_trace: false,
        ..Launch::default()
    };
    let mut kokewm = Kokewm::start(&session, &artifacts, &args, launch);
    let ipc = Ipc::of(session.runtime_dir(), &kokewm);
    let mut window = InputClient::connect(&kokewm);
    window.map(WINDOW);
    let baseline = counts(&ipc, &WINDOW_KINDS);
    assert!(
        baseline.iter().all(|(_, n)| *n > 0),
        "the window's client, surface and toplevel count: {baseline:?}"
    );
    let zero: Vec<(&str, u64)> = SHELL_KINDS.iter().map(|&k| (k, 0)).collect();
    expect(&ipc, "before the first client", &zero, &baseline);

    let mut ledger = String::new();
    for round in 1..=ROUNDS {
        go_midway(&kokewm, &ipc);
        if round % LEDGER_EVERY == 0 {
            expect(
                &ipc,
                &format!("after {round} clients went"),
                &zero,
                &baseline,
            );
            ledger.push_str(&format!("{round}: {:?}\n", ipc.census()));
        }
    }
    artifacts.write("ledger.txt", ledger);

    drop(window);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}

/// One shell client and one subscriber, each gone in the middle of what it asked.
fn go_midway(kokewm: &Kokewm, ipc: &Ipc) {
    let events = ipc.subscribe();
    let mut c = kokewm.connect();
    c.roundtrip_blocking().expect("a round trip");
    let taskbar = c.bind_taskbar(3).expect("the foreign-toplevel manager");
    let workspaces = c.bind_workspaces().expect("the workspace manager");
    let heads = c.bind_output_manager(4).expect("the output manager");
    for name in c.output_names() {
        c.output_power(&name).expect("a power control");
    }
    until(
        &mut c,
        "the window, the heads and the workspaces told",
        |c| {
            !c.taskbar_toplevels(taskbar).is_empty()
                && c.output_serial(heads).is_some()
                && c.told_workspaces(workspaces).iter().any(inactive)
        },
    );
    let subscribed = poll(TOLD_TIMEOUT, POLL, || {
        (ipc.kind("ipc.subscribers").count == 1).then_some(())
    });
    assert!(
        subscribed.is_some(),
        "the subscriber is counted before it goes"
    );
    let serial = c.output_serial(heads).expect("a serial");
    let configuration = c.create_output_configuration(heads, serial);
    let head = c.told_heads(heads)[0].head.expect("the head's object");
    let enabled = c.enable_output_head(configuration, head);
    c.set_output_head_scale(enabled, 2.0);
    let shown_next = c
        .told_workspaces(workspaces)
        .iter()
        .position(inactive)
        .expect("an inactive workspace");
    c.activate_workspace(workspaces, shown_next);
    c.roundtrip_blocking().expect("a round trip");
    drop(c);
    drop(events);
}

/// Whether `w` is a workspace a taskbar may activate: there, and not shown.
fn inactive(w: &ToldWorkspace) -> bool {
    !w.removed && w.state & WORKSPACE_ACTIVE == 0
}

/// Round trips `c` until `done` holds of what it was told.
fn until(c: &mut TestClient, what: &str, done: impl Fn(&TestClient) -> bool) {
    let told = poll(TOLD_TIMEOUT, POLL, || {
        c.roundtrip_blocking().expect("a round trip");
        done(c).then_some(())
    });
    assert!(told.is_some(), "{what}: not within {TOLD_TIMEOUT:?}");
}

/// The counts of `kinds` in kokewm's census.
fn counts(ipc: &Ipc, kinds: &[&'static str]) -> Vec<(&'static str, u64)> {
    let census = ipc.census();
    kinds
        .iter()
        .map(|&kind| (kind, census.get(kind).map_or(0, |k| k.count)))
        .collect()
}

/// Waits until the shell's kinds count `shell` and the window's `window`.
fn expect(ipc: &Ipc, what: &str, shell: &[(&str, u64)], window: &[(&str, u64)]) {
    let mut now = (Vec::new(), Vec::new());
    let drained = poll(DRAIN_TIMEOUT, POLL, || {
        now = (counts(ipc, &SHELL_KINDS), counts(ipc, &WINDOW_KINDS));
        (now.0 == shell && now.1 == window).then_some(())
    });
    assert!(
        drained.is_some(),
        "{what}: the census is {now:?} where {shell:?} and {window:?} were due"
    );
}
