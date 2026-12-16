// SPDX-License-Identifier: GPL-3.0-or-later
//! The texture and framebuffer types of the adapter.

use std::rc::Rc;

use koke_render::RenderTarget;
use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::Texture;
use smithay::utils::{Buffer, Size};

use super::formats::fourcc_from_gpu;
use super::frame_ops::TextureInfo;
use super::texture_table::TextureHandle;

/// A texture of the adapter as Smithay holds it: a handle of its renderer's
/// [`TextureTable`](super::texture_table::TextureTable), with the facts a draw needs: its
/// size, its format and whether its rows are stored bottom-up.
///
/// Holds no GPU object: the table owns the koke-render texture, and frames resolve the
/// handle through it. So the copies that Smithay's per-surface maps and the element caches
/// keep do not keep the device alive, and a handle of an earlier renderer (after a device
/// loss, ADR-021) resolves to nothing in a later one. Holds no `Dmabuf` either: an imported
/// dmabuf is kept by the GPU import only (a dup of its fd), so a cached texture never keeps
/// a client buffer alive.
///
/// `!Send` (`Rc`, like koke-render's textures, ADR-014). So Smithay's `MemoryRenderBuffer`,
/// which requires a `Send` texture, cannot be used with this renderer: memory overlays and
/// the software cursor are drawn as texture elements instead (`OutputElement`, M1b).
#[derive(Debug, Clone)]
pub(crate) struct VkTexture {
    handle: Rc<TextureHandle>,
    size: Size<i32, Buffer>,
    format: Fourcc,
    y_invert: bool,
    /// It has a mip chain that its draws fill (a thumbnail).
    mip_chain: bool,
    /// The size of the image its draws sample: `size`, or a 4:2:0 import's even extent
    /// (koke-render's `Texture::sampled_size`).
    image: Size<i32, Buffer>,
    /// The stand-in of a client dmabuf the renderer cannot draw: drawn as opaque black.
    blank: bool,
}

impl VkTexture {
    /// The texture of `handle`, of `size`, whose pixels have `format` and whose rows are
    /// stored bottom-up if `y_invert`.
    pub(super) fn new(
        handle: Rc<TextureHandle>,
        size: Size<i32, Buffer>,
        format: Fourcc,
        y_invert: bool,
    ) -> Self {
        Self {
            handle,
            size,
            format,
            y_invert,
            mip_chain: false,
            image: size,
            blank: false,
        }
    }

    /// The same texture, whose draws sample an image of `image` texels whose top-left
    /// `size` is the picture.
    pub(super) fn with_image(self, image: Size<i32, Buffer>) -> Self {
        Self { image, ..self }
    }

    /// The same texture as the stand-in of a client dmabuf the renderer cannot draw
    /// (`VkRenderer::dmabuf_texture`): frames draw it as opaque black, whatever the color of
    /// its surface.
    pub(super) fn into_blank(self) -> Self {
        Self {
            blank: true,
            ..self
        }
    }

    /// True for the stand-in of a client dmabuf the renderer cannot draw.
    pub(crate) fn is_blank(&self) -> bool {
        self.blank
    }

    /// The same texture, with a mip chain if `mip_chain`.
    pub(super) fn with_mip_chain(self, mip_chain: bool) -> Self {
        Self { mip_chain, ..self }
    }

    /// The handle that the issuing table resolves.
    pub(super) fn handle(&self) -> &Rc<TextureHandle> {
        &self.handle
    }

    /// What a texture draw of `frame_ops` needs to know about this texture.
    pub(crate) fn info(&self) -> TextureInfo {
        TextureInfo::new(self.size, Some(self.format), self.y_invert)
            .with_mip_chain(self.mip_chain)
            .with_image(self.image)
    }
}

impl Texture for VkTexture {
    fn width(&self) -> u32 {
        self.size.w.unsigned_abs()
    }

    fn height(&self) -> u32 {
        self.size.h.unsigned_abs()
    }

    fn format(&self) -> Option<Fourcc> {
        Some(self.format)
    }
}

/// What a frame encodes into: a bound dmabuf (the cached render target, for as long as the
/// dmabuf is borrowed), or nothing for an offscreen scene, whose frames encode into their
/// captures only (a window's capture; ADR-010 decision 5).
#[derive(Debug)]
pub(crate) struct VkFramebuffer<'buffer> {
    target: Option<RenderTarget>,
    size: koke_geom::Size<i32, koke_geom::Framebuffer>,
    #[cfg_attr(
        not(feature = "testkit"),
        expect(
            dead_code,
            reason = "read back by ExportMem, which only the testkit has"
        )
    )]
    buffer: Option<&'buffer Dmabuf>,
}

impl<'buffer> VkFramebuffer<'buffer> {
    /// `target`, the import of `buffer`.
    pub(crate) fn new(target: RenderTarget, buffer: &'buffer Dmabuf) -> Self {
        Self {
            size: target.size(),
            target: Some(target),
            buffer: Some(buffer),
        }
    }

    /// The framebuffer of an offscreen scene of `size`: its frames encode into their
    /// captures only.
    pub(crate) fn offscreen(size: koke_geom::Size<i32, koke_geom::Framebuffer>) -> Self {
        Self {
            target: None,
            size,
            buffer: None,
        }
    }

    /// The render target that frames encode into; `None` offscreen.
    pub(crate) fn target(&self) -> Option<&RenderTarget> {
        self.target.as_ref()
    }

    /// The size in pixels.
    pub(crate) fn size(&self) -> koke_geom::Size<i32, koke_geom::Framebuffer> {
        self.size
    }

    /// The bound dmabuf; `None` offscreen.
    #[cfg(feature = "testkit")]
    pub(crate) fn dmabuf(&self) -> Option<&'buffer Dmabuf> {
        self.buffer
    }
}

impl Texture for VkFramebuffer<'_> {
    fn width(&self) -> u32 {
        self.size.w().unsigned_abs()
    }

    fn height(&self) -> u32 {
        self.size.h().unsigned_abs()
    }

    fn format(&self) -> Option<Fourcc> {
        self.target
            .as_ref()
            .and_then(|target| fourcc_from_gpu(target.format()))
    }
}

/// Pixels read back from a framebuffer (`ExportMem`, testkit only): rows of `size.w`
/// pixels of `format`, top row first.
#[cfg(feature = "testkit")]
#[derive(Debug)]
pub(crate) struct VkMapping {
    size: smithay::utils::Size<i32, smithay::utils::Buffer>,
    format: Fourcc,
    bytes: Vec<u8>,
}

#[cfg(feature = "testkit")]
impl VkMapping {
    /// `bytes`, tightly packed rows of `size.w` pixels of `format`.
    pub(crate) fn new(
        size: smithay::utils::Size<i32, smithay::utils::Buffer>,
        format: Fourcc,
        bytes: Vec<u8>,
    ) -> Self {
        Self {
            size,
            format,
            bytes,
        }
    }

    /// The pixels.
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[cfg(feature = "testkit")]
impl Texture for VkMapping {
    fn width(&self) -> u32 {
        self.size.w.unsigned_abs()
    }

    fn height(&self) -> u32 {
        self.size.h.unsigned_abs()
    }

    fn format(&self) -> Option<Fourcc> {
        Some(self.format)
    }
}

#[cfg(feature = "testkit")]
impl smithay::backend::renderer::TextureMapping for VkMapping {
    fn flipped(&self) -> bool {
        false
    }
}
