// SPDX-License-Identifier: GPL-3.0-or-later
//! The sink of an image-copy session (ADR-010 decisions 1, 9 and 10): the frame its client
//! waits for, the frame being drawn, and what its last frame showed.
//!
//! A frame into a client's dmabuf first waits for the buffer's pending readers and writers
//! (its [`DestWaitHandle`], in the loop; ADR-010 decision 11 as amended). A frame then waits
//! until an output's frame carries it ([`CopySink::ride`], which hands out its ticket) and
//! the renderer answers: drawn, it completes on the GPU and is then put into its buffer
//! ([`CopySink::follow`]); unchanged, it waits for the scene to change; not drawn (the
//! ticket dropped), it rides again with a later frame. A completed frame is delivered with
//! what changed since the session's previous frame and the transform its source had when it
//! was drawn. A frame encoded with another tone than the session's previous one (m5b-plan
//! 4.11) is drawn whole.

use std::task::Poll;

use koke_geom::{Framebuffer, Rect, Size};
use koke_render::EncodeDamage;
use koke_resource::census::Tracked;
use koke_time::MonoTime;
use smithay::utils::{Buffer as BufferCoords, Rectangle, Transform};
use smithay::wayland::image_copy_capture::{CaptureFailureReason, Frame, FrameRef};

use super::dest_wait::{DestWaitHandle, DestWaitId};
use super::tone::CaptureColor;
use super::withheld::ShownFrame;
use crate::capture::{
    CapturedFrame, CursorMode, FrameSink, ScenePoint, SinkError, SinkId, SinkRequest,
};
use crate::output::capture::{
    CaptureDest, CaptureDrawn, CaptureEncode, CaptureImageKey, CaptureOutcome, CaptureReceipt,
    CaptureTone, Receipt, capture_ticket,
};

/// The sink of one image-copy session.
#[derive(Debug)]
pub(super) struct CopySink {
    pub(super) id: SinkId,
    cursor: CursorMode,
    /// The session's own image (the shm path), kept while the session lives.
    image: CaptureImageKey,
    /// What the session's last frame showed.
    last: Option<ScenePoint>,
    /// How the session's last frame drawn encoded values beyond SDR white (`None`: before
    /// one, or its source showed SDR only).
    last_tone: Option<CaptureTone>,
    /// The transform its frames are told (the output's), as of their drawing.
    transform: Transform,
    waiting: Option<Waiting>,
    drawn: Option<Drawn>,
    /// Frames of a source that shows HDR clipped to SDR white while they showed content
    /// that may go beyond it (ADR-010 decision 8, m5b-plan 4.11).
    hdr_clipped: u64,
    /// Frames of a source that shows HDR tone mapped toward SDR white (m5b-plan 4.11).
    hdr_tonemapped: u64,
    /// Frames delivered.
    delivered: u64,
    /// How the last frame drawn reached its buffer; `None` before one.
    path: Option<CapturePath>,
}

/// How a frame reaches its buffer (`kokectl debug capture`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum CapturePath {
    /// The encode writes the client's dmabuf.
    Dmabuf,
    /// The encode writes kokeWM's own image, read back into the client's shm buffer.
    Shm,
}

impl CapturePath {
    /// Its name in `kokectl debug capture`.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Dmabuf => "dmabuf",
            Self::Shm => "shm",
        }
    }
}

/// What a sink counted (`kokectl debug capture`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct SinkCounts {
    pub(super) delivered: u64,
    pub(super) hdr_clipped: u64,
    pub(super) hdr_tonemapped: u64,
    pub(super) path: Option<CapturePath>,
}

/// A frame waiting to be drawn, and the answer it waits for once it rides.
#[derive(Debug)]
struct Waiting {
    frame: Frame,
    dest: CaptureDest,
    size: Size<i32, Framebuffer>,
    damage: Vec<Rect<i32, Framebuffer>>,
    /// Its buffer's pending users, which it waits for before it rides.
    until: Option<DestWaitHandle>,
    receipt: Option<CaptureReceipt>,
    /// The transform of the source when it rode.
    transform: Transform,
    /// Its source showed content that may go beyond SDR white when it rode.
    beyond_white: bool,
    /// The frame it rode as, if it shows the window of a share.
    shown: Option<ShownFrame>,
    _tracked: Tracked,
}

/// A frame drawn, completing.
#[derive(Debug)]
struct Drawn {
    /// The frame as it waited, to wait again if it is withdrawn.
    waited: Waiting,
    drawn: CaptureDrawn,
    /// When its frame was drawn (its presentation time).
    at: MonoTime,
}

/// What [`CopySink::follow`] found.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Followed {
    /// The waiting frame was drawn at this time (the scheduler counts it taken).
    pub(super) drawn: Option<MonoTime>,
    /// The waiting frame was not drawn: it rides again (an output must draw).
    pub(super) again: bool,
    /// The waiting frame (of this size) was refused and failed: if its buffer no longer fits
    /// the source (a resize, a reload of what a window's share shows), the session's next
    /// frame, of the new size, is drawn at once (`follow_sink`).
    pub(super) refused: Option<Size<i32, Framebuffer>>,
    /// The client has this frame of a share's window: it was delivered, or shows nothing the
    /// client's last one does not.
    pub(super) shown: Option<ShownFrame>,
}

impl CopySink {
    /// The sink of a session whose frames show the cursor as `cursor`, told `transform`.
    pub(super) fn new(id: SinkId, cursor: CursorMode, transform: Transform) -> Self {
        Self {
            id,
            cursor,
            image: CaptureImageKey::new(),
            last: None,
            last_tone: None,
            transform,
            waiting: None,
            drawn: None,
            hdr_clipped: 0,
            hdr_tonemapped: 0,
            delivered: 0,
            path: None,
        }
    }

    /// How its frames show the cursor.
    pub(super) fn cursor(&self) -> CursorMode {
        self.cursor
    }

    /// What it counted.
    pub(super) fn counts(&self) -> SinkCounts {
        SinkCounts {
            delivered: self.delivered,
            hdr_clipped: self.hdr_clipped,
            hdr_tonemapped: self.hdr_tonemapped,
            path: self.path,
        }
    }

    /// The frames it holds that no output's frame carries yet (0 or 1).
    #[cfg(test)]
    pub(super) fn waiting_frames(&self) -> usize {
        usize::from(self.waiting.as_ref().is_some_and(|w| w.receipt.is_none()))
    }

    /// The key of the session's own image (the shm path).
    pub(super) fn image_key(&self) -> CaptureImageKey {
        self.image.clone()
    }

    /// The frames drawn from now on are told `transform`.
    pub(super) fn set_transform(&mut self, transform: Transform) {
        self.transform = transform;
    }

    /// The client captures `frame` into `dest`, a buffer of `size` whose `damage` it
    /// changed, counted by `tracked` until it ends; it rides once `until` (its buffer's
    /// pending users, if any) ended ([`CopySink::dest_ready`]).
    pub(super) fn wait(
        &mut self,
        frame: Frame,
        dest: CaptureDest,
        size: Size<i32, Framebuffer>,
        damage: Vec<Rect<i32, Framebuffer>>,
        tracked: Tracked,
        until: Option<DestWaitHandle>,
    ) {
        self.path = Some(match dest {
            CaptureDest::Dmabuf(_) | CaptureDest::AwaitedDmabuf(_) => CapturePath::Dmabuf,
            // The image-copy sink takes only clients' buffers; kokeWM's own memory (a
            // memfd, the compositor's) is drawn as an shm buffer is.
            CaptureDest::Shm { .. } | CaptureDest::Memfd(_) | CaptureDest::Host { .. } => {
                CapturePath::Shm
            }
        });
        self.waiting = Some(Waiting {
            frame,
            dest,
            size,
            damage,
            until,
            receipt: None,
            transform: self.transform,
            beyond_white: false,
            shown: None,
            _tracked: tracked,
        });
    }

    /// The wait `id` ended: the frame that waited for its buffer may ride. True if it was
    /// this sink's.
    pub(super) fn dest_ready(&mut self, id: DestWaitId) -> bool {
        let Some(waiting) = &mut self.waiting else {
            return false;
        };
        if waiting.until.as_ref().is_some_and(|w| w.id() == id) {
            waiting.until = None;
            return true;
        }
        false
    }

    /// The wait `id` cannot be made in the loop: the frame that waited for its buffer fails
    /// (`unknown`; its client may capture again). True if it was this sink's.
    pub(super) fn dest_unwaitable(&mut self, id: DestWaitId) -> bool {
        let waits = self
            .waiting
            .as_ref()
            .and_then(|w| w.until.as_ref())
            .is_some_and(|w| w.id() == id);
        if waits {
            let waiting = self.waiting.take().expect("a waiting frame");
            waiting.frame.fail(CaptureFailureReason::Unknown);
        }
        waits
    }

    /// Whether its frame waits for its buffer's pending users.
    #[cfg(test)]
    pub(super) fn waits_for_its_buffer(&self) -> bool {
        self.waiting.as_ref().is_some_and(|w| w.until.is_some())
    }

    /// The waiting frame rides an output's frame, `force`d or drawn only on a change,
    /// encoded with `color`: its encode, whose ticket the renderer answers. `None` without a
    /// frame that waits to ride. A frame that shows the window of a share is `shown`.
    pub(super) fn ride(
        &mut self,
        now: MonoTime,
        force: bool,
        color: CaptureColor,
        shown: Option<ShownFrame>,
    ) -> Option<CaptureEncode> {
        let request = self.wants(now)?;
        let waiting = self.waiting.as_mut()?;
        let (ticket, receipt) = capture_ticket();
        waiting.receipt = Some(receipt);
        waiting.transform = self.transform;
        waiting.beyond_white = color.beyond_white;
        waiting.shown = shown;
        // The buffer holds the last frame in its tone: one of another tone is drawn whole.
        let retoned = self.last_tone.is_some_and(|tone| tone != color.tone);
        Some(CaptureEncode {
            dest: request.target,
            damage: request.damage,
            cursor: request.cursor.embeds(),
            since: if retoned { None } else { self.last },
            force,
            news_since: None,
            tone: color.tone,
            ticket,
        })
    }

    /// Takes the renderer's answer and completes a drawn frame, at `now`.
    pub(super) fn follow(&mut self, now: MonoTime) -> Followed {
        let mut followed = Followed::default();
        if let Some(waiting) = &mut self.waiting
            && let Some(receipt) = &mut waiting.receipt
        {
            match receipt.take() {
                Receipt::Waiting => {}
                Receipt::Dropped => {
                    waiting.receipt = None;
                    followed.again = true;
                }
                Receipt::Answered(CaptureOutcome::Unchanged) => {
                    waiting.receipt = None;
                    followed.shown = waiting.shown;
                }
                Receipt::Answered(CaptureOutcome::Refused) => {
                    let waiting = self.waiting.take().expect("a waiting frame");
                    waiting.frame.fail(CaptureFailureReason::BufferConstraints);
                    followed.refused = Some(waiting.size);
                    return followed;
                }
                Receipt::Answered(CaptureOutcome::Drawn(drawn)) => {
                    match drawn.tone {
                        Some(CaptureTone::Clip) if waiting.beyond_white => {
                            self.hdr_clipped += 1;
                            if self.hdr_clipped == 1 {
                                tracing::warn!(
                                    "the capture's source shows content beyond SDR white \
                                     outside HDR windows: the capture clips it to SDR (its \
                                     highlights and its colours beyond BT.709 are lost)"
                                );
                            }
                        }
                        Some(CaptureTone::ToneMapped) => self.hdr_tonemapped += 1,
                        Some(CaptureTone::Clip | CaptureTone::GamutMapped) | None => {}
                    }
                    let waited = self.waiting.take().expect("a waiting frame");
                    self.drawn = Some(Drawn {
                        waited,
                        drawn,
                        at: now,
                    });
                    followed.drawn = Some(now);
                }
            }
        }
        let Some(drawn) = &mut self.drawn else {
            return followed;
        };
        match drawn.drawn.delivery.poll() {
            Poll::Pending => {}
            Poll::Ready(Ok(())) => {
                let captured = CapturedFrame {
                    damage: damage_rects(&drawn.drawn.damage, drawn.waited.size),
                    presented: drawn.at,
                };
                let shown = drawn.waited.shown;
                match self.deliver(captured) {
                    Ok(()) => followed.shown = shown,
                    Err(e) => tracing::debug!(%e, "a captured frame was not delivered"),
                }
            }
            Poll::Ready(Err(e)) => {
                tracing::debug!(%e, "a captured frame failed");
                let drawn = self.drawn.take().expect("a drawn frame");
                drawn.waited.frame.fail(CaptureFailureReason::Unknown);
            }
        }
        followed
    }

    /// The device was lost (ADR-010 decision 14): a frame drawn on it fails (its client may
    /// capture again), and so does one whose answer came but was not taken yet; one that
    /// waits to be drawn rides again on the new device. Returns whether a frame ended.
    pub(super) fn device_lost(&mut self) -> bool {
        if let Some(waiting) = &mut self.waiting
            && let Some(mut receipt) = waiting.receipt.take()
            && matches!(receipt.take(), Receipt::Answered(CaptureOutcome::Drawn(_)))
        {
            let waiting = self.waiting.take().expect("a waiting frame");
            waiting.frame.fail(CaptureFailureReason::Unknown);
            return true;
        }
        match self.drawn.take() {
            Some(drawn) => {
                drawn.waited.frame.fail(CaptureFailureReason::Unknown);
                true
            }
            None => false,
        }
    }

    /// What its source showed until now is not to be seen any more: a frame that rides or is
    /// drawn is not delivered (an shm buffer never gets its pixels; a dmabuf the GPU writes is
    /// not told ready) but waits to be drawn again. Returns whether one does.
    pub(super) fn withdraw(&mut self) -> bool {
        if let Some(drawn) = self.drawn.take() {
            self.waiting = Some(drawn.waited);
        }
        (self.waiting.as_mut()).is_some_and(|waiting| waiting.receipt.take().is_some())
    }

    /// The client destroyed `frame`: it is forgotten (its GPU work, if any, goes on).
    pub(super) fn abort(&mut self, frame: &FrameRef) {
        if self.waiting.as_ref().is_some_and(|w| w.frame == *frame) {
            self.waiting = None;
        }
        if (self.drawn.as_ref()).is_some_and(|d| d.waited.frame == *frame) {
            self.drawn = None;
        }
    }
}

impl FrameSink for CopySink {
    type Target = CaptureDest;

    fn wants(&self, _now: MonoTime) -> Option<SinkRequest<CaptureDest>> {
        let waiting = self
            .waiting
            .as_ref()
            .filter(|w| w.receipt.is_none() && w.until.is_none())?;
        Some(SinkRequest {
            target: waiting.dest.clone(),
            size: waiting.size,
            cursor: self.cursor,
            damage: waiting.damage.clone(),
        })
    }

    fn deliver(&mut self, frame: CapturedFrame) -> Result<(), SinkError> {
        let drawn = self.drawn.take().ok_or(SinkError::Unwanted)?;
        self.last = Some(drawn.drawn.scene);
        self.last_tone = drawn.drawn.tone;
        self.delivered += 1;
        let damage = frame
            .damage
            .iter()
            .map(|r| {
                Rectangle::<i32, BufferCoords>::new(
                    (r.left(), r.top()).into(),
                    (r.width(), r.height()).into(),
                )
            })
            .collect::<Vec<_>>();
        let Waiting {
            frame: asked,
            transform,
            ..
        } = drawn.waited;
        asked.success(transform, damage, frame.presented.since_origin());
        Ok(())
    }
}

/// `damage` as rectangles of a buffer of `size`: all of it for a whole change, without
/// repeats or empty ones (the client is told each; ADR-010 decision 9: always explicit).
fn damage_rects(
    damage: &EncodeDamage,
    size: Size<i32, Framebuffer>,
) -> Vec<Rect<i32, Framebuffer>> {
    let full = Rect::from_size(size);
    let EncodeDamage::Partial(rects) = damage else {
        return vec![full];
    };
    let mut out: Vec<Rect<i32, Framebuffer>> = Vec::new();
    for r in rects.iter().filter_map(|r| r.intersection(&full)) {
        if !r.is_empty() && !out.contains(&r) {
            out.push(r);
        }
    }
    out
}
