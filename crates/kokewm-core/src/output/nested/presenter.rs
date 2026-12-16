// SPDX-License-Identifier: GPL-3.0-or-later
//! The presenter of the nested backend.
//!
//! One present: lease a host buffer, draw the damage its age needs with Smithay's
//! `OutputDamageTracker`, commit it to the host with the damage and the `CommitPlan`, and
//! keep it until the host releases it. The CPU never waits for the GPU: koke-gpu's submit
//! attaches the frame's fence to the buffer (implicit sync, ADR-015), so the commit follows
//! the submit at once and the host waits for the fence.
//!
//! The buffers always have the size of the output's current mode, which the damage tracker
//! reads on every present. Dropping the presenter destroys every host `wl_buffer`.
//!
//! With this module's target at trace level, each frame on its way to the host is logged
//! just before its commit ([`COMMIT_TRACE`]): whether its buffer's reservation still holds
//! a write fence the host must wait for, and whether the GPU has reached its point. The e2e
//! reads these lines to tell a host that composited a frame wrongly from a broken fence.

use std::io;

use koke_geom::{Framebuffer, Size};
use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Allocator, Fourcc, Modifier};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::RenderElement;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::output::{Output, OutputModeSource};
use smithay::utils::{Buffer as BufferCoords, Physical, Rectangle, Scale, Transform};
use tracing::Level;

use super::chain::{ChainError, HostBufferChain};
use crate::backend::nested::window::CommitPlan;
use crate::backend::nested::{HostBufferId, HostCommit, HostError, HostSurface};
use crate::output::{
    FrameIds, OutputPresenter, PlaneOutcome, PresentError, PresentOutcome, PresentRenderer,
    PresentedFrame,
};

/// The color of pixels no element covers.
const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);

/// The message of the trace line of a frame on its way to the host. Its fields:
/// `host_buffer` (the `HostBufferId`), `gpu_point`, `write_fence_pending` (`true`, `false`
/// or `unknown`, then with `query_error`) and `point_reached`, asked in this order.
pub(crate) const COMMIT_TRACE: &str = "committing a frame to the host";

/// Presents frames on the host window: the buffer chain, host commits and the damage
/// tracker.
#[derive(Debug)]
pub(crate) struct NestedPresenter<H: HostSurface, A: Allocator<Buffer = Dmabuf>> {
    host: H,
    chain: HostBufferChain<A>,
    damage: OutputDamageTracker,
    /// Numbers the frames committed to the host; the GPU draws every one.
    ids: FrameIds,
}

impl<H: HostSurface, A: Allocator<Buffer = Dmabuf>> NestedPresenter<H, A> {
    /// A presenter on `host` with buffers of `format` from `alloc`, damage-tracked for
    /// `output`.
    ///
    /// Each present follows `output`'s current mode, scale and transform: the buffers are
    /// reallocated when the mode size changes.
    pub(crate) fn new(
        host: H,
        alloc: A,
        format: (Fourcc, Vec<Modifier>),
        output: &Output,
        census: Census,
    ) -> Self {
        let none = Size::new(0, 0).expect("zero is a valid size");
        let (fourcc, modifiers) = format;
        Self {
            host,
            chain: HostBufferChain::new(alloc, none, fourcc, modifiers, census),
            damage: OutputDamageTracker::from_output(output),
            ids: FrameIds::default(),
        }
    }

    /// The host released `id`.
    pub(crate) fn released(&mut self, id: HostBufferId) {
        self.chain.released(id, &mut self.host);
    }

    /// Commits without a buffer (a frame request, and the state-only `ack` if any).
    pub(crate) fn commit_without_buffer(&mut self, ack: Option<u32>) -> Result<(), PresentError> {
        Ok(self.host.commit_without_buffer(ack)?)
    }

    /// The host surface.
    #[cfg(any(test, feature = "gpu-tests"))]
    pub(crate) fn host(&self) -> &H {
        &self.host
    }

    /// The host surface, for tests that inject host failures or release buffers.
    #[cfg(any(test, feature = "gpu-tests"))]
    pub(crate) fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }
}

impl<H: HostSurface, A: Allocator<Buffer = Dmabuf>> Drop for NestedPresenter<H, A> {
    fn drop(&mut self) {
        self.chain.destroy_buffers(&mut self.host);
    }
}

impl<H, A> OutputPresenter for NestedPresenter<H, A>
where
    H: HostSurface,
    A: Allocator<Buffer = Dmabuf>,
    A::Error: Send + Sync + 'static,
{
    type Commit = CommitPlan;

    /// Draws and commits one frame.
    ///
    /// `SwapchainExhausted` (every buffer is held by the host or in use) is the normal
    /// state of waiting for a release, not a failure. `Skipped` returns the buffer at once.
    fn present<R, E>(
        &mut self,
        r: &mut R,
        elements: &[E],
        commit: CommitPlan,
    ) -> Result<PresentOutcome, PresentError>
    where
        R: PresentRenderer,
        R::TextureId: Clone + 'static,
        R::Error: Send + Sync + 'static,
        E: RenderElement<R>,
    {
        let space = BufferSpace::of(&self.damage)?;
        self.chain.resize(space.buffer);
        let lease = match self.chain.acquire(&mut self.host) {
            Ok(Some(lease)) => lease,
            Ok(None) => return Err(PresentError::SwapchainExhausted),
            Err(ChainError::Allocate(e)) => return Err(PresentError::Allocate(e)),
            // The allocator chose a modifier the probe did not accept (GBM may fall back to
            // an implicit one): a failed allocation, not a lost host.
            Err(ChainError::Host(e @ HostError::UnprobedFormat)) => {
                return Err(PresentError::Allocate(io::Error::new(
                    io::ErrorKind::InvalidData,
                    e,
                )));
            }
            Err(ChainError::Host(e)) => return Err(PresentError::Host(e)),
        };
        let mut target = lease.dmabuf().clone();
        let mut fb = r
            .bind(&mut target)
            .map_err(|e| PresentError::Render(Box::new(e)))?;
        let (damage, sync) = {
            let result = self
                .damage
                .render_output(r, &mut fb, lease.age(), elements, CLEAR)
                .map_err(|e| PresentError::Render(Box::new(e)))?;
            let Some(damage) = result.damage else {
                return Ok(PresentOutcome::Skipped);
            };
            let damage: Vec<_> = damage.iter().map(|d| space.to_buffer(*d)).collect();
            (damage, result.sync)
        };
        let sent = match R::completion_point(&sync) {
            Some(point) => {
                if tracing::enabled!(Level::TRACE) {
                    trace_commit(lease.id(), point, &sync, lease.dmabuf());
                }
                self.host
                    .commit_buffer(
                        lease.id(),
                        &HostCommit {
                            damage: &damage,
                            plan: commit,
                        },
                    )
                    .map(|()| point)
                    .map_err(|error| PresentError::Undelivered { point, error })
            }
            None => Err(PresentError::NonExportableRenderFence),
        };
        match sent {
            Ok(point) => {
                self.chain.submitted(lease);
                let frame = PresentedFrame {
                    id: self.ids.next(),
                    gpu_work: Some(point),
                };
                Ok(PresentOutcome::Queued(frame, PlaneOutcome::default()))
            }
            Err(e) => {
                // The damage tracker counted the drawn frame but no buffer was submitted, so
                // the ages of the other buffers would miss its damage. A frame the host did
                // not take carries its point (`Undelivered`), so the caller keeps what it
                // samples until the GPU is done.
                self.chain.reset_buffer_ages();
                Err(e)
            }
        }
    }

    fn reset_buffer_ages(&mut self) {
        self.chain.reset_buffer_ages();
    }

    fn follows(&self, output: &Output) -> bool {
        matches!(self.damage.mode(), OutputModeSource::Auto(tracked) if tracked == output)
    }
}

/// Logs the [`COMMIT_TRACE`] line of the frame at `point`, drawn into `buffer`, which is
/// about to be committed as `id`. The reservation is asked before the fence: a write fence
/// found not pending while the point is still not reached was never attached.
fn trace_commit(id: HostBufferId, point: GpuPoint, sync: &SyncPoint, buffer: &Dmabuf) {
    let pending = buffer.handles().try_fold(false, |any, plane| {
        koke_gpu::write_fence_pending(plane).map(|pending| any || pending)
    });
    let point_reached = sync.is_reached();
    match pending {
        Ok(pending) => tracing::trace!(
            host_buffer = id.0,
            gpu_point = point.get(),
            write_fence_pending = pending,
            point_reached,
            "{COMMIT_TRACE}"
        ),
        Err(e) => tracing::trace!(
            host_buffer = id.0,
            gpu_point = point.get(),
            write_fence_pending = %"unknown",
            query_error = %e,
            point_reached,
            "{COMMIT_TRACE}"
        ),
    }
}

/// The host buffer the damage tracker draws the output into: its size, and how the
/// tracker's output space maps onto it.
#[derive(Copy, Clone, Debug)]
struct BufferSpace {
    /// The buffer size: the output's mode size.
    buffer: Size<i32, Framebuffer>,
    /// The output size after its transform (the space of the tracker's damage).
    output: smithay::utils::Size<i32, Physical>,
    /// The render transform: the inverse of the output transform.
    render: Transform,
}

impl BufferSpace {
    /// The buffer for the tracker's current output mode; a render error if it has none.
    fn of(tracker: &OutputDamageTracker) -> Result<Self, PresentError> {
        let (mode, _, transform): (smithay::utils::Size<i32, Physical>, Scale<f64>, Transform) =
            tracker
                .mode()
                .try_into()
                .map_err(|e| PresentError::Render(Box::new(e)))?;
        let render = transform.invert();
        Ok(Self {
            buffer: Size::new(mode.w, mode.h).map_err(|e| PresentError::Render(Box::new(e)))?,
            output: render.transform_size(mode),
            render,
        })
    }

    /// `d`, damage in output space, in buffer coordinates.
    fn to_buffer(self, d: Rectangle<i32, Physical>) -> Rectangle<i32, BufferCoords> {
        let r = self.render.transform_rect_in(d, &self.output);
        Rectangle::new((r.loc.x, r.loc.y).into(), (r.size.w, r.size.h).into())
    }
}

#[cfg(test)]
mod tests;
