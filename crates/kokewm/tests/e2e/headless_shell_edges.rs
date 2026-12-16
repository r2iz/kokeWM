// SPDX-License-Identifier: GPL-3.0-or-later
//! F1's frame end to end (m6-plan F1; the edges and the abnormal shapes that 4b combines): a
//! headless kokewm with two outputs, the C# default host and `--debug-allow-gpu-lost`, the
//! shell's clients bound (`shell_bound`), every abnormal shape (`shell_shapes`), then every
//! e2e edge (`shell_edges`) with a maximized window's scene (`shell_glass`); the bound
//! subscriber's stream stays whole to the host's GiveUp, and kokewm exits with its census at
//! zero.

use std::fs;
use std::time::Duration;

use koke_ipc::Received;
use koke_ipc::event::Event;
use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::headless::HeadlessSession;
use crate::kokewm::{Kokewm, Launch, Sandboxed as _};
use crate::nested_policy::{CsSetup, kokewm_config};
use crate::shell_bound::{ShellBound, TOLD_TIMEOUT};
use crate::shell_edges::{Edge, EdgeRig};
use crate::shell_glass::MaximizedWindow;
use crate::shell_ipc::Ipc;
use crate::shell_shapes::{Shape, ShapeRig};

/// The outputs: two, for the commit over both.
const OUTPUTS: &str = "1280x720@60,1280x720@60";
/// How many workspaces the default policy declares for each monitor.
const WORKSPACES: usize = 12;
/// How long kokewm may take to exit once asked to.
const EXIT_TIMEOUT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(20);

/// The frame's edges, in an order a run can take them: the host's last.
const EDGES: [Edge; 5] = [
    Edge::Lock,
    Edge::Dpms,
    Edge::DeviceLoss,
    Edge::PolicyHang,
    Edge::GiveUp,
];

#[test]
fn headless_shell_edges_frame() {
    let artifacts = Artifacts::new("headless_shell_edges_frame");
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
        "--debug-allow-gpu-lost",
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
    let mut bound = ShellBound::bind(&kokewm, &ipc);
    let mut scene = MaximizedWindow::map(&kokewm);
    bound.until("both heads, the policy's workspaces, the window", |told| {
        told.heads.len() == 2
            && told.outputs().len() == 2
            && told.workspaces.values().all(|w| w.len() == WORKSPACES)
            && told.toplevels.len() == 1
            && told.powers.len() == 2
    });

    let shapes = ShapeRig::new(&kokewm, &ipc);
    for shape in Shape::ALL {
        shapes.run(shape, &mut bound);
    }
    EdgeRig::new(&kokewm, &ipc).run(&EDGES, &mut bound, &mut scene);

    let told = poll(TOLD_TIMEOUT, POLL, || {
        bound
            .settle()
            .unwrap_or_else(|e| panic!("after the edges: {e}"));
        (last_policy(bound.events()) == Some("give_up")).then_some(())
    });
    assert!(
        told.is_some(),
        "the subscriber is not told of the GiveUp last: {:?}",
        last_policy(bound.events())
    );
    drop(scene);
    drop(bound);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}

/// The policy host's state a subscriber that `received` was told of last, by an event or a
/// snapshot.
fn last_policy(received: &[Received]) -> Option<&str> {
    received.iter().rev().find_map(|r| match r {
        Received::Event {
            event: Event::Policy(state),
            ..
        } => Some(state.host.as_str()),
        Received::Sync { snapshot, .. } => snapshot.policy.as_ref().map(|p| p.host.as_str()),
        _ => None,
    })
}
