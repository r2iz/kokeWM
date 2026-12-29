// SPDX-License-Identifier: GPL-3.0-or-later
//! The cursor of a cast whose consumer draws it itself (cursor mode "metadata"; m3-plan P5,
//! ADR-024 decision 13): the frames show no cursor and tell it beside their pixels
//! (koke-pipewire's [`CursorMeta`]).
//!
//! - Its image is the cursor session's (`State::cursor_capture` at the cast's scale; under
//!   `[capture] policy_cursor = "image"` the policy's cursor's picture, one past
//!   [`CURSOR_SIZE_MAX`] pixels a side drawn at a lower scale: judgment-log 140), drawn on an
//!   offscreen of the cast's as a cursor session's frame is (ADR-010 decision 5) into the
//!   compositor's memory, and told once its GPU work completed. The plain cursor's image past
//!   that size is not told (the consumer keeps the one it has). The cast asks for a
//!   frame of it whenever something shown changed; the drawer answers that nothing did
//!   unless the image changed, so the image is read back only when it changed.
//! - A theme's image at its own size is told from its own pixels, without the GPU
//!   ([`theme_bitmap`]): they are what the offscreen's readback would give.
//! - The next frame queued carries an image read back; the later ones carry none until it
//!   changes again (the consumer keeps the last one). A hidden cursor is an invisible image.
//!   A reload of `[capture] policy_cursor` asks for the image anew: one asked for or read
//!   back before the reload is never told ([`CastCursor::forget_image`]; G2-1).
//! - Each frame tells where the cursor's hotspot is when it was drawn (as a cursor
//!   session's position: in the source's pixels as they show), or that the cursor is off
//!   the source; and the hotspot in the image the consumer has.
//! - A frame may show the cursor in its pixels instead ([`Showing::Embedded`]: the policy's
//!   cursor; judgment-log 140): it tells the transparent image
//!   ([`CursorBitmap::transparent`]), and so does every such frame, since a consumer may
//!   read only its newest buffer's. The images read back meanwhile wait. The frames after
//!   carry the plain image again, as many as the stream's buffers: the newest read back,
//!   else a copy of the last one told (the transparent image is never that copy); one read
//!   back during them starts them again. While the consumer holds the transparent image, a
//!   frame whose plain cursor is hidden tells it no image, and no frame tells it the
//!   invisible one.

use std::rc::Rc;
use std::task::Poll;

use koke_geom::{Framebuffer, Scale120, Size};
use koke_pipewire::{CURSOR_SIZE_MAX, CursorBitmap, CursorMeta};

use crate::app::capture::{OffscreenCapture, OffscreenKey};
use crate::app::cursor::CursorCapture;
use crate::capture::ScenePoint;
use crate::elements::scene::{CaptureContent, SceneCursor, SceneImage};
use crate::output::capture::{
    CaptureDest, CaptureDrawn, CaptureEncode, CaptureImageKey, CaptureOutcome, CaptureReceipt,
    CaptureTone, HostFormat, HostImage, HostPixels, Receipt, capture_ticket,
};

/// The cursor as a frame shows it, as it was when the frame was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FrameCursor {
    /// Where its hotspot is, in the source's pixels (`None`: off the source).
    pub(super) place: Option<(i32, i32)>,
    /// How the frame shows it.
    pub(super) showing: Showing,
}

/// How a frame shows the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Showing {
    /// Its pixels show none: the consumer draws the plain cursor (the cursor session's).
    Plain,
    /// Its pixels show none and the plain cursor is hidden (by its client).
    Hidden,
    /// Its pixels show the cursor (embedded: the policy's): the consumer draws none.
    Embedded,
}

/// A cursor image read back, with its hotspot in it.
type Image = (CursorBitmap, (i32, i32));

/// The cursor of one cast.
pub(super) struct CastCursor {
    /// The offscreen its image is drawn on, kept while the cast lives.
    offscreen: OffscreenKey,
    /// The cast's own image the encode writes, which is read back.
    image: CaptureImageKey,
    /// What the newest image read back or told of is of; `None` if unknown (the next one is
    /// drawn whole, or told).
    shows: Option<Shown>,
    /// The changes counted when an image was last asked for.
    seen: Option<u64>,
    riding: Option<Riding>,
    drawn: Option<Drawn>,
    /// The image read back and not told yet, with its hotspot.
    pending: Option<Image>,
    /// A copy of the last plain image told, with its hotspot (told again after the
    /// transparent image).
    kept: Option<Image>,
    /// The consumer holds the transparent image (told by a frame that embeds the cursor).
    transparent: bool,
    /// The frames after the transparent image that still carry the plain one.
    owed: usize,
    /// The frames after the transparent image that carry the plain one: the stream's
    /// buffers.
    retold: usize,
    /// The consumer was told the cursor is invisible.
    hidden: bool,
}

/// What an image told is of.
enum Shown {
    /// The offscreen as it was at this point.
    Drawn(ScenePoint),
    /// A theme's image: these pixels.
    Theme(Rc<[u8]>),
}

/// An image asked for: its answer, where its pixels come and its hotspot.
struct Riding {
    receipt: CaptureReceipt,
    pixels: HostPixels,
    hotspot: (i32, i32),
}

/// An image drawn, completing.
struct Drawn {
    drawn: CaptureDrawn,
    pixels: HostPixels,
    hotspot: (i32, i32),
}

impl CastCursor {
    /// A cursor whose image was never drawn, of a stream of `buffers` buffers at most.
    pub(super) fn new(buffers: usize) -> Self {
        Self {
            offscreen: OffscreenKey::new(),
            image: CaptureImageKey::new(),
            shows: None,
            seen: None,
            riding: None,
            drawn: None,
            pending: None,
            kept: None,
            transparent: false,
            owed: 0,
            retold: buffers,
            hidden: false,
        }
    }

    /// Whether an image is asked for now, the `changes` counted so far: not while one is
    /// drawn, nor when nothing changed since one was last asked for.
    pub(super) fn wants(&self, changes: u64) -> bool {
        self.riding.is_none() && self.drawn.is_none() && self.seen != Some(changes)
    }

    /// The frame of the image to draw now, given the cursor's own image at the cast's
    /// `scale` (`None`: hidden) and the `changes` counted so far: none unless one is wanted
    /// ([`Self::wants`]; a first one is forced). A hidden cursor needs none: an invisible
    /// image is told; nor does a theme's image, told from its own pixels if they are others.
    pub(super) fn job(
        &mut self,
        cursor: Option<CursorCapture>,
        scale: Scale120,
        changes: u64,
    ) -> Option<OffscreenCapture> {
        if !self.wants(changes) {
            return None;
        }
        self.seen = Some(changes);
        let Some(cursor) = cursor else {
            if !self.hidden {
                self.hidden = true;
                self.pending = Some((CursorBitmap::invisible(), (0, 0)));
                // The image is drawn whole when the cursor shows again.
                self.shows = None;
            }
            return None;
        };
        let size = Size::new(cursor.size.w(), cursor.size.h()).ok()?;
        let side = u32::try_from(size.w().max(size.h())).ok()?;
        if side > CURSOR_SIZE_MAX {
            tracing::debug!(side, "a cursor image too large for a cast's metadata");
            return None;
        }
        let hotspot = (cursor.hotspot.x(), cursor.hotspot.y());
        if let CaptureContent::Cursor(SceneCursor::Image(image)) = &cursor.content
            && let Some(bitmap) = theme_bitmap(image, size)
        {
            if !matches!(&self.shows, Some(Shown::Theme(pixels)) if *pixels == image.pixels) {
                self.shows = Some(Shown::Theme(Rc::clone(&image.pixels)));
                self.tell((bitmap, hotspot));
            }
            return None;
        }
        let since = match &self.shows {
            Some(Shown::Drawn(point)) => Some(*point),
            Some(Shown::Theme(_)) | None => None,
        };
        let (ticket, receipt) = capture_ticket();
        let pixels = HostPixels::new();
        let encode = CaptureEncode {
            dest: CaptureDest::Host {
                image: self.image.clone(),
                pixels: pixels.clone(),
                // DRM's ABGR8888, whose bytes are PipeWire's RGBA.
                format: HostFormat::Alpha,
                crop: None,
            },
            damage: Vec::new(),
            cursor: false,
            since,
            force: since.is_none(),
            news_since: None,
            // The cursor's image is SDR content.
            tone: CaptureTone::Clip,
            ticket,
        };
        self.riding = Some(Riding {
            receipt,
            pixels,
            hotspot,
        });
        Some(OffscreenCapture {
            key: self.offscreen.clone(),
            size,
            scale,
            content: cursor.content,
            frame: None,
            captures: vec![encode],
        })
    }

    /// The next frame carries `image`, which shows the cursor.
    fn tell(&mut self, image: Image) {
        self.pending = Some(image);
        self.hidden = false;
    }

    /// Takes the renderer's answer and reads back an image whose GPU work completed (it is
    /// told with the next frame). Returns whether an image asked for was not drawn (it is
    /// asked for again).
    pub(super) fn follow(&mut self) -> bool {
        let mut again = false;
        if let Some(riding) = &mut self.riding {
            match riding.receipt.take() {
                Receipt::Waiting => {}
                Receipt::Answered(CaptureOutcome::Drawn(drawn)) => {
                    let riding = self.riding.take().expect("an image asked for");
                    self.drawn = Some(Drawn {
                        drawn,
                        pixels: riding.pixels,
                        hotspot: riding.hotspot,
                    });
                }
                Receipt::Answered(CaptureOutcome::Unchanged | CaptureOutcome::Refused) => {
                    self.riding = None;
                }
                Receipt::Dropped => {
                    self.riding = None;
                    self.seen = None;
                    again = true;
                }
            }
        }
        if let Some(drawn) = &mut self.drawn {
            match drawn.drawn.delivery.poll() {
                Poll::Pending => {}
                Poll::Ready(Ok(())) => {
                    let drawn = self.drawn.take().expect("an image drawn");
                    match drawn.pixels.take().and_then(read_bitmap) {
                        Some(bitmap) => {
                            self.shows = Some(Shown::Drawn(drawn.drawn.scene));
                            self.tell((bitmap, drawn.hotspot));
                        }
                        None => {
                            tracing::warn!("a cast's cursor image was not read back");
                            self.shows = None;
                        }
                    }
                }
                Poll::Ready(Err(e)) => {
                    tracing::debug!(%e, "a cast's cursor image failed");
                    self.drawn = None;
                    self.shows = None;
                    self.seen = None;
                }
            }
        }
        again
    }

    /// What a frame showing the cursor as `frame` tells: if it embeds the cursor, the
    /// transparent image; otherwise the plain image read back and not told yet, if any, and
    /// on the frames after the transparent image (as many as the stream's buffers) the copy
    /// of the last one told if none is. A frame whose plain cursor is hidden tells no image
    /// over the transparent one, nor does any frame tell the invisible image over it.
    pub(super) fn meta(&self, frame: FrameCursor) -> CursorMeta {
        let Some(position) = frame.place else {
            return CursorMeta::Off;
        };
        if frame.showing == Showing::Embedded {
            return CursorMeta::On {
                position,
                hotspot: (0, 0),
                bitmap: Some(CursorBitmap::transparent()),
            };
        }
        match self.plain_image(frame.showing) {
            Some(((bitmap, hotspot), _)) => CursorMeta::On {
                position,
                hotspot: *hotspot,
                bitmap: Some(bitmap.clone()),
            },
            None => CursorMeta::On {
                position,
                hotspot: self.hotspot(),
                bitmap: None,
            },
        }
    }

    /// The plain image a frame that shows the cursor as `showing` (not embedded) carries, and
    /// whether it is the one read back and not told yet (else the copy kept): see
    /// [`Self::meta`]. The invisible image is never one over the transparent image: the
    /// consumer draws nothing already, and may pass over an empty image.
    fn plain_image(&self, showing: Showing) -> Option<(&Image, bool)> {
        let tells =
            |(bitmap, _): &&Image| !self.transparent || *bitmap != CursorBitmap::invisible();
        let pending = self.pending.as_ref().filter(tells).map(|p| (p, true));
        match showing {
            Showing::Embedded => None,
            Showing::Hidden if self.transparent => None,
            Showing::Hidden => pending,
            Showing::Plain if self.transparent || self.owed > 0 => {
                pending.or_else(|| self.kept.as_ref().filter(tells).map(|k| (k, false)))
            }
            Showing::Plain => pending,
        }
    }

    /// The hotspot in the image the consumer has.
    fn hotspot(&self) -> (i32, i32) {
        match &self.kept {
            Some((_, hotspot)) if !self.transparent => *hotspot,
            _ => (0, 0),
        }
    }

    /// A frame showing the cursor as `frame` told `meta` (from [`Self::meta`]): the image it
    /// carried is the consumer's. The first frame after the transparent image, and one after
    /// it that carries a newer image, starts the return: the image rides as many frames as
    /// the stream's buffers (a consumer that reads only its newest buffer ends on it).
    pub(super) fn told(&mut self, frame: FrameCursor, meta: &CursorMeta) {
        if !matches!(meta, CursorMeta::On { bitmap, .. } if bitmap.is_some()) {
            return;
        }
        if frame.showing == Showing::Embedded {
            self.transparent = true;
            return;
        }
        let newest = matches!(self.plain_image(frame.showing), Some((_, true)));
        if newest {
            self.kept = self.pending.take();
        } else if self.transparent {
            // An invisible image waiting while the cursor shows is stale.
            self.pending = None;
        }
        let returns = std::mem::take(&mut self.transparent) || (newest && self.owed > 0);
        self.owed = if returns {
            self.retold.saturating_sub(1)
        } else {
            self.owed.saturating_sub(1)
        };
    }

    /// What the image shows was asked for under another `[capture] policy_cursor`: the image
    /// asked for or read back and not told yet is never told, and the next is asked for at
    /// once and drawn whole. What the consumer holds stays until then.
    pub(super) fn forget_image(&mut self) {
        self.riding = None;
        self.drawn = None;
        self.pending = None;
        // The frame that told an invisible image may have been taken back: it is told again if
        // the cursor is still hidden.
        self.hidden = false;
        self.shows = None;
        self.seen = None;
    }

    /// The device was lost: the image drawn on it is abandoned, and the next one is drawn
    /// whole on the new device. What the consumer holds stays (the consumer's, not the
    /// device's).
    pub(super) fn device_lost(&mut self) {
        self.riding = None;
        self.drawn = None;
        self.shows = None;
        self.seen = None;
    }
}

/// The image read back, as the metadata carries it.
fn read_bitmap(image: HostImage) -> Option<CursorBitmap> {
    Some(CursorBitmap {
        width: u32::try_from(image.size.w()).ok()?,
        height: u32::try_from(image.size.h()).ok()?,
        pixels: image.into_packed()?.into(),
    })
}

/// A theme's image as a capture of `size` would read it back, if it fills the capture pixel for
/// pixel. The offscreen would not change it: the image is drawn alone, 1:1 over nothing; its
/// values are the blend space's (ADR-004), which hold every 8-bit code; and SDR's encode only
/// clamps them. The channels alone change places: DRM's ARGB8888 is blue first in memory, the
/// metadata's RGBA red.
fn theme_bitmap(image: &SceneImage, size: Size<i32, Framebuffer>) -> Option<CursorBitmap> {
    let (width, height) = (u32::try_from(size.w()).ok()?, u32::try_from(size.h()).ok()?);
    let fills = (image.size.w(), image.size.h()) == (size.w(), size.h())
        && (image.loc.x(), image.loc.y()) == (0.0, 0.0);
    let (pixels, rest) = image.pixels.as_chunks::<4>();
    let whole = rest.is_empty()
        && u64::try_from(pixels.len()).ok() == Some(u64::from(width) * u64::from(height));
    (fills && whole).then(|| CursorBitmap {
        width,
        height,
        pixels: pixels
            .iter()
            .flat_map(|&[blue, green, red, alpha]| [red, green, blue, alpha])
            .collect(),
    })
}

#[cfg(test)]
mod tests;
