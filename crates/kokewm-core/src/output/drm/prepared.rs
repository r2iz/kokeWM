// SPDX-License-Identifier: GPL-3.0-or-later
//! A scanout chain's allocator that hands out a buffer made before the chain: the first
//! buffer a configuration prepared and TESTed for a head (m5a-plan 4.8, ADR-028 決定 19,
//! P3), so that the chain's own TEST and its first frame use that buffer itself.
//!
//! Smithay's `DrmCompositor` takes no buffer, only an allocator: its `test_format` creates
//! the swapchain's first buffer with the allocator's first `create_buffer`, TESTs it, and the
//! first frame acquires the same slot (`compositor/mod.rs:1466-1586`, `swapchain.rs:162`).
//! [`PreparedFirst`] answers the first request the prepared buffer matches with that buffer,
//! and every other from the allocator it wraps. [`Handed`] tells, once the allocator moved
//! into the chain, whether the buffer was handed out, and whether the chain's first frame is
//! on it: a chain that drops its buffers before its first frame (a failed render,
//! `reset_buffers`) allocates anew, and the first frame then shows another buffer of the same
//! format and size, which KMS has not TESTed as the end state (P3-3 of cp-m5a-p-review).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBuffer, GbmDevice};
use smithay::backend::allocator::{Allocator, Buffer, Fourcc, Modifier};
use smithay::backend::drm::DrmDeviceFd;
use smithay::backend::drm::exporter::gbm::{GbmFramebufferExporter, NodeFilter};
use smithay::backend::drm::exporter::{ExportBuffer, ExportFramebuffer as _};
use smithay::backend::drm::gbm::GbmFramebuffer;

use super::{ScanoutError, ScanoutFormat};

/// An allocator that hands a buffer made before it to the first request that buffer matches
/// (its size, its fourcc, and its modifier among those asked), and allocates every other
/// request with `A`.
#[derive(Debug)]
pub(crate) struct PreparedFirst<A: Allocator> {
    inner: A,
    held: Option<A::Buffer>,
    handed: Handed,
}

impl<A: Allocator> PreparedFirst<A> {
    /// An allocator that holds no buffer: `inner` allocates every request.
    pub(crate) fn new(inner: A) -> Self {
        Self {
            inner,
            held: None,
            handed: Handed::default(),
        }
    }

    /// An allocator that hands `buffer` to the first request it matches.
    pub(crate) fn holding(inner: A, buffer: A::Buffer) -> Self {
        Self {
            inner,
            held: Some(buffer),
            handed: Handed::default(),
        }
    }

    /// What this allocator hands out, readable after it moved into a chain.
    pub(crate) fn handed(&self) -> Handed {
        self.handed.clone()
    }
}

impl<A: Allocator> Allocator for PreparedFirst<A> {
    type Buffer = A::Buffer;
    type Error = A::Error;

    fn create_buffer(
        &mut self,
        width: u32,
        height: u32,
        fourcc: Fourcc,
        modifiers: &[Modifier],
    ) -> Result<A::Buffer, A::Error> {
        let matches = |buffer: &mut A::Buffer| {
            buffer.width() == width
                && buffer.height() == height
                && buffer.format().code == fourcc
                && modifiers.contains(&buffer.format().modifier)
        };
        if let Some(buffer) = self.held.take_if(matches) {
            self.handed.0.taken.store(true, Ordering::Relaxed);
            return Ok(buffer);
        }
        if self.handed.taken() {
            self.handed
                .0
                .allocated_after
                .fetch_add(1, Ordering::Relaxed);
        }
        self.inner.create_buffer(width, height, fourcc, modifiers)
    }
}

/// A chain's first scanout buffer, prepared before the chain on the KMS device's GBM device,
/// with its framebuffer for a configuration's TEST: of the fourcc of a [`ScanoutFormat`] and
/// one of its modifiers that the CRTC's primary plane takes ([`ScanoutFormat::on_primary`]),
/// GBM's pick (P3.md 5). The chain made of it ([`KmsScanout::from_prepared`]) takes the
/// buffer; the framebuffer goes once the chain is made (Smithay makes its own of the same
/// buffer). Dropping it lets both go (a GBM buffer and a RMFB: KMS objects of the device,
/// which a GPU device rebuild does not touch, ADR-021 決定 6).
///
/// [`KmsScanout::from_prepared`]: super::KmsScanout::from_prepared
#[derive(Debug)]
pub(crate) struct PreparedScanout {
    buffer: GbmBuffer,
    fb: GbmFramebuffer,
}

impl PreparedScanout {
    /// Allocates a `size` buffer of `format` that the primary plane taking `primary` (its
    /// IN_FORMATS) scans out, with the chains' GBM flags ([`super::kms::SCANOUT_BUFFERS`]),
    /// and makes its framebuffer on `fd` as Smithay's `test_format` would (the opaque fourcc
    /// when the plane lists only that). [`ScanoutError::Kms`] when the plane takes none of
    /// `format`'s buffers, or GBM or KMS fails.
    pub(crate) fn allocate(
        gbm: &GbmDevice<DrmDeviceFd>,
        size: (u32, u32),
        format: &ScanoutFormat,
        primary: &FormatSet,
    ) -> Result<Self, ScanoutError> {
        let on_primary = format.on_primary(primary).ok_or_else(|| {
            ScanoutError::Kms(
                format!(
                    "the primary plane takes no {} buffer the renderer draws",
                    format.fourcc()
                )
                .into(),
            )
        })?;
        let buffer = GbmAllocator::new(gbm.clone(), super::kms::SCANOUT_BUFFERS)
            .create_buffer(size.0, size.1, on_primary.fourcc(), on_primary.modifiers())
            .map_err(|e| ScanoutError::Kms(Box::new(e)))?;
        let use_opaque = !primary.iter().any(|f| f.code == on_primary.fourcc());
        let fb = GbmFramebufferExporter::new(gbm.clone(), NodeFilter::None)
            .add_framebuffer(gbm, ExportBuffer::Allocator(&buffer), use_opaque)
            .map_err(|e| ScanoutError::Kms(Box::new(e)))?
            .ok_or_else(|| ScanoutError::Kms("GBM made no framebuffer of the buffer".into()))?;
        Ok(Self { buffer, fb })
    }

    /// The framebuffer's KMS id.
    pub(crate) fn fb(&self) -> u32 {
        (*self.fb.as_ref()).into()
    }

    /// The buffer's fourcc and modifier.
    pub(crate) fn format(&self) -> smithay::backend::allocator::Format {
        self.buffer.format()
    }

    /// The buffer, and its framebuffer to keep until the chain made of the buffer is.
    pub(crate) fn into_parts(self) -> (GbmBuffer, GbmFramebuffer) {
        (self.buffer, self.fb)
    }
}

/// Whether a [`PreparedFirst`] handed its buffer out, and what it allocated after.
#[derive(Clone, Debug, Default)]
pub(crate) struct Handed(Arc<HandedState>);

#[derive(Debug, Default)]
struct HandedState {
    taken: AtomicBool,
    /// Allocated by the wrapped allocator after the buffer was handed out.
    allocated_after: AtomicU32,
    /// The chain let the swapchain the buffer went into go before its first frame.
    let_go: AtomicBool,
    /// [`Handed::check_first_frame`] ran.
    checked: AtomicBool,
}

impl Handed {
    /// Whether the buffer was handed out.
    pub(crate) fn taken(&self) -> bool {
        self.0.taken.load(Ordering::Relaxed)
    }

    /// The chain replaced the swapchain the buffer went into (a new format) before its first
    /// frame: that frame is on another buffer.
    pub(crate) fn let_go(&self) {
        if !self.0.checked.load(Ordering::Relaxed) {
            self.0.let_go.store(true, Ordering::Relaxed);
        }
    }

    /// The chain drew its first frame into a buffer of its swapchain: whether that is the
    /// handed-out buffer (it was handed out and nothing was allocated since). If not, logs a
    /// WARN, once: the first frame shows a buffer KMS has not TESTed as the end state.
    pub(crate) fn check_first_frame(&self) -> bool {
        let state = &self.0;
        let on_prepared = self.taken()
            && state.allocated_after.load(Ordering::Relaxed) == 0
            && !state.let_go.load(Ordering::Relaxed);
        if !on_prepared && !state.checked.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                handed_out = self.taken(),
                allocated_since = state.allocated_after.load(Ordering::Relaxed),
                swapchain_replaced = state.let_go.load(Ordering::Relaxed),
                "the first frame is not on the buffer the configuration TESTed"
            );
        }
        state.checked.store(true, Ordering::Relaxed);
        on_prepared
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use smithay::backend::allocator::dmabuf::Dmabuf;
    use smithay::backend::allocator::{Allocator, Buffer as _, Fourcc, Modifier, Swapchain};
    use tracing::Level;

    use super::PreparedFirst;
    use crate::drm_modifiers::{I915_4_TILED, I915_4_TILED_DG2_RC_CCS, I915_4_TILED_DG2_RC_CCS_CC};
    use crate::testkit::log_capture::capture;
    use crate::testkit::memfd::MemfdAllocator;

    const UHD: (u32, u32) = (3840, 2160);
    const NOT_TESTED: &str = "the first frame is not on the buffer the configuration TESTed";

    /// Memfd buffers, counting those made.
    #[derive(Debug, Default)]
    struct Counted {
        memfd: MemfdAllocator,
        made: Rc<Cell<usize>>,
    }

    impl Allocator for Counted {
        type Buffer = Dmabuf;
        type Error = std::io::Error;

        fn create_buffer(
            &mut self,
            width: u32,
            height: u32,
            fourcc: Fourcc,
            modifiers: &[Modifier],
        ) -> Result<Dmabuf, std::io::Error> {
            self.made.set(self.made.get() + 1);
            self.memfd.create_buffer(width, height, fourcc, modifiers)
        }
    }

    /// The buffer a configuration prepared: 4K XR24 with RC_CCS (KMS refused RC_CCS_CC in
    /// the device TEST, so it was prepared again without it).
    fn prepared() -> Dmabuf {
        MemfdAllocator::new()
            .create_buffer(UHD.0, UHD.1, Fourcc::Xrgb8888, &[I915_4_TILED_DG2_RC_CCS])
            .expect("a memfd buffer")
    }

    #[test]
    fn the_first_request_the_buffer_matches_gets_it_once() {
        let counted = Counted::default();
        let made = Rc::clone(&counted.made);
        let buffer = prepared();
        let mut allocator = PreparedFirst::holding(counted, buffer.clone());
        let handed = allocator.handed();
        let asked = [I915_4_TILED_DG2_RC_CCS_CC, I915_4_TILED_DG2_RC_CCS];

        let first = allocator
            .create_buffer(UHD.0, UHD.1, Fourcc::Xrgb8888, &asked)
            .expect("the prepared buffer");
        let second = allocator
            .create_buffer(UHD.0, UHD.1, Fourcc::Xrgb8888, &asked)
            .expect("a new buffer");

        assert_eq!(first, buffer, "the request gets the prepared buffer itself");
        assert!(handed.taken());
        assert_ne!(second, buffer, "the buffer is handed out once");
        assert_eq!(made.get(), 1, "only the second request allocates");
    }

    #[test]
    fn a_request_the_buffer_does_not_match_is_allocated_and_the_buffer_kept() {
        let counted = Counted::default();
        let made = Rc::clone(&counted.made);
        let buffer = prepared();
        let mut allocator = PreparedFirst::holding(counted, buffer.clone());
        let handed = allocator.handed();

        let mismatched = [
            (1920, 1080, Fourcc::Xrgb8888, I915_4_TILED_DG2_RC_CCS),
            (UHD.0, UHD.1, Fourcc::Xrgb2101010, I915_4_TILED_DG2_RC_CCS),
            (UHD.0, UHD.1, Fourcc::Xrgb8888, I915_4_TILED),
        ];
        for (width, height, fourcc, modifier) in mismatched {
            let other = allocator
                .create_buffer(width, height, fourcc, &[modifier, Modifier::Linear])
                .expect("a new buffer");
            assert_ne!(other, buffer, "{width}x{height} {fourcc} {modifier:?}");
        }
        assert!(!handed.taken());
        assert_eq!(made.get(), 3);

        let matching = allocator
            .create_buffer(UHD.0, UHD.1, Fourcc::Xrgb8888, &[I915_4_TILED_DG2_RC_CCS])
            .expect("the prepared buffer");
        assert_eq!(matching, buffer, "kept for the request it matches");
        assert!(handed.taken());
    }

    #[test]
    fn an_allocator_holding_nothing_allocates_every_request() {
        let counted = Counted::default();
        let made = Rc::clone(&counted.made);
        let mut allocator = PreparedFirst::new(counted);

        allocator
            .create_buffer(64, 64, Fourcc::Xrgb8888, &[Modifier::Linear])
            .expect("a buffer");

        assert_eq!(made.get(), 1);
        assert!(!allocator.handed().taken());
    }

    /// As Smithay's `test_format` and first `render_frame` acquire the swapchain's slots
    /// (`compositor/mod.rs:1500-1533`, `:1740-1760`): the TEST's slot, let go, then the
    /// first frame's.
    #[test]
    fn smithays_swapchain_tests_and_draws_the_prepared_buffer() {
        let counted = Counted::default();
        let made = Rc::clone(&counted.made);
        let buffer = prepared();
        let allocator = PreparedFirst::holding(counted, buffer.clone());
        let handed = allocator.handed();
        // The modifiers asked: `with_format`'s one modifier, intersected with the plane's.
        let mut swapchain = Swapchain::new(
            allocator,
            UHD.0,
            UHD.1,
            Fourcc::Xrgb8888,
            vec![I915_4_TILED_DG2_RC_CCS],
        );

        let tested = swapchain.acquire().expect("allocated").expect("a slot");
        let tested_buffer = Dmabuf::clone(&tested);
        drop(tested);
        let (first, log) = capture(|| {
            let first = swapchain.acquire().expect("allocated").expect("a slot");
            assert!(handed.check_first_frame());
            Dmabuf::clone(&first)
        });

        assert_eq!(
            tested_buffer, buffer,
            "Smithay's TEST uses the prepared buffer"
        );
        assert_eq!(first, buffer, "so does the first frame");
        assert_eq!(made.get(), 0, "nothing is allocated");
        assert!(log.lines(NOT_TESTED).is_empty());
    }

    /// P3-3 of cp-m5a-p-review: a render failure drops the swapchain's buffers before the
    /// first frame (`compositor/mod.rs:2343`); the next frame is drawn into a new buffer.
    #[test]
    fn a_first_frame_after_the_buffers_were_dropped_is_not_on_the_prepared_buffer() {
        let buffer = prepared();
        let allocator = PreparedFirst::holding(Counted::default(), buffer.clone());
        let handed = allocator.handed();
        let mut swapchain = Swapchain::new(
            allocator,
            UHD.0,
            UHD.1,
            Fourcc::Xrgb8888,
            vec![I915_4_TILED_DG2_RC_CCS],
        );
        drop(swapchain.acquire().expect("allocated").expect("a slot"));
        swapchain.reset_buffers();

        let ((first, on_prepared, again), log) = capture(|| {
            let first = swapchain.acquire().expect("allocated").expect("a slot");
            (
                Dmabuf::clone(&first),
                handed.check_first_frame(),
                handed.check_first_frame(),
            )
        });

        assert_ne!(first, buffer);
        assert_eq!(first.format(), buffer.format(), "same format and modifier");
        assert!(!on_prepared && !again);
        let warned = log.lines(NOT_TESTED);
        assert_eq!(warned.len(), 1, "warned once: {log:?}");
        assert_eq!(warned[0].level, Level::WARN);
    }

    /// `KmsScanout::set_format` before the first frame (a head that starts in another depth
    /// than prepared): the swapchain the buffer went into is gone.
    #[test]
    fn a_swapchain_replaced_before_the_first_frame_is_not_on_the_prepared_buffer() {
        let mut allocator = PreparedFirst::holding(Counted::default(), prepared());
        let handed = allocator.handed();
        allocator
            .create_buffer(UHD.0, UHD.1, Fourcc::Xrgb8888, &[I915_4_TILED_DG2_RC_CCS])
            .expect("the prepared buffer");

        handed.let_go();
        let (on_prepared, log) = capture(|| handed.check_first_frame());

        assert!(!on_prepared);
        assert_eq!(log.lines(NOT_TESTED).len(), 1);
        handed.let_go();
        assert!(!handed.check_first_frame(), "checked once");
    }
}
