// SPDX-License-Identifier: GPL-3.0-or-later
//! The per-output view of the renderer. Every Smithay renderer trait of the adapter is
//! implemented here. Views of one renderer share its texture type and `ContextId`, and
//! delegate to it.

use koke_render::ops::TextureColor;
use koke_resource::retire::GpuPoint;
use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{
    Bind, ContextId, DebugFlags, ImportDma, ImportDmaWl, ImportMem, ImportMemWl, Renderer,
    RendererSuper, TextureFilter,
};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::utils::{Buffer, Physical, Rectangle, Size, Transform};
use smithay::wayland::compositor::SurfaceData;
use smithay::wayland::dmabuf::get_dmabuf;

use super::error::VkSmithayError;
use super::fence::VkFence;
use super::formats::mem_formats;
use super::frame::{VkBackdrop, VkFrame};
use super::frame_ops::FrameSpace;
use super::renderer::VkRenderer;
use super::scene::OutputScene;
use super::texture::{VkFramebuffer, VkTexture};
use crate::elements::color::ColorRenderer;
use crate::elements::effect::{EffectRenderer, SharedSceneKey, SnapshotKey, ThumbnailKey};
use crate::output::PresentRenderer;
use crate::output::capture::{CaptureEncode, CaptureView};

/// The renderer seen from one output: borrows the renderer and the output's scene.
#[derive(Debug)]
pub(crate) struct OutputRenderer<'a> {
    renderer: &'a mut VkRenderer,
    scene: &'a mut OutputScene,
}

impl<'a> OutputRenderer<'a> {
    /// The view of `renderer` for the output whose scene is `scene`.
    pub(super) fn new(renderer: &'a mut VkRenderer, scene: &'a mut OutputScene) -> Self {
        Self { renderer, scene }
    }
}

impl RendererSuper for OutputRenderer<'_> {
    type Error = VkSmithayError;
    type TextureId = VkTexture;
    type Framebuffer<'buffer> = VkFramebuffer<'buffer>;
    type Frame<'frame, 'buffer>
        = VkFrame<'frame, 'buffer>
    where
        'buffer: 'frame,
        Self: 'frame;
}

impl Renderer for OutputRenderer<'_> {
    fn context_id(&self) -> ContextId<VkTexture> {
        self.renderer.context_id()
    }

    fn downscale_filter(&mut self, filter: TextureFilter) -> Result<(), VkSmithayError> {
        self.renderer.filters_mut().downscale = filter;
        Ok(())
    }

    fn upscale_filter(&mut self, filter: TextureFilter) -> Result<(), VkSmithayError> {
        self.renderer.filters_mut().upscale = filter;
        Ok(())
    }

    fn set_debug_flags(&mut self, flags: DebugFlags) {
        self.renderer.set_debug_flags(flags);
    }

    fn debug_flags(&self) -> DebugFlags {
        self.renderer.debug_flags()
    }

    fn render<'frame, 'buffer>(
        &'frame mut self,
        framebuffer: &'frame mut VkFramebuffer<'buffer>,
        output_size: Size<i32, Physical>,
        dst_transform: Transform,
    ) -> Result<VkFrame<'frame, 'buffer>, VkSmithayError>
    where
        'buffer: 'frame,
    {
        let space = FrameSpace {
            output_size,
            render_transform: dst_transform,
        };
        self.renderer.frame(self.scene, framebuffer, space)
    }

    fn wait(&mut self, sync: &SyncPoint) -> Result<(), VkSmithayError> {
        self.renderer.wait(sync)
    }

    fn cleanup_texture_cache(&mut self) -> Result<(), VkSmithayError> {
        self.renderer.sweep_caches();
        Ok(())
    }

    fn invalidate_caches(&mut self) -> Result<(), VkSmithayError> {
        self.renderer.invalidate_caches();
        Ok(())
    }
}

impl Bind<Dmabuf> for OutputRenderer<'_> {
    fn bind<'b>(&mut self, target: &'b mut Dmabuf) -> Result<VkFramebuffer<'b>, VkSmithayError> {
        let buffer: &'b Dmabuf = target;
        let target = self.renderer.bind_target(buffer)?;
        Ok(VkFramebuffer::new(target, buffer))
    }

    fn supported_formats(&self) -> Option<FormatSet> {
        Some(self.renderer.render_formats())
    }
}

impl ImportMem for OutputRenderer<'_> {
    fn import_memory(
        &mut self,
        data: &[u8],
        format: Fourcc,
        size: Size<i32, Buffer>,
        flipped: bool,
    ) -> Result<VkTexture, VkSmithayError> {
        self.renderer.import_memory(data, format, size, flipped)
    }

    fn update_memory(
        &mut self,
        texture: &VkTexture,
        data: &[u8],
        region: Rectangle<i32, Buffer>,
    ) -> Result<(), VkSmithayError> {
        self.renderer.update_memory(texture, data, region)
    }

    fn mem_formats(&self) -> Box<dyn Iterator<Item = Fourcc>> {
        Box::new(mem_formats())
    }
}

impl ImportMemWl for OutputRenderer<'_> {
    fn import_shm_buffer(
        &mut self,
        buffer: &WlBuffer,
        surface: Option<&SurfaceData>,
        damage: &[Rectangle<i32, Buffer>],
    ) -> Result<VkTexture, VkSmithayError> {
        self.renderer.import_shm(buffer, surface, damage)
    }
}

impl ImportDma for OutputRenderer<'_> {
    fn dmabuf_formats(&self) -> FormatSet {
        self.renderer.dmabuf_formats()
    }

    fn import_dmabuf(
        &mut self,
        dmabuf: &Dmabuf,
        _damage: Option<&[Rectangle<i32, Buffer>]>,
    ) -> Result<VkTexture, VkSmithayError> {
        self.renderer.dmabuf_texture(dmabuf)
    }
}

impl ImportDmaWl for OutputRenderer<'_> {
    /// Also forgets `surface`'s persistent shm texture, whose damage tracking this import
    /// breaks (Smithay's damage is relative to the surface's last import of any kind).
    fn import_dma_buffer(
        &mut self,
        buffer: &WlBuffer,
        surface: Option<&SurfaceData>,
        damage: &[Rectangle<i32, Buffer>],
    ) -> Result<VkTexture, VkSmithayError> {
        if let Some(surface) = surface {
            self.renderer.surface_imported_as_dmabuf(surface);
        }
        let dmabuf = get_dmabuf(buffer).map_err(|_| VkSmithayError::NotADmabuf)?;
        self.import_dmabuf(dmabuf, Some(damage))
    }
}

impl PresentRenderer for OutputRenderer<'_> {
    fn completion_point(sync: &SyncPoint) -> Option<GpuPoint> {
        sync.get::<VkFence>().map(VkFence::point)
    }
}

/// The post-processing: the scene keeps it for the output's next frame.
impl crate::output::view::PostView for OutputRenderer<'_> {
    fn post_process(&mut self, warp: Option<koke_render::Warp>) {
        self.scene.post_process(warp);
    }
}

/// The users' draws: the renderer's latest frame's.
impl crate::output::view::UserDrawView for OutputRenderer<'_> {
    fn take_user_drawn(&mut self) -> Vec<koke_render::UserDrawKey> {
        self.renderer.take_user_drawn()
    }
}

/// Captures (ADR-010 decisions 2 and 3): the output's next frame carries them, or the
/// scene as it is is encoded into them.
impl CaptureView for OutputRenderer<'_> {
    type Error = VkSmithayError;

    fn show_cursor(&mut self, region: Option<Rectangle<i32, Physical>>) {
        self.scene.show_cursor(region);
    }

    fn ride(&mut self, captures: Vec<CaptureEncode>) {
        self.renderer.ride_captures(self.scene, captures);
    }

    fn capture_rest(&mut self) -> Result<Option<GpuPoint>, VkSmithayError> {
        self.renderer.capture_rest(self.scene)
    }

    fn abandon_rest(&mut self) {
        self.renderer.abandon_rest(self.scene);
    }
}

/// Textures in color (m5b-plan 4.2 step 5): the frame's own texture draw, its samples read
/// in the color.
impl ColorRenderer for OutputRenderer<'_> {
    fn draw_surface_color<'f, 'b>(
        frame: &mut VkFrame<'f, 'b>,
        texture: &VkTexture,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        src_transform: Transform,
        alpha: f32,
        color: TextureColor,
    ) -> Result<(), VkSmithayError>
    where
        'b: 'f,
    {
        frame.draw_texture(
            texture,
            src,
            dst,
            damage,
            opaque_regions,
            src_transform,
            alpha,
            color,
        )
    }
}

/// Framebuffer effects (M1b G3): the frame's own operations, whose backdrops are keys of the
/// output scene's backdrops.
impl EffectRenderer for OutputRenderer<'_> {
    type Backdrop = VkBackdrop;
    type Ops<'a, 'f, 'b>
        = &'a mut VkFrame<'f, 'b>
    where
        Self: 'f,
        'b: 'f,
        'f: 'a;

    fn effects<'a, 'f, 'b>(frame: &'a mut VkFrame<'f, 'b>) -> &'a mut VkFrame<'f, 'b>
    where
        'b: 'f,
    {
        frame
    }

    fn snapshot_texture(&self, key: SnapshotKey) -> Option<VkTexture> {
        self.renderer.snapshot_texture(key)
    }

    fn thumbnail_texture(&self, key: ThumbnailKey) -> Option<VkTexture> {
        self.renderer.thumbnail_texture(key)
    }

    fn shared_scene_texture(&self, key: SharedSceneKey) -> Option<VkTexture> {
        self.renderer.shared_scene_texture(key)
    }
}

/// Reads back framebuffers for tests; textures are not readable.
#[cfg(feature = "testkit")]
impl smithay::backend::renderer::ExportMem for OutputRenderer<'_> {
    type TextureMapping = super::texture::VkMapping;

    fn copy_framebuffer(
        &mut self,
        target: &VkFramebuffer<'_>,
        region: Rectangle<i32, Buffer>,
        format: Fourcc,
    ) -> Result<super::texture::VkMapping, VkSmithayError> {
        let dmabuf = target.dmabuf().ok_or(VkSmithayError::NotReadable)?;
        self.renderer.read_back(dmabuf, region, format)
    }

    fn copy_texture(
        &mut self,
        _texture: &VkTexture,
        _region: Rectangle<i32, Buffer>,
        _format: Fourcc,
    ) -> Result<super::texture::VkMapping, VkSmithayError> {
        Err(VkSmithayError::NotReadable)
    }

    fn can_read_texture(&mut self, _texture: &VkTexture) -> Result<bool, VkSmithayError> {
        Ok(false)
    }

    fn map_texture<'a>(
        &mut self,
        texture_mapping: &'a super::texture::VkMapping,
    ) -> Result<&'a [u8], VkSmithayError> {
        Ok(texture_mapping.bytes())
    }
}
