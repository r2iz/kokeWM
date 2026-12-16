// SPDX-License-Identifier: GPL-3.0-or-later
//! ext-workspace on kokewm with the C# default policy (m6-plan W5, 付録 C's C-06 and C-33,
//! 6.1's smoke): a taskbar's manager sees each output's group with the policy's twelve
//! workspaces of its monitor (Wayfire's 4 × 3, named 1–12), activates one and commits, and
//! the output switches to it, told in one `done` (`nested_ext_workspace_activate`); a commit
//! while the session is locked switches nothing and is told nothing until the unlock
//! (`nested_workspace_lock_waits`); one commit over two outputs (kokewm's headless backend:
//! the nested one has a single output) is told in one `done` (`nested_workspace_multi_output_commit`).

use std::fs;
use std::time::Duration;

use kokewm_core::testkit::client::{
    ClientWorkspaces, TestClient, WORKSPACE_ACTIVE, WorkspaceEvent,
};
use nix::sys::signal::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::headless::HeadlessSession;
use crate::input_client::InputClient;
use crate::kokewm::{Kokewm, Launch};
use crate::nested_policy::{CsPolicy, CsSetup, WINDOW, kokewm_config, shown};

/// How many workspaces the default policy declares for each monitor.
const WORKSPACES: usize = 12;
/// How long the policy may take to declare its groups, and an output to switch.
const TIMEOUT: Duration = Duration::from_secs(30);
/// How long a test makes sure that nothing is told.
const QUIET: Duration = Duration::from_millis(500);
const POLL: Duration = Duration::from_millis(20);
/// How long kokewm may take to exit once asked to.
const EXIT_TIMEOUT: Duration = Duration::from_secs(20);
/// The headless outputs of the multi-output commit.
const OUTPUTS: &str = "1280x720@60,1280x720@60";

/// A taskbar: a client that bound a workspace manager.
struct Bar {
    client: TestClient,
    m: ClientWorkspaces,
}

impl Bar {
    fn bind(mut client: TestClient) -> Self {
        client.roundtrip_blocking().expect("a round trip");
        let m = client.bind_workspaces().expect("the workspace global");
        client.roundtrip_blocking().expect("a round trip");
        Self { client, m }
    }

    /// Waits (round trips) until `done` holds of what the manager was told.
    fn until(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let reached = poll(TIMEOUT, POLL, || {
            self.client.roundtrip_blocking().expect("a round trip");
            done(self).then_some(())
        });
        assert!(
            reached.is_some(),
            "{what} within {TIMEOUT:?}: {:#?}",
            self.client.told_workspaces(self.m)
        );
    }

    /// The live group of `output`.
    fn group(&self, output: &str) -> Option<usize> {
        self.client.workspace_group_of(self.m, output)
    }

    /// Whether `output`'s group has the policy's twelve workspaces, one of them active.
    fn has_workspaces(&self, output: &str) -> bool {
        let Some(group) = self.group(output) else {
            return false;
        };
        let workspaces: Vec<_> = self
            .client
            .told_workspaces(self.m)
            .iter()
            .filter(|w| !w.removed && w.group == Some(group))
            .collect();
        workspaces.len() == WORKSPACES
            && workspaces
                .iter()
                .filter(|w| w.state & WORKSPACE_ACTIVE != 0)
                .count()
                == 1
    }

    /// `output`'s workspace named `name`.
    fn workspace(&self, output: &str, name: &str) -> usize {
        let group = self.group(output).expect("the output's group");
        self.client
            .workspace_in(self.m, group, name)
            .unwrap_or_else(|| panic!("no workspace {name} on {output}"))
    }

    fn is_active(&self, workspace: usize) -> bool {
        self.client.told_workspaces(self.m)[workspace].state & WORKSPACE_ACTIVE != 0
    }

    fn mark(&self) -> usize {
        self.client.workspace_events(self.m).len()
    }

    fn since(&self, mark: usize) -> &[WorkspaceEvent] {
        &self.client.workspace_events(self.m)[mark..]
    }

    /// How many `done` events came since `mark`.
    fn dones_since(&self, mark: usize) -> usize {
        self.since(mark)
            .iter()
            .filter(|e| **e == WorkspaceEvent::Done)
            .count()
    }

    fn commit(&mut self, workspaces: &[usize]) {
        for &w in workspaces {
            self.client.activate_workspace(self.m, w);
        }
        self.client.commit_workspaces(self.m);
        self.client.roundtrip_blocking().expect("a round trip");
    }

    /// Round trips for [`QUIET`]: nothing may be told meanwhile.
    fn quiet(&mut self, mark: usize, why: &str) {
        let _ = poll(QUIET, POLL, || {
            self.client.roundtrip_blocking().expect("a round trip");
            None::<()>
        });
        assert_eq!(self.since(mark), [], "{why}");
    }
}

/// The smoke: the nested output's group has the policy's workspaces, the first active; the
/// taskbar activates the second, and the output switches to it (its window is hidden), told
/// in one `done`; activating the first brings the window back.
#[test]
fn nested_ext_workspace_activate() {
    let mut p = CsPolicy::start(Artifacts::new("nested_ext_workspace_activate"));
    let window = p.c.map(WINDOW);
    let mut bar = Bar::bind(p.s.kokewm.connect());
    bar.until("the output's twelve workspaces", |b| {
        b.has_workspaces("nested-1")
    });
    let (first, second) = (
        bar.workspace("nested-1", "1"),
        bar.workspace("nested-1", "2"),
    );
    assert!(bar.is_active(first));
    let coordinates = |b: &Bar, w: usize| b.client.told_workspaces(b.m)[w].coordinates.clone();
    assert_eq!(coordinates(&bar, first), [0, 0]);
    assert_eq!(coordinates(&bar, second), [1, 0]);

    let mark = bar.mark();
    bar.commit(&[second]);
    bar.until("the second workspace is active", |b| {
        b.is_active(second) && !b.is_active(first)
    });
    assert_eq!(bar.dones_since(mark), 1, "{:?}", bar.since(mark));
    p.c.until("the first workspace's window is hidden", |c| {
        !shown(c, window)
    });

    bar.commit(&[first]);
    bar.until("the first workspace is active again", |b| {
        b.is_active(first)
    });
    p.c.until("the window shows again", |c| shown(c, window));
}

/// C-33: while the session is locked, a commit switches nothing and is told nothing; the
/// unlock asks the policy, and the switch is told in one `done`.
#[test]
fn nested_workspace_lock_waits() {
    let p = CsPolicy::start(Artifacts::new("nested_workspace_lock_waits"));
    let mut bar = Bar::bind(p.s.kokewm.connect());
    bar.until("the output's twelve workspaces", |b| {
        b.has_workspaces("nested-1")
    });
    let (first, second) = (
        bar.workspace("nested-1", "1"),
        bar.workspace("nested-1", "2"),
    );
    let mut locker = InputClient::connect(&p.s.kokewm);
    locker.client().lock_session().expect("a lock");
    locker.until("the session is locked", TestClient::is_locked);

    let mark = bar.mark();
    bar.commit(&[second]);
    bar.quiet(mark, "nothing is told before the unlock");
    assert!(bar.is_active(first));

    locker.client().unlock_session().expect("an unlock");
    locker.client().roundtrip_blocking().expect("a round trip");
    bar.until("the second workspace is active after the unlock", |b| {
        b.is_active(second) && !b.is_active(first)
    });
    assert_eq!(bar.dones_since(mark), 1, "{:?}", bar.since(mark));
}

/// C-06: one commit activates a workspace of each of two outputs; both switch, told in one
/// `done`. kokewm runs headless with two outputs and the C# default host, and exits with its
/// census back to zero.
#[test]
fn nested_workspace_multi_output_commit() {
    let artifacts = Artifacts::new("nested_workspace_multi_output_commit");
    let session = HeadlessSession::start();
    let tmp = artifacts.path("policy-host-tmp");
    fs::create_dir(&tmp).expect("the host's temporary directory");
    let config = artifacts.path("config");
    fs::create_dir_all(&config).expect("kokewm's configuration directory");
    let host_log = artifacts.path("policy-host.log");
    fs::write(
        config.join("config.toml"),
        kokewm_config(&CsSetup::default_host().dll, &tmp, &host_log, None),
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
    let mut bar = Bar::bind(kokewm.connect());
    bar.until("each output's twelve workspaces", |b| {
        b.has_workspaces("HEADLESS-1") && b.has_workspaces("HEADLESS-2")
    });
    let left = bar.workspace("HEADLESS-1", "2");
    let right = bar.workspace("HEADLESS-2", "5");

    let mark = bar.mark();
    bar.commit(&[left, right]);
    bar.until("both outputs switched", |b| {
        b.is_active(left) && b.is_active(right)
    });
    assert_eq!(bar.dones_since(mark), 1, "{:?}", bar.since(mark));
    let states = bar
        .since(mark)
        .iter()
        .filter(|e| matches!(e, WorkspaceEvent::State(..)))
        .count();
    assert_eq!(states, 4, "two workspaces leave, two become active");

    drop(bar);
    kokewm.signal(Signal::SIGTERM);
    kokewm.expect_exit(0, EXIT_TIMEOUT);
    let failures = kokewm.exit_check_failures();
    assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
}
