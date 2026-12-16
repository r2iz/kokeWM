// SPDX-License-Identifier: GPL-3.0-or-later
//! The process behind a client, as kokeWM names it where people read (the capture sessions'
//! log lines and `kokectl debug capture`, m3-plan C4): its pid from the socket's
//! credentials and its executable from `/proc`. Never anything the client says of itself.

use std::path::PathBuf;

use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::{Client, DisplayHandle};

/// A client's process: its pid and executable, each `None` if unknown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ClientProcess {
    pub(crate) pid: Option<u32>,
    pub(crate) exe: Option<PathBuf>,
}

impl ClientProcess {
    /// The process of `client` on `display` (unknown once it is gone).
    pub(crate) fn of(client: Option<&Client>, display: &DisplayHandle) -> Self {
        let pid = client.and_then(|client| Self::pid_of(&client.id(), display));
        let exe = pid.and_then(|pid| std::fs::read_link(format!("/proc/{pid}/exe")).ok());
        Self { pid, exe }
    }

    /// The pid of the client `id` on `display`, from its socket's credentials (unknown once
    /// it is gone).
    pub(crate) fn pid_of(id: &ClientId, display: &DisplayHandle) -> Option<u32> {
        display
            .backend_handle()
            .get_client_credentials(id.clone())
            .ok()
            .and_then(|credentials| u32::try_from(credentials.pid).ok())
            .filter(|&pid| pid > 0)
    }

    /// Its process's name as the kernel keeps it (`/proc/PID/comm`, at most 15 bytes), if it
    /// is known.
    pub(crate) fn comm(&self) -> Option<String> {
        let comm = std::fs::read_to_string(format!("/proc/{}/comm", self.pid?)).ok()?;
        Some(comm.trim_end_matches('\n').to_owned())
    }
}
