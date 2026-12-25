// SPDX-License-Identifier: GPL-3.0-or-later
//! Sampled textures: shm uploads, imported client dmabufs, and the renderer's offscreen
//! images (layers and snapshots).

use std::cell::Cell;
use std::rc::Rc;

use koke_geom::{Buffer, Size};
use koke_gpu::{ForeignImage, FormatTable, Fourcc, Image, ImageFormat, Input, SamplePath};

/// A sampled texture: a device-owned image or an imported dmabuf. Cheap to clone; clones
/// are the same texture.
#[derive(Clone, Debug)]
pub struct Texture(Rc<TextureInner>);

#[derive(Debug)]
struct TextureInner {
    source: Source,
    size: Size<i32, Buffer>,
    /// The size of the image draws sample: `size`, or an import's even extent.
    sampled: Size<i32, Buffer>,
    opaque: bool,
    /// Set once a submission the queue accepted filled its image ([`Texture::has_contents`]).
    filled: Rc<Cell<bool>>,
}

/// Marks a texture as holding its contents once the submission that fills it is accepted:
/// a pending upload holds one.
#[derive(Clone, Debug)]
pub(crate) struct FillMark(Rc<Cell<bool>>);

impl FillMark {
    /// The submission that fills the texture was accepted.
    pub(crate) fn filled(&self) {
        self.0.set(true);
    }
}

#[derive(Debug)]
enum Source {
    /// Filled from pixels (shm).
    Uploaded(Image),
    /// A client dmabuf.
    Imported(ForeignImage),
    /// An offscreen image of the renderer's pool (a layer or a snapshot): FP16, drawn by
    /// offscreen passes, sampled as premultiplied pixels.
    Offscreen(Image),
    /// The image of a scene ([`SceneBuffer::texture`](crate::SceneBuffer::texture)): FP16,
    /// drawn by the scene's frames, sampled as premultiplied pixels. Never the pool's.
    Scene(Image),
}

impl Texture {
    /// A texture of shm pixels of `format`, uploaded into `image`.
    pub(crate) fn uploaded(image: Image, format: ShmFormat, size: Size<i32, Buffer>) -> Self {
        Self(Rc::new(TextureInner {
            source: Source::Uploaded(image),
            size,
            sampled: size,
            opaque: format.is_opaque(),
            filled: Rc::new(Cell::new(false)),
        }))
    }

    /// A texture of an imported dmabuf of `size`.
    pub(crate) fn imported(image: ForeignImage, size: Size<i32, Buffer>) -> Self {
        let opaque = FormatTable::is_opaque(image.format());
        let (w, h) = image.extent();
        let sampled = match (i32::try_from(w), i32::try_from(h)) {
            (Ok(w), Ok(h)) => Size::new(w, h).unwrap_or(size),
            _ => size,
        };
        Self(Rc::new(TextureInner {
            source: Source::Imported(image),
            size,
            sampled,
            opaque,
            filled: Rc::new(Cell::new(true)),
        }))
    }

    /// An offscreen image of `size` from the renderer's pool.
    pub(crate) fn offscreen(image: Image, size: Size<i32, Buffer>) -> Self {
        Self(Rc::new(TextureInner {
            source: Source::Offscreen(image),
            size,
            sampled: size,
            opaque: false,
            filled: Rc::new(Cell::new(false)),
        }))
    }

    /// The image of a scene of `size`, which its frames draw.
    pub(crate) fn scene(image: Image, size: Size<i32, Buffer>) -> Self {
        Self(Rc::new(TextureInner {
            source: Source::Scene(image),
            size,
            sampled: size,
            opaque: false,
            filled: Rc::new(Cell::new(true)),
        }))
    }

    /// True for an offscreen image of the renderer's pool (a layer, a snapshot or a
    /// thumbnail; [`Renderer::lease_offscreen`](crate::Renderer::lease_offscreen)).
    pub fn is_offscreen(&self) -> bool {
        self.offscreen_image().is_some()
    }

    /// The levels of its mip chain: more than one for a thumbnail, whose draws fill them all
    /// ([`Renderer::draw_thumbnail`](crate::Renderer::draw_thumbnail)).
    pub fn mip_levels(&self) -> u32 {
        self.offscreen_image().map_or(1, Image::mip_levels)
    }

    /// The image of an offscreen texture; `None` for the textures of pixels and imports.
    pub(crate) fn offscreen_image(&self) -> Option<&Image> {
        match &self.0.source {
            Source::Offscreen(image) => Some(image),
            Source::Uploaded(_) | Source::Imported(_) | Source::Scene(_) => None,
        }
    }

    /// True once the texture holds contents a frame can sample: an imported dmabuf always (its
    /// client drew it); a texture of pixels once a submission the queue accepted recorded its
    /// first upload; an offscreen image once one recorded a draw of it, until it goes back to
    /// the pool. A snapshot copies only textures with contents (ADR-003's M4 addendum, 4:
    /// one without has no earlier pixels to keep).
    pub fn has_contents(&self) -> bool {
        self.0.filled.get()
    }

    /// The mark that tells the texture it holds its contents.
    pub(crate) fn fill_mark(&self) -> FillMark {
        FillMark(Rc::clone(&self.0.filled))
    }

    /// A submission the queue accepted drew the whole texture.
    pub(crate) fn mark_filled(&self) {
        self.0.filled.set(true);
    }

    /// The texture's pixels are undefined again (an offscreen image leased anew).
    pub(crate) fn forget_contents(&self) {
        self.0.filled.set(false);
    }

    /// True if no other clone of this texture exists.
    pub(crate) fn is_unshared(&self) -> bool {
        Rc::strong_count(&self.0) == 1
    }

    /// The size in buffer pixels.
    pub fn size(&self) -> Size<i32, Buffer> {
        self.0.size
    }

    /// The size in texels of the image that draws sample: [`size`](Self::size), but an
    /// imported 4:2:0 dmabuf of odd width or height is an image of even extent
    /// ([`ForeignImage::extent`]) whose top-left `size` is the picture
    /// ([`TextureDraw::within_picture`](crate::ops::TextureDraw::within_picture)). Texture
    /// coordinates are fractions of it.
    pub fn sampled_size(&self) -> Size<i32, Buffer> {
        self.0.sampled
    }

    /// True if the texture's alpha is ignored (X formats).
    pub fn opaque(&self) -> bool {
        self.0.opaque
    }

    /// True for an imported dmabuf whose pending writers the caller waits for
    /// ([`Renderer::import_awaited_texture`](crate::Renderer::import_awaited_texture));
    /// false for other imports, which frames wait for, for textures of pixels and for
    /// offscreen images.
    pub fn writers_awaited(&self) -> bool {
        match &self.0.source {
            Source::Uploaded(_) | Source::Offscreen(_) | Source::Scene(_) => false,
            Source::Imported(image) => image.writers_awaited(),
        }
    }

    /// The image that uploads write, or `None` for an imported dmabuf.
    pub(crate) fn upload_image(&self) -> Option<&Image> {
        match &self.0.source {
            Source::Uploaded(image) => Some(image),
            Source::Imported(_) | Source::Offscreen(_) | Source::Scene(_) => None,
        }
    }

    /// True for an imported YCbCr dmabuf (NV12, P010): drawn by
    /// [`DrawOp::TextureYuv`](crate::ops::DrawOp::TextureYuv) only, through a view of each
    /// of its color planes.
    pub fn is_ycbcr(&self) -> bool {
        match &self.0.source {
            Source::Imported(image) => matches!(
                FormatTable::sample_path(image.format()),
                Some(SamplePath::Planes(_))
            ),
            Source::Uploaded(_) | Source::Offscreen(_) | Source::Scene(_) => false,
        }
    }

    /// The texture as an input of a render pass: the whole of an RGB texture, or color plane
    /// `plane` of a YCbCr one (`None` for the whole of it, which koke-gpu refuses).
    pub(crate) fn input(&self, plane: Option<u32>) -> Input<'_> {
        match (&self.0.source, plane) {
            (Source::Uploaded(image) | Source::Offscreen(image) | Source::Scene(image), _) => {
                Input::Image(image)
            }
            (Source::Imported(image), None) => Input::Foreign(image),
            (Source::Imported(image), Some(plane)) => Input::Plane(image, plane),
        }
    }

    /// True if both handles are the same texture.
    pub(crate) fn same(&self, other: &Texture) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The pixel formats of shm textures.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShmFormat {
    /// `ARGB8888`.
    Argb8888,
    /// `XRGB8888`.
    Xrgb8888,
    /// `ABGR8888`.
    Abgr8888,
    /// `XBGR8888`.
    Xbgr8888,
}

impl ShmFormat {
    /// The DRM format of the same memory layout.
    pub(crate) fn fourcc(self) -> Fourcc {
        match self {
            ShmFormat::Argb8888 => Fourcc::ARGB8888,
            ShmFormat::Xrgb8888 => Fourcc::XRGB8888,
            ShmFormat::Abgr8888 => Fourcc::ABGR8888,
            ShmFormat::Xbgr8888 => Fourcc::XBGR8888,
        }
    }

    /// The image format that holds the pixels byte for byte.
    pub(crate) fn image_format(self) -> ImageFormat {
        match self {
            ShmFormat::Argb8888 | ShmFormat::Xrgb8888 => ImageFormat::Bgra8Unorm,
            ShmFormat::Abgr8888 | ShmFormat::Xbgr8888 => ImageFormat::Rgba8Unorm,
        }
    }

    /// True for the X formats, whose alpha byte is ignored.
    pub(crate) fn is_opaque(self) -> bool {
        FormatTable::is_opaque(self.fourcc())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [ShmFormat; 4] = [
        ShmFormat::Argb8888,
        ShmFormat::Xrgb8888,
        ShmFormat::Abgr8888,
        ShmFormat::Xbgr8888,
    ];

    #[test]
    fn x_formats_are_opaque() {
        let opaque: Vec<_> = ALL.into_iter().filter(|f| f.is_opaque()).collect();
        assert_eq!(opaque, [ShmFormat::Xrgb8888, ShmFormat::Xbgr8888]);
    }

    #[test]
    fn image_format_keeps_the_memory_order() {
        // DRM names channels from the most significant byte of a little-endian word:
        // ARGB8888 is B, G, R, A in memory.
        let formats = ALL.map(ShmFormat::image_format);
        assert_eq!(
            formats,
            [
                ImageFormat::Bgra8Unorm,
                ImageFormat::Bgra8Unorm,
                ImageFormat::Rgba8Unorm,
                ImageFormat::Rgba8Unorm
            ]
        );
    }
}
