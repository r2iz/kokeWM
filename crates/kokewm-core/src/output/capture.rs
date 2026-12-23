// SPDX-License-Identifier: GPL-3.0-or-later
//! The captures an output's frame carries (ADR-010 decisions 2, 3 and 12): what the app asks
//! the renderer to encode into a capture's buffer with the output's next frame, or without a
//! frame when none comes, and how the renderer answers each one.
//!
//! Each [`CaptureEncode`] holds a [`CaptureTicket`], a one-shot answer: the renderer fulfils
//! it once the capture's encode was submitted ([`CaptureOutcome::Drawn`], with what completes
//! the frame) or found nothing new to draw ([`CaptureOutcome::Unchanged`]); a capture it
//! could not draw (the frame failed, the scene was unknown) drops its ticket, and the app's
//! [`CaptureReceipt`] says so, so that the next frame takes it again.

use std::cell::RefCell;
use std::fmt;
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::task::Poll;

use koke_color::{DisplayLuminance, EncodePlan, Nits, OutputColor};
use koke_geom::{Framebuffer, Rect, Size};
use koke_render::EncodeDamage;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Buffer as _, Fourcc};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::utils::{Physical, Rectangle};

use crate::capture::ScenePoint;

/// One capture an output's frame encodes into a capture's buffer. Its clones share the
/// one ticket: the first answer counts.
#[derive(Clone, Debug)]
pub(crate) struct CaptureEncode {
    pub(crate) dest: CaptureDest,
    /// What the capture's reader changed in its buffer: drawn whatever changed in the scene.
    pub(crate) damage: Vec<Rect<i32, Framebuffer>>,
    /// The capture shows the cursor.
    pub(crate) cursor: bool,
    /// What the capture's target shows now (`None`: nothing known): what is drawn is what
    /// changed since.
    pub(crate) since: Option<ScenePoint>,
    /// Drawn even if nothing changed (a first frame, a resend).
    pub(crate) force: bool,
    /// What the capture's reader saw last, when that is not what its target shows (a
    /// stream's target is one of several): nothing is drawn unless something changed since
    /// (and `force` is not set). `None`: `since` decides.
    pub(crate) news_since: Option<ScenePoint>,
    /// How the encode treats values beyond SDR white when the source shows HDR (an HDR
    /// output's scene, a window's layer).
    pub(crate) tone: CaptureTone,
    pub(crate) ticket: CaptureTicket,
}

impl CaptureEncode {
    /// Its buffer is an HDR stream's (XR30, a memfd or a dmabuf): only an HDR scene's own PQ
    /// encode fills it, so an image encoded from an SDR scene is not reused for it.
    pub(crate) fn requires_pq(&self) -> bool {
        let format = match &self.dest {
            CaptureDest::Memfd(dest) => dest.format,
            CaptureDest::Dmabuf(dmabuf) => dmabuf.format().code,
            CaptureDest::AwaitedDmabuf(_) | CaptureDest::Shm { .. } | CaptureDest::Host { .. } => {
                return false;
            }
        };
        format == Fourcc::Xrgb2101010
    }

    /// XR30 carries the output's own PQ encode. A layer has no output plan and
    /// retains extended values for the existing SDR adaptation.
    pub(crate) fn color_plan(&self, source: Option<EncodePlan>) -> EncodePlan {
        if self.requires_pq()
            && let Some(plan) = source
        {
            return plan;
        }
        self.tone
            .encode_plan(source.is_none_or(|plan| plan.pq().is_some()))
    }
}

/// How a capture of a source that shows HDR (an HDR output's scene, a window's layer, both in
/// the blend space and beyond SDR white) is encoded into its 8-bit buffer (m5b-plan 4.11;
/// ADR-029 decision 25). A source that shows SDR only is always encoded with SDR's plan.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum CaptureTone {
    /// SDR's encode clips what is beyond SDR white (ADR-010 decision 8): M3's picture, byte
    /// for byte.
    #[default]
    Clip,
    /// Tone mapped toward SDR white and gamut mapped into BT.709 (koke-color's
    /// `OutputColor::SdrToneMapped`): SDR white drops to linear 0.9 (8-bit 243).
    ToneMapped,
    /// A window's layer (its decoded values) whose window an SDR output shows through the
    /// clamp (managed color within SDR white): clamped at SDR white and gamut mapped into
    /// BT.709 as that output shows it (koke-color's `EncodePlan::sdr_gamut_mapped`, J-3043),
    /// where the clip would cut its colors outside BT.709 channel by channel.
    GamutMapped,
}

impl CaptureTone {
    /// The encode of a capture of a source that shows HDR if `hdr`.
    pub(crate) fn encode_plan(self, hdr: bool) -> EncodePlan {
        match (self, hdr) {
            (Self::ToneMapped, true) => tone_mapped_capture().encode_plan(),
            (Self::GamutMapped, _) => EncodePlan::sdr_gamut_mapped(),
            (Self::Clip, _) | (Self::ToneMapped, false) => OutputColor::Sdr.encode_plan(),
        }
    }
}

/// The tone-mapped capture's color. Its curve and gamut map depend on neither the HDR
/// output's reference white nor its display (koke-color's J-2582), and a window's layer has
/// neither: the default reference white and an HDR10 display of 1000 cd/m² stand for them.
fn tone_mapped_capture() -> OutputColor {
    let nits = |v: f64| Nits::new(v).expect("a valid luminance");
    OutputColor::SdrToneMapped {
        reference_white: nits(203.0),
        source: DisplayLuminance {
            peak: nits(1000.0),
            max_frame_average: nits(400.0),
            min: nits(0.005),
        },
    }
}

/// The buffer a capture is encoded into.
#[derive(Clone, Debug)]
pub(crate) enum CaptureDest {
    /// A dmabuf the encode writes once its pending readers are done, which the GPU waits
    /// for (a PipeWire stream's buffer).
    Dmabuf(Dmabuf),
    /// A client's dmabuf the encode writes without waiting for its pending readers and
    /// writers on the GPU: the app lets it ride only once they were done (an image-copy
    /// frame's; ADR-010 decision 11 as amended by CP-M3-1b's E1-01), so a client's work on
    /// it cannot hold the queue of every output.
    AwaitedDmabuf(Dmabuf),
    /// A client's shm buffer: the encode writes the compositor's own image (kept for the
    /// capture under `image`), which is read back and written into the buffer.
    Shm {
        buffer: WlBuffer,
        image: CaptureImageKey,
        /// The nonempty scene rectangle filling the buffer, or the whole scene if absent.
        crop: Option<Rect<i32, Framebuffer>>,
    },
    /// The compositor's own memory (a screenshot, `app::screenshot`): the encode writes the
    /// capture's own image (kept under `image`) in `format`, which is read back into `pixels`.
    Host {
        image: CaptureImageKey,
        pixels: HostPixels,
        format: HostFormat,
        /// The nonempty scene rectangle encoded and read back alone (the pixels are then its
        /// own, from its corner), or the whole scene if absent.
        crop: Option<Rect<i32, Framebuffer>>,
    },
    /// A memfd of kokeWM's (a PipeWire stream's buffer): as an shm buffer, through the
    /// capture's own image.
    Memfd(MemfdDest),
}

/// A memfd a capture's rows are written into: linear, `stride` bytes a row.
#[derive(Clone, Debug)]
pub(crate) struct MemfdDest {
    pub(crate) fd: Rc<OwnedFd>,
    pub(crate) size: Size<i32, Framebuffer>,
    pub(crate) format: Fourcc,
    pub(crate) stride: u32,
    /// The capture's own image, which the encode writes.
    pub(crate) image: CaptureImageKey,
}

/// Where a capture into the compositor's memory puts its pixels once its readback
/// completed: shared by the app, which takes them, and the renderer's delivery.
#[derive(Clone, Debug, Default)]
pub(crate) struct HostPixels(Rc<RefCell<Option<HostImage>>>);

/// The format a capture into the compositor's memory is drawn and read back in.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum HostFormat {
    /// XBGR8888: each pixel's bytes red, green, blue and one unused (an output's scene: the
    /// screenshots of `Shell.Screenshot`, the picks, the colour pick).
    Opaque,
    /// ABGR8888: each pixel's bytes red, green, blue and alpha as the encode writes them (a
    /// window's layer, whose margin is transparent). With [`CaptureTone::Clip`] the colour is
    /// premultiplied by the alpha in the blend space's encoding, each channel clamped alone;
    /// [`CaptureTone::ToneMapped`] and [`CaptureTone::GamutMapped`] adapt the premultiplied
    /// colour as if it were opaque and then write the alpha, so a translucent pixel's colour
    /// divided by its alpha is approximate (judgment-log 149.4).
    Alpha,
}

impl HostFormat {
    /// The DRM format of the capture's own image and of its rows read back.
    pub(crate) fn fourcc(self) -> Fourcc {
        match self {
            Self::Opaque => Fourcc::Xbgr8888,
            Self::Alpha => Fourcc::Abgr8888,
        }
    }
}

/// The pixels read back of a capture into the compositor's memory (the scene's, or its
/// crop's): rows of `size`, `stride` bytes apart, in the [`HostFormat`] its capture asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostImage {
    pub(crate) size: Size<i32, Framebuffer>,
    pub(crate) stride: usize,
    pub(crate) bytes: Vec<u8>,
}

impl HostImage {
    /// The pixels' rows without padding, in the allocation they were read back into; `None`
    /// if the bytes hold fewer rows than the size, or a stride is narrower than the width.
    pub(crate) fn into_packed(self) -> Option<Vec<u8>> {
        let row = self.size.w().unsigned_abs() as usize * 4;
        let rows = self.size.h().unsigned_abs() as usize;
        let Self {
            stride, mut bytes, ..
        } = self;
        let end = rows.checked_sub(1).map_or(0, |last| last * stride + row);
        if stride < row || bytes.len() < end {
            return None;
        }
        if stride > row {
            for y in 1..rows {
                bytes.copy_within(y * stride..y * stride + row, y * row);
            }
        }
        bytes.truncate(rows * row);
        Some(bytes)
    }
}

impl HostPixels {
    /// No pixels yet.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// The readback completed with `image`.
    pub(crate) fn put(&self, image: HostImage) {
        *self.0.borrow_mut() = Some(image);
    }

    /// The pixels, once they were put (taken once).
    pub(crate) fn take(&self) -> Option<HostImage> {
        self.0.borrow_mut().take()
    }
}

/// What keeps a capture's own image (the shm path's) in the renderer: the image lives while
/// a clone of its key does (ADR-010 decision 11; the renderer's caches never keep what they
/// key alive).
#[derive(Clone, Debug, Default)]
pub(crate) struct CaptureImageKey(Rc<()>);

impl CaptureImageKey {
    /// A key of no image yet.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// The key's identity, which the renderer's cache holds without keeping it alive.
    pub(crate) fn downgrade(&self) -> std::rc::Weak<()> {
        Rc::downgrade(&self.0)
    }
}

/// How the renderer answered a capture.
#[derive(Debug)]
pub(crate) enum CaptureOutcome {
    /// Its encode was submitted.
    Drawn(CaptureDrawn),
    /// Nothing changed since the capture's previous frame; nothing was drawn.
    Unchanged,
    /// Its buffer cannot be drawn into (a format or size the renderer does not write, or a
    /// buffer object the frame also uses, such as a window's buffer).
    Refused,
}

/// A capture whose encode was submitted.
#[derive(Debug)]
pub(crate) struct CaptureDrawn {
    /// What the frame shows.
    pub(crate) scene: ScenePoint,
    /// What changed since the capture's previous frame (its damage).
    pub(crate) damage: EncodeDamage,
    /// How values beyond SDR white were encoded: the capture's tone if its source showed
    /// HDR (an HDR output's scene, a window's layer), `None` if it showed SDR only.
    pub(crate) tone: Option<CaptureTone>,
    /// Completes the frame once its GPU work has.
    pub(crate) delivery: Box<dyn CaptureDelivery>,
}

/// Completes a drawn capture: waits for its GPU work, then puts its pixels into its buffer
/// (a readback written into an shm buffer).
pub(crate) trait CaptureDelivery: fmt::Debug {
    /// Never blocks: `Pending` while the GPU works, then the outcome of putting the pixels
    /// into the buffer.
    fn poll(&mut self) -> Poll<Result<(), DeliveryError>>;
}

/// A drawn capture could not be put into its buffer.
#[derive(Debug, thiserror::Error)]
#[error("the captured frame could not be written into its buffer: {0}")]
pub(crate) struct DeliveryError(#[source] pub(crate) Box<dyn std::error::Error + Send + Sync>);

/// The renderer's side of a capture's one answer; its clones are the same ticket.
#[derive(Clone, Debug)]
pub(crate) struct CaptureTicket(Rc<RefCell<Option<CaptureOutcome>>>);

/// The app's side of a capture's one answer.
#[derive(Debug)]
pub(crate) struct CaptureReceipt {
    slot: Rc<RefCell<Option<CaptureOutcome>>>,
    /// The answer was taken.
    taken: bool,
}

/// Where a capture's answer stands.
#[derive(Debug)]
pub(crate) enum Receipt {
    /// The renderer holds the ticket and did not answer yet.
    Waiting,
    Answered(CaptureOutcome),
    /// The renderer dropped the ticket without an answer: it drew nothing.
    Dropped,
}

/// A ticket and its receipt.
pub(crate) fn capture_ticket() -> (CaptureTicket, CaptureReceipt) {
    let slot = Rc::new(RefCell::new(None));
    (
        CaptureTicket(slot.clone()),
        CaptureReceipt { slot, taken: false },
    )
}

impl CaptureTicket {
    /// Answers the capture, unless a clone of the ticket answered it already.
    pub(crate) fn fulfil(self, outcome: CaptureOutcome) {
        self.0.borrow_mut().get_or_insert(outcome);
    }
}

impl CaptureReceipt {
    /// Where the answer stands; an answer is taken once (later: [`Receipt::Dropped`]).
    pub(crate) fn take(&mut self) -> Receipt {
        if !self.taken
            && let Some(outcome) = self.slot.borrow_mut().take()
        {
            self.taken = true;
            return Receipt::Answered(outcome);
        }
        if !self.taken && Rc::strong_count(&self.slot) > 1 {
            Receipt::Waiting
        } else {
            Receipt::Dropped
        }
    }
}

/// An output's view of the renderer that encodes captures (ADR-010 decisions 2 and 3).
pub(crate) trait CaptureView {
    type Error: std::error::Error + Send + Sync + 'static;

    /// The output's next frame shows the cursor over `region` (the output's Physical space,
    /// before its transform; `None`: no cursor), whether or not it draws it: a frame that
    /// changes nothing under the cursor does not draw it (Smithay draws no element without
    /// damage), and still shows it to the captures it carries and to those encoded from its
    /// scene later (ADR-010 decision 7; CP-M3-1b's E1-03).
    fn show_cursor(&mut self, region: Option<Rectangle<i32, Physical>>);

    /// Gives the output's next frame `captures` to carry: a frame that is submitted
    /// answers them; the others stay for [`CaptureView::capture_rest`]. A capture whose
    /// buffer cannot be drawn into is answered [`CaptureOutcome::Refused`] at once.
    fn ride(&mut self, captures: Vec<CaptureEncode>);

    /// Encodes the captures no frame carried from the scene as it is, in one submission:
    /// its point, or `None` if none was submitted (none waited, or nothing changed, or the
    /// scene is unknown until a frame redraws it, which drops them). Forgets every capture
    /// given to [`CaptureView::ride`] either way.
    fn capture_rest(&mut self) -> Result<Option<koke_resource::retire::GpuPoint>, Self::Error>;

    /// The frame given the captures of [`CaptureView::ride`] failed: those it did not carry
    /// are let go unanswered, as [`CaptureView::capture_rest`] lets them go while the scene
    /// is unknown (their senders ask again with a later frame). A frame that failed before it
    /// was drawn left the scene as the frame before showed it, an overlay's stand-in
    /// included, which no capture is to read (ADR-010 decision 3; H1-1).
    fn abandon_rest(&mut self);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_receipt_tells_an_answer_once_and_a_dropped_ticket() {
        let (ticket, mut receipt) = capture_ticket();
        assert!(matches!(receipt.take(), Receipt::Waiting));
        ticket.clone().fulfil(CaptureOutcome::Unchanged);
        ticket.fulfil(CaptureOutcome::Refused);
        assert!(
            matches!(receipt.take(), Receipt::Answered(CaptureOutcome::Unchanged)),
            "the first answer counts"
        );
        assert!(matches!(receipt.take(), Receipt::Dropped), "taken once");
        let (ticket, mut receipt) = capture_ticket();
        drop(ticket);
        assert!(matches!(receipt.take(), Receipt::Dropped));
    }

    /// m5b-plan 4.11: a source that shows SDR only, and the clip, take SDR's encode (M3's
    /// picture); the tone map of an HDR source takes koke-color's tone-mapped capture, whose
    /// SDR white is 8-bit 243 and whose highlights stay below 255.
    #[test]
    fn a_capture_tone_chooses_its_encode() {
        let sdr = OutputColor::Sdr.encode_plan();
        assert_eq!(CaptureTone::default(), CaptureTone::Clip, "M3's path");
        assert_eq!(CaptureTone::Clip.encode_plan(true), sdr);
        assert_eq!(CaptureTone::Clip.encode_plan(false), sdr);
        assert_eq!(
            CaptureTone::ToneMapped.encode_plan(false),
            sdr,
            "an SDR source"
        );
        let tone_mapped = CaptureTone::ToneMapped.encode_plan(true);
        assert!(tone_mapped.tone_curve().is_some(), "{tone_mapped:?}");
        let code = |v: f64| (tone_mapped.apply([v; 3])[0] * 255.0).round();
        assert_eq!(code(1.0), 243.0, "SDR white");
        assert!(
            code(2.0) > code(1.0) && code(2.0) < 255.0,
            "a highlight is compressed"
        );
    }

    /// The rows move up over their padding in place: no second buffer of the picture's size;
    /// bytes that do not hold the size are none.
    #[test]
    fn packed_pixels_keep_their_allocation() {
        let image = |w, h, stride, bytes: Vec<u8>| HostImage {
            size: Size::new(w, h).expect("a size"),
            stride,
            bytes,
        };
        let padded: Vec<u8> = (0..32).collect();
        let at = padded.as_ptr();
        // The last row needs no padding.
        let packed = image(2, 3, 12, padded).into_packed().expect("three rows");
        let expected: Vec<u8> = (0..8).chain(12..20).chain(24..32).collect();
        assert_eq!(packed, expected);
        assert_eq!(packed.as_ptr(), at, "in place");
        let tight: Vec<u8> = (0..16).collect();
        assert_eq!(image(2, 2, 8, tight.clone()).into_packed(), Some(tight));
        assert_eq!(image(2, 3, 12, vec![0; 31]).into_packed(), None, "short");
        assert_eq!(image(2, 1, 4, vec![0; 64]).into_packed(), None, "narrow");
        assert_eq!(image(2, 0, 8, Vec::new()).into_packed(), Some(Vec::new()));
    }

    /// J-3043: a wide-gamut SDR window's capture from its layer takes koke-color's
    /// gamut-mapped encode (the window's clamp and gamut map toward SDR), whatever the
    /// source shows.
    #[test]
    fn the_gamut_mapped_tone_takes_the_gamut_mapped_encode() {
        for hdr in [true, false] {
            let plan = CaptureTone::GamutMapped.encode_plan(hdr);
            assert_eq!(plan, EncodePlan::sdr_gamut_mapped(), "{hdr}");
            assert_ne!(plan, OutputColor::Sdr.encode_plan(), "{hdr}: not the clip");
        }
    }
}
