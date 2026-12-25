// SPDX-License-Identifier: GPL-3.0-or-later
//! Pipelines built off the device's thread (m7-plan 4.7, G4; ADR-014's M7 G4 addendum).
//!
//! A [`Pipeline`](crate::Pipeline) holds the device's `Rc` state and must be dropped on the
//! device's thread, so a worker thread holds only the [`PipelineBuilder`]: the device's
//! dispatch table, the shared layout and a gate, all `Send`. What it builds comes back as a
//! [`BuiltPipeline`] (the raw handle and the device's identity and epoch, no `Rc`), which the
//! device's thread adopts ([`GpuDevice::adopt`](crate::GpuDevice::adopt)) into a `Pipeline`.
//!
//! Device loss (ADR-014 decision 6, ADR-021 decision 3, CX2-5): marking the device lost
//! closes the gate, so no build starts any more; a build that runs ends, and its result is
//! refused at adoption. Every pipeline that is never adopted, whatever thread drops it, goes
//! back to the device as an orphan, which the device's thread destroys with
//! `vkDestroyPipeline` (at its maintenance, at the latest before the device is destroyed).
//! The device's destruction first waits, up to a deadline, for the builds that run and the
//! results that live; past it the device is left undestroyed and counted, which the
//! recovery reads as a retained old device (`RecoveryError::OldDeviceRetained`).

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ash::vk;
use thiserror::Error;

use super::{ImageRobustness, PipelineDesc, RawError, RawPipeline, create_raw};
use crate::device::{DeviceEpoch, DeviceId};
use crate::error::ContractError;
use crate::spirv_bounds::Capability;

/// How long the device's destruction waits for the builds that run and the results that
/// live: builds in kokeWM's process start from a pipeline-cache blob and fail rather than
/// compile ([`PipelineBuilder::build`]), so they take milliseconds.
pub(crate) const DRAIN_DEADLINE: Duration = Duration::from_secs(2);

/// What identifies the driver a pipeline-cache blob is for (the device's properties).
/// A blob of another identity is no use to the device and may be read wrongly.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct CacheIdentity {
    /// `vendorID`.
    pub vendor_id: u32,
    /// `deviceID`.
    pub device_id: u32,
    /// `driverVersion`.
    pub driver_version: u32,
    /// `pipelineCacheUUID`.
    pub uuid: [u8; 16],
}

impl CacheIdentity {
    /// The identity's bytes, in a fixed order (vendor, device, driver version as
    /// little-endian words, then the UUID).
    pub fn to_bytes(self) -> [u8; 28] {
        let mut bytes = [0; 28];
        bytes[0..4].copy_from_slice(&self.vendor_id.to_le_bytes());
        bytes[4..8].copy_from_slice(&self.device_id.to_le_bytes());
        bytes[8..12].copy_from_slice(&self.driver_version.to_le_bytes());
        bytes[12..28].copy_from_slice(&self.uuid);
        bytes
    }
}

/// Why a build made no pipeline.
#[derive(Debug, Error)]
pub enum BuildError {
    /// The device was lost (or is being destroyed): no build starts.
    #[error("the device no longer builds pipelines")]
    Closed,
    /// The blob did not hold the pipeline, and a build from a blob does not compile.
    #[error("the pipeline cache blob does not hold the pipeline")]
    CompileRequired,
    /// The device cannot bound a user's image accesses (no `VK_EXT_pipeline_robustness` with
    /// image robustness; CX15-1), so it builds no user's pipeline.
    #[error("the device cannot bound a user shader's image accesses (no pipeline robustness)")]
    NoImageRobustness,
    /// The description breaks the shared layout's contract.
    #[error(transparent)]
    Contract(#[from] ContractError),
    /// A Vulkan call failed.
    #[error("{op} failed: {code}")]
    Vulkan {
        /// The call.
        op: &'static str,
        /// Its `VkResult`.
        code: i32,
    },
}

impl From<RawError> for BuildError {
    fn from(e: RawError) -> Self {
        match e {
            RawError::Contract(e) => Self::Contract(e),
            RawError::Vulkan {
                code: vk::Result::PIPELINE_COMPILE_REQUIRED,
                ..
            } => Self::CompileRequired,
            RawError::Vulkan { op, code } => Self::vulkan(op, code),
        }
    }
}

impl BuildError {
    fn vulkan(op: &'static str, code: vk::Result) -> Self {
        Self::Vulkan {
            op,
            code: code.as_raw(),
        }
    }
}

/// The capabilities a user's fragment stage may use besides the shared layout's: the table
/// `spirv_bounds` checks against, whose device features every device enables
/// (`shaderDemoteToHelperInvocation`, CX2-3).
const USER_CAPABILITIES: [u32; Capability::ALL.len()] = {
    let mut words = [0; Capability::ALL.len()];
    let mut i = 0;
    while i < words.len() {
        words[i] = Capability::ALL[i].word();
        i += 1;
    }
    words
};

/// Builds pipelines of one device from any thread. Cheap to clone; `Send` and `Sync`.
#[derive(Clone, Debug)]
pub struct PipelineBuilder(pub(crate) Arc<BuildShared>);

/// The state a device shares with its builders and built pipelines.
pub(crate) struct BuildShared {
    device: ash::Device,
    layout: vk::PipelineLayout,
    pub(crate) device_id: DeviceId,
    pub(crate) epoch: DeviceEpoch,
    identity: CacheIdentity,
    images: Option<ImageRobustness>,
    gate: Mutex<Gate>,
    changed: Condvar,
    #[cfg(feature = "testing")]
    pub(crate) hooks: Mutex<TestHooks>,
}

/// What the device's destruction waits for, and the pipelines it must destroy.
#[derive(Debug, Default)]
struct Gate {
    closed: bool,
    /// Builds that hold the device's dispatch now.
    running: usize,
    /// Built pipelines neither adopted nor given back.
    outstanding: usize,
    /// Pipelines given back without being adopted, for the device's thread to destroy.
    orphans: Vec<vk::Pipeline>,
    /// A drain ran out of its deadline: a later one (the drop of the device that
    /// `GpuDevice::destroy` returned) does not wait again.
    timed_out: bool,
}

/// The tests' hooks into a build.
#[cfg(feature = "testing")]
#[derive(Default)]
pub(crate) struct TestHooks {
    /// Runs inside every build, after it counts as running and before it calls Vulkan.
    pub(crate) in_build: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Replaces [`DRAIN_DEADLINE`].
    pub(crate) drain_deadline: Option<Duration>,
}

/// Turns the driver's shader disk cache off for this test process (Mesa's
/// `MESA_SHADER_CACHE_DISABLE`), so that a build finds only what its pipeline cache holds.
/// Call it before the process opens a device.
///
/// # Panics
/// Unless the test runs alone in its process (nextest's process-per-test mode).
#[cfg(feature = "testing")]
pub(crate) fn turn_off_driver_disk_cache(test: &str) {
    assert_eq!(
        std::env::var("NEXTEST_EXECUTION_MODE").as_deref(),
        Ok("process-per-test"),
        "{test} sets the environment: run it alone in its process (cargo nextest)"
    );
    // SAFETY: the test runs alone in its process and opens no device before this, so no
    // other thread reads the environment meanwhile.
    unsafe { std::env::set_var("MESA_SHADER_CACHE_DISABLE", "true") };
    // SAFETY: same as above (NVIDIA's Vulkan driver disk cache toggle).
    unsafe { std::env::set_var("__GL_SHADER_DISK_CACHE", "0") };
}

impl std::fmt::Debug for BuildShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BuildShared")
            .field("device_id", &self.device_id)
            .field("epoch", &self.epoch)
            .field("gate", &self.gate)
            .finish_non_exhaustive()
    }
}

/// How the device's destruction found its builds.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Drained {
    /// None runs or lives; these orphans are to be destroyed.
    Done(Vec<vk::Pipeline>),
    /// Some still ran or lived at the deadline.
    TimedOut,
}

impl BuildShared {
    pub(crate) fn new(
        device: ash::Device,
        layout: vk::PipelineLayout,
        device_id: DeviceId,
        epoch: DeviceEpoch,
        identity: CacheIdentity,
        images: Option<ImageRobustness>,
        closed: bool,
    ) -> Self {
        Self {
            device,
            layout,
            device_id,
            epoch,
            identity,
            images,
            gate: Mutex::new(Gate {
                closed,
                ..Gate::default()
            }),
            changed: Condvar::new(),
            #[cfg(feature = "testing")]
            hooks: Mutex::default(),
        }
    }

    fn gate(&self) -> MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts no build from now on.
    pub(crate) fn close(&self) {
        self.gate().closed = true;
        self.changed.notify_all();
    }

    /// The pipelines given back so far, for the device's thread to destroy.
    pub(crate) fn take_orphans(&self) -> Vec<vk::Pipeline> {
        std::mem::take(&mut self.gate().orphans)
    }

    /// Takes a built pipeline out of the count for adoption.
    fn adopted(&self) {
        let mut gate = self.gate();
        gate.outstanding -= 1;
        drop(gate);
        self.changed.notify_all();
    }

    fn give_back(&self, pipeline: vk::Pipeline) {
        let mut gate = self.gate();
        gate.orphans.push(pipeline);
        gate.outstanding -= 1;
        drop(gate);
        self.changed.notify_all();
    }

    /// Closes the gate and waits until no build runs and no built pipeline lives, at most
    /// until the deadline (not at all once a drain ran out of it).
    pub(crate) fn drain(&self) -> Drained {
        let deadline = self.drain_deadline();
        let mut gate = self.gate();
        gate.closed = true;
        let deadline = if gate.timed_out {
            Duration::ZERO
        } else {
            deadline
        };
        let (mut gate, _) = self
            .changed
            .wait_timeout_while(gate, deadline, |g| g.running > 0 || g.outstanding > 0)
            .unwrap_or_else(PoisonError::into_inner);
        if gate.running > 0 || gate.outstanding > 0 {
            gate.timed_out = true;
            return Drained::TimedOut;
        }
        Drained::Done(std::mem::take(&mut gate.orphans))
    }

    fn drain_deadline(&self) -> Duration {
        #[cfg(feature = "testing")]
        if let Some(d) = self
            .hooks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain_deadline
        {
            return d;
        }
        DRAIN_DEADLINE
    }

    /// Counts one build as running, unless the gate is closed.
    fn enter(self: &Arc<Self>) -> Result<Running, BuildError> {
        let mut gate = self.gate();
        if gate.closed {
            return Err(BuildError::Closed);
        }
        gate.running += 1;
        drop(gate);
        #[cfg(feature = "testing")]
        {
            let hook = self
                .hooks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .in_build
                .clone();
            if let Some(hook) = hook {
                hook();
            }
        }
        Ok(Running(Arc::clone(self)))
    }
}

/// One build counted as running until dropped.
struct Running(Arc<BuildShared>);

impl Running {
    /// Ends the build with `raw` counted as a living result.
    fn finish(self, raw: RawPipeline) -> BuiltPipeline {
        let mut gate = self.0.gate();
        gate.outstanding += 1;
        drop(gate);
        BuiltPipeline {
            shared: Arc::clone(&self.0),
            raw: Some(raw),
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut gate = self.0.gate();
        gate.running -= 1;
        drop(gate);
        self.0.changed.notify_all();
    }
}

/// A pipeline cache, destroyed when dropped.
struct Cache<'d> {
    device: &'d ash::Device,
    cache: vk::PipelineCache,
}

impl<'d> Cache<'d> {
    /// A cache with `initial` (a blob of `vkGetPipelineCacheData`; the driver ignores one of
    /// another device or version).
    fn new(device: &'d ash::Device, initial: &[u8]) -> Result<Self, BuildError> {
        // SAFETY: plain creation on a live device; the create info and the data live on
        // this frame, and the driver checks the data's header itself.
        let cache = unsafe {
            device.create_pipeline_cache(
                &vk::PipelineCacheCreateInfo::default().initial_data(initial),
                None,
            )
        }
        .map_err(|e| BuildError::vulkan("vkCreatePipelineCache", e))?;
        Ok(Self { device, cache })
    }

    fn data(&self) -> Result<Vec<u8>, BuildError> {
        // SAFETY: the cache is this device's, and no other thread uses it.
        unsafe { self.device.get_pipeline_cache_data(self.cache) }
            .map_err(|e| BuildError::vulkan("vkGetPipelineCacheData", e))
    }
}

impl Drop for Cache<'_> {
    fn drop(&mut self) {
        // SAFETY: the cache is this device's; the pipelines created with it may outlive it.
        unsafe { self.device.destroy_pipeline_cache(self.cache, None) };
    }
}

impl PipelineBuilder {
    /// The device's generation: what it builds belongs to it.
    pub fn epoch(&self) -> DeviceEpoch {
        self.0.epoch
    }

    /// What identifies the driver of the device's pipeline-cache blobs.
    pub fn cache_identity(&self) -> CacheIdentity {
        self.0.identity
    }

    /// Builds the pipeline of `d` from `blob` (a pipeline cache's data, which
    /// [`PipelineBuilder::compile`] made) with `FAIL_ON_PIPELINE_COMPILE_REQUIRED`: if the blob
    /// does not hold it, [`BuildError::CompileRequired`] instead of compiling. The fragment
    /// stage may use the capabilities of a user's shader (`spirv_bounds`'s table), and its
    /// image accesses are bounded ([`BuildError::NoImageRobustness`] on a device that cannot;
    /// CX15-1). Blocks for the import and the build: call it from a worker thread.
    pub fn build(&self, d: &PipelineDesc<'_>, blob: &[u8]) -> Result<BuiltPipeline, BuildError> {
        let images = self.0.images.ok_or(BuildError::NoImageRobustness)?;
        let running = self.0.enter()?;
        let cache = Cache::new(&self.0.device, blob)?;
        let raw = create_raw(
            &self.0.device,
            self.0.layout,
            d,
            &USER_CAPABILITIES,
            Some(images),
            cache.cache,
            vk::PipelineCreateFlags::FAIL_ON_PIPELINE_COMPILE_REQUIRED,
        )?;
        Ok(running.finish(raw))
    }

    /// Compiles the pipeline of `d` into a new, empty pipeline cache, destroys the pipeline
    /// and returns the cache's data: a blob for [`PipelineBuilder::build`] on a device of the
    /// same [`CacheIdentity`] (the same image robustness as there). Cold and unbounded in time
    /// and memory: kokeWM calls it only in its pipeline helper's process, under the helper's
    /// limits.
    pub fn compile(&self, d: &PipelineDesc<'_>) -> Result<Vec<u8>, BuildError> {
        let images = self.0.images.ok_or(BuildError::NoImageRobustness)?;
        let running = self.0.enter()?;
        let cache = Cache::new(&self.0.device, &[])?;
        let raw = create_raw(
            &self.0.device,
            self.0.layout,
            d,
            &USER_CAPABILITIES,
            Some(images),
            cache.cache,
            vk::PipelineCreateFlags::empty(),
        )?;
        // SAFETY: the pipeline was never used.
        unsafe { self.0.device.destroy_pipeline(raw.pipeline, None) };
        let data = cache.data();
        drop(running);
        data
    }
}

/// A pipeline a [`PipelineBuilder`] built, not yet adopted by its device's thread. `Send`.
/// Dropped without adoption, it goes back to its device, whose thread destroys it.
#[derive(Debug)]
pub struct BuiltPipeline {
    pub(crate) shared: Arc<BuildShared>,
    raw: Option<RawPipeline>,
}

impl BuiltPipeline {
    /// The generation of the device that built it.
    pub fn epoch(&self) -> DeviceEpoch {
        self.shared.epoch
    }

    /// Hands the pipeline over for adoption (no longer counted as living).
    pub(crate) fn into_raw(mut self) -> RawPipeline {
        let raw = self
            .raw
            .take()
            .expect("a built pipeline holds its handle until taken");
        self.shared.adopted();
        raw
    }
}

impl Drop for BuiltPipeline {
    fn drop(&mut self) {
        if let Some(raw) = self.raw.take() {
            self.shared.give_back(raw.pipeline);
        }
    }
}

// Asserted here so that a change that loses it fails to build rather than at a worker.
const _: () = {
    const fn send_sync<T: Send + Sync>() {}
    send_sync::<PipelineBuilder>();
    send_sync::<BuiltPipeline>();
};

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;

#[cfg(test)]
mod tests {
    use super::{CacheIdentity, USER_CAPABILITIES};
    use crate::spirv_bounds::Capability;

    #[test]
    fn identity_bytes_are_fixed_and_distinct() {
        let id = CacheIdentity {
            vendor_id: 0x8086,
            device_id: 0x56a0,
            driver_version: 109_060_101,
            uuid: [7; 16],
        };
        let bytes = id.to_bytes();
        assert_eq!(&bytes[0..4], &0x8086_u32.to_le_bytes());
        assert_eq!(&bytes[12..28], &[7; 16]);
        let other = CacheIdentity {
            driver_version: 109_060_102,
            ..id
        };
        assert_ne!(other.to_bytes(), bytes);
    }

    #[test]
    fn user_builds_allow_the_bounds_table_and_demote() {
        assert!(USER_CAPABILITIES.contains(&Capability::DemoteToHelperInvocation.word()));
        assert_eq!(USER_CAPABILITIES.len(), Capability::ALL.len());
    }
}
