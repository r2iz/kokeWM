// SPDX-License-Identifier: GPL-3.0-or-later
//! The device-loss recovery (ADR-021, m3-plan Z2).
//!
//! When the GPU is lost, kokeWM does not end the session: it rebuilds the Vulkan device and
//! everything above it for a new generation, keeping the clients connected and the KMS side
//! (the DRM compositor, the GBM buffer objects and the framebuffers). This module owns the
//! *order* of the rebuild and the guards that decide when to give up; the backend does each
//! step for its outputs ([`RebuildHost`]), and the device of a generation is opened by a
//! [`RenderDeviceFactory`]. It holds no list of owners: each owner of GPU objects rebuilds
//! itself on the new generation.
//!
//! A detected loss is only recorded ([`Recovery::lost`]); the rebuild runs later at a safe
//! point of the loop ([`Recovery::run_pending`]), and nothing renders until then
//! ([`Recovery::blocks_rendering`]). It gives up (exit code 1, as before Z2):
//! - after too many losses in a window ([`RecoveryLimits`]),
//! - when a step fails ([`RecoveryError`]), and
//! - when a rebuild does not flip a frame of the new device in time ([`Recovery::tick`]).
//!
//! Pure apart from the backend's steps: the caller passes the time, and the backend tells
//! the time a rebuild ended ([`RebuildHost::now`]).

mod guard;
mod rebuild;

use std::error::Error;
use std::fmt;
use std::time::Duration;

use koke_gpu::DeviceEpoch;
use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;

use crate::input::OutputId;
use crate::output::PresentedFrame;
use guard::RecoveryGuard;
pub(crate) use guard::RecoveryLimits;
pub(crate) use rebuild::{
    Installed, LostGpu, QuiesceOutcome, RebuildHost, RecoveryError, RenderDeviceFactory,
    replace_scenes,
};

/// How long the quiesce of a loss the driver reported waits for the kernel to finish or
/// cancel the lost device's latest submission (z2-rebuild plan 3.2 step 1).
pub(crate) const LOST_RETIRE_WAIT: Duration = Duration::from_secs(2);

/// What the recovery does next.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum RecoveryStep {
    /// Rebuild the device for a new generation.
    Rebuild,
    /// Give up: the loss is fatal (exit code 1).
    GiveUp,
}

/// Why a device loss was recorded, for the log and the injection entry.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum LostCause {
    /// A real `VK_ERROR_DEVICE_LOST` from a submission, a completion or the maintenance.
    Detected,
    /// Injected through `kokectl debug gpu-lost` (only with `--debug-allow-gpu-lost`).
    Injected,
}

/// Whether a loss the driver reported (not an injected one) is rebuilt in-process.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum RealLoss {
    /// Rebuild it, once the kernel has confirmed the end of the lost device's work: the
    /// default since 2026-12-10 (the user's answer J-12539, without the S7 run that ADR-021
    /// decision 11 waited for).
    #[default]
    Rebuild,
    /// End the session (exit code 1), as by default until 2026-12-10
    /// (`--debug-exit-on-real-loss`): also a detected loss whose device then went idle.
    Exit,
}

/// How the recovery of a session behaves.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecoveryPolicy {
    pub(crate) limits: RecoveryLimits,
    pub(crate) real_loss: RealLoss,
}

impl Default for RecoveryPolicy {
    fn default() -> Self {
        Self {
            limits: RecoveryLimits::PRODUCTION,
            real_loss: RealLoss::default(),
        }
    }
}

/// A finished rebuild, as logged.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rebuilt {
    /// The session's rebuilds so far, this one included.
    pub(crate) n: u64,
    /// The first detection of the loss.
    pub(crate) cause: LostCause,
    /// The new generation.
    pub(crate) epoch: DeviceEpoch,
    /// The old device's last point, where the new timeline starts.
    pub(crate) timeline_from: GpuPoint,
    /// What the quiesce proved.
    pub(crate) outcome: QuiesceOutcome,
    /// A `vkQueueSubmit2` of the lost device returned `VK_ERROR_DEVICE_LOST`.
    pub(crate) submit_failed: bool,
    /// The devices alive after the rebuild.
    pub(crate) devices: u64,
}

/// The recovery of one session: the loss waiting for its rebuild, the guards, and the
/// number of rebuilds.
#[derive(Debug)]
pub(crate) struct Recovery {
    guard: RecoveryGuard,
    real_loss: RealLoss,
    pending: Option<LostCause>,
    rebuilds: u64,
}

impl Recovery {
    /// A recovery with `policy` and no loss yet.
    pub(crate) fn new(policy: RecoveryPolicy) -> Self {
        Self {
            guard: RecoveryGuard::new(policy.limits),
            real_loss: policy.real_loss,
            pending: None,
            rebuilds: 0,
        }
    }

    /// A device loss was detected at `now`. `Rebuild` leaves the rebuild pending for
    /// [`run_pending`](Self::run_pending); `GiveUp` ends the session. A detection while a
    /// rebuild is pending is the same loss: it is not counted again.
    pub(crate) fn lost(&mut self, cause: LostCause, now: MonoTime) -> RecoveryStep {
        if self.pending.is_some() {
            tracing::debug!(?cause, "the lost GPU is seen again before its rebuild");
            return RecoveryStep::Rebuild;
        }
        tracing::warn!(?cause, "gpu lost");
        let step = self.guard.lost(now);
        match step {
            RecoveryStep::Rebuild => self.pending = Some(cause),
            RecoveryStep::GiveUp => {
                tracing::error!(?cause, rebuilds = self.rebuilds, "gpu lost too often")
            }
        }
        step
    }

    /// The rebuilds so far, for the GPU tests that wait for one.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn rebuilds(&self) -> u64 {
        self.rebuilds
    }

    /// Whether rendering must wait: a rebuild is pending.
    pub(crate) fn blocks_rendering(&self) -> bool {
        self.pending.is_some()
    }

    /// Runs the pending rebuild of `host`'s device with `factory`, at a point of the loop
    /// where no per-output work is in progress, and arms the watchdog from the rebuild's end
    /// (`host`'s time once it is done). `Ok(None)` when no rebuild is pending; an error gives
    /// up (exit code 1).
    pub(crate) fn run_pending<H, F>(
        &mut self,
        host: &mut H,
        factory: &mut F,
    ) -> Result<Option<Rebuilt>, RecoveryError>
    where
        H: RebuildHost,
        F: RenderDeviceFactory<Renderer = H::Renderer> + ?Sized,
    {
        let Some(cause) = self.pending.take() else {
            return Ok(None);
        };
        // Nothing renders while the loss waits for its rebuild: these are the old device's.
        let queued_before = host.queued_frames();
        let generation =
            rebuild::rebuild(host, factory, cause, self.real_loss).inspect_err(|e| {
                tracing::error!(?cause, error = %ErrorChain(e), "gpu recovery failed");
            })?;
        self.rebuilds += 1;
        self.guard.rebuilt(host.now(), queued_before);
        let rebuilt = Rebuilt {
            n: self.rebuilds,
            cause,
            epoch: generation.epoch,
            timeline_from: generation.timeline_from,
            outcome: generation.outcome,
            submit_failed: generation.submit_failed,
            devices: generation.devices,
        };
        tracing::info!(
            n = rebuilt.n,
            epoch = rebuilt.epoch.get(),
            timeline_from = rebuilt.timeline_from.get(),
            outcome = %rebuild::outcome_label(rebuilt.outcome),
            devices = rebuilt.devices,
            cause = ?rebuilt.cause,
            submit_failed = rebuilt.submit_failed,
            "gpu recovered"
        );
        Ok(Some(rebuilt))
    }

    /// Output `output`'s `frame` flipped (nested: the host took it): a frame of the new
    /// device, queued after the rebuild and drawn by the GPU, stops the watchdog.
    pub(crate) fn flipped(&mut self, output: OutputId, frame: PresentedFrame) {
        self.guard.flipped(output, frame);
    }

    /// No flip can come at `now` (the session is paused, or every head is off): the
    /// watchdog's time starts again.
    pub(crate) fn no_flip_expected(&mut self, now: MonoTime) {
        self.guard.no_flip_expected(now);
    }

    /// The watchdog at `now`: `Some(GiveUp)` once a rebuild has gone too long without a flip
    /// of the new device.
    pub(crate) fn tick(&mut self, now: MonoTime) -> Option<RecoveryStep> {
        let step = self.guard.tick(now);
        if step == Some(RecoveryStep::GiveUp) {
            // No frame of the rebuilt device flipped in time.
            tracing::error!(
                n = self.rebuilds,
                first_flip_ms = self.guard.first_flip().as_millis(),
                "gpu recovery gave up"
            );
        }
        step
    }

    /// When the watchdog gives up unless a frame of the new device flips: the time to arm
    /// its timer at.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.guard.deadline()
    }
}

/// An error with its sources, for the log line of a failed rebuild.
struct ErrorChain<'a>(&'a RecoveryError);

impl fmt::Display for ErrorChain<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)?;
        let mut source = self.0.source();
        while let Some(e) = source {
            write!(f, ": {e}")?;
            source = e.source();
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "testkit"))]
mod l2_tests;
#[cfg(test)]
mod tests;
