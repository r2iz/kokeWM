// SPDX-License-Identifier: GPL-3.0-or-later
//! What a backend does for a device rebuild (ADR-021; `app::recovery` owns the order): the
//! runtime's steps (quiesce, detach, install), and a scene of the new device for each of the
//! backend's outputs. Both backends rebuild through it, the TTY with its driven heads' outputs
//! and the nested mode with its one output; the backend asks every output for a frame once
//! the rebuild asked for it ([`OutputsRebuild::redraw_asked`]).

use calloop::LoopHandle;
use koke_gpu::GpuDevice;
use koke_time::MonoTime;

use super::recovery::{Installed, LostGpu, RebuildHost, RecoveryError, replace_scenes};
use super::runtime::Runtime;
use crate::input::OutputId;
use crate::output::{FrameId, OutputPresenter, OutputRenderState};
use crate::vk_smithay::{OutputScene, VkRenderer};

/// A rebuild of the runtime's device and of `outputs`, whose presenters are `P`.
pub(crate) struct OutputsRebuild<'a, D, P> {
    runtime: &'a mut Runtime,
    handle: &'a LoopHandle<'static, D>,
    outputs: Vec<(OutputId, &'a mut OutputRenderState<OutputScene, P>)>,
    redraw: bool,
    /// The output whose new scene fails, for the tests of a failed rebuild.
    #[cfg(test)]
    scene_fault: Option<usize>,
}

impl<'a, D, P> OutputsRebuild<'a, D, P> {
    /// The rebuild of `runtime`'s device, whose loop is `handle`'s, and of `outputs` (the
    /// app's outputs by their ids).
    pub(crate) fn new(
        runtime: &'a mut Runtime,
        handle: &'a LoopHandle<'static, D>,
        outputs: impl IntoIterator<Item = (OutputId, &'a mut OutputRenderState<OutputScene, P>)>,
    ) -> Self {
        Self {
            runtime,
            handle,
            outputs: outputs.into_iter().collect(),
            redraw: false,
            #[cfg(test)]
            scene_fault: None,
        }
    }

    /// The new scene of the `index`-th output fails: the scene asked of the new device is
    /// empty, which the renderer refuses.
    #[cfg(test)]
    pub(crate) fn with_scene_fault(mut self, index: Option<usize>) -> Self {
        self.scene_fault = index;
        self
    }

    /// The output whose new scene fails, in a test of a failed rebuild.
    fn scene_fault(&self) -> Option<usize> {
        #[cfg(test)]
        return self.scene_fault;
        #[cfg(not(test))]
        None
    }

    /// Whether the rebuild asked every output for a frame (it ended well).
    pub(crate) fn redraw_asked(&self) -> bool {
        self.redraw
    }
}

impl<D, P: OutputPresenter> RebuildHost for OutputsRebuild<'_, D, P> {
    type Renderer = VkRenderer;
    type Remains = GpuDevice;

    fn quiesce(&mut self) -> Result<LostGpu<GpuDevice>, RecoveryError> {
        self.runtime.begin_rebuild()
    }

    fn detach_old_timeline(&mut self) {
        self.runtime.detach_old_timeline(self.handle);
    }

    fn keeps_formats(&self, new: &VkRenderer) -> bool {
        self.runtime.keeps_formats(new)
    }

    fn rebuild_outputs(&mut self, new: &mut VkRenderer) -> Result<(), RecoveryError> {
        let fault = self.scene_fault();
        let mut index = 0;
        replace_scenes(
            self.outputs.iter_mut().map(|(_, output)| &mut **output),
            |output| {
                let mut size = output.mode_size();
                if fault == Some(index) {
                    size = koke_geom::Size::new(0, 0).expect("a valid size");
                }
                index += 1;
                new.create_output_scene(size)
                    .map_err(|source| RecoveryError::Scene {
                        output: output.output().name(),
                        source,
                    })
            },
            OutputRenderState::rebuild_device,
        )?;
        self.runtime.rebuild_virtual_heads(new)
    }

    fn install(
        &mut self,
        new: VkRenderer,
        lost: LostGpu<GpuDevice>,
    ) -> Result<Installed, RecoveryError> {
        self.runtime.finish_rebuild(new, lost)
    }

    fn queued_frames(&self) -> Vec<(OutputId, FrameId)> {
        self.outputs
            .iter()
            .filter_map(|(id, output)| Some((*id, output.last_frame()?)))
            .collect()
    }

    fn redraw_all(&mut self) {
        self.redraw = true;
    }

    fn now(&self) -> MonoTime {
        self.runtime.now()
    }
}
