// SPDX-License-Identifier: GPL-3.0-or-later
//! Fake PipeWire streams of screen casts (L2; m3-plan P5): what the app opens instead of
//! koke-pipewire's, and a handle on each that the test drives as PipeWire and the consumer
//! would (the node placed, the format taken, buffers added, freed and removed, the offers
//! refused, the end) and reads what the cast did (the frames queued, the offers, the
//! renegotiations, the cycles asked for, the pixels of a buffer).

use std::cell::RefCell;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt as _;
use std::rc::Rc;

use koke_pipewire::{
    BufferAllocator, BufferId, BufferMemory, FrameMeta, Memory, Plane, StreamError, StreamEvent,
    StreamOffer, VideoFormat,
};
#[cfg(feature = "gpu-tests")]
use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufFlags};
#[cfg(feature = "gpu-tests")]
use smithay::backend::allocator::{Fourcc, Modifier};

use crate::app::screencast::{CastStream, CastStreams};

/// A frame a cast queued.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct QueuedFrame {
    pub(crate) buffer: BufferId,
    pub(crate) seq: u64,
    pub(crate) meta: FrameMeta,
}

/// The test's handle on one fake stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct FakeStream(Rc<RefCell<Inner>>);

#[derive(Debug, Default)]
struct Inner {
    name: String,
    offers: Vec<StreamOffer>,
    events: Vec<StreamEvent>,
    queued: Vec<QueuedFrame>,
    /// The buffers the cast holds (free or drawn into), as the stream sees them.
    held: Vec<BufferId>,
    /// The buffers the consumer holds.
    consumer: Vec<BufferId>,
    /// The one of `held` the cast last asked to draw into.
    claimed: Option<BufferId>,
    /// Those of `held` the consumer reads.
    read: Vec<BufferId>,
    /// Those the consumer gave back that only a cycle tells of.
    unseen: Vec<BufferId>,
    /// The consumer is paused: the frames queued wait in the stream.
    paused: bool,
    /// The frames that wait in the stream for the consumer.
    waiting: Vec<QueuedFrame>,
    buffers: Vec<BufferId>,
    /// A copy of each buffer's memory, to read what the cast drew into it.
    memory: Vec<(BufferId, BufferMemory)>,
    allocator: Option<Allocator>,
    next_buffer: u64,
    seq: u64,
    renegotiations: usize,
    recycles: usize,
    /// How often the cast had the buffers made again.
    remakes: usize,
    /// PipeWire paused the stream for that, until the consumer has the new ones.
    remaking: bool,
    format: Option<VideoFormat>,
    /// The stream refuses the later offers (PipeWire fails to update its parameters).
    refuses_offers: bool,
    /// The stream can neither take frames back nor negotiate again: it ends instead.
    ends_instead: bool,
    /// The cast dropped the stream.
    dropped: bool,
}

/// What the cast makes its dmabufs with.
struct Allocator(Box<dyn BufferAllocator>);

impl std::fmt::Debug for Allocator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Allocator")
    }
}

impl FakeStream {
    fn inner(&self) -> std::cell::RefMut<'_, Inner> {
        self.0.borrow_mut()
    }

    /// The stream's name.
    pub(crate) fn name(&self) -> String {
        self.0.borrow().name.clone()
    }

    /// What the stream was offered, the first offer and each later one.
    pub(crate) fn offers(&self) -> Vec<StreamOffer> {
        self.0.borrow().offers.clone()
    }

    /// The node `node` is placed.
    pub(crate) fn ready(&self, node: u32) {
        self.inner().events.push(StreamEvent::Ready { node });
    }

    /// The consumer takes `format`, and PipeWire adds `count` buffers, all free: memfds of the
    /// test, or dmabufs of the cast's allocator.
    pub(crate) fn negotiate(&self, format: VideoFormat, count: usize) -> Vec<BufferId> {
        let mut inner = self.inner();
        if let Some(Allocator(allocator)) = inner.allocator.as_mut()
            && let Err(e) = allocator.reserve(format.buffer_bytes())
        {
            inner.events.push(StreamEvent::Ended(e.to_string()));
            return Vec::new();
        }
        inner.format = Some(format);
        inner.events.push(StreamEvent::Format(format));
        let mut ids = Vec::new();
        for _ in 0..count {
            let id = BufferId::from_raw(inner.next_buffer);
            inner.next_buffer += 1;
            let memory = match format.memory {
                Memory::Memfd => memfd(format.width * 4, format.height),
                Memory::Dmabuf { modifier } => {
                    let Allocator(allocator) = inner.allocator.as_mut().expect("an allocator");
                    allocator
                        .dmabuf(format.width, format.height, format.fourcc, modifier)
                        .expect("a dmabuf")
                }
            };
            inner.memory.push((id, copy_of(&memory)));
            inner.events.push(StreamEvent::Added { id, memory });
            inner.events.push(StreamEvent::Free(id));
            inner.buffers.push(id);
            inner.held.push(id);
            ids.push(id);
        }
        if std::mem::take(&mut inner.remaking) {
            inner.events.push(StreamEvent::Streaming);
        }
        ids
    }

    /// The consumer takes `format`, and PipeWire adds `count` buffers of no memory.
    pub(crate) fn negotiate_unusable(&self, format: VideoFormat, count: usize) {
        self.negotiate(format, count);
        for event in &mut self.inner().events {
            if let StreamEvent::Added { memory, .. } = event {
                memory.planes.clear();
            }
        }
    }

    /// The consumer gives its format up, before it takes the next one.
    pub(crate) fn lose_format(&self) {
        let mut inner = self.inner();
        if inner.format.take().is_some() {
            inner.events.push(StreamEvent::FormatLost);
            if let Some(Allocator(allocator)) = inner.allocator.as_mut() {
                allocator.reserve(0).expect("nothing is there");
            }
        }
    }

    /// PipeWire removes every buffer (a new format follows).
    pub(crate) fn remove_buffers(&self) {
        let mut inner = self.inner();
        let buffers = std::mem::take(&mut inner.buffers);
        inner.memory.clear();
        inner.held.clear();
        inner.read.clear();
        inner.consumer.clear();
        inner.unseen.clear();
        inner.waiting.clear();
        for id in buffers {
            inner.events.push(StreamEvent::Removed(id));
        }
    }

    /// The consumer gives back every buffer it holds.
    pub(crate) fn consume(&self) {
        let mut inner = self.inner();
        let given = std::mem::take(&mut inner.consumer);
        for id in given {
            inner.held.push(id);
            inner.events.push(StreamEvent::Free(id));
        }
    }

    /// The consumer gives back the buffer it has held for longest.
    pub(crate) fn consume_one(&self) {
        let mut inner = self.inner();
        let id = inner.consumer.remove(0);
        inner.held.push(id);
        inner.events.push(StreamEvent::Free(id));
    }

    /// As [`Self::consume_one`], but the cast hears of it only after the next cycle it asks for.
    pub(crate) fn consume_one_unseen(&self) {
        let mut inner = self.inner();
        let id = inner.consumer.remove(0);
        inner.unseen.push(id);
    }

    /// The buffer the cast was last allowed to draw into.
    pub(crate) fn claimed(&self) -> Option<BufferId> {
        self.0.borrow().claimed
    }

    /// The consumer, which was behind, begins to read the frame in `id`, a buffer that is free
    /// again already.
    pub(crate) fn read_late(&self, id: BufferId) {
        let mut inner = self.inner();
        assert!(inner.held.contains(&id), "{id:?} is not free");
        inner.read.push(id);
    }

    /// The consumer is done with what it [read late](Self::read_late).
    pub(crate) fn done_reading(&self) {
        let mut inner = self.inner();
        let read = std::mem::take(&mut inner.read);
        inner.events.extend(read.into_iter().map(StreamEvent::Free));
    }

    /// The consumer pauses: it takes no frame until [`Self::resume`].
    pub(crate) fn pause(&self) {
        let mut inner = self.inner();
        inner.paused = true;
        inner.events.push(StreamEvent::Paused);
    }

    /// The consumer goes on, with the frames that waited for it.
    pub(crate) fn resume(&self) {
        let mut inner = self.inner();
        inner.paused = false;
        inner.events.push(StreamEvent::Streaming);
        for frame in std::mem::take(&mut inner.waiting) {
            inner.consumer.push(frame.buffer);
            inner.queued.push(frame);
        }
    }

    /// The stream refuses every later offer from now on, as PipeWire failing to update its
    /// parameters; a refused offer is not one of [`Self::offers`].
    pub(crate) fn refuse_offers(&self) {
        self.inner().refuses_offers = true;
    }

    /// The stream ends instead of taking frames back or negotiating again from now on, as one
    /// PipeWire fails.
    pub(crate) fn end_instead(&self) {
        self.inner().ends_instead = true;
    }

    /// The stream ends.
    pub(crate) fn end(&self, why: &str) {
        self.inner().events.push(StreamEvent::Ended(why.to_owned()));
    }

    fn ended_instead(&self) -> bool {
        let ends = self.0.borrow().ends_instead;
        if ends {
            self.end("the test failed it");
        }
        ends
    }

    /// The frames the consumer got since the last call.
    pub(crate) fn take_queued(&self) -> Vec<QueuedFrame> {
        std::mem::take(&mut self.inner().queued)
    }

    /// How many times the cast offered its formats again.
    pub(crate) fn renegotiations(&self) -> usize {
        self.0.borrow().renegotiations
    }

    /// How often the cast had the buffers made again.
    pub(crate) fn remakes(&self) -> usize {
        self.0.borrow().remakes
    }

    /// How many graph cycles the cast asked for without a frame.
    pub(crate) fn recycles(&self) -> usize {
        self.0.borrow().recycles
    }

    /// The cast dropped the stream.
    pub(crate) fn dropped(&self) -> bool {
        self.0.borrow().dropped
    }

    /// The bytes of buffer `id`'s memfd now (what its last frame queued shows while the
    /// consumer holds it); `None` for a buffer the stream does not have, or a dmabuf.
    pub(crate) fn pixels(&self, id: BufferId) -> Option<Vec<u8>> {
        let inner = self.0.borrow();
        let (_, memory) = inner.memory.iter().find(|(b, _)| *b == id)?;
        let ([plane], Memory::Memfd) = (&memory.planes[..], memory.memory) else {
            return None;
        };
        let len = plane.stride * inner.format?.height;
        let mut bytes = vec![0; usize::try_from(len).ok()?];
        let file = std::fs::File::from(plane.fd.try_clone().ok()?);
        file.read_exact_at(&mut bytes, 0).ok()?;
        Some(bytes)
    }

    /// Buffer `id`'s dmabuf; `None` for a buffer the stream does not have, or a memfd.
    #[cfg(feature = "gpu-tests")]
    pub(crate) fn dmabuf(&self, id: BufferId) -> Option<Dmabuf> {
        let inner = self.0.borrow();
        let (_, memory) = inner.memory.iter().find(|(b, _)| *b == id)?;
        let Memory::Dmabuf { modifier } = memory.memory else {
            return None;
        };
        let format = inner.format?;
        let size = (format.width.cast_signed(), format.height.cast_signed());
        let mut builder = Dmabuf::builder(
            size,
            Fourcc::try_from(format.fourcc).ok()?,
            Modifier::from(modifier),
            DmabufFlags::empty(),
        );
        for plane in copy_of(memory).planes {
            builder.add_plane(plane.fd, plane.offset, plane.stride);
        }
        builder.build()
    }
}

/// A memfd of `height` rows of `stride` bytes.
fn memfd(stride: u32, height: u32) -> BufferMemory {
    let fd = rustix::fs::memfd_create("fake-cast-buffer", rustix::fs::MemfdFlags::CLOEXEC)
        .expect("a memfd");
    rustix::fs::ftruncate(&fd, u64::from(stride) * u64::from(height)).expect("its size");
    BufferMemory {
        memory: Memory::Memfd,
        planes: vec![Plane {
            fd,
            offset: 0,
            stride,
        }],
    }
}

/// The same memory by descriptors of its own.
fn copy_of(memory: &BufferMemory) -> BufferMemory {
    let copy = |plane: &Plane| Plane {
        fd: plane.fd.try_clone().expect("a copy of the descriptor"),
        ..*plane
    };
    BufferMemory {
        memory: memory.memory,
        planes: memory.planes.iter().map(copy).collect(),
    }
}

/// The cast's side of a fake stream.
struct FakeCastStream(FakeStream);

impl CastStream for FakeCastStream {
    fn events(&mut self) -> Vec<StreamEvent> {
        std::mem::take(&mut self.0.inner().events)
    }

    fn claim(&mut self, id: BufferId) -> bool {
        let mut inner = self.0.inner();
        if inner.read.contains(&id) {
            return false;
        }
        inner.claimed = Some(id);
        true
    }

    fn queue(&mut self, id: BufferId, meta: &FrameMeta) -> Result<u64, StreamError> {
        let mut inner = self.0.inner();
        let Some(index) = inner.held.iter().position(|b| *b == id) else {
            return Err(StreamError::NotFree(id.get()));
        };
        inner.held.remove(index);
        let seq = inner.seq;
        inner.seq += 1;
        let frame = QueuedFrame {
            buffer: id,
            seq,
            meta: meta.clone(),
        };
        if inner.paused {
            inner.waiting.push(frame);
        } else {
            inner.consumer.push(id);
            inner.queued.push(frame);
        }
        Ok(seq)
    }

    fn take_back(&mut self) {
        if self.0.ended_instead() {
            return;
        }
        let mut inner = self.0.inner();
        // What waits, waits for a paused consumer: it negotiates again.
        if !std::mem::take(&mut inner.waiting).is_empty() && inner.format.take().is_some() {
            inner.events.push(StreamEvent::FormatLost);
        }
    }

    fn recycle(&mut self) {
        let mut inner = self.0.inner();
        inner.recycles += 1;
        for id in std::mem::take(&mut inner.unseen) {
            inner.held.push(id);
            inner.events.push(StreamEvent::Free(id));
        }
    }

    fn make_buffers_again(&mut self) {
        let mut inner = self.0.inner();
        inner.remakes += 1;
        inner.remaking = true;
        if inner.format.take().is_some() {
            inner.events.push(StreamEvent::FormatLost);
        }
        inner.events.push(StreamEvent::Paused);
    }

    fn set_offer(&mut self, offer: StreamOffer) -> Result<(), StreamError> {
        let mut inner = self.0.inner();
        if inner.refuses_offers {
            return Err(StreamError::PipeWire {
                what: "update the stream's parameters",
                source: "the test refused it".into(),
            });
        }
        inner.offers.push(offer);
        Ok(())
    }

    fn renegotiate(&mut self) {
        if !self.0.ended_instead() {
            self.0.inner().renegotiations += 1;
        }
    }
}

impl Drop for FakeCastStream {
    fn drop(&mut self) {
        let mut inner = self.0.inner();
        (inner.dropped, inner.allocator) = (true, None);
    }
}

/// The fake streams of the casts, and what each test does with them.
#[derive(Clone, Debug, Default)]
pub(crate) struct FakeCastStreams {
    opened: Rc<RefCell<Vec<FakeStream>>>,
    broken: Rc<RefCell<bool>>,
}

impl FakeCastStreams {
    /// The streams opened so far, in order.
    pub(crate) fn opened(&self) -> Vec<FakeStream> {
        self.opened.borrow().clone()
    }

    /// The connection breaks at the next dispatch.
    pub(crate) fn break_connection(&self) {
        *self.broken.borrow_mut() = true;
    }
}

impl CastStreams for FakeCastStreams {
    fn open(
        &mut self,
        name: &str,
        offer: StreamOffer,
        allocator: Box<dyn BufferAllocator>,
    ) -> Result<Box<dyn CastStream>, StreamError> {
        let stream = FakeStream::default();
        {
            let mut inner = stream.inner();
            inner.name = name.to_owned();
            inner.offers.push(offer);
            inner.allocator = Some(Allocator(allocator));
        }
        self.opened.borrow_mut().push(stream.clone());
        Ok(Box::new(FakeCastStream(stream)))
    }

    fn dispatch(&mut self) -> Result<(), StreamError> {
        if std::mem::take(&mut *self.broken.borrow_mut()) {
            return Err(StreamError::Disconnected("the test broke it".into()));
        }
        Ok(())
    }

    fn take_watch(&mut self) -> Option<OwnedFd> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::FileExt as _;

    use koke_pipewire::{
        AllocError, BufferAllocator, BufferMemory, FrameMeta, Memory, StreamEvent, StreamOffer,
        VideoFormat, XRGB8888,
    };

    use super::FakeCastStreams;
    use crate::app::screencast::CastStreams as _;

    /// The fake makes its buffers itself: no allocator is asked.
    struct NoAllocator;

    impl BufferAllocator for NoAllocator {
        fn makes_dmabufs(&self) -> bool {
            false
        }

        fn dmabuf(&mut self, _: u32, _: u32, _: u32, _: u64) -> Result<BufferMemory, AllocError> {
            Err(AllocError("not asked".into()))
        }

        fn memfd(&mut self, _: u64) -> Result<std::os::fd::OwnedFd, AllocError> {
            Err(AllocError("not asked".into()))
        }

        fn reserve(&mut self, _: u64) -> Result<(), AllocError> {
            Ok(())
        }
    }

    /// The test reads what the cast wrote into a buffer's memfd, as the consumer holding the
    /// queued buffer would (the L3 casts read their frames' pixels so); a removed buffer has
    /// none.
    #[test]
    fn a_queued_memfd_reads_back_what_the_cast_wrote() {
        let mut streams = FakeCastStreams::default();
        let offer = StreamOffer {
            width: 2,
            height: 1,
            sizes: None,
            max_fps: 60,
            formats: Vec::new(),
            cursor: false,
        };
        let mut cast = streams
            .open("cast", offer, Box::new(NoAllocator))
            .expect("a stream");
        let handle = streams.opened()[0].clone();
        let format = VideoFormat {
            fourcc: XRGB8888,
            width: 2,
            height: 1,
            max_fps: (60, 1),
            memory: Memory::Memfd,
        };
        let ids = handle.negotiate(format, 2);
        let added: Vec<_> = cast
            .events()
            .into_iter()
            .filter_map(|event| match event {
                StreamEvent::Added { id, memory } => {
                    Some((id, memory.planes.into_iter().next().expect("a plane").fd))
                }
                _ => None,
            })
            .collect();
        assert_eq!(added.iter().map(|(id, _)| *id).collect::<Vec<_>>(), ids);

        let written = [1, 2, 3, 4, 5, 6, 7, 8];
        let (id, fd) = &added[1];
        std::fs::File::from(fd.try_clone().expect("a copy"))
            .write_all_at(&written, 0)
            .expect("written");
        cast.queue(*id, &FrameMeta::default()).expect("queued");
        assert_eq!(handle.take_queued()[0].buffer, ids[1]);
        assert_eq!(handle.pixels(ids[1]), Some(written.to_vec()));
        assert_eq!(handle.pixels(ids[0]), Some(vec![0; 8]), "nothing written");

        handle.remove_buffers();
        assert_eq!(handle.pixels(ids[1]), None, "removed");
    }
}
