// SPDX-License-Identifier: GPL-3.0-or-later
//! Caches of imported dmabufs and of shm textures, keyed without keeping buffers alive.
//!
//! Every entry is counted in the census while cached, so that a cache that holds entries
//! can be told apart from a retire queue that is late.
//!
//! The client textures' cache is bounded ([`ImportLimits`]; Note 5 of the M6 notes): an
//! import that no frame used for a while is let go, and past the bound the least recently
//! used go first. Letting go of an entry drops only the cache's handle: a texture that a
//! surface or a drawn frame still holds lives on in the renderer's texture table, and a
//! buffer whose entry went is imported again at its next use.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use koke_resource::census::{CensusKey, Tracked};
use koke_time::MonoTime;
use smithay::backend::allocator::Buffer as _;
use smithay::backend::allocator::dmabuf::{Dmabuf, WeakDmabuf};

/// Client dmabufs imported as textures.
pub(crate) const DMABUF_CACHE: CensusKey = CensusKey::new("vk_smithay.dmabuf_cache");
/// Dmabufs imported as render targets.
pub(crate) const TARGET_CACHE: CensusKey = CensusKey::new("vk_smithay.target_cache");
/// Client dmabufs the renderer cannot draw (`VkRenderer::dmabuf_texture` draws a black
/// stand-in): they are not imported again while they live.
pub(crate) const UNUSABLE_DMABUFS: CensusKey = CensusKey::new("vk_smithay.unusable_dmabufs");
/// Persistent shm textures of surfaces.
pub(crate) const SURFACE_TEXTURES: CensusKey = CensusKey::new("vk_smithay.surface_textures");

/// How long a client texture's import may go unused before it is let go.
pub(crate) const IMPORT_IDLE_LIMIT: Duration = Duration::from_secs(10);
/// The most client texture imports kept.
pub(crate) const MAX_IMPORTS: usize = 512;
/// The most bytes of client dmabufs kept imported as textures (1 GiB).
pub(crate) const MAX_IMPORT_BYTES: u64 = 1 << 30;

/// How long an import may go unused, and how many imports and bytes a cache keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ImportLimits {
    /// An entry unused for longer is let go.
    pub(crate) idle: Duration,
    /// The most entries kept.
    pub(crate) entries: usize,
    /// The most bytes of dmabufs kept ([`dmabuf_bytes`]).
    pub(crate) bytes: u64,
}

impl ImportLimits {
    /// The client textures' limits.
    pub(crate) const CLIENT_TEXTURES: Self = Self {
        idle: IMPORT_IDLE_LIMIT,
        entries: MAX_IMPORTS,
        bytes: MAX_IMPORT_BYTES,
    };
}

#[derive(Debug)]
struct Entry<V> {
    value: V,
    _tracked: Tracked,
    bytes: u64,
    /// The cache's count of inserts and uses at this entry's insert or latest use: the
    /// order in which entries were last used.
    stamp: u64,
    /// Whether it was used since its insert: an import check's is not, until a frame uses it.
    used: bool,
    /// The stamp a sweep last saw, and when it first saw it: unused since then.
    seen: Option<(u64, MonoTime)>,
}

/// Imports keyed by the weak dmabuf. Never holds a strong `Dmabuf`.
#[derive(Debug)]
pub(crate) struct ImportCache<V> {
    map: HashMap<WeakDmabuf, Entry<V>>,
    limits: Option<ImportLimits>,
    stamps: u64,
}

impl<V> ImportCache<V> {
    /// An empty cache without limits: its entries go only with their dmabufs.
    pub(crate) fn new() -> Self {
        Self {
            map: HashMap::new(),
            limits: None,
            stamps: 0,
        }
    }

    /// An empty cache that [`sweep`](Self::sweep) keeps within `limits`.
    pub(crate) fn bounded(limits: ImportLimits) -> Self {
        Self {
            limits: Some(limits),
            ..Self::new()
        }
    }

    /// The import of `d`, if cached. Does not count as a use.
    pub(crate) fn get(&self, d: &Dmabuf) -> Option<&V> {
        self.map.get(&d.weak()).map(|e| &e.value)
    }

    /// The import of `d`, if cached, used now: the last to be let go.
    pub(crate) fn get_used(&mut self, d: &Dmabuf) -> Option<&V> {
        let stamp = self.next_stamp();
        let entry = self.map.get_mut(&d.weak())?;
        entry.stamp = stamp;
        entry.used = true;
        Some(&entry.value)
    }

    /// Caches `v` as the import of `d`, counted by `tracked` while cached, as not used yet.
    pub(crate) fn insert(&mut self, d: &Dmabuf, v: V, tracked: Tracked) {
        let stamp = self.next_stamp();
        self.map.insert(
            d.weak(),
            Entry {
                value: v,
                _tracked: tracked,
                bytes: dmabuf_bytes(d),
                stamp,
                used: false,
                seen: None,
            },
        );
    }

    /// Drops the import of `d`, if cached (its wl_buffer was destroyed).
    pub(crate) fn forget(&mut self, d: &WeakDmabuf) {
        self.map.remove(d);
    }

    /// Drops the entries whose dmabuf is gone.
    pub(crate) fn sweep_gone(&mut self) {
        self.map.retain(|d, _| !d.is_gone());
    }

    /// Drops the entries whose dmabuf is gone and, within the limits, those unused for
    /// longer than their idle limit at `now`, then the least recently used while over the
    /// bound (an entry never used before any that was). An entry's idle time counts from
    /// the first sweep that saw its latest use, so sweep about every second.
    pub(crate) fn sweep(&mut self, now: MonoTime) {
        self.sweep_gone();
        let Some(limits) = self.limits else {
            return;
        };
        for entry in self.map.values_mut() {
            if entry.seen.is_none_or(|(stamp, _)| stamp != entry.stamp) {
                entry.seen = Some((entry.stamp, now));
            }
        }
        self.map.retain(|_, e| {
            e.seen
                .is_none_or(|(_, since)| now.saturating_duration_since(since) <= limits.idle)
        });
        let mut bytes: u64 = self.map.values().map(|e| e.bytes).sum();
        if self.map.len() <= limits.entries && bytes <= limits.bytes {
            return;
        }
        let mut order: Vec<(bool, u64, WeakDmabuf)> = self
            .map
            .iter()
            .map(|(d, e)| (e.used, e.stamp, d.clone()))
            .collect();
        order.sort_unstable_by_key(|&(used, stamp, _)| (used, stamp));
        for (_, _, d) in order {
            if self.map.len() <= limits.entries && bytes <= limits.bytes {
                break;
            }
            if let Some(e) = self.map.remove(&d) {
                bytes -= e.bytes;
            }
        }
    }

    /// Drops every entry, live or not.
    pub(crate) fn clear(&mut self) {
        self.map.clear();
    }

    fn next_stamp(&mut self) -> u64 {
        self.stamps += 1;
        self.stamps
    }
}

/// The bytes of `d`'s buffer objects: each distinct one among its planes' fds counted once,
/// at its size (`lseek` to its end); the planes' rows past their offsets for a plane whose
/// size cannot be read.
pub(crate) fn dmabuf_bytes(d: &Dmabuf) -> u64 {
    let rows = u64::try_from(d.size().h).unwrap_or(0);
    let mut seen = Vec::new();
    let mut bytes = 0u64;
    for ((fd, offset), stride) in d.handles().zip(d.offsets()).zip(d.strides()) {
        let object = rustix::fs::fstat(fd).ok().map(|s| (s.st_dev, s.st_ino));
        if object.is_some_and(|o| seen.contains(&o)) {
            continue;
        }
        seen.extend(object);
        let size = rustix::fs::seek(fd, rustix::fs::SeekFrom::End(0)).ok();
        // A dma-buf answers only these two seeks; back to its start as it was given.
        let _ = rustix::fs::seek(fd, rustix::fs::SeekFrom::Start(0));
        bytes = bytes.saturating_add(
            size.filter(|&s| s > 0)
                .unwrap_or_else(|| u64::from(offset) + u64::from(stride) * rows),
        );
    }
    bytes
}

/// Identifies one surface's persistent shm texture. Kept in the surface's data map; the
/// cache holds it weakly, so the texture is evicted once the surface is gone.
#[derive(Debug)]
pub(crate) struct SurfaceTextureToken(Arc<u64>);

impl SurfaceTextureToken {
    /// A token no other token equals.
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(Arc::new(NEXT.fetch_add(1, Ordering::Relaxed)))
    }

    /// The same token, held apart from the surface's: the cache keeps its texture while any
    /// of them lives (a seed holds one past its surface: judgment-log 141).
    pub(crate) fn held(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

/// Persistent shm textures keyed by a [`SurfaceTextureToken`].
#[derive(Debug)]
pub(crate) struct SurfaceTextureCache<V> {
    map: HashMap<u64, (Weak<u64>, V, Tracked)>,
}

impl<V> SurfaceTextureCache<V> {
    /// An empty cache.
    pub(crate) fn new() -> Self {
        Self {
            map: HashMap::new(),
        }
    }

    /// The texture of `token`, if cached.
    pub(crate) fn get(&self, token: &SurfaceTextureToken) -> Option<&V> {
        self.map.get(&*token.0).map(|(_, v, _)| v)
    }

    /// Caches `v` as the texture of `token` (replacing any previous one), counted by
    /// `tracked` while cached.
    pub(crate) fn insert(&mut self, token: &SurfaceTextureToken, v: V, tracked: Tracked) {
        self.map
            .insert(*token.0, (Arc::downgrade(&token.0), v, tracked));
    }

    /// Drops the texture of `token`, if cached.
    pub(crate) fn remove(&mut self, token: &SurfaceTextureToken) {
        self.map.remove(&*token.0);
    }

    /// Drops the textures whose token is gone.
    pub(crate) fn sweep(&mut self) {
        self.map.retain(|_, (token, _, _)| token.strong_count() > 0);
    }

    /// Drops every texture.
    pub(crate) fn clear(&mut self) {
        self.map.clear();
    }
}

#[cfg(test)]
mod tests {
    use koke_resource::census::Census;
    use smithay::backend::allocator::dmabuf::Dmabuf;
    use smithay::backend::allocator::{Allocator, Fourcc, Modifier};

    use super::*;
    use crate::testkit::memfd::MemfdAllocator;

    fn dmabuf() -> Dmabuf {
        MemfdAllocator::new()
            .create_buffer(4, 4, Fourcc::Argb8888, &[Modifier::Linear])
            .expect("a memfd dmabuf")
    }

    /// Judgment-log 141 (m1 of the fixup's review): a persistent texture is kept past the
    /// sweep while a token held apart from its surface's lives (a seed's), though the
    /// surface's own token went; it goes at the first sweep after the held one went.
    #[test]
    fn a_held_token_keeps_its_texture_past_the_surfaces_token() {
        let census = Census::default();
        let mut cache = SurfaceTextureCache::new();
        let surface = SurfaceTextureToken::new();
        cache.insert(&surface, 7, census.track(SURFACE_TEXTURES));
        let held = surface.held();
        drop(surface);
        cache.sweep();
        assert_eq!(cache.get(&held), Some(&7), "the held token keeps it");
        assert_eq!(census.snapshot().count(SURFACE_TEXTURES), 1);
        drop(held);
        cache.sweep();
        assert_eq!(census.snapshot().count(SURFACE_TEXTURES), 0, "then it goes");
    }

    #[test]
    fn import_cache_sweeps_gone_dmabufs() {
        let census = Census::default();
        let mut cache = ImportCache::new();
        let kept = dmabuf();
        let gone = dmabuf();
        cache.insert(&kept, 1, census.track(DMABUF_CACHE));
        cache.insert(&gone, 2, census.track(DMABUF_CACHE));
        drop(gone);

        assert_eq!(census.snapshot().count(DMABUF_CACHE), 2);
        cache.sweep_gone();

        assert_eq!(cache.get(&kept), Some(&1));
        assert_eq!(census.snapshot().count(DMABUF_CACHE), 1);
    }

    fn sized(w: u32, h: u32) -> Dmabuf {
        MemfdAllocator::new()
            .create_buffer(w, h, Fourcc::Argb8888, &[Modifier::Linear])
            .expect("a memfd dmabuf")
    }

    const T0: MonoTime = MonoTime::from_since_origin(Duration::from_secs(100));

    fn at(secs: u64) -> MonoTime {
        T0.checked_add(Duration::from_secs(secs)).expect("a time")
    }

    fn limits(entries: usize, bytes: u64) -> ImportLimits {
        ImportLimits {
            idle: Duration::from_secs(10),
            entries,
            bytes,
        }
    }

    /// Note 5 of the M6 notes: 10 s unused, 512 imports or 1 GiB, whichever first.
    #[test]
    fn the_client_textures_limits_are_ten_seconds_512_imports_or_a_gib() {
        assert_eq!(
            ImportLimits::CLIENT_TEXTURES,
            ImportLimits {
                idle: Duration::from_secs(10),
                entries: 512,
                bytes: 1024 * 1024 * 1024,
            }
        );
    }

    #[test]
    fn an_unused_import_is_let_go_past_the_idle_limit() {
        let census = Census::default();
        let mut cache = ImportCache::bounded(limits(100, u64::MAX));
        let d = dmabuf();
        cache.insert(&d, 1, census.track(DMABUF_CACHE));

        cache.sweep(at(0));
        cache.sweep(at(10));
        let kept = cache.get(&d).copied();
        cache.sweep(at(11));

        assert_eq!((kept, cache.get(&d)), (Some(1), None));
        assert_eq!(census.snapshot().count(DMABUF_CACHE), 0);
    }

    #[test]
    fn a_use_starts_the_idle_time_again() {
        let census = Census::default();
        let mut cache = ImportCache::bounded(limits(100, u64::MAX));
        let d = dmabuf();
        cache.insert(&d, 1, census.track(DMABUF_CACHE));
        cache.sweep(at(0));

        assert_eq!(cache.get_used(&d), Some(&1));
        cache.sweep(at(9));
        cache.sweep(at(19));
        let kept = cache.get(&d).copied();
        cache.sweep(at(20));

        assert_eq!((kept, cache.get(&d)), (Some(1), None));
    }

    #[test]
    fn a_lookup_alone_is_no_use() {
        let census = Census::default();
        let mut cache = ImportCache::bounded(limits(100, u64::MAX));
        let d = dmabuf();
        cache.insert(&d, 1, census.track(DMABUF_CACHE));
        cache.sweep(at(0));

        assert_eq!(cache.get(&d), Some(&1));
        cache.sweep(at(9));
        cache.sweep(at(11));

        assert_eq!(cache.get(&d), None);
    }

    /// An import check's import is unused until a frame uses it: past the bound it goes
    /// before every used one, however recently it was made.
    #[test]
    fn past_the_entry_bound_unused_imports_go_first() {
        let census = Census::default();
        let mut cache = ImportCache::bounded(limits(2, u64::MAX));
        let (a, b, c, d) = (dmabuf(), dmabuf(), dmabuf(), dmabuf());
        cache.insert(&a, 'a', census.track(DMABUF_CACHE));
        cache.insert(&b, 'b', census.track(DMABUF_CACHE));
        cache.get_used(&a);
        cache.insert(&c, 'c', census.track(DMABUF_CACHE));
        cache.insert(&d, 'd', census.track(DMABUF_CACHE));
        cache.get_used(&d);

        cache.sweep(at(0));

        let kept = [&a, &b, &c, &d].map(|x| cache.get(x).copied());
        assert_eq!(kept, [Some('a'), None, None, Some('d')]);
        assert_eq!(census.snapshot().count(DMABUF_CACHE), 2);
    }

    #[test]
    fn past_the_entry_bound_the_least_recently_used_go_first() {
        let census = Census::default();
        let mut cache = ImportCache::bounded(limits(2, u64::MAX));
        let (x, y, z) = (dmabuf(), dmabuf(), dmabuf());
        for (d, v) in [(&x, 'x'), (&y, 'y'), (&z, 'z')] {
            cache.insert(d, v, census.track(DMABUF_CACHE));
        }
        for d in [&x, &y, &z, &x] {
            cache.get_used(d);
        }

        cache.sweep(at(0));

        let kept = [&x, &y, &z].map(|d| cache.get(d).copied());
        assert_eq!(kept, [Some('x'), None, Some('z')]);
    }

    #[test]
    fn past_the_byte_bound_the_least_recently_used_go_first() {
        let census = Census::default();
        // 64x64 ARGB8888: 16 KiB each; room for two.
        let mut cache = ImportCache::bounded(limits(100, 40 * 1024));
        let (x, y, z) = (sized(64, 64), sized(64, 64), sized(64, 64));
        for (d, v) in [(&x, 'x'), (&y, 'y'), (&z, 'z')] {
            cache.insert(d, v, census.track(DMABUF_CACHE));
            cache.get_used(d);
        }

        cache.sweep(at(0));

        let kept = [&x, &y, &z].map(|d| cache.get(d).copied());
        assert_eq!(kept, [None, Some('y'), Some('z')]);
    }

    #[test]
    fn a_dmabuf_counts_the_bytes_of_its_buffer() {
        assert_eq!(dmabuf_bytes(&sized(64, 64)), 64 * 64 * 4);
        assert_eq!(dmabuf_bytes(&sized(64, 48)), 64 * 48 * 4);
    }

    #[test]
    fn forget_drops_the_import_of_a_live_dmabuf_at_once() {
        let census = Census::default();
        let mut cache = ImportCache::bounded(ImportLimits::CLIENT_TEXTURES);
        let (forgotten, kept) = (dmabuf(), dmabuf());
        cache.insert(&forgotten, 1, census.track(DMABUF_CACHE));
        cache.insert(&kept, 2, census.track(DMABUF_CACHE));

        cache.forget(&forgotten.weak());

        assert_eq!((cache.get(&forgotten), cache.get(&kept)), (None, Some(&2)));
        assert_eq!(census.snapshot().count(DMABUF_CACHE), 1);
    }

    /// A texture a surface or a drawn frame holds is not let go under it: the cache drops
    /// only its own handle, and the holder's lives on.
    #[test]
    fn an_import_in_use_elsewhere_lives_on_after_its_entry_goes() {
        let census = Census::default();
        let mut cache = ImportCache::bounded(limits(1, u64::MAX));
        let (drawn, newer) = (dmabuf(), dmabuf());
        let texture = std::rc::Rc::new("drawn");
        cache.insert(&drawn, texture.clone(), census.track(DMABUF_CACHE));
        let held = cache.get_used(&drawn).cloned().expect("cached");
        cache.insert(
            &newer,
            std::rc::Rc::new("newer"),
            census.track(DMABUF_CACHE),
        );
        cache.get_used(&newer);

        cache.sweep(at(0));

        assert!(cache.get(&drawn).is_none());
        assert_eq!((*held, std::rc::Rc::strong_count(&texture)), ("drawn", 2));
    }

    #[test]
    fn a_used_import_within_the_limits_is_kept() {
        let census = Census::default();
        let mut cache = ImportCache::bounded(limits(2, u64::MAX));
        let d = dmabuf();
        cache.insert(&d, 1, census.track(DMABUF_CACHE));
        for secs in 0..30 {
            cache.get_used(&d);
            cache.sweep(at(secs));
        }

        assert_eq!(cache.get(&d), Some(&1));
    }

    /// The render targets' caches: their entries go only with their dmabufs.
    #[test]
    fn an_unbounded_cache_keeps_live_entries_however_long_unused() {
        let census = Census::default();
        let mut cache = ImportCache::new();
        let (kept, gone) = (dmabuf(), dmabuf());
        cache.insert(&kept, 1, census.track(TARGET_CACHE));
        cache.insert(&gone, 2, census.track(TARGET_CACHE));
        drop(gone);

        cache.sweep(at(0));
        cache.sweep(at(3600));

        assert_eq!(cache.get(&kept), Some(&1));
        assert_eq!(census.snapshot().count(TARGET_CACHE), 1);
    }

    #[test]
    fn import_cache_finds_clones_of_the_same_dmabuf_only() {
        let census = Census::default();
        let mut cache = ImportCache::new();
        let cached = dmabuf();
        cache.insert(&cached, 7, census.track(DMABUF_CACHE));

        assert_eq!(cache.get(&cached.clone()), Some(&7));
        assert_eq!(cache.get(&dmabuf()), None);
    }

    /// The containers' part only: `clear` drops entries whose buffers are alive. That
    /// `VkRenderer` clears all three caches is checked in the GPU tests (stage 2).
    #[test]
    fn invalidate_caches_drops_live_entries() {
        let census = Census::default();
        let mut imports = ImportCache::new();
        let mut textures = SurfaceTextureCache::new();
        let live = dmabuf();
        let token = SurfaceTextureToken::new();
        imports.insert(&live, 1, census.track(TARGET_CACHE));
        textures.insert(&token, 2, census.track(SURFACE_TEXTURES));

        imports.clear();
        textures.clear();

        assert_eq!(imports.get(&live), None);
        assert_eq!(textures.get(&token), None);
        assert_eq!(census.snapshot().count(TARGET_CACHE), 0);
        assert_eq!(census.snapshot().count(SURFACE_TEXTURES), 0);
    }

    /// The container's part only: the key is weak. That the real values (`VkTexture`,
    /// `RenderTarget`) hold no `Dmabuf` is checked in the GPU tests (stage 2).
    #[test]
    fn cache_value_never_holds_strong_dmabuf() {
        let census = Census::default();
        let mut cache = ImportCache::new();
        let d = dmabuf();
        let weak = d.weak();
        cache.insert(&d, (), census.track(DMABUF_CACHE));

        drop(d);

        assert!(weak.is_gone());
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn surface_texture_cache_evicts_dropped_tokens() {
        let census = Census::default();
        let mut cache = SurfaceTextureCache::new();
        let kept = SurfaceTextureToken::new();
        let dropped = SurfaceTextureToken::new();
        cache.insert(&kept, "kept", census.track(SURFACE_TEXTURES));
        cache.insert(&dropped, "dropped", census.track(SURFACE_TEXTURES));
        drop(dropped);

        cache.sweep();

        assert_eq!(cache.get(&kept), Some(&"kept"));
        assert_eq!(census.snapshot().count(SURFACE_TEXTURES), 1);
    }

    #[test]
    fn surface_texture_insert_replaces_the_previous_texture() {
        let census = Census::default();
        let mut cache = SurfaceTextureCache::new();
        let token = SurfaceTextureToken::new();
        cache.insert(&token, 1, census.track(SURFACE_TEXTURES));

        cache.insert(&token, 2, census.track(SURFACE_TEXTURES));

        assert_eq!(cache.get(&token), Some(&2));
        assert_eq!(census.snapshot().count(SURFACE_TEXTURES), 1);
    }

    #[test]
    fn surface_texture_can_be_removed() {
        let census = Census::default();
        let mut cache = SurfaceTextureCache::new();
        let (kept, removed) = (SurfaceTextureToken::new(), SurfaceTextureToken::new());
        cache.insert(&kept, 1, census.track(SURFACE_TEXTURES));
        cache.insert(&removed, 2, census.track(SURFACE_TEXTURES));

        cache.remove(&removed);

        assert_eq!((cache.get(&kept), cache.get(&removed)), (Some(&1), None));
        assert_eq!(census.snapshot().count(SURFACE_TEXTURES), 1);
    }

    #[test]
    fn tokens_are_distinct() {
        let census = Census::default();
        let mut cache = SurfaceTextureCache::new();
        let first = SurfaceTextureToken::new();
        cache.insert(&first, 1, census.track(SURFACE_TEXTURES));

        assert_eq!(cache.get(&SurfaceTextureToken::new()), None);
    }
}
