// SPDX-License-Identifier: GPL-3.0-or-later
//! The UI's textures of a renderer's generation (m6-plan 4.9, the plan's
//! `GenerationResources.ui_textures`; ADR-031 decision 27): the decorations' text rasters,
//! by row band, and the policy's declared images.
//!
//! They are textures of the renderer's own table (`TextureTable`, the one Smithay's
//! textures are in): the app keeps only their handles, which resolve in no other table (its
//! identity, not its epoch, tells), keep no GPU object alive, and go with the renderer when a
//! device rebuild retires it, once the old device's work is proven done (ADR-021). Each one is
//! counted under the app's key it was uploaded with (`gpu.image.ui_text`,
//! `gpu.image.ui_text_shadow`, `gpu.image.ui_image`) for as long as the table keeps it (a
//! frame's pieces may hold it past the app's caches: judgment-log 145); the table counts all of
//! its textures (`vk_smithay.textures`).

use koke_resource::census::Tracked;
use smithay::backend::allocator::Fourcc as DrmFourcc;

use super::VkRenderer;
use crate::vk_smithay::VkSmithayError;
use crate::vk_smithay::texture::VkTexture;

impl VkRenderer {
    /// A UI texture of `width × height` premultiplied RGBA8 `pixels` (bytes R, G, B, A;
    /// rows top to bottom, tightly packed), staged for the next submission, counted by
    /// `counted` while the table keeps it. Not cached.
    pub(crate) fn upload_ui_texture(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
        counted: Tracked,
    ) -> Result<VkTexture, VkSmithayError> {
        let size = (
            i32::try_from(width).map_err(|_| VkSmithayError::InvalidSize)?,
            i32::try_from(height).map_err(|_| VkSmithayError::InvalidSize)?,
        );
        if pixels.len() != width as usize * height as usize * 4 {
            return Err(VkSmithayError::InvalidSize);
        }
        // DRM's ABGR8888 is little-endian: R, G, B, A in memory.
        let texture = self.import_memory(pixels, DrmFourcc::Abgr8888, size.into(), false)?;
        self.textures.count_also(&texture, counted)?;
        Ok(texture)
    }

    /// As [`Self::upload_ui_texture`], a mask of one byte a pixel (rows tightly packed): it
    /// draws as white premultiplied by its bytes.
    pub(crate) fn upload_ui_mask(
        &mut self,
        width: u32,
        height: u32,
        coverage: &[u8],
        counted: Tracked,
    ) -> Result<VkTexture, VkSmithayError> {
        let size = i32::try_from(width)
            .ok()
            .zip(i32::try_from(height).ok())
            .and_then(|(w, h)| koke_geom::Size::new(w, h).ok())
            .ok_or(VkSmithayError::InvalidSize)?;
        if coverage.len() != width as usize * height as usize {
            return Err(VkSmithayError::InvalidSize);
        }
        let texture = self.renderer.compositor_mask(size, width, coverage)?;
        let texture = self.keep(texture, DrmFourcc::Abgr8888, false);
        self.textures.count_also(&texture, counted)?;
        Ok(texture)
    }

    /// Whether `texture` is of this renderer (it draws here); one of an earlier generation,
    /// or of another renderer, is not.
    pub(crate) fn holds_ui_texture(&self, texture: &VkTexture) -> bool {
        self.textures.owns(texture)
    }

    pub(crate) fn ui_generation(&self) -> std::rc::Weak<()> {
        self.textures.generation()
    }

    /// Queues the fill of the decoration node's cache `texture` by the user's UI fill `draw`
    /// for the next frame's submission (G6; koke-render's `Renderer::queue_user_fill`).
    pub(crate) fn queue_ui_fill(
        &mut self,
        texture: &VkTexture,
        draw: koke_render::UserFillDraw,
    ) -> Result<(), VkSmithayError> {
        let target = self.textures.resolve(texture)?.clone();
        self.renderer.queue_user_fill(&target, draw)?;
        Ok(())
    }
}

/// The decorations' fill caches are offscreen images of the renderer's table (as its
/// layers), filled by its frames (G6; `app::ui::paint::fills`).
impl crate::app::ui::paint::fills::FillStore for VkRenderer {
    type Texture = VkTexture;

    fn holds_fill(&self, texture: &VkTexture) -> bool {
        self.holds_ui_texture(texture)
    }

    fn fill_pending(&self, texture: &VkTexture) -> bool {
        self.textures
            .resolve(texture)
            .is_ok_and(|t| self.renderer.is_user_fill_pending(t))
    }

    fn fill_pipeline_ready(&self, key: &koke_render::UserDrawKey) -> bool {
        self.user_pipelines
            .as_ref()
            .is_some_and(|users| users.pipeline(key).is_some())
    }

    fn create_fill(&mut self, size: (u32, u32)) -> Result<VkTexture, String> {
        let size = (
            i32::try_from(size.0).map_err(|e| e.to_string())?,
            i32::try_from(size.1).map_err(|e| e.to_string())?,
        );
        self.create_offscreen(koke_render::OffscreenKind::Layer, size.into())
            .map(|image| image.texture().clone())
            .map_err(|e| e.to_string())
    }

    fn queue_fill(
        &mut self,
        texture: &VkTexture,
        draw: koke_render::UserFillDraw,
    ) -> Result<(), String> {
        self.queue_ui_fill(texture, draw).map_err(|e| e.to_string())
    }

    fn cancel_fill(&mut self, texture: &VkTexture) {
        if let Ok(target) = self.textures.resolve(texture) {
            self.renderer.cancel_user_fill(target);
        }
    }
}
