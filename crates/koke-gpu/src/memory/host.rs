// SPDX-License-Identifier: GPL-3.0-or-later
//! Host-visible buffers for uploads and readbacks, mapped for as long as they live.
//!
//! | Size | Memory | When its last use has completed |
//! |---|---|---|
//! | up to a quarter of a slab | a range of the device's slab for uploads or for readbacks, which its first use makes | the range is free again; an upload's may stay idle for the next upload first |
//! | larger, or no free range | a buffer with an allocation of its own | it stays idle for the next use of a similar size |
//!
//! What stays idle, and for how long, is [`StagingPool`](crate::staging_pool::StagingPool)'s.
//! The census counts each buffer by its own bytes; what a slab holds besides is in
//! gpu-allocator's totals only, as the blocks its images share are.

use std::cell::{OnceCell, RefCell};
use std::ops::Range;
use std::ptr::NonNull;
use std::rc::Rc;

use ash::vk;
use gpu_allocator::MemoryLocation;
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme};
use koke_resource::census::Tracked;
use koke_resource::retire::GpuPoint;

use super::{MemoryCategory, allocate};
use crate::device::{DeviceShared, Garbage};
use crate::error::GpuError;
use crate::ranges::FreeRanges;
use crate::staging_pool::Idle;
use crate::submit_plan::ResourceState;

/// The bytes of the slab that uploads share: room for several frames of damage and text.
const UPLOAD_SLAB_BYTES: u64 = 16 << 20;
/// The bytes of the slab that readbacks share.
const READBACK_SLAB_BYTES: u64 = 8 << 20;
/// The least granule of a slab: a cache line, so that no two buffers share one.
const MIN_GRANULE: u64 = 64;

/// What a host buffer is for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum HostAccess {
    /// Written by the host, read by copies.
    Staging,
    /// Written by copies, read by the host (host-cached if possible).
    Readback,
    /// Written by the host for one copy, and freed after it rather than kept for reuse: the
    /// fills of YCbCr dmabufs (`Submission::fill_planes`), whose sizes are not the uploads',
    /// so that the idle staging buffers stay what the uploads left.
    OneShot,
}

impl HostAccess {
    fn usage(self) -> vk::BufferUsageFlags {
        match self {
            HostAccess::Staging | HostAccess::OneShot => vk::BufferUsageFlags::TRANSFER_SRC,
            HostAccess::Readback => vk::BufferUsageFlags::TRANSFER_DST,
        }
    }

    fn category(self) -> MemoryCategory {
        match self {
            HostAccess::Staging | HostAccess::OneShot => MemoryCategory::Staging,
            HostAccess::Readback => MemoryCategory::Readback,
        }
    }
}

/// Mapped memory of a host buffer.
#[derive(Debug)]
pub(crate) struct HostMemory {
    buffer: vk::Buffer,
    /// Where it begins in `buffer`.
    offset: u64,
    capacity: usize,
    /// Its first byte.
    mapped: NonNull<u8>,
    memory: vk::DeviceMemory,
    coherent: bool,
    counted: Tracked,
    origin: Origin,
}

/// Where a [`HostMemory`] goes back to.
#[derive(Debug)]
enum Origin {
    /// The slab of this access.
    Slab(HostAccess),
    /// Nowhere: the buffer and the allocation are its own.
    Own(Allocation),
}

impl HostMemory {
    /// A free range of the slab for `access`, or else a buffer of its own, of `len` bytes.
    fn new(shared: &DeviceShared, access: HostAccess, len: usize) -> Result<Self, GpuError> {
        if let Some(range) = shared.host_slabs.range(shared, access, len) {
            return Ok(range);
        }
        let category = access.category();
        let (buffer, allocation) = create_buffer(shared, access, len as u64)?;
        Ok(Self {
            buffer,
            offset: 0,
            capacity: len,
            mapped: mapped(&allocation),
            // SAFETY: the memory is used only while this holds the allocation.
            memory: unsafe { allocation.memory() },
            coherent: is_coherent(&allocation),
            counted: shared
                .census
                .track_bytes(category.census_key(), allocation.size()),
            origin: Origin::Own(allocation),
        })
    }

    /// Counts it in `category` from now on instead.
    fn count_as(&mut self, category: MemoryCategory) {
        self.counted.move_to(category.census_key());
    }

    /// The part of its memory that a flush or an invalidation names: all of an allocation of
    /// its own, or its range of a slab, whose granules are whole non-coherent atoms.
    fn mapped_range(&self) -> vk::MappedMemoryRange<'static> {
        let (offset, size) = match self.origin {
            Origin::Own(_) => (0, vk::WHOLE_SIZE),
            Origin::Slab(_) => (self.offset, self.capacity as u64),
        };
        vk::MappedMemoryRange::default()
            .memory(self.memory)
            .offset(offset)
            .size(size)
    }

    /// Gives the memory back. Only once no submission uses it any more.
    pub(crate) fn free(self, shared: &DeviceShared) {
        match self.origin {
            Origin::Slab(access) => {
                let range = self.offset..self.offset + self.capacity as u64;
                shared.host_slabs.give_back(access, range);
            }
            Origin::Own(allocation) => destroy_buffer(shared, self.buffer, allocation),
        }
    }
}

/// A buffer whose ranges are the memory of the small host buffers.
#[derive(Debug)]
struct HostSlab {
    buffer: vk::Buffer,
    allocation: Allocation,
    mapped: NonNull<u8>,
    memory: vk::DeviceMemory,
    coherent: bool,
    /// The longest buffer it holds.
    longest: usize,
    free: RefCell<FreeRanges>,
}

impl HostSlab {
    fn new(shared: &DeviceShared, access: HostAccess, bytes: u64) -> Result<Self, GpuError> {
        let (buffer, allocation) = create_buffer(shared, access, bytes)?;
        // SAFETY: a query on the live instance.
        let properties = unsafe {
            shared
                .instance
                .get_physical_device_properties(shared.physical)
        };
        Ok(Self {
            buffer,
            mapped: mapped(&allocation),
            // SAFETY: the memory is used only while the slab holds the allocation.
            memory: unsafe { allocation.memory() },
            coherent: is_coherent(&allocation),
            allocation,
            longest: usize::try_from(bytes / 4).unwrap_or(usize::MAX),
            free: RefCell::new(FreeRanges::new(bytes, granule(&properties.limits))),
        })
    }
}

/// The slabs of a device, each made by its first use. If one cannot be made, the device goes
/// on without it.
#[derive(Debug, Default)]
pub(crate) struct HostSlabs {
    uploads: OnceCell<Option<HostSlab>>,
    readbacks: OnceCell<Option<HostSlab>>,
}

impl HostSlabs {
    fn cell(&self, access: HostAccess) -> &OnceCell<Option<HostSlab>> {
        match access {
            HostAccess::Staging | HostAccess::OneShot => &self.uploads,
            HostAccess::Readback => &self.readbacks,
        }
    }

    /// Memory of `len` bytes in the slab for `access`; `None` if it is too long for the slab,
    /// or the slab is full or could not be made.
    fn range(&self, shared: &DeviceShared, access: HostAccess, len: usize) -> Option<HostMemory> {
        let bytes = match access {
            HostAccess::Staging | HostAccess::OneShot => UPLOAD_SLAB_BYTES,
            HostAccess::Readback => READBACK_SLAB_BYTES,
        };
        let slab = self.cell(access).get_or_init(|| {
            HostSlab::new(shared, access, bytes)
                .inspect_err(|e| {
                    tracing::warn!("no slab for {access:?} buffers, each allocates its own: {e}");
                })
                .ok()
        });
        let slab = slab.as_ref().filter(|slab| len <= slab.longest)?;
        let range = slab.free.borrow_mut().take(len as u64)?;
        let bytes = range.end - range.start;
        let start = usize::try_from(range.start).ok()?;
        Some(HostMemory {
            buffer: slab.buffer,
            offset: range.start,
            capacity: usize::try_from(bytes).ok()?,
            // SAFETY: the range lies inside the slab's one mapping.
            mapped: unsafe { slab.mapped.add(start) },
            memory: slab.memory,
            coherent: slab.coherent,
            counted: shared
                .census
                .track_bytes(access.category().census_key(), bytes),
            origin: Origin::Slab(access),
        })
    }

    fn give_back(&self, access: HostAccess, range: Range<u64>) {
        if let Some(Some(slab)) = self.cell(access).get() {
            slab.free.borrow_mut().give_back(range);
        }
    }

    /// Destroys the slabs. Only once the device is idle and every range was given back.
    pub(crate) fn destroy(self, shared: &DeviceShared) {
        for slab in [self.uploads, self.readbacks] {
            if let Some(Some(slab)) = slab.into_inner() {
                destroy_buffer(shared, slab.buffer, slab.allocation);
            }
        }
    }
}

/// Where the bytes of a host buffer are for copies and barriers. The buffer may hold others'
/// bytes too, so every use of `buffer` starts from `offset`.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Placement {
    pub(crate) buffer: vk::Buffer,
    pub(crate) offset: u64,
    pub(crate) len: u64,
}

/// A host-visible buffer. Its memory is reused or freed only once the last submission that
/// used it has completed.
#[derive(Clone, Debug)]
pub(crate) struct HostBuffer(Rc<HostBufferInner>);

#[derive(Debug)]
struct HostBufferInner {
    shared: Rc<DeviceShared>,
    /// `None` once dropped.
    memory: Option<HostMemory>,
    /// The bytes in use.
    len: usize,
    access: HostAccess,
    state: Rc<ResourceState>,
}

impl HostBufferInner {
    fn memory(&self) -> &HostMemory {
        self.memory
            .as_ref()
            .expect("a live host buffer has its memory")
    }
}

impl HostBuffer {
    /// A buffer of `len` bytes for `access`: an idle one of the device that suits `len`
    /// ([`DeviceShared::take_idle`]), or new memory. It holds whatever an earlier use left
    /// there.
    pub(crate) fn new(
        shared: &Rc<DeviceShared>,
        len: usize,
        access: HostAccess,
    ) -> Result<Self, GpuError> {
        let memory = match shared.take_idle(access, len) {
            Some(mut idle) => {
                idle.count_as(access.category());
                idle
            }
            None => HostMemory::new(shared, access, len)?,
        };
        Ok(Self(Rc::new(HostBufferInner {
            shared: Rc::clone(shared),
            memory: Some(memory),
            len,
            access,
            state: Rc::default(),
        })))
    }

    pub(crate) fn placement(&self) -> Placement {
        let memory = self.0.memory();
        Placement {
            buffer: memory.buffer,
            offset: memory.offset,
            len: self.0.len as u64,
        }
    }

    pub(crate) fn state(&self) -> &Rc<ResourceState> {
        &self.0.state
    }

    /// The mapped bytes for the host to write. Only before the buffer is submitted.
    pub(crate) fn write(&mut self) -> &mut [u8] {
        let inner =
            Rc::get_mut(&mut self.0).expect("a staging buffer is written before it is shared");
        let bytes = inner.memory().mapped;
        // SAFETY: the memory stays mapped while the buffer holds it, and no other buffer has
        // any of it; this is the buffer's only handle, borrowed for as long as the slice, and
        // no submission uses it yet.
        unsafe { std::slice::from_raw_parts_mut(bytes.as_ptr(), inner.len) }
    }

    /// The bytes written by the device once the last submission that used the buffer has
    /// completed; `None` before, or if it was never submitted.
    pub(crate) fn read_completed(&self) -> Option<&[u8]> {
        let point = self.0.state.last_use();
        let completed = self.0.shared.completed().ok()?;
        if point == GpuPoint::ZERO || completed < point {
            return None;
        }
        self.sync_host(false).ok()?;
        let bytes = self.0.memory().mapped;
        // SAFETY: the memory stays mapped while the buffer holds it, and no other buffer has
        // any of it; the device has finished with it (above), and a buffer that was submitted
        // is not written again (`write` is for one that is not shared yet).
        Some(unsafe { std::slice::from_raw_parts(bytes.as_ptr(), self.0.len) })
    }

    /// Makes host writes visible to the device (a flush for non-coherent memory).
    pub(crate) fn flush(&self) -> Result<(), GpuError> {
        self.sync_host(true)
    }

    /// For non-coherent memory, a flush of the host's writes, or an invalidation before the
    /// host reads.
    fn sync_host(&self, flush: bool) -> Result<(), GpuError> {
        let memory = self.0.memory();
        if memory.coherent {
            return Ok(());
        }
        let range = [memory.mapped_range()];
        let shared = &self.0.shared;
        let device = &shared.device;
        let result = if flush {
            // SAFETY: the memory is mapped, and the range is this buffer's own, in whole
            // non-coherent atoms.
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
        let Some(mut memory) = self.memory.take() else {
            return;
        };
        let last_use = self.state.last_use();
        let cheap = matches!(memory.origin, Origin::Slab(_));
        let reusable = match self.access {
            HostAccess::Staging => true,
            HostAccess::Readback => !cheap,
            HostAccess::OneShot => false,
        };
        if !reusable || self.shared.is_lost() {
            self.shared.defer(last_use, Garbage::Host(memory));
            return;
        }
        memory.count_as(MemoryCategory::IdleStaging);
        self.shared.give_back_idle(Idle {
            capacity: memory.capacity,
            item: memory,
            kind: self.access,
            free_at: last_use,
            cheap,
        });
    }
}

/// The granule of a slab on a device of `limits`: a range in whole granules is a valid
/// flush and invalidation of its own, and starts where the device copies best. Each limit is
/// a power of two, so the largest is a multiple of the others.
fn granule(limits: &vk::PhysicalDeviceLimits) -> u64 {
    limits
        .non_coherent_atom_size
        .max(limits.optimal_buffer_copy_offset_alignment)
        .max(MIN_GRANULE)
}

/// The memory types for a readback buffer among those `allowed` names (`memoryTypeBits`),
/// best first: host-cached and coherent, host-cached, then coherent alone, which the host
/// reads uncached. gpu-allocator goes from the first to the last at once (its `GpuToCpu`
/// takes no type without `HOST_COHERENT`), so the choice is made here.
fn readback_types(properties: &vk::PhysicalDeviceMemoryProperties, allowed: u32) -> Vec<u32> {
    use vk::MemoryPropertyFlags as Flags;
    let unusable = Flags::PROTECTED
        | Flags::LAZILY_ALLOCATED
        | Flags::DEVICE_COHERENT_AMD
        | Flags::DEVICE_UNCACHED_AMD;
    let rank = |flags: Flags| match flags {
        f if !f.contains(Flags::HOST_VISIBLE) || f.intersects(unusable) => None,
        f if f.contains(Flags::HOST_CACHED | Flags::HOST_COHERENT) => Some(0),
        f if f.contains(Flags::HOST_CACHED) => Some(1),
        f if f.contains(Flags::HOST_COHERENT) => Some(2),
        _ => None,
    };
    let count = properties
        .memory_type_count
        .min(vk::MAX_MEMORY_TYPES as u32);
    let mut types: Vec<(u32, u32)> = (0..count)
        .filter(|i| allowed & (1 << i) != 0)
        .filter_map(|i| Some((rank(properties.memory_types[i as usize].property_flags)?, i)))
        .collect();
    types.sort_unstable();
    types.into_iter().map(|(_, i)| i).collect()
}

/// A new buffer of `len` bytes for `access` with an allocation of its own, mapped.
fn create_buffer(
    shared: &DeviceShared,
    access: HostAccess,
    len: u64,
) -> Result<(vk::Buffer, Allocation), GpuError> {
    let category = access.category();
    let device = &shared.device;
    // SAFETY: plain creation on a live device; the create info lives on this frame.
    let buffer = unsafe {
        device.create_buffer(
            &vk::BufferCreateInfo::default()
                .size(len.max(1))
                .usage(access.usage()),
            None,
        )
    }
    .map_err(|e| shared.allocation_error("vkCreateBuffer", e, category))?;
    // SAFETY: the buffer was just created on this device.
    let requirements = unsafe { device.get_buffer_memory_requirements(buffer) };
    let allocation = match allocate_for(shared, access, buffer, requirements) {
        Ok(allocation) => allocation,
        Err(e) => {
            // SAFETY: the buffer was never used.
            unsafe { device.destroy_buffer(buffer, None) };
            return Err(e);
        }
    };
    // SAFETY: the allocation outlives this use of its memory.
    let memory = unsafe { allocation.memory() };
    // SAFETY: the memory is new, meets the buffer's requirements and is bound once.
    if let Err(e) = unsafe { device.bind_buffer_memory(buffer, memory, allocation.offset()) } {
        destroy_buffer(shared, buffer, allocation);
        return Err(shared.allocation_error("vkBindBufferMemory", e, category));
    }
    Ok((buffer, allocation))
}

/// Host-visible memory for `buffer`, dedicated to it, so that it starts at offset 0.
fn allocate_for(
    shared: &DeviceShared,
    access: HostAccess,
    buffer: vk::Buffer,
    requirements: vk::MemoryRequirements,
) -> Result<Allocation, GpuError> {
    let category = access.category();
    let desc = |location, memory_type_bits| AllocationCreateDesc {
        name: "koke-gpu",
        requirements: vk::MemoryRequirements {
            memory_type_bits,
            ..requirements
        },
        location,
        linear: true,
        allocation_scheme: AllocationScheme::DedicatedBuffer(buffer),
    };
    let any = requirements.memory_type_bits;
    if access != HostAccess::Readback {
        return allocate(shared, &desc(MemoryLocation::CpuToGpu, any), category);
    }
    // SAFETY: a query on the live instance.
    let properties = unsafe {
        shared
            .instance
            .get_physical_device_memory_properties(shared.physical)
    };
    let mut full = GpuError::OutOfMemory { category };
    for index in readback_types(&properties, any) {
        match allocate(shared, &desc(MemoryLocation::Unknown, 1 << index), category) {
            Err(e @ GpuError::OutOfMemory { .. }) => full = e,
            done => return done,
        }
    }
    Err(full)
}

/// The first byte of host-visible memory, which gpu-allocator keeps mapped.
fn mapped(allocation: &Allocation) -> NonNull<u8> {
    allocation
        .mapped_ptr()
        .expect("host-visible memory is mapped")
        .cast()
}

fn is_coherent(allocation: &Allocation) -> bool {
    allocation
        .memory_properties()
        .contains(vk::MemoryPropertyFlags::HOST_COHERENT)
}

/// Destroys a buffer of [`create_buffer`]. Only once no submission uses it any more.
fn destroy_buffer(shared: &DeviceShared, buffer: vk::Buffer, allocation: Allocation) {
    // SAFETY: no submission uses the buffer any more.
    unsafe { shared.device.destroy_buffer(buffer, None) };
    super::free(shared, allocation);
}

#[cfg(test)]
mod tests {
    use ash::vk;
    use vk::MemoryPropertyFlags as Flags;

    use super::{granule, readback_types};

    const VISIBLE: Flags = Flags::HOST_VISIBLE;
    const COHERENT: Flags = Flags::HOST_COHERENT;
    const CACHED: Flags = Flags::HOST_CACHED;

    fn properties(types: &[Flags]) -> vk::PhysicalDeviceMemoryProperties {
        let mut properties = vk::PhysicalDeviceMemoryProperties {
            memory_type_count: types.len() as u32,
            ..Default::default()
        };
        for (slot, flags) in properties.memory_types.iter_mut().zip(types) {
            slot.property_flags = *flags;
        }
        properties
    }

    #[test]
    fn a_readback_prefers_cached_memory_coherent_first() {
        let types = properties(&[
            Flags::DEVICE_LOCAL,
            Flags::DEVICE_LOCAL | VISIBLE | COHERENT,
            VISIBLE | COHERENT,
            VISIBLE | CACHED,
            VISIBLE | COHERENT | CACHED,
        ]);
        assert_eq!(readback_types(&types, u32::MAX), [4, 3, 1, 2]);
        assert_eq!(
            readback_types(&types, 0b01111),
            [3, 1, 2],
            "cached memory that is not coherent before uncached memory"
        );
        assert_eq!(readback_types(&types, 0b00111), [1, 2]);
        assert_eq!(readback_types(&types, 0b00001), [], "not host-visible");
    }

    /// The Arc A770's types: the host-cached one is coherent, as gpu-allocator wants it.
    #[test]
    fn the_a770_reads_back_from_its_cached_coherent_type() {
        let types = properties(&[
            Flags::DEVICE_LOCAL,
            VISIBLE | COHERENT | CACHED,
            Flags::DEVICE_LOCAL | VISIBLE | COHERENT,
        ]);
        assert_eq!(readback_types(&types, 0b111), [1, 2]);
    }

    #[test]
    fn a_readback_takes_no_memory_that_needs_a_feature() {
        let types = properties(&[
            VISIBLE | COHERENT | CACHED | Flags::PROTECTED,
            VISIBLE | COHERENT | CACHED | Flags::DEVICE_COHERENT_AMD,
            VISIBLE | COHERENT | Flags::DEVICE_COHERENT_AMD | Flags::DEVICE_UNCACHED_AMD,
            VISIBLE | COHERENT,
        ]);
        assert_eq!(readback_types(&types, u32::MAX), [3]);
    }

    /// Types past the count are not the device's, whatever `memoryTypeBits` says.
    #[test]
    fn a_readback_takes_only_types_the_device_has() {
        let mut types = properties(&[VISIBLE | COHERENT, VISIBLE | COHERENT | CACHED]);
        types.memory_type_count = 1;
        assert_eq!(readback_types(&types, u32::MAX), [0]);
    }

    #[test]
    fn a_granule_holds_whole_atoms_and_aligned_copies() {
        let limits = |atom, copy| vk::PhysicalDeviceLimits {
            non_coherent_atom_size: atom,
            optimal_buffer_copy_offset_alignment: copy,
            ..Default::default()
        };
        assert_eq!(granule(&limits(64, 128)), 128);
        assert_eq!(granule(&limits(256, 4)), 256);
        assert_eq!(granule(&limits(1, 1)), 64);
    }
}
