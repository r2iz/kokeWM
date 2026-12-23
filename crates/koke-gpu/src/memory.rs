// SPDX-License-Identifier: GPL-3.0-or-later
//! Memory categories, census keys and the memory report (ADR-005), device memory blocks
//! from gpu-allocator, and host-visible buffers for staging and readback ([`host`]).

use ash::vk;
use gpu_allocator::MemoryLocation;
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme};
use koke_resource::census::{CensusKey, Tracked};

use crate::device::DeviceShared;
use crate::error::GpuError;

mod host;

pub(crate) use host::{HostAccess, HostBuffer, HostMemory, HostSlabs, Placement};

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
    /// Staging buffers, and readback buffers with an allocation of their own, kept idle for
    /// reuse.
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
    /// Host buffers kept idle for reuse (count and bytes; m3-plan Z4): staging buffers, and
    /// the readback buffers too large to be cheap to make again. A device keeps a few after
    /// their last use completed, and lets them go when they stay unused.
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

/// Memory of `desc` for `category`.
fn allocate(
    shared: &DeviceShared,
    desc: &AllocationCreateDesc<'_>,
    category: MemoryCategory,
) -> Result<Allocation, GpuError> {
    let allocated = shared.allocator.borrow_mut().allocate(desc);
    allocated.map_err(|e| match e {
        gpu_allocator::AllocationError::OutOfMemory => GpuError::OutOfMemory { category },
        _ => GpuError::Vulkan {
            op: "gpu-allocator allocate",
            code: vk::Result::ERROR_UNKNOWN.as_raw(),
        },
    })
}

/// Returns `allocation` to gpu-allocator. Only once no submission uses it any more.
fn free(shared: &DeviceShared, allocation: Allocation) {
    if let Err(e) = shared.allocator.borrow_mut().free(allocation) {
        tracing::error!("gpu-allocator could not free a block: {e}");
    }
}

/// Device memory of an image from gpu-allocator, counted in the census by category until
/// freed.
#[derive(Debug)]
pub(crate) struct Block {
    allocation: Allocation,
    counted: Tracked,
}

impl Block {
    /// Allocates device-local memory for the optimally tiled `image` and counts it in
    /// `category`; `dedicated` when the driver requires or prefers a dedicated allocation
    /// (VUID-vkBindImageMemory-image-01445).
    pub(crate) fn allocate(
        shared: &DeviceShared,
        requirements: vk::MemoryRequirements,
        image: vk::Image,
        dedicated: bool,
        category: MemoryCategory,
    ) -> Result<Self, GpuError> {
        let desc = AllocationCreateDesc {
            name: "koke-gpu",
            requirements,
            location: MemoryLocation::GpuOnly,
            linear: false,
            allocation_scheme: if dedicated {
                AllocationScheme::DedicatedImage(image)
            } else {
                AllocationScheme::GpuAllocatorManaged
            },
        };
        let allocation = allocate(shared, &desc, category)?;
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
        free(shared, self.allocation);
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
