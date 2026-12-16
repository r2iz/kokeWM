// SPDX-License-Identifier: GPL-3.0-or-later
//! Memory categories, census keys and the memory report (ADR-005), device memory blocks
//! from gpu-allocator, and host-visible buffers for staging and readback.

use std::rc::Rc;

use ash::vk;
use gpu_allocator::MemoryLocation;
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme};
use koke_resource::census::{CensusKey, Tracked};

use crate::device::{DeviceShared, Garbage};
use crate::error::GpuError;
use crate::submit_plan::ResourceState;

/// What a piece of GPU memory holds.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum MemoryCategory {
    /// Imported client dmabufs.
    ImportedDmabuf,
    /// Imported render targets (scanout and host buffers).
    ForeignTarget,
    /// Textures of shm buffers.
    ShmTexture,
    /// Textures of the compositor's own images (its cursor and overlays), which live with
    /// its outputs rather than with clients.
    CompositorTexture,
    /// Scene buffers.
    SceneBuffer,
    /// Upload staging buffers.
    Staging,
    /// Upload staging buffers kept idle for later uploads to reuse.
    IdleStaging,
    /// Readback buffers.
    Readback,
    /// Images of the effect cache: captured backdrops and their effect results.
    EffectCache,
    /// Images a capture is encoded into and read back from (ADR-010 decision 12).
    CaptureBuffer,
    /// Layer images of the renderer's generation (a window's surface tree, a composed layer,
    /// an overview thumbnail's mip copy) while lent out (ADR-005 addendum M4, 2).
    Layer,
    /// Snapshot images of the renderer's generation (a closing window's ghost, a grid
    /// crossfade's old contents) while lent out.
    Snapshot,
    /// Pool images given back whose last use has not completed yet.
    PoolReturning,
    /// Pool images kept idle for reuse.
    PoolIdle,
}

impl MemoryCategory {
    const ALL: [MemoryCategory; 14] = [
        MemoryCategory::ImportedDmabuf,
        MemoryCategory::ForeignTarget,
        MemoryCategory::ShmTexture,
        MemoryCategory::CompositorTexture,
        MemoryCategory::SceneBuffer,
        MemoryCategory::Staging,
        MemoryCategory::IdleStaging,
        MemoryCategory::Readback,
        MemoryCategory::EffectCache,
        MemoryCategory::CaptureBuffer,
        MemoryCategory::Layer,
        MemoryCategory::Snapshot,
        MemoryCategory::PoolReturning,
        MemoryCategory::PoolIdle,
    ];

    /// The census key that counts the objects of this category and their bytes.
    pub(crate) fn census_key(self) -> CensusKey {
        match self {
            MemoryCategory::ImportedDmabuf => census_keys::IMAGE_IMPORTED_DMABUF,
            MemoryCategory::ForeignTarget => census_keys::IMAGE_FOREIGN_TARGET,
            MemoryCategory::ShmTexture => census_keys::IMAGE_SHM,
            MemoryCategory::CompositorTexture => census_keys::IMAGE_COMPOSITOR,
            MemoryCategory::SceneBuffer => census_keys::IMAGE_SCENE,
            MemoryCategory::Staging => census_keys::BUFFER_STAGING,
            MemoryCategory::IdleStaging => census_keys::BUFFER_STAGING_IDLE,
            MemoryCategory::Readback => census_keys::BUFFER_READBACK,
            MemoryCategory::EffectCache => census_keys::IMAGE_EFFECT_CACHE,
            MemoryCategory::CaptureBuffer => census_keys::IMAGE_CAPTURE,
            MemoryCategory::Layer => census_keys::IMAGE_LAYER,
            MemoryCategory::Snapshot => census_keys::IMAGE_SNAPSHOT,
            MemoryCategory::PoolReturning => census_keys::IMAGE_POOL_RETURNING,
            MemoryCategory::PoolIdle => census_keys::IMAGE_POOL_IDLE,
        }
    }
}

/// The census keys of koke-gpu. Counts drop when an object is really destroyed, not
/// when its handle is dropped.
pub mod census_keys {
    use koke_resource::census::CensusKey;

    /// Imported client dmabufs (count and bytes).
    pub const IMAGE_IMPORTED_DMABUF: CensusKey = CensusKey::new("gpu.image.imported_dmabuf");
    /// Imported render targets (count and bytes).
    pub const IMAGE_FOREIGN_TARGET: CensusKey = CensusKey::new("gpu.image.foreign_target");
    /// The plane views of imported multi-planar (YCbCr) dmabufs, one per color plane
    /// (count; m5b-plan 4.10).
    pub const IMAGE_PLANE_VIEWS: CensusKey = CensusKey::new("gpu.image.plane_views");
    /// Textures of shm buffers (count and bytes).
    pub const IMAGE_SHM: CensusKey = CensusKey::new("gpu.image.shm");
    /// Textures of the compositor's own images (count and bytes).
    pub const IMAGE_COMPOSITOR: CensusKey = CensusKey::new("gpu.image.compositor");
    /// Scene buffers (count and bytes).
    pub const IMAGE_SCENE: CensusKey = CensusKey::new("gpu.image.scene");
    /// Images of the effect cache (count and bytes).
    pub const IMAGE_EFFECT_CACHE: CensusKey = CensusKey::new("gpu.image.effect_cache");
    /// Images a capture is encoded into and read back from (count and bytes; ADR-010).
    pub const IMAGE_CAPTURE: CensusKey = CensusKey::new("gpu.image.capture");
    /// Layer images lent out by the renderer's pool (count and bytes; ADR-005 addendum M4).
    /// Like the other three keys of the pool, it is device-wide: neither of an output nor of
    /// a client, and zero once the renderer's generation is dropped.
    pub const IMAGE_LAYER: CensusKey = CensusKey::new("gpu.image.layer");
    /// Snapshot images lent out by the renderer's pool (count and bytes).
    pub const IMAGE_SNAPSHOT: CensusKey = CensusKey::new("gpu.image.snapshot");
    /// Pool images given back whose last use is pending (count and bytes).
    pub const IMAGE_POOL_RETURNING: CensusKey = CensusKey::new("gpu.image.pool_returning");
    /// Pool images kept idle for reuse (count and bytes).
    pub const IMAGE_POOL_IDLE: CensusKey = CensusKey::new("gpu.image.pool_idle");
    /// Upload staging buffers (count and bytes).
    pub const BUFFER_STAGING: CensusKey = CensusKey::new("gpu.buffer.staging");
    /// Upload staging buffers kept idle for reuse (count and bytes; m3-plan Z4): a device
    /// keeps a few after their uploads completed, and lets them go when they stay unused.
    pub const BUFFER_STAGING_IDLE: CensusKey = CensusKey::new("gpu.buffer.staging_idle");
    /// Readback buffers (count and bytes).
    pub const BUFFER_READBACK: CensusKey = CensusKey::new("gpu.buffer.readback");
    /// Pipelines.
    pub const PIPELINE: CensusKey = CensusKey::new("gpu.pipeline");
    /// Objects waiting for their point before destruction.
    pub const RETIRE_PENDING: CensusKey = CensusKey::new("gpu.retire_pending");
    /// Submissions in flight.
    pub const SUBMIT_IN_FLIGHT: CensusKey = CensusKey::new("gpu.submit_in_flight");
    /// Timestamp query pools: one per device whose queue writes timestamps (m3-plan Z3). It
    /// belongs to its device, so a device-loss rebuild leaves the new device's only.
    pub const QUERY_POOLS: CensusKey = CensusKey::new("gpu.query_pools");
    /// Open sync_file fds.
    pub const FD_SYNC_FILE: CensusKey = CensusKey::new("fd.sync_file");
    /// Live Vulkan devices (`DeviceShared`). One in steady state; the device-loss recovery
    /// checks it is back to the baseline (1) after a rebuild, so that no old device survives
    /// in a cache or a Smithay surface map (ADR-021, ADR-005).
    pub const DEVICES: CensusKey = CensusKey::new("gpu.devices");
}

/// The budget of one memory heap.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct HeapBudget {
    /// The heap size in bytes.
    pub size: u64,
    /// The budget in bytes (the heap size without `VK_EXT_memory_budget`).
    pub budget: u64,
    /// The usage in bytes.
    pub usage: u64,
    /// True for a device-local heap.
    pub device_local: bool,
}

/// GPU memory use of a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryReport {
    /// (category, count, bytes) of the live objects.
    pub by_category: Vec<(MemoryCategory, u64, u64)>,
    /// Bytes allocated by gpu-allocator.
    pub allocator_allocated: u64,
    /// Bytes reserved by gpu-allocator.
    pub allocator_reserved: u64,
    /// The heaps of the device.
    pub heaps: Vec<HeapBudget>,
}

/// The memory report of a device: the census by category, gpu-allocator's totals and the
/// heap budgets.
pub(crate) fn report(shared: &DeviceShared) -> MemoryReport {
    let census = shared.census.snapshot();
    let by_category = MemoryCategory::ALL
        .iter()
        .map(|&c| {
            (
                c,
                census.count(c.census_key()),
                census.bytes(c.census_key()),
            )
        })
        .collect();
    let allocator = shared.allocator.borrow().generate_report();
    MemoryReport {
        by_category,
        allocator_allocated: allocator.total_allocated_bytes,
        allocator_reserved: allocator.total_capacity_bytes,
        heaps: heaps(shared),
    }
}

fn heaps(shared: &DeviceShared) -> Vec<HeapBudget> {
    let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
    let mut properties = vk::PhysicalDeviceMemoryProperties2::default();
    if shared.memory_budget {
        properties = properties.push_next(&mut budget);
    }
    // SAFETY: a query on the live instance; the pNext chain lives on this frame.
    unsafe {
        shared
            .instance
            .get_physical_device_memory_properties2(shared.physical, &mut properties);
    }
    let memory = properties.memory_properties;
    let count = (memory.memory_heap_count as usize).min(vk::MAX_MEMORY_HEAPS);
    let heaps = memory.memory_heaps[..count].to_vec();
    let has_budget = shared.memory_budget;
    (0..count)
        .map(|i| HeapBudget {
            size: heaps[i].size,
            budget: if has_budget {
                budget.heap_budget[i]
            } else {
                heaps[i].size
            },
            usage: if has_budget { budget.heap_usage[i] } else { 0 },
            device_local: heaps[i].flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL),
        })
        .collect()
}

/// The object that a [`Block`] is bound to.
#[derive(Copy, Clone, Debug)]
pub(crate) enum MemoryUser {
    /// An optimally tiled image; `dedicated` when the driver requires or prefers a
    /// dedicated allocation (VUID-vkBindImageMemory-image-01445).
    Image { image: vk::Image, dedicated: bool },
    /// A host buffer, always dedicated so that host flushes can cover the whole memory.
    Buffer(vk::Buffer),
}

/// Device memory from gpu-allocator, counted in the census by category until freed.
#[derive(Debug)]
pub(crate) struct Block {
    allocation: Allocation,
    counted: Tracked,
}

impl Block {
    /// Allocates memory for `user` at `location` and counts it in `category`.
    pub(crate) fn allocate(
        shared: &DeviceShared,
        requirements: vk::MemoryRequirements,
        location: MemoryLocation,
        user: MemoryUser,
        category: MemoryCategory,
    ) -> Result<Self, GpuError> {
        let (allocation_scheme, linear) = match user {
            MemoryUser::Image {
                image,
                dedicated: true,
            } => (AllocationScheme::DedicatedImage(image), false),
            MemoryUser::Image {
                dedicated: false, ..
            } => (AllocationScheme::GpuAllocatorManaged, false),
            MemoryUser::Buffer(buffer) => (AllocationScheme::DedicatedBuffer(buffer), true),
        };
        let allocation = shared
            .allocator
            .borrow_mut()
            .allocate(&AllocationCreateDesc {
                name: "koke-gpu",
                requirements,
                location,
                linear,
                allocation_scheme,
            })
            .map_err(|e| match e {
                gpu_allocator::AllocationError::OutOfMemory => GpuError::OutOfMemory { category },
                _ => GpuError::Vulkan {
                    op: "gpu-allocator allocate",
                    code: vk::Result::ERROR_UNKNOWN.as_raw(),
                },
            })?;
        let counted = shared
            .census
            .track_bytes(category.census_key(), allocation.size());
        Ok(Self {
            allocation,
            counted,
        })
    }

    pub(crate) fn memory(&self) -> vk::DeviceMemory {
        // SAFETY: the allocation is live until `free`, and the caller binds or maps the
        // memory only while it owns the block.
        unsafe { self.allocation.memory() }
    }

    pub(crate) fn offset(&self) -> u64 {
        self.allocation.offset()
    }

    /// Counts the block in `category` from now on instead; no census snapshot sees it in
    /// both categories (C1-05).
    pub(crate) fn count_as(&mut self, category: MemoryCategory) {
        self.counted.move_to(category.census_key());
    }

    /// Returns the memory to gpu-allocator. Only once no submission uses it any more.
    pub(crate) fn free(self, shared: &DeviceShared) {
        if let Err(e) = shared.allocator.borrow_mut().free(self.allocation) {
            tracing::error!("gpu-allocator could not free a block: {e}");
        }
    }
}

/// What a host buffer is for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum HostAccess {
    /// Written by the host, read by copies (CpuToGpu).
    Staging,
    /// Written by copies, read by the host (GpuToCpu, host-cached if possible).
    Readback,
    /// Written by the host for one copy, and freed after it rather than kept for reuse: the
    /// fills of YCbCr dmabufs (`Submission::fill_planes`), whose sizes are not the uploads',
    /// so that the idle staging buffers stay what the uploads left (CpuToGpu).
    OneShot,
}

/// A dedicated host-visible buffer. Its destruction is deferred until the last submission
/// that used it has completed; a staging buffer goes to its device's idle staging buffers
/// instead, for a later upload to reuse once that submission has completed.
#[derive(Clone, Debug)]
pub(crate) struct HostBuffer(Rc<HostBufferInner>);

#[derive(Debug)]
struct HostBufferInner {
    shared: Rc<DeviceShared>,
    buffer: vk::Buffer,
    block: Option<Block>,
    /// The bytes in use.
    len: usize,
    /// The bytes the buffer holds.
    capacity: usize,
    access: HostAccess,
    state: Rc<ResourceState>,
}

/// An idle staging buffer and its memory, which its device keeps for reuse.
#[derive(Debug)]
pub(crate) struct IdleBuffer {
    buffer: vk::Buffer,
    block: Block,
}

impl IdleBuffer {
    /// The Vulkan handles, to destroy once the buffer's last use has completed.
    pub(crate) fn into_garbage(self) -> Garbage {
        Garbage::Buffer {
            buffer: self.buffer,
            block: self.block,
        }
    }
}

impl HostBuffer {
    /// A staging buffer of `len` bytes: an idle one of the device that suits `len`
    /// ([`DeviceShared::take_idle_staging`]), or a new one.
    pub(crate) fn staging(shared: &Rc<DeviceShared>, len: usize) -> Result<Self, GpuError> {
        let Some((idle, capacity)) = shared.take_idle_staging(len) else {
            return Self::new(shared, len, HostAccess::Staging);
        };
        let IdleBuffer { buffer, mut block } = idle;
        block.count_as(MemoryCategory::Staging);
        Ok(Self(Rc::new(HostBufferInner {
            shared: Rc::clone(shared),
            buffer,
            block: Some(block),
            len,
            capacity,
            access: HostAccess::Staging,
            state: Rc::default(),
        })))
    }

    /// A new buffer of `len` bytes for `access`.
    pub(crate) fn new(
        shared: &Rc<DeviceShared>,
        len: usize,
        access: HostAccess,
    ) -> Result<Self, GpuError> {
        let (usage, location, category) = match access {
            HostAccess::Staging | HostAccess::OneShot => (
                vk::BufferUsageFlags::TRANSFER_SRC,
                MemoryLocation::CpuToGpu,
                MemoryCategory::Staging,
            ),
            HostAccess::Readback => (
                vk::BufferUsageFlags::TRANSFER_DST,
                MemoryLocation::GpuToCpu,
                MemoryCategory::Readback,
            ),
        };
        let device = &shared.device;
        // SAFETY: plain creation on a live device; the create info lives on this frame.
        let buffer = unsafe {
            device.create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(len.max(1) as u64)
                    .usage(usage),
                None,
            )
        }
        .map_err(|e| shared.allocation_error("vkCreateBuffer", e, category))?;
        // SAFETY: the buffer was just created on this device.
        let requirements = unsafe { device.get_buffer_memory_requirements(buffer) };
        let user = MemoryUser::Buffer(buffer);
        let block = match Block::allocate(shared, requirements, location, user, category) {
            Ok(block) => block,
            Err(e) => {
                // SAFETY: the buffer was never used.
                unsafe { device.destroy_buffer(buffer, None) };
                return Err(e);
            }
        };
        // SAFETY: the memory is new, meets the buffer's requirements and is bound once.
        if let Err(e) = unsafe { device.bind_buffer_memory(buffer, block.memory(), block.offset()) }
        {
            block.free(shared);
            // SAFETY: the buffer was never used.
            unsafe { device.destroy_buffer(buffer, None) };
            return Err(shared.allocation_error("vkBindBufferMemory", e, category));
        }
        Ok(Self(Rc::new(HostBufferInner {
            shared: Rc::clone(shared),
            buffer,
            block: Some(block),
            len,
            capacity: len,
            access,
            state: Rc::default(),
        })))
    }

    pub(crate) fn handle(&self) -> vk::Buffer {
        self.0.buffer
    }

    pub(crate) fn state(&self) -> &Rc<ResourceState> {
        &self.0.state
    }

    /// The mapped bytes for the host to write. Only before the buffer is submitted.
    pub(crate) fn write(&mut self) -> &mut [u8] {
        let inner =
            Rc::get_mut(&mut self.0).expect("a staging buffer is written before it is shared");
        let len = inner.len;
        let block = inner.block.as_mut().expect("a live block");
        let mapped = block
            .allocation
            .mapped_slice_mut()
            .expect("host-visible memory is mapped");
        &mut mapped[..len]
    }

    /// The bytes written by the device once the last submission that used the buffer has
    /// completed; `None` before, or if it was never submitted.
    pub(crate) fn read_completed(&self) -> Option<&[u8]> {
        let point = self.0.state.last_use();
        let completed = self.0.shared.completed().ok()?;
        if point == koke_resource::retire::GpuPoint::ZERO || completed < point {
            return None;
        }
        self.read().ok()
    }

    /// Makes host writes visible to the device (a flush for non-coherent memory).
    pub(crate) fn flush(&self) -> Result<(), GpuError> {
        self.sync_host(true)
    }

    /// The bytes written by the device, after invalidating non-coherent memory. Only after
    /// the submission that wrote them has completed.
    fn read(&self) -> Result<&[u8], GpuError> {
        self.sync_host(false)?;
        let block = self.0.block.as_ref().expect("a live block");
        let mapped = block
            .allocation
            .mapped_slice()
            .expect("host-visible memory is mapped");
        Ok(&mapped[..self.0.len])
    }

    fn sync_host(&self, flush: bool) -> Result<(), GpuError> {
        let block = self.0.block.as_ref().expect("a live block");
        if block
            .allocation
            .memory_properties()
            .contains(vk::MemoryPropertyFlags::HOST_COHERENT)
        {
            return Ok(());
        }
        // A dedicated allocation starts at offset 0, so WHOLE_SIZE covers it and meets the
        // nonCoherentAtomSize alignment.
        let range = [vk::MappedMemoryRange::default()
            .memory(block.memory())
            .offset(0)
            .size(vk::WHOLE_SIZE)];
        let shared = &self.0.shared;
        let device = &shared.device;
        let result = if flush {
            // SAFETY: the memory is mapped and dedicated to this buffer.
            unsafe { device.flush_mapped_memory_ranges(&range) }
        } else {
            // SAFETY: as above.
            unsafe { device.invalidate_mapped_memory_ranges(&range) }
        };
        result.map_err(|e| {
            let op = if flush {
                "vkFlushMappedMemoryRanges"
            } else {
                "vkInvalidateMappedMemoryRanges"
            };
            shared.error(op, e)
        })
    }
}

impl Drop for HostBufferInner {
    fn drop(&mut self) {
        self.shared.assert_owner_thread();
        let Some(mut block) = self.block.take() else {
            return;
        };
        let last_use = self.state.last_use();
        if self.access == HostAccess::Staging && !self.shared.is_lost() {
            block.count_as(MemoryCategory::IdleStaging);
            let idle = IdleBuffer {
                buffer: self.buffer,
                block,
            };
            self.shared
                .give_back_idle_staging(idle, self.capacity, last_use);
            return;
        }
        self.shared.defer(
            last_use,
            Garbage::Buffer {
                buffer: self.buffer,
                block,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::{MemoryCategory, census_keys};

    #[test]
    fn every_category_is_reported_under_its_own_key() {
        let keys: HashSet<_> = MemoryCategory::ALL.iter().map(|c| c.census_key()).collect();
        assert_eq!(keys.len(), MemoryCategory::ALL.len());
    }

    /// The compositor's own textures (its cursor and overlays) are counted apart from the
    /// clients' shm textures: they live with the outputs, not with the clients.
    #[test]
    fn compositor_textures_have_their_own_census_key() {
        assert!(MemoryCategory::ALL.contains(&MemoryCategory::CompositorTexture));
        assert_eq!(
            MemoryCategory::CompositorTexture.census_key(),
            census_keys::IMAGE_COMPOSITOR
        );
        assert_eq!(census_keys::IMAGE_COMPOSITOR.name(), "gpu.image.compositor");
        assert_ne!(census_keys::IMAGE_COMPOSITOR, census_keys::IMAGE_SHM);
    }

    /// ADR-005 addendum M4, 2: the images of the renderer's generation (layers, snapshots,
    /// and the pool's idle and returning ones) have device-wide keys of their own.
    #[test]
    fn generation_images_have_their_own_census_keys() {
        for (category, key, name) in [
            (
                MemoryCategory::Layer,
                census_keys::IMAGE_LAYER,
                "gpu.image.layer",
            ),
            (
                MemoryCategory::Snapshot,
                census_keys::IMAGE_SNAPSHOT,
                "gpu.image.snapshot",
            ),
            (
                MemoryCategory::PoolReturning,
                census_keys::IMAGE_POOL_RETURNING,
                "gpu.image.pool_returning",
            ),
            (
                MemoryCategory::PoolIdle,
                census_keys::IMAGE_POOL_IDLE,
                "gpu.image.pool_idle",
            ),
        ] {
            assert!(MemoryCategory::ALL.contains(&category), "{name}");
            assert_eq!(category.census_key(), key, "{name}");
            assert_eq!(key.name(), name);
        }
    }

    #[test]
    fn effect_cache_has_its_own_census_key() {
        assert!(MemoryCategory::ALL.contains(&MemoryCategory::EffectCache));
        assert_eq!(
            MemoryCategory::EffectCache.census_key(),
            census_keys::IMAGE_EFFECT_CACHE
        );
        assert_eq!(
            census_keys::IMAGE_EFFECT_CACHE.name(),
            "gpu.image.effect_cache"
        );
    }
}
