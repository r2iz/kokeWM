// SPDX-License-Identifier: GPL-3.0-or-later
//! Window icon lookups at a baseline and at the sizes frames request, with their GPU copies.

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::sync::Arc;

use calloop::ping::Ping;
use koke_resource::census::{Census, CensusKey};

use crate::elements::ui::UiImage;
use crate::icons::{
    IconBitmap, IconRequest, IconSize, ProtocolIcon, ProtocolIconBudget, select_protocol_buffer,
    worker::IconWorker,
};
use crate::input::OutputId;
use crate::wm::WindowId;

use super::super::text_cache::{UiTextureStore, UploadBudget};

const MAX_SIZES: usize = 8;
const CPU_BYTES: usize = 8 * 1024 * 1024;
const GPU_BYTES: usize = 8 * 1024 * 1024;
const GPU_ENTRIES: usize = 256;
const GPU_ICONS: CensusKey = CensusKey::new("gpu.image.window_app_icon");

type Key = (WindowId, IconSize);
type OutputIcons = BTreeMap<Key, IconUse>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum IconUse {
    Requested,
    Fallback,
    Exact,
}

#[derive(Clone, Copy)]
enum Lookup {
    Queued,
    Pending(u64),
    Found,
    RasterWait,
    Missing,
}

struct Target {
    lookup: Lookup,
    drawn: bool,
    used: u64,
}

struct WaitingRaster {
    bytes: usize,
    gpu_blocked: bool,
}

struct WindowIcon {
    app_id: String,
    protocol: Option<Arc<ProtocolIcon>>,
    base: IconSize,
    available: bool,
    targets: BTreeMap<IconSize, Target>,
    replacement: Option<UploadAttempt>,
}

impl WindowIcon {
    fn has_source(&self) -> bool {
        !self.app_id.is_empty() || self.protocol.is_some()
    }

    fn request(&self, size: IconSize) -> IconRequest {
        let mut request = IconRequest {
            size,
            app_id: (!self.app_id.is_empty()).then(|| self.app_id.clone()),
            ..IconRequest::default()
        };
        if let Some(icon) = &self.protocol {
            request.protocol_name = icon.name.clone();
            request.protocol_buffers = select_protocol_buffer(&icon.buffers, size.physical())
                .cloned()
                .into_iter()
                .collect();
        }
        request
    }
}

struct GpuIcon<T> {
    image: UiImage<T>,
    content: u64,
    bytes: usize,
    used: u64,
    used_at_size: u64,
}

#[derive(Clone, Copy, Default)]
struct UploadAttempt {
    waiting_for_room: bool,
    failures: u8,
}

impl UploadAttempt {
    fn defer(&mut self, result: Upload) -> bool {
        match result {
            Upload::Budget => {
                self.waiting_for_room = false;
                true
            }
            Upload::Capacity => !std::mem::replace(&mut self.waiting_for_room, true),
            Upload::Failed => {
                self.failures += 1;
                self.waiting_for_room = false;
                self.failures == 1
            }
            Upload::Uploaded => false,
        }
    }
}

#[derive(PartialEq, Eq)]
enum Upload {
    Uploaded,
    Budget,
    Capacity,
    Failed,
}

pub(crate) struct WindowIcons<T> {
    worker: Option<IconWorker>,
    wake: Option<Ping>,
    protocol_budget: ProtocolIconBudget,
    windows: BTreeMap<WindowId, WindowIcon>,
    queued: BTreeSet<Key>,
    pending: BTreeMap<u64, (Key, u64)>,
    worker_full: bool,
    rasters: BTreeMap<Key, Arc<IconBitmap>>,
    raster_waiting: BTreeMap<Key, WaitingRaster>,
    cpu_bytes: usize,
    gpu: BTreeMap<Key, GpuIcon<T>>,
    gpu_bytes: usize,
    output_icons: BTreeMap<OutputId, OutputIcons>,
    output_frame: Option<(OutputId, OutputIcons)>,
    wanted: BTreeMap<Key, UploadAttempt>,
    serial: u64,
    last_upload: u64,
}

impl<T> Default for WindowIcons<T> {
    fn default() -> Self {
        Self {
            worker: None,
            wake: None,
            protocol_budget: ProtocolIconBudget::default(),
            windows: BTreeMap::new(),
            queued: BTreeSet::new(),
            pending: BTreeMap::new(),
            worker_full: false,
            rasters: BTreeMap::new(),
            raster_waiting: BTreeMap::new(),
            cpu_bytes: 0,
            gpu: BTreeMap::new(),
            gpu_bytes: 0,
            output_icons: BTreeMap::new(),
            output_frame: None,
            wanted: BTreeMap::new(),
            serial: 0,
            last_upload: 0,
        }
    }
}

impl<T: Clone> WindowIcons<T> {
    pub(in crate::app) fn protocol_budget(&self) -> &ProtocolIconBudget {
        &self.protocol_budget
    }

    pub(in crate::app) fn set_worker(&mut self, worker: IconWorker, wake: Ping) {
        self.worker = Some(worker);
        self.worker_full = false;
        self.wake = Some(wake);
        self.submit();
    }

    pub(in crate::app) fn follows(&self, window: WindowId) -> bool {
        self.windows.contains_key(&window)
    }

    pub(in crate::app) fn set_sources(
        &mut self,
        window: WindowId,
        app_id: &str,
        protocol: Option<Arc<ProtocolIcon>>,
        base: IconSize,
    ) {
        if let Some(icon) = self.windows.get_mut(&window) {
            let same_icon = match (&icon.protocol, &protocol) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if icon.app_id == app_id && same_icon && icon.base == base {
                return;
            }
            icon.app_id = app_id.into();
            icon.protocol = protocol;
            icon.base = base;
            self.restart(window);
        } else {
            let icon = WindowIcon {
                app_id: app_id.into(),
                protocol,
                base,
                available: false,
                targets: BTreeMap::new(),
                replacement: None,
            };
            let resolve = icon.has_source();
            self.windows.insert(window, icon);
            if resolve {
                self.want_size(window, base);
            }
        }
        self.submit();
    }

    pub(in crate::app) fn reload_theme(&mut self, theme: Option<String>) {
        let Some(worker) = &self.worker else {
            return;
        };
        worker.reload_theme(theme);
        self.worker_full = false;
        for window in self.windows.keys().copied().collect::<Vec<_>>() {
            if !self.windows[&window].targets.is_empty() {
                self.restart(window);
            }
        }
        self.submit();
    }

    fn restart(&mut self, window: WindowId) {
        let icon = self.windows.get_mut(&window).expect("followed window");
        icon.replacement = self
            .gpu
            .range((window, IconSize::MIN)..)
            .next()
            .is_some_and(|((owner, _), _)| *owner == window)
            .then(UploadAttempt::default);
        let base = icon.base;
        let lookups: Vec<_> = icon
            .targets
            .iter_mut()
            .map(|(&size, target)| {
                (
                    (window, size),
                    std::mem::replace(&mut target.lookup, Lookup::Queued),
                )
            })
            .collect();
        for (key, lookup) in lookups {
            self.forget_lookup(key, lookup);
            self.queued.insert(key);
        }
        self.want_size(window, base);
    }

    pub(in crate::app) fn forget(&mut self, window: WindowId) {
        if let Some(icon) = self.windows.remove(&window) {
            for (size, target) in icon.targets {
                self.forget_lookup((window, size), target.lookup);
            }
            self.remove_window_gpu(window);
            for icons in self.output_icons.values_mut() {
                icons.retain(|(owner, _), _| *owner != window);
            }
            self.wake_for_capacity();
        }
    }

    fn forget_lookup(&mut self, key: Key, lookup: Lookup) {
        if let Lookup::Pending(slot) = lookup {
            if let Some(worker) = &self.worker {
                worker.cancel(slot);
            }
            self.pending.remove(&slot);
            self.worker_full = false;
        }
        self.queued.remove(&key);
        self.wanted.remove(&key);
        self.raster_waiting.remove(&key);
        self.remove_raster(key);
    }

    pub(super) fn clear_gpu(&mut self) {
        self.wanted.clear();
        self.gpu.clear();
        self.gpu_bytes = 0;
        self.output_icons.clear();
        for icon in self.windows.values_mut() {
            icon.replacement = None;
        }
    }

    pub(super) fn follow_outputs(&mut self, outputs: &BTreeSet<OutputId>) {
        let unpinned = self
            .output_icons
            .iter()
            .any(|(id, icons)| !icons.is_empty() && !outputs.contains(id));
        self.output_icons
            .retain(|output, _| outputs.contains(output));
        if unpinned {
            self.wake_for_capacity();
        }
    }

    pub(in crate::app) fn release_output(&mut self, output: OutputId) {
        if self
            .output_icons
            .remove(&output)
            .is_some_and(|icons| !icons.is_empty())
        {
            self.wake_for_capacity();
        }
    }

    pub(super) fn begin_output(&mut self, output: OutputId) {
        self.output_frame = Some((output, BTreeMap::new()));
    }

    pub(super) fn finish_output(&mut self) {
        let (output, icons) = self.output_frame.take().expect("drawing an output");
        let unpinned = self.output_icons.get(&output).is_some_and(|previous| {
            previous
                .iter()
                .any(|(key, usage)| icons.get(key).is_none_or(|new| new < usage))
        });
        self.output_icons.insert(output, icons);
        if unpinned {
            self.wake_for_capacity();
        }
    }

    fn wake_for_capacity(&self) {
        if (!self.raster_waiting.is_empty()
            || self.wanted.values().any(|attempt| attempt.waiting_for_room)
            || self.windows.values().any(|icon| {
                icon.replacement
                    .is_some_and(|attempt| attempt.waiting_for_room)
            }))
            && let Some(wake) = &self.wake
        {
            wake.ping();
        }
    }

    fn output_usage(&self, key: Key) -> Option<IconUse> {
        self.output_icons
            .values()
            .filter_map(|icons| icons.get(&key).copied())
            .max()
    }

    fn want_size(&mut self, window: WindowId, size: IconSize) {
        let Some(icon) = self.windows.get_mut(&window) else {
            return;
        };
        self.serial += 1;
        let used = self.serial;
        if let Some(target) = icon.targets.get_mut(&size) {
            target.used = used;
            return;
        }
        let evicted = if icon.targets.len() == MAX_SIZES {
            let Some(old) = icon
                .targets
                .iter()
                .filter(|(size, target)| **size != icon.base && target.used <= self.last_upload)
                .min_by_key(|(_, target)| target.used)
                .map(|(&old, _)| old)
                .or_else(|| {
                    // A new baseline must be able to replace the old baseline during a move.
                    (size == icon.base)
                        .then(|| icon.targets.iter().min_by_key(|(_, target)| target.used))
                        .flatten()
                        .map(|(&old, _)| old)
                })
            else {
                return;
            };
            icon.targets.remove(&old).map(|target| (old, target))
        } else {
            None
        };
        icon.targets.insert(
            size,
            Target {
                lookup: Lookup::Queued,
                drawn: false,
                used,
            },
        );
        if let Some((old, target)) = evicted {
            self.forget_lookup((window, old), target.lookup);
            if self.windows[&window].replacement.is_none() {
                self.remove_gpu((window, old));
            }
        }
        self.queued.insert((window, size));
    }

    fn submit(&mut self) {
        if self.worker_full {
            return;
        }
        let Some(worker) = &self.worker else {
            return;
        };
        while let Some(&key @ (window, size)) = self.queued.first() {
            let icon = self.windows.get_mut(&window).expect("queued window");
            self.serial += 1;
            let slot = self.serial;
            let Some(id) = worker.request(slot, icon.request(size)) else {
                self.worker_full = true;
                break;
            };
            self.queued.remove(&key);
            self.pending.insert(slot, (key, id));
            icon.targets.get_mut(&size).expect("queued size").lookup = Lookup::Pending(slot);
        }
    }

    /// Reports completions and availability changes for the baseline size.
    pub(in crate::app) fn poll(&mut self) -> (bool, Vec<(WindowId, bool)>) {
        let mut completed = false;
        let mut availability = Vec::new();
        if let Some(worker) = &self.worker {
            let results = worker.poll();
            if !results.is_empty() {
                self.worker_full = false;
            }
            for result in results {
                let Some(((window, size), id)) = self.pending.remove(&result.slot) else {
                    continue;
                };
                if id != result.request_id {
                    continue;
                }
                let had_raster = result.bitmap.is_some();
                let changed = self.apply_result(window, size, result.bitmap);
                availability.extend(changed.map(|has_icon| (window, has_icon)));
                completed |=
                    changed.is_some() || !had_raster || self.rasters.contains_key(&(window, size));
            }
        }
        self.submit();
        (completed, availability)
    }

    fn apply_result(
        &mut self,
        window: WindowId,
        size: IconSize,
        bitmap: Option<Arc<IconBitmap>>,
    ) -> Option<bool> {
        let key = (window, size);
        self.queued.remove(&key);
        let retry = self.raster_waiting.remove(&key);
        let found = bitmap.is_some();
        let icon = self.windows.get_mut(&window).expect("pending window");
        icon.targets.get_mut(&size).expect("pending size").lookup = if found {
            Lookup::Found
        } else {
            Lookup::Missing
        };
        let changed = if size == icon.base {
            let previous = std::mem::replace(&mut icon.available, found);
            (previous != found).then_some(found)
        } else {
            None
        };
        if let Some(bitmap) = bitmap {
            let wanted = icon.replacement.is_none()
                && (icon.targets[&size].drawn
                    || (retry.is_some()
                        && size == icon.base
                        && icon.targets.values().any(|target| target.drawn)));
            let bytes = bitmap.rgba.len();
            if self.cache_raster(key, bitmap) {
                if wanted && !self.gpu.contains_key(&key) {
                    self.wanted.entry(key).or_default();
                }
            } else {
                self.wait_for_raster(key, bytes, retry.is_some_and(|retry| retry.gpu_blocked));
            }
        } else if size == icon.base {
            icon.replacement = None;
            let sizes: Vec<_> = icon
                .targets
                .iter_mut()
                .map(|(&size, target)| {
                    (size, std::mem::replace(&mut target.lookup, Lookup::Missing))
                })
                .collect();
            for (size, lookup) in sizes {
                self.forget_lookup((window, size), lookup);
            }
            self.remove_window_gpu(window);
        }
        changed
    }

    fn remove_raster(&mut self, key: Key) {
        if let Some(old) = self.rasters.remove(&key) {
            self.cpu_bytes -= old.rgba.len();
        }
    }

    fn wait_for_raster(&mut self, key @ (window, size): Key, bytes: usize, gpu_blocked: bool) {
        self.windows
            .get_mut(&window)
            .unwrap()
            .targets
            .get_mut(&size)
            .unwrap()
            .lookup = Lookup::RasterWait;
        self.raster_waiting
            .insert(key, WaitingRaster { bytes, gpu_blocked });
    }

    fn unused_raster(&self, key @ (window, size): Key) -> Option<u64> {
        let icon = &self.windows[&window];
        let target = &icon.targets[&size];
        let visible = self.output_usage(key);
        let unused = (!target.drawn || target.used <= self.last_upload) && visible.is_none();
        let gpu_fallback = visible == Some(IconUse::Fallback)
            && icon.replacement.is_none()
            && self.gpu.contains_key(&key);
        (unused || gpu_fallback).then_some(target.used)
    }

    fn available_cpu_bytes(&self) -> usize {
        CPU_BYTES - self.cpu_bytes
            + self
                .rasters
                .iter()
                .filter(|(key, _)| self.unused_raster(**key).is_some())
                .map(|(_, bitmap)| bitmap.rgba.len())
                .sum::<usize>()
    }

    fn reserved_cpu_bytes(&self) -> usize {
        self.raster_waiting
            .iter()
            .filter(|((window, size), _)| {
                !matches!(
                    self.windows[window].targets[size].lookup,
                    Lookup::RasterWait
                )
            })
            .map(|(_, wait)| wait.bytes)
            .sum()
    }

    fn retry_rasters(&mut self) {
        if self.raster_waiting.is_empty() || self.worker.is_none() {
            return;
        }
        let mut available = self
            .available_cpu_bytes()
            .saturating_sub(self.reserved_cpu_bytes());
        for (&key @ (window, size), wait) in &self.raster_waiting {
            if !matches!(
                self.windows[&window].targets[&size].lookup,
                Lookup::RasterWait
            ) || wait.bytes > available
                || (wait.gpu_blocked && self.gpu_evictions(window, false, 1, wait.bytes).is_none())
            {
                continue;
            }
            available -= wait.bytes;
            self.windows
                .get_mut(&window)
                .unwrap()
                .targets
                .get_mut(&size)
                .unwrap()
                .lookup = Lookup::Queued;
            self.queued.insert(key);
        }
        self.submit();
    }

    fn cache_raster(&mut self, key: Key, bitmap: Arc<IconBitmap>) -> bool {
        self.remove_raster(key);
        let bytes = bitmap.rgba.len();
        let needed = bytes + self.reserved_cpu_bytes();
        if self.cpu_bytes + needed > CPU_BYTES && needed > self.available_cpu_bytes() {
            return false;
        }
        while self.cpu_bytes + needed > CPU_BYTES {
            let old = self
                .rasters
                .keys()
                .copied()
                .filter_map(|old| self.unused_raster(old).map(|used| (used, old)))
                .min()
                .expect("checked available raster bytes")
                .1;
            if let Some(attempt) = self.wanted.remove(&old) {
                self.wait_for_raster(old, self.rasters[&old].rgba.len(), attempt.waiting_for_room);
            }
            self.remove_raster(old);
        }
        self.cpu_bytes += bytes;
        self.rasters.insert(key, bitmap);
        true
    }

    /// Whether `window`'s icon is drawn once it is up: its base size's lookup found one, or a
    /// worker has yet to answer the lookup of a source it has (the screen draws the icon once
    /// that lookup answers). A window without a source, one whose lookup answered that there is
    /// none, and one with no live worker to answer it await nothing.
    pub(super) fn awaits_icon(&self, window: WindowId) -> bool {
        let Some(icon) = self.windows.get(&window) else {
            return false;
        };
        let answers = self.worker.as_ref().is_some_and(IconWorker::is_alive);
        let asked = (icon.targets.get(&icon.base))
            .is_some_and(|base| matches!(base.lookup, Lookup::Queued | Lookup::Pending(_)));
        icon.available || (answers && icon.has_source() && asked)
    }

    pub(super) fn drawn<S: UiTextureStore<Texture = T>>(
        &mut self,
        window: WindowId,
        size: IconSize,
        store: &S,
    ) -> Option<(UiImage<T>, u64)> {
        if !self.windows.get(&window)?.available {
            return None;
        }
        self.want_size(window, size);
        let icon = self.windows.get_mut(&window)?;
        let replacement = icon.replacement.is_some();
        if let Some(attempt) = &mut icon.replacement
            && attempt.failures >= 2
        {
            *attempt = UploadAttempt::default();
            if let Some(wake) = &self.wake {
                wake.ping();
            }
        }
        if let Some(target) = icon.targets.get_mut(&size) {
            target.drawn = true;
            let key = (window, size);
            if let Some((_, requests)) = &mut self.output_frame {
                requests.entry(key).or_insert(IconUse::Requested);
            }
            if matches!(target.lookup, Lookup::Found)
                && !self.rasters.contains_key(&key)
                && (replacement
                    || self
                        .gpu
                        .get(&key)
                        .is_none_or(|gpu| !store.holds(&gpu.image.texture)))
            {
                target.lookup = Lookup::Queued;
                self.queued.insert(key);
            }
        }
        let rank = |other: IconSize| (other.physical().abs_diff(size.physical()), other != size);
        let gpu = self
            .gpu
            .range((window, IconSize::MIN)..)
            .take_while(|((owner, _), _)| *owner == window)
            .filter(|(_, gpu)| store.holds(&gpu.image.texture))
            .map(|(&(_, other), _)| other)
            .min_by_key(|&other| rank(other));
        let cpu = icon
            .targets
            .keys()
            .copied()
            .filter(|&other| self.rasters.contains_key(&(window, other)))
            .min_by_key(|&other| rank(other));
        if let Some(cpu) = cpu {
            icon.targets.get_mut(&cpu).expect("resolved target").used = self.serial;
            if !replacement && gpu.is_none_or(|gpu| rank(cpu) < rank(gpu)) {
                let key = (window, cpu);
                if let Some((_, requests)) = &mut self.output_frame {
                    requests.entry(key).or_insert(IconUse::Requested);
                }
                if let Entry::Vacant(entry) = self.wanted.entry(key) {
                    entry.insert(UploadAttempt::default());
                    if let Some(wake) = &self.wake {
                        wake.ping();
                    }
                }
            }
        }
        if let Some(target) = gpu.and_then(|gpu| icon.targets.get_mut(&gpu)) {
            target.drawn = true;
            target.used = self.serial;
        }
        self.submit();
        let other = gpu?;
        if let Some((_, icons)) = &mut self.output_frame {
            let usage = if other == size {
                IconUse::Exact
            } else {
                IconUse::Fallback
            };
            let usage_in_frame = icons.entry((window, other)).or_insert(usage);
            *usage_in_frame = (*usage_in_frame).max(usage);
        }
        let gpu = self.gpu.get_mut(&(window, other))?;
        gpu.used = self.serial;
        if other == size {
            gpu.used_at_size = self.serial;
        }
        Some((gpu.image.clone(), gpu.content))
    }

    pub(super) fn uploads_wanted(&self) -> bool {
        self.wanted
            .values()
            .any(|attempt| !attempt.waiting_for_room)
    }

    fn remove_gpu(&mut self, key: Key) {
        if let Some(old) = self.gpu.remove(&key) {
            self.gpu_bytes -= old.bytes;
        }
    }

    fn remove_window_gpu(&mut self, window: WindowId) {
        self.gpu.retain(|(owner, _), icon| {
            if *owner != window {
                return true;
            }
            self.gpu_bytes -= icon.bytes;
            false
        });
    }

    fn gpu_evictions(
        &self,
        window: WindowId,
        replacement: bool,
        count: usize,
        bytes: usize,
    ) -> Option<Vec<Key>> {
        let mut count = self.gpu.len() + count;
        let mut bytes = self.gpu_bytes + bytes;
        if !replacement && count <= GPU_ENTRIES && bytes <= GPU_BYTES {
            return Some(Vec::new());
        }
        let mut evictions = Vec::new();
        let mut candidates = Vec::new();
        for (&key @ (owner, _), gpu) in &self.gpu {
            if replacement && owner == window {
                evictions.push(key);
                count -= 1;
                bytes -= gpu.bytes;
            } else {
                let visible = self.output_usage(key);
                if (visible <= Some(IconUse::Requested) && gpu.used <= self.last_upload)
                    || (owner == window
                        && visible < Some(IconUse::Exact)
                        && gpu.used_at_size <= self.last_upload)
                {
                    candidates.push((gpu.used, key, gpu.bytes));
                }
            }
        }
        candidates.sort_unstable();
        for (_, key, evicted_bytes) in candidates {
            if count <= GPU_ENTRIES && bytes <= GPU_BYTES {
                break;
            }
            evictions.push(key);
            count -= 1;
            bytes -= evicted_bytes;
        }
        (count <= GPU_ENTRIES && bytes <= GPU_BYTES).then_some(evictions)
    }

    fn replacement_rasters(&self, window: WindowId) -> Option<Vec<(Key, Arc<IconBitmap>)>> {
        let icon = &self.windows[&window];
        if !matches!(
            icon.targets.get(&icon.base)?.lookup,
            Lookup::Found | Lookup::RasterWait
        ) {
            return None;
        }
        let mut rasters = Vec::new();
        for (&size, target) in &icon.targets {
            let key = (window, size);
            if !target.drawn && !self.gpu.contains_key(&key) {
                continue;
            }
            match target.lookup {
                Lookup::Found => {
                    rasters.extend(self.rasters.get(&key).map(|bitmap| (key, bitmap.clone())))
                }
                Lookup::Missing | Lookup::RasterWait => {}
                Lookup::Queued | Lookup::Pending(_) => return None,
            }
        }
        if rasters.is_empty() {
            let key = (window, icon.base);
            rasters.push((key, self.rasters.get(&key)?.clone()));
        }
        Some(rasters)
    }

    fn upload_rasters<S: UiTextureStore<Texture = T>>(
        &mut self,
        window: WindowId,
        replacement: bool,
        rasters: &[(Key, Arc<IconBitmap>)],
        store: &mut S,
        budget: &mut UploadBudget,
        census: &Census,
    ) -> Upload {
        let bytes = rasters.iter().map(|(_, bitmap)| bitmap.rgba.len()).sum();
        let mut remaining = *budget;
        if !remaining.take(bytes) {
            return Upload::Budget;
        }
        let Some(evictions) = self.gpu_evictions(window, replacement, rasters.len(), bytes) else {
            return Upload::Capacity;
        };
        *budget = remaining;
        let mut uploaded = Vec::with_capacity(rasters.len());
        for (key, bitmap) in rasters {
            let bytes = bitmap.rgba.len();
            let counted = census.track_bytes(GPU_ICONS, bytes as u64);
            let texture = match store.upload(bitmap.width, bitmap.height, &bitmap.rgba, counted) {
                Ok(texture) => texture,
                Err(error) => {
                    tracing::debug!(%error, "an app icon's upload failed");
                    return Upload::Failed;
                }
            };
            self.serial += 1;
            uploaded.push((
                *key,
                GpuIcon {
                    image: UiImage {
                        texture,
                        size: (bitmap.width, bitmap.height),
                    },
                    content: self.serial,
                    bytes,
                    used: self.serial,
                    used_at_size: self.serial,
                },
            ));
        }
        for key in evictions {
            self.remove_gpu(key);
        }
        self.gpu.extend(uploaded);
        self.gpu_bytes += bytes;
        Upload::Uploaded
    }

    pub(super) fn upload<S: UiTextureStore<Texture = T>>(
        &mut self,
        store: &mut S,
        budget: &mut UploadBudget,
        census: &Census,
    ) -> (bool, bool) {
        let expired: Vec<_> = self
            .gpu
            .iter()
            .filter(|(_, gpu)| !store.holds(&gpu.image.texture))
            .map(|(&key, _)| key)
            .collect();
        for key @ (window, _) in expired {
            self.remove_gpu(key);
            if self.windows[&window].replacement.is_none() {
                self.wanted.entry(key).or_default();
            }
        }
        let mut drawn = false;
        let mut left = false;
        let replacing: Vec<_> = self
            .windows
            .iter()
            .filter_map(|(&window, icon)| {
                icon.replacement
                    .filter(|attempt| attempt.failures < 2)
                    .map(|attempt| (window, attempt))
            })
            .collect();
        for (window, mut attempt) in replacing {
            let Some(rasters) = self.replacement_rasters(window) else {
                continue;
            };
            let result = self.upload_rasters(window, true, &rasters, store, budget, census);
            let replacement = if result == Upload::Uploaded {
                drawn = true;
                None
            } else {
                left |= attempt.defer(result);
                Some(attempt)
            };
            self.windows
                .get_mut(&window)
                .expect("replacing window")
                .replacement = replacement;
        }
        for (key @ (window, _), mut attempt) in std::mem::take(&mut self.wanted) {
            if self.gpu.contains_key(&key) {
                continue;
            }
            let Some(bitmap) = self.rasters.get(&key).cloned() else {
                continue;
            };
            let result =
                self.upload_rasters(window, false, &[(key, bitmap)], store, budget, census);
            if result == Upload::Uploaded {
                drawn = true;
            } else {
                left |= attempt.defer(result);
                if attempt.failures < 2 {
                    self.wanted.insert(key, attempt);
                }
            }
        }
        self.last_upload = self.serial;
        self.retry_rasters();
        (drawn, left)
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
