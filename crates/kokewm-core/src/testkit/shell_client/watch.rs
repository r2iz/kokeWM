// SPDX-License-Identifier: GPL-3.0-or-later
//! `foreign-toplevel watch`, `workspace watch` and `output-management watch` (m6-s11 3): the
//! client binds the protocol's manager as a taskbar, a workspace bar or wdisplays does, and
//! records every event it is told as it comes ([`super::records`]), asking nothing.

use std::io::Write;
use std::time::Duration;

use super::ending::{self, How, Stop};
use super::records::{output_record, toplevel_record, workspace_record};
use super::{Ended, POLL, ShellClientError};
use crate::testkit::client::TestClient;

/// The version of zwlr_foreign_toplevel_manager_v1 a watch binds (waybar's).
const TOPLEVELS_VERSION: u32 = 3;
/// The version of zwlr_output_manager_v1 a watch binds (wdisplays' and kanshi's newest).
const OUTPUTS_VERSION: u32 = 4;

/// The protocol a watch records.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Watched {
    /// wlr-foreign-toplevel-management: the handles, their outputs and states.
    Toplevels,
    /// ext-workspace: the groups, the workspaces and their states.
    Workspaces,
    /// wlr-output-management: the heads, their modes and the serials.
    Outputs,
}

/// Records `watched` on `client` (connected, its globals bound) to `out` as it comes
/// (`now_ms` the time of each record), for `wait`, or until `stop` says its input ended
/// without it, or until it is told to end; its last record says how it ended
/// ([`ending::ended_record`]: a failure, a bind's among them, is recorded as `error`).
pub fn run_watch(
    client: &mut TestClient,
    watched: Watched,
    wait: Option<Duration>,
    mut now_ms: impl FnMut() -> u64,
    mut stop: impl FnMut() -> Stop,
    out: &mut impl Write,
) -> Result<Ended, ShellClientError> {
    let ran = watch(client, watched, wait, &mut now_ms, &mut stop, out);
    ending::end(
        ran.map(|how| (how, Ended::Done)),
        &mut now_ms,
        &mut stop,
        out,
    )
}

fn watch(
    client: &mut TestClient,
    watched: Watched,
    wait: Option<Duration>,
    now_ms: &mut impl FnMut() -> u64,
    stop: &mut impl FnMut() -> Stop,
    out: &mut impl Write,
) -> Result<How, ShellClientError> {
    let mut source = Source::bind(client, watched)?;
    let start = now_ms();
    loop {
        client.roundtrip_blocking()?;
        source.record(client, now_ms, out)?;
        out.flush()?;
        let waited = Duration::from_millis(now_ms().saturating_sub(start));
        match (wait, stop()) {
            (_, Stop::Terminated) => return Ok(How::Term),
            (Some(wait), _) if waited >= wait => return Ok(How::Time),
            (None, Stop::InputEnded) => return Ok(How::Done),
            _ => std::thread::sleep(POLL),
        }
    }
}

/// The manager a watch bound, and how many of its events it recorded.
pub(crate) enum Source {
    Toplevels(crate::testkit::client::ClientTaskbar, usize),
    Workspaces(crate::testkit::client::ClientWorkspaces, usize),
    Outputs(usize),
}

impl Source {
    pub(crate) fn bind(
        client: &mut TestClient,
        watched: Watched,
    ) -> Result<Self, ShellClientError> {
        Ok(match watched {
            Watched::Toplevels => Self::Toplevels(client.bind_taskbar(TOPLEVELS_VERSION)?, 0),
            Watched::Workspaces => Self::Workspaces(client.bind_workspaces()?, 0),
            Watched::Outputs => {
                client.bind_output_manager(OUTPUTS_VERSION)?;
                Self::Outputs(client.output_management_events().len())
            }
        })
    }

    /// Records what came since the last call.
    pub(crate) fn record(
        &mut self,
        client: &TestClient,
        now_ms: &mut impl FnMut() -> u64,
        out: &mut impl Write,
    ) -> Result<(), ShellClientError> {
        let lines: Vec<String> = match self {
            Self::Toplevels(bar, seen) => {
                let events = client.taskbar_events(*bar);
                let t = now_ms();
                let lines = events[*seen..]
                    .iter()
                    .filter_map(|e| toplevel_record(t, e))
                    .collect();
                *seen = events.len();
                lines
            }
            Self::Workspaces(manager, seen) => {
                let events = client.workspace_events(*manager);
                let t = now_ms();
                let lines = events[*seen..]
                    .iter()
                    .filter_map(|e| workspace_record(t, e))
                    .collect();
                *seen = events.len();
                lines
            }
            Self::Outputs(seen) => {
                let events = client.output_management_events();
                let t = now_ms();
                let lines = events[*seen..]
                    .iter()
                    .filter_map(|e| output_record(t, e))
                    .collect();
                *seen = events.len();
                lines
            }
        };
        for line in lines {
            writeln!(out, "{line}")?;
        }
        Ok(())
    }
}
