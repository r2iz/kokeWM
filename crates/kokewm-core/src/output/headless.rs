// SPDX-License-Identifier: GPL-3.0-or-later
//! The presenter of the headless backend (m3-plan R2): frames drawn into offscreen buffers,
//! one of which the output shows.
//!
//! One present: take a free buffer of the swapchain, draw the damage its age needs with
//! Smithay's `OutputDamageTracker`, and keep it as the pending frame, which the backend flips
//! at a vblank of its own (`backend::headless`). The flip makes it the frame shown and frees
//! the buffer shown before. As on KMS, one frame waits for its flip at most: a present while
//! one waits is refused without drawing. The CPU never waits for the GPU; the backend flips a
//! frame only once the GPU has finished it.
//!
//! Each frame queued is numbered by the presenter ([`FrameId`](crate::output::FrameId)); the
//! GPU draws every one.
//!
//! The buffers always have the size of the output's current mode, which the damage tracker
//! reads on every present. The buffer shown stays readable until the next flip (M3's capture
//! reads it), also through a mode change or a reset of the buffer ages.

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Allocator, Fourcc, Modifier, Slot, Swapchain};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::RenderElement;
use smithay::output::{Output, OutputModeSource};
use smithay::utils::{Physical, Scale, Size, Transform};

use crate::output::{
    FrameIds, OutputPresenter, PlaneOutcome, PresentError, PresentOutcome, PresentRenderer,
    PresentedFrame,
};

/// The format of the offscreen buffers: the scanout format of an SDR output on the TTY.
const FOURCC: Fourcc = Fourcc::Xrgb8888;

/// The offscreen buffers' format with every modifier of `render`, the formats the renderer
/// draws, that has it: the allocator picks one. `None`: it draws none.
pub(crate) fn offscreen_format(render: &FormatSet) -> Option<(Fourcc, Vec<Modifier>)> {
    let modifiers: Vec<Modifier> = (render.iter())
        .filter(|format| format.code == FOURCC)
        .map(|format| format.modifier)
        .collect();
    (!modifiers.is_empty()).then_some((FOURCC, modifiers))
}

/// The color of pixels no element covers.
const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);

/// A frame in a buffer of the swapchain, which it holds; the GPU drew every one.
#[derive(Debug)]
struct OffscreenFrame {
    slot: Slot<Dmabuf>,
    frame: PresentedFrame,
}

/// Presents the frames of one output into offscreen buffers.
#[derive(Debug)]
pub(crate) struct OffscreenPresenter<A: Allocator<Buffer = Dmabuf>> {
    swapchain: Swapchain<A>,
    damage: OutputDamageTracker,
    ids: FrameIds,
    /// The frame drawn last, until its flip.
    pending: Option<OffscreenFrame>,
    /// The frame the output shows.
    shown: Option<OffscreenFrame>,
}

impl<A: Allocator<Buffer = Dmabuf>> OffscreenPresenter<A> {
    /// A presenter with buffers of `format` (a fourcc and the modifiers the allocator picks
    /// from) from `alloc`, damage-tracked for `output`, whose mode, scale and transform each
    /// present follows.
    pub(crate) fn new(alloc: A, format: (Fourcc, Vec<Modifier>), output: &Output) -> Self {
        let (fourcc, modifiers) = format;
        Self {
            swapchain: Swapchain::new(alloc, 0, 0, fourcc, modifiers),
            damage: OutputDamageTracker::from_output(output),
            ids: FrameIds::default(),
            pending: None,
            shown: None,
        }
    }

    /// Whether a frame waits for its flip.
    #[cfg(test)]
    pub(crate) fn flip_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// The pending frame flipped: it is shown from now on, and the buffer shown before is
    /// free again. Returns it; `None` without a pending frame.
    pub(crate) fn flipped(&mut self) -> Option<PresentedFrame> {
        let pending = self.pending.take()?;
        let frame = pending.frame;
        self.shown = Some(pending);
        Some(frame)
    }

    /// The pending frame will never flip (it was cancelled with a lost device; CP-M3-1a's
    /// D3-03): its buffer is free again, and the frame shown stays. Returns it; `None`
    /// without a pending frame.
    pub(crate) fn abandon_pending(&mut self) -> Option<PresentedFrame> {
        self.pending.take().map(|pending| pending.frame)
    }

    /// The buffer of the frame the output shows, once a frame has flipped.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the tests read the frame shown; M3's capture will"
        )
    )]
    pub(crate) fn shown(&self) -> Option<&Dmabuf> {
        self.shown.as_ref().map(|frame| &*frame.slot)
    }
}

impl<A> OutputPresenter for OffscreenPresenter<A>
where
    A: Allocator<Buffer = Dmabuf>,
    A::Error: Send + Sync + 'static,
{
    type Commit = ();

    /// Draws one frame into a free buffer, which waits for its flip.
    ///
    /// While a frame waits for its flip, `SwapchainExhausted` without drawing. `Skipped`
    /// returns the buffer at once.
    fn present<R, E>(
        &mut self,
        r: &mut R,
        elements: &[E],
        _commit: (),
    ) -> Result<PresentOutcome, PresentError>
    where
        R: PresentRenderer,
        R::TextureId: Clone + 'static,
        R::Error: Send + Sync + 'static,
        E: RenderElement<R>,
    {
        if self.pending.is_some() {
            return Err(PresentError::SwapchainExhausted);
        }
        let (w, h) = buffer_size(&self.damage)?;
        self.swapchain.resize(w, h);
        let slot = self
            .swapchain
            .acquire()
            .map_err(|e| PresentError::Allocate(std::io::Error::other(e)))?
            .ok_or(PresentError::SwapchainExhausted)?;
        let mut target = (*slot).clone();
        let mut fb = r
            .bind(&mut target)
            .map_err(|e| PresentError::Render(Box::new(e)))?;
        let result = self
            .damage
            .render_output(r, &mut fb, usize::from(slot.age()), elements, CLEAR)
            .map_err(|e| PresentError::Render(Box::new(e)))?;
        if result.damage.is_none() {
            return Ok(PresentOutcome::Skipped);
        }
        let point =
            R::completion_point(&result.sync).ok_or(PresentError::NonExportableRenderFence)?;
        self.swapchain.submitted(&slot);
        let frame = PresentedFrame {
            id: self.ids.next(),
            gpu_work: Some(point),
        };
        self.pending = Some(OffscreenFrame { slot, frame });
        Ok(PresentOutcome::Queued(frame, PlaneOutcome::default()))
    }

    fn reset_buffer_ages(&mut self) {
        self.swapchain.reset_buffer_ages();
    }

    fn follows(&self, output: &Output) -> bool {
        matches!(self.damage.mode(), OutputModeSource::Auto(tracked) if tracked == output)
    }
}

/// The buffer size of the tracker's current output mode; a render error if it has none.
fn buffer_size(tracker: &OutputDamageTracker) -> Result<(u32, u32), PresentError> {
    let (mode, _, _): (Size<i32, Physical>, Scale<f64>, Transform) = tracker
        .mode()
        .try_into()
        .map_err(|e| PresentError::Render(Box::new(e)))?;
    let edge = |v: i32| u32::try_from(v).unwrap_or(0);
    Ok((edge(mode.w), edge(mode.h)))
}

#[cfg(test)]
mod tests;
