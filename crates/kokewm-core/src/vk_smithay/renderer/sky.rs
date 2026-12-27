// SPDX-License-Identifier: GPL-3.0-or-later
//! The skies' textures of a renderer's generation (`app::overview::sky`): of the renderer's own
//! table, as the UI's are (`ui_textures`), and filled a band of rows at a time.

use std::ops::Range;

use koke_geom::{Rect, Size};
use koke_render::ShmFormat;
use koke_resource::census::Tracked;
use smithay::backend::allocator::Fourcc as DrmFourcc;

use super::VkRenderer;
use crate::app::overview::sky::SkyStore;
use crate::app::overview::sky::image::SkyImage;
use crate::vk_smithay::VkSmithayError;
use crate::vk_smithay::texture::VkTexture;

impl SkyStore for VkRenderer {
    type Texture = VkTexture;
    type Error = VkSmithayError;

    fn create(
        &mut self,
        width: u32,
        height: u32,
        counted: Tracked,
    ) -> Result<VkTexture, VkSmithayError> {
        let size = Size::new(side(width)?, side(height)?);
        let size = size.map_err(|_| VkSmithayError::InvalidSize)?;
        let texture = (self.renderer).compositor_texture_to_fill(ShmFormat::Abgr8888, size)?;
        let texture = self.keep(texture, DrmFourcc::Abgr8888, false);
        self.textures.count_also(&texture, counted)?;
        Ok(texture)
    }

    fn upload(
        &mut self,
        texture: &VkTexture,
        image: &SkyImage,
        rows: Range<u32>,
    ) -> Result<(), VkSmithayError> {
        let texture = self.textures.resolve(texture)?;
        let rows = Rect::from_edges(0, side(rows.start)?, side(image.width)?, side(rows.end)?);
        let rows = rows.map_err(|_| VkSmithayError::InvalidSize)?;
        (self.renderer).update_texture(texture, &[rows], image.width * 4, &image.pixels)?;
        Ok(())
    }

    fn holds(&self, texture: &VkTexture) -> bool {
        self.textures.resolve(texture).is_ok()
    }
}

fn side(pixels: u32) -> Result<i32, VkSmithayError> {
    i32::try_from(pixels).map_err(|_| VkSmithayError::InvalidSize)
}
