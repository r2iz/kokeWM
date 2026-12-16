// SPDX-License-Identifier: GPL-3.0-or-later
//! Body 2: kokewm-core `output/drm.rs` with `present` filled in.

use smithay::backend::allocator::gbm::GbmAllocator;
use smithay::backend::drm::DrmDeviceFd;
use smithay::backend::drm::compositor::{DrmCompositor, FrameFlags, PrimaryPlaneElement};
use smithay::backend::drm::exporter::gbm::GbmFramebufferExporter;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::RenderElement;

use crate::output::{OutputPresenter, PresentError, PresentOutcome, PresentRenderer};

pub(crate) type GbmDrmCompositor =
    DrmCompositor<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;

#[derive(Debug)]
pub(crate) struct DrmPresenter {
    compositor: GbmDrmCompositor,
}

impl OutputPresenter for DrmPresenter {
    type Commit = ();

    fn present<R, E>(
        &mut self,
        r: &mut R,
        elements: &[E],
        commit: (),
    ) -> Result<PresentOutcome, PresentError>
    where
        R: PresentRenderer,
        R::TextureId: Clone + 'static,
        R::Error: Send + Sync + 'static,
        E: RenderElement<R>,
    {
        let frame = self
            .compositor
            .render_frame(r, elements, Color32F::BLACK, FrameFlags::empty())
            .map_err(|e| PresentError::Render(Box::new(e)))?;
        if frame.is_empty {
            return Ok(PresentOutcome::Skipped);
        }
        let point = match &frame.primary_element {
            PrimaryPlaneElement::Swapchain(element) if !frame.needs_sync() => {
                R::completion_point(&element.sync)
            }
            _ => None,
        };
        drop(frame);
        let Some(point) = point else {
            self.compositor.reset_buffer_ages();
            return Err(PresentError::NonExportableRenderFence);
        };
        self.compositor
            .queue_frame(())
            .map_err(|e| PresentError::Kms(Box::new(e)))?;
        Ok(PresentOutcome::Submitted { point })
    }

    fn reset_buffer_ages(&mut self) {
        self.compositor.reset_buffer_ages();
    }
}
