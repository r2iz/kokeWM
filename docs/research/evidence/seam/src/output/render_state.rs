// SPDX-License-Identifier: GPL-3.0-or-later
//! Body 1: kokewm-core `output/render_state.rs` with `present` filled in.

use koke_geom::OutputFrame;
use koke_resource::retire::GpuPoint;
use smithay::backend::renderer::utils::Buffer;
use smithay::output::Output;

use super::presenter::{OutputPresenter, PresentError, PresentOutcome};
use super::view::{OutputSceneOps, OutputViewSource};
use crate::elements::scene::{SceneSnapshot, surface_elements};

#[derive(Debug)]
pub(crate) enum FrameOutcome {
    Submitted {
        point: GpuPoint,
        client_buffers: Vec<Buffer>,
    },
    Skipped,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct RenderEpoch(u64);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum InvalidateReason {
    Resized,
    ScaleChanged,
    RenderError,
    IncompleteSceneRepair,
    SessionResumed,
}

#[derive(Debug)]
pub(crate) struct OutputRenderState<S, P> {
    output: Output,
    frame: OutputFrame,
    scene: S,
    epoch: RenderEpoch,
    presenter: P,
}

impl<S: OutputSceneOps, P: OutputPresenter> OutputRenderState<S, P> {
    pub(crate) fn present<V: OutputViewSource<S>>(
        &mut self,
        src: &mut V,
        scene: &SceneSnapshot,
        commit: P::Commit,
    ) -> Result<FrameOutcome, PresentError> {
        let mut view = src.view(&mut self.scene);
        let elements = surface_elements(&mut view, scene, &self.frame)
            .map_err(|e| PresentError::Render(Box::new(e)))?;
        match self.presenter.present(&mut view, &elements, commit)? {
            PresentOutcome::Submitted { point } => Ok(FrameOutcome::Submitted {
                point,
                client_buffers: elements.iter().map(|e| e.buffer().clone()).collect(),
            }),
            PresentOutcome::Skipped => Ok(FrameOutcome::Skipped),
        }
    }

    pub(crate) fn invalidate_render_state(&mut self, reason: InvalidateReason) {
        self.scene.invalidate();
        self.epoch.0 += 1;
        self.presenter.reset_buffer_ages();
    }
}
