// SPDX-License-Identifier: GPL-3.0-or-later
//! A drawer of captures without a GPU (L2; ADR-010 decision 1's fake of the engine's
//! renderer side): it answers the captures an output's scene carries as the adapter does,
//! on a scene of its own whose frames the test draws, and completes their GPU work when told
//! (or never, once its device is lost). It writes no pixels into clients' buffers, and into
//! streams' memfds only if the test has it [shade](FakeCaptureDrawer::shade_memfds) them; a
//! capture into the compositor's memory gets the image the test painted, if any, or its crop of
//! it.

use std::cell::Cell;
use std::fs::File;
use std::os::unix::fs::FileExt as _;
use std::rc::Rc;
use std::task::Poll;

use koke_geom::{Framebuffer, Rect, Size};
use koke_render::EncodeDamage;

use crate::capture::CaptureHistory;
use crate::output::capture::{
    CaptureDelivery, CaptureDest, CaptureDrawn, CaptureEncode, CaptureOutcome, DeliveryError,
    HostImage, HostPixels, MemfdDest,
};

/// More captures than any test draws: a loop that no longer ends then fails instead of
/// filling the memory.
const MAX_DRAWN: usize = 100_000;

/// The fake drawer of one output's captures.
#[derive(Debug)]
pub(crate) struct FakeCaptureDrawer {
    changes: CaptureHistory,
    /// The device's completion, which every delivery of this device shares.
    completed: Rc<Cell<bool>>,
    drawn: usize,
    /// What a capture into the compositor's memory reads back.
    painted: Option<HostImage>,
    /// The scene shows HDR (an HDR output's): the captures are answered with their tones.
    hdr: bool,
    /// A stream's memfd is written once its capture completes.
    shades: bool,
}

impl FakeCaptureDrawer {
    /// A drawer whose scene was never drawn.
    pub(crate) fn new() -> Self {
        let mut changes = CaptureHistory::new();
        changes.push(EncodeDamage::Full);
        Self {
            changes,
            completed: Rc::new(Cell::new(false)),
            drawn: 0,
            painted: None,
            hdr: false,
            shades: false,
        }
    }

    /// From now on a capture into a stream's memfd fills it as it completes, all of it with one
    /// byte, another than the captures shortly before and after it.
    pub(crate) fn shade_memfds(&mut self) {
        self.shades = true;
    }

    /// The scene is an HDR output's (`hdr`) or an SDR one's from now on.
    pub(crate) fn set_hdr(&mut self, hdr: bool) {
        self.hdr = hdr;
    }

    /// The scene shows `image` from now on: a capture into the compositor's memory reads it
    /// back once completed (without it, such a capture gets no pixels).
    pub(crate) fn paint(&mut self, image: HostImage) {
        self.painted = Some(image);
    }

    /// The scene shows `size` pixels of nothing (transparent black) from now on ([`Self::paint`]).
    pub(crate) fn paint_blank(&mut self, size: Size<i32, Framebuffer>) {
        let stride = size.w().unsigned_abs() as usize * 4;
        self.paint(HostImage {
            size,
            stride,
            bytes: vec![0; stride * size.h().unsigned_abs() as usize],
        });
    }

    /// A frame of the output changed `damage` of its scene.
    pub(crate) fn frame(&mut self, damage: EncodeDamage) {
        self.changes.push(damage);
    }

    /// Answers `captures` as an encode of the scene as it is: unchanged if nothing changed
    /// since a capture's previous frame and it is not forced, otherwise drawn, completing
    /// once [`FakeCaptureDrawer::complete`] is called. Returns how many were drawn.
    ///
    /// # Panics
    /// Past [`MAX_DRAWN`] captures drawn: the test runs away.
    pub(crate) fn draw(&mut self, captures: Vec<CaptureEncode>) -> usize {
        let mut drawn = 0;
        for capture in captures {
            let since = self.changes.since(capture.since);
            let news = capture.news_since.map(|p| self.changes.since(Some(p)));
            let decides = news.as_ref().unwrap_or(&since);
            if !capture.force && matches!(decides, EncodeDamage::Partial(r) if r.is_empty()) {
                capture.ticket.fulfil(CaptureOutcome::Unchanged);
                continue;
            }
            self.drawn += 1;
            assert!(
                self.drawn <= MAX_DRAWN,
                "runaway: {MAX_DRAWN} captures drawn"
            );
            drawn += 1;
            capture.ticket.fulfil(CaptureOutcome::Drawn(CaptureDrawn {
                scene: self.changes.now(),
                damage: since,
                tone: self.hdr.then_some(capture.tone),
                delivery: match &capture.dest {
                    CaptureDest::Host { pixels, crop, .. } => Box::new(FakeHostDelivery {
                        completed: self.completed.clone(),
                        pixels: pixels.clone(),
                        image: self.painted.as_ref().map(|image| match crop {
                            Some(crop) => cut(image, crop),
                            None => image.clone(),
                        }),
                    }),
                    CaptureDest::Memfd(dest) if self.shades => Box::new(FakeMemfdDelivery {
                        completed: self.completed.clone(),
                        dest: dest.clone(),
                        shade: (self.drawn % 251) as u8 + 1,
                    }),
                    _ => Box::new(FakeDelivery(self.completed.clone())),
                },
            }));
        }
        drawn
    }

    /// The GPU completed everything drawn so far (what is drawn later waits for the next
    /// call).
    pub(crate) fn complete(&mut self) {
        self.completed.set(true);
        self.completed = Rc::new(Cell::new(false));
    }

    /// The device is lost: what was drawn on it never completes. The drawer's next
    /// captures are drawn on a new device, completing when told.
    pub(crate) fn lose(&mut self) {
        self.completed = Rc::new(Cell::new(false));
    }

    /// How many captures drawn since the last completion something still holds (an answer
    /// not taken yet, or a delivery): a real device's would keep that device alive.
    pub(crate) fn held(&self) -> usize {
        Rc::strong_count(&self.completed) - 1
    }
}

/// The pixels of `image` within `crop`, as a readback of the crop alone gives them.
///
/// # Panics
/// If the image does not hold the crop: a real drawer refuses such a capture.
fn cut(image: &HostImage, crop: &Rect<i32, Framebuffer>) -> HostImage {
    let within = Rect::from_size(image.size).intersection(crop);
    assert_eq!(within, Some(*crop), "the crop is within the painted scene");
    let row = crop.width() as usize * 4;
    let left = crop.left() as usize * 4;
    HostImage {
        size: crop.size(),
        stride: row,
        bytes: (crop.top()..crop.bottom())
            .flat_map(|y| {
                let start = y as usize * image.stride + left;
                &image.bytes[start..start + row]
            })
            .copied()
            .collect(),
    }
}

/// A capture drawn on a fake device: complete with the device.
#[derive(Debug)]
struct FakeDelivery(Rc<Cell<bool>>);

impl CaptureDelivery for FakeDelivery {
    fn poll(&mut self) -> Poll<Result<(), DeliveryError>> {
        if self.0.get() {
            Poll::Ready(Ok(()))
        } else {
            Poll::Pending
        }
    }
}

/// A capture into a stream's memfd drawn on a fake device: once the device completes, the memfd
/// is written.
#[derive(Debug)]
struct FakeMemfdDelivery {
    completed: Rc<Cell<bool>>,
    dest: MemfdDest,
    shade: u8,
}

impl CaptureDelivery for FakeMemfdDelivery {
    fn poll(&mut self) -> Poll<Result<(), DeliveryError>> {
        if !self.completed.get() {
            return Poll::Pending;
        }
        let rows = self.dest.size.h().unsigned_abs();
        let bytes = vec![self.shade; self.dest.stride as usize * rows as usize];
        let fd = self.dest.fd.try_clone().expect("a copy of the descriptor");
        (File::from(fd).write_all_at(&bytes, 0)).expect("it is written");
        Poll::Ready(Ok(()))
    }
}

/// A capture into the compositor's memory drawn on a fake device: once the device completes,
/// its pixels are the painted image.
#[derive(Debug)]
struct FakeHostDelivery {
    completed: Rc<Cell<bool>>,
    pixels: HostPixels,
    image: Option<HostImage>,
}

impl CaptureDelivery for FakeHostDelivery {
    fn poll(&mut self) -> Poll<Result<(), DeliveryError>> {
        if !self.completed.get() {
            return Poll::Pending;
        }
        if let Some(image) = self.image.take() {
            self.pixels.put(image);
        }
        Poll::Ready(Ok(()))
    }
}
