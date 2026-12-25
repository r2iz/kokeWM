// SPDX-License-Identifier: GPL-3.0-or-later
//! The CPU rasters the main loop holds (ADR-031 decision 19; m6-plan 3 の 36): shared by
//! reference count (windows with the same title at the same width use one), the
//! unreferenced ones in an LRU of bounded bytes, the referenced ones bounded too (past it,
//! no new request goes to the worker, and no raster comes in through
//! [`RasterCache::try_insert`] or [`RasterCache::try_acquire`]: the text is drawn without
//! its raster).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::raster::{RasterKey, RasterPaint, TextRaster};
use crate::worker::Usage;

/// The bounds of a [`RasterCache`] (m6-plan 4.11; values inferred).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RasterCacheLimits {
    /// The unreferenced rasters' bytes: the least recently released go past it.
    pub lru_bytes: usize,
    /// The referenced rasters' bytes: past it, [`RasterCache::has_room`] says no, and the
    /// `try_` calls take no raster in unless nothing else is referenced.
    pub in_use_bytes: usize,
}

impl Default for RasterCacheLimits {
    fn default() -> Self {
        Self {
            lru_bytes: 16 << 20,
            in_use_bytes: 64 << 20,
        }
    }
}

/// A raster does not fit within the referenced rasters' bound ([`RasterCache::try_acquire`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the referenced text rasters have no room for {bytes} more bytes")]
pub struct NoRoom {
    /// The raster's bytes.
    pub bytes: usize,
}

/// The rasters a [`RasterCache`] holds, referenced and not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RasterUsage {
    /// Referenced (in use).
    pub in_use: Usage,
    /// Unreferenced (in the LRU).
    pub lru: Usage,
    /// The text shadows' masks among both ([`RasterPaint::Shadow`]; m8-plan 3.1: counted
    /// apart from the glyphs).
    pub shadows: Usage,
}

#[derive(Debug)]
struct Entry {
    raster: Arc<TextRaster>,
    refs: u32,
    released: u64,
}

/// CPU rasters by [`RasterKey`], each with a count of references.
#[derive(Debug)]
pub struct RasterCache {
    limits: RasterCacheLimits,
    entries: HashMap<RasterKey, Entry>,
    usage: RasterUsage,
    clock: u64,
    // One node per idle raster, removed immediately on reuse.
    idle: BTreeMap<u64, RasterKey>,
}

impl RasterCache {
    /// An empty cache.
    pub fn new(limits: RasterCacheLimits) -> Self {
        Self {
            limits,
            entries: HashMap::new(),
            usage: RasterUsage::default(),
            clock: 0,
            idle: BTreeMap::new(),
        }
    }

    /// Keeps `raster` as `key`'s, referenced once (by the caller), and returns it. A raster
    /// already there for `key` is kept instead (and referenced once more).
    pub fn insert(&mut self, key: RasterKey, raster: TextRaster) -> Arc<TextRaster> {
        if let Some(shared) = self.acquire(&key) {
            return shared;
        }
        let raster = Arc::new(raster);
        add(&mut self.usage.in_use, raster.bytes());
        if is_shadow(&key) {
            add(&mut self.usage.shadows, raster.bytes());
        }
        self.entries.insert(
            key,
            Entry {
                raster: raster.clone(),
                refs: 1,
                released: 0,
            },
        );
        raster
    }

    /// `key`'s raster, referenced once more, if the cache has it.
    pub fn acquire(&mut self, key: &RasterKey) -> Option<Arc<TextRaster>> {
        let entry = self.entries.get_mut(key)?;
        if entry.refs == 0 {
            let bytes = entry.raster.bytes();
            self.idle.remove(&entry.released);
            sub(&mut self.usage.lru, bytes);
            add(&mut self.usage.in_use, bytes);
        }
        entry.refs += 1;
        Some(entry.raster.clone())
    }

    /// Drops one reference to `key`'s raster; the last one puts it in the LRU, which then
    /// keeps its bound. A key the cache has not referenced is ignored.
    pub fn release(&mut self, key: &RasterKey) {
        let Some(entry) = self.entries.get_mut(key) else {
            return;
        };
        if entry.refs == 0 {
            return;
        }
        entry.refs -= 1;
        if entry.refs > 0 {
            return;
        }
        self.clock += 1;
        entry.released = self.clock;
        self.idle.insert(self.clock, *key);
        let bytes = entry.raster.bytes();
        sub(&mut self.usage.in_use, bytes);
        add(&mut self.usage.lru, bytes);
        while self.usage.lru.bytes > self.limits.lru_bytes {
            let Some((_, oldest)) = self.idle.pop_first() else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest) {
                sub(&mut self.usage.lru, entry.raster.bytes());
                if is_shadow(&oldest) {
                    sub(&mut self.usage.shadows, entry.raster.bytes());
                }
            }
        }
    }

    /// [`Self::insert`] within the referenced rasters' bound: `raster` comes in (new, or
    /// `key`'s taken back from the LRU) only if it fits, or if nothing else is referenced;
    /// sharing `key`'s raster already referenced always passes. A raster that does not
    /// fit is handed back.
    pub fn try_insert(
        &mut self,
        key: RasterKey,
        raster: TextRaster,
    ) -> Result<Arc<TextRaster>, TextRaster> {
        match self.try_acquire(&key) {
            Ok(Some(shared)) => return Ok(shared),
            Ok(None) => {}
            Err(NoRoom { .. }) => return Err(raster),
        }
        if !self.fits(raster.bytes()) {
            return Err(raster);
        }
        Ok(self.insert(key, raster))
    }

    /// [`Self::acquire`] within the referenced rasters' bound: `Ok(None)` if the cache does
    /// not have `key`'s raster; [`NoRoom`] if it is in the LRU and taking it back does not
    /// fit (it stays there).
    pub fn try_acquire(&mut self, key: &RasterKey) -> Result<Option<Arc<TextRaster>>, NoRoom> {
        let Some(entry) = self.entries.get(key) else {
            return Ok(None);
        };
        let bytes = entry.raster.bytes();
        if entry.refs == 0 && !self.fits(bytes) {
            return Err(NoRoom { bytes });
        }
        Ok(self.acquire(key))
    }

    /// Whether `bytes` more fit beside the referenced rasters (or nothing is referenced).
    fn fits(&self, bytes: usize) -> bool {
        let in_use = self.usage.in_use.bytes;
        in_use == 0 || in_use + bytes <= self.limits.in_use_bytes
    }

    /// The rasters held.
    pub fn usage(&self) -> RasterUsage {
        self.usage
    }

    /// Whether the referenced rasters are within their bound (a new request may go to the
    /// worker).
    pub fn has_room(&self) -> bool {
        self.usage.in_use.bytes < self.limits.in_use_bytes
    }
}

fn is_shadow(key: &RasterKey) -> bool {
    matches!(key.spec.paint, RasterPaint::Shadow(_))
}

fn add(usage: &mut Usage, bytes: usize) {
    usage.count += 1;
    usage.bytes += bytes;
}

fn sub(usage: &mut Usage, bytes: usize) {
    usage.count -= 1;
    usage.bytes -= bytes;
}
