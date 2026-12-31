// SPDX-License-Identifier: GPL-3.0-or-later
//! The presenter of the TTY mode: frames flipped onto one CRTC at vblanks, with the frame's
//! render fence as the IN_FENCE_FD of the flip.
//!
//! [`DrmPresenter`] is written against [`ScanoutChain`], one CRTC's scanout buffers and
//! planes: [`KmsScanout`] (Smithay's `DrmCompositor`) in production, the testkit's
//! `FakeScanout` in tests. It depends on no TTY backend type: the KMS surface and the GBM
//! device come as Smithay types. Each present takes the [`PlaneFlags`] of its frame (what the
//! chain may show on planes of their own) and returns the [`PlaneOutcome`] (what the chain
//! took) beside the frame (ADR-028 decision 7).

use std::error::Error;

use koke_resource::retire::GpuPoint;
use smithay::backend::allocator::format::get_opaque;
use smithay::backend::allocator::{Format, Fourcc};
use smithay::backend::renderer::element::{Id, RenderElement};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::output::Output;

use crate::output::vrr::{ModesetVrr, VrrState, VrrTry};
use crate::output::{
    CursorOutcome, ElementOutcome, FrameIds, OutputPresenter, PlaneFlags, PlaneOutcome,
    PresentError, PresentOutcome, PresentRenderer, PresentedFrame, PrimaryOutcome,
};

mod format;
mod kms;
mod prepared;

pub(crate) use format::ScanoutFormat;
#[cfg(test)]
pub(crate) use kms::GbmDrmCompositor;
pub(crate) use kms::KmsScanout;
pub(crate) use prepared::{Handed, PreparedFirst, PreparedScanout};

/// One CRTC's scanout buffers and planes: puts a frame's elements on planes where `flags`
/// allow it and the planes take them, draws the rest into the next buffer and flips to it at
/// a vblank, with the frame's fence as its IN_FENCE_FD. `KmsScanout` in production,
/// `testkit::fake_scanout::FakeScanout` in tests.
pub(crate) trait ScanoutChain {
    /// Assigns `elements` to the planes `flags` allow (a client buffer to the primary or an
    /// overlay plane, a `Kind::Cursor` element to the cursor plane), and draws the others
    /// with `r` into the next buffer, damage-tracked against the buffer's age (nothing when
    /// the primary plane scans a client buffer out). [`DrawnFrame::planes`] says what the
    /// planes took. A frame drawn earlier and not queued is dropped.
    fn draw<R, E>(
        &mut self,
        r: &mut R,
        elements: &[E],
        flags: PlaneFlags,
    ) -> Result<DrawnFrame, ScanoutError>
    where
        R: PresentRenderer,
        R::TextureId: Clone + 'static,
        R::Error: Send + Sync + 'static,
        E: RenderElement<R>;

    /// Flips to the frame drawn last at the next vblank. A modeset commit blocks, and its
    /// flip event is queued before it returns. On an error nothing is pending.
    ///
    /// Called only while no flip is pending: `DrmPresenter` refuses a present before
    /// drawing while one is. A chain need not check it (Smithay would hold the frame back
    /// until the flip and return `Ok`); a fake may panic.
    fn queue(&mut self) -> Result<Queued, ScanoutError>;

    /// Whether the underlying DRM device advertises `DRM_CAP_ATOMIC_ASYNC_PAGE_FLIP`.
    /// Cached by the chain so callers do not probe every frame.
    fn supports_async_page_flip(&self) -> bool {
        false
    }

    /// Select a compatible swapchain at the next safe draw boundary.
    fn prefer_async_formats(&mut self, _enabled: bool) {}

    /// Whether the actual primary framebuffer is eligible. Older drivers can only
    /// answer by attempting the commit.
    fn primary_allows_async(&self) -> bool {
        true
    }

    /// Queues the frame drawn last, requesting `DRM_MODE_PAGE_FLIP_ASYNC` when
    /// `request_async` is true. The second result is true only when KMS accepted an
    /// asynchronous page flip (never the request flag).
    fn queue_with_async(&mut self, request_async: bool) -> Result<(Queued, bool), ScanoutError> {
        let _ = request_async;
        self.queue().map(|queued| (queued, false))
    }

    /// Request a CRTC-only event with every plane left in place. No new swapchain frame
    /// is queued, so the presenter consumes its completion directly.
    fn repeat_current(&mut self) -> Result<bool, ScanoutError> {
        Ok(false)
    }

    /// The queued flip happened; false for a vblank with no flip pending.
    fn flipped(&mut self) -> Result<bool, ScanoutError>;

    /// The next frame is drawn in full.
    fn forget_contents(&mut self);

    /// Reads the CRTC's state back from KMS (Smithay's `reset_state`): the next frame is a
    /// full one (queued also without damage, with every plane, tested again) but drawn at its
    /// buffer age, and its commit is a modeset only if KMS does not hold the state the chain
    /// wants. After the session came back (its activation turned the outputs off) it is;
    /// within the session it is a page flip.
    fn resume(&mut self) -> Result<(), ScanoutError>;

    /// Turns the CRTC off (DPMS; Smithay's `clear`, a blocking modeset): nothing is on
    /// screen, a frame drawn and not queued is dropped, and the next commit is a modeset that
    /// turns it on again. An inactive device refuses it ([`ScanoutError::Inactive`]).
    ///
    /// Called only while no flip is pending (`DrmPresenter::turn_off` refuses it then).
    fn turn_off(&mut self) -> Result<(), ScanoutError>;

    /// Gives the queued flip up as if its event had come (M2 O6: the flip pending across a
    /// suspend whose event did not come; Smithay's `frame_submitted`): its frame counts as
    /// the one on screen, and the buffer shown before is free again. A late event of it then
    /// finds no flip pending, or completes the next queued frame early: the caller waits a
    /// few refreshes first, and ignores an event stamped before it gave up. Nothing without
    /// a queued flip.
    fn abandon_flip(&mut self) -> Result<(), ScanoutError>;

    /// Replaces the scanout buffers with buffers of `depth`, the ones [`ScanoutFormat::of`]
    /// picks from the renderer's formats ([`ScanoutError::NoRenderFormat`] without them), as
    /// Smithay's `DrmCompositor::set_format` does: KMS may refuse the first buffer in an
    /// ALLOW_MODESET TEST_ONLY commit (an inactive device always refuses it), and nothing is
    /// committed. On failure the chain keeps its buffers. The next frame is drawn in full
    /// into a new buffer; the frame on screen stays until the next flip.
    ///
    /// Called only while no flip is pending (`DrmPresenter::set_format` refuses it then).
    fn set_format(&mut self, depth: ScanoutDepth) -> Result<(), ScanoutError>;

    /// The depth of the scanout buffers the next frame is drawn into.
    fn depth(&self) -> ScanoutDepth;

    /// The format and modifier of the swapchain's buffers as the latest frame showed them
    /// (`None` before the first one): the buffer it was drawn into, or the
    /// [`primary_framebuffer_format`] of the client buffer the primary plane took. Without
    /// `ALLOW_PRIMARY_PLANE_SCANOUT_ANY` (m5a-plan 3 の 2), Smithay's primary plane takes a
    /// client buffer only in that format, and composites another one without a reason
    /// (`try_assign_primary_plane`, `:2993-3007`). Between a
    /// [`set_format`](Self::set_format) and the next frame it may still be the old buffers'
    /// (`KmsScanout`) or already the new ones' (the fake); callers read it after a frame.
    fn swapchain_format(&self) -> Option<Format>;

    /// Whether all assignable cursor planes accept pre-encoded HDR cursor pixels.
    fn hdr_cursor_verified(&self) -> bool {
        false
    }

    /// The largest cursor image the CRTC's cursor plane shows, or `None` without a cursor
    /// plane (m5a-tables 1.1, `OutputFacts::cursor_plane`).
    fn cursor_plane(&self) -> Option<koke_geom::Size<i32, koke_geom::OutputPhysical>>;

    /// From now on the chain follows the mode, scale and transform of `output` (a chain made
    /// before the output of its head is in the head's mode, M2 O1 and B4).
    fn follow(&mut self, output: &Output);

    /// Whether the chain follows the mode, scale and transform of `output`.
    fn follows(&self, output: &Output) -> bool;

    /// Tries VRR `on` or off for the next queued frame without a modeset: a TEST_ONLY commit
    /// without ALLOW_MODESET of the CRTC's VRR_ENABLED on its current state, and nothing
    /// more (m5a-plan 3 の 14). Called before the frame is drawn, so that the draw's planes
    /// are tested with the value and a still screen still gets a frame to carry it
    /// ([`vrr_change_pending`](Self::vrr_change_pending)).
    /// Asking for the value already pending, or for the one the CRTC has, tests nothing and
    /// is [`VrrTry::Prepared`]; [`VrrTry::Busy`] while the next commit is a modeset. Fails on
    /// an inactive device ([`ScanoutError::Inactive`]), for a lost DRM master
    /// ([`ScanoutError::NotMaster`]) and on a CRTC without VRR_ENABLED; nothing changes then
    /// either.
    fn try_vrr(&mut self, on: bool) -> Result<VrrTry, ScanoutError>;

    /// The VRR_ENABLED the next commit or page flip writes: the value prepared by
    /// [`try_vrr`](Self::try_vrr) until a commit carries it or puts it back, the value set
    /// by [`vrr_in_modeset`](Self::vrr_in_modeset) until a modeset carries it, else the
    /// CRTC's (Smithay's `DrmCompositor::vrr_enabled`).
    fn next_vrr(&self) -> bool;

    /// Whether a value [`try_vrr`](Self::try_vrr) prepared differs from the CRTC's and waits
    /// for a page flip: until one carries it, a draw is never empty (it shows the frame on
    /// screen again with the new value: patch 13's `crtc_change`).
    fn vrr_change_pending(&self) -> bool;

    /// Makes the next commit write VRR `on` if that commit is a modeset anyway (the first
    /// one, after the session's activation, after DPMS off; Smithay's `use_vrr`, whose
    /// ALLOW_MODESET TEST_ONLY commit KMS may refuse): a value wanted of the output reaches
    /// the CRTC without a modeset of its own (m5a-tables V-E11, V-E12, V-E14). Nothing is
    /// tested or changed when the next commit is a page flip ([`ModesetVrr::NoModeset`]).
    /// Fails as [`try_vrr`](Self::try_vrr) does; nothing changes then.
    fn vrr_in_modeset(&mut self, on: bool) -> Result<ModesetVrr, ScanoutError>;
}

/// The format of the framebuffer Smithay's primary plane makes of a client buffer in
/// `buffer`: its fourcc made opaque, its modifier (`allow_opaque_fallback`, `:3546-3560`). The
/// primary plane takes the buffer only if this is the swapchain's format.
pub(crate) fn primary_framebuffer_format(buffer: Format) -> Format {
    Format {
        code: get_opaque(buffer.code).unwrap_or(buffer.code),
        modifier: buffer.modifier,
    }
}

/// An NVIDIA RGB8 client may use a different block height or channel
/// order from the compositor. Keep color eligibility and KMS TEST_ONLY.
pub(crate) fn nvidia_primary_pair(slot: Format, client: Format) -> bool {
    [slot, client].iter().all(|f| {
        matches!(
            f.code,
            Fourcc::Xrgb8888 | Fourcc::Argb8888 | Fourcc::Xbgr8888 | Fourcc::Abgr8888
        ) && crate::drm_modifiers::parse_nvidia_block_linear(f.modifier)
            .is_some_and(|m| !m.is_compressed())
    })
}

/// The bits per color component of the scanout buffers.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ScanoutDepth {
    Bits8,
    Bits10,
}

impl ScanoutDepth {
    /// The depth of scanout buffers of `fourcc`: 10 bits for the formats of
    /// [`Bits10`](Self::Bits10), 8 bits for any other.
    pub(crate) fn of(fourcc: Fourcc) -> Self {
        if Self::Bits10.fourccs().contains(&fourcc) {
            Self::Bits10
        } else {
            Self::Bits8
        }
    }

    /// The scanout formats of this depth, the opaque one first: KMS scans out either.
    /// `KmsScanout::new` takes the first that the primary plane and the renderer share;
    /// a depth change tries the opaque format first, then the alpha format.
    pub(crate) fn fourccs(self) -> [Fourcc; 2] {
        match self {
            Self::Bits8 => [Fourcc::Xrgb8888, Fourcc::Argb8888],
            Self::Bits10 => [Fourcc::Xrgb2101010, Fourcc::Argb2101010],
        }
    }
}

/// A frame drawn by [`ScanoutChain::draw`].
#[derive(Clone, Debug)]
pub(crate) struct DrawnFrame {
    /// Whether anything was drawn (false: nothing to queue).
    pub(crate) changed: bool,
    /// Whether the renderer drew the frame's primary buffer, so that `sync` is the end of
    /// its GPU work. False for a changed frame the GPU did no work for: only its planes
    /// changed (a cursor, a client buffer scanned out), or it shows the frame on screen again
    /// (with that frame's `sync`).
    pub(crate) rendered: bool,
    /// Smithay's `needs_sync`: KMS cannot take `sync` as the IN_FENCE_FD (no fencing
    /// support, or a fence that cannot be exported). Never for a client buffer on the
    /// primary plane, whose acquire was waited for before it was committed.
    pub(crate) needs_sync: bool,
    /// Signals when the GPU has finished the frame (signaled for a frame without GPU work,
    /// and for a client buffer on the primary plane).
    pub(crate) sync: SyncPoint,
    /// What the planes took.
    pub(crate) planes: PlaneOutcome,
}

/// A frame queued by [`ScanoutChain::queue`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Queued {
    /// The commit re-applied the whole state (the first one, and the first after a resume).
    pub(crate) modeset: bool,
}

/// A scanout chain operation failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ScanoutError {
    /// Rendering the frame failed.
    #[error("rendering failed: {0}")]
    Render(Box<dyn Error + Send + Sync>),
    /// No scanout buffer is free.
    #[error("no scanout buffer is free")]
    Exhausted,
    /// The DRM device is paused (the session is inactive).
    #[error("the DRM device is paused")]
    Inactive,
    /// KMS refused the commit with EACCES or EPERM, or refused a modeset test while the fd
    /// was no longer the DRM master.
    #[error("KMS refused the commit: this process is not the DRM master")]
    NotMaster,
    /// A present, a depth change or an idle-only call was asked for while a flip is still
    /// pending. `DrmPresenter` returns it without touching the chain (from `present` in
    /// `PresentError::Kms`); a chain never returns it.
    #[error("a flip is still pending")]
    FlipPending,
    /// The renderer cannot draw scanout buffers of this fourcc.
    #[error("the renderer cannot draw scanout buffers of {0}")]
    NoRenderFormat(Fourcc),
    /// Any other KMS failure (its errno in its chain: `PresentError::out_of_fds`).
    #[error("KMS: {0}")]
    Kms(#[source] Box<dyn Error + Send + Sync>),
    /// A head's first frame failed for something that passes, and that other buffers do not
    /// change: kokeWM or the system is out of fds (`PresentError::out_of_fds`), or the GPU or
    /// KMS is busy (`app::present_failures::was_busy`). The head may light later (judgment-log
    /// J-11490). The head's adoption returns it with the failure's causes; a chain never
    /// returns it.
    #[error("{0}")]
    NotYet(String),
}

/// The fence state of a queued frame: its IN_FENCE_FD is a pending sync_file (`Pending`), a
/// signaled sync_file or -1 (`Signaled`), or -1 because the export failed while the frame
/// was pending, so that the display waits for the frame's implicit write fence instead
/// (`Implicit`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum InFence {
    Pending,
    Signaled,
    Implicit,
}

impl InFence {
    /// The fence state of a frame queued now with `sync`. A pending fence is exported once:
    /// Smithay exports it again at the commit, and this checks that it can. If the export
    /// fails while the frame is still pending (a sync_file that cannot be duplicated, such
    /// as `EMFILE`), the frame is queued anyway with IN_FENCE_FD -1, and the presenter warns
    /// once the queue has succeeded: koke-gpu attached the frame's fence to the scanout
    /// buffer as its implicit write fence, which the display waits for when a plane has no
    /// IN_FENCE (`drm_gem_plane_helper_prepare_fb`). The same fence covers an export that
    /// fails only at the commit, after this check.
    fn at_queue(sync: &SyncPoint) -> Self {
        if sync.is_reached() {
            return Self::Signaled;
        }
        match sync.export() {
            Some(_exported) => Self::Pending,
            None if sync.is_reached() => Self::Signaled,
            None => Self::Implicit,
        }
    }
}

/// Whether KMS takes the frames' fences as IN_FENCE_FD (Smithay's `supports_fencing`, as far
/// as the frames show it): `Supported` once a frame the GPU drew is queued without
/// `needs_sync`, whatever its [`InFence`]; `Unsupported` once a pending frame is refused for
/// `needs_sync`. A frame queued despite `needs_sync` because its fence had signaled, and a
/// frame without GPU work (its fence is not its own), leave it unknown.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fencing {
    Unknown,
    Supported,
    Unsupported,
}

/// Pre-draw authorization for requesting `DRM_MODE_PAGE_FLIP_ASYNC` on the next frame,
/// naming the fullscreen owner surface element driving the update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AsyncFlipRequest {
    pub(crate) owner: Id,
}

/// Primary plane presentation path of the last queued frame, used to reject
/// direct-scanout <-> composited transitions on async flips.
#[derive(Clone, Debug, PartialEq, Eq)]
enum PrimaryPath {
    Composited,
    Scanout(Id),
}

/// A frame the presenter queued.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct QueuedFrame {
    pub(crate) frame: PresentedFrame,
    pub(crate) in_fence: InFence,
    /// Its commit re-applied the whole state.
    pub(crate) modeset: bool,
    /// The VRR_ENABLED its commit wrote.
    pub(crate) vrr: bool,
    /// Whether TTY authorized this frame before the final plane checks.
    pub(crate) armed_async: bool,
    /// Whether the presenter passed the async request to Smithay.
    pub(crate) requested_async: bool,
    /// Whether KMS accepted `PAGE_FLIP_ASYNC` for this frame (never the request flag).
    pub(crate) async_flip: bool,
    pub(crate) async_reason: &'static str,
}

/// Why a flip shows the frame on screen again.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShownAgain {
    /// To refresh a VRR display before its longest interval ends
    /// ([`DrmPresenter::repeat_current`]).
    Repeat,
    /// For a new gamma ramp ([`DrmPresenter::flip_ramp`]).
    Ramp,
}

/// Async requests and KMS acceptances among successful non-repeat queues.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AsyncFlipTotals {
    pub(crate) requested: u64,
    pub(crate) accepted: u64,
}

/// Presents frames on one CRTC with IN_FENCE flips, one flip pending at most. Numbers the
/// frames it queues ([`FrameId`](crate::output::FrameId)), with or without GPU work.
#[derive(Debug)]
pub(crate) struct DrmPresenter<C = KmsScanout> {
    chain: C,
    fencing: Fencing,
    ids: FrameIds,
    /// The queued frame whose flip has not happened yet.
    pending: Option<QueuedFrame>,
    /// Why the pending flip shows the frame on screen again, if it does: it carries no frame
    /// of the chain's.
    again: Option<ShownAgain>,
    last: Option<QueuedFrame>,
    async_totals: AsyncFlipTotals,
    /// A frame composited by the GPU is owed ([`OutputPresenter::composite_next`]) until
    /// one is queued: each present draws in full with [`PlaneFlags::COMPOSITE`] until then.
    composite_due: bool,
    /// The VRR wanted of the output, which a modeset carries ([`Self::want_vrr`]).
    vrr_wanted: bool,
    /// The VRR_ENABLED of the frame flipped last.
    applied_vrr: Option<bool>,
    /// Whether a frame flipped since the CRTC was turned off, or another DRM master may have
    /// had it.
    lit: bool,
    /// The queues refused in a row while they carried a VRR value a try prepared.
    vrr_carry_refusals: u32,
    /// Authorization or reason for declining async on the next `present` call only.
    async_next: Option<Result<AsyncFlipRequest, &'static str>>,
    /// Primary plane path established by the previous queued frame.
    last_primary_path: Option<PrimaryPath>,
    /// Cursor placement of the previous queued frame.
    last_cursor_outcome: Option<CursorOutcome>,
}

impl<C: ScanoutChain> DrmPresenter<C> {
    /// A presenter on `chain`.
    pub(crate) fn new(chain: C) -> Self {
        Self {
            chain,
            fencing: Fencing::Unknown,
            ids: FrameIds::default(),
            pending: None,
            again: None,
            last: None,
            async_totals: AsyncFlipTotals::default(),
            composite_due: false,
            vrr_wanted: false,
            applied_vrr: None,
            lit: false,
            vrr_carry_refusals: 0,
            async_next: None,
            last_primary_path: None,
            last_cursor_outcome: None,
        }
    }

    /// Whether the underlying DRM device supports atomic async page flips (cached).
    pub(crate) fn supports_async_page_flip(&self) -> bool {
        self.chain.supports_async_page_flip()
    }

    /// Replaces the next present's async request or the reason it was declined.
    pub(crate) fn decide_async_next(&mut self, decision: Result<AsyncFlipRequest, &'static str>) {
        self.async_next = Some(decision);
    }

    /// Arms a one-shot async flip request for the next `present` call.
    #[cfg(all(test, feature = "testkit"))]
    pub(crate) fn arm_async_next(&mut self, request: AsyncFlipRequest) {
        self.decide_async_next(Ok(request));
    }

    /// Clears any unconsumed async decision.
    pub(crate) fn disarm_async_next(&mut self) {
        self.async_next = None;
    }

    fn clear_async_baseline(&mut self) {
        self.disarm_async_next();
        self.last_primary_path = None;
        self.last_cursor_outcome = None;
    }

    /// Whether the pending flip shows the frame on screen again, and why; `None` for a
    /// frame's flip, and without a pending flip.
    pub(crate) fn shows_again(&self) -> Option<ShownAgain> {
        self.again
    }

    /// Repeat the displayed frame without drawing, advancing buffer ages or replacing
    /// the current plane holds. A transition or an unsupported chain skips this opportunity.
    pub(crate) fn repeat_current(&mut self) -> Result<bool, ScanoutError> {
        if self.pending.is_some()
            || self.composite_due
            || self.applied_vrr != Some(true)
            || self.chain.vrr_change_pending()
            || !self.chain.next_vrr()
            || !self.chain.repeat_current()?
        {
            return Ok(false);
        }
        self.wait_again(ShownAgain::Repeat, true);
        Ok(true)
    }

    /// Flips the CRTC for its gamma ramp: `write` commits it alone, asking for the page-flip
    /// event of a commit that touches no plane. The frame on screen stays, with its buffers and
    /// its VRR; the flip is pending until its vblank, as a repeat's. `None` without calling
    /// `write` while a flip is pending, or before a frame was shown since the CRTC was off (KMS
    /// gives no event of one that is).
    pub(crate) fn flip_ramp<E>(
        &mut self,
        write: impl FnOnce() -> Result<(), E>,
    ) -> Option<Result<(), E>> {
        if self.pending.is_some() || !self.lit {
            return None;
        }
        let vrr = self.applied_vrr?;
        Some(write().map(|()| self.wait_again(ShownAgain::Ramp, vrr)))
    }

    /// The flip of a commit that shows the frame on screen again is pending; the CRTC keeps
    /// VRR `vrr`.
    fn wait_again(&mut self, why: ShownAgain, vrr: bool) {
        self.pending = Some(QueuedFrame {
            frame: PresentedFrame {
                id: self.ids.next(),
                gpu_work: None,
            },
            in_fence: InFence::Signaled,
            modeset: false,
            vrr,
            armed_async: false,
            requested_async: false,
            async_flip: false,
            async_reason: match why {
                ShownAgain::Repeat => "repeat",
                ShownAgain::Ramp => "ramp",
            },
        });
        self.again = Some(why);
    }

    /// `DrmEvent::VBlank` of the presenter's CRTC: the flipped frame, once; `None` for a
    /// stale vblank.
    pub(crate) fn flipped(&mut self) -> Result<Option<QueuedFrame>, PresentError> {
        let flipped =
            if self.again.take().is_some() || self.chain.flipped().map_err(present_error)? {
                self.pending.take()
            } else {
                None
            };
        match flipped {
            Some(queued) => {
                tracing::trace!(frame = queued.frame.id.0, "flipped");
                if self.applied_vrr != Some(queued.vrr) {
                    tracing::info!(frame = queued.frame.id.0, vrr = queued.vrr, "VRR applied");
                }
                self.applied_vrr = Some(queued.vrr);
                self.lit = true;
            }
            None => tracing::debug!("stale vblank"),
        }
        Ok(flipped)
    }

    /// After `ActivateSession`: `chain.resume()`. A flip still pending is logged (WARN) and
    /// waited for, never retired here: its event may still come, and retiring it early would
    /// let that late event retire the next frame while its buffer is scanned out.
    pub(crate) fn resume(&mut self) -> Result<(), PresentError> {
        self.clear_async_baseline();
        self.chain.resume().map_err(present_error)?;
        self.lit = false;
        if let Some(queued) = self.pending {
            tracing::warn!(
                frame = queued.frame.id.0,
                "a flip queued before the pause is still pending"
            );
        }
        Ok(())
    }

    /// Turns the CRTC off ([`ScanoutChain::turn_off`]). Refused with
    /// [`ScanoutError::FlipPending`] while a flip is pending, without touching the chain:
    /// the caller turns it off at that flip's vblank.
    pub(crate) fn turn_off(&mut self) -> Result<(), ScanoutError> {
        if self.pending.is_some() {
            return Err(ScanoutError::FlipPending);
        }
        self.clear_async_baseline();
        self.chain.turn_off()?;
        self.lit = false;
        Ok(())
    }

    /// Gives the pending flip up ([`ScanoutChain::abandon_flip`]): its frame, which the
    /// presenter no longer waits for; `None` without a pending flip, the chain untouched.
    pub(crate) fn abandon_flip(&mut self) -> Result<Option<QueuedFrame>, PresentError> {
        self.clear_async_baseline();
        let Some(queued) = self.pending else {
            return Ok(None);
        };
        if self.again.take().is_none() {
            self.chain.abandon_flip().map_err(present_error)?;
        }
        self.pending = None;
        tracing::trace!(frame = queued.frame.id.0, "flip abandoned");
        Ok(Some(queued))
    }

    /// Whether KMS takes the frames' fences, as far as the queued frames show it. Only the
    /// L2 tests read it; the log's `fencing supported=` comes from the KMS device's
    /// properties (`KmsDevice::fencing_supported`).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "read only by the L2 tests (output/drm/tests.rs)")
    )]
    pub(crate) fn fencing(&self) -> Fencing {
        self.fencing
    }

    /// The frame queued last.
    pub(crate) fn last_queued(&self) -> Option<QueuedFrame> {
        self.last
    }

    pub(crate) fn async_totals(&self) -> AsyncFlipTotals {
        self.async_totals
    }

    /// Only bypass the VRR limiter once a compatible submission has succeeded.
    /// A capped frame may still probe or recover from an ordinary fallback.
    pub(crate) fn async_pacing_ready(&self) -> bool {
        !self.composite_due
            && !self.chain.vrr_change_pending()
            && self.last_primary_path.is_some()
            && self.last.is_some_and(|q| q.async_flip)
    }

    pub(crate) fn prefer_async_formats(&mut self, enabled: bool) {
        self.chain.prefer_async_formats(enabled);
    }

    /// Whether a queued flip has not happened yet.
    pub(crate) fn flip_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// The depth of the scanout buffers the next frame is drawn into.
    pub(crate) fn depth(&self) -> ScanoutDepth {
        self.chain.depth()
    }

    /// The format and modifier of the swapchain's buffers as the latest frame showed them: the
    /// only one the primary plane takes a client buffer in
    /// ([`ScanoutChain::swapchain_format`]).
    pub(crate) fn swapchain_format(&self) -> Option<Format> {
        self.chain.swapchain_format()
    }

    /// Whether the chain can show a pre-encoded HDR cursor.
    pub(crate) fn hdr_cursor_verified(&self) -> bool {
        self.chain.hdr_cursor_verified()
    }

    /// The largest cursor image the chain's cursor plane shows, if it has one.
    pub(crate) fn cursor_plane(&self) -> Option<koke_geom::Size<i32, koke_geom::OutputPhysical>> {
        self.chain.cursor_plane()
    }

    /// Replaces the scanout buffers with buffers of `depth` ([`ScanoutChain::set_format`]).
    /// Refused with [`ScanoutError::FlipPending`] while a flip is pending, without touching
    /// the chain. Otherwise the chain forgets its contents afterwards, whatever it answered:
    /// the next frame is drawn in full, also into the old buffers that a refusal keeps.
    ///
    /// `FlipPending` (here and from [`Self::when_idle`]) means waiting for that flip's vblank,
    /// not a failure: after [`Self::resume`] a flip queued before the pause can still be
    /// pending.
    pub(crate) fn set_format(&mut self, depth: ScanoutDepth) -> Result<(), ScanoutError> {
        if self.pending.is_some() {
            return Err(ScanoutError::FlipPending);
        }
        self.clear_async_baseline();
        let result = self.chain.set_format(depth);
        self.chain.forget_contents();
        result
    }

    /// Calls `f` only while no flip is pending, and returns what it returns; otherwise
    /// [`ScanoutError::FlipPending`] without calling it. The HDR switch writes the connector's
    /// color state in `f`, so that its blocking modeset never races a flip of this CRTC.
    pub(crate) fn when_idle<T>(&self, f: impl FnOnce() -> T) -> Result<T, ScanoutError> {
        if self.pending.is_some() {
            return Err(ScanoutError::FlipPending);
        }
        Ok(f())
    }

    /// The chain, for tests that inspect a fake.
    #[cfg(test)]
    pub(crate) fn chain(&self) -> &C {
        &self.chain
    }

    /// The chain, for tests that inject failures into a fake.
    #[cfg(test)]
    pub(crate) fn chain_mut(&mut self) -> &mut C {
        &mut self.chain
    }

    /// Post-draw verification that `frame` is compatible with an atomic async primary flip
    /// driven by `request.owner`: no overlays, no primary path transition, matching cursor
    /// placement, and the primary plane is either scanning out `request.owner` directly or
    /// was rendered by the GPU with `request.owner` presented.
    fn async_planes_compatible(&self, frame: &DrawnFrame, request: &AsyncFlipRequest) -> bool {
        if !frame.planes.overlays.is_empty() {
            return false;
        }
        if self.last_cursor_outcome != Some(frame.planes.cursor) {
            return false;
        }
        match (&self.last_primary_path, &frame.planes.primary) {
            (Some(PrimaryPath::Scanout(previous)), PrimaryOutcome::Scanout(scanned)) => {
                scanned.id == request.owner && previous == &scanned.id
            }
            (Some(PrimaryPath::Composited), PrimaryOutcome::Composited) => {
                frame.rendered
                    && matches!(
                        frame.planes.elements.get(&request.owner),
                        Some(ElementOutcome::Rendering(_))
                    )
            }
            _ => false,
        }
    }

    /// Queues `frame`, drawn by the chain and changed, as the next [`PresentedFrame`]: with
    /// its GPU point if the renderer drew it, without one otherwise, and what its planes
    /// took. A frame that does not reach KMS leaves drawn contents the damage history counts
    /// but no buffer shows, so the chain forgets them.
    fn queue<R: PresentRenderer>(
        &mut self,
        frame: DrawnFrame,
        async_decision: Result<AsyncFlipRequest, &'static str>,
        forced_composite: bool,
    ) -> Result<PresentOutcome, PresentError> {
        if frame.needs_sync && !frame.sync.is_reached() {
            self.fencing = Fencing::Unsupported;
            self.chain.forget_contents();
            tracing::error!("needs_sync: KMS cannot take the frame's fence as IN_FENCE_FD");
            return Err(PresentError::NonExportableRenderFence);
        }
        let gpu_work = if frame.rendered {
            let Some(point) = R::completion_point(&frame.sync) else {
                self.chain.forget_contents();
                return Err(PresentError::Render(
                    "a rendered frame without a GPU point".into(),
                ));
            };
            Some(point)
        } else {
            None
        };
        let in_fence = InFence::at_queue(&frame.sync);
        let (vrr, carrying) = (self.chain.next_vrr(), self.chain.vrr_change_pending());
        let armed_async = async_decision.is_ok();
        let blocked = match async_decision {
            Err(reason) => Some(reason),
            Ok(_) if forced_composite => Some("forced_composite"),
            Ok(_) if carrying => Some("vrr_transition"),
            Ok(_) if !self.chain.supports_async_page_flip() => Some("unsupported_device"),
            Ok(_) if !self.chain.primary_allows_async() => Some("unsupported_modifier"),
            Ok(request) if !self.async_planes_compatible(&frame, &request) => Some("plane_change"),
            Ok(_) => None,
        };
        let request_async = blocked.is_none();
        let queued = self.chain.queue_with_async(request_async);
        if carrying {
            self.vrr_carry_refusals = if queued.is_ok() {
                0
            } else {
                self.vrr_carry_refusals.saturating_add(1)
            };
        }
        let (Queued { modeset }, async_flip) = queued.map_err(|e| {
            if self.chain.depth() == ScanoutDepth::Bits10
                && (matches!(
                    frame.planes.primary,
                    crate::output::PrimaryOutcome::Scanout(_)
                ) || frame.planes.cursor == crate::output::CursorOutcome::OnPlane)
            {
                self.composite_due = true;
            }
            self.chain.forget_contents();
            present_error(e)
        })?;
        let presented = PresentedFrame {
            id: self.ids.next(),
            gpu_work,
        };
        if in_fence == InFence::Implicit {
            tracing::warn!(
                frame = presented.id.0,
                "IN_FENCE_FD is -1; the display waits for the frame's implicit write fence"
            );
        }
        let async_reason = blocked.unwrap_or(if async_flip {
            "accepted"
        } else {
            "sync_fallback"
        });
        tracing::trace!(
            frame = presented.id.0,
            point = gpu_work.map(GpuPoint::get),
            ?in_fence,
            modeset,
            vrr,
            armed_async,
            requested_async = request_async,
            async_flip,
            async_reason,
            "queued"
        );
        let queued = QueuedFrame {
            frame: presented,
            in_fence,
            modeset,
            vrr,
            armed_async,
            requested_async: request_async,
            async_flip,
            async_reason,
        };
        self.last_primary_path =
            frame
                .planes
                .overlays
                .is_empty()
                .then(|| match &frame.planes.primary {
                    PrimaryOutcome::Composited => PrimaryPath::Composited,
                    PrimaryOutcome::Scanout(scanned) => PrimaryPath::Scanout(scanned.id.clone()),
                });
        self.last_cursor_outcome = Some(frame.planes.cursor);
        self.pending = Some(queued);
        self.last = Some(queued);
        if queued.requested_async {
            self.async_totals.requested = self.async_totals.requested.saturating_add(1);
        }
        if queued.async_flip {
            self.async_totals.accepted = self.async_totals.accepted.saturating_add(1);
        }
        if gpu_work.is_some() {
            self.composite_due = false;
            if self.fencing == Fencing::Unknown && !frame.needs_sync {
                self.fencing = Fencing::Supported;
            }
        }
        Ok(PresentOutcome::Queued(presented, frame.planes))
    }
}

impl<C: ScanoutChain> DrmPresenter<C> {
    /// Tries VRR `on` or off for the next queued frame without a modeset
    /// ([`ScanoutChain::try_vrr`]), the one way the app switches it. Made while no flip is
    /// pending and before the frame is drawn: the next present then queues a frame that
    /// carries the value also when nothing is damaged (it shows the frame on screen again,
    /// without GPU work), so on [`VrrTry::Prepared`] the caller asks for a frame of the
    /// output. A value a failed queue, a resume or DPMS off put back is tried again by the
    /// caller.
    pub(crate) fn try_vrr(&mut self, on: bool) -> Result<VrrTry, ScanoutError> {
        let tried = self.chain.try_vrr(on);
        tracing::debug!(on, ?tried, "VRR tried without a modeset");
        tried
    }

    /// From now on a modeset of the presenter's CRTC writes VRR `on` (the value wanted of
    /// the output): before a frame whose commit is a modeset anyway (the first one, after
    /// the session's activation, after DPMS off) is drawn, the chain is asked to carry it
    /// ([`ScanoutChain::vrr_in_modeset`]). A page flip changes the value only through
    /// [`Self::try_vrr`].
    pub(crate) fn want_vrr(&mut self, on: bool) {
        self.vrr_wanted = on;
    }

    /// Where the CRTC's VRR_ENABLED stands: the value the next commit writes, the one the
    /// pending flip's frame wrote, and the one of the frame flipped last.
    pub(crate) fn vrr(&self) -> VrrState {
        VrrState {
            prepared: self.chain.next_vrr(),
            queued: self.pending.map(|q| (q.vrr, q.frame.id)),
            applied: self.applied_vrr,
        }
    }

    /// How many queues KMS refused in a row while they carried a VRR value a try prepared
    /// (each refusal put the value back): KMS refuses the value together with what those
    /// frames changed. Counted on until a queue carries a prepared value.
    pub(crate) fn vrr_carry_refusals(&self) -> u32 {
        self.vrr_carry_refusals
    }

    /// Before a frame is drawn: a modeset to come carries the VRR wanted of the output. A
    /// failure is logged; the frame goes on with the value the CRTC had.
    fn carry_wanted_vrr_in_modeset(&mut self) {
        let on = self.vrr_wanted;
        if on == self.chain.next_vrr() {
            return;
        }
        match self.chain.vrr_in_modeset(on) {
            Ok(ModesetVrr::Set) => tracing::info!(on, "the modeset carries the VRR wanted"),
            Ok(ModesetVrr::Refused) => {
                tracing::warn!(on, "KMS refuses the VRR wanted even in a modeset");
            }
            Ok(ModesetVrr::NoModeset) => {}
            Err(e) => tracing::warn!(%e, on, "the modeset cannot carry the VRR wanted"),
        }
    }
}

impl<C: ScanoutChain> OutputPresenter for DrmPresenter<C> {
    /// What the frame may show on planes of their own.
    type Commit = PlaneFlags;

    fn resolve_async_owner(&mut self, resolve: impl FnOnce(&Id) -> Option<Id>) {
        if let Some(Ok(request)) = &mut self.async_next
            && let Some(element) = resolve(&request.owner)
        {
            request.owner = element;
        }
    }

    /// Draws and queues one frame, its elements on the planes `flags` allow (none while a
    /// composited frame is owed). Refused before drawing while a flip is pending: the caller
    /// paces presents by the flips.
    fn present<R, E>(
        &mut self,
        r: &mut R,
        elements: &[E],
        flags: PlaneFlags,
    ) -> Result<PresentOutcome, PresentError>
    where
        R: PresentRenderer,
        R::TextureId: Clone + 'static,
        R::Error: Send + Sync + 'static,
        E: RenderElement<R>,
    {
        let async_decision = self.async_next.take().unwrap_or(Err("not_armed"));
        if self.pending.is_some() {
            tracing::error!("present while a flip is pending");
            return Err(PresentError::Kms(Box::new(ScanoutError::FlipPending)));
        }
        self.carry_wanted_vrr_in_modeset();
        let mut forced_composite = self.composite_due;
        let flags = if forced_composite {
            self.chain.forget_contents();
            PlaneFlags::COMPOSITE
        } else {
            flags
        };
        let mut frame = self.chain.draw(r, elements, flags).map_err(present_error)?;
        if !frame.changed && self.chain.vrr_change_pending() {
            forced_composite = true;
            // A prepared VRR value gives a frame of its own (Smithay's `crtc_change`); a
            // chain that gave none still gets one, composited in full.
            tracing::warn!("a VRR change gave no frame; compositing one to carry it");
            self.chain.forget_contents();
            frame = self
                .chain
                .draw(r, elements, PlaneFlags::COMPOSITE)
                .map_err(present_error)?;
        }
        if !frame.changed {
            return Ok(PresentOutcome::Skipped);
        }
        self.queue::<R>(frame, async_decision, forced_composite)
    }

    fn reset_buffer_ages(&mut self) {
        self.chain.forget_contents();
    }

    fn composite_next(&mut self) {
        self.composite_due = true;
        self.clear_async_baseline();
    }

    fn follows(&self, output: &Output) -> bool {
        self.chain.follows(output)
    }
}

/// How a chain failure is presented: a render failure and exhaustion as themselves, the
/// rest as KMS errors.
fn present_error(e: ScanoutError) -> PresentError {
    match e {
        ScanoutError::Render(e) => PresentError::Render(e),
        ScanoutError::Exhausted => PresentError::SwapchainExhausted,
        e @ (ScanoutError::Inactive
        | ScanoutError::NotMaster
        | ScanoutError::FlipPending
        | ScanoutError::NoRenderFormat(_)
        | ScanoutError::Kms(_)
        | ScanoutError::NotYet(_)) => PresentError::Kms(Box::new(e)),
    }
}

/// KMS refused the frame because the session is going away (the device is paused, or this
/// process is no longer the DRM master): the app logs it at INFO and waits for the pause.
pub(crate) fn refused_for_session(e: &PresentError) -> bool {
    match e {
        PresentError::Kms(e) => matches!(
            e.downcast_ref::<ScanoutError>(),
            Some(ScanoutError::Inactive | ScanoutError::NotMaster)
        ),
        _ => false,
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
