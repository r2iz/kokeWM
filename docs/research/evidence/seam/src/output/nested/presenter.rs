// SPDX-License-Identifier: GPL-3.0-or-later
//! Body 3b: kokewm-core `output/nested/presenter.rs` with `present` filled in, from `bind`
//! to `OutputDamageTracker::render_output` and the host commit.

use smithay::backend::allocator::Allocator;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::RenderElement;
use smithay::backend::renderer::{Bind, Color32F};
use smithay::utils::{Buffer as BufferCoords, Rectangle};

use super::chain::{ChainError, HostBufferChain};
use crate::backend::nested::window::CommitPlan;
use crate::backend::nested::{HostCommit, HostSurface};
use crate::output::{OutputPresenter, PresentError, PresentOutcome, PresentRenderer};

#[derive(Debug)]
pub(crate) struct NestedPresenter<H: HostSurface, A: Allocator<Buffer = Dmabuf>> {
    host: H,
    chain: HostBufferChain<A>,
    damage: OutputDamageTracker,
}

impl<H, A> OutputPresenter for NestedPresenter<H, A>
where
    H: HostSurface,
    A: Allocator<Buffer = Dmabuf>,
    A::Error: Send + Sync + 'static,
{
    type Commit = CommitPlan;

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
        let lease = match self.chain.acquire(&mut self.host) {
            Ok(Some(lease)) => lease,
            Ok(None) => return Err(PresentError::SwapchainExhausted),
            Err(ChainError::Allocate(e)) => return Err(PresentError::Allocate(e)),
            Err(ChainError::Host(e)) => return Err(PresentError::Host(e)),
        };
        let mut target = lease.dmabuf().clone();
        let mut fb = r
            .bind(&mut target)
            .map_err(|e| PresentError::Render(Box::new(e)))?;
        let res = self
            .damage
            .render_output(r, &mut fb, lease.age(), elements, Color32F::BLACK)
            .map_err(|e| PresentError::Render(Box::new(e)))?;
        let Some(damage) = res.damage else {
            return Ok(PresentOutcome::Skipped);
        };
        // The output transform is Normal, so Physical is buffer space.
        let damage: Vec<Rectangle<i32, BufferCoords>> = damage
            .iter()
            .map(|d| Rectangle::new((d.loc.x, d.loc.y).into(), (d.size.w, d.size.h).into()))
            .collect();
        let point = R::completion_point(&res.sync).ok_or(PresentError::NonExportableRenderFence)?;
        self.host.commit_buffer(
            lease.id(),
            &HostCommit {
                damage: &damage,
                plan: commit,
            },
        )?;
        self.chain.submitted(lease);
        Ok(PresentOutcome::Submitted { point })
    }

    fn reset_buffer_ages(&mut self) {
        self.chain.reset_buffer_ages();
    }
}
