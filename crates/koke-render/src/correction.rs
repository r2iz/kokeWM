// SPDX-License-Identifier: GPL-3.0-or-later
//! The 3D LUT an output's own target shows its colors through (ADR-048), on the GPU.

use std::sync::Arc;

use koke_color::Lut3;
use koke_geom::{Buffer, Size};
use koke_gpu::Pipeline;

use crate::plan::{Correction, PipelineKind};
use crate::renderer::{RenderError, Renderer};
use crate::scene::EncodeFormat;
use crate::texture::Texture;

/// A 3D LUT with its image, for the frames of one renderer ([`FrameRecorder::correct_scanout`]).
///
/// [`FrameRecorder::correct_scanout`]: crate::FrameRecorder::correct_scanout
#[derive(Debug)]
pub struct ScanoutLut {
    lut: Arc<Lut3>,
    image: Texture,
}

impl ScanoutLut {
    /// The LUT.
    pub fn lut(&self) -> &Arc<Lut3> {
        &self.lut
    }

    /// What a frame plans with.
    pub(crate) fn correction(&self) -> Correction<Texture> {
        Correction {
            lut: self.lut.clone(),
            tex: self.image.clone(),
        }
    }
}

impl Renderer {
    /// Creates the image of `lut` (census category CompositorTexture), filled like
    /// [`Renderer::compositor_texture`].
    pub fn scanout_lut(&mut self, lut: Arc<Lut3>) -> Result<ScanoutLut, RenderError> {
        let image = self.code_value_table(atlas_size(&lut), &atlas(&lut))?;
        Ok(ScanoutLut { lut, image })
    }
}

/// The size of the image `correction.glsl` reads: a row for each of blue's steps, of all the
/// nodes of that blue.
fn atlas_size(lut: &Lut3) -> Size<i32, Buffer> {
    let size = i32::try_from(lut.size()).expect("at most 65 nodes");
    Size::new(size * size, size).expect("a LUT has nodes")
}

/// Its pixels: the nodes in their own order, with a full alpha.
fn atlas(lut: &Lut3) -> Vec<u8> {
    lut.nodes()
        .flat_map(|[r, g, b]| [r, g, b, u16::MAX])
        .flat_map(u16::to_ne_bytes)
        .collect()
}

/// The pipelines that write a corrected target, made for the first frame that is corrected on
/// a target of their format: an output without a correction makes none.
#[derive(Debug, Default)]
pub(crate) struct CorrectedPipelines([Option<Corrected>; EncodeFormat::ALL.len()]);

#[derive(Debug)]
struct Corrected {
    encode: Pipeline,
    scanout_texture: Pipeline,
}

impl CorrectedPipelines {
    /// Makes the pipelines that write `format` with `create`, unless they are there.
    pub(crate) fn prepare<E>(
        &mut self,
        format: EncodeFormat,
        create: impl Fn(PipelineKind) -> Result<Pipeline, E>,
    ) -> Result<(), E> {
        let slot = &mut self.0[format.index()];
        if slot.is_none() {
            *slot = Some(Corrected {
                encode: create(PipelineKind::EncodeCorrected)?,
                scanout_texture: create(PipelineKind::ScanoutTextureCorrected)?,
            });
        }
        Ok(())
    }

    fn of(&self, format: EncodeFormat) -> &Corrected {
        self.0[format.index()]
            .as_ref()
            .expect("a corrected frame prepared its target's pipelines")
    }

    /// The pipeline that encodes into `format`.
    pub(crate) fn encode(&self, format: EncodeFormat) -> &Pipeline {
        &self.of(format).encode
    }

    /// The pipeline that draws a frame's scanout textures on `format`.
    pub(crate) fn scanout_texture(&self, format: EncodeFormat) -> &Pipeline {
        &self.of(format).scanout_texture
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `correction.glsl` finds the node (r, g, b) at (r + n g, b).
    #[test]
    fn the_image_has_a_row_for_each_blue() {
        let lut = Lut3::bake(3, |rgb| rgb).unwrap();
        assert_eq!(atlas_size(&lut), Size::new(9, 3).unwrap());
        let bytes = atlas(&lut);
        assert_eq!(bytes.len(), 9 * 3 * 8);
        let texel = |x: usize, y: usize| -> [u16; 4] {
            let at = (y * 9 + x) * 8;
            std::array::from_fn(|c| {
                u16::from_ne_bytes(bytes[at + 2 * c..at + 2 * c + 2].try_into().unwrap())
            })
        };
        assert_eq!(texel(2 + 3, 0), [65535, 32768, 0, 65535]);
        assert_eq!(texel(0, 2), [0, 0, 65535, 65535]);
    }
}
