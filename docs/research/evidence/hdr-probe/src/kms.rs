// SPDX-License-Identifier: GPL-3.0-or-later
//! The probe's boundary to the display device: making the blobs and test images its requests
//! refer to, committing requests, reading properties back, and waiting for page flips and
//! seat events. `device::drm_kms::DrmKms` in a run, `testing::FakeKms` in the tests.

use std::io;
use std::time::{Duration, Instant};

use crate::atomic::{AtomicRequest, CommitFlags, Errno, Object, Value};
use crate::facts::ModeFacts;
use crate::hdr_metadata::BLOB_SIZE;

/// What the probe needs of the display device.
pub(crate) trait Kms {
    /// Makes the MODE_ID blob of `mode`, which `Value::ModeBlob` then names.
    fn create_mode_blob(&mut self, mode: &ModeFacts) -> Result<(), KmsError>;
    /// Makes the HDR_OUTPUT_METADATA blob, which `Value::HdrBlob` then names.
    fn create_hdr_blob(&mut self, blob: &[u8; BLOB_SIZE]) -> Result<(), KmsError>;
    /// Makes a `width`×`height` framebuffer showing test image `step`, which
    /// `Value::Image(step)` then names.
    fn create_image(&mut self, step: u8, width: u16, height: u16) -> Result<(), KmsError>;
    /// One DRM_IOCTL_MODE_ATOMIC of `request` with `flags`.
    fn commit(&mut self, request: &AtomicRequest, flags: CommitFlags) -> Result<(), CommitError>;
    /// The current value of property `property_id` of `object`.
    fn read(&mut self, object: Object, property_id: u32) -> Result<u64, KmsError>;
    /// Waits up to `timeout` for the device's page-flip events and the seat's events. A
    /// broken seat connection is an error here, not a paused session.
    fn pump(&mut self, timeout: Duration) -> Result<Pumped, KmsError>;
    /// Destroys what the `create_*` calls made. Errors are only logged by the device.
    fn release(&mut self);
}

/// What one `Kms::pump` saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pumped {
    /// The CRTCs whose page flip completed.
    pub(crate) flipped: Vec<u32>,
    /// False once the seat paused the session (its Disable event): the fd is no longer the
    /// DRM master, so the kernel refuses its commits with EACCES.
    pub(crate) session_active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum CommitError {
    #[error("{0}")]
    Rejected(Errno),
    #[error("{0} was not made before the commit")]
    Unresolved(Value),
}

#[derive(Debug, thiserror::Error)]
#[error("{operation}: {source}")]
pub(crate) struct KmsError {
    pub(crate) operation: &'static str,
    #[source]
    pub(crate) source: io::Error,
}

/// Monotonic time since the probe started.
pub(crate) trait Clock {
    fn now(&self) -> Duration;
}

/// The process's monotonic clock.
pub(crate) struct MonotonicClock(Instant);

impl MonotonicClock {
    #[expect(
        clippy::disallowed_methods,
        reason = "the probe's one clock: everything else takes time from `Clock`"
    )]
    pub(crate) fn start() -> Self {
        Self(Instant::now())
    }
}

impl Clock for MonotonicClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}
