// SPDX-License-Identifier: GPL-3.0-or-later
//! A capture session as kokeWM's log names it (m3-plan C4; ADR-010 decision 17): one INFO
//! line when it starts and one when it ends, with its client's pid and executable, the kind
//! of its source and its sink; the end's with the frames it delivered, clipped and tone
//! mapped (`frames`, `hdr_clipped`, `hdr_tonemapped_frames`, as `kokectl debug capture`
//! names them: S10's s10-capture reads them, m5b-plan 7.2). Never a title (m3-plan 3 の 51):
//! until M6 shows that the screen is captured, these lines and `kokectl debug capture` tell
//! who captures what.

use super::copy_sink::SinkCounts;
use crate::app::client::ClientProcess;

/// A session's log lines: its start is logged when this is made, its end by its holder when
/// the session goes ([`LoggedSession::ended`]).
#[derive(Debug)]
pub(super) struct LoggedSession {
    id: u64,
    process: ClientProcess,
    source: &'static str,
    sink: &'static str,
}

impl LoggedSession {
    /// Logs the start of session `id` of `process`, of a `source` (`output`, `toplevel`)
    /// into a `sink` (`image-copy`, `image-copy-cursor`).
    pub(super) fn start(
        id: u64,
        process: ClientProcess,
        source: &'static str,
        sink: &'static str,
    ) -> Self {
        let logged = Self {
            id,
            process,
            source,
            sink,
        };
        logged.log("capture session started");
        logged
    }

    /// The session's client.
    pub(super) fn process(&self) -> &ClientProcess {
        &self.process
    }

    /// The kind of its source.
    pub(super) fn source(&self) -> &'static str {
        self.source
    }

    /// The kind of its sink.
    pub(super) fn sink(&self) -> &'static str {
        self.sink
    }

    /// Logs the end of the session, which counted `counts`.
    pub(super) fn ended(&self, counts: SinkCounts) {
        let (pid, exe) = self.who();
        tracing::info!(
            session = self.id,
            pid = %pid,
            exe = %exe,
            source = self.source,
            sink = self.sink,
            frames = counts.delivered,
            hdr_clipped = counts.hdr_clipped,
            hdr_tonemapped_frames = counts.hdr_tonemapped,
            "capture session ended"
        );
    }

    fn log(&self, message: &'static str) {
        let (pid, exe) = self.who();
        tracing::info!(
            session = self.id,
            pid = %pid,
            exe = %exe,
            source = self.source,
            sink = self.sink,
            "{message}"
        );
    }

    /// Its client's pid and executable as the lines write them (`-` for unknown).
    fn who(&self) -> (String, String) {
        let pid = self
            .process
            .pid
            .map_or_else(|| "-".to_owned(), |pid| pid.to_string());
        let exe = self
            .process
            .exe
            .as_ref()
            .map_or_else(|| "-".to_owned(), |exe| exe.display().to_string());
        (pid, exe)
    }
}
