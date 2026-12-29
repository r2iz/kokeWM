// SPDX-License-Identifier: GPL-3.0-or-later
//! The sink of a screen cast (m3-plan P5; ADR-010 decisions 1, 4 and 11): a PipeWire stream
//! fed from its source's scene at the stream's interval.
//!
//! - The stream's buffers are the ring's targets ([`BufferRing`], four at most): a buffer
//!   that came back is free, unless the consumer turns out to read it ([`CastStream::claim`]);
//!   a frame is drawn into a free one (a dmabuf as a render target, a memfd through the cast's
//!   own image and a readback), and queued once its GPU work completed. A due frame that finds
//!   no free buffer is missed. A frame is told the transform its source had when it was asked
//!   for, though the source turned before the frame completed. While the consumer has them all,
//!   the sink waits for one ([`Stall`]).
//! - Each buffer remembers what it shows, so that a frame redraws what changed since that
//!   buffer's own frame (the consumer is told that much as damage, or more), and in which
//!   tone: a frame of another tone (m5b-plan 4.11) is drawn whole.
//! - A device loss abandons the frames drawn on the lost device; the buffers are free again,
//!   drawn whole on the new device, and the stream offers its formats again (ADR-021).
//! - A sink whose consumer draws the cursor (cursor mode "metadata") encodes no cursor; each
//!   frame tells where the cursor's hotspot was when it was drawn, with the cursor's image
//!   when that changed ([`CastCursor`]). A frame the app asks to embed it (the policy's
//!   cursor shows, `[capture] policy_cursor = "embed"`: judgment-log 140) reads the cursor
//!   tile as an embedding sink's does and tells an image that draws nothing; how a frame
//!   shows the cursor rides with it to its delivery. A buffer whose pixels hold the cursor
//!   and a frame that does not (or the reverse) is drawn whole, as for a tone. Switches are
//!   ordinary: the pointer passing over a window's resize edge (where kokeWM's resize arrow
//!   takes a replacing cursor's place) or off and onto the source switches twice, each switch
//!   up to four buffers drawn whole and the cast's own image too; at worst, a pointer wiggled
//!   across an edge, each frame whole at the stream's rate.

use std::collections::VecDeque;
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;

use koke_geom::{Framebuffer, Rect, Scale120, Size};
use koke_pipewire::{
    BufferId, BufferMemory, FormatOffer, FrameMeta, Memory, StreamError, StreamEvent, StreamOffer,
    VideoFormat, XRGB2101010,
};
use koke_render::EncodeDamage;
use koke_resource::census::{Census, Tracked};
use koke_time::MonoTime;
use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufFlags};
use smithay::backend::allocator::{Fourcc, Modifier};

use super::cursor::{CastCursor, FrameCursor, Showing};
use super::stall::{Stall, Step};
use super::stream::CastStream;
use crate::app::capture::{CaptureColor, OffscreenCapture, ShownFrame};
use crate::app::census_keys::SCREENCAST_BUFFERS;
use crate::app::cursor::CursorCapture;
use crate::capture::{
    BufferRing, CapturedFrame, CursorMode, FrameSink, Lease, SinkError, SinkId, SinkRequest,
};
use crate::output::capture::{
    CaptureDelivery, CaptureDest, CaptureDrawn, CaptureEncode, CaptureImageKey, CaptureOutcome,
    CaptureReceipt, CaptureTone, MemfdDest, Receipt, capture_ticket,
};

/// The buffers of a stream at most (ADR-010 decision 11; koke-pipewire asks for four).
const RING: usize = 4;

/// What of its source's XR30 a cast withholds from its offers, the renderer having refused
/// to draw it: the dmabufs first, for the memfds behind the compositor's own image, then
/// those too (the stream turns SDR).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum HdrRefused {
    Nothing,
    Dmabufs,
    All,
}

impl HdrRefused {
    /// `offer` without what was refused.
    fn withheld_from(self, mut offer: StreamOffer) -> StreamOffer {
        match self {
            Self::Nothing => {}
            Self::Dmabufs => {
                for format in &mut offer.formats {
                    if format.fourcc == XRGB2101010 {
                        format.modifiers.clear();
                    }
                }
            }
            Self::All => offer.formats.retain(|f| f.fourcc != XRGB2101010),
        }
        offer
    }
}

/// The XR30 of `offer`, if it carries HDR.
fn hdr_of(offer: &StreamOffer) -> Option<&FormatOffer> {
    offer.formats.iter().find(|f| f.fourcc == XRGB2101010)
}

/// Whether `offer` carries HDR in buffers of `memory`.
fn offers_hdr_in(offer: &StreamOffer, memory: Memory) -> bool {
    hdr_of(offer).is_some_and(|format| match memory {
        Memory::Memfd => true,
        Memory::Dmabuf { modifier } => format.modifiers.contains(&modifier),
    })
}

/// The sink of one cast.
pub(super) struct CastSink {
    pub(super) id: SinkId,
    stream: Box<dyn CastStream>,
    offer: StreamOffer,
    /// A renderer refusal applies only to this output mode on this device.
    hdr_refused: HdrRefused,
    cursor: CursorMode,
    /// The transform of the frames asked for from now on, as PipeWire numbers it
    /// (wl_output's); each frame keeps the one it was asked for with.
    transform: u32,
    format: Option<VideoFormat>,
    buffers: Vec<CastBuffer>,
    ring: BufferRing<CastTarget, (), u64>,
    /// The lease of each buffer the ring holds (its latest acquisition).
    slots: Vec<(BufferId, Lease)>,
    /// The free buffers the ring does not hold yet.
    fresh: VecDeque<BufferId>,
    /// The consumer is paused: it gives no buffer back.
    paused: bool,
    /// How long it waits for the consumer to give a buffer back.
    stall: Stall,
    /// The cast's own image (the memfd path's).
    image: CaptureImageKey,
    /// What the stream's last frame showed.
    last: Option<crate::capture::ScenePoint>,
    /// When the first frame of what the source shows now was queued.
    shown_since: Option<MonoTime>,
    /// The tone of the stream's last frame (`None`: its source showed SDR only).
    last_tone: Option<CaptureTone>,
    /// The frames queued to the stream.
    queued: u64,
    /// The queued frames whose tone is not the one before's (the path's switches between
    /// M3's clip and the tone map: S10's s10-portal, m5b-plan 7.4).
    tone_switches: u64,
    /// Whether the stream's last frame had the cursor drawn in (in place of telling it).
    last_embedded: bool,
    /// The queued frames that had the cursor drawn in (in place of telling it).
    cursor_embedded: u64,
    /// The queued frames that had the cursor drawn in when the one before did not, or the
    /// reverse.
    cursor_switches: u64,
    /// The last frame that rode had the cursor drawn in (in place of telling it).
    embedding: bool,
    /// The target picked for the frame about to ride, and how that frame shows the cursor.
    next: Option<(Lease, CastTarget, CursorMode)>,
    riding: Option<Riding>,
    drawn: VecDeque<Drawn>,
    /// Frames withdrawn while the GPU was, or is to be, drawing them.
    withdrawn: Vec<Withdrawn>,
    /// The cursor told beside the frames (cursor mode "metadata").
    pointer: Option<CastCursor>,
    /// Where the cursor's hotspot is now, in the source's pixels (`None`: off the source).
    place: Option<(i32, i32)>,
    /// The plain cursor is hidden now (by its client).
    hidden: bool,
    census: Census,
}

/// A buffer of the stream.
struct CastBuffer {
    id: BufferId,
    dest: CaptureDest,
    /// What the buffer shows; `None` if unknown.
    shows: Option<crate::capture::ScenePoint>,
    /// The tone of what it shows (`None`: its source showed SDR only).
    tone: Option<CaptureTone>,
    /// What it shows has the cursor drawn in (in place of telling it).
    embedded: bool,
    _tracked: Tracked,
}

/// A target of the ring: a buffer and where it is drawn.
#[derive(Clone, Debug)]
struct CastTarget {
    buffer: BufferId,
    dest: CaptureDest,
}

/// The frame riding an output's frame.
struct Riding {
    lease: Lease,
    buffer: BufferId,
    receipt: CaptureReceipt,
    /// The cursor as it was when the frame was asked for.
    cursor: FrameCursor,
    /// The source's transform when the frame was asked for.
    transform: u32,
    /// The frame it is, if it shows the window of a share.
    shown: Option<ShownFrame>,
}

/// A frame drawn, completing.
struct Drawn {
    lease: Lease,
    buffer: BufferId,
    drawn: CaptureDrawn,
    /// The frame's size (`None`: no format, its damage is what the renderer said).
    size: Option<Size<i32, Framebuffer>>,
    at: MonoTime,
    /// The cursor as it was when the frame was asked for.
    cursor: FrameCursor,
    /// The source's transform when the frame was asked for (G2-2: a frame drawn before its
    /// output turned is told the transform it was drawn with).
    transform: u32,
    /// The frame it is, if it shows the window of a share.
    shown: Option<ShownFrame>,
}

/// A frame that is not to be queued, whose dmabuf the GPU may draw it into yet. Nothing orders
/// two draws into one dmabuf, so the next into it waits for this one.
struct Withdrawn {
    buffer: BufferId,
    draw: Draw,
}

/// How far the draw of a frame has come.
enum Draw {
    /// The renderer has not answered.
    Asked(CaptureReceipt),
    /// The GPU works on it, or has.
    Submitted(Box<dyn CaptureDelivery>),
}

impl Draw {
    /// Whether nothing of it is to come any more.
    fn is_over(&mut self) -> bool {
        match self {
            Self::Asked(receipt) => match receipt.take() {
                Receipt::Waiting => false,
                Receipt::Answered(CaptureOutcome::Drawn(drawn)) => {
                    *self = Self::Submitted(drawn.delivery);
                    self.is_over()
                }
                Receipt::Answered(_) | Receipt::Dropped => true,
            },
            Self::Submitted(delivery) => delivery.poll().is_ready(),
        }
    }
}

/// What a sink's stream told it that the app acts on.
#[derive(Debug, PartialEq)]
pub(super) enum CastNews {
    /// The node is there.
    Ready(u32),
    /// The consumer took this format.
    Format(VideoFormat),
    /// A buffer was freed: a frame that was missed can be drawn.
    Freed,
    /// The stream ended.
    Ended(String),
}

/// What riding a frame came to.
#[derive(Debug)]
pub(super) enum Ride {
    /// This encode rides the output's frame.
    Encode(CaptureEncode),
    /// No buffer is free: the frame is missed.
    NoBuffer,
    /// A frame rides already.
    Waiting,
}

/// What [`CastSink::follow`] found.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Followed {
    pub(super) hdr_refused: bool,
    /// The riding frame was drawn at this time.
    pub(super) drawn: Option<MonoTime>,
    /// The riding frame found nothing new to draw.
    pub(super) unchanged: bool,
    /// The riding frame was not drawn: it rides again.
    pub(super) again: bool,
    /// A drawn frame was not written, as the consumer reads its buffer: one is due again.
    pub(super) unwritten: bool,
    /// A withdrawn frame's buffer is free now: a frame that was missed can be drawn.
    pub(super) freed: bool,
    /// Frames queued to the consumer.
    pub(super) queued: usize,
    /// The consumer has this frame of a share's window, the latest: it was queued, or shows nothing
    /// the last one queued does not.
    pub(super) shown: Option<ShownFrame>,
}

impl CastSink {
    /// The sink `id` of `stream`, showing the cursor as `cursor`, its frames turned by
    /// `transform`; its buffers are counted in `census`.
    pub(super) fn new(
        id: SinkId,
        stream: Box<dyn CastStream>,
        offer: StreamOffer,
        cursor: CursorMode,
        transform: u32,
        census: &Census,
    ) -> Self {
        Self {
            id,
            stream,
            offer,
            hdr_refused: HdrRefused::Nothing,
            cursor,
            transform,
            format: None,
            buffers: Vec::new(),
            ring: BufferRing::new(RING),
            slots: Vec::new(),
            fresh: VecDeque::new(),
            paused: false,
            stall: Stall::default(),
            image: CaptureImageKey::new(),
            last: None,
            shown_since: None,
            last_tone: None,
            queued: 0,
            tone_switches: 0,
            last_embedded: false,
            cursor_embedded: 0,
            cursor_switches: 0,
            embedding: false,
            next: None,
            riding: None,
            drawn: VecDeque::new(),
            withdrawn: Vec::new(),
            pointer: (cursor == CursorMode::Metadata).then(|| CastCursor::new(RING)),
            place: None,
            hidden: false,
            census: census.clone(),
        }
    }

    /// How its frames show the cursor now: drawn in while the last frame that rode had it
    /// drawn in (a sink that tells it, while the policy's cursor shows), else as its mode
    /// says.
    pub(super) fn cursor_now(&self) -> CursorMode {
        if self.embedding {
            CursorMode::Embedded
        } else {
            self.cursor
        }
    }

    /// How many frames it queued to the stream.
    pub(super) fn queued(&self) -> u64 {
        self.queued
    }

    /// How many of its queued frames took another tone than the one before.
    pub(super) fn tone_switches(&self) -> u64 {
        self.tone_switches
    }

    /// How many of its queued frames had the cursor drawn in, in place of telling it.
    pub(super) fn cursor_embedded(&self) -> u64 {
        self.cursor_embedded
    }

    /// How many of its queued frames had the cursor drawn in when the one before did not, or
    /// the reverse.
    pub(super) fn cursor_switches(&self) -> u64 {
        self.cursor_switches
    }

    /// Whether the frames tell the cursor beside their pixels (cursor mode "metadata").
    pub(super) fn tells_cursor(&self) -> bool {
        self.pointer.is_some()
    }

    /// The cursor's hotspot is at `place` in the source's pixels from now on (`None`: off
    /// the source), and the plain cursor is `hidden` by its client or not; the frames asked
    /// for from now on tell it.
    pub(super) fn place_cursor(&mut self, place: Option<(i32, i32)>, hidden: bool) {
        self.place = place;
        self.hidden = hidden;
    }

    /// The cursor as the frame about to ride shows it: drawn in if `embeds` and the sink tells
    /// the cursor (another sink's frames show it as its mode says), else told beside it
    /// (hidden, while its client hides it).
    fn frame_cursor(&self, embeds: bool) -> FrameCursor {
        let showing = if embeds && self.pointer.is_some() {
            Showing::Embedded
        } else if self.hidden {
            Showing::Hidden
        } else {
            Showing::Plain
        };
        FrameCursor {
            place: self.place,
            showing,
        }
    }

    /// Whether the sink tells the cursor and asks for its image now, the `changes` counted
    /// so far.
    pub(super) fn wants_cursor_image(&self, changes: u64) -> bool {
        self.pointer.as_ref().is_some_and(|p| p.wants(changes))
    }

    /// The frame of the cursor's image to draw now (a sink that tells the cursor), given
    /// the cursor's own image at the cast's `scale` (`None`: hidden) and the `changes`
    /// counted so far.
    pub(super) fn cursor_job(
        &mut self,
        cursor: Option<CursorCapture>,
        scale: Scale120,
        changes: u64,
    ) -> Option<OffscreenCapture> {
        self.pointer.as_mut()?.job(cursor, scale, changes)
    }

    /// `[capture] policy_cursor` changed: a sink that tells the cursor asks for its image
    /// anew, and never tells the one it asked for or read back before
    /// ([`CastCursor::forget_image`]).
    pub(super) fn forget_cursor_image(&mut self) {
        if let Some(pointer) = &mut self.pointer {
            pointer.forget_image();
        }
    }

    /// Whether no frame can be drawn until the consumer does something: it has taken no format,
    /// or lost it, or no buffer is free.
    pub(super) fn waits_for_consumer(&self) -> bool {
        self.format.is_none() || (self.fresh.is_empty() && !self.ring.has_free_target())
    }

    /// Follows at `now` whether the consumer, which takes frames, has all the buffers. One that
    /// had them is waited for also while they are made again, for which the stream pauses.
    pub(super) fn follow_stall(&mut self, now: MonoTime) {
        let none_here = self.riding.is_none() && self.drawn.is_empty();
        let takes_frames = (self.format.is_some() && !self.paused) || self.stall.remade();
        let waits = takes_frames && none_here && self.waits_for_consumer();
        self.stall.follow(now, waits);
    }

    /// When [`Self::look_for_buffers`] is to be called next.
    pub(super) fn stall_deadline(&self) -> Option<MonoTime> {
        self.stall.deadline()
    }

    /// Does what is due at `now` of a wait for the buffers. False: none is free for so long that
    /// the cast is to end.
    pub(super) fn look_for_buffers(&mut self, now: MonoTime) -> bool {
        match self.stall.step(now) {
            Some(Step::Look) => self.stream.recycle(),
            Some(Step::Remake) => {
                tracing::warn!("no buffer of a cast is free for long: they are made again");
                self.stream.make_buffers_again();
            }
            Some(Step::End) => return false,
            None => {}
        }
        true
    }

    pub(super) fn offer(&self) -> &StreamOffer {
        &self.offer
    }

    /// Whether `offer`, its source's now, carries another XR30 than the stream was offered,
    /// but for what the renderer refused.
    pub(super) fn hdr_changed(&mut self, offer: &StreamOffer) -> bool {
        if !offer.offers_hdr() {
            self.hdr_refused = HdrRefused::Nothing;
        }
        hdr_of(&self.offer) != hdr_of(&self.hdr_refused.withheld_from(offer.clone()))
    }

    /// An SDR consumer keeps its negotiated rate. A refused XR30 mode can recover.
    pub(super) fn follows_refresh(&self) -> bool {
        self.hdr() || self.hdr_refused != HdrRefused::Nothing
    }

    pub(super) fn set_offer(&mut self, offer: StreamOffer) -> Result<(), StreamError> {
        if (offer.width, offer.height, offer.max_fps)
            != (self.offer.width, self.offer.height, self.offer.max_fps)
        {
            self.hdr_refused = HdrRefused::Nothing;
        }
        let offer = self.hdr_refused.withheld_from(offer);
        if self.format.is_some_and(|f| {
            f.width != offer.width
                || f.height != offer.height
                || (f.fourcc == XRGB2101010 && !offers_hdr_in(&offer, f.memory))
        }) {
            self.retire_format();
        }
        self.stream.set_offer(offer.clone())?;
        self.offer = offer;
        Ok(())
    }

    /// The renderer cannot draw the HDR buffers the consumer took (its first refusal
    /// withdraws the dmabufs, if it took one), or it took some that were not offered.
    pub(super) fn refuse_hdr(&mut self) -> Result<(), StreamError> {
        self.hdr_refused = match self.format {
            Some(VideoFormat {
                memory: Memory::Dmabuf { .. },
                ..
            }) => HdrRefused::Dmabufs,
            _ => HdrRefused::All,
        };
        self.set_offer(self.offer.clone())
    }

    fn hdr(&self) -> bool {
        self.format.is_some_and(|f| f.fourcc == XRGB2101010)
    }

    fn retire_format(&mut self) {
        self.format = None;
        self.riding = None;
        self.drawn.clear();
        self.withdrawn.clear();
        self.buffers.clear();
        self.fresh.clear();
        self.reset_ring();
        self.image = CaptureImageKey::new();
        self.last = None;
        self.shown_since = None;
        self.last_tone = None;
        self.forget_cursor_image();
    }

    /// The transform of the frames asked for from now on (the app tells it as each frame
    /// rides, the source's then: W8-R1#1).
    pub(super) fn set_transform(&mut self, transform: u32) {
        self.transform = transform;
    }

    /// Takes what the stream did since the last call: what the app acts on.
    pub(super) fn follow_stream(&mut self) -> Vec<CastNews> {
        let mut news = Vec::new();
        for event in self.stream.events() {
            match event {
                StreamEvent::Ready { node } => news.push(CastNews::Ready(node)),
                StreamEvent::Format(format) => {
                    if self.format != Some(format) {
                        self.retire_format();
                    }
                    if format.fourcc == XRGB2101010 {
                        if !self.offer.offers_hdr()
                            || (format.width, format.height)
                                != (self.offer.width, self.offer.height)
                        {
                            continue;
                        }
                        if !offers_hdr_in(&self.offer, format.memory) {
                            if let Err(e) = self.refuse_hdr() {
                                news.push(CastNews::Ended(e.to_string()));
                            }
                            continue;
                        }
                    }
                    self.format = Some(format);
                    news.push(CastNews::Format(format));
                }
                StreamEvent::FormatLost => self.retire_format(),
                StreamEvent::Added { id, memory } => self.added(id, memory),
                StreamEvent::Free(id) => {
                    self.freed(id);
                    news.push(CastNews::Freed);
                }
                StreamEvent::Removed(id) => self.removed(id),
                StreamEvent::Streaming => self.paused = false,
                StreamEvent::Paused => self.paused = true,
                StreamEvent::Ended(why) => news.push(CastNews::Ended(why)),
            }
        }
        news
    }

    fn added(&mut self, id: BufferId, memory: BufferMemory) {
        let Some(format) = self.format else {
            tracing::debug!(id = id.get(), "a buffer of no format is not drawn into");
            return;
        };
        let Some((dest, bytes)) = destination(&format, memory, &self.image) else {
            tracing::warn!(id = id.get(), "a cast's buffer cannot be drawn into");
            return;
        };
        self.buffers.push(CastBuffer {
            id,
            dest,
            shows: None,
            tone: None,
            embedded: false,
            _tracked: self.census.track_bytes(SCREENCAST_BUFFERS, bytes),
        });
    }

    fn freed(&mut self, id: BufferId) {
        match self.slots.iter().find(|(b, _)| *b == id) {
            Some((_, lease)) => self.ring.returned(*lease, None),
            None if self.buffers.iter().any(|b| b.id == id) => self.fresh.push_back(id),
            None => {}
        }
    }

    fn removed(&mut self, id: BufferId) {
        self.buffers.retain(|b| b.id != id);
        self.fresh.retain(|b| *b != id);
        if self.riding.as_ref().is_some_and(|r| r.buffer == id) {
            self.riding = None;
        }
        self.drawn.retain(|d| d.buffer != id);
        self.withdrawn.retain(|w| w.buffer != id);
        if self.slots.iter().any(|(b, _)| *b == id) {
            self.reset_ring();
        }
    }

    /// Drops the ring's targets: the free ones are fresh again; the busy ones come back
    /// when the consumer frees them.
    fn reset_ring(&mut self) {
        self.next = None;
        let free = self.ring.clear();
        self.slots.clear();
        for target in free {
            if self.buffers.iter().any(|b| b.id == target.buffer) {
                self.fresh.push_back(target.buffer);
            }
        }
    }

    /// Whether a frame was asked for that the consumer has not got: it rides, or is drawn and
    /// not queued.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(super) fn has_a_frame_on_its_way(&self) -> bool {
        self.riding.is_some() || !self.drawn.is_empty()
    }

    /// A free buffer the consumer does not read, of the device generation `generation`. One that
    /// it reads is its own until the stream tells that it is free again.
    fn acquire(&mut self, generation: u64) -> Option<(Lease, CastTarget)> {
        loop {
            let (fresh, buffers) = (&mut self.fresh, &self.buffers);
            let acquired = self.ring.acquire(generation, || {
                let id = fresh.pop_front().ok_or(())?;
                let buffer = buffers.iter().find(|b| b.id == id).ok_or(())?;
                Ok::<_, ()>(CastTarget {
                    buffer: id,
                    dest: buffer.dest.clone(),
                })
            });
            let acquired = acquired.ok()??;
            let (lease, target) = (acquired.lease, acquired.target.clone());
            self.slots.retain(|(b, _)| *b != target.buffer);
            self.slots.push((target.buffer, lease));
            if self.stream.claim(target.buffer) {
                return Some((lease, target));
            }
        }
    }

    /// Picks a free buffer for a frame `force`d or drawn only on a change, of the device
    /// generation `generation`, and hands out its encode, encoded with `color`; a sink that
    /// tells the cursor draws it into this frame instead if `embeds`. One that shows the window of
    /// a share is `shown`.
    pub(super) fn ride(
        &mut self,
        now: MonoTime,
        force: bool,
        generation: u64,
        color: CaptureColor,
        embeds: bool,
        shown: Option<ShownFrame>,
    ) -> Ride {
        if self.riding.is_some() {
            return Ride::Waiting;
        }
        let Some((lease, target)) = self.acquire(generation) else {
            return Ride::NoBuffer;
        };
        let cursor = self.frame_cursor(embeds);
        let embedded = cursor.showing == Showing::Embedded;
        // What shows another tone, or holds the cursor where this frame does not (or the
        // reverse), is drawn whole.
        let redrawn = |tone: Option<CaptureTone>, with_cursor: bool| {
            tone.is_some_and(|t| t != color.tone) || with_cursor != embedded
        };
        let since = self
            .buffers
            .iter()
            .find(|b| b.id == target.buffer)
            .and_then(|b| {
                if redrawn(b.tone, b.embedded) {
                    None
                } else {
                    b.shows
                }
            });
        let buffer = target.buffer;
        let mode = if embedded {
            CursorMode::Embedded
        } else {
            self.cursor
        };
        self.next = Some((lease, target, mode));
        let Some(request) = self.wants(now) else {
            self.next = None;
            self.ring.unused(lease, None);
            return Ride::NoBuffer;
        };
        self.next = None;
        let (ticket, receipt) = capture_ticket();
        self.riding = Some(Riding {
            lease,
            buffer,
            receipt,
            cursor,
            transform: self.transform,
            shown,
        });
        self.embedding = embedded;
        Ride::Encode(CaptureEncode {
            dest: request.target,
            damage: request.damage,
            cursor: request.cursor.embeds(),
            since,
            force,
            // A buffer that shows less than the last frame is drawn only if the scene
            // changed since that frame (or its tone did, or its cursor).
            news_since: if redrawn(self.last_tone, self.last_embedded) {
                None
            } else {
                self.last
            },
            tone: color.tone,
            ticket,
        })
    }

    /// Takes the renderer's answer and queues the frames whose GPU work completed, at
    /// `now`.
    pub(super) fn follow(&mut self, now: MonoTime) -> Followed {
        let mut followed = Followed {
            freed: self.free_withdrawn(),
            ..Followed::default()
        };
        // The cursor's image first: a frame queued now carries one read back now.
        if let Some(pointer) = &mut self.pointer {
            followed.again |= pointer.follow();
        }
        if let Some(riding) = &mut self.riding {
            match riding.receipt.take() {
                Receipt::Waiting => {}
                Receipt::Dropped => {
                    let riding = self.riding.take().expect("a riding frame");
                    self.ring.unused(riding.lease, None);
                    followed.again = true;
                }
                Receipt::Answered(CaptureOutcome::Unchanged) => {
                    let riding = self.riding.take().expect("a riding frame");
                    self.ring.unused(riding.lease, None);
                    followed.unchanged = true;
                    followed.shown = riding.shown;
                }
                Receipt::Answered(CaptureOutcome::Refused) => {
                    followed.hdr_refused = self.hdr();
                    let riding = self.riding.take().expect("a riding frame");
                    self.ring.unused(riding.lease, None);
                    tracing::debug!("the renderer cannot draw into a cast's buffer");
                    followed.unchanged = true;
                }
                Receipt::Answered(CaptureOutcome::Drawn(drawn)) => {
                    let riding = self.riding.take().expect("a riding frame");
                    // The applied color can leave PQ before the display reports the change.
                    if self.hdr() && drawn.tone.is_none() {
                        self.ring.returned(riding.lease, None);
                        self.forget(riding.buffer);
                        self.last = None;
                        followed.again = true;
                        return followed;
                    }
                    let size = self.size();
                    self.drawn.push_back(Drawn {
                        lease: riding.lease,
                        buffer: riding.buffer,
                        drawn,
                        size,
                        at: now,
                        cursor: riding.cursor,
                        transform: riding.transform,
                        shown: riding.shown,
                    });
                    followed.drawn = Some(now);
                }
            }
        }
        while !followed.hdr_refused
            && let Some(first) = self.drawn.front_mut()
        {
            // The GPU draws into a dmabuf already; a memfd is written by the poll.
            let to_write = (self.buffers.iter())
                .any(|b| b.id == first.buffer && !matches!(b.dest, CaptureDest::Dmabuf(_)));
            if to_write && !self.stream.claim(first.buffer) {
                self.drawn.pop_front();
                (followed.again, followed.unwritten) = (true, true);
                continue;
            }
            match first.drawn.delivery.poll() {
                Poll::Pending => break,
                Poll::Ready(Ok(())) => {
                    let captured = CapturedFrame {
                        damage: damage_rects(&first.drawn.damage, first.size),
                        presented: first.at,
                    };
                    let shown = first.shown;
                    match self.deliver(captured) {
                        Ok(()) => {
                            followed.shown = followed.shown.max(shown);
                            followed.queued += 1;
                            self.shown_since.get_or_insert(now);
                        }
                        Err(e) => tracing::debug!(%e, "a cast's frame was not queued"),
                    }
                }
                Poll::Ready(Err(e)) => {
                    tracing::debug!(%e, "a cast's frame failed");
                    let drawn = self.drawn.pop_front().expect("a drawn frame");
                    self.ring.returned(drawn.lease, None);
                    self.forget(drawn.buffer);
                }
            }
        }
        followed
    }

    /// The device was lost (ADR-010 decision 14, ADR-021): the frames drawn on it are
    /// abandoned and their buffers free again; every buffer is drawn whole on the new
    /// device, and the stream offers its formats again. Returns whether a frame ended.
    pub(super) fn device_lost(&mut self) -> bool {
        self.hdr_refused = HdrRefused::Nothing;
        let mut ended = false;
        if let Some(riding) = self.riding.take() {
            self.fresh.push_back(riding.buffer);
            ended = true;
        }
        for drawn in std::mem::take(&mut self.drawn) {
            self.fresh.push_back(drawn.buffer);
            ended = true;
        }
        for withdrawn in std::mem::take(&mut self.withdrawn) {
            self.fresh.push_back(withdrawn.buffer);
        }
        self.reset_ring();
        for buffer in &mut self.buffers {
            buffer.shows = None;
        }
        self.last = None;
        self.shown_since = None;
        if let Some(pointer) = &mut self.pointer {
            pointer.device_lost();
        }
        self.stream.renegotiate();
        ended
    }

    /// What its source showed until now is not to be seen any more: the frames that ride or
    /// are drawn are not queued, those queued that the consumer has not got yet are taken back
    /// (their buffers are free once the stream is followed, a dmabuf not before the GPU is done
    /// with it; a stream that cannot do so ends), and a cursor's image asked for before is not
    /// told. Every buffer is drawn whole from now on. What the consumer got stays its own.
    pub(super) fn withdraw(&mut self) {
        let riding = (self.riding.take()).map(|r| (r.buffer, Draw::Asked(r.receipt)));
        let drawn = std::mem::take(&mut self.drawn).into_iter();
        let drawn = drawn.map(|d| (d.buffer, Draw::Submitted(d.drawn.delivery)));
        for (buffer, draw) in riding.into_iter().chain(drawn) {
            let mut dmabufs =
                (self.buffers.iter()).filter(|b| matches!(b.dest, CaptureDest::Dmabuf(_)));
            if dmabufs.any(|b| b.id == buffer) {
                self.withdrawn.push(Withdrawn { buffer, draw });
            } else {
                // The GPU never writes a memfd: its delivery would.
                self.freed(buffer);
            }
        }
        self.free_withdrawn();
        self.stream.take_back();
        for buffer in &mut self.buffers {
            buffer.shows = None;
        }
        self.last = None;
        self.shown_since = None;
        self.forget_cursor_image();
    }

    /// The buffers of the withdrawn frames whose draws are over are free again. Returns whether
    /// there is one.
    fn free_withdrawn(&mut self) -> bool {
        let over: Vec<BufferId> = (self.withdrawn.extract_if(.., |w| w.draw.is_over()))
            .map(|w| w.buffer)
            .collect();
        for &buffer in &over {
            self.freed(buffer);
        }
        !over.is_empty()
    }

    /// Its source is another from now on, whose frames show the cursor as `cursor` (a sink
    /// that tells the cursor goes on telling it). Nothing of the former one reaches the
    /// consumer any more ([`Self::withdraw`]).
    pub(super) fn switch_source(&mut self, cursor: CursorMode) {
        debug_assert_eq!(cursor == CursorMode::Metadata, self.pointer.is_some());
        self.withdraw();
        self.cursor = cursor;
        self.embedding = false;
    }

    /// Since when the consumer is given frames of what the source shows now
    /// ([`Self::switch_source`]); `None` before the first.
    pub(super) fn shown_since(&self) -> Option<MonoTime> {
        self.shown_since
    }

    /// Whether the consumer has a format that an SDR frame can be drawn in.
    pub(super) fn takes_sdr(&self) -> bool {
        self.format.is_some() && !self.hdr()
    }

    /// What the buffer `id` shows is unknown.
    fn forget(&mut self, id: BufferId) {
        if let Some(buffer) = self.buffers.iter_mut().find(|b| b.id == id) {
            buffer.shows = None;
        }
    }

    /// The size of the frames the consumer took, while it took a format.
    pub(super) fn size(&self) -> Option<Size<i32, Framebuffer>> {
        let format = self.format?;
        Size::new(
            i32::try_from(format.width).ok()?,
            i32::try_from(format.height).ok()?,
        )
        .ok()
    }
}

impl FrameSink for CastSink {
    type Target = CaptureDest;

    fn wants(&self, _now: MonoTime) -> Option<SinkRequest<CaptureDest>> {
        let (_, target, cursor) = self.next.as_ref()?;
        Some(SinkRequest {
            target: target.dest.clone(),
            size: self.size()?,
            cursor: *cursor,
            damage: Vec::new(),
        })
    }

    fn deliver(&mut self, frame: CapturedFrame) -> Result<(), SinkError> {
        let drawn = self.drawn.pop_front().ok_or(SinkError::Unwanted)?;
        let shown = drawn.cursor;
        let embedded = shown.showing == Showing::Embedded;
        let cursor = self.pointer.as_ref().map(|p| p.meta(shown));
        let meta = FrameMeta {
            pts_ns: i64::try_from(frame.presented.since_origin().as_nanos()).unwrap_or(i64::MAX),
            damage: frame
                .damage
                .iter()
                .map(|r| {
                    (
                        r.left(),
                        r.top(),
                        r.width().unsigned_abs(),
                        r.height().unsigned_abs(),
                    )
                })
                .collect(),
            transform: drawn.transform,
            cursor,
        };
        match self.stream.queue(drawn.buffer, &meta) {
            Ok(_) => {
                if let (Some(pointer), Some(cursor)) = (&mut self.pointer, &meta.cursor) {
                    pointer.told(shown, cursor);
                }
                if let Some(buffer) = self.buffers.iter_mut().find(|b| b.id == drawn.buffer) {
                    buffer.shows = Some(drawn.drawn.scene);
                    buffer.tone = drawn.drawn.tone;
                    buffer.embedded = embedded;
                }
                if self.queued > 0 && drawn.drawn.tone != self.last_tone {
                    self.tone_switches += 1;
                }
                if self.queued > 0 && embedded != self.last_embedded {
                    self.cursor_switches += 1;
                }
                self.cursor_embedded += u64::from(embedded);
                self.last = Some(drawn.drawn.scene);
                self.last_tone = drawn.drawn.tone;
                self.last_embedded = embedded;
                self.queued += 1;
                Ok(())
            }
            Err(e) => {
                tracing::debug!(%e, "a cast's frame cannot be queued");
                self.ring.returned(drawn.lease, None);
                self.forget(drawn.buffer);
                Err(SinkError::Unwanted)
            }
        }
    }
}

/// Where a buffer of `format` with `memory` is drawn, and its bytes: a dmabuf as a render
/// target, a memfd through `image`.
fn destination(
    format: &VideoFormat,
    memory: BufferMemory,
    image: &CaptureImageKey,
) -> Option<(CaptureDest, u64)> {
    let size = Size::new(
        i32::try_from(format.width).ok()?,
        i32::try_from(format.height).ok()?,
    )
    .ok()?;
    let fourcc = Fourcc::try_from(format.fourcc).ok()?;
    let stride = memory.planes.first()?.stride;
    if memory.memory != format.memory
        || (format.fourcc == XRGB2101010
            && format.memory == Memory::Memfd
            && (memory.planes.len() != 1
                || memory.planes[0].offset != 0
                || stride != format.width.checked_mul(4)?))
    {
        return None;
    }
    let bytes = u64::from(stride) * u64::from(format.height);
    let dest = match memory.memory {
        Memory::Memfd => {
            let plane = memory.planes.into_iter().next()?;
            CaptureDest::Memfd(MemfdDest {
                fd: Rc::new(plane.fd),
                size,
                format: fourcc,
                stride: plane.stride,
                image: image.clone(),
            })
        }
        Memory::Dmabuf { modifier } => {
            let mut builder = Dmabuf::builder(
                (size.w(), size.h()),
                fourcc,
                Modifier::from(modifier),
                DmabufFlags::empty(),
            );
            for plane in memory.planes {
                let fd: Arc<OwnedFd> = Arc::new(plane.fd);
                builder.add_plane(fd, plane.offset, plane.stride);
            }
            CaptureDest::Dmabuf(builder.build()?)
        }
    };
    Some((dest, bytes))
}

/// `damage` as rectangles of a frame of `size`: all of it for a whole change.
fn damage_rects(
    damage: &EncodeDamage,
    size: Option<Size<i32, Framebuffer>>,
) -> Vec<Rect<i32, Framebuffer>> {
    let Some(size) = size else {
        return match damage {
            EncodeDamage::Full => Vec::new(),
            EncodeDamage::Partial(rects) => rects.clone(),
        };
    };
    let full = Rect::from_size(size);
    match damage {
        EncodeDamage::Full => vec![full],
        EncodeDamage::Partial(rects) => rects
            .iter()
            .filter_map(|r| r.intersection(&full))
            .filter(|r| !r.is_empty())
            .collect(),
    }
}

#[cfg(test)]
mod tests;
