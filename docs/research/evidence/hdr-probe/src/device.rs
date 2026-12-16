// SPDX-License-Identifier: GPL-3.0-or-later
//! The real display device: reading its facts, the read-only card of --dry-run, the card
//! opened through the seat, and the `Kms` the probe runs on. Nothing here runs in the
//! tests: they use `testing::FakeKms` and the recorded facts.

pub(crate) mod drm_kms;
pub(crate) mod mode;
pub(crate) mod read;
pub(crate) mod read_only;
pub(crate) mod seat;

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use crate::atomic::Errno;
use crate::safety::SafetyError;

#[derive(Debug, thiserror::Error)]
pub(crate) enum DeviceError {
    #[error(transparent)]
    Safety(#[from] SafetyError),
    #[error("cannot read {path}: {source}")]
    Read { path: PathBuf, source: io::Error },
    #[error("cannot open the seat (run the probe from a VT login): {0}")]
    Seat(Errno),
    #[error("the seat did not become active within {0:?}")]
    SeatInactive(Duration),
    #[error("cannot open {path} through the seat: {errno}")]
    Open { path: PathBuf, errno: Errno },
    #[error("cannot set the client capability {capability}: {source}")]
    ClientCapability {
        capability: &'static str,
        source: io::Error,
    },
    #[error("cannot read the KMS state: {0}")]
    Query(#[from] io::Error),
}
