// SPDX-License-Identifier: GPL-3.0-or-later
//! The 3D LUT an output's own frames are shown through (ADR-048), with its image on the device
//! of the output's scene, made for the first frame that needs it.

use std::sync::Arc;

use koke_color::Lut3;
use koke_gpu::GpuError;
use koke_render::{FrameRecorder, RenderError, Renderer, ScanoutLut};

const NOT_CORRECTED: &str = "the GPU does not take the output's LUT; it shows its colors as they \
     are";

#[derive(Debug)]
pub(in crate::vk_smithay) struct Correction {
    lut: Arc<Lut3>,
    image: Image,
}

#[derive(Debug)]
enum Image {
    NotMade,
    Made(ScanoutLut),
    /// The frames are shown as they are, until another LUT or scene comes or the
    /// configuration is reloaded.
    Refused,
    /// The GPU is to refuse it once it is asked for it.
    #[cfg(all(test, feature = "gpu-tests"))]
    ToRefuse,
}

impl Correction {
    pub(super) fn new(lut: Arc<Lut3>) -> Self {
        Self {
            lut,
            image: Image::NotMade,
        }
    }

    pub(super) fn lut(&self) -> &Arc<Lut3> {
        &self.lut
    }

    /// Whether the GPU did not take it.
    pub(super) fn is_refused(&self) -> bool {
        matches!(self.image, Image::Refused)
    }

    /// As if the GPU had not taken it.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(super) fn refuse(&mut self) {
        self.image = Image::Refused;
    }

    /// The GPU will not take it once it is asked to.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(super) fn refuse_once_asked(&mut self) {
        self.image = Image::ToRefuse;
    }

    /// Makes the image, unless it is there. An error is a lost device's.
    pub(super) fn prepare(&mut self, renderer: &mut Renderer) -> Result<(), RenderError> {
        #[cfg(all(test, feature = "gpu-tests"))]
        if matches!(self.image, Image::ToRefuse) {
            self.refuse();
        }
        if matches!(self.image, Image::NotMade) {
            let made = renderer.scanout_lut(self.lut.clone());
            self.image = taken(made)?.map_or(Image::Refused, Image::Made);
        }
        Ok(())
    }

    /// Shows the frame of `recorder` through the LUT. An error is a lost device's.
    pub(in crate::vk_smithay) fn apply(
        &mut self,
        recorder: &mut FrameRecorder<'_>,
    ) -> Result<(), RenderError> {
        if let Image::Made(lut) = &self.image
            && taken(recorder.correct_scanout(lut))?.is_none()
        {
            self.image = Image::Refused;
        }
        Ok(())
    }
}

/// What the GPU made; `None`, with a WARN, for what it refused.
fn taken<T>(made: Result<T, RenderError>) -> Result<Option<T>, RenderError> {
    match made {
        Ok(made) => Ok(Some(made)),
        Err(e @ RenderError::Gpu(GpuError::DeviceLost)) => Err(e),
        Err(e) => {
            tracing::warn!(%e, "{NOT_CORRECTED}");
            Ok(None)
        }
    }
}
