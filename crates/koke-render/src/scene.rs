// SPDX-License-Identifier: GPL-3.0-or-later
//! The persistent FP16 scene buffer of an output, and the imported buffer it is encoded into.

use koke_geom::{Framebuffer, Rect, Size};
use koke_gpu::{ForeignImage, Fourcc, Image, ImageFormat};

use crate::cursor::CursorTile;
use crate::encode::CursorDraw;
use crate::texture::Texture;

/// The persistent FP16 scene of one output (census category SceneBuffer), and the tile its
/// frames composite the cursor in (CompositorTexture). The scene never holds the cursor.
#[derive(Debug)]
pub struct SceneBuffer {
    image: Image,
    size: Size<i32, Framebuffer>,
    cursor: CursorTile,
    /// The region of the scene whose cursor the tile holds: the cursor of the latest frame
    /// as it shows on the scene as it is (`None`: no cursor, or one the tile may not show).
    held: Option<Rect<i32, Framebuffer>>,
    /// A transparent 1×1 texture, once a user draw needed one (binding 1 of a user's shader).
    blank: Option<Texture>,
}

impl SceneBuffer {
    pub(crate) fn new(image: Image, size: Size<i32, Framebuffer>) -> Self {
        Self {
            image,
            size,
            cursor: CursorTile::default(),
            held: None,
            blank: None,
        }
    }

    /// Its transparent 1×1 texture, if a frame made one.
    pub(crate) fn blank(&self) -> Option<&Texture> {
        self.blank.as_ref()
    }

    /// Keeps `blank` as its transparent 1×1 texture.
    pub(crate) fn set_blank(&mut self, blank: Texture) {
        self.blank = Some(blank);
    }

    /// The size in pixels.
    pub fn size(&self) -> Size<i32, Framebuffer> {
        self.size
    }

    pub(crate) fn image(&self) -> &Image {
        &self.image
    }

    pub(crate) fn cursor_tile(&self) -> &CursorTile {
        &self.cursor
    }

    pub(crate) fn cursor_tile_mut(&mut self) -> &mut CursorTile {
        &mut self.cursor
    }

    /// The cursor the scene's tile holds, as the latest frame drew it over the scene as it
    /// is, for an encode without a frame ([`Renderer::encode_scene`]); `None` without one.
    ///
    /// Every frame keeps it: a frame composites its cursor again wherever an encode reads
    /// the tile, and Smithay's damage makes a frame encode the cursor's region whenever the
    /// cursor or the scene under it changed.
    ///
    /// [`Renderer::encode_scene`]: crate::Renderer::encode_scene
    pub fn cursor(&self) -> Option<CursorDraw> {
        self.held.map(CursorDraw::new)
    }

    pub(crate) fn held_cursor(&self) -> Option<Rect<i32, Framebuffer>> {
        self.held
    }

    /// A frame was submitted that shows its cursor over `recorded` (drawn or only shown;
    /// `None`: no cursor; `Some(None)`: one outside the scene) and composited it in the tile
    /// over `drawn` (`None`: no cursor pass ran). A cursor shown where the tile holds it
    /// stays held: nothing under it changed.
    pub(crate) fn cursor_shown(
        &mut self,
        recorded: Option<Option<Rect<i32, Framebuffer>>>,
        drawn: Option<Rect<i32, Framebuffer>>,
    ) {
        self.held = match (recorded.flatten(), drawn) {
            (_, Some(drawn)) => Some(drawn),
            // The cursor did not change (its region was not encoded): the tile still holds it.
            (Some(region), None) if self.held == Some(region) => Some(region),
            _ => None,
        };
    }
}

/// An imported buffer (scanout or host buffer) that frames are encoded into. Cheap to clone.
#[derive(Clone, Debug)]
pub struct RenderTarget {
    image: ForeignImage,
    size: Size<i32, Framebuffer>,
    encode_format: EncodeFormat,
}

impl RenderTarget {
    /// `image`, of `size`, if its format is one the encode pipelines can write.
    pub(crate) fn new(image: ForeignImage, size: Size<i32, Framebuffer>) -> Option<Self> {
        let encode_format = EncodeFormat::of(image.format())?;
        Some(Self {
            image,
            size,
            encode_format,
        })
    }

    /// The size in pixels.
    pub fn size(&self) -> Size<i32, Framebuffer> {
        self.size
    }

    /// The pixel format.
    pub fn format(&self) -> Fourcc {
        self.image.format()
    }

    pub(crate) fn image(&self) -> &ForeignImage {
        &self.image
    }

    /// The format of the encode pipeline that writes this target.
    pub(crate) fn encode_format(&self) -> EncodeFormat {
        self.encode_format
    }
}

/// The layout an encode writes: the memory layout of a target's DRM format. The X formats
/// share the layout of the A formats.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum EncodeFormat {
    /// `B8G8R8A8_UNORM`: ARGB8888 and XRGB8888.
    Bgra8,
    /// `R8G8B8A8_UNORM`: ABGR8888 and XBGR8888.
    Rgba8,
    /// `A2R10G10B10_UNORM_PACK32`: ARGB2101010 and XRGB2101010.
    A2r10g10b10,
    /// `A2B10G10R10_UNORM_PACK32`: ABGR2101010 and XBGR2101010.
    A2b10g10r10,
}

impl EncodeFormat {
    /// Every layout.
    pub(crate) const ALL: [Self; 4] = [
        Self::Bgra8,
        Self::Rgba8,
        Self::A2r10g10b10,
        Self::A2b10g10r10,
    ];

    /// The layout of `f`, or `None` if the renderer cannot encode into `f`.
    pub(crate) fn of(f: Fourcc) -> Option<Self> {
        match f {
            Fourcc::ARGB8888 | Fourcc::XRGB8888 => Some(Self::Bgra8),
            Fourcc::ABGR8888 | Fourcc::XBGR8888 => Some(Self::Rgba8),
            Fourcc::ARGB2101010 | Fourcc::XRGB2101010 => Some(Self::A2r10g10b10),
            Fourcc::ABGR2101010 | Fourcc::XBGR2101010 => Some(Self::A2b10g10r10),
            _ => None,
        }
    }

    /// The bits of each color component.
    pub(crate) fn color_bits(self) -> u32 {
        match self {
            Self::Bgra8 | Self::Rgba8 => 8,
            Self::A2r10g10b10 | Self::A2b10g10r10 => 10,
        }
    }

    /// The image format of the layout's encode pipeline.
    pub(crate) fn image_format(self) -> ImageFormat {
        match self {
            Self::Bgra8 => ImageFormat::Bgra8Unorm,
            Self::Rgba8 => ImageFormat::Rgba8Unorm,
            Self::A2r10g10b10 => ImageFormat::A2r10g10b10Unorm,
            Self::A2b10g10r10 => ImageFormat::A2b10g10r10Unorm,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_format_keeps_the_memory_order() {
        let formats = [
            Fourcc::ARGB8888,
            Fourcc::XRGB8888,
            Fourcc::ABGR8888,
            Fourcc::XBGR8888,
            Fourcc::ARGB2101010,
            Fourcc::XRGB2101010,
            Fourcc::ABGR2101010,
            Fourcc::XBGR2101010,
            Fourcc(u32::from_le_bytes(*b"NV12")),
        ]
        .map(EncodeFormat::of);
        use EncodeFormat::*;
        assert_eq!(
            formats,
            [
                Some(Bgra8),
                Some(Bgra8),
                Some(Rgba8),
                Some(Rgba8),
                Some(A2r10g10b10),
                Some(A2r10g10b10),
                Some(A2b10g10r10),
                Some(A2b10g10r10),
                None
            ]
        );
    }

    #[test]
    fn color_bits_follow_the_layout() {
        use EncodeFormat::*;
        let bits = [Bgra8, Rgba8, A2r10g10b10, A2b10g10r10].map(EncodeFormat::color_bits);
        assert_eq!(bits, [8, 8, 10, 10]);
    }

    #[test]
    fn every_layout_has_an_encode_pipeline_of_its_format() {
        use EncodeFormat::*;
        let formats = [Bgra8, Rgba8, A2r10g10b10, A2b10g10r10].map(EncodeFormat::image_format);
        assert_eq!(
            formats,
            [
                ImageFormat::Bgra8Unorm,
                ImageFormat::Rgba8Unorm,
                ImageFormat::A2r10g10b10Unorm,
                ImageFormat::A2b10g10r10Unorm,
            ]
        );
    }
}
