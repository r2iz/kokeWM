// SPDX-License-Identifier: GPL-3.0-or-later
//! The persistent FP16 scene buffer of an output, the part of it that is stale, and the
//! imported buffer it is encoded into.

use koke_geom::{Framebuffer, Rect, Size};
use koke_gpu::{ForeignImage, Fourcc, Image, ImageFormat};

use crate::cursor::CursorTile;
use crate::encode::CursorDraw;
use crate::mask_images::MaskImages;
use crate::texture::Texture;

/// The persistent FP16 scene of one output (census category SceneBuffer), and the tile its
/// frames composite the cursor in, with the cursor's cover (CompositorTexture). The scene never
/// holds the cursor.
#[derive(Debug)]
pub struct SceneBuffer {
    image: Image,
    size: Size<i32, Framebuffer>,
    cursor: CursorTile,
    /// The cursor alone, for a frame that shows it in front of what it draws on its scanout.
    cover: CursorTile,
    /// The region of the scene whose cursor the tile holds: the cursor of the latest frame
    /// as it shows on the scene as it is (`None`: no cursor, or one the tile may not show).
    held: Option<Rect<i32, Framebuffer>>,
    /// A transparent 1×1 texture, once a user draw needed one (binding 1 of a user's shader).
    blank: Option<Texture>,
    /// The images its frames draw their glasses' masks in ([`MaskImages`]).
    masks: MaskImages<Texture>,
    /// The part that does not hold the latest frame ([`SceneBuffer::is_stale`]).
    stale: Region,
    /// Number of operations recorded in the previous frame, used to pre-allocate the next.
    last_ops_len: usize,
}

impl SceneBuffer {
    pub(crate) fn new(image: Image, size: Size<i32, Framebuffer>) -> Self {
        Self {
            image,
            size,
            cursor: CursorTile::default(),
            cover: CursorTile::default(),
            held: None,
            blank: None,
            masks: MaskImages::default(),
            stale: Region::default(),
            last_ops_len: 0,
        }
    }

    pub(crate) fn last_ops_len(&self) -> usize {
        self.last_ops_len
    }

    pub(crate) fn set_last_ops_len(&mut self, len: usize) {
        self.last_ops_len = len;
    }

    /// Whether part of the scene does not hold the latest frame: frames went to their
    /// targets in a single pass ([`FrameRecorder::allow_single_pass`]) and no frame has drawn
    /// that part in the scene since. A frame that reads it (a capture, a blur, a cursor, a
    /// post-processing), and [`Renderer::encode_scene`], are then refused; a frame that draws
    /// the whole scene and may not go in a single pass leaves none stale.
    ///
    /// [`FrameRecorder::allow_single_pass`]: crate::FrameRecorder::allow_single_pass
    /// [`Renderer::encode_scene`]: crate::Renderer::encode_scene
    pub fn is_stale(&self) -> bool {
        !self.stale.is_empty()
    }

    /// The stale part ([`SceneBuffer::is_stale`]): it may hold more than that, never less.
    pub(crate) fn stale(&self) -> &Region {
        &self.stale
    }

    /// A frame was submitted that left `stale` of the scene stale.
    pub(crate) fn set_stale(&mut self, stale: Region) {
        self.stale = stale.bounded();
    }

    /// Its transparent 1×1 texture, if a frame made one.
    pub(crate) fn blank(&self) -> Option<&Texture> {
        self.blank.as_ref()
    }

    /// Keeps `blank` as its transparent 1×1 texture.
    pub(crate) fn set_blank(&mut self, blank: Texture) {
        self.blank = Some(blank);
    }

    /// The images its frames draw their glasses' masks in.
    pub(crate) fn mask_images(&mut self) -> &mut MaskImages<Texture> {
        &mut self.masks
    }

    /// The size in pixels.
    pub fn size(&self) -> Size<i32, Framebuffer> {
        self.size
    }

    pub(crate) fn image(&self) -> &Image {
        &self.image
    }

    /// The scene as a texture the frames of other scenes draw: what the frames submitted
    /// before theirs left in it (without the cursor, which is never in the scene). It keeps
    /// the scene's image alive. The frames of a scene drawn so may not go in a single pass
    /// ([`FrameRecorder::allow_single_pass`]), which would leave it stale.
    ///
    /// [`FrameRecorder::allow_single_pass`]: crate::FrameRecorder::allow_single_pass
    pub fn texture(&self) -> Texture {
        let size = Size::new(self.size.w(), self.size.h()).expect("a scene's size is valid");
        Texture::scene(self.image.clone(), size)
    }

    pub(crate) fn cursor_tile(&self) -> &CursorTile {
        &self.cursor
    }

    pub(crate) fn cursor_tile_mut(&mut self) -> &mut CursorTile {
        &mut self.cursor
    }

    pub(crate) fn cursor_cover(&self) -> &CursorTile {
        &self.cover
    }

    pub(crate) fn cursor_cover_mut(&mut self) -> &mut CursorTile {
        &mut self.cover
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

/// A part of a scene, as rectangles that may overlap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Region(Vec<Rect<i32, Framebuffer>>);

impl Region {
    /// The rectangles a region keeps from one frame to the next ([`Region::bounded`]).
    const KEPT: usize = 16;

    /// The region of `rects`.
    pub(crate) fn of(rects: impl IntoIterator<Item = Rect<i32, Framebuffer>>) -> Self {
        let mut region = Self::default();
        for r in rects {
            region.add(r);
        }
        region
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether a pixel of `r` is in the region.
    pub(crate) fn meets(&self, r: &Rect<i32, Framebuffer>) -> bool {
        self.0.iter().any(|own| own.intersects(r))
    }

    /// Adds the pixels of `r`.
    pub(crate) fn add(&mut self, r: Rect<i32, Framebuffer>) {
        let holds = |a: &Rect<i32, Framebuffer>, b: &Rect<i32, Framebuffer>| {
            a.left() <= b.left()
                && a.top() <= b.top()
                && a.right() >= b.right()
                && a.bottom() >= b.bottom()
        };
        if r.is_empty() || self.0.iter().any(|own| holds(own, &r)) {
            return;
        }
        self.0.retain(|own| !holds(&r, own));
        self.0.push(r);
    }

    /// Takes the pixels of `r` out.
    pub(crate) fn remove(&mut self, r: &Rect<i32, Framebuffer>) {
        if self.meets(r) {
            self.0 = self.0.iter().flat_map(|own| own.subtract(r)).collect();
        }
    }

    /// The region, or the rectangle around it where it has more than [`Region::KEPT`]
    /// rectangles.
    fn bounded(self) -> Self {
        if self.0.len() <= Self::KEPT {
            return self;
        }
        let around = self.0.into_iter().reduce(|a, b| {
            Rect::from_edges(
                a.left().min(b.left()),
                a.top().min(b.top()),
                a.right().max(b.right()),
                a.bottom().max(b.bottom()),
            )
            .expect("the rectangle around two rectangles")
        });
        Self(around.into_iter().collect())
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

    /// Its place in [`EncodeFormat::ALL`].
    pub(crate) fn index(self) -> usize {
        self as usize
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

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    /// The pixels of a 40x40 scene in `region`.
    fn pixels(region: &Region) -> Vec<(i32, i32)> {
        (0..40 * 40)
            .map(|i| (i % 40, i / 40))
            .filter(|&(x, y)| region.meets(&rect(x, y, x + 1, y + 1)))
            .collect()
    }

    #[test]
    fn a_region_is_what_was_added_less_what_was_taken_out() {
        let mut region = Region::of([rect(0, 0, 10, 10), rect(5, 5, 20, 20)]);
        region.remove(&rect(8, 0, 12, 40));
        let want: Vec<_> = (0..40 * 40)
            .map(|i| (i % 40, i / 40))
            .filter(|&(x, y)| {
                ((x < 10 && y < 10) || ((5..20).contains(&x) && (5..20).contains(&y)))
                    && !(8..12).contains(&x)
            })
            .collect();
        assert_eq!(pixels(&region), want);
        assert!(!region.meets(&rect(8, 0, 12, 40)));
        assert!(
            !region.meets(&rect(20, 20, 30, 30)),
            "it only touches there"
        );
        region.remove(&rect(0, 0, 40, 40));
        assert!(region.is_empty());
    }

    /// The same rectangle, or one inside it, added again (a window that animates) does not
    /// grow the region, and an empty one adds nothing.
    #[test]
    fn a_region_keeps_no_rectangle_inside_another() {
        let mut region = Region::of([rect(2, 2, 4, 4), rect(3, 3, 3, 9)]);
        for _ in 0..100 {
            region.add(rect(0, 0, 10, 10));
            region.add(rect(1, 1, 5, 5));
        }
        assert_eq!(region, Region(vec![rect(0, 0, 10, 10)]));
    }

    /// A region of too many rectangles becomes the rectangle around them: more than it was,
    /// never less.
    #[test]
    fn a_bounded_region_never_loses_a_pixel() {
        let squares = |n: i32| Region::of((0..n).map(|i| rect(2 * i, 2 * i, 2 * i + 1, 2 * i + 1)));
        let few = squares(Region::KEPT as i32);
        assert_eq!(few.clone().bounded(), few);
        let many = squares(Region::KEPT as i32 + 1);
        let around = 2 * Region::KEPT as i32 + 1;
        assert_eq!(many.bounded(), Region(vec![rect(0, 0, around, around)]));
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
