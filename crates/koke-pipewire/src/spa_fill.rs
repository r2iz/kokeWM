// SPDX-License-Identifier: GPL-3.0-or-later
//! The one place koke-pipewire touches PipeWire's raw buffers (ADR-014, M3-0 addendum 2 and
//! M3 P5 addendum; m3-plan 4.1): it gives each buffer PipeWire adds the memory kokeWM made
//! for it, takes the buffers the consumer gave back, and writes a drawn frame's chunks and
//! metadata (sequence, time, damage, transform, and the cursor with its image) before it
//! queues the buffer and starts a graph cycle, whose end it hears of.
//!
//! pipewire-rs hands a buffer out as a raw `pw_buffer` pointer (its `add_buffer` and
//! `remove_buffer` events, `dequeue_raw_buffer`), and its safe `Buffer` queues itself when
//! dropped, which cannot hold a buffer while the GPU draws into it. The pointers never leave
//! this module: [`BufferTable`] keeps each from its `add_buffer` event to its
//! `remove_buffer` event, the span PipeWire keeps it valid in, and the rest of the crate
//! names buffers by [`BufferId`](crate::BufferId). Nor has pipewire-rs's listener the end of a
//! cycle ([`CycleEnds`]).
//!
//! Each unsafe block does one operation: a whole struct read or written through a raw
//! pointer (never a Rust reference into PipeWire's memory, which the consumer's process
//! maps too), or one call of PipeWire's C API. Nothing here panics: the callbacks run under
//! pipewire-rs's `extern "C"` functions.

use std::cell::RefCell;
use std::ffi::c_void;
use std::os::fd::AsRawFd as _;
use std::ptr::NonNull;
use std::rc::Rc;

use pipewire::spa::sys as spa_sys;
use pipewire::stream::{Stream, StreamListener};
use pipewire::sys as pw_sys;

use crate::BufferId;
use crate::alloc::BufferMemory;
use crate::cursor::CursorMeta;
use crate::format::Memory;
use crate::stream::Shared;

/// The buffers PipeWire added to a stream and not removed yet, with their memory.
#[derive(Debug, Default)]
pub(crate) struct BufferTable {
    entries: Vec<Entry>,
}

#[derive(Debug)]
struct Entry {
    id: BufferId,
    /// Valid from the `add_buffer` event that gave it to the `remove_buffer` event that
    /// takes it back (the entry is removed then).
    raw: NonNull<pw_sys::pw_buffer>,
    /// The descriptors PipeWire shares with the consumer: open while the buffer lives.
    memory: BufferMemory,
    /// The bytes each plane holds.
    plane_size: u32,
    /// The stream gave it out (it is free to draw into, or being drawn into).
    dequeued: bool,
    /// The sequence number of the frame it was last queued with.
    frame: Option<u64>,
    /// A consumer began to read it since then.
    read: bool,
}

/// The id of a cursor that is on the frame (0 is invalid: no cursor; Mutter's is 1 too).
const CURSOR_ID: u32 = 1;
/// The bytes of a cursor meta's header: where its bitmap's header starts.
const CURSOR_HEAD: u32 = std::mem::size_of::<spa_sys::spa_meta_cursor>() as u32;
/// The bytes of a bitmap's header: where its pixels start.
const BITMAP_HEAD: u32 = std::mem::size_of::<spa_sys::spa_meta_bitmap>() as u32;

/// What a drawn frame tells its consumer.
#[derive(Debug)]
pub(crate) struct FrameFill<'a> {
    pub(crate) seq: u64,
    /// When it was shown, in nanoseconds of the monotonic clock.
    pub(crate) pts: i64,
    /// What changed (x, y, width, height); empty when nothing did.
    pub(crate) damage: &'a [(i32, i32, u32, u32)],
    /// `SPA_META_TRANSFORMATION_*`.
    pub(crate) transform: u32,
    /// The cursor, if one is told.
    pub(crate) cursor: Option<&'a CursorMeta>,
}

impl BufferTable {
    /// How many buffers there are.
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// The buffers the app has: free, or drawn into.
    pub(crate) fn out(&self) -> impl Iterator<Item = BufferId> {
        let out = self.entries.iter().filter(|e| e.dequeued && !e.read);
        out.map(|e| e.id)
    }

    /// Whether the app may draw into the buffer `id`, which it has: no consumer reads it. One
    /// that is read is the app's again once it is [`done`](Self::done).
    pub(crate) fn claim(&mut self, id: BufferId) -> bool {
        let mut out = self.entries.iter_mut().filter(|e| e.dequeued && !e.read);
        let Some(entry) = out.find(|e| e.id == id) else {
            return false;
        };
        entry.read = is_read(entry.raw);
        !entry.read
    }

    /// The buffers not to be [claimed](Self::claim) that no consumer reads any more: the app's
    /// from now on.
    pub(crate) fn done(&mut self) -> Vec<BufferId> {
        let read = self.entries.iter_mut().filter(|e| e.read);
        let done = read.filter(|e| !is_read(e.raw));
        done.map(|e| {
            e.read = false;
            e.id
        })
        .collect()
    }

    /// The memory of the buffer `id`.
    pub(crate) fn memory(&self, id: BufferId) -> Option<&BufferMemory> {
        self.entries.iter().find(|e| e.id == id).map(|e| &e.memory)
    }
}

/// Listens to `stream`'s buffers for `shared`: each buffer PipeWire adds gets the memory
/// `Shared::make_buffer` makes (a buffer without is left without data, which fails the
/// negotiation), and each it removes is forgotten.
pub(crate) fn listen(
    stream: &Stream,
    shared: Rc<RefCell<Shared>>,
) -> Result<StreamListener<Rc<RefCell<Shared>>>, pipewire::Error> {
    stream
        .add_local_listener_with_user_data(shared)
        .add_buffer(|_, shared, raw| {
            let Some(raw) = NonNull::new(raw) else {
                return;
            };
            let mut shared = shared.borrow_mut();
            let Some((id, memory, plane_size)) = shared.make_buffer() else {
                return;
            };
            if give_memory(raw, &memory, plane_size) {
                shared.table.entries.push(Entry {
                    id,
                    raw,
                    memory,
                    plane_size,
                    dequeued: false,
                    frame: None,
                    read: false,
                });
                shared.buffer_added(id);
            } else {
                tracing::warn!("a PipeWire buffer has fewer planes than its memory");
            }
        })
        .remove_buffer(|_, shared, raw| {
            let mut shared = shared.borrow_mut();
            let Some(index) = shared
                .table
                .entries
                .iter()
                .position(|e| e.raw.as_ptr() == raw)
            else {
                return;
            };
            let entry = shared.table.entries.remove(index);
            shared.buffer_removed(entry.id);
        })
        .register()
}

/// The `spa_buffer` of the buffer `raw`, and a copy of it; `None` if it has none.
fn spa_buffer_of(
    raw: NonNull<pw_sys::pw_buffer>,
) -> Option<(*mut spa_sys::spa_buffer, spa_sys::spa_buffer)> {
    // SAFETY: `raw` is a `pw_buffer` of a live stream, between its `add_buffer` and
    // `remove_buffer` events (the callers' contract, kept by `BufferTable`): PipeWire made it
    // and keeps it allocated and aligned. It is copied out by value; no reference is made.
    let pw_buffer = unsafe { raw.as_ptr().read() };
    let buffer = pw_buffer.buffer;
    if buffer.is_null() {
        return None;
    }
    // SAFETY: `buffer` is the non-null `spa_buffer` of that `pw_buffer`, which PipeWire keeps
    // as long as the `pw_buffer`. Copied out by value.
    Some((buffer, unsafe { buffer.read() }))
}

/// Gives the buffer `raw` (just added) the planes of `memory`, each of `plane_size` bytes.
/// A LINEAR dmabuf is said to be mappable (a consumer may read it as a memfd). It is marked as
/// no frame until one is queued in it: a consumer that was given a buffer of the format before
/// may read this one in its place. False (nothing written) if the buffer has fewer data than
/// `memory` has planes.
fn give_memory(raw: NonNull<pw_sys::pw_buffer>, memory: &BufferMemory, plane_size: u32) -> bool {
    let data_type = match memory.memory {
        Memory::Dmabuf { .. } => spa_sys::SPA_DATA_DmaBuf,
        Memory::Memfd => spa_sys::SPA_DATA_MemFd,
    };
    let flags = data_flags(memory.memory);
    let Some((buffer_ptr, buffer)) = spa_buffer_of(raw) else {
        return false;
    };
    let datas = buffer.datas;
    if datas.is_null() || (buffer.n_datas as usize) < memory.planes.len() {
        return false;
    }
    for (i, plane) in memory.planes.iter().enumerate() {
        let place = datas.wrapping_add(i);
        // SAFETY: `i < n_datas` (checked above): `place` is one of the buffer's `spa_data`,
        // which PipeWire made with it and leaves to the allocating producer in its
        // `add_buffer` event (this call's). Copied out by value.
        let mut data = unsafe { place.read() };
        data.type_ = data_type;
        data.flags = flags;
        data.fd = i64::from(plane.fd.as_raw_fd());
        data.mapoffset = 0;
        data.maxsize = plane_size;
        data.data = std::ptr::null_mut();
        // SAFETY: the same `spa_data`, written back whole (its `chunk` pointer as it was).
        // The descriptor written stays open in the stream's `BufferTable` until the buffer's
        // `remove_buffer` event, as long as PipeWire may use it.
        unsafe { place.write(data) };
        if !data.chunk.is_null() {
            let empty = spa_sys::spa_chunk {
                offset: 0,
                size: 0,
                stride: 0,
                flags: spa_sys::SPA_CHUNK_FLAG_CORRUPTED.cast_signed(),
            };
            // SAFETY: the data's non-null `chunk`, PipeWire's, of a buffer in its `add_buffer`
            // event, which only the producer writes. Written whole.
            unsafe { data.chunk.write(empty) };
        }
    }
    let header = spa_sys::spa_meta_header {
        flags: spa_sys::SPA_META_HEADER_FLAG_CORRUPTED,
        offset: 0,
        pts: 0,
        dts_offset: 0,
        seq: 0,
    };
    write_header(buffer_ptr, header);
    true
}

/// DRM's LINEAR modifier.
const LINEAR: u64 = 0;

/// What a producer that has a buffer counts for in its busy metadata
/// (`pw_stream_dequeue_buffer`).
const PRODUCER: u32 = 1;

/// The flags of the data of a buffer in `memory`: read and written, and mappable with a
/// plain mmap when it is a memfd or a LINEAR dmabuf (PipeWire maps a dmabuf for a consumer
/// that maps its buffers only if it is said to be).
fn data_flags(memory: Memory) -> u32 {
    match memory {
        Memory::Memfd | Memory::Dmabuf { modifier: LINEAR } => {
            spa_sys::SPA_DATA_FLAG_READWRITE | spa_sys::SPA_DATA_FLAG_MAPPABLE
        }
        Memory::Dmabuf { .. } => spa_sys::SPA_DATA_FLAG_READWRITE,
    }
}

/// Takes the buffers that came back to `stream` and no consumer reads any more: their ids, now
/// free to draw into.
pub(crate) fn dequeue_all(
    stream: &Stream,
    table: &mut BufferTable,
) -> Vec<(BufferId, Option<u64>)> {
    let mut freed = Vec::new();
    for _ in 0..table.len() {
        // SAFETY: `stream` is a live stream, on its loop's thread. The pointer returned is a
        // buffer it holds (or null), which this table knows from its `add_buffer` event.
        let raw = unsafe { stream.dequeue_raw_buffer() };
        if raw.is_null() {
            // None came back, or a consumer still reads the first: that one is the last now.
            continue;
        }
        match table.entries.iter_mut().find(|e| e.raw.as_ptr() == raw) {
            Some(entry) => {
                entry.dequeued = true;
                freed.push((entry.id, entry.frame));
            }
            None => {
                // Not one of ours (it cannot be): give it back as it is.
                // SAFETY: `raw` was dequeued from `stream` just now.
                unsafe { stream.queue_raw_buffer(raw) };
                break;
            }
        }
    }
    freed
}

/// Whether a consumer reads the buffer `raw`, which its producer has. (Without the metadata that
/// tells so, none is known to.)
fn is_read(raw: NonNull<pw_sys::pw_buffer>) -> bool {
    let Some((buffer, _)) = spa_buffer_of(raw) else {
        return false;
    };
    let size = std::mem::size_of::<spa_sys::spa_meta_busy>();
    // SAFETY: a live buffer's `spa_buffer` (above), whose metas this searches.
    let busy = unsafe { spa_sys::spa_buffer_find_meta_data(buffer, spa_sys::SPA_META_Busy, size) };
    if busy.is_null() {
        return false;
    }
    let count = busy
        .wrapping_byte_add(std::mem::offset_of!(spa_sys::spa_meta_busy, count))
        .cast::<u32>();
    if !count.is_aligned() {
        return false;
    }
    // SAFETY: the count (aligned, checked above) of a busy meta of at least its size, in memory
    // mapped as long as the buffer lives. The consumers change it: read once, by value.
    let count = unsafe { count.read_volatile() };
    count > PRODUCER
}

/// Writes `fill` into the free buffer `id` (its chunks span its planes) and queues it: the
/// next cycle ([`trigger`]) of `stream` hands it over. False if `id` is not a free buffer, or one
/// [found to be read](BufferTable::claim).
pub(crate) fn queue(
    stream: &Stream,
    table: &mut BufferTable,
    id: BufferId,
    fill: &FrameFill<'_>,
) -> bool {
    let Some(entry) = table
        .entries
        .iter_mut()
        .find(|e| e.id == id && e.dequeued && !e.read)
    else {
        return false;
    };
    let raw = entry.raw;
    let Some((buffer_ptr, buffer)) = spa_buffer_of(raw) else {
        return false;
    };
    let datas = buffer.datas;
    if datas.is_null() || (buffer.n_datas as usize) < entry.memory.planes.len() {
        return false;
    }
    for (i, plane) in entry.memory.planes.iter().enumerate() {
        // SAFETY: `i < n_datas` (checked above): one of the buffer's `spa_data`, which a
        // dequeued buffer's producer may read. Copied out by value.
        let data = unsafe { datas.wrapping_add(i).read() };
        if data.chunk.is_null() {
            continue;
        }
        let chunk = spa_sys::spa_chunk {
            offset: plane.offset,
            size: entry.plane_size,
            stride: i32::try_from(plane.stride).unwrap_or(i32::MAX),
            flags: 0,
        };
        // SAFETY: the data's non-null `chunk`, PipeWire's, which the producer of a dequeued
        // buffer writes before queueing it (the consumer reads it after). Written whole.
        unsafe { data.chunk.write(chunk) };
    }
    let header = spa_sys::spa_meta_header {
        flags: 0,
        offset: 0,
        pts: fill.pts,
        dts_offset: 0,
        seq: fill.seq,
    };
    write_header(buffer_ptr, header);
    let transform_size = std::mem::size_of::<spa_sys::spa_meta_videotransform>();
    // SAFETY: as the header's lookup.
    let transform = unsafe {
        spa_sys::spa_buffer_find_meta_data(
            buffer_ptr,
            spa_sys::SPA_META_VideoTransform,
            transform_size,
        )
    };
    if !transform.is_null() {
        let value = spa_sys::spa_meta_videotransform {
            transform: fill.transform,
        };
        // SAFETY: a transform meta of at least its size, as the header. Written whole.
        unsafe {
            transform
                .cast::<spa_sys::spa_meta_videotransform>()
                .write_unaligned(value)
        };
    }
    write_damage(buffer_ptr, fill.damage);
    if let Some(cursor) = fill.cursor {
        write_cursor(buffer_ptr, cursor);
    }
    entry.dequeued = false;
    entry.frame = Some(fill.seq);
    let size = raw
        .as_ptr()
        .wrapping_byte_add(std::mem::offset_of!(pw_sys::pw_buffer, size))
        .cast::<u64>();
    // SAFETY: the `size` of a buffer this stream gave out (`dequeued`) and not queued since,
    // which is its producer's to write until then ([`frames_left`] is the sum of them).
    unsafe { size.write(1) };
    // SAFETY: the same buffer.
    unsafe { stream.queue_raw_buffer(raw.as_ptr()) };
    true
}

/// Writes `header` into the header meta of `buffer` (the live `spa_buffer` of a buffer just
/// added, or dequeued), if it has one.
fn write_header(buffer: *mut spa_sys::spa_buffer, header: spa_sys::spa_meta_header) {
    let size = std::mem::size_of::<spa_sys::spa_meta_header>();
    // SAFETY: `buffer` is a live `spa_buffer` (the caller's); SPA's lookup walks its metas and
    // returns the data of one of at least `size` bytes, or null.
    let meta =
        unsafe { spa_sys::spa_buffer_find_meta_data(buffer, spa_sys::SPA_META_Header, size) };
    if meta.is_null() {
        return;
    }
    // SAFETY: a header meta of at least its size (the lookup's guarantee), in the buffer's
    // metadata, which its producer writes before it queues the buffer. Written whole.
    unsafe {
        meta.cast::<spa_sys::spa_meta_header>()
            .write_unaligned(header)
    };
}

/// Writes `damage` into the damage meta of `buffer` (a dequeued buffer's live
/// `spa_buffer`), as many regions as it holds (their bounding box if more), ended by an
/// empty region when room is left.
fn write_damage(buffer: *mut spa_sys::spa_buffer, damage: &[(i32, i32, u32, u32)]) {
    // SAFETY: `buffer` is a live `spa_buffer` (the caller's); SPA's lookup walks its metas
    // and returns the damage meta's header, or null.
    let meta = unsafe { spa_sys::spa_buffer_find_meta(buffer, spa_sys::SPA_META_VideoDamage) };
    if meta.is_null() {
        return;
    }
    // SAFETY: the non-null meta header the lookup returned, in the buffer's metadata.
    // Copied out by value.
    let meta = unsafe { meta.read() };
    if meta.data.is_null() {
        return;
    }
    let room = meta.size as usize / std::mem::size_of::<spa_sys::spa_meta_region>();
    let regions = meta.data.cast::<spa_sys::spa_meta_region>();
    let written = damage_regions(damage, room);
    let end = (written.len() < room).then_some((0, 0, 0, 0));
    for (i, (x, y, width, height)) in written.into_iter().chain(end).enumerate() {
        let region = spa_sys::spa_meta_region {
            region: spa_sys::spa_region {
                position: spa_sys::spa_point { x, y },
                size: spa_sys::spa_rectangle { width, height },
            },
        };
        // SAFETY: `i < room`: the meta's data holds `room` regions (its `size`), which the
        // producer of a dequeued buffer writes. Written whole.
        unsafe { regions.wrapping_add(i).write_unaligned(region) };
    }
}

/// A cursor image's bitmap header and its pixels.
type BitmapLayout<'a> = (spa_sys::spa_meta_bitmap, &'a [u8]);

/// What a cursor metadata of `room` bytes holds for `cursor`: its header, then the
/// bitmap's header and its pixels when the cursor carries an image that fits. `None` when
/// the metadata cannot hold even its header.
fn cursor_layout(
    cursor: &CursorMeta,
    room: usize,
) -> Option<(spa_sys::spa_meta_cursor, Option<BitmapLayout<'_>>)> {
    let head = std::mem::size_of::<spa_sys::spa_meta_cursor>();
    if room < head {
        return None;
    }
    let point = |(x, y): (i32, i32)| spa_sys::spa_point { x, y };
    let (position, hotspot, bitmap) = match cursor {
        CursorMeta::Off => {
            let off = spa_sys::spa_meta_cursor {
                id: 0,
                flags: 0,
                position: point((0, 0)),
                hotspot: point((0, 0)),
                bitmap_offset: 0,
            };
            return Some((off, None));
        }
        CursorMeta::On {
            position,
            hotspot,
            bitmap,
        } => (*position, *hotspot, bitmap.as_ref()),
    };
    let bitmap_head = std::mem::size_of::<spa_sys::spa_meta_bitmap>();
    let image = bitmap
        .filter(|b| b.is_carried() && head + bitmap_head + b.pixels.len() <= room)
        .map(|b| {
            let header = spa_sys::spa_meta_bitmap {
                format: spa_sys::SPA_VIDEO_FORMAT_RGBA,
                size: spa_sys::spa_rectangle {
                    width: b.width,
                    height: b.height,
                },
                stride: i32::try_from(b.stride()).unwrap_or(0),
                // An invisible cursor's bitmap has no data.
                offset: if b.pixels.is_empty() { 0 } else { BITMAP_HEAD },
            };
            (header, &*b.pixels)
        });
    let header = spa_sys::spa_meta_cursor {
        id: CURSOR_ID,
        flags: 0,
        position: point(position),
        hotspot: point(hotspot),
        bitmap_offset: if image.is_some() { CURSOR_HEAD } else { 0 },
    };
    Some((header, image))
}

/// Writes `cursor` into the cursor meta of `buffer` (a dequeued buffer's live
/// `spa_buffer`): its header, then its image's when it carries one that fits.
fn write_cursor(buffer: *mut spa_sys::spa_buffer, cursor: &CursorMeta) {
    // SAFETY: `buffer` is a live `spa_buffer` (the caller's); SPA's lookup walks its metas
    // and returns the cursor meta's header, or null.
    let meta = unsafe { spa_sys::spa_buffer_find_meta(buffer, spa_sys::SPA_META_Cursor) };
    if meta.is_null() {
        return;
    }
    // SAFETY: the non-null meta header the lookup returned, in the buffer's metadata.
    // Copied out by value.
    let meta = unsafe { meta.read() };
    if meta.data.is_null() {
        return;
    }
    let room = meta.size as usize;
    let Some((header, image)) = cursor_layout(cursor, room) else {
        return;
    };
    let data = meta.data.cast::<u8>();
    // SAFETY: the meta's data holds `room` bytes (its `size`), at least a cursor header
    // (`cursor_layout`'s guarantee), which the producer of a dequeued buffer writes.
    // Written whole.
    unsafe {
        data.cast::<spa_sys::spa_meta_cursor>()
            .write_unaligned(header)
    };
    let Some((bitmap, pixels)) = image else {
        return;
    };
    let bitmap_at = data.wrapping_add(CURSOR_HEAD as usize);
    // SAFETY: `cursor_layout` gives an image only when the cursor header, the bitmap header
    // and the pixels fit in the `room` bytes: the bitmap header lies right after the
    // cursor's (its `bitmap_offset`), within the meta's data. Written whole.
    unsafe {
        bitmap_at
            .cast::<spa_sys::spa_meta_bitmap>()
            .write_unaligned(bitmap)
    };
    if pixels.is_empty() {
        return;
    }
    // SAFETY: the pixels go right after the bitmap header (its `offset`), and fit in the
    // meta's data with both headers (`cursor_layout`'s check). The source is kokeWM's own
    // slice, which cannot overlap PipeWire's metadata.
    unsafe {
        std::ptr::copy_nonoverlapping(
            pixels.as_ptr(),
            bitmap_at.wrapping_add(BITMAP_HEAD as usize),
            pixels.len(),
        )
    };
}

/// Whether `stream` drives its graph: its cycles are its own to start.
pub(crate) fn is_driving(stream: &Stream) -> bool {
    // SAFETY: `stream` is a live stream on its loop's thread; this only reads its state.
    unsafe { pw_sys::pw_stream_is_driving(stream.as_raw_ptr()) }
}

/// Starts a cycle of the graph `stream` drives: the last frame it handed over gives its buffer
/// back, and the next one queued is handed over, by the time this returns. The other nodes
/// follow, and [`CycleEnds`] tells of the end.
pub(crate) fn trigger(stream: &Stream) {
    // SAFETY: `stream` is a connected stream on its loop's thread (which is its data loop too:
    // no `RT_PROCESS`), and nothing its callbacks borrow is borrowed (the callers' part).
    unsafe { pw_sys::pw_stream_trigger_process(stream.as_raw_ptr()) };
}

/// How many frames `stream`'s last cycle left queued: more, if none has run since a flush or
/// that is not known.
pub(crate) fn frames_left(stream: &Stream) -> u64 {
    stream.time().map_or(u64::MAX, |time| time.queued())
}

/// Tells a stream's `Shared` of the end of each cycle ([`trigger`]) while it lives. To be
/// dropped before the stream is.
pub(crate) struct CycleEnds {
    /// In PipeWire's list of the stream's listeners; from a `Box`.
    hook: NonNull<spa_sys::spa_hook>,
    /// What the hook's calls read.
    _events: Box<pw_sys::pw_stream_events>,
    _shared: Rc<RefCell<Shared>>,
}

impl CycleEnds {
    pub(crate) fn listen(stream: &Stream, shared: Rc<RefCell<Shared>>) -> Self {
        let events = Box::new(pw_sys::pw_stream_events {
            version: pw_sys::PW_VERSION_STREAM_EVENTS,
            destroy: None,
            state_changed: None,
            control_info: None,
            io_changed: None,
            param_changed: None,
            add_buffer: None,
            remove_buffer: None,
            process: None,
            drained: None,
            command: None,
            trigger_done: Some(cycle_ended),
        });
        let nowhere = std::ptr::null_mut();
        let hook = NonNull::from(Box::leak(Box::new(spa_sys::spa_hook {
            link: spa_sys::spa_list {
                next: nowhere,
                prev: nowhere,
            },
            cb: spa_sys::spa_callbacks {
                funcs: std::ptr::null(),
                data: std::ptr::null_mut(),
            },
            removed: None,
            priv_: std::ptr::null_mut(),
        })));
        let data = Rc::as_ptr(&shared).cast_mut().cast::<c_void>();
        // SAFETY: `stream` is a live stream on its loop's thread. The hook, the events and what
        // `data` points to live as long as the returned value, whose drop takes the hook out.
        unsafe {
            pw_sys::pw_stream_add_listener(stream.as_raw_ptr(), hook.as_ptr(), &*events, data);
        }
        Self {
            hook,
            _events: events,
            _shared: shared,
        }
    }
}

impl Drop for CycleEnds {
    fn drop(&mut self) {
        // SAFETY: the hook is from a `Box` leaked in `listen`, and freed nowhere else; PipeWire
        // calls through it on this thread only, so that no call is under way.
        let hook = unsafe { Box::from_raw(self.hook.as_ptr()) };
        pipewire::spa::utils::hook::remove(*hook);
    }
}

/// PipeWire's `trigger_done` event, on the stream's loop (the stream asks for no call on the
/// data thread).
unsafe extern "C" fn cycle_ended(data: *mut c_void) {
    // SAFETY: `data` is the `RefCell<Shared>` of the `CycleEnds` whose hook this is called
    // through, which keeps it alive.
    let shared = unsafe { &*data.cast::<RefCell<Shared>>().cast_const() };
    if let Ok(mut shared) = shared.try_borrow_mut() {
        shared.cycle_ended();
    }
}

/// The damage regions a meta of `room` regions holds: `damage` itself if it fits, else its
/// bounding box (the consumer redraws a little more, never less).
fn damage_regions(damage: &[(i32, i32, u32, u32)], room: usize) -> Vec<(i32, i32, u32, u32)> {
    if damage.len() <= room {
        return damage.to_vec();
    }
    if room == 0 {
        return Vec::new();
    }
    let left = damage.iter().map(|d| d.0).min().unwrap_or(0);
    let top = damage.iter().map(|d| d.1).min().unwrap_or(0);
    let right = damage
        .iter()
        .map(|d| i64::from(d.0) + i64::from(d.2))
        .max()
        .unwrap_or(0);
    let bottom = damage
        .iter()
        .map(|d| i64::from(d.1) + i64::from(d.3))
        .max()
        .unwrap_or(0);
    let span = |from: i32, to: i64| u32::try_from(to - i64::from(from)).unwrap_or(u32::MAX);
    vec![(left, top, span(left, right), span(top, bottom))]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cursor::CursorBitmap;

    /// A cursor's header: its id, position, hotspot and bitmap's offset.
    fn head(cursor: &spa_sys::spa_meta_cursor) -> (u32, (i32, i32), (i32, i32), u32) {
        (
            cursor.id,
            (cursor.position.x, cursor.position.y),
            (cursor.hotspot.x, cursor.hotspot.y),
            cursor.bitmap_offset,
        )
    }

    /// A bitmap's header: its format, size, stride and data's offset.
    fn bitmap(bitmap: &spa_sys::spa_meta_bitmap) -> (u32, (u32, u32), i32, u32) {
        (
            bitmap.format,
            (bitmap.size.width, bitmap.size.height),
            bitmap.stride,
            bitmap.offset,
        )
    }

    const ROOM: usize = 28 + 20 + 64;

    /// A memfd and a LINEAR dmabuf are mappable; a tiled one is not (its pixels are not
    /// rows).
    #[test]
    fn linear_memory_is_said_to_be_mappable() {
        let mappable = |memory| data_flags(memory) & spa_sys::SPA_DATA_FLAG_MAPPABLE != 0;
        assert!(mappable(Memory::Memfd));
        assert!(mappable(Memory::Dmabuf { modifier: 0 }));
        assert!(!mappable(Memory::Dmabuf {
            modifier: 0x0100_0000_0000_0009
        }));
        assert_eq!(
            data_flags(Memory::Dmabuf {
                modifier: 0x0100_0000_0000_0009
            }),
            spa_sys::SPA_DATA_FLAG_READWRITE
        );
    }

    /// The cursor's metadata as Mutter writes it: an invalid id off the frame; on it, its
    /// position and hotspot, with the image after the headers (RGBA) on the frames it
    /// changed; an invisible cursor's bitmap has no data; an image that does not fit is
    /// left out (the consumer keeps the last one).
    #[test]
    fn the_cursor_metadata_holds_the_position_the_hotspot_and_a_changed_image() {
        let (off, none) = cursor_layout(&CursorMeta::Off, ROOM).expect("a header");
        assert_eq!(head(&off), (0, (0, 0), (0, 0), 0));
        assert!(none.is_none());

        let on = |bitmap| CursorMeta::On {
            position: (100, -3),
            hotspot: (4, 6),
            bitmap,
        };
        let moved_meta = on(None);
        let (moved, none) = cursor_layout(&moved_meta, ROOM).expect("a header");
        assert_eq!(head(&moved), (1, (100, -3), (4, 6), 0));
        assert!(none.is_none());

        let pixels: Vec<u8> = (0..16).collect();
        let image = CursorBitmap {
            width: 2,
            height: 2,
            pixels: pixels.clone().into(),
        };
        let changed_meta = on(Some(image));
        let (changed, image) = cursor_layout(&changed_meta, ROOM).expect("a header");
        assert_eq!(head(&changed), (1, (100, -3), (4, 6), 28));
        let (header, data) = image.expect("the image");
        assert_eq!(
            bitmap(&header),
            (spa_sys::SPA_VIDEO_FORMAT_RGBA, (2, 2), 8, 20)
        );
        assert_eq!(data, pixels);

        let hidden_meta = on(Some(CursorBitmap::invisible()));
        let (hidden, image) = cursor_layout(&hidden_meta, ROOM).expect("a header");
        assert_eq!(head(&hidden).3, 28);
        let (header, data) = image.expect("an invisible image");
        assert_eq!(
            bitmap(&header),
            (spa_sys::SPA_VIDEO_FORMAT_RGBA, (0, 0), 0, 0)
        );
        assert!(data.is_empty());

        let large = CursorBitmap {
            width: 8,
            height: 8,
            pixels: vec![0; 256].into(),
        };
        let large_meta = on(Some(large));
        let (kept, image) = cursor_layout(&large_meta, ROOM).expect("a header");
        assert_eq!(
            head(&kept),
            (1, (100, -3), (4, 6), 0),
            "the last image kept"
        );
        assert!(image.is_none());

        assert!(
            cursor_layout(&on(None), 27).is_none(),
            "no room for the header"
        );
    }

    /// The transparent image (told while the frames' pixels hold the cursor) is a bitmap of
    /// one RGBA pixel after the headers, its four bytes zero; the hotspot is its corner.
    #[test]
    fn the_transparent_image_is_a_bitmap_of_one_clear_pixel() {
        let meta = CursorMeta::On {
            position: (100, -3),
            hotspot: (0, 0),
            bitmap: Some(CursorBitmap::transparent()),
        };
        let (cursor, image) = cursor_layout(&meta, ROOM).expect("a header");
        assert_eq!(head(&cursor), (1, (100, -3), (0, 0), 28));
        let (header, data) = image.expect("the transparent image");
        assert_eq!(
            bitmap(&header),
            (spa_sys::SPA_VIDEO_FORMAT_RGBA, (1, 1), 4, 20)
        );
        assert_eq!(data, [0; 4]);
    }

    #[test]
    fn damage_that_does_not_fit_is_its_bounding_box() {
        let damage = [(10, 20, 5, 5), (100, 0, 10, 40), (0, 30, 1, 1)];
        assert_eq!(damage_regions(&damage, 16), damage);
        assert_eq!(damage_regions(&damage, 2), [(0, 0, 110, 40)]);
        assert_eq!(damage_regions(&damage, 0), []);
        assert_eq!(damage_regions(&[], 4), []);
    }
}
