// SPDX-License-Identifier: GPL-3.0-or-later
//! A connection to PipeWire and the video streams kokeWM produces on it (m3-plan 3 の 18,
//! 4.4).
//!
//! - [`PipeWire`] connects to the socket the app names and runs on the app's own loop:
//!   the app watches [`PipeWire::fd`] and calls [`PipeWire::dispatch`] when it is readable.
//!   No thread of kokeWM's is added.
//! - A [`VideoStream`] is a source node that drives its own graph cycles. It offers the
//!   app's formats ([`StreamOffer`]), fixes a dmabuf modifier by allocating, makes the
//!   memory of each buffer PipeWire adds through the app's [`BufferAllocator`], and tells
//!   the app what happened ([`StreamEvent`]): the node is ready, a format was taken, a
//!   buffer was added, freed or removed. The app draws into a free buffer and hands it back
//!   with [`VideoStream::queue`]; each queued frame gets the next sequence number.

use std::cell::RefCell;
use std::io::{Error, ErrorKind};
use std::os::fd::{BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use pipewire::context::ContextRc;
use pipewire::core::CoreRc;
use pipewire::loop_::LoopRc;
use pipewire::properties::properties;
use pipewire::spa::pod::Pod;
use pipewire::spa::utils::Direction;
use pipewire::stream::{StreamFlags, StreamListener, StreamRc, StreamState};

use crate::alloc::{BufferAllocator, BufferMemory};
use crate::cursor::CursorMeta;
use crate::format::{self, Memory, Negotiated, StreamOffer, VideoFormat};
use crate::spa_fill::{self, BufferTable, FrameFill};
use crate::{BufferId, PipeWireRemote, StreamError};

/// The configuration a client of PipeWire reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientConfig {
    /// PipeWire's own choice (`client.conf`, where `PIPEWIRE_CONFIG_DIR` or the standard
    /// directories put it).
    Default,
    /// This file (a test's minimal one).
    File(PathBuf),
}

/// What happened to a stream.
#[derive(Debug)]
pub enum StreamEvent {
    /// The node is in the graph: consumers find it by this id.
    Ready {
        /// The node's id.
        node: u32,
    },
    /// The consumer took this format; the buffers follow.
    Format(VideoFormat),
    /// The previous format and all of its buffers have been retired.
    FormatLost,
    /// A buffer was made: duplicates of its memory's descriptors, to draw or write into.
    Added {
        /// The buffer.
        id: BufferId,
        /// Its memory.
        memory: BufferMemory,
    },
    /// The buffer is free: the app may draw into it and queue it.
    Free(BufferId),
    /// The buffer is gone (a new format, the end).
    Removed(BufferId),
    /// The consumer started taking frames.
    Streaming,
    /// The consumer stopped taking frames for now.
    Paused,
    /// The stream carries no more frames (an error, or the consumer or daemon left).
    Ended(String),
}

/// What a frame tells its consumer besides its pixels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameMeta {
    /// When its contents were shown, in nanoseconds of the monotonic clock.
    pub pts_ns: i64,
    /// What changed since the stream's previous frame (x, y, width, height), or more.
    pub damage: Vec<(i32, i32, u32, u32)>,
    /// How the frame is turned: the consumer turns it back
    /// (`SPA_META_TRANSFORMATION_*`, wl_output's numbering).
    pub transform: u32,
    /// The cursor, for a consumer that draws it itself (a stream offered with
    /// [`StreamOffer::cursor`]); `None`: no cursor is told.
    pub cursor: Option<CursorMeta>,
}

/// A connection to a PipeWire daemon, on the app's loop.
pub struct PipeWire {
    // Dropped in this order: the core's listener before the core (`pw_core_disconnect`
    // frees the list the listener's hook is linked into), the core before the context
    // before the loop.
    _core_listener: pipewire::core::Listener,
    core: CoreRc,
    _context: ContextRc,
    main_loop: LoopRc,
    broken: Rc<RefCell<Option<String>>>,
}

impl std::fmt::Debug for PipeWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PipeWire").finish_non_exhaustive()
    }
}

impl PipeWire {
    /// Connects to the daemon at `remote`, reading `config`. Never to another socket.
    ///
    /// # Errors
    /// The socket cannot be reached, or PipeWire cannot make its loop or context.
    pub fn connect(remote: &PipeWireRemote, config: &ClientConfig) -> Result<Self, StreamError> {
        pipewire::init();
        let main_loop = LoopRc::new(None).map_err(|e| StreamError::pipewire("make its loop", e))?;
        let properties = match config {
            ClientConfig::Default => None,
            ClientConfig::File(path) => Some(properties! {
                *pipewire::keys::CONFIG_NAME => path.to_string_lossy().into_owned(),
            }),
        };
        let context = ContextRc::new(&main_loop, properties)
            .map_err(|e| StreamError::pipewire("make its context", e))?;
        let socket = UnixStream::connect(remote.path()).map_err(|source| StreamError::Connect {
            path: remote.path().to_owned(),
            source,
        })?;
        let core = context
            .connect_fd_rc(OwnedFd::from(socket), None)
            .map_err(|e| StreamError::pipewire("connect", e))?;
        let broken = Rc::new(RefCell::new(None));
        let heard = Rc::clone(&broken);
        let core_listener = core
            .add_listener_local()
            .error(move |id, _seq, res, message| {
                // Errors of objects are their own; the core's breaks the connection, but for
                // the one that says the daemon had already removed an object that is let go
                // of here: the two crossed.
                let crossed = Error::from_raw_os_error(-res).kind() == ErrorKind::NotFound;
                if id == pipewire::core::PW_ID_CORE && !crossed {
                    *heard.borrow_mut() = Some(message.to_owned());
                }
                tracing::debug!(id, res, message, "PipeWire reported an error");
            })
            .register();
        Ok(Self {
            _core_listener: core_listener,
            core,
            _context: context,
            main_loop,
            broken,
        })
    }

    /// The connection's core (the test reader's streams and links are made on it).
    #[cfg(feature = "testing")]
    pub(crate) fn core(&self) -> &CoreRc {
        &self.core
    }

    /// The descriptor the app's loop watches: readable when [`Self::dispatch`] has work.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.main_loop.fd()
    }

    /// Runs what PipeWire has to do now, without waiting: its events, the streams'
    /// negotiations and their buffers.
    ///
    /// # Errors
    /// [`StreamError::Disconnected`] once the daemon is gone.
    pub fn dispatch(&self) -> Result<(), StreamError> {
        self.main_loop
            .iterate(pipewire::loop_::Timeout::Finite(Duration::ZERO));
        match self.broken.borrow().as_ref() {
            Some(message) => Err(StreamError::Disconnected(message.clone())),
            None => Ok(()),
        }
    }

    /// A video stream named `name` offering `offer`, its buffers made by `allocator`. It
    /// becomes [`StreamEvent::Ready`] once PipeWire placed its node.
    ///
    /// # Errors
    /// PipeWire cannot make or connect the stream.
    pub fn video_stream(
        &self,
        name: &str,
        offer: StreamOffer,
        allocator: Box<dyn BufferAllocator>,
    ) -> Result<VideoStream, StreamError> {
        let properties = properties! {
            *pipewire::keys::MEDIA_TYPE => "Video",
            *pipewire::keys::MEDIA_CATEGORY => "Capture",
            *pipewire::keys::MEDIA_CLASS => "Video/Source",
            *pipewire::keys::NODE_NAME => name,
            *pipewire::keys::NODE_DESCRIPTION => name,
        };
        let stream = StreamRc::new(self.core.clone(), name, properties)
            .map_err(|e| StreamError::pipewire("make a stream", e))?;
        let shared = Rc::new(RefCell::new(Shared {
            offer,
            allocator,
            format: None,
            fixed: None,
            table: BufferTable::default(),
            events: Vec::new(),
            next_id: 0,
            generation_start: 0,
            retry: None,
            node: None,
            streaming: false,
            used: false,
            withdrew: false,
        }));
        let buffers = spa_fill::listen(&stream, Rc::clone(&shared))
            .map_err(|e| StreamError::pipewire("follow a stream's buffers", e))?;
        let changes = stream
            .add_local_listener_with_user_data(Rc::clone(&shared))
            .state_changed(|stream, shared, _old, new| {
                shared.borrow_mut().streaming = new == StreamState::Streaming;
                let event = match new {
                    StreamState::Paused => {
                        let mut s = shared.borrow_mut();
                        if s.node.is_none() {
                            let node = stream.node_id();
                            s.node = Some(node);
                            s.events.push(StreamEvent::Ready { node });
                        }
                        StreamEvent::Paused
                    }
                    StreamState::Streaming => StreamEvent::Streaming,
                    StreamState::Error(message) => StreamEvent::Ended(message),
                    StreamState::Unconnected => StreamEvent::Ended("disconnected".into()),
                    StreamState::Connecting => return,
                };
                shared.borrow_mut().events.push(event);
            })
            // A driver's cycle recycles the buffers the consumer gave back: its callback on
            // this loop wakes the app, whose next `events` takes them.
            .process(|_, _| {})
            .param_changed(|stream, shared, id, pod| {
                if id != pipewire::spa::param::ParamType::Format.as_raw() {
                    return;
                }
                let Some(pod) = pod else {
                    shared.borrow_mut().retire_format();
                    return;
                };
                let params = shared.borrow_mut().format_taken(pod.as_bytes());
                if let Some(params) = params {
                    let mut pods: Vec<&Pod> =
                        params.iter().filter_map(|p| Pod::from_bytes(p)).collect();
                    if let Err(e) = stream.update_params(&mut pods) {
                        tracing::warn!(%e, "the stream's parameters are not updated");
                        let mut s = shared.borrow_mut();
                        s.retire_format();
                        s.events.push(StreamEvent::Ended(e.to_string()));
                    }
                }
            })
            .register()
            .map_err(|e| StreamError::pipewire("follow a stream", e))?;
        let params = {
            let s = shared.borrow();
            format::enum_formats(&s.offer, s.allocator.makes_dmabufs())
        };
        let mut pods: Vec<&Pod> = params.iter().filter_map(|p| Pod::from_bytes(p)).collect();
        stream
            .connect(
                Direction::Output,
                None,
                StreamFlags::DRIVER | StreamFlags::ALLOC_BUFFERS,
                &mut pods,
            )
            .map_err(|e| StreamError::pipewire("connect a stream", e))?;
        Ok(VideoStream {
            shared,
            seq: 0,
            _changes: changes,
            _buffers: buffers,
            stream,
        })
    }
}

/// A video stream kokeWM produces.
pub struct VideoStream {
    shared: Rc<RefCell<Shared>>,
    /// The sequence number of the next frame.
    seq: u64,
    // Dropped before the stream (whose destruction they need not hear).
    _changes: StreamListener<Rc<RefCell<Shared>>>,
    _buffers: StreamListener<Rc<RefCell<Shared>>>,
    stream: StreamRc,
}

impl std::fmt::Debug for VideoStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoStream")
            .field("seq", &self.seq)
            .finish_non_exhaustive()
    }
}

impl VideoStream {
    /// What happened since the last call, the buffers the consumer gave back included.
    pub fn events(&mut self) -> Vec<StreamEvent> {
        self.keep_from_a_paused_consumer();
        let mut shared = self.shared.borrow_mut();
        let freed = spa_fill::dequeue_all(&self.stream, &mut shared.table);
        for id in freed {
            if shared.current(id) {
                shared.events.push(StreamEvent::Free(id));
            }
        }
        std::mem::take(&mut shared.events)
    }

    /// The node's id, once it is placed.
    pub fn node(&self) -> Option<u32> {
        self.shared.borrow().node
    }

    /// The format the consumer took, while one is.
    pub fn format(&self) -> Option<VideoFormat> {
        self.shared.borrow().format
    }

    /// How many buffers the stream has.
    pub fn buffers(&self) -> usize {
        self.shared.borrow().table.len()
    }

    /// Hands the free buffer `id`, drawn into, to the consumer with `meta`, as the stream's
    /// next frame. Returns the frame's sequence number.
    ///
    /// # Errors
    /// [`StreamError::NotFree`] if `id` is not a free buffer of the stream.
    pub fn queue(&mut self, id: BufferId, meta: &FrameMeta) -> Result<u64, StreamError> {
        let seq = self.seq;
        let fill = FrameFill {
            seq,
            pts: meta.pts_ns,
            damage: &meta.damage,
            transform: meta.transform,
            cursor: meta.cursor.as_ref(),
        };
        let mut shared = self.shared.borrow_mut();
        if !shared.current(id) {
            return Err(StreamError::NotFree(id.0));
        }
        if !spa_fill::queue(&self.stream, &mut shared.table, id, &fill) {
            return Err(StreamError::NotFree(id.0));
        }
        shared.used = true;
        self.seq += 1;
        Ok(seq)
    }

    /// Takes back the frames queued that the consumer has not got yet (it is paused, or
    /// behind): it never sees them, and their buffers are free again
    /// ([`StreamEvent::Free`] of the next [`Self::events`]). A paused consumer may negotiate
    /// again instead ([`StreamEvent::FormatLost`]), its buffers made again; so may one that
    /// turns out to have paused by now.
    ///
    /// # Errors
    /// PipeWire cannot flush the stream (its node is gone).
    pub fn take_back(&mut self) -> Result<(), StreamError> {
        self.stream
            .flush(false)
            .map_err(|e| StreamError::pipewire("take back the frames queued", e))?;
        {
            let mut shared = self.shared.borrow_mut();
            shared.withdrew |= std::mem::take(&mut shared.used);
        }
        self.keep_from_a_paused_consumer();
        Ok(())
    }

    /// Has a consumer that is paused negotiate again, if frames were taken back while it was, or
    /// just before it was heard to be. A cycle hands a frame over even to a paused consumer,
    /// which gets it once it goes on, whether its buffer came back or not: no flush takes that
    /// back, but the buffers are made again before. (A frame queued into one of now would reach
    /// it as an empty new one.) The stream ends if PipeWire refuses.
    fn keep_from_a_paused_consumer(&mut self) {
        {
            let mut shared = self.shared.borrow_mut();
            if shared.streaming || !shared.withdrew {
                return;
            }
            shared.retire_format();
        }
        if let Err(e) = self.renegotiate() {
            let mut shared = self.shared.borrow_mut();
            shared.withdrew = false;
            shared.events.push(StreamEvent::Ended(e.to_string()));
        }
    }

    /// Runs a graph cycle without a new frame, in which the buffers the consumer is done
    /// with come back (a driver's buffers come back only in its cycles): after a frame found
    /// no free buffer.
    pub fn recycle(&mut self) {
        spa_fill::trigger(&self.stream);
    }

    /// Offers `offer` from now on (a source of another size): the consumer negotiates
    /// again and the buffers are made again.
    ///
    /// # Errors
    /// PipeWire refused the new parameters.
    pub fn set_offer(&mut self, offer: StreamOffer) -> Result<(), StreamError> {
        {
            let mut s = self.shared.borrow_mut();
            s.offer = offer;
            if s.format.is_some_and(|format| !s.offered(format)) {
                s.retire_format();
            }
        }
        self.renegotiate()
    }

    /// Offers the formats again, from the start (the modifier unfixed): after a device loss,
    /// the consumer negotiates again and the buffers are made again.
    ///
    /// # Errors
    /// PipeWire refused the new parameters.
    pub fn renegotiate(&mut self) -> Result<(), StreamError> {
        let params = {
            let mut s = self.shared.borrow_mut();
            s.fixed = None;
            s.retry = None;
            s.withdrew = false;
            format::enum_formats(&s.offer, s.allocator.makes_dmabufs())
        };
        let mut pods: Vec<&Pod> = params.iter().filter_map(|p| Pod::from_bytes(p)).collect();
        self.stream
            .update_params(&mut pods)
            .map_err(|e| StreamError::pipewire("offer the formats again", e))
    }
}

impl Drop for VideoStream {
    fn drop(&mut self) {
        // While the listeners still hear the buffers go.
        if let Err(e) = self.stream.disconnect() {
            tracing::debug!(%e, "the stream did not disconnect");
        }
    }
}

/// What a stream's callbacks and its owner share.
pub(crate) struct Shared {
    offer: StreamOffer,
    allocator: Box<dyn BufferAllocator>,
    /// The format the consumer took, fixed.
    format: Option<VideoFormat>,
    /// The planes and the stride of the buffers of the dmabuf modifier the producer fixed.
    fixed: Option<(VideoFormat, Layout)>,
    pub(crate) table: BufferTable,
    events: Vec<StreamEvent>,
    next_id: u64,
    /// Buffer ids are monotonic. All earlier generations end below this id.
    generation_start: u64,
    retry: Option<Retry>,
    node: Option<u32>,
    /// The consumer takes frames (it is there, and not paused).
    streaming: bool,
    /// A frame was queued since frames were last taken back.
    used: bool,
    /// Frames were taken back, and the consumer has not negotiated again since: one that
    /// paused before may have been handed one of them.
    withdrew: bool,
}

enum Rejection {
    InvalidFormat,
    InvalidHdr,
    NoDmabuf,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Retry {
    Formats,
    MemfdOnly,
}

/// The planes of a buffer and its first plane's stride.
#[derive(Clone, Copy, Debug)]
struct Layout {
    planes: u32,
    stride: u32,
}

impl Shared {
    fn current(&self, id: BufferId) -> bool {
        self.format.is_some() && id.0 >= self.generation_start
    }

    fn retire_format(&mut self) {
        self.generation_start = self.next_id;
        if self.format.take().is_some() {
            self.events.push(StreamEvent::FormatLost);
        }
    }

    fn offers_dmabufs(&self) -> bool {
        self.retry != Some(Retry::MemfdOnly) && self.allocator.makes_dmabufs()
    }

    fn offered(&self, format: VideoFormat) -> bool {
        format.width == self.offer.width
            && format.height == self.offer.height
            && self.offer.formats.iter().any(|f| {
                f.fourcc == format.fourcc
                    && match format.memory {
                        Memory::Memfd => true,
                        Memory::Dmabuf { modifier } => {
                            self.offers_dmabufs() && f.modifiers.contains(&modifier)
                        }
                    }
            })
    }

    fn reject(&mut self, reason: Rejection) -> Option<Vec<Vec<u8>>> {
        self.retire_format();
        self.fixed = None;
        // After one retry, each further reply must narrow the remaining choices.
        self.retry = Some(match reason {
            Rejection::InvalidHdr if self.offer.offers_hdr() => {
                self.offer
                    .formats
                    .retain(|f| f.fourcc != format::XRGB2101010);
                self.retry.unwrap_or(Retry::Formats)
            }
            Rejection::NoDmabuf if self.offers_dmabufs() => Retry::MemfdOnly,
            _ if self.retry.is_none() => Retry::Formats,
            _ => {
                self.events.push(StreamEvent::Ended(
                    "repeated unsupported stream format".into(),
                ));
                return None;
            }
        });
        Some(format::enum_formats(&self.offer, self.offers_dmabufs()))
    }

    /// The consumer took the format `pod`: the parameters to set in answer (the modifier
    /// fixed, the buffers and their metadata, or fresh offers after a rejection).
    fn format_taken(&mut self, pod: &[u8]) -> Option<Vec<Vec<u8>>> {
        match format::negotiated(pod) {
            Some(Negotiated::Fixate { format, modifiers })
                if self.offers_dmabufs() && self.offered(format) =>
            {
                self.retire_format();
                self.fixate(format, &modifiers)
            }
            Some(Negotiated::Fixed(format)) if self.offered(format) => self.fixed_format(format),
            _ if self.offer.offers_hdr() && format::requests_hdr(pod, &self.offer) => {
                self.reject(Rejection::InvalidHdr)
            }
            _ => self.reject(Rejection::InvalidFormat),
        }
    }

    /// Fixes the modifier of `format` among `modifiers` by making a buffer of the first of
    /// them, in the offer's order (4_TILED and LINEAR before render compression), that can
    /// be made: that format alone is offered again. If none can be made, dmabufs are
    /// offered no more.
    fn fixate(&mut self, format: VideoFormat, modifiers: &[u64]) -> Option<Vec<Vec<u8>>> {
        let mut last_error = None;
        for modifier in self.preferred(format.fourcc, modifiers) {
            match self
                .allocator
                .dmabuf(format.width, format.height, format.fourcc, modifier)
            {
                Ok(memory) => {
                    tracing::debug!(modifier, "the stream's modifier is fixed");
                    let fixed = VideoFormat {
                        memory: Memory::Dmabuf { modifier },
                        ..format
                    };
                    self.fixed = Some((fixed, layout_of(&memory)));
                    return Some(format::fixed_formats(&self.offer, &fixed));
                }
                Err(e) => last_error = Some(e),
            }
        }
        match last_error {
            Some(e) => {
                tracing::warn!(%e, "no dmabuf of the consumer's modifiers: memfds are offered");
            }
            None => tracing::warn!("the consumer left no modifier: memfds are offered"),
        }
        self.reject(Rejection::NoDmabuf)
    }

    /// `modifiers` (a consumer's, in any order) in the order the offer lists them for
    /// `fourcc`, excluding any that were not offered.
    fn preferred(&self, fourcc: u32, modifiers: &[u64]) -> Vec<u64> {
        let offered = self
            .offer
            .formats
            .iter()
            .find(|f| f.fourcc == fourcc)
            .map_or(&[][..], |f| f.modifiers.as_slice());
        offered
            .iter()
            .filter(|m| modifiers.contains(m))
            .copied()
            .collect()
    }

    /// The consumer took `format`, fixed: its buffers and metadata, or memfd offers
    /// if its dmabuf cannot be made.
    fn fixed_format(&mut self, format: VideoFormat) -> Option<Vec<Vec<u8>>> {
        if self.format != Some(format) {
            self.retire_format();
        }
        let layout = match format.memory {
            Memory::Memfd => Layout {
                planes: 1,
                stride: format.width.saturating_mul(4),
            },
            Memory::Dmabuf { modifier } => match self.fixed {
                Some((fixed, layout)) if fixed == format => layout,
                _ => match self.allocator.dmabuf(
                    format.width,
                    format.height,
                    format.fourcc,
                    modifier,
                ) {
                    Ok(memory) => layout_of(&memory),
                    Err(e) => {
                        tracing::warn!(%e, "no dmabuf of the consumer's format: memfds are offered");
                        return self.reject(Rejection::NoDmabuf);
                    }
                },
            },
        };
        // The dmabufs' layout stays fixed (the consumer may take that format again); a
        // memfd's is its own.
        if let Memory::Dmabuf { .. } = format.memory {
            self.fixed = Some((format, layout));
        }
        self.format = Some(format);
        self.retry = None;
        tracing::info!(
            fourcc = format.fourcc,
            width = format.width,
            height = format.height,
            memory = ?format.memory,
            max_fps = ?format.max_fps,
            "the stream's format is negotiated"
        );
        self.events.push(StreamEvent::Format(format));
        let mut params = vec![format::buffers_param(&format, layout.planes, layout.stride)];
        params.extend(format::meta_params(self.offer.cursor));
        Some(params)
    }

    /// The memory of a new buffer of the format taken: its id, the memory, and the bytes
    /// of each plane. `None` (with a WARN) without a format or memory.
    pub(crate) fn make_buffer(&mut self) -> Option<(BufferId, BufferMemory, u32)> {
        let format = self.format?;
        let made = match format.memory {
            Memory::Memfd => {
                let stride = format.width.saturating_mul(4);
                let len = u64::from(stride) * u64::from(format.height);
                self.allocator.memfd(len).map(|fd| BufferMemory {
                    memory: Memory::Memfd,
                    planes: vec![crate::alloc::Plane {
                        fd,
                        offset: 0,
                        stride,
                    }],
                })
            }
            Memory::Dmabuf { modifier } => {
                self.allocator
                    .dmabuf(format.width, format.height, format.fourcc, modifier)
            }
        };
        let memory = match made {
            Ok(memory) => memory,
            Err(e) => {
                tracing::warn!(%e, "a stream's buffer has no memory");
                return None;
            }
        };
        let stride = memory.planes.first().map_or(0, |p| p.stride);
        let id = BufferId(self.next_id);
        self.next_id += 1;
        Some((id, memory, stride.saturating_mul(format.height)))
    }

    /// The buffer `id` was added with its memory (in the table): the app is told, with
    /// duplicates of its descriptors.
    pub(crate) fn buffer_added(&mut self, id: BufferId) {
        let Some(memory) = self.table.memory(id) else {
            return;
        };
        match memory.try_clone() {
            Ok(memory) => self.events.push(StreamEvent::Added { id, memory }),
            Err(e) => tracing::warn!(%e, "a buffer's memory cannot be shared with the app"),
        }
    }

    /// The buffer `id` is gone.
    pub(crate) fn buffer_removed(&mut self, id: BufferId) {
        self.events.push(StreamEvent::Removed(id));
    }
}

fn layout_of(memory: &BufferMemory) -> Layout {
    Layout {
        planes: u32::try_from(memory.planes.len()).unwrap_or(1).max(1),
        stride: memory.planes.first().map_or(0, |p| p.stride),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;
    use crate::alloc::{AllocError, Plane};
    use crate::format::{FormatOffer, XRGB8888};

    const I915_4_TILED: u64 = 0x0100_0000_0000_0009;
    const LINEAR: u64 = 0;
    const CCS: u64 = 0x0100_0000_0000_000a;

    /// GBM, which cannot make the `refused` modifiers. (Given several, Mesa's iris picks
    /// render compression first, whatever their order: the stream gives it one at a time.)
    struct DriverPicks {
        refused: Vec<u64>,
    }

    impl BufferAllocator for DriverPicks {
        fn makes_dmabufs(&self) -> bool {
            true
        }

        fn dmabuf(
            &mut self,
            _width: u32,
            _height: u32,
            _fourcc: u32,
            modifier: u64,
        ) -> Result<BufferMemory, crate::AllocError> {
            if self.refused.contains(&modifier) {
                return Err(AllocError("no such modifier".into()));
            }
            Ok(BufferMemory {
                memory: Memory::Dmabuf { modifier },
                planes: vec![Plane {
                    fd: File::open("/dev/null").expect("/dev/null").into(),
                    offset: 0,
                    stride: 7680,
                }],
            })
        }

        fn memfd(&mut self, _len: u64) -> Result<OwnedFd, crate::AllocError> {
            Err(AllocError("no memfd here".into()))
        }
    }

    fn shared(refused: &[u64]) -> Shared {
        Shared {
            offer: StreamOffer {
                width: 1920,
                height: 1080,
                max_fps: 60,
                formats: vec![FormatOffer {
                    fourcc: XRGB8888,
                    modifiers: vec![I915_4_TILED, LINEAR, CCS],
                }],
                cursor: false,
            },
            allocator: Box::new(DriverPicks {
                refused: refused.to_vec(),
            }),
            format: None,
            fixed: None,
            table: BufferTable::default(),
            events: Vec::new(),
            next_id: 0,
            generation_start: 0,
            retry: None,
            node: None,
            streaming: false,
            used: false,
            withdrew: false,
        }
    }

    /// The modifier the producer fixed for a consumer that left it open (its first answer
    /// is that format alone).
    fn fixed_modifier(shared: &mut Shared, consumer: &[u8]) -> Option<u64> {
        let params = shared.format_taken(consumer)?;
        match format::negotiated(params.first()?)? {
            Negotiated::Fixed(VideoFormat {
                memory: Memory::Dmabuf { modifier },
                ..
            }) => Some(modifier),
            _ => None,
        }
    }

    /// m3-plan 3 の 18 and ADR-010 decision 13: the producer fixes the modifier in kokeWM's
    /// order (4_TILED and LINEAR before render compression), whatever order the consumer's
    /// format lists them in and whatever the driver would pick among several.
    #[test]
    fn the_producer_fixes_the_modifier_in_kokewms_order() {
        let offered = format::enum_formats(&shared(&[]).offer, true);
        assert_eq!(
            fixed_modifier(&mut shared(&[]), &offered[0]),
            Some(I915_4_TILED)
        );
        assert_eq!(
            fixed_modifier(&mut shared(&[I915_4_TILED]), &offered[0]),
            Some(LINEAR),
            "the next that can be made"
        );
        assert_eq!(
            fixed_modifier(&mut shared(&[I915_4_TILED, LINEAR]), &offered[0]),
            Some(CCS)
        );
        // The consumer's own order does not matter.
        let consumer = StreamOffer {
            formats: vec![FormatOffer {
                fourcc: XRGB8888,
                modifiers: vec![CCS, LINEAR, I915_4_TILED],
            }],
            ..shared(&[]).offer
        };
        let offered = format::enum_formats(&consumer, true);
        assert_eq!(
            fixed_modifier(&mut shared(&[]), &offered[0]),
            Some(I915_4_TILED)
        );
    }

    /// The `Buffers` parameter's stride in `params` (a fixed format's answer).
    fn buffers_stride(params: &[Vec<u8>]) -> Option<i32> {
        use pipewire::spa::pod::Value;
        use pipewire::spa::pod::deserialize::PodDeserializer;
        let (_, Value::Object(buffers)) =
            PodDeserializer::deserialize_any_from(params.first()?).ok()?
        else {
            return None;
        };
        buffers
            .properties
            .iter()
            .find(|p| p.key == pipewire::spa::sys::SPA_PARAM_BUFFERS_stride)
            .and_then(|p| match p.value {
                Value::Int(stride) => Some(stride),
                _ => None,
            })
    }

    fn with_hdr(mut offer: StreamOffer) -> StreamOffer {
        offer.formats.insert(
            0,
            FormatOffer {
                fourcc: crate::XRGB2101010,
                modifiers: vec![],
            },
        );
        offer
    }

    fn xr30_with_modifier(offer: &StreamOffer) -> Vec<u8> {
        let invalid = VideoFormat {
            width: offer.width,
            height: offer.height,
            max_fps: (offer.max_fps, 1),
            fourcc: crate::XRGB2101010,
            memory: Memory::Dmabuf { modifier: CCS },
        };
        format::fixed_formats(offer, &invalid).remove(0)
    }

    #[test]
    fn stale_formats_and_unreadable_pods_keep_the_current_hdr_offer() {
        let mut producer = shared(&[]);
        producer.offer = with_hdr(producer.offer);
        let current = format::enum_formats(&producer.offer, true);
        let old = StreamOffer {
            width: 1280,
            ..producer.offer.clone()
        };
        let mut stale = format::enum_formats(&old, true);
        stale.push(xr30_with_modifier(&old));
        stale.push(Vec::new());
        for pod in stale {
            assert_eq!(producer.format_taken(&pod), Some(current.clone()));
            let params = producer.format_taken(&current[0]).unwrap();
            assert_eq!(buffers_stride(&params), Some(1920 * 4));
            assert_eq!(producer.format.unwrap().fourcc, crate::XRGB2101010);
        }
        assert!(
            !producer
                .events
                .iter()
                .any(|e| matches!(e, StreamEvent::Ended(_)))
        );
    }

    #[test]
    fn a_repeated_unoffered_format_ends_instead_of_reoffering_forever() {
        let mut producer = shared(&[]);
        let hdr = format::enum_formats(&with_hdr(producer.offer.clone()), true);
        let sdr = format::enum_formats(&producer.offer, true);
        assert_eq!(producer.format_taken(&hdr[0]), Some(sdr));
        assert_eq!(producer.format_taken(&hdr[0]), None);
        assert!(matches!(&producer.events[..], [StreamEvent::Ended(_)]));
    }

    #[test]
    fn a_repeated_unallocatable_modifier_cannot_loop_or_disable_hdr() {
        let mut producer = shared(&[I915_4_TILED, LINEAR, CCS]);
        let dma = format::enum_formats(&producer.offer, true);
        producer.offer = with_hdr(producer.offer);
        let memfds = format::enum_formats(&producer.offer, false);
        assert_eq!(producer.format_taken(&dma[0]), Some(memfds));
        assert_eq!(producer.format_taken(&dma[0]), None);
        assert!(matches!(&producer.events[..], [StreamEvent::Ended(_)]));
    }

    #[test]
    fn fallback_can_narrow_to_sdr_memfds_in_either_order() {
        for hdr_first in [true, false] {
            let mut producer = shared(&[I915_4_TILED, LINEAR, CCS]);
            let sdr = format::enum_formats(&producer.offer, true);
            let memfd = format::enum_formats(&producer.offer, false);
            producer.offer = with_hdr(producer.offer);
            let hdr = format::enum_formats(&producer.offer, false);
            let bad_hdr = &xr30_with_modifier(&producer.offer);
            let dma = &sdr[0];
            let (first, second, expected) = if hdr_first {
                (bad_hdr, dma, sdr.clone())
            } else {
                (dma, bad_hdr, hdr)
            };
            assert_eq!(producer.format_taken(first), Some(expected));
            assert_eq!(producer.format_taken(second), Some(memfd.clone()));
            assert!(producer.format_taken(&memfd[0]).is_some());
            assert_eq!(producer.format.unwrap().fourcc, XRGB8888);
        }
    }

    #[test]
    fn hdr_rejects_unoffered_formats_and_modifiers_and_falls_back_to_sdr() {
        let mut producer = shared(&[]);
        let offer = with_hdr(producer.offer.clone());
        let hdr = format::enum_formats(&offer, true);
        let sdr = format::enum_formats(&producer.offer, true);
        assert_eq!(producer.format_taken(&hdr[0]), Some(sdr.clone()));
        assert!(producer.format.is_none());
        producer.offer = offer;
        let params = producer.format_taken(&hdr[0]).unwrap();
        assert_eq!(buffers_stride(&params), Some(1920 * 4));
        assert_eq!(producer.format.unwrap().fourcc, crate::XRGB2101010);
        let invalid = xr30_with_modifier(&producer.offer);
        assert_eq!(producer.format_taken(&invalid), Some(sdr.clone()));
        assert!(producer.format.is_none());
        assert!(producer.format_taken(sdr.last().unwrap()).is_some());
        assert_eq!(producer.format.unwrap().fourcc, XRGB8888);
    }

    /// An HDR consumer's dmabufs: the producer fixes their modifier in kokeWM's order, then
    /// makes them.
    #[test]
    fn hdr_dmabufs_are_fixed_and_made_as_the_sdr_ones() {
        let mut producer = shared(&[I915_4_TILED]);
        producer.offer = with_hdr(producer.offer);
        producer.offer.formats[0].modifiers = vec![I915_4_TILED, LINEAR];
        let hdr = format::enum_formats(&producer.offer, true);
        let fixed = producer.format_taken(&hdr[0]).unwrap();
        let taken = VideoFormat {
            fourcc: crate::XRGB2101010,
            width: 1920,
            height: 1080,
            max_fps: (60, 1),
            memory: Memory::Dmabuf { modifier: LINEAR },
        };
        assert_eq!(
            format::negotiated(&fixed[0]),
            Some(Negotiated::Fixed(taken)),
            "the first that can be made"
        );
        let params = producer.format_taken(&fixed[0]).unwrap();
        assert_eq!(buffers_stride(&params), Some(7680), "the allocator's");
        assert_eq!(producer.format, Some(taken));
        let (_, memory, _) = producer.make_buffer().expect("a dmabuf");
        assert_eq!(memory.memory, Memory::Dmabuf { modifier: LINEAR });
    }

    /// Dmabufs that cannot be made leave the stream HDR, in memfds; a modifier that was not
    /// offered withdraws HDR.
    #[test]
    fn hdr_dmabufs_fall_back_to_hdr_memfds_then_to_sdr() {
        let mut producer = shared(&[I915_4_TILED, LINEAR]);
        producer.offer = with_hdr(producer.offer);
        producer.offer.formats[0].modifiers = vec![I915_4_TILED, LINEAR];
        let hdr = format::enum_formats(&producer.offer, true);
        let memfds = format::enum_formats(&producer.offer, false);
        assert_eq!(producer.format_taken(&hdr[0]), Some(memfds.clone()));
        assert!(producer.format_taken(&memfds[0]).is_some());
        let format = producer.format.unwrap();
        assert_eq!(
            (format.fourcc, format.memory),
            (crate::XRGB2101010, Memory::Memfd)
        );
        let unoffered = xr30_with_modifier(&producer.offer);
        let sdr = producer.format_taken(&unoffered).unwrap();
        assert!(!producer.offer.offers_hdr());
        assert_eq!(sdr, format::enum_formats(&producer.offer, true));
    }

    #[test]
    fn a_late_buffer_cannot_be_queued_after_a_format_change() {
        let mut producer = shared(&[]);
        producer.offer.formats.insert(
            0,
            FormatOffer {
                fourcc: crate::XRGB2101010,
                modifiers: vec![],
            },
        );
        let formats = format::enum_formats(&producer.offer, false);
        producer.format_taken(&formats[0]).unwrap();
        producer.next_id = 3;
        assert!(producer.current(BufferId(2)));
        producer.format_taken(&formats[1]).unwrap();
        assert!(!producer.current(BufferId(2)));
        assert!(producer.current(BufferId(3)));
        assert!(matches!(
            &producer.events[..],
            [
                StreamEvent::Format(_),
                StreamEvent::FormatLost,
                StreamEvent::Format(_)
            ]
        ));
        producer.retire_format();
        assert!(!producer.current(BufferId(3)));
    }

    /// A consumer that took the memfds after the modifier was fixed, then the fixed dmabuf
    /// format (it negotiated again), gets the dmabuf's layout, not the memfd's.
    #[test]
    fn the_fixed_dmabufs_layout_outlives_a_memfd_format() {
        let mut shared = shared(&[]);
        shared.offer.width = 1366;
        let offered = format::enum_formats(&shared.offer, true);
        let fixed = shared.format_taken(&offered[0]).expect("the fixed formats");
        let memfd = shared.format_taken(&fixed[1]).expect("the memfds' buffers");
        assert_eq!(buffers_stride(&memfd), Some(1366 * 4));
        let dmabuf = shared
            .format_taken(&fixed[0])
            .expect("the dmabufs' buffers");
        assert_eq!(
            buffers_stride(&dmabuf),
            Some(7680),
            "the allocator's stride"
        );
    }
}
