// SPDX-License-Identifier: GPL-3.0-or-later
//! Captures in the adapter (ADR-010 decisions 2, 3, 9, 11 and 12): a capture's buffer
//! resolved into what the encode writes, how much of it each capture redraws, and how a
//! drawn capture reaches its buffer.
//!
//! - A client's dmabuf is imported as a render target: an image-copy frame's with its users
//!   awaited (the app lets the frame ride only once the buffer is idle; CP-M3-1b's E1-01),
//!   a PipeWire stream's in the render target cache (koke-gpu waits for its readers before
//!   the encode writes it). Its frame completes with the submission. A capture whose
//!   buffer object the frame also uses (a window shows it) is refused alone (E1-02).
//! - A client's shm buffer is drawn through the capture's own image ([`CaptureImages`],
//!   kept while the app keeps the capture's key, made again on another size or format or
//!   device): the image is encoded where the scene changed since it was last drawn (all of
//!   it by an encode whose tone or cursor flag differs from the image's last one), the
//!   capture's damage or its entire crop is read back in the same submission, and written
//!   into the client's pool once the submission completed (`ShmBuffer::write_rows`).
//! - A memfd of kokeWM's (a PipeWire stream's buffer) is drawn as an shm buffer is, and its
//!   rows written with `pwrite` (no mapping).
//! - A capture into the compositor's memory (a screenshot, a window's layer) is drawn through
//!   its own image as an shm buffer is, in its `HostFormat` (an output's scene opaque, a
//!   window's layer with its alpha), and read back whole into its pixels.
//! - A capture redraws what changed in the scene since its previous frame, plus what its
//!   reader asks for; it draws nothing when nothing changed, unless forced.

use std::os::fd::OwnedFd;
use std::rc::{Rc, Weak};
use std::task::Poll;

use koke_geom::{Framebuffer, Rect, Size};
use koke_gpu::{HostReadback, RenderFence};
use koke_render::{
    CaptureImage, CursorDraw, EncodeDamage, EncodeDest, EncodeTarget, Encoded, RenderTarget,
};
use koke_resource::census::{Census, CensusKey, Tracked};
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;

use super::shm::{ShmBuffer, SourceRow};
use crate::capture::{CaptureHistory, ScenePoint};
use crate::output::capture::{
    CaptureDelivery, CaptureDest, CaptureDrawn, CaptureEncode, CaptureImageKey, CaptureOutcome,
    CaptureTone, DeliveryError, HostImage, HostPixels, MemfdDest,
};
use crate::vk_smithay::error::VkSmithayError;
use crate::vk_smithay::formats::fourcc_to_gpu;

/// The captures' own images (count and bytes, as the images' census counts them too).
pub(crate) const CAPTURE_BUFFERS: CensusKey = CensusKey::new("capture.buffers");
/// Readbacks of captures copied from the GPU and not yet written into their buffers (count
/// and bytes).
pub(crate) const CAPTURE_READBACK: CensusKey = CensusKey::new("capture.readback");

/// The captures' own images, keyed by their captures' keys without keeping them alive.
#[derive(Debug, Default)]
pub(crate) struct CaptureImages {
    entries: Vec<ImageEntry>,
}

#[derive(Debug)]
struct ImageEntry {
    key: Weak<()>,
    image: CaptureImage,
    /// What the image shows; `None` if unknown.
    holds: Option<ScenePoint>,
    /// How its pixels were encoded: an encode of another way draws all of it.
    way: Encoding,
    _tracked: Tracked,
}

/// How a capture's own image was encoded: with which tone (m5b-plan 4.11) and whether its
/// pixels embed the cursor (judgment-log 140: a cast's frames may embed it or not).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Encoding {
    tone: CaptureTone,
    cursor: bool,
}

impl Encoding {
    /// The way `encode` draws.
    fn of(encode: &CaptureEncode) -> Self {
        Self {
            tone: encode.tone,
            cursor: encode.cursor,
        }
    }
}

impl CaptureImages {
    /// Drops the images whose captures are gone.
    pub(crate) fn sweep(&mut self) {
        self.entries.retain(|e| e.key.strong_count() > 0);
    }

    /// Drops every image.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    /// The image of `key` of `size` and `format`, and what it shows to an encode of `way`
    /// (nothing known if its pixels were encoded another way): the one kept, or one `make`
    /// makes (counted in `census`), which replaces an image of another size or format.
    fn get(
        &mut self,
        key: &CaptureImageKey,
        (size, format, way): (Size<i32, Framebuffer>, DrmFourcc, Encoding),
        census: &Census,
        make: impl FnOnce() -> Result<CaptureImage, VkSmithayError>,
    ) -> Result<(CaptureImage, Option<ScenePoint>), VkSmithayError> {
        let weak = key.downgrade();
        let format = fourcc_to_gpu(format);
        if let Some(e) = self.entries.iter().find(|e| e.key.ptr_eq(&weak))
            && e.image.size() == size
            && e.image.format() == format
        {
            let holds = e.holds.filter(|_| e.way == way);
            return Ok((e.image.clone(), holds));
        }
        self.entries.retain(|e| !e.key.ptr_eq(&weak));
        let image = make()?;
        let bytes = u64::from(image.row_bytes()) * u64::from(size.h().unsigned_abs());
        self.entries.push(ImageEntry {
            key: weak,
            image: image.clone(),
            holds: None,
            way,
            _tracked: census.track_bytes(CAPTURE_BUFFERS, bytes),
        });
        Ok((image, None))
    }

    /// The image of `key` shows `holds` now, encoded `way`.
    fn held(&mut self, key: &Weak<()>, holds: Option<ScenePoint>, way: Encoding) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.key.ptr_eq(key)) {
            e.holds = holds;
            e.way = way;
        }
    }
}

/// A capture's own image, made for it.
type MadeImage = Result<CaptureImage, VkSmithayError>;

/// A capture resolved for its output's next frame.
#[derive(Debug)]
pub(crate) struct Riding {
    encode: CaptureEncode,
    dest: RidingDest,
}

#[derive(Debug)]
enum RidingDest {
    Target(RenderTarget),
    Shm {
        image: CaptureImage,
        /// What the image showed when the capture was resolved.
        holds: Option<ScenePoint>,
        buffer: HostRows,
        key: Weak<()>,
    },
    Host {
        image: CaptureImage,
        /// What the image showed when the capture was resolved.
        holds: Option<ScenePoint>,
        pixels: HostPixels,
        key: Weak<()>,
    },
}

impl RidingDest {
    /// The capture's own image and what it showed (the shm and host paths).
    fn own_image(&self) -> Option<(&CaptureImage, Option<ScenePoint>, &Weak<()>)> {
        match self {
            Self::Target(_) => None,
            Self::Shm {
                image, holds, key, ..
            }
            | Self::Host {
                image, holds, key, ..
            } => Some((image, *holds, key)),
        }
    }
}

/// Where a read-back capture's rows go.
#[derive(Debug)]
enum HostRows {
    Shm(WlBuffer),
    Memfd { fd: Rc<OwnedFd>, stride: u32 },
}

fn fits_shm(
    size: Size<i32, Framebuffer>,
    crop: Option<Rect<i32, Framebuffer>>,
    buffer: (i32, i32),
) -> bool {
    let full = Rect::from_size(size);
    let region = crop.unwrap_or(full);
    full.intersection(&region) == Some(region) && buffer == (region.width(), region.height())
}

/// Resolves `encode` for a scene of `size`: its buffer's render target, or its own image
/// (made with `make_image`, kept in `images`). A buffer the renderer cannot draw into (not
/// the requested size, a format it does not write) is answered [`CaptureOutcome::Refused`]
/// and `None` returned.
pub(in crate::vk_smithay) fn resolve(
    encode: CaptureEncode,
    size: Size<i32, Framebuffer>,
    images: &mut CaptureImages,
    census: &Census,
    bind: impl FnOnce(&Dmabuf, bool) -> Result<RenderTarget, VkSmithayError>,
    make_image: impl FnOnce(Size<i32, Framebuffer>, DrmFourcc) -> MadeImage,
) -> Option<Riding> {
    let dest = match &encode.dest {
        CaptureDest::Dmabuf(dmabuf) | CaptureDest::AwaitedDmabuf(dmabuf) => {
            let awaited = matches!(encode.dest, CaptureDest::AwaitedDmabuf(_));
            bind(dmabuf, awaited)
                .ok()
                .filter(|target| target.size() == size)
                .map(RidingDest::Target)
        }
        CaptureDest::Shm {
            buffer,
            image,
            crop,
        } => ShmBuffer::of(buffer)
            .ok()
            .filter(|shm| fits_shm(size, *crop, (shm.size.w, shm.size.h)))
            .and_then(|shm| {
                let (image, holds) = images
                    .get(
                        image,
                        (size, shm.format, Encoding::of(&encode)),
                        census,
                        || make_image(size, shm.format),
                    )
                    .ok()?;
                Some(RidingDest::Shm {
                    image,
                    holds,
                    buffer: HostRows::Shm(buffer.clone()),
                    key: encode_key(&encode),
                })
            }),
        CaptureDest::Memfd(MemfdDest {
            fd,
            size: memfd_size,
            format,
            stride,
            image,
        }) => (*memfd_size == size)
            .then(|| {
                images.get(
                    image,
                    (size, *format, Encoding::of(&encode)),
                    census,
                    || make_image(size, *format),
                )
            })
            .and_then(Result::ok)
            .map(|(image, holds)| RidingDest::Shm {
                image,
                holds,
                buffer: HostRows::Memfd {
                    fd: Rc::clone(fd),
                    stride: *stride,
                },
                key: encode_key(&encode),
            }),
        CaptureDest::Host {
            image,
            pixels,
            format,
        } => {
            let fourcc = format.fourcc();
            images
                .get(image, (size, fourcc, Encoding::of(&encode)), census, || {
                    make_image(size, fourcc)
                })
                .ok()
                .map(|(image, holds)| RidingDest::Host {
                    image,
                    holds,
                    pixels: pixels.clone(),
                    key: encode_key(&encode),
                })
        }
    };
    match dest {
        Some(dest) => Some(Riding { encode, dest }),
        None => {
            encode.ticket.fulfil(CaptureOutcome::Refused);
            None
        }
    }
}

fn encode_key(encode: &CaptureEncode) -> Weak<()> {
    match &encode.dest {
        CaptureDest::Shm { image, .. }
        | CaptureDest::Memfd(MemfdDest { image, .. })
        | CaptureDest::Host { image, .. } => image.downgrade(),
        CaptureDest::Dmabuf(_) | CaptureDest::AwaitedDmabuf(_) => Weak::new(),
    }
}

/// How one capture is drawn this time.
#[derive(Debug)]
pub(in crate::vk_smithay) struct Plan {
    /// What changed since the capture's previous frame.
    since: EncodeDamage,
    /// What the encode writes into the capture's target.
    encode: EncodeDamage,
    /// The part of the target read back (the shm path).
    readback: Option<Readback>,
}

impl Plan {
    /// The cached image covers the scene, but a fresh client buffer needs the entire crop.
    fn cropped(
        history: &CaptureHistory,
        crop: Rect<i32, Framebuffer>,
        holds: Option<ScenePoint>,
        news_since: Option<ScenePoint>,
        force: bool,
    ) -> Option<Self> {
        if !force
            && let EncodeDamage::Partial(rects) = history.since(news_since)
            && !rects.iter().any(|r| r.intersects(&crop))
        {
            return None;
        }
        Some(Self {
            since: EncodeDamage::Full,
            encode: history.since(holds),
            readback: Some(Readback::Crop(crop)),
        })
    }
}

/// The plan of each of `riding` against the scene's `history` (now including this frame's
/// changes): `None` for a capture that draws nothing.
pub(in crate::vk_smithay) fn plan(
    history: &CaptureHistory,
    riding: &[Riding],
    size: Size<i32, Framebuffer>,
) -> Vec<Option<Plan>> {
    let full = Rect::from_size(size);
    riding
        .iter()
        .map(|r| {
            if let CaptureDest::Shm {
                crop: Some(crop), ..
            } = &r.encode.dest
                && let RidingDest::Shm { holds, .. } = &r.dest
            {
                return Plan::cropped(
                    history,
                    *crop,
                    *holds,
                    r.encode.news_since.or(r.encode.since),
                    r.encode.force,
                );
            }
            let since = history.since(r.encode.since);
            let news = r.encode.news_since.map(|p| history.since(Some(p)));
            let unchanged = matches!(
                news.as_ref().unwrap_or(&since),
                EncodeDamage::Partial(rects) if rects.is_empty()
            );
            if unchanged && !r.encode.force {
                return None;
            }
            let asked = with(&since, &r.encode.damage);
            Some(match (&r.dest, r.dest.own_image()) {
                (RidingDest::Target(_), _) | (_, None) => Plan {
                    since,
                    encode: asked,
                    readback: None,
                },
                // The memory's pixels are read back whole.
                (RidingDest::Host { .. }, Some((_, holds, _))) => Plan {
                    encode: history.since(holds),
                    readback: Some(Readback::InPlace(full)),
                    since,
                },
                (RidingDest::Shm { .. }, Some((_, holds, _))) => Plan {
                    encode: history.since(holds),
                    readback: match &asked {
                        EncodeDamage::Full => Some(full),
                        EncodeDamage::Partial(rects) => {
                            crate::capture::bounding_box(rects).and_then(|r| r.intersection(&full))
                        }
                    }
                    .map(Readback::InPlace),
                    since,
                },
            })
        })
        .collect()
}

/// `damage` and `more` together.
fn with(damage: &EncodeDamage, more: &[Rect<i32, Framebuffer>]) -> EncodeDamage {
    match damage {
        EncodeDamage::Full => EncodeDamage::Full,
        EncodeDamage::Partial(rects) => {
            EncodeDamage::Partial(rects.iter().chain(more).copied().collect())
        }
    }
}

/// The encode targets of the planned captures of `riding`, in order, showing `cursor` if
/// they embed it. A window layer has no output encode.
pub(in crate::vk_smithay) fn targets<'r>(
    riding: &'r [Riding],
    plans: &[Option<Plan>],
    cursor: Option<CursorDraw>,
    source: Option<koke_color::EncodePlan>,
) -> Vec<EncodeTarget<'r>> {
    riding
        .iter()
        .zip(plans)
        .filter_map(|(r, plan)| {
            let plan = plan.as_ref()?;
            let dest = match (&r.dest, r.dest.own_image()) {
                (RidingDest::Target(target), _) => EncodeDest::Target(target),
                (_, Some((image, _, _))) => EncodeDest::Image(image),
                (_, None) => unreachable!("only a render target has no image of its own"),
            };
            Some(EncodeTarget {
                dest,
                damage: plan.encode.clone(),
                color: r.encode.color_plan(source),
                cursor: cursor.filter(|_| r.encode.cursor),
                readback: plan.readback.map(Readback::source),
            })
        })
        .collect()
}

/// Answers each capture of `riding` once `encoded` (the submission of the planned ones,
/// which shows the scene at `now`, of a source that shows HDR if `hdr`) was submitted;
/// records what the captures' own images show in `images`. A capture the submission refused
/// (its buffer object aliases one the frame uses) is answered [`CaptureOutcome::Refused`].
pub(in crate::vk_smithay) fn answer(
    riding: Vec<Riding>,
    plans: Vec<Option<Plan>>,
    encoded: Encoded,
    now: ScenePoint,
    hdr: bool,
    images: &mut CaptureImages,
    census: &Census,
) {
    let mut readbacks = encoded.readbacks.into_iter().zip(encoded.refused);
    for (r, plan) in riding.into_iter().zip(plans) {
        let Some(plan) = plan else {
            r.encode.ticket.fulfil(CaptureOutcome::Unchanged);
            continue;
        };
        let (readback, refused) = readbacks.next().unwrap_or((None, false));
        if refused {
            if let Some((_, _, key)) = r.dest.own_image() {
                images.held(key, None, Encoding::of(&r.encode));
            }
            r.encode.ticket.fulfil(CaptureOutcome::Refused);
            continue;
        }
        let delivery: Box<dyn CaptureDelivery> = match r.dest {
            RidingDest::Target(_) => Box::new(DmabufDelivery(encoded.fence.clone())),
            RidingDest::Shm { buffer, key, .. } => {
                let holds = (hdr || !r.encode.requires_pq()).then_some(now);
                images.held(&key, holds, Encoding::of(&r.encode));
                match (readback, plan.readback) {
                    (Some(readback), Some(copy)) => {
                        let bytes = u64::from(readback.stride())
                            * copy.source().height().unsigned_abs() as u64;
                        Box::new(ShmDelivery {
                            readback,
                            copy,
                            buffer,
                            _tracked: census.track_bytes(CAPTURE_READBACK, bytes),
                        })
                    }
                    (None, Some(Readback::Crop(_))) => Box::new(Unreadable),
                    // Nothing to write (the damage lay outside the buffer).
                    _ => Box::new(DmabufDelivery(encoded.fence.clone())),
                }
            }
            RidingDest::Host { pixels, key, .. } => {
                images.held(&key, Some(now), Encoding::of(&r.encode));
                match (readback, plan.readback) {
                    (Some(readback), Some(copy)) => {
                        let rect = copy.source();
                        let bytes =
                            u64::from(readback.stride()) * rect.height().unsigned_abs() as u64;
                        Box::new(HostDelivery {
                            readback,
                            rect,
                            pixels,
                            _tracked: census.track_bytes(CAPTURE_READBACK, bytes),
                        })
                    }
                    _ => Box::new(Unreadable),
                }
            }
        };
        r.encode.ticket.fulfil(CaptureOutcome::Drawn(CaptureDrawn {
            scene: now,
            damage: plan.since,
            tone: hdr.then_some(r.encode.tone),
            delivery,
        }));
    }
}

/// Answers each capture of `riding` that nothing changed for it (none was planned).
pub(in crate::vk_smithay) fn answer_unchanged(riding: Vec<Riding>) {
    for r in riding {
        r.encode.ticket.fulfil(CaptureOutcome::Unchanged);
    }
}

/// Records that the captures' own images of `riding` show nothing known (their submission
/// failed), and drops the captures unanswered.
pub(in crate::vk_smithay) fn abandon(riding: Vec<Riding>, images: &mut CaptureImages) {
    for r in riding {
        if let Some((_, _, key)) = r.dest.own_image() {
            images.held(key, None, Encoding::of(&r.encode));
        }
    }
}

/// A capture drawn into a dmabuf: complete with its submission.
#[derive(Debug)]
struct DmabufDelivery(RenderFence);

impl CaptureDelivery for DmabufDelivery {
    fn poll(&mut self) -> Poll<Result<(), DeliveryError>> {
        if self.0.is_signaled() {
            Poll::Ready(Ok(()))
        } else {
            Poll::Pending
        }
    }
}

/// A GPU copy of a scene rectangle, written at its scene coordinates or at the buffer origin.
#[derive(Clone, Copy, Debug)]
enum Readback {
    InPlace(Rect<i32, Framebuffer>),
    Crop(Rect<i32, Framebuffer>),
}

impl Readback {
    fn source(self) -> Rect<i32, Framebuffer> {
        match self {
            Self::InPlace(rect) | Self::Crop(rect) => rect,
        }
    }

    fn rows(
        self,
        bytes: &[u8],
        stride: usize,
    ) -> Result<impl Iterator<Item = SourceRow<'_>>, VkSmithayError> {
        let rect = self.source();
        let width = (rect.width().unsigned_abs() as usize)
            .checked_mul(4)
            .ok_or(VkSmithayError::InvalidSize)?;
        let height = rect.height().unsigned_abs() as usize;
        if rect.is_empty() || width > stride {
            return Err(VkSmithayError::InvalidSize);
        }
        let rows = bytes.chunks_exact(stride);
        if rows.len() < height {
            return Err(VkSmithayError::InvalidSize);
        }
        let (x, top) = match self {
            Self::InPlace(r) => (r.left().unsigned_abs(), r.top().unsigned_abs()),
            Self::Crop(_) => (0, 0),
        };
        Ok(rows.take(height).zip(top..).map(move |(row, y)| SourceRow {
            x,
            y,
            bytes: &row[..width],
        }))
    }
}

/// A capture read back for an shm buffer or a memfd: its rows are written into it once the
/// GPU copied them.
#[derive(Debug)]
struct ShmDelivery {
    readback: HostReadback,
    copy: Readback,
    buffer: HostRows,
    _tracked: Tracked,
}

impl CaptureDelivery for ShmDelivery {
    fn poll(&mut self) -> Poll<Result<(), DeliveryError>> {
        let Some(bytes) = self.readback.bytes() else {
            return Poll::Pending;
        };
        let stride = self.readback.stride() as usize;
        let mut rows = self
            .copy
            .rows(bytes, stride)
            .map_err(|e| DeliveryError(Box::new(e)))?;
        let written = match &self.buffer {
            HostRows::Shm(buffer) => ShmBuffer::of(buffer)
                .and_then(|shm| shm.write_rows(buffer, &mut rows))
                .map_err(|e| DeliveryError(Box::new(e))),
            HostRows::Memfd { fd, stride: to } => {
                write_memfd_rows(fd, *to, rows).map_err(|e| DeliveryError(Box::new(e)))
            }
        };
        Poll::Ready(written)
    }
}

/// Writes `rows` (each at its `x` pixel of its row `y`) into the memfd
/// `fd` of `stride` bytes a row.
fn write_memfd_rows<'a>(
    fd: &OwnedFd,
    stride: u32,
    rows: impl Iterator<Item = SourceRow<'a>>,
) -> std::io::Result<()> {
    for SourceRow { x, y, bytes } in rows {
        let mut offset = u64::from(y) * u64::from(stride) + u64::from(x) * 4;
        let mut left = bytes;
        while !left.is_empty() {
            let n = rustix::io::pwrite(fd, left, offset)?;
            if n == 0 {
                return Err(std::io::ErrorKind::WriteZero.into());
            }
            left = &left[n..];
            offset += n as u64;
        }
    }
    Ok(())
}

/// A capture read back for the compositor's memory: its rows are put into its pixels once
/// the GPU copied them.
#[derive(Debug)]
struct HostDelivery {
    readback: HostReadback,
    /// The whole scene.
    rect: Rect<i32, Framebuffer>,
    pixels: HostPixels,
    _tracked: Tracked,
}

impl CaptureDelivery for HostDelivery {
    fn poll(&mut self) -> Poll<Result<(), DeliveryError>> {
        let Some(bytes) = self.readback.bytes() else {
            return Poll::Pending;
        };
        let stride = self.readback.stride() as usize;
        let rows = self.rect.height().unsigned_abs() as usize;
        let Some(bytes) = bytes.get(..stride * rows) else {
            return Poll::Ready(Err(DeliveryError(
                format!("a readback of {} bytes for {rows} rows", bytes.len()).into(),
            )));
        };
        self.pixels.put(HostImage {
            size: self.rect.size(),
            stride,
            bytes: bytes.to_vec(),
        });
        Poll::Ready(Ok(()))
    }
}

/// A capture that required a readback but did not get one.
#[derive(Debug)]
struct Unreadable;

impl CaptureDelivery for Unreadable {
    fn poll(&mut self) -> Poll<Result<(), DeliveryError>> {
        Poll::Ready(Err(DeliveryError("the scene was not read back".into())))
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Framebuffer, Rect, Size};
    use koke_render::EncodeDamage;
    use koke_resource::census::Census;
    use smithay::backend::allocator::Fourcc as DrmFourcc;

    use super::{CaptureImages, Plan, Readback, fits_shm, resolve};
    use crate::capture::CaptureHistory;
    use crate::output::capture::{
        CaptureDest, CaptureEncode, CaptureImageKey, CaptureOutcome, HostFormat, HostPixels,
        Receipt, capture_ticket,
    };
    use crate::vk_smithay::error::VkSmithayError;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
        Rect::from_edges(l, t, r, b).expect("a valid rectangle")
    }

    #[test]
    fn shm_must_fit_the_whole_scene_or_an_exact_nonempty_crop() {
        let size = rect(0, 0, 7, 5).size();
        assert!(fits_shm(size, None, (7, 5)));
        assert!(!fits_shm(size, None, (3, 2)));
        let crop = rect(4, 3, 7, 5);
        assert!(fits_shm(size, Some(crop), (3, 2)));
        for wrong in [(7, 5), (2, 2), (3, 3)] {
            assert!(!fits_shm(size, Some(crop), wrong));
        }
        for invalid in [
            rect(-1, 0, 2, 2),
            rect(0, -1, 3, 1),
            rect(5, 3, 8, 5),
            rect(4, 4, 7, 6),
            rect(0, 0, 0, 2),
            rect(0, 0, 3, 0),
        ] {
            assert!(!fits_shm(
                size,
                Some(invalid),
                (invalid.width(), invalid.height())
            ));
        }
    }

    #[test]
    fn only_news_inside_the_crop_wakes_a_damage_copy() {
        let mut history = CaptureHistory::new();
        let last = history.now();
        let crop = rect(2, 1, 5, 3);
        history.push(EncodeDamage::Partial(vec![
            rect(0, 1, 2, 2),
            rect(5, 2, 7, 4),
        ]));
        assert!(Plan::cropped(&history, crop, None, Some(last), false).is_none());
        assert!(Plan::cropped(&history, crop, None, Some(last), true).is_some());
        assert!(Plan::cropped(&history, crop, None, None, false).is_some());
        let held = history.now();
        let change = EncodeDamage::Partial(vec![rect(4, 2, 7, 4)]);
        history.push(change.clone());
        let plan = Plan::cropped(&history, crop, Some(held), Some(last), false).expect("overlap");
        assert_eq!(plan.encode, change, "the cached image stays scene-sized");
        assert_eq!(plan.since, EncodeDamage::Full);
        assert_eq!(plan.readback.expect("copy").source(), crop);
        history.push(EncodeDamage::Full);
        assert!(Plan::cropped(&history, crop, None, Some(last), false).is_some());
    }

    #[test]
    fn cropped_rows_start_at_zero_and_keep_pixel_bytes_without_padding() {
        let crop = rect(2, 1, 4, 3);
        let pixels = [
            1, 2, 3, 4, 5, 6, 7, 8, 99, 99, 99, 99, 9, 10, 11, 12, 13, 14, 15, 16, 99, 99, 99, 99,
        ];
        let plan =
            Plan::cropped(&CaptureHistory::new(), crop, None, None, true).expect("first capture");
        let copy = plan.readback.expect("a crop readback");
        assert_eq!(copy.source(), crop);
        let mut rows = copy.rows(&pixels, 12).expect("a padded readback");
        for (y, expected) in [(0, &pixels[..8]), (1, &pixels[12..20])] {
            let row = rows.next().expect("a row");
            assert_eq!((row.x, row.y, row.bytes), (0, y, expected));
        }
        assert!(rows.next().is_none());
        assert!(copy.rows(&pixels[..19], 12).is_err());
        assert!(copy.rows(&pixels, 7).is_err());
        assert!(copy.rows(&pixels, 0).is_err());
        let mut original = Readback::InPlace(crop)
            .rows(&pixels, 12)
            .expect("uncropped");
        let first = original.next().expect("a row");
        assert_eq!((first.x, first.y), (2, 1));
    }

    /// Judgment-log 149 (the window shot's S1): a capture into the compositor's memory makes
    /// its own image in the format it asks for, a window's layer with its alpha (ABGR8888) and
    /// an output's scene opaque (XBGR8888); an image that cannot be made refuses the capture.
    #[test]
    fn a_host_capture_asks_for_its_formats_image() {
        let size = Size::<i32, Framebuffer>::new(4, 3).expect("a size");
        for (format, fourcc) in [
            (HostFormat::Alpha, DrmFourcc::Abgr8888),
            (HostFormat::Opaque, DrmFourcc::Xbgr8888),
        ] {
            let (ticket, mut receipt) = capture_ticket();
            let encode = CaptureEncode {
                dest: CaptureDest::Host {
                    image: CaptureImageKey::new(),
                    pixels: HostPixels::new(),
                    format,
                },
                damage: Vec::new(),
                cursor: false,
                since: None,
                force: true,
                news_since: None,
                tone: Default::default(),
                ticket,
            };
            let mut asked = None;
            let riding = resolve(
                encode,
                size,
                &mut CaptureImages::default(),
                &Census::default(),
                |_, _| unreachable!("no dmabuf"),
                |made, fourcc| {
                    asked = Some((made, fourcc));
                    Err(VkSmithayError::InvalidSize)
                },
            );
            assert!(riding.is_none(), "{format:?}: nothing rides");
            assert_eq!(asked, Some((size, fourcc)), "{format:?}: its image");
            assert!(
                matches!(receipt.take(), Receipt::Answered(CaptureOutcome::Refused)),
                "{format:?}: refused"
            );
        }
    }
}
