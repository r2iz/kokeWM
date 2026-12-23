// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-slot resettable Vulkan descriptor pools and per-submission descriptor set cache.
//!
//! Replaces `VK_KHR_push_descriptor` on the hot draw path: on discrete Intel Arc GPUs
//! (anv), `anv_push_descriptor_set_init` copies the previous push descriptor set out of
//! write-combined VRAM over PCIe. Writing regular descriptor sets from a per-slot pool
//! and caching them by `[Option<(vk::ImageView, Filter)>; SAMPLER_BINDINGS]` avoids all
//! WC readbacks, skips redundant binds, and resets in O(1) when the slot is reclaimed.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use ash::vk;

use super::DeviceShared;
use crate::error::GpuError;
use crate::spirv_iface::SAMPLER_BINDINGS;
use crate::submit::Filter;

const INITIAL_POOL_SETS: u32 = 256;
const MAX_POOL_SHIFT: u32 = 4;

/// A fast non-cryptographic hasher (FxHash) for per-submission descriptor lookups.
#[derive(Default)]
pub(crate) struct FxHasher(u64);

impl FxHasher {
    const K: u64 = 0x517c_c1b7_2722_0a95;

    #[inline]
    fn add_to_hash(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(Self::K);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (chunks, rem) = bytes.as_chunks::<8>();
        for &chunk in chunks {
            self.add_to_hash(u64::from_ne_bytes(chunk));
        }
        if !rem.is_empty() {
            let mut tail = [0u8; 8];
            tail[..rem.len()].copy_from_slice(rem);
            self.add_to_hash(u64::from_ne_bytes(tail));
        }
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add_to_hash(u64::from(i));
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add_to_hash(u64::from(i));
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add_to_hash(i);
    }
}

type FxBuildHasher = BuildHasherDefault<FxHasher>;

/// The sampled image views and filters bound for a single draw.
pub(crate) type DescriptorKey = [Option<(vk::ImageView, Filter)>; SAMPLER_BINDINGS];

/// Growable descriptor pools owned by one submit slot, with a cache cleared on slot reset.
#[derive(Default)]
pub(crate) struct DescriptorArena {
    pools: Vec<vk::DescriptorPool>,
    current: usize,
    dirty: bool,
    cache: HashMap<DescriptorKey, vk::DescriptorSet, FxBuildHasher>,
}

impl std::fmt::Debug for DescriptorArena {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DescriptorArena")
            .field("pools", &self.pools.len())
            .field("current", &self.current)
            .field("dirty", &self.dirty)
            .field("cached", &self.cache.len())
            .finish()
    }
}

impl DescriptorArena {
    /// Returns a descriptor set holding `key` for the current submission, allocating and
    /// updating one on a cache miss.
    pub(crate) fn get_or_create(
        &mut self,
        shared: &DeviceShared,
        key: DescriptorKey,
    ) -> Result<vk::DescriptorSet, GpuError> {
        if let Some(&set) = self.cache.get(&key) {
            return Ok(set);
        }
        let set = self.allocate(shared)?;
        self.dirty = true;

        let mut image_infos = [vk::DescriptorImageInfo::default(); SAMPLER_BINDINGS];
        let mut bindings = [0u32; SAMPLER_BINDINGS];
        let mut count = 0usize;
        for (binding, texture) in (0u32..).zip(key) {
            if let Some((view, filter)) = texture {
                image_infos[count] = vk::DescriptorImageInfo::default()
                    .sampler(shared.layout.sampler(filter))
                    .image_view(view)
                    .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
                bindings[count] = binding;
                count += 1;
            }
        }
        let mut writes = [vk::WriteDescriptorSet::default(); SAMPLER_BINDINGS];
        for (i, write) in writes[..count].iter_mut().enumerate() {
            *write = vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(bindings[i])
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(std::slice::from_ref(&image_infos[i]));
        }
        // SAFETY: `set` was just allocated from `shared.layout.set_layout` and is not in use
        // by any queue; every view is an input of the open render pass in
        // SHADER_READ_ONLY_OPTIMAL.
        unsafe {
            shared.device.update_descriptor_sets(&writes[..count], &[]);
        }
        self.cache.insert(key, set);
        Ok(set)
    }

    fn allocate(&mut self, shared: &DeviceShared) -> Result<vk::DescriptorSet, GpuError> {
        if self.pools.is_empty() {
            let pool = Self::create_pool(shared, 0)?;
            self.pools.push(pool);
        }
        match Self::alloc_from(shared, self.pools[self.current]) {
            Ok(set) => Ok(set),
            Err(vk::Result::ERROR_OUT_OF_POOL_MEMORY | vk::Result::ERROR_FRAGMENTED_POOL) => {
                self.current += 1;
                if self.current >= self.pools.len() {
                    let pool = Self::create_pool(shared, self.pools.len())?;
                    self.pools.push(pool);
                }
                Self::alloc_from(shared, self.pools[self.current])
                    .map_err(|e| shared.error("vkAllocateDescriptorSets", e))
            }
            Err(e) => Err(shared.error("vkAllocateDescriptorSets", e)),
        }
    }

    fn create_pool(shared: &DeviceShared, index: usize) -> Result<vk::DescriptorPool, GpuError> {
        let shift = (index as u32).min(MAX_POOL_SHIFT);
        let max_sets = INITIAL_POOL_SETS << shift;
        let sizes = [vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(max_sets * SAMPLER_BINDINGS as u32)];
        let info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(max_sets)
            .pool_sizes(&sizes);
        // SAFETY: plain pool creation on a live device; `sizes` lives on this frame.
        unsafe { shared.device.create_descriptor_pool(&info, None) }
            .map_err(|e| shared.error("vkCreateDescriptorPool", e))
    }

    fn alloc_from(
        shared: &DeviceShared,
        pool: vk::DescriptorPool,
    ) -> Result<vk::DescriptorSet, vk::Result> {
        let layouts = [shared.layout.set_layout];
        let info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(pool)
            .set_layouts(&layouts);
        // SAFETY: `pool` and `set_layout` belong to this device, used only from its thread.
        unsafe { shared.device.allocate_descriptor_sets(&info) }.map(|sets| sets[0])
    }

    /// Resets every pool used since the last reset and clears the cache.
    pub(crate) fn reset(&mut self, device: &ash::Device) -> Result<(), vk::Result> {
        if !self.dirty {
            return Ok(());
        }
        let used = (self.current + 1).min(self.pools.len());
        for &pool in &self.pools[..used] {
            // SAFETY: the slot is only reclaimed after its submission completed (or was
            // dropped unsubmitted), so no queue uses any descriptor set in `pool`.
            unsafe { device.reset_descriptor_pool(pool, vk::DescriptorPoolResetFlags::empty()) }?;
        }
        self.current = 0;
        self.dirty = false;
        self.cache.clear();
        Ok(())
    }

    /// Removes and returns all pools so they can be deferred for destruction on device loss.
    pub(crate) fn take_pools(&mut self) -> Vec<vk::DescriptorPool> {
        self.current = 0;
        self.dirty = false;
        self.cache.clear();
        std::mem::take(&mut self.pools)
    }

    /// Destroys all pools immediately. Caller must ensure no queue references them.
    pub(crate) fn destroy(&mut self, device: &ash::Device) {
        for pool in self.take_pools() {
            // SAFETY: caller guarantees no submission uses any pool in `self`.
            unsafe { device.destroy_descriptor_pool(pool, None) };
        }
    }
}
