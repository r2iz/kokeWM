// SPDX-License-Identifier: GPL-3.0-or-later
//! What can go wrong with PipeWire. PipeWire's own error type is not part of the API
//! (ADR-007, M3-0 addendum 1): it is kept as the source.

/// A PipeWire connection or stream failed.
#[derive(Debug, thiserror::Error)]
pub enum StreamError {
    /// The socket could not be reached.
    #[error("cannot connect to PipeWire at {path}: {source}")]
    Connect {
        /// The socket.
        path: std::path::PathBuf,
        /// What connecting reported.
        #[source]
        source: std::io::Error,
    },
    /// PipeWire refused or failed what was asked (`what`).
    #[error("PipeWire cannot {what}: {source}")]
    PipeWire {
        /// What was asked.
        what: &'static str,
        /// What PipeWire reported.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// The connection to the daemon broke.
    #[error("the PipeWire connection broke: {0}")]
    Disconnected(String),
    /// The buffer is not one the stream holds free.
    #[error("the buffer {0} is not free")]
    NotFree(u64),
}

impl StreamError {
    pub(crate) fn pipewire(what: &'static str, e: pipewire::Error) -> Self {
        Self::PipeWire {
            what,
            source: Box::new(e),
        }
    }
}
