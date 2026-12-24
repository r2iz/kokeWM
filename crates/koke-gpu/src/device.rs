// SPDX-License-Identifier: GPL-3.0-or-later
//! The Vulkan device: opening it on a DRM node, completion tracking and deferred destruction.
//!
//! Every GPU object holds the shared device state. Dropping an object's last handle only
//! moves its Vulkan handles into [`Garbage`], deferred until the last submission that used
//! the object has completed; [`GpuDevice::maintain`] destroys what is due. Only the drop of
//! the device state itself waits for the device to be idle.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::io;
use std::mem::ManuallyDrop;
use std::num::NonZeroU32;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::ThreadId;
use std::time::Duration;

use ash::{khr, vk};
use gpu_allocator::vulkan::{Allocator, AllocatorCreateDesc};
use koke_resource::census::{Census, Tracked};
use koke_resource::retire::{CompletionSource, GpuPoint, Retirement};

use crate::diagnostics::Diagnostics;
use crate::dmabuf::{self, BoId, DmabufDesc, ForeignImage, ForeignUsage};
use crate::error::{GpuError, ImportError, OpenError};
use crate::format::{FormatTable, Fourcc, Modifier};
use crate::image::host_copy::{self, HostCopies};
use crate::image::{self, Image, ImageDesc};
use crate::memory::{
    self, Block, HostAccess, HostMemory, HostSlabs, MemoryCategory, MemoryReport, census_keys,
};
use crate::pipeline::build::{BuildShared, BuiltPipeline, CacheIdentity, Drained, PipelineBuilder};
use crate::pipeline::{self, Pipeline, PipelineDesc, SharedLayout};
use crate::staging_pool::{Idle, StagingPool};
use crate::submit::{self, PxRect, StagedUpload, Submission, UploadStaging};
use crate::submit_plan::ResourceState;
use crate::sync::{RenderFence, SyncFile};
use crate::timing::SubmissionTimes;

mod capabilities;
mod descriptors;
pub(crate) mod export;
#[cfg(feature = "testing")]
mod injection;
mod limits;
mod open;
mod quiesce;
mod requirements;
mod slots;
mod timestamps;

pub use capabilities::{CapabilityTable, CheckOutcome, ClientFormat};
pub(crate) use descriptors::DescriptorArena;
pub use export::{ExportError, ExportedDmabuf};
#[cfg(feature = "testing")]
pub use injection::{LossStage, SimulatedIdleWait};
use limits::{RenderLimits, TextureLimits};
pub use quiesce::QuiesceOutcome;
use slots::{SlotPool, Take};
pub(crate) use timestamps::{Mark, Marks, Timestamps};

/// The id name of the error the device reports when gpu-allocator still holds allocations
/// as the device is destroyed.
pub(crate) const ALLOCATOR_LEAK: &str = "koke-gpu-allocator-leak";

/// A DRM device node, identified by its device number.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DrmNodeId {
    /// The major device number.
    pub major: u32,
    /// The minor device number.
    pub minor: u32,
}

impl DrmNodeId {
    /// The node of the device file at `path` (its `st_rdev`).
    pub fn from_path(path: &Path) -> io::Result<Self> {
        let stat = rustix::fs::stat(path)?;
        Ok(Self::from_dev(stat.st_rdev))
    }

    /// The node of device number `dev` (a `dev_t`).
    pub fn from_dev(dev: u64) -> Self {
        Self {
            major: rustix::fs::major(dev),
            minor: rustix::fs::minor(dev),
        }
    }

    /// The device number (a `dev_t`).
    pub fn as_dev(&self) -> u64 {
        rustix::fs::makedev(self.major, self.minor)
    }
}

/// The identity of an opened [`GpuDevice`], unique in the process: two devices opened on
/// one node are two devices, with their own queues and timelines. The fence of a
/// submission names its device ([`RenderFence::device`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DeviceId(u64);

impl DeviceId {
    /// An id that no other device or test fence of the process has.
    pub(crate) fn unique() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    /// An id of no device, for the fences tests make without a GPU
    /// (`RenderFence::from_sync_file`).
    #[cfg(feature = "testing")]
    pub fn for_testing() -> Self {
        Self::unique()
    }
}

/// The generation of a [`GpuDevice`]: it is bumped each time the device-loss recovery
/// rebuilds the Vulkan device (ADR-021). Every device opened for one generation carries its
/// epoch, and a submission refuses a resource of an earlier epoch with
/// [`GpuError::StaleDevice`](crate::GpuError::StaleDevice) instead of reaching
/// undefined behavior. The app supplies the epoch at [`GpuDevice::open`]; it may equal the
/// value of Smithay's `ContextId` for the same generation.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceEpoch(u64);

impl DeviceEpoch {
    /// The first generation (before any rebuild).
    pub const FIRST: Self = Self(0);

    /// The epoch with value `v`.
    pub const fn new(v: u64) -> Self {
        Self(v)
    }

    /// The generation number.
    pub const fn get(self) -> u64 {
        self.0
    }

    /// The following generation.
    ///
    /// # Panics
    /// If the value overflows.
    pub fn next(self) -> Self {
        Self(self.0.checked_add(1).expect("DeviceEpoch overflow"))
    }
}

/// Which Vulkan validation runs on the device.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Validation {
    /// No validation layer.
    Off,
    /// Core validation.
    Core,
    /// Core and synchronization validation (enabled with `VK_EXT_layer_settings`).
    CoreAndSync,
}

/// How to open a [`GpuDevice`].
#[derive(Clone, Debug)]
pub struct DeviceOptions {
    /// The DRM node (primary or render) of the device to open.
    pub node: DrmNodeId,
    /// The census that GPU resources are counted in.
    pub census: Census,
    /// The validation to enable.
    pub validation: Validation,
    /// The number of submit slots, the maximum of submissions in flight (usually 4).
    pub max_in_flight: NonZeroU32,
    /// The device's generation ([`DeviceEpoch::FIRST`] on the first open; bumped by the
    /// device-loss recovery when it rebuilds the device, ADR-021).
    pub epoch: DeviceEpoch,
    /// The value the timeline semaphore starts at. [`GpuPoint::ZERO`] on the first open; on
    /// a rebuild, the old device's [`GpuDevice::last_submitted`], so that every point of the
    /// old timeline counts as complete on the new one and the buffers and presentation
    /// replies of the old generation retire (ADR-021).
    pub timeline_from: GpuPoint,
}

/// Facts about an opened device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    /// The device name.
    pub name: String,
    /// The driver name.
    pub driver: String,
    /// The Vulkan API version (major, minor, patch).
    pub api_version: (u32, u32, u32),
    /// The render node of the device.
    pub render_node: DrmNodeId,
    /// The primary node of the device, if it has one.
    pub primary_node: Option<DrmNodeId>,
}

/// The Vulkan device. Cheap to clone; not `Send`.
///
/// Every GPU object keeps the device alive, and its destruction is deferred until the
/// last submission that used it has completed.
#[derive(Clone, Debug)]
pub struct GpuDevice(pub(crate) Rc<DeviceShared>);

/// The state shared by a device and every object created from it.
pub(crate) struct DeviceShared {
    pub(crate) id: DeviceId,
    pub(crate) epoch: DeviceEpoch,
    pub(crate) device: ash::Device,
    pub(crate) queue: vk::Queue,
    pub(crate) queue_family: u32,
    pub(crate) physical: vk::PhysicalDevice,
    pub(crate) instance: ash::Instance,
    pub(crate) memory_fd: khr::external_memory_fd::Device,
    pub(crate) semaphore_fd: khr::external_semaphore_fd::Device,
    pub(crate) memory_budget: bool,
    pub(crate) timeline: vk::Semaphore,
    /// The value the timeline semaphore was created at (the old device's last point on a
    /// rebuild, [`GpuPoint::ZERO`] otherwise).
    timeline_from: GpuPoint,
    last_submitted: Cell<GpuPoint>,
    /// The latest point a read of the timeline returned.
    last_read: Cell<GpuPoint>,
    lost: Cell<bool>,
    /// A `vkQueueSubmit2` returned `VK_ERROR_DEVICE_LOST` ([`GpuDevice::submit_failed`]).
    failed_submit: quiesce::FailedSubmit,
    /// A submission is being recorded.
    recording: Cell<bool>,
    command_pool: vk::CommandPool,
    slots: RefCell<SlotPool<Slot>>,
    pub(crate) allocator: ManuallyDrop<RefCell<Allocator>>,
    retire: RefCell<Retirement<Deferred>>,
    pub(crate) layout: SharedLayout,
    /// The timestamps of the submissions; `None` if the queue writes none (Z3).
    timestamps: Option<Timestamps>,
    pub(crate) census: Census,
    /// Counts this live device in the census (`gpu.devices`): the count is the baseline
    /// before a loss and 1 after a successful rebuild (ADR-021, ADR-005). A device left
    /// undestroyed (a build past the drain deadline) stays counted.
    device_counted: ManuallyDrop<Tracked>,
    /// The state its pipeline builders share (`pipeline::build`), made at the first
    /// [`GpuDevice::pipeline_builder`].
    builds: OnceCell<Arc<BuildShared>>,
    /// What identifies its driver's pipeline-cache blobs.
    cache_identity: CacheIdentity,
    /// How users' pipelines bound their image accesses (CX15-1).
    pub(crate) user_images: Option<crate::pipeline::ImageRobustness>,
    /// The images that the host can fill; `None` without `VK_EXT_host_image_copy`.
    pub(crate) host_copies: Option<HostCopies>,
    pub(crate) diagnostics: Arc<Diagnostics>,
    info: DeviceInfo,
    pub(crate) formats: FormatTable,
    pub(crate) split_nv12: Option<[(u32, u32); 2]>,
    /// Read at open; a `Cell` only so that GPU tests can lower it.
    render_limits: Cell<RenderLimits>,
    /// Read at open.
    texture_limits: TextureLimits,
    /// The state of each imported dma-buf BO (its last use), shared by its imports. Kept
    /// while an import holds it or its last use is pending, so a new import of the BO still
    /// waits for it.
    foreign_bos: RefCell<HashMap<BoId, Rc<ResourceState>>>,
    /// The memory that small host buffers share.
    pub(crate) host_slabs: HostSlabs,
    /// Host buffers whose uploads or readbacks are done, for later ones to reuse (m3-plan
    /// Z4).
    idle_host: RefCell<StagingPool<HostAccess, HostMemory>>,
    latest: RefCell<Option<RenderFence>>,
    owner: ThreadId,
    /// The losses that tests inject (`crate::testing`).
    #[cfg(feature = "testing")]
    pub(crate) injection: injection::LossInjection,
    // Dropped after the body of `Drop`: the device first, then the instance.
    logical: ManuallyDrop<open::LogicalDevice>,
    /// Dropped after the logical device (the body of `Drop`).
    pub(crate) vk_instance: ManuallyDrop<open::Instance>,
}

/// The Vulkan handles of a destroyed object, waiting for their point. Dropping it touches
/// no Vulkan object; [`DeviceShared::destroy`] destroys the handles.
#[derive(Debug)]
pub(crate) enum Garbage {
    /// A device-owned image, its views and memory.
    Image {
        image: vk::Image,
        views: Vec<vk::ImageView>,
        block: Block,
    },
    /// An imported dmabuf: the image, its views (one, or one per color plane), the imported
    /// memory and the fd kept for the sync ioctls. `counted` are its census entries.
    Foreign {
        image: vk::Image,
        views: Vec<vk::ImageView>,
        memory: vk::DeviceMemory,
        dmabuf: OwnedFd,
        counted: Vec<Tracked>,
    },
    /// The memory of a host buffer.
    Host(HostMemory),
    /// A pipeline and its census entry.
    Pipeline {
        pipeline: vk::Pipeline,
        counted: Tracked,
    },
    /// A semaphore (a temporary wait semaphore, or a replaced export semaphore).
    Semaphore(vk::Semaphore),
    /// The command buffer of a submit slot that could not be reused.
    CommandBuffer(vk::CommandBuffer),
    /// The timestamp queries of a submit slot that could not be reused (the first query of
    /// its range).
    QueryRange(u32),
    /// The descriptor pools of a submit slot that could not be reused.
    DescriptorPools(Vec<vk::DescriptorPool>),
}

/// Garbage in the retire queue, counted as pending retirement.
#[derive(Debug)]
struct Deferred {
    garbage: Garbage,
    _pending: Tracked,
}

/// A submit slot: a command buffer, its resettable descriptor pools and the binary semaphore
/// its submission signals for the sync_file export.
#[derive(Debug)]
pub(crate) struct Slot {
    pub(crate) command_buffer: vk::CommandBuffer,
    pub(crate) export: vk::Semaphore,
    /// The first of the slot's timestamp queries, if it has a range.
    pub(crate) queries: Option<u32>,
    /// The slot's descriptor pools and per-submission descriptor cache.
    pub(crate) descriptors: DescriptorArena,
    /// The lists of the slot's recordings, reused by each.
    pub(crate) scratch: submit::Scratch,
}

impl GpuDevice {
    /// Opens the device whose primary or render node is `o.node` (`VK_EXT_physical_device_drm`).
    ///
    /// Requires Vulkan 1.3 (timelineSemaphore, synchronization2, dynamicRendering), the
    /// extensions external_memory_fd, external_memory_dma_buf, image_drm_format_modifier,
    /// queue_family_foreign, external_semaphore_fd, push_descriptor and physical_device_drm,
    /// SYNC_FD semaphores that are exportable and importable, a push constant range of 256
    /// bytes, the samplerAnisotropy feature, and the kernel's dma-buf sync_file ioctls.
    /// memory_budget and host_image_copy are optional.
    pub fn open(o: DeviceOptions) -> Result<Self, OpenError> {
        Self::open_with_diagnostics(o, Arc::new(Diagnostics::default()))
    }

    /// Opens like [`GpuDevice::open`], with the validation messages and koke-gpu's own
    /// errors going to `diagnostics`, so that the generations of a device-loss recovery
    /// share one sink and the gates that watch it see every generation (ADR-021).
    pub fn open_with_diagnostics(
        o: DeviceOptions,
        diagnostics: Arc<Diagnostics>,
    ) -> Result<Self, OpenError> {
        let vk_instance = open::Instance::new(o.validation, &diagnostics)?;
        let candidate = open::select(&vk_instance, o.node)?;
        let logical = open::LogicalDevice::new(&vk_instance, &candidate)?;
        let instance = vk_instance.instance.clone();
        let device = logical.0.clone();
        let allocator = Allocator::new(&AllocatorCreateDesc {
            instance: instance.clone(),
            device: device.clone(),
            physical_device: candidate.physical,
            debug_settings: Default::default(),
            buffer_device_address: false,
            allocation_sizes: Default::default(),
        })
        .map_err(|_| OpenError::Vulkan {
            op: "gpu-allocator Allocator::new",
            code: vk::Result::ERROR_INITIALIZATION_FAILED.as_raw(),
        })?;
        let formats = dmabuf::probe_formats(&instance, candidate.physical);
        let split_nv12 =
            dmabuf::split_nv12::probe(&instance, candidate.physical, &candidate.driver);
        // SAFETY: the device was created with one queue in this family.
        let queue = unsafe { device.get_device_queue(candidate.queue_family, 0) };
        let (major, minor, patch) = (
            vk::api_version_major(candidate.api_version),
            vk::api_version_minor(candidate.api_version),
            vk::api_version_patch(candidate.api_version),
        );
        let device_counted = o.census.track(census_keys::DEVICES);
        let mut shared = DeviceShared {
            id: DeviceId::unique(),
            epoch: o.epoch,
            memory_fd: khr::external_memory_fd::Device::new(&instance, &device),
            semaphore_fd: khr::external_semaphore_fd::Device::new(&instance, &device),
            memory_budget: candidate.memory_budget,
            queue,
            queue_family: candidate.queue_family,
            physical: candidate.physical,
            timeline: vk::Semaphore::null(),
            timeline_from: o.timeline_from,
            last_submitted: Cell::new(o.timeline_from),
            last_read: Cell::new(o.timeline_from),
            lost: Cell::new(false),
            failed_submit: quiesce::FailedSubmit::default(),
            recording: Cell::new(false),
            command_pool: vk::CommandPool::null(),
            slots: RefCell::new(SlotPool::new(o.max_in_flight.get() as usize)),
            allocator: ManuallyDrop::new(RefCell::new(allocator)),
            retire: RefCell::new(Retirement::new()),
            layout: SharedLayout::default(),
            timestamps: None,
            census: o.census,
            device_counted: ManuallyDrop::new(device_counted),
            builds: OnceCell::new(),
            cache_identity: candidate.cache_identity,
            user_images: candidate.user_images,
            host_copies: candidate
                .host_image_copy
                .then(|| HostCopies::new(&instance, candidate.physical, &device)),
            diagnostics,
            info: DeviceInfo {
                name: candidate.name,
                driver: candidate.driver,
                api_version: (major, minor, patch),
                render_node: candidate.render_node,
                primary_node: candidate.primary_node,
            },
            formats,
            split_nv12,
            render_limits: Cell::new(candidate.limits),
            texture_limits: candidate.texture_limits,
            foreign_bos: RefCell::default(),
            host_slabs: HostSlabs::default(),
            idle_host: RefCell::default(),
            latest: RefCell::new(None),
            owner: std::thread::current().id(),
            #[cfg(feature = "testing")]
            injection: injection::LossInjection::default(),
            device,
            instance,
            logical: ManuallyDrop::new(logical),
            vk_instance: ManuallyDrop::new(vk_instance),
        };
        shared.create_objects(candidate.max_sampler_anisotropy)?;
        shared.timestamps = candidate.timestamps.and_then(|clock| {
            Timestamps::create(&shared.device, clock, o.max_in_flight.get(), &shared.census)
                .inspect_err(|e| {
                    tracing::warn!("no GPU timestamps: vkCreateQueryPool failed ({e})");
                })
                .ok()
        });
        Ok(Self(Rc::new(shared)))
    }

    /// The identity of this device (shared by its clones).
    pub fn id(&self) -> DeviceId {
        self.0.id
    }

    /// The device's generation (from [`DeviceOptions::epoch`]). Objects created from this
    /// device belong to this generation; a submission refuses one of an earlier generation
    /// with [`GpuError::StaleDevice`] (ADR-021).
    pub fn epoch(&self) -> DeviceEpoch {
        self.0.epoch
    }

    /// Records a device loss without blocking, so that the recovery can start without
    /// waiting for a hung GPU: after this, [`GpuDevice::completed`] and every submission
    /// report [`GpuError::DeviceLost`], as a real `VK_ERROR_DEVICE_LOST` would. The entry
    /// the launch flag `--debug-allow-gpu-lost` guards calls it to inject a loss (ADR-021,
    /// m3-plan Z2). It never hangs the screen; a real hang is only reproduced by the S7
    /// `s7-hang` tool.
    pub fn mark_lost(&self) {
        self.0.note_lost();
    }

    /// After a loss, finds out what can be proven about the device's submissions, then
    /// destroys the objects waiting for retirement without waiting for the timeline to
    /// reach their points, which it never will (ADR-021).
    ///
    /// It waits for the device to go idle first. On a device whose loss
    /// [`GpuDevice::mark_lost`] injected the wait returns once the submissions still running
    /// have completed: [`QuiesceOutcome::Idle`]. On a device the driver reports lost, it
    /// then waits up to `retire_wait` for the latest submission's sync_file, the kernel's
    /// proof that no submission runs any more: [`QuiesceOutcome::LostRetired`] or
    /// [`QuiesceOutcome::LostUnproven`]. With either outcome the garbage is destroyed, which
    /// is valid on a lost device. If the idle wait fails otherwise, it returns the error and
    /// destroys nothing; the device's drop destroys the garbage.
    ///
    /// # Panics
    /// If the device has not been marked lost.
    pub fn discard_deferred(&self, retire_wait: Duration) -> Result<QuiesceOutcome, GpuError> {
        assert!(
            self.0.lost.get(),
            "discard_deferred is only valid after a device loss"
        );
        self.0.assert_owner_thread();
        // SAFETY: waiting for idle needs only the queue's external synchronization, and the
        // queue is used only from the thread that holds this `!Send` device.
        let waited = unsafe { self.0.device.device_wait_idle() };
        #[cfg(feature = "testing")]
        let waited = self.0.injection.idle_wait(waited);
        let outcome = match waited {
            Ok(()) => QuiesceOutcome::Idle,
            Err(vk::Result::ERROR_DEVICE_LOST) => quiesce::after_driver_loss(
                self.0.latest.borrow().as_ref(),
                self.last_submitted(),
                self.0.timeline_from,
                retire_wait,
            ),
            Err(e) => return Err(GpuError::vulkan("vkDeviceWaitIdle", e)),
        };
        if let Some(t) = &self.0.timestamps {
            t.forget_unread();
        }
        for deferred in self.0.retire.borrow_mut().take_all() {
            self.0.destroy(deferred.garbage);
        }
        for idle in self.0.idle_host.borrow_mut().drain() {
            self.0.destroy(Garbage::Host(idle.item));
        }
        Ok(outcome)
    }

    /// Facts about the device.
    pub fn info(&self) -> &DeviceInfo {
        &self.0.info
    }

    /// The census the device counts its resources in (from [`DeviceOptions::census`]).
    pub fn census(&self) -> &Census {
        &self.0.census
    }

    /// The formats and modifiers the device can render to and sample.
    pub fn formats(&self) -> &FormatTable {
        &self.0.formats
    }

    /// The largest render target (width, height): the smaller of maxFramebufferWidth /
    /// Height and maxViewportDimensions. [`Submission::render`] refuses larger targets.
    pub fn max_render_size(&self) -> (u32, u32) {
        self.0.render_limits().max()
    }

    /// The largest texture (width, height) that uploads fill, read at open: the smallest
    /// `maxExtent` of an optimally tiled image of any [`ImageFormat`](crate::ImageFormat) that
    /// is sampled and an upload destination. [`GpuDevice::create_image`] refuses a larger
    /// one of some format; a client buffer larger than it cannot become a texture.
    pub fn max_texture_size(&self) -> (u32, u32) {
        self.0.texture_limits.max()
    }

    /// The validation messages of the device. It outlives the device, so messages
    /// emitted during destruction are counted too.
    pub fn diagnostics(&self) -> Arc<Diagnostics> {
        Arc::clone(&self.0.diagnostics)
    }

    /// The latest completed point. Never blocks.
    pub fn completed(&self) -> Result<GpuPoint, GpuError> {
        self.0.completed()
    }

    /// The point of the latest submission.
    pub fn last_submitted(&self) -> GpuPoint {
        self.0.last_submitted.get()
    }

    /// Whether a `vkQueueSubmit2` of this device returned `VK_ERROR_DEVICE_LOST`: the driver
    /// failed a submission with the loss (an injected loss refuses its submission before
    /// `vkQueueSubmit2`, and is not one). [`GpuDevice::discard_deferred`] assumes that such a
    /// submission queued nothing, so it does not change the outcome (ADR-021 decision 11);
    /// the recovery logs it.
    pub fn submit_failed(&self) -> bool {
        self.0.failed_submit.seen()
    }

    /// A duplicate of the sync_file of the latest submission, to watch in an event loop;
    /// counted in the census (`fd.sync_file`) while it lives. `None` if there is nothing to
    /// watch: the latest submission has completed, or it has no fence (its export failed) or
    /// the fence cannot be duplicated (logged). Never blocks. In the last two cases the
    /// timeline must be polled: [`GpuDevice::completed`] from a timer, such as the idle
    /// [`GpuDevice::maintain`] timer, until it reaches [`GpuDevice::last_submitted`].
    pub fn completion_fence(&self) -> Option<SyncFile> {
        let latest = self.0.latest.borrow();
        let fence = fence_to_watch(latest.as_ref(), self.last_submitted())?;
        fence.try_export().unwrap_or_else(|e| {
            tracing::warn!("cannot duplicate the completion fence ({e}); poll the timeline");
            None
        })
    }

    /// Destroys the objects whose submissions have completed and reclaims submit slots.
    pub fn maintain(&self) -> Result<Maintained, GpuError> {
        self.0.maintain()
    }

    /// Whether the submissions write timestamps at their marks
    /// ([`Submission::mark_time`]): false if the queue writes none (`timestampValidBits` 0).
    pub fn writes_timestamps(&self) -> bool {
        self.0.timestamps().is_some()
    }

    /// The GPU time of the marked sections of the submission at `point` (m3-plan Z3). Never
    /// blocks: the timestamps of a submission are read once the timeline has passed its
    /// point, before its slot is reused, and the device keeps those of its latest
    /// submissions. [`SubmissionTimes::Pending`] while it runs.
    pub fn submission_times(&self, point: GpuPoint) -> SubmissionTimes {
        let Some(timestamps) = self.0.timestamps() else {
            return SubmissionTimes::Unknown;
        };
        if point > self.last_submitted() {
            return SubmissionTimes::Unknown;
        }
        let Ok(completed) = self.0.completed() else {
            return SubmissionTimes::Unknown;
        };
        if point > completed {
            return SubmissionTimes::Pending;
        }
        timestamps.read_completed(&self.0.device, completed);
        timestamps.times(point)
    }

    /// Memory use by category and heap budgets.
    pub fn memory_report(&self) -> MemoryReport {
        memory::report(&self.0)
    }

    /// Imports a LINEAR SDR scanout slot on a second GPU. When NVIDIA
    /// cannot render directly, copy the finished frame on the same GPU queue.
    /// The caller must redraw the entire slot on first use.
    pub fn import_scanout(&self, d: &DmabufDesc<'_>) -> Result<ForeignImage, ImportError> {
        if d.modifier == crate::Modifier::LINEAR
            && self
                .formats()
                .render_modifiers(d.format)
                .iter()
                .all(|m| m.modifier != d.modifier)
        {
            return dmabuf::staged_scanout(&self.0, d);
        }
        self.import_dmabuf(d, ForeignUsage::RenderTarget)
    }

    /// Imports a dmabuf for `usage`. Sampled linear NV12 on supported Apple GPUs may
    /// have separate zero-offset Y and UV allocations. Submissions wait for the other
    /// users of each buffer object (its implicit fences) before they use it: for its pending
    /// writers before they read it, for its pending readers and writers before they render
    /// to it.
    pub fn import_dmabuf(
        &self,
        d: &DmabufDesc<'_>,
        usage: ForeignUsage,
    ) -> Result<ForeignImage, ImportError> {
        dmabuf::import(&self.0, d, usage, false)
    }

    /// Imports a dmabuf to sample whose pending writers on every plane the caller has already
    /// waited for, and whose owner does not write it while it may be sampled, such as a
    /// Wayland client buffer: its commit is applied only once the buffer is readable, and
    /// the client must not write it again until it is released. Like
    /// [`import_dmabuf`](Self::import_dmabuf) with [`ForeignUsage::Sampled`], except that
    /// render passes that sample it do not wait for its implicit write fences
    /// ([`ForeignImage::writers_awaited`]): a writer that keeps a fence pending after the
    /// caller's wait cannot hold the queue, and every submission behind it, until it is
    /// done. [`Submission::copy_to_host`] still waits for them.
    ///
    /// A writer that is still pending, or that writes while a pass samples the import, makes
    /// the pass read partly written pixels. That is wrong pixels, not undefined behavior:
    /// the wait on the GPU cannot exclude such a writer either (exporting the fences and
    /// submitting are not one atomic step), so it is no condition of memory safety.
    pub fn import_awaited_dmabuf(&self, d: &DmabufDesc<'_>) -> Result<ForeignImage, ImportError> {
        dmabuf::import(&self.0, d, ForeignUsage::Sampled, true)
    }

    /// Imports a single-BO dmabuf to render to whose pending readers and writers the
    /// caller waits for before every submission that renders to it, and whose owner does not
    /// use it while it may be written, such as a buffer a Wayland client handed to a capture
    /// frame: the frame is drawn only once the buffer is idle (its
    /// `EXPORT_SYNC_FILE(WRITE)` fence, [`pending_users`](crate::pending_users), signalled),
    /// and the client must not touch it until the frame ends. Like
    /// [`import_dmabuf`](Self::import_dmabuf) with [`ForeignUsage::RenderTarget`], except
    /// that render passes that write it do not wait for its implicit fences
    /// ([`ForeignImage::users_awaited`]): a user that keeps a fence pending after the
    /// caller's wait cannot hold the queue, and every submission behind it, until it is done.
    /// [`Submission::copy_to_host`] still waits for its writers.
    ///
    /// A user that is still pending, or that uses the buffer while a pass writes it, makes
    /// it read or keep partly written pixels: wrong pixels, not undefined behavior, as with
    /// [`import_awaited_dmabuf`](Self::import_awaited_dmabuf).
    pub fn import_awaited_target(&self, d: &DmabufDesc<'_>) -> Result<ForeignImage, ImportError> {
        dmabuf::import(&self.0, d, ForeignUsage::RenderTarget, true)
    }

    /// Checks each of `candidates`, a client format the caller would advertise, as it
    /// would be used, giving the check's GPU work `deadline` to finish (m5b-plan 3 の 25,
    /// ADR-029 decision 30; the caller measures the whole check with its clock): the device
    /// allocates a 16 x 16 dmabuf of the format with exactly the modifier and imports it as a
    /// client buffer is imported; an RGB one is written through a render target import and
    /// read back through the sampled import, within a code of what was written. A YCbCr pair
    /// is checked as far as its import with its plane views; what its shader samples is
    /// compared by the renderer that draws it (koke-render's `Renderer::check_ycbcr_formats`,
    /// m5b-plan D3), so callers do not advertise it on this check alone.
    ///
    /// The outcomes do not decide what the caller does: ADR-029 advertises only the
    /// `Supported` pairs, fails its start-up on `OutOfMemory` and `Timeout`, and takes
    /// `DeviceLost` as a device loss.
    pub fn check_client_formats(
        &self,
        candidates: &[(Fourcc, Modifier)],
        deadline: Duration,
    ) -> CapabilityTable {
        capabilities::check(self, candidates, deadline)
    }

    /// A dmabuf of the YCbCr `format` (NV12, P010) with exactly `modifier`, of `extent`
    /// (even, nonzero), that the device allocates, exports and fills with `planes`, as a video
    /// decoder fills a client's buffer: each color plane's rows from the top, Y and then CbCr
    /// at half the width and height, tightly packed in the bytes its plane view reads (NV12:
    /// a byte per Y sample, a Cb byte and a Cr byte per chroma sample; P010: little-endian
    /// 16-bit words with the 10-bit code in their top bits). The fill is submitted before
    /// this returns; an import of the dmabuf on this device waits for it (the buffer
    /// object's last use), one on another device for its implicit write fence.
    ///
    /// `Unsupported` for a format that is not YCbCr, a modifier the device does not sample it
    /// with, a zero or odd side, or an image the device cannot export; `Gpu` with `OutOfBounds`
    /// for contents that are not exactly the planes' bytes.
    pub fn export_filled_ycbcr(
        &self,
        format: Fourcc,
        modifier: Modifier,
        extent: (u32, u32),
        planes: &[&[u8]],
    ) -> Result<ExportedDmabuf, ExportError> {
        export::export_filled(self, format, modifier, extent, planes)
    }

    /// Creates a device-owned image.
    pub fn create_image(&self, d: &ImageDesc) -> Result<Image, GpuError> {
        image::create(&self.0, d, vk::ImageUsageFlags::empty())
    }

    /// Creates an image of `d` that holds the pixels of `src` (rows of `stride` bytes), which
    /// the host copies straight into it, ready to be sampled (`VK_EXT_host_image_copy`).
    /// `None` if that does not suit: the device has no such copies, would sample the image
    /// more slowly for them, or failed at it. The caller then creates the image and uploads
    /// the pixels ([`create_image`](Self::create_image),
    /// [`stage_upload`](Self::stage_upload)), which tells what is wrong if anything is.
    ///
    /// The driver reads `src` itself, so it must be memory of this process that nobody else
    /// writes, never a client's.
    pub fn image_from_pixels(&self, d: &ImageDesc, src: &[u8], stride: u32) -> Option<Image> {
        let copies = self.0.host_copies.as_ref().filter(|c| c.suit(d))?;
        host_copy::create_filled(&self.0, copies, d, src, stride)
            .inspect_err(|e| tracing::debug!("a host image copy failed, uploading instead: {e}"))
            .ok()
    }

    /// The bytes of memory an image of `d` takes (its `VkMemoryRequirements.size`, which the
    /// census counts once it is created), without creating it: what a pool's budget counts
    /// before it allocates (ADR-005 addendum M4, 1). Refuses what
    /// [`create_image`](Self::create_image) refuses.
    pub fn image_bytes(&self, d: &ImageDesc) -> Result<u64, GpuError> {
        image::bytes(&self.0, d)
    }

    /// Creates a graphics pipeline after checking the SPIR-V interface of both stages
    /// against the shared layout. A violation is [`GpuError::Contract`] with
    /// `InvalidShader`. The rest of SPIR-V validity is the invariant of
    /// [`ShaderCode`](crate::ShaderCode).
    pub fn create_pipeline(&self, d: &PipelineDesc<'_>) -> Result<Pipeline, GpuError> {
        pipeline::create(&self.0, d)
    }

    /// The device's builder of pipelines off its thread (m7-plan 4.7). After a loss it
    /// builds nothing ([`BuildError::Closed`](crate::BuildError::Closed)).
    pub fn pipeline_builder(&self) -> PipelineBuilder {
        let shared = &self.0;
        let builds = shared.builds.get_or_init(|| {
            Arc::new(BuildShared::new(
                shared.device.clone(),
                shared.layout.layout,
                shared.id,
                shared.epoch,
                shared.cache_identity,
                shared.user_images,
                shared.lost.get(),
            ))
        });
        PipelineBuilder(Arc::clone(builds))
    }

    /// What identifies the driver of this device's pipeline-cache blobs.
    pub fn cache_identity(&self) -> CacheIdentity {
        self.0.cache_identity
    }

    /// Takes `built` over as a [`Pipeline`] of this device, on its thread; touches no Vulkan
    /// object. A pipeline of another device or generation is [`GpuError::StaleDevice`], and
    /// after a loss [`GpuError::DeviceLost`]: refused, it goes back to the device that built
    /// it, which destroys it on its thread before it is itself destroyed.
    pub fn adopt(&self, built: BuiltPipeline) -> Result<Pipeline, GpuError> {
        let ours = self
            .0
            .builds
            .get()
            .is_some_and(|b| Arc::ptr_eq(b, &built.shared));
        if !ours {
            return Err(GpuError::StaleDevice);
        }
        if self.0.lost.get() {
            return Err(GpuError::DeviceLost);
        }
        Ok(Pipeline::wrap(&self.0, built.into_raw()))
    }

    /// Copies `rects` of `src` (rows of `stride` bytes) into staging memory for `dst` now,
    /// so that `src` can be released at once; a later submission records the copy
    /// ([`Submission::record_upload`]). `None` if every rectangle is empty. An error for an
    /// image of another device, without `upload_dst` usage, out of bounds, or for
    /// rectangles that overlap ([`ContractError::OverlappingRegions`]): they are the regions
    /// of one copy, which writes each texel once.
    ///
    /// [`ContractError::OverlappingRegions`]: crate::ContractError::OverlappingRegions
    pub fn stage_upload(
        &self,
        dst: &Image,
        rects: &[PxRect],
        src: &[u8],
        stride: u32,
    ) -> Result<Option<StagedUpload>, GpuError> {
        submit::stage_upload(&self.0, dst, rects, src, stride)
    }

    /// Staging memory for an upload of `rects` into `dst`, which the caller fills row by row
    /// ([`UploadStaging::rows`]) straight from its source, then stages
    /// ([`UploadStaging::staged`]). It is memory of this device that an earlier upload may
    /// have used and has completed with, so it may hold another upload's bytes until filled.
    /// `None` if every rectangle is empty. The errors of
    /// [`stage_upload`](Self::stage_upload), less those of the source.
    pub fn upload_staging(
        &self,
        dst: &Image,
        rects: &[PxRect],
    ) -> Result<Option<UploadStaging>, GpuError> {
        submit::upload_staging(&self.0, dst, rects)
    }

    /// Starts recording one submission. Reclaims completed submit slots without blocking
    /// first; if none is free, returns [`GpuError::Busy`]. One submission is recorded at a
    /// time (image layouts are tracked in submission order), so this is also `Busy` while
    /// another [`Submission`] exists. After a device loss, [`GpuError::DeviceLost`]: no
    /// slot is taken.
    pub fn begin_submission(&self) -> Result<Submission<'_>, GpuError> {
        if self.0.recording.get() {
            return Err(GpuError::Busy);
        }
        let slot = self.0.take_slot()?;
        submit::begin(self, slot)
    }

    /// Destroys the device if this is its last handle and no GPU object keeps it alive (every
    /// object holds the device); the diagnostics then include the messages of destruction,
    /// such as the validation layer's reports of leaked objects. Otherwise returns the device,
    /// which something else still holds: another handle, or a pipeline build or built
    /// pipeline that outlived the drain deadline (`pipeline::build`; dropped, the device is
    /// then left undestroyed and counted).
    pub fn destroy(self) -> Result<(), Self> {
        let shared = Rc::try_unwrap(self.0).map_err(Self)?;
        if !shared.drain_builds() {
            return Err(Self(Rc::new(shared)));
        }
        drop(shared);
        Ok(())
    }
}

impl CompletionSource for GpuDevice {
    /// The latest completed point; after a device loss, [`GpuDevice::last_submitted`]. If
    /// the timeline cannot be read for another reason (logged), the latest point read
    /// before: nothing more counts as complete.
    fn completed(&self) -> GpuPoint {
        let read = self.0.completed();
        reported_completion(read, self.0.last_read.get(), self.0.last_submitted.get())
    }
}

/// The result of [`GpuDevice::maintain`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Maintained {
    /// Objects destroyed by this call.
    pub destroyed: usize,
    /// Objects still waiting for their point.
    pub pending: usize,
}

impl DeviceShared {
    /// The timeline semaphore, the command pool and the shared pipeline layout. On failure,
    /// `Drop` destroys what was created (destroying a null handle does nothing).
    fn create_objects(&mut self, max_sampler_anisotropy: f32) -> Result<(), OpenError> {
        let mut timeline_info = vk::SemaphoreTypeCreateInfo::default()
            .semaphore_type(vk::SemaphoreType::TIMELINE)
            .initial_value(self.timeline_from.get());
        // SAFETY: plain creation on a live device; the create info lives on this frame.
        self.timeline = unsafe {
            self.device.create_semaphore(
                &vk::SemaphoreCreateInfo::default().push_next(&mut timeline_info),
                None,
            )
        }
        .map_err(|e| OpenError::vulkan("vkCreateSemaphore(timeline)", e))?;
        // SAFETY: as above.
        self.command_pool = unsafe {
            self.device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(self.queue_family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
        }
        .map_err(|e| OpenError::vulkan("vkCreateCommandPool", e))?;
        self.layout
            .create(&self.device, max_sampler_anisotropy)
            .map_err(|e| OpenError::vulkan("the shared pipeline layout", e))
    }

    pub(crate) fn completed(&self) -> Result<GpuPoint, GpuError> {
        if self.lost.get() {
            return Err(GpuError::DeviceLost);
        }
        // SAFETY: the timeline semaphore belongs to this device.
        match unsafe { self.device.get_semaphore_counter_value(self.timeline) } {
            Ok(value) => {
                let point = GpuPoint::new(value);
                self.last_read.set(point);
                Ok(point)
            }
            Err(e) => Err(self.error("vkGetSemaphoreCounterValue", e)),
        }
    }

    pub(crate) fn last_submitted(&self) -> GpuPoint {
        self.last_submitted.get()
    }

    /// True once the device was lost (or marked lost).
    pub(crate) fn is_lost(&self) -> bool {
        self.lost.get()
    }

    /// The memory of an idle host buffer for a use of `len` bytes by `access`: one whose last
    /// use has completed ([`StagingPool::take`]). `None` if none suits, or if the timeline
    /// cannot be read.
    pub(crate) fn take_idle(&self, access: HostAccess, len: usize) -> Option<HostMemory> {
        let completed = self.completed().ok()?;
        let idle = self.idle_host.borrow_mut().take(access, len, completed)?;
        Some(idle.item)
    }

    /// Keeps the host buffer `idle` for reuse; what the pool's limits let go waits for its
    /// last use.
    pub(crate) fn give_back_idle(&self, idle: Idle<HostAccess, HostMemory>) {
        let gone = self.idle_host.borrow_mut().give_back(idle);
        for idle in gone {
            self.defer(idle.free_at, Garbage::Host(idle.item));
        }
    }

    /// Marks whether a submission is being recorded.
    pub(crate) fn set_recording(&self, recording: bool) {
        self.recording.set(recording);
    }

    /// Blocks until `point` has completed or `timeout` passes; true if it completed. For
    /// tests only: the compositor never blocks on the GPU.
    #[cfg(feature = "testing")]
    pub(crate) fn wait_for_point(
        &self,
        point: GpuPoint,
        timeout: std::time::Duration,
    ) -> Result<bool, GpuError> {
        let semaphores = [self.timeline];
        let values = [point.get()];
        let info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        let nanos = u64::try_from(timeout.as_nanos()).unwrap_or(u64::MAX);
        // SAFETY: the timeline semaphore belongs to this device; the wait info lives on
        // this frame.
        match unsafe { self.device.wait_semaphores(&info, nanos) } {
            Ok(()) => Ok(true),
            Err(vk::Result::TIMEOUT) => Ok(false),
            Err(e) => Err(self.error("vkWaitSemaphores", e)),
        }
    }

    /// The error of a failed call; a device loss is remembered.
    pub(crate) fn error(&self, op: &'static str, e: vk::Result) -> GpuError {
        self.remember_loss(e);
        GpuError::vulkan(op, e)
    }

    /// The error of a failed `vkQueueSubmit2`: as [`DeviceShared::error`], and a device loss
    /// is recorded as a failed submission ([`GpuDevice::submit_failed`]).
    pub(crate) fn submit2_error(&self, e: vk::Result) -> GpuError {
        self.failed_submit.note(e);
        self.error("vkQueueSubmit2", e)
    }

    /// The error of a failed call that allocates for `category`; a device loss is
    /// remembered.
    pub(crate) fn allocation_error(
        &self,
        op: &'static str,
        e: vk::Result,
        category: MemoryCategory,
    ) -> GpuError {
        self.remember_loss(e);
        GpuError::allocation(op, e, category)
    }

    fn remember_loss(&self, e: vk::Result) {
        if e == vk::Result::ERROR_DEVICE_LOST {
            self.note_lost();
        }
    }

    /// Records the loss: every later submission fails, and no pipeline build starts.
    fn note_lost(&self) {
        self.lost.set(true);
        if let Some(builds) = self.builds.get() {
            builds.close();
        }
    }

    /// Waits, up to the drain deadline, until no pipeline build runs and no built pipeline
    /// lives, closing the builds' gate, and destroys the pipelines given back: whether the
    /// device may be destroyed now.
    fn drain_builds(&self) -> bool {
        let Some(builds) = self.builds.get() else {
            return true;
        };
        match builds.drain() {
            Drained::Done(orphans) => {
                self.destroy_orphans(orphans);
                true
            }
            Drained::TimedOut => false,
        }
    }

    /// Destroys the built pipelines that were given back without adoption.
    fn destroy_orphans(&self, orphans: Vec<vk::Pipeline>) {
        for pipeline in orphans {
            // SAFETY: a pipeline never adopted was never recorded into a submission.
            unsafe { self.device.destroy_pipeline(pipeline, None) };
        }
    }

    /// Records that the submission at `point` was accepted, and keeps its fence as the
    /// device's completion fence.
    pub(crate) fn submitted(&self, point: GpuPoint, slot: Slot) {
        self.last_submitted.set(point);
        self.slots.borrow_mut().submitted(
            slot,
            point,
            self.census.track(census_keys::SUBMIT_IN_FLIGHT),
        );
    }

    /// Records that the submission at `point` was accepted but its slot cannot be reused.
    pub(crate) fn mark_submitted(&self, point: GpuPoint) {
        self.last_submitted.set(point);
        self.slots.borrow_mut().not_created();
    }

    /// After a failed export, the slot's semaphore stays signaled with nobody waiting, so
    /// it must not be signaled again (VUID-vkQueueSubmit2-semaphore-03868). Retires it at
    /// `point` and gives the slot a new one; if that fails, retires the whole slot.
    pub(crate) fn replace_export(&self, mut slot: Slot, point: GpuPoint) -> Option<Slot> {
        self.defer(point, Garbage::Semaphore(slot.export));
        match self.create_export_semaphore() {
            Ok(export) => Some(Slot { export, ..slot }),
            Err(e) => {
                tracing::error!("cannot replace a submit slot's semaphore: {e}");
                self.defer(point, Garbage::CommandBuffer(slot.command_buffer));
                if let Some(first) = slot.queries {
                    self.defer(point, Garbage::QueryRange(first));
                }
                let pools = slot.descriptors.take_pools();
                if !pools.is_empty() {
                    self.defer(point, Garbage::DescriptorPools(pools));
                }
                None
            }
        }
    }

    pub(crate) fn set_latest_fence(&self, fence: &RenderFence) {
        *self.latest.borrow_mut() = Some(fence.clone());
    }

    /// Consults the injection for a submission about to be queued: true if it refuses the
    /// submission, which then marks the device lost as a failed `vkQueueSubmit2` would (but
    /// is not recorded as one: [`GpuDevice::submit_failed`] stays false).
    #[cfg(feature = "testing")]
    pub(crate) fn injected_loss(&self) -> bool {
        let refused = self.injection.refuses_submission();
        if refused {
            self.note_lost();
        }
        refused
    }

    /// Consults the injection at `stage` of the device's work: true if a loss is armed
    /// there, which then marks the device lost (`crate::testing::inject_loss_at`).
    #[cfg(feature = "testing")]
    pub(crate) fn injected_loss_at(&self, stage: LossStage) -> bool {
        let lost = self.injection.loses_at(stage);
        if lost {
            self.note_lost();
        }
        lost
    }

    /// The largest render target of the device.
    pub(crate) fn render_limits(&self) -> RenderLimits {
        self.render_limits.get()
    }

    /// Lowers the largest render target to `max`.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn limit_render_size_for_test(&self, max: (u32, u32)) {
        self.render_limits.set(RenderLimits::of(max));
    }

    /// The state of the imported BO `bo` (its last use), shared by all its imports.
    pub(crate) fn foreign_bo_state(&self, bo: BoId) -> Rc<ResourceState> {
        Rc::clone(self.foreign_bos.borrow_mut().entry(bo).or_default())
    }

    /// Forgets the BOs that no import holds and whose last use has completed.
    fn forget_idle_bos(&self, completed: GpuPoint) {
        self.foreign_bos
            .borrow_mut()
            .retain(|_, state| Rc::strong_count(state) > 1 || state.last_use() > completed);
    }

    /// The number of BOs the device remembers.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn foreign_bo_count(&self) -> usize {
        self.foreign_bos.borrow().len()
    }

    /// A slot for a new submission: a reclaimed one, a new one, or `Busy`. If the timeline
    /// cannot be read (`DeviceLost` after a loss), that error, and no slot is taken.
    fn take_slot(&self) -> Result<Slot, GpuError> {
        let completed = self.completed()?;
        self.read_timestamps(completed);
        self.slots.borrow_mut().reclaim(completed);
        let take = self.slots.borrow_mut().take();
        let mut slot = match take {
            Take::Free(mut slot) => {
                if let Err(e) = slot.descriptors.reset(&self.device) {
                    let err = self.error("vkResetDescriptorPool", e);
                    self.give_back_slot(slot);
                    return Err(err);
                }
                slot
            }
            Take::Busy => return Err(GpuError::Busy),
            Take::Create => self.create_slot().inspect_err(|_| {
                self.slots.borrow_mut().not_created();
            })?,
        };
        // A slot created while every range was held (one retires with its slot) takes one
        // once it is free.
        if slot.queries.is_none() {
            slot.queries = self.timestamps.as_ref().and_then(Timestamps::take_range);
        }
        Ok(slot)
    }

    fn create_slot(&self) -> Result<Slot, GpuError> {
        // SAFETY: the pool belongs to this device and is used only from its thread.
        let command_buffer = unsafe {
            self.device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(self.command_pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )
        }
        .map_err(|e| self.error("vkAllocateCommandBuffers", e))?[0];
        match self.create_export_semaphore() {
            Ok(export) => Ok(Slot {
                command_buffer,
                export,
                queries: None,
                descriptors: DescriptorArena::default(),
                scratch: submit::Scratch::default(),
            }),
            Err(e) => {
                // SAFETY: the command buffer was never recorded.
                unsafe {
                    self.device
                        .free_command_buffers(self.command_pool, &[command_buffer]);
                }
                Err(e)
            }
        }
    }

    /// A binary semaphore whose payload can be exported as a SYNC_FD.
    pub(crate) fn create_export_semaphore(&self) -> Result<vk::Semaphore, GpuError> {
        let mut export = vk::ExportSemaphoreCreateInfo::default()
            .handle_types(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD);
        // SAFETY: SYNC_FD export was checked when the device was opened; the create info
        // lives on this frame.
        unsafe {
            self.device.create_semaphore(
                &vk::SemaphoreCreateInfo::default().push_next(&mut export),
                None,
            )
        }
        .map_err(|e| self.error("vkCreateSemaphore(export)", e))
    }

    /// Returns a slot whose recording was dropped without a submit; the command buffer
    /// is reset for the next recording. After a device loss, a failed submit may have left
    /// the command buffer pending (VUID-vkResetCommandBuffer-commandBuffer-00045), so the
    /// slot is retired instead: the timeline no longer advances, so it is destroyed with
    /// the device, after vkDeviceWaitIdle.
    pub(crate) fn give_back_slot(&self, mut slot: Slot) {
        if self.lost.get() {
            self.slots.borrow_mut().not_created();
            let point = self.last_submitted();
            self.defer(point, Garbage::CommandBuffer(slot.command_buffer));
            self.defer(point, Garbage::Semaphore(slot.export));
            let pools = slot.descriptors.take_pools();
            if !pools.is_empty() {
                self.defer(point, Garbage::DescriptorPools(pools));
            }
            // No submission of a lost device runs again, nor reads the range.
            if let Some(first) = slot.queries {
                self.destroy(Garbage::QueryRange(first));
            }
            return;
        }
        // SAFETY: the command buffer was never submitted, so no queue uses it; its pool has
        // RESET_COMMAND_BUFFER.
        let reset = unsafe {
            self.device
                .reset_command_buffer(slot.command_buffer, vk::CommandBufferResetFlags::empty())
        };
        match reset {
            Ok(()) => self.slots.borrow_mut().give_back(slot),
            Err(e) => {
                tracing::error!("vkResetCommandBuffer failed: {e}; the slot is dropped");
                self.slots.borrow_mut().not_created();
                slot.descriptors.destroy(&self.device);
                // SAFETY: the command buffer is not in use by any queue.
                unsafe {
                    self.device
                        .free_command_buffers(self.command_pool, &[slot.command_buffer]);
                }
                // SAFETY: the semaphore is not in use by any queue.
                unsafe { self.device.destroy_semaphore(slot.export, None) };
                if let Some(first) = slot.queries {
                    self.destroy(Garbage::QueryRange(first));
                }
            }
        }
    }

    /// Destroys `garbage` once `until` has completed.
    pub(crate) fn defer(&self, until: GpuPoint, garbage: Garbage) {
        let deferred = Deferred {
            garbage,
            _pending: self.census.track(census_keys::RETIRE_PENDING),
        };
        self.retire.borrow_mut().defer(until, deferred);
    }

    fn maintain(&self) -> Result<Maintained, GpuError> {
        if let Some(builds) = self.builds.get() {
            self.destroy_orphans(builds.take_orphans());
        }
        let completed = self.completed()?;
        // Before the garbage: a retired slot's range is freed at its submission's point.
        self.read_timestamps(completed);
        let expired = self.idle_host.borrow_mut().expire(completed);
        for idle in expired {
            self.defer(idle.free_at, Garbage::Host(idle.item));
        }
        let done = self.retire.borrow_mut().take_completed(completed);
        let destroyed = done.len();
        for deferred in done {
            self.destroy(deferred.garbage);
        }
        self.slots.borrow_mut().reclaim(completed);
        self.forget_idle_bos(completed);
        Ok(Maintained {
            destroyed,
            pending: self.retire.borrow().len(),
        })
    }

    /// Destroys the handles of `garbage`. Only after its point has completed.
    fn destroy(&self, garbage: Garbage) {
        let device = &self.device;
        match garbage {
            Garbage::Image {
                image,
                views,
                block,
            } => {
                for view in views {
                    // SAFETY: no submission uses the view any more.
                    unsafe { device.destroy_image_view(view, None) };
                }
                // SAFETY: no submission uses the image any more, and its views are gone.
                unsafe { device.destroy_image(image, None) };
                block.free(self);
            }
            Garbage::Foreign {
                image,
                views,
                memory,
                dmabuf,
                counted,
            } => {
                for view in views {
                    // SAFETY: no submission uses the view any more.
                    unsafe { device.destroy_image_view(view, None) };
                }
                // SAFETY: no submission uses the image any more, and its views are gone.
                unsafe { device.destroy_image(image, None) };
                // SAFETY: the image bound to the memory is gone.
                unsafe { device.free_memory(memory, None) };
                drop((dmabuf, counted));
            }
            Garbage::Host(memory) => memory.free(self),
            Garbage::Pipeline { pipeline, counted } => {
                // SAFETY: no submission uses the pipeline any more.
                unsafe { device.destroy_pipeline(pipeline, None) };
                drop(counted);
            }
            Garbage::Semaphore(semaphore) => {
                // SAFETY: the submission that waited on or signaled it has completed.
                unsafe { device.destroy_semaphore(semaphore, None) };
            }
            Garbage::CommandBuffer(command_buffer) => {
                // SAFETY: the submission that executed it has completed; the pool is used
                // only from the device's thread.
                unsafe { device.free_command_buffers(self.command_pool, &[command_buffer]) };
            }
            Garbage::QueryRange(first) => {
                if let Some(t) = &self.timestamps {
                    t.free_range(first);
                }
            }
            Garbage::DescriptorPools(pools) => {
                for pool in pools {
                    // SAFETY: no submission uses any descriptor set allocated from `pool`.
                    unsafe { device.destroy_descriptor_pool(pool, None) };
                }
            }
        }
    }

    /// The timestamps of the submissions, unless the queue writes none (or a test stopped
    /// them).
    pub(crate) fn timestamps(&self) -> Option<&Timestamps> {
        self.timestamps.as_ref().filter(|t| t.running())
    }

    /// Makes the device act as one whose queue writes no timestamps, or not.
    #[cfg(feature = "testing")]
    pub(crate) fn write_timestamps(&self, on: bool) {
        if let Some(t) = &self.timestamps {
            t.set_running(on);
        }
    }

    /// Reads the timestamps of the submissions at or before `completed`, before their slots
    /// are reclaimed.
    fn read_timestamps(&self, completed: GpuPoint) {
        if let Some(t) = &self.timestamps {
            t.read_completed(&self.device, completed);
        }
    }

    /// Reports the allocations gpu-allocator still holds while the device is destroyed,
    /// after every object's memory was given back: they leaked, and dropping the allocator
    /// frees their blocks without a validation message. The report is an error of the
    /// diagnostics ([`ALLOCATOR_LEAK`]), with or without validation.
    fn report_allocator_leaks(&self) {
        let report = self.allocator.borrow().generate_report();
        if report.allocations.is_empty() {
            return;
        }
        let bytes: u64 = report.allocations.iter().map(|a| a.size).sum();
        self.diagnostics.report_error(
            ALLOCATOR_LEAK,
            &format!(
                "{} allocation(s) of {bytes} bytes were not freed before the device was \
                 destroyed",
                report.allocations.len()
            ),
        );
    }

    /// Handles are `!Send`, but Smithay may move renderer state across threads; objects
    /// must still be dropped on the thread that opened the device.
    pub(crate) fn assert_owner_thread(&self) {
        debug_assert_eq!(
            std::thread::current().id(),
            self.owner,
            "a koke-gpu object was dropped off the device's thread"
        );
    }
}

impl Drop for DeviceShared {
    fn drop(&mut self) {
        if !self.drain_builds() {
            // A worker may still call into the device: it stays, undestroyed and counted
            // (the recovery's retained old device).
            tracing::error!(
                "a pipeline build outlived the device's drain deadline; the device is left undestroyed"
            );
            return;
        }
        // SAFETY: the last handle is gone; waiting for idle has no other precondition.
        if let Err(e) = unsafe { self.device.device_wait_idle() } {
            tracing::error!("vkDeviceWaitIdle failed while destroying the device: {e}");
        }
        for deferred in self.retire.get_mut().take_all() {
            self.destroy(deferred.garbage);
        }
        for idle in self.idle_host.get_mut().drain() {
            self.destroy(Garbage::Host(idle.item));
        }
        std::mem::take(&mut self.host_slabs).destroy(self);
        *self.latest.get_mut() = None;
        let slots = self.slots.get_mut().drain();
        // The device is idle, so no queue uses any object below, and every object was
        // created from this device.
        for mut slot in slots {
            slot.descriptors.destroy(&self.device);
            // SAFETY: see above.
            unsafe { self.device.destroy_semaphore(slot.export, None) };
        }
        // SAFETY: see above; freeing the pool frees the slots' command buffers.
        unsafe { self.device.destroy_command_pool(self.command_pool, None) };
        if let Some(t) = self.timestamps.take() {
            // SAFETY: see above.
            unsafe { t.destroy(&self.device) };
        }
        // SAFETY: every pipeline holds the device, so none is left.
        unsafe { self.layout.destroy(&self.device) };
        // SAFETY: see above.
        unsafe { self.device.destroy_semaphore(self.timeline, None) };
        self.report_allocator_leaks();
        // SAFETY: the allocator is dropped once, here, before the device it allocates from.
        unsafe { ManuallyDrop::drop(&mut self.allocator) };
        // SAFETY: the device is dropped once, here, after every object created from it.
        unsafe { ManuallyDrop::drop(&mut self.logical) };
        // SAFETY: the instance is dropped once, here, after its device.
        unsafe { ManuallyDrop::drop(&mut self.vk_instance) };
        // SAFETY: dropped once, here: the device is gone.
        unsafe { ManuallyDrop::drop(&mut self.device_counted) };
    }
}

/// What a [`CompletionSource`] reports after `read`, a read of the timeline: the point read;
/// after a device loss, every submission up to `last_submitted`, as nothing runs any more;
/// after another failure, `last_read`, the latest point read before, so that nothing more
/// is retired.
fn reported_completion(
    read: Result<GpuPoint, GpuError>,
    last_read: GpuPoint,
    last_submitted: GpuPoint,
) -> GpuPoint {
    match read {
        Ok(point) => point,
        Err(GpuError::DeviceLost) => last_submitted,
        Err(e) => {
            tracing::warn!("cannot read the GPU timeline ({e}); nothing more counts as complete");
            last_read
        }
    }
}

/// The fence that signals when the submission at `last_submitted` completes: the latest
/// fence, if it is that submission's and still pending. After a failed export the latest
/// fence belongs to an older submission, and there is none.
fn fence_to_watch(latest: Option<&RenderFence>, last_submitted: GpuPoint) -> Option<&RenderFence> {
    latest.filter(|f| f.point() == last_submitted && !f.is_signaled())
}

impl fmt::Debug for DeviceShared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceShared")
            .field("info", &self.info)
            .field("last_submitted", &self.last_submitted.get())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::fd::OwnedFd;

    use ash::vk;
    use koke_resource::census::Census;
    use koke_resource::retire::{GpuPoint, Retirement};

    use super::{DeviceId, fence_to_watch, reported_completion};
    use crate::error::GpuError;
    use crate::sync::{RenderFence, SyncFile};

    /// A fence over a pipe, pending until written to.
    fn fence(point: u64, census: &Census) -> (RenderFence, std::io::PipeWriter) {
        let (reader, writer) = std::io::pipe().expect("a pipe");
        let file = SyncFile::from_fd(OwnedFd::from(reader));
        (
            RenderFence::new(DeviceId::unique(), GpuPoint::new(point), Some(file), census),
            writer,
        )
    }

    /// Two devices opened on one node are two devices: their ids differ.
    #[test]
    fn device_ids_are_unique_in_the_process() {
        let ids: Vec<DeviceId> = (0..64).map(|_| DeviceId::unique()).collect();
        let mut distinct = ids.clone();
        distinct.sort_by_key(|id| id.0);
        distinct.dedup();
        assert_eq!(distinct.len(), ids.len());
    }

    #[test]
    fn the_pending_fence_of_the_last_submission_is_watched() {
        let census = Census::default();
        let (latest, _writer) = fence(2, &census);
        let watched = fence_to_watch(Some(&latest), GpuPoint::new(2));
        assert_eq!(watched.map(RenderFence::point), Some(GpuPoint::new(2)));
    }

    /// GPU-8: after a failed export, the latest fence is an older submission's; watching it
    /// would report completion too early, so the timeline is polled instead.
    #[test]
    fn a_fence_of_an_older_submission_is_not_watched() {
        let census = Census::default();
        let (older, _writer) = fence(1, &census);
        assert!(fence_to_watch(Some(&older), GpuPoint::new(2)).is_none());
        assert!(fence_to_watch(None, GpuPoint::new(2)).is_none());
    }

    #[test]
    fn a_signaled_fence_is_not_watched() {
        let census = Census::default();
        let (latest, mut writer) = fence(2, &census);
        writer.write_all(b"x").expect("write to the pipe");
        assert!(fence_to_watch(Some(&latest), GpuPoint::new(2)).is_none());
        let exported_as_signaled =
            RenderFence::new(DeviceId::unique(), GpuPoint::new(3), None, &census);
        assert!(fence_to_watch(Some(&exported_as_signaled), GpuPoint::new(3)).is_none());
    }

    /// B1-05: a failed read of the timeline that is no device loss (vkGetSemaphoreCounterValue
    /// may run out of memory) completes nothing new: what waits for a later point than the
    /// last one read stays deferred.
    #[test]
    fn a_failed_timeline_read_completes_nothing_new() {
        let mut retire = Retirement::new();
        retire.defer(GpuPoint::new(3), "done");
        retire.defer(GpuPoint::new(4), "in flight");
        let failed = Err(GpuError::vulkan(
            "vkGetSemaphoreCounterValue",
            vk::Result::ERROR_OUT_OF_HOST_MEMORY,
        ));
        let reported = reported_completion(failed, GpuPoint::new(3), GpuPoint::new(8));
        assert_eq!(reported, GpuPoint::new(3), "the last point read");
        assert_eq!(retire.take_completed(reported), ["done"]);
        assert_eq!(retire.len(), 1, "point 4 is not known to be complete");
    }

    /// After a device loss nothing runs any more: every submission counts as complete.
    #[test]
    fn after_a_device_loss_every_submission_counts_as_complete() {
        let (seen, last_submitted) = (GpuPoint::new(3), GpuPoint::new(8));
        assert_eq!(
            reported_completion(Err(GpuError::DeviceLost), seen, last_submitted),
            last_submitted
        );
        assert_eq!(
            reported_completion(Ok(GpuPoint::new(5)), seen, last_submitted),
            GpuPoint::new(5)
        );
    }
}

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests {
    mod alias_ccs;
    mod loss;

    use std::num::NonZeroU32;

    use ash::vk;
    use gpu_allocator::MemoryLocation;
    use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme};
    use koke_resource::census::Census;

    use super::{ALLOCATOR_LEAK, DeviceOptions, GpuDevice, QuiesceOutcome, Validation};
    use crate::diagnostics::Severity;
    use crate::error::GpuError;
    use crate::memory::{MemoryCategory, census_keys};
    use crate::testing::GpuTestEnv;
    use crate::timing::SubmissionTimes;

    /// 4 KiB of device memory taken from `device`'s allocator directly, past every handle's
    /// bookkeeping: only a free on the allocator gives it back.
    fn allocate(device: &GpuDevice, name: &str) -> Allocation {
        device
            .0
            .allocator
            .borrow_mut()
            .allocate(&AllocationCreateDesc {
                name,
                requirements: vk::MemoryRequirements {
                    size: 4096,
                    alignment: 256,
                    memory_type_bits: u32::MAX,
                },
                location: MemoryLocation::GpuOnly,
                linear: true,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            })
            .expect("an allocation")
    }

    /// L2's negative control: memory left in gpu-allocator when the device is destroyed is
    /// a leak that no validation message reports (the allocator frees its blocks), so the
    /// device counts it as an error of its own. Memory given back is not counted.
    #[test]
    fn an_allocation_left_at_destruction_is_an_error() {
        let env = GpuTestEnv::new("an_allocation_left_at_destruction_is_an_error");
        let freed = allocate(env.device(), "koke-gpu-test-freed");
        let _leaked = allocate(env.device(), "koke-gpu-test-leaked");
        env.device()
            .0
            .allocator
            .borrow_mut()
            .free(freed)
            .expect("a free");
        let diagnostics = env.destroy_device();
        let messages: Vec<_> = diagnostics
            .messages()
            .into_iter()
            .filter(|m| m.id_name != "Loader Message")
            .collect();
        let leaks: Vec<_> = messages
            .iter()
            .filter(|m| m.id_name == ALLOCATOR_LEAK)
            .collect();
        assert!(
            matches!(leaks[..], [leak] if leak.severity == Severity::Error),
            "{messages:?}"
        );
        assert!(leaks[0].text.contains("1 allocation"), "{:?}", leaks[0]);
        assert_eq!(diagnostics.error_count(), 1, "{messages:?}");
    }

    /// The leak is an error of a device without validation too, which has no debug
    /// messenger (`--validation off`, kokewm's default). The environment's device always has
    /// validation, so this one is opened on its node, under its GPU slot.
    #[test]
    fn an_allocation_left_without_validation_is_an_error() {
        let env = GpuTestEnv::new("an_allocation_left_without_validation_is_an_error");
        let device = GpuDevice::open(DeviceOptions {
            node: env.device().info().render_node,
            census: Census::default(),
            validation: Validation::Off,
            max_in_flight: NonZeroU32::new(1).expect("1 is not zero"),
            epoch: crate::DeviceEpoch::FIRST,
            timeline_from: koke_resource::retire::GpuPoint::ZERO,
        })
        .expect("a device without validation");
        let diagnostics = device.diagnostics();
        let _leaked = allocate(&device, "koke-gpu-test-leaked");
        assert!(device.destroy().is_ok(), "the test holds the only handle");
        let messages = diagnostics.messages();
        assert!(
            matches!(&messages[..], [leak] if leak.id_name == ALLOCATOR_LEAK
                && leak.severity == Severity::Error),
            "{messages:?}"
        );
        assert_eq!(diagnostics.error_count(), 1, "{messages:?}");
        env.finish();
    }

    #[test]
    fn destroy_returns_the_device_while_another_handle_keeps_it() {
        let env = GpuTestEnv::new("destroy_returns_the_device_while_another_handle_keeps_it");
        let other = env.device().clone();
        let kept = other
            .destroy()
            .expect_err("the test environment still holds the device");
        drop(kept);
        // The environment's handle is now the last one: finish destroys the device.
        env.finish();
    }

    #[test]
    fn allocation_errors_remember_device_loss() {
        let env = GpuTestEnv::new("allocation_errors_remember_device_loss");
        let shared = &env.device().0;
        let oom = shared.allocation_error(
            "vkCreateImage",
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
            MemoryCategory::SceneBuffer,
        );
        assert!(matches!(oom, GpuError::OutOfMemory { .. }), "{oom:?}");
        assert!(env.device().completed().is_ok());
        let lost = shared.allocation_error(
            "vkCreateImage",
            vk::Result::ERROR_DEVICE_LOST,
            MemoryCategory::SceneBuffer,
        );
        assert!(matches!(lost, GpuError::DeviceLost), "{lost:?}");
        assert!(matches!(
            env.device().completed(),
            Err(GpuError::DeviceLost)
        ));
        // The device is not really lost; let the test end normally.
        shared.lost.set(false);
        env.finish();
    }

    #[test]
    fn max_render_size_matches_the_device_limits() {
        let env = GpuTestEnv::new("max_render_size_matches_the_device_limits");
        let shared = &env.device().0;
        // SAFETY: a query on the live instance of the test device.
        let limits = unsafe {
            shared
                .instance
                .get_physical_device_properties(shared.physical)
        }
        .limits;
        let expected = (
            limits
                .max_framebuffer_width
                .min(limits.max_viewport_dimensions[0]),
            limits
                .max_framebuffer_height
                .min(limits.max_viewport_dimensions[1]),
        );
        assert_eq!(env.device().max_render_size(), expected);
        env.finish();
    }

    #[test]
    fn a_dropped_recording_does_not_return_its_slot_after_device_loss() {
        let env = GpuTestEnv::new("a_dropped_recording_does_not_return_its_slot_after_device_loss");
        let device = env.device();
        let submission = device.begin_submission().expect("a slot");
        let pending = || env.census().snapshot().count(census_keys::RETIRE_PENDING);
        let before = pending();
        device.0.lost.set(true);
        drop(submission);
        assert_eq!(
            pending(),
            before + 2,
            "the command buffer and semaphore retire"
        );
        // The device is not really lost; let the test end normally.
        device.0.lost.set(false);
        env.finish();
    }

    /// B1-07: after a device loss the timeline cannot be read, so no slot is reclaimed;
    /// `begin_submission` reports the loss, not `Busy`.
    #[test]
    fn begin_submission_is_device_lost_when_every_slot_is_in_flight() {
        let env = GpuTestEnv::new("begin_submission_is_device_lost_when_every_slot_is_in_flight");
        let device = GpuDevice::open(DeviceOptions {
            node: env.device().info().render_node,
            census: env.census().clone(),
            validation: Validation::CoreAndSync,
            max_in_flight: NonZeroU32::new(1).expect("1 is not zero"),
            epoch: crate::DeviceEpoch::FIRST,
            timeline_from: koke_resource::retire::GpuPoint::ZERO,
        })
        .expect("a device with one slot");
        let diagnostics = device.diagnostics();
        let fence = device
            .begin_submission()
            .expect("the slot")
            .submit()
            .expect("a submission");
        device.0.lost.set(true);
        let result = device.begin_submission();
        let shown = format!("{result:?}");
        let lost = matches!(result, Err(GpuError::DeviceLost));
        drop(result);
        // The device is not really lost; let the test end normally.
        device.0.lost.set(false);
        assert!(lost, "{shown}");
        assert_eq!(
            fence.wait_blocking(crate::testing::FENCE_WAIT).ok(),
            Some(true)
        );
        drop(fence);
        assert!(device.destroy().is_ok(), "the test holds the only handle");
        assert_eq!(diagnostics.error_count(), 0, "{:?}", diagnostics.messages());
        env.finish();
    }

    /// B1-07 with a free slot: after a device loss `begin_submission` takes no slot (none
    /// is recorded on a lost device, nor retired) and reports the loss.
    #[test]
    fn begin_submission_is_device_lost_with_a_free_slot() {
        let env = GpuTestEnv::new("begin_submission_is_device_lost_with_a_free_slot");
        let device = env.device();
        let pending = || env.census().snapshot().count(census_keys::RETIRE_PENDING);
        let before = pending();
        device.0.lost.set(true);
        let result = device.begin_submission();
        let shown = format!("{result:?}");
        let lost = matches!(result, Err(GpuError::DeviceLost));
        drop(result);
        let after = pending();
        // The device is not really lost; let the test end normally.
        device.0.lost.set(false);
        assert!(lost, "{shown}");
        assert_eq!(after, before, "no slot was taken, so none retires");
        env.finish();
    }

    /// The census counts each live device under `gpu.devices` (ADR-021, ADR-005): the test
    /// environment's device is one, a second raises it to two, and dropping it brings it
    /// back. The recovery checks this count is back to one after a rebuild.
    #[test]
    fn the_census_counts_the_live_devices() {
        let env = GpuTestEnv::new("the_census_counts_the_live_devices");
        let devices = || env.census().snapshot().count(census_keys::DEVICES);
        assert_eq!(devices(), 1, "the environment's device");
        let second = GpuDevice::open(DeviceOptions {
            node: env.device().info().render_node,
            census: env.census().clone(),
            validation: Validation::Off,
            max_in_flight: NonZeroU32::new(1).expect("1 is not zero"),
            epoch: super::DeviceEpoch::new(1),
            timeline_from: env.device().last_submitted(),
        })
        .expect("a second device");
        assert_eq!(second.epoch(), super::DeviceEpoch::new(1));
        assert_eq!(devices(), 2, "both devices are counted");
        assert!(second.destroy().is_ok(), "the test holds the only handle");
        assert_eq!(devices(), 1, "the second device is gone");
        env.finish();
    }

    /// `mark_lost` makes the device report the loss without blocking: `completed` and
    /// `begin_submission` both fail with `DeviceLost`, as a real `VK_ERROR_DEVICE_LOST`
    /// would (ADR-021). The device is not really lost, so the test ends normally.
    #[test]
    fn mark_lost_reports_the_loss_without_blocking() {
        let env = GpuTestEnv::new("mark_lost_reports_the_loss_without_blocking");
        let device = env.device();
        assert!(device.completed().is_ok());
        device.mark_lost();
        assert!(matches!(device.completed(), Err(GpuError::DeviceLost)));
        assert!(matches!(
            device.begin_submission(),
            Err(GpuError::DeviceLost)
        ));
        device.0.lost.set(false);
        env.finish();
    }

    /// `discard_deferred` destroys the garbage waiting for retirement at once after a loss,
    /// without the timeline reaching its points (it never will): the retire-pending count
    /// is back to the baseline (ADR-021).
    #[test]
    fn discard_deferred_destroys_pending_garbage_after_a_loss() {
        let mut env = GpuTestEnv::new("discard_deferred_destroys_pending_garbage_after_a_loss");
        let baseline = env.baseline();
        let pending = || env.census().snapshot().count(census_keys::RETIRE_PENDING);
        let image = env
            .device()
            .create_image(&crate::image::ImageDesc {
                width: 16,
                height: 16,
                format: crate::image::ImageFormat::Rgba8Unorm,
                usage: crate::image::ImageUsage {
                    sampled: true,
                    render_target: false,
                    upload_dst: true,
                    copy_src: false,
                },
                opaque: false,
                category: MemoryCategory::ShmTexture,
                mip_levels: 1,
            })
            .expect("an image");
        drop(image);
        assert_eq!(
            pending(),
            1,
            "the dropped image's garbage waits for retirement"
        );
        env.device().mark_lost();
        let outcome = env.device().discard_deferred(crate::testing::FENCE_WAIT);
        assert!(matches!(outcome, Ok(QuiesceOutcome::Idle)), "{outcome:?}");
        assert_eq!(pending(), 0, "the garbage was destroyed without waiting");
        env.device().0.lost.set(false);
        env.assert_back_to(&baseline);
        env.finish();
    }

    /// Z3: a submit slot created while no query range was free (as after a slot retired
    /// with its range when its semaphore could not be replaced) takes one once a range is
    /// free again, so its later submissions are timed.
    #[test]
    fn a_slot_without_a_query_range_takes_one_once_it_is_free() {
        let env = GpuTestEnv::new("a_slot_without_a_query_range_takes_one_once_it_is_free");
        let device = env.device();
        let timestamps = device
            .0
            .timestamps
            .as_ref()
            .expect("the queue writes timestamps");
        let held: Vec<u32> = std::iter::from_fn(|| timestamps.take_range()).collect();
        let timed = || {
            let mut s = device.begin_submission().expect("a slot");
            s.mark_time(1);
            let fence = s.submit().expect("the submission");
            let reached = device
                .0
                .wait_for_point(fence.point(), crate::testing::FENCE_WAIT);
            assert!(matches!(reached, Ok(true)), "{reached:?}");
            device.submission_times(fence.point())
        };
        assert_eq!(timed(), SubmissionTimes::Unknown, "no range was free");
        for first in held {
            timestamps.free_range(first);
        }
        assert!(
            matches!(timed(), SubmissionTimes::Measured(s) if s.len() == 1),
            "the reused slot took a free range"
        );
        env.finish();
    }
}
