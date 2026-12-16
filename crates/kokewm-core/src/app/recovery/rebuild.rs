// SPDX-License-Identifier: GPL-3.0-or-later
//! The order of a device rebuild (ADR-021, z2-rebuild plan 3.2), over what a backend does
//! for it ([`RebuildHost`]) and what opens a device generation ([`RenderDeviceFactory`]).
//!
//! The invariant the order keeps: nothing is dropped, created or replaced until the old
//! device's work is proven finished, and a failure before the install leaves every output
//! on the old generation.

use std::error::Error;

pub(crate) use koke_gpu::QuiesceOutcome;
use koke_gpu::{DeviceEpoch, GpuError};
use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;

use super::{LostCause, RealLoss};
use crate::input::OutputId;
use crate::output::FrameId;
use crate::vk_smithay::VkSmithayError;

/// The lost generation, from its quiesce until the install.
#[derive(Debug)]
pub(crate) struct LostGpu<R> {
    /// The lost device's generation.
    pub(crate) epoch: DeviceEpoch,
    /// The lost device's last point: the next generation's timeline starts there.
    pub(crate) timeline_from: GpuPoint,
    /// What the quiesce proved.
    pub(crate) outcome: QuiesceOutcome,
    /// A `vkQueueSubmit2` of the lost device returned `VK_ERROR_DEVICE_LOST`
    /// (`GpuDevice::submit_failed`). Logged only: the quiesce assumes that it queued nothing
    /// (ADR-021 decision 11).
    pub(crate) submit_failed: bool,
    /// What the backend's install needs of the lost generation (its device, to check that
    /// it is gone).
    pub(crate) remains: R,
}

/// The install's result: the old device is gone.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Installed {
    /// The devices alive after the install (`gpu.devices`): the new one.
    pub(crate) devices: u64,
}

/// Why a rebuild gives up. Every one ends the session with exit code 1.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RecoveryError {
    #[error("the lost GPU did not go idle")]
    Quiesce(#[source] GpuError),
    #[error("the driver reported the loss, and the kernel did not confirm the end of its work")]
    LostWorkUnproven,
    #[error("the driver reported the loss, and in-process rebuilds of real losses are off")]
    RealLossNotRebuilt,
    #[error("cannot open the next GPU device")]
    Create(#[source] Box<dyn Error + Send + Sync>),
    #[error("the new device's formats differ from the lost one's")]
    FormatsChanged,
    #[error("cannot create the scene of output {output}")]
    Scene {
        output: String,
        #[source]
        source: VkSmithayError,
    },
    #[error("the old GPU device is still retained ({devices} devices)")]
    OldDeviceRetained { devices: u64 },
}

/// Opens the render device of a generation (m3-plan 4.2).
pub(crate) trait RenderDeviceFactory {
    /// The renderer of a generation, with its device.
    type Renderer;

    /// Opens generation `epoch`, whose timeline starts at `timeline_from` (so that every
    /// point of the earlier generations counts as complete).
    fn create(
        &mut self,
        epoch: DeviceEpoch,
        timeline_from: GpuPoint,
    ) -> Result<Self::Renderer, RecoveryError>;
}

/// What a backend does for a rebuild; [`Recovery`](super::Recovery) owns the order.
pub(crate) trait RebuildHost {
    /// The renderer of a generation.
    type Renderer;
    /// What the install needs of the lost generation.
    type Remains;

    /// Marks the device lost and waits until its work is finished, or proves that it is.
    /// On an error nothing was dropped.
    fn quiesce(&mut self) -> Result<LostGpu<Self::Remains>, RecoveryError>;
    /// Removes the old generation's completion sources from the loop, and drops the old
    /// frames' holds of client buffers (kokeWM's copies only).
    fn detach_old_timeline(&mut self);
    /// Whether `new` renders and samples the formats the lost generation did: the dmabuf
    /// global, the scanout chains and the host buffers were chosen from them.
    fn keeps_formats(&self, new: &Self::Renderer) -> bool;
    /// Gives every output a scene of `new`: creates them all, then swaps them in
    /// ([`replace_scenes`]). On an error no output was changed.
    fn rebuild_outputs(&mut self, new: &mut Self::Renderer) -> Result<(), RecoveryError>;
    /// Installs `new` in place of the lost generation, retires the lost renderer's context
    /// (each surface prunes its entries at its next import), and checks that the old device
    /// is gone.
    fn install(
        &mut self,
        new: Self::Renderer,
        lost: LostGpu<Self::Remains>,
    ) -> Result<Installed, RecoveryError>;
    /// Each output's frame queued last (an output that queued none is left out), asked
    /// before the rebuild: these and the outputs' earlier frames are the old device's, so
    /// their flips do not stop the watchdog. A backend whose frames before the rebuild can
    /// no longer flip after it may leave them all out.
    fn queued_frames(&self) -> Vec<(OutputId, FrameId)>;
    /// Asks every output for a frame.
    fn redraw_all(&mut self);
    /// The current time of the session's clock: the rebuild's end, which the watchdog counts
    /// from.
    fn now(&self) -> MonoTime;
}

/// A finished rebuild.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Generation {
    pub(crate) epoch: DeviceEpoch,
    pub(crate) timeline_from: GpuPoint,
    pub(crate) outcome: QuiesceOutcome,
    pub(crate) submit_failed: bool,
    pub(crate) devices: u64,
}

/// Rebuilds the device of `host` with `factory` after a loss first seen as `cause`
/// (z2-rebuild plan 3.2, steps 1–7).
pub(super) fn rebuild<H, F>(
    host: &mut H,
    factory: &mut F,
    cause: LostCause,
    real_loss: RealLoss,
) -> Result<Generation, RecoveryError>
where
    H: RebuildHost,
    F: RenderDeviceFactory<Renderer = H::Renderer> + ?Sized,
{
    let lost = host.quiesce()?;
    decide(lost.outcome, cause, real_loss)?;
    host.detach_old_timeline();
    let epoch = lost.epoch.next();
    let (timeline_from, outcome, submit_failed) =
        (lost.timeline_from, lost.outcome, lost.submit_failed);
    let mut new = factory.create(epoch, timeline_from)?;
    if !host.keeps_formats(&new) {
        return Err(RecoveryError::FormatsChanged);
    }
    host.rebuild_outputs(&mut new)?;
    let Installed { devices } = host.install(new, lost)?;
    host.redraw_all();
    Ok(Generation {
        epoch,
        timeline_from,
        outcome,
        submit_failed,
        devices,
    })
}

/// How a quiesce outcome is logged (`outcome=` of the `gpu recovered` line, unquoted).
pub(super) fn outcome_label(outcome: QuiesceOutcome) -> &'static str {
    match outcome {
        QuiesceOutcome::Idle => "idle",
        QuiesceOutcome::LostRetired => "lost-retired",
        QuiesceOutcome::LostUnproven => "lost-unproven",
    }
}

/// Whether a quiesced device may be rebuilt after a loss first seen as `cause`: an idle
/// device unless `real_loss` ends the session on a detected loss; a loss the driver
/// reported only with the kernel's proof and when `real_loss` allows it.
fn decide(
    outcome: QuiesceOutcome,
    cause: LostCause,
    real_loss: RealLoss,
) -> Result<(), RecoveryError> {
    match (outcome, cause, real_loss) {
        (QuiesceOutcome::Idle, LostCause::Detected, RealLoss::Exit)
        | (QuiesceOutcome::LostRetired, _, RealLoss::Exit) => {
            Err(RecoveryError::RealLossNotRebuilt)
        }
        (QuiesceOutcome::Idle, _, _) | (QuiesceOutcome::LostRetired, _, RealLoss::Rebuild) => {
            Ok(())
        }
        (QuiesceOutcome::LostUnproven, _, _) => Err(RecoveryError::LostWorkUnproven),
    }
}

/// Step 4 for a backend's outputs: creates a scene for each output with `create`, and only
/// once all exist swaps them in with `swap`. On the first failure nothing is swapped, and
/// the scenes created so far are dropped.
pub(crate) fn replace_scenes<'a, O: 'a, S>(
    outputs: impl IntoIterator<Item = &'a mut O>,
    mut create: impl FnMut(&O) -> Result<S, RecoveryError>,
    mut swap: impl FnMut(&mut O, S),
) -> Result<(), RecoveryError> {
    let outputs: Vec<&mut O> = outputs.into_iter().collect();
    let scenes = outputs
        .iter()
        .map(|output| create(output))
        .collect::<Result<Vec<S>, _>>()?;
    for (output, scene) in outputs.into_iter().zip(scenes) {
        swap(output, scene);
    }
    Ok(())
}
