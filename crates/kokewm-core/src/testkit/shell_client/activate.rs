// SPDX-License-Identifier: GPL-3.0-or-later
//! `workspace activate` (m6-plan 7.0, 7.1 s11-workspaces; m6-s11 3): the client binds
//! ext-workspace first, waits, then asks each target workspace active in one commit, and
//! records what it is told from then on, until every target is told active with a `done`.
//! Started right before a lock, its commit comes while the session is locked (kokeWM holds it
//! until the unlock: 4.4a); with two outputs' workspaces it is one bundled commit.

use std::io::Write;
use std::time::Duration;

use koke_ipc::Value;

use super::records::{record, workspace_record};
use super::{Ended, POLL, ShellClientError};
use crate::testkit::client::{TestClient, WORKSPACE_ACTIVE, WorkspaceEvent};

/// How long the client waits for the targets to be told active, unless told otherwise.
const DEFAULT_WAIT: Duration = Duration::from_secs(60);

/// A workspace to activate: the `number`th (from 1) of the group on `output`, in the order
/// the group told its workspaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivateTarget {
    pub output: String,
    pub number: usize,
}

/// The arguments of `workspace activate`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivateArgs {
    pub targets: Vec<ActivateTarget>,
    /// How long after it bound it commits (`--after`).
    pub after: Duration,
    /// How long it waits for the targets after its commit (`--for`).
    pub wait: Option<Duration>,
}

/// Runs `workspace activate` on `client` (connected, its globals bound): the records to `out`
/// (`now_ms` the time of each). `Done` once every target was told active and a `done`
/// followed; `TimedOut` if not in time.
pub fn run_workspace_activate(
    client: &mut TestClient,
    args: &ActivateArgs,
    mut now_ms: impl FnMut() -> u64,
    out: &mut impl Write,
) -> Result<Ended, ShellClientError> {
    let manager = client.bind_workspaces()?;
    client.roundtrip_blocking()?;
    let mut targets = Vec::new();
    for target in &args.targets {
        let missing = || {
            ShellClientError::Usage(format!(
                "no workspace {} in the group of {}",
                target.number, target.output
            ))
        };
        let group = client
            .workspace_group_of(manager, &target.output)
            .ok_or_else(missing)?;
        let workspace = *client.workspace_groups(manager)[group]
            .workspaces
            .get(target.number.checked_sub(1).ok_or_else(missing)?)
            .ok_or_else(missing)?;
        writeln!(
            out,
            "{}",
            record(
                now_ms(),
                &[
                    ("event", Value::from("bound")),
                    ("output", Value::from(target.output.as_str())),
                    ("group", Value::from(group)),
                    ("workspace", Value::from(workspace)),
                ],
            )
        )?;
        targets.push(workspace);
    }
    out.flush()?;
    let bound = now_ms();
    while Duration::from_millis(now_ms().saturating_sub(bound)) < args.after {
        std::thread::sleep(POLL);
        client.roundtrip_blocking()?;
    }
    let mut seen = client.workspace_events(manager).len();
    for &workspace in &targets {
        client.activate_workspace(manager, workspace);
    }
    client.commit_workspaces(manager);
    writeln!(
        out,
        "{}",
        record(
            now_ms(),
            &[
                ("event", Value::from("committed")),
                ("workspaces", Value::from(targets.clone())),
            ],
        )
    )?;
    out.flush()?;
    let committed = now_ms();
    let wait = args.wait.unwrap_or(DEFAULT_WAIT);
    let told = client.told_workspaces(manager);
    let mut active: Vec<usize> = (0..told.len())
        .filter(|&w| told[w].state & WORKSPACE_ACTIVE != 0)
        .collect();
    let already = targets.iter().all(|w| active.contains(w));
    loop {
        client.roundtrip_blocking()?;
        let events = client.workspace_events(manager);
        let t = now_ms();
        let mut done = false;
        for event in &events[seen..] {
            if let Some(line) = workspace_record(t, event) {
                writeln!(out, "{line}")?;
            }
            match *event {
                WorkspaceEvent::State(w, state) if state & WORKSPACE_ACTIVE != 0 => {
                    active.push(w);
                }
                WorkspaceEvent::State(w, _) => active.retain(|&a| a != w),
                WorkspaceEvent::Done => done = targets.iter().all(|w| active.contains(w)),
                _ => {}
            }
        }
        seen = events.len();
        out.flush()?;
        // Targets that were active already change nothing: no `done` need follow.
        let settled = already && Duration::from_millis(t.saturating_sub(committed)) >= POLL * 20;
        if done || settled {
            return Ok(Ended::Done);
        }
        if Duration::from_millis(t.saturating_sub(committed)) >= wait {
            return Ok(Ended::TimedOut);
        }
        std::thread::sleep(POLL);
    }
}
