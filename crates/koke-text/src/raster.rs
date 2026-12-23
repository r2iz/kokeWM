// SPDX-License-Identifier: GPL-3.0-or-later
//! A shape rasterized at a scale: premultiplied RGBA8 of the run's box (ADR-031 decision 3:
//! `TextRaster { size_px, premultiplied RGBA8, baseline }`) or a shadow's mask of it, one
//! byte a pixel ([`crate::ShadowSpec`]), and its rows in bands for an upload of bounded bytes
//! (m6-plan 4.11; M6 P0 8.3).

use cosmic_text::{Buffer, FontSystem, SwashContent, SwashImage};
use koke_geom::Scale120;
use swash::scale::Source;

use crate::glyphs::GlyphImages;
use crate::shadow::ShadowSpec;
use crate::shape::{ShapeId, ShapeMetrics};

/// The largest side of one raster in physical px (m6-plan 4.11).
pub const MAX_RASTER_SIDE: u32 = 8192;
/// The most pixels of one raster (4 M: 16 MiB, or 4 MiB of a shadow's mask; m6-plan 4.11).
pub const MAX_RASTER_PIXELS: u32 = 4 << 20;
/// The bytes of a pixel of the glyphs' raster: premultiplied RGBA8.
const GLYPH_PIXEL_BYTES: usize = 4;
/// The bytes of a pixel of a shadow's mask: its alpha.
const MASK_PIXEL_BYTES: usize = 1;

/// How a shape is rasterized: the scale, the paint, and the box's offset right of the
/// physical pixel grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RasterSpec {
    /// The output's scale.
    pub scale: Scale120,
    /// What the raster paints of the run.
    pub paint: RasterPaint,
    /// The box's left edge right of the pixel grid, in quarters of a physical px (0..=3;
    /// larger values are taken modulo 4, and [`TextWorker::request`](crate::TextWorker::request)
    /// keys them so).
    pub subpixel_x: u8,
}

/// What a raster paints of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RasterPaint {
    /// The glyphs in this color: straight RGBA8 of the blend space's encoded values (the
    /// contract's `UiColor` as it is: m6-plan 3 の 35). A color glyph keeps its own colors
    /// and takes the alpha only.
    Color([u8; 4]),
    /// A shadow's mask of the glyphs (m8-plan 3.1): their coverage (a color glyph's alpha),
    /// cut at the box as the glyphs are, grown by the spread and blurred,
    /// [`TextRaster::pad_px`] around the box. Each pixel is one byte, the alpha of a white
    /// premultiplied pixel. The shadow's color, offsets and blend are the drawer's: no key
    /// holds them, so that one mask serves them all.
    Shadow(ShadowSpec),
}

impl RasterPaint {
    /// The bytes of a pixel of its raster.
    fn pixel_bytes(self) -> usize {
        match self {
            RasterPaint::Color(_) => GLYPH_PIXEL_BYTES,
            RasterPaint::Shadow(_) => MASK_PIXEL_BYTES,
        }
    }
}

/// Why [`Typesetter::raster`](crate::Typesetter::raster) made no raster.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RasterError {
    /// The shape is no longer in the cache: shape the run again.
    #[error("the shape is no longer cached")]
    NoShape,
    /// A shadow's mask past one raster's bounds ([`MAX_RASTER_SIDE`], [`MAX_RASTER_PIXELS`]),
    /// its size in physical px: it is not made (the run is not set narrower for it; its
    /// glyphs are rasterized as ever), and asking again makes none.
    #[error("a shadow's mask of {width}x{height} px is past one raster's bounds")]
    PastBounds {
        /// Its width.
        width: u32,
        /// Its height.
        height: u32,
    },
}

/// What a CPU raster is of: a shape and how it is rasterized (ADR-031 decision 19's
/// `RasterKey`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RasterKey {
    /// The shape.
    pub shape: ShapeId,
    /// How.
    pub spec: RasterSpec,
}

/// A run's box at a scale: premultiplied RGBA8, or a shadow's mask of one byte a pixel
/// ([`RasterPaint`]), row-major, [`Self::row_bytes`] a row, the top-left at the box's top-left
/// (plus the spec's subpixel offset) less [`Self::pad_px`] on each side. Ink outside the box
/// is cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextRaster {
    width: u32,
    height: u32,
    pixel_bytes: usize,
    baseline_px: u32,
    pad: u32,
    pixels: Vec<u8>,
}

/// Whole rows of a raster: `rows` rows from row `y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowBand<'a> {
    /// The first row.
    pub y: u32,
    /// How many rows.
    pub rows: u32,
    /// Their pixels.
    pub pixels: &'a [u8],
}

impl TextRaster {
    /// The size in physical px (width, height); both at least 1.
    pub fn size_px(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The baseline below the top in physical px.
    pub fn baseline_px(&self) -> u32 {
        self.baseline_px
    }

    /// The room around the run's box on each side in physical px: a shadow's mask's
    /// ([`ShadowSpec::pad_px`]), 0 for the glyphs. The box's top-left is this far right of
    /// and below the raster's.
    pub fn pad_px(&self) -> u32 {
        self.pad
    }

    /// The pixels.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// The bytes of one row.
    pub fn row_bytes(&self) -> usize {
        self.width as usize * self.pixel_bytes
    }

    /// The pixels' bytes.
    pub fn bytes(&self) -> usize {
        self.pixels.len()
    }

    /// The rows in bands of at most `max_bytes` (at least one row a band), top to bottom:
    /// an upload in chunks that span loops.
    pub fn row_bands(&self, max_bytes: usize) -> impl Iterator<Item = RowBand<'_>> {
        let row = self.row_bytes();
        let rows = (max_bytes / row).max(1);
        self.pixels
            .chunks(rows * row)
            .enumerate()
            .map(move |(i, pixels)| RowBand {
                y: (i * rows) as u32,
                rows: (pixels.len() / row) as u32,
                pixels,
            })
    }
}

/// The raster's size of `metrics` by `spec`, before the bounds: the box at the scale, one
/// px wider for a subpixel offset; at least 1×1.
pub(crate) fn size(metrics: &ShapeMetrics, spec: RasterSpec) -> (u32, u32) {
    let scale = spec.scale.as_f64();
    let width = (f64::from(metrics.width) * scale).ceil() as u32
        + u32::from(!spec.subpixel_x.is_multiple_of(4));
    let height = (f64::from(metrics.height) * scale).ceil() as u32;
    (width.max(1), height.clamp(1, MAX_RASTER_SIDE))
}

/// The room (logical px) to set the run within when `size` is past one raster's bounds.
pub(crate) fn room_within_bounds(
    metrics: &ShapeMetrics,
    spec: RasterSpec,
    (width, height): (u32, u32),
) -> Option<f32> {
    let widest = MAX_RASTER_SIDE.min(MAX_RASTER_PIXELS / height);
    if width <= widest {
        return None;
    }
    // Two px short of the bound: the subpixel column and the room's rounding to 1/64 px.
    let room = f64::from(widest.saturating_sub(2)) / spec.scale.as_f64();
    Some((room as f32).min(metrics.width))
}

/// The bytes a raster of `metrics` by `spec` takes, within one raster's bounds (what the
/// worker reserves before it rasterizes): none for a shadow's mask past them.
pub(crate) fn reserved_bytes(metrics: &ShapeMetrics, spec: RasterSpec) -> usize {
    let (width, height) = size(metrics, spec);
    let widest = MAX_RASTER_SIDE.min(MAX_RASTER_PIXELS / height);
    let boxed = (width.min(widest), height);
    let (width, height) = match spec.paint {
        RasterPaint::Color(_) => boxed,
        RasterPaint::Shadow(shadow) => {
            crate::shadow::mask_size(boxed, shadow.pad_px(spec.scale)).unwrap_or_default()
        }
    };
    width as usize * height as usize * spec.paint.pixel_bytes()
}

/// Whether a raster of `(width, height)` physical px is within one raster's bounds.
pub(crate) fn within_bounds((width, height): (u32, u32)) -> bool {
    width <= MAX_RASTER_SIDE
        && height <= MAX_RASTER_SIDE
        && u64::from(width) * u64::from(height) <= u64::from(MAX_RASTER_PIXELS)
}

/// Where a run's glyphs are composited (a [`TextRaster`]'s pixels, a shadow's coverage): a
/// box of physical px that takes premultiplied pixels over what it holds there.
pub(crate) trait Canvas {
    /// The box's size, physical px.
    fn size(&self) -> (u32, u32);

    /// `source` (premultiplied) over the pixel at `(x, y)` of the box.
    fn over(&mut self, x: u32, y: u32, source: [u8; 4]);
}

/// The baseline of `metrics` below the box's top at `scale`, physical px.
pub(crate) fn baseline_px(metrics: &ShapeMetrics, scale: Scale120) -> u32 {
    (f64::from(metrics.baseline) * scale.as_f64()).round() as u32
}

/// Rasterizes the glyphs of `buffer` (one line, laid out as `metrics` says) into a raster of
/// `size` in `color`.
pub(crate) fn rasterize(
    fonts: &mut FontSystem,
    images: &mut GlyphImages,
    buffer: &Buffer,
    metrics: &ShapeMetrics,
    spec: RasterSpec,
    color: [u8; 4],
    (width, height): (u32, u32),
) -> TextRaster {
    let mut raster = TextRaster {
        width,
        height,
        pixel_bytes: GLYPH_PIXEL_BYTES,
        baseline_px: baseline_px(metrics, spec.scale),
        pad: 0,
        pixels: vec![0u8; width as usize * height as usize * GLYPH_PIXEL_BYTES],
    };
    draw_glyphs(fonts, images, buffer, metrics, spec, color, &mut raster);
    raster
}

/// Composites the glyphs of `buffer` (one line, laid out as `metrics` says) onto `canvas`
/// at `spec`'s scale and subpixel offset, masks in `color`, color glyphs at its alpha. A
/// glyph whose advance, widened by an em on each side for its ink's overhang, misses the
/// box is not rendered.
pub(crate) fn draw_glyphs(
    fonts: &mut FontSystem,
    images: &mut GlyphImages,
    buffer: &Buffer,
    metrics: &ShapeMetrics,
    spec: RasterSpec,
    color: [u8; 4],
    canvas: &mut impl Canvas,
) {
    let scale = spec.scale.as_f64() as f32;
    let offset = (
        f32::from(spec.subpixel_x % 4) / 4.0,
        baseline_px(metrics, spec.scale) as f32,
    );
    let width = canvas.size().0;
    for glyph in buffer.layout_runs().flat_map(|run| run.glyphs) {
        let em = glyph.font_size * scale;
        let left = glyph.x.mul_add(scale, offset.0);
        let right = glyph.w.mul_add(scale, left);
        if right + em <= 0.0 || left - em >= width as f32 {
            continue;
        }
        let physical = glyph.physical(offset, scale);
        images.with_image(fonts, physical.cache_key, |image| {
            draw_image(canvas, image, (physical.x, physical.y), color);
        });
    }
}

/// Composites a glyph's image over `canvas` with its origin at `(x, y)` (physical px), a
/// mask in `color`, a color glyph at `color`'s alpha; what falls outside the box is cut.
fn draw_image(canvas: &mut impl Canvas, image: &SwashImage, (x, y): (i32, i32), color: [u8; 4]) {
    let placement = image.placement;
    let (width, height) = canvas.size();
    let x0 = x + placement.left;
    let y0 = y - placement.top;
    for gy in 0..placement.height as i32 {
        let y = y0 + gy;
        if y < 0 || y >= height as i32 {
            continue;
        }
        for gx in 0..placement.width as i32 {
            let x = x0 + gx;
            if x < 0 || x >= width as i32 {
                continue;
            }
            let i = (gy as usize) * placement.width as usize + gx as usize;
            let source = match image.content {
                SwashContent::Mask => coverage(image.data[i], color),
                SwashContent::Color => {
                    let p = &image.data[i * 4..i * 4 + 4];
                    color_pixel(image.source, [p[0], p[1], p[2], p[3]], color[3])
                }
                SwashContent::SubpixelMask => continue,
            };
            canvas.over(x as u32, y as u32, source);
        }
    }
}

impl Canvas for TextRaster {
    fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn over(&mut self, x: u32, y: u32, source: [u8; 4]) {
        let o = (y as usize * self.width as usize + x as usize) * 4;
        over(&mut self.pixels[o..o + 4], source);
    }
}

impl TextRaster {
    /// A shadow's mask: `alpha` (row-major, `width × height`), `pad` px around a run's box
    /// whose baseline is `baseline_px` below the raster's top.
    pub(crate) fn of_alpha(
        (width, height): (u32, u32),
        baseline_px: u32,
        pad: u32,
        alpha: &[u8],
    ) -> Self {
        Self {
            width,
            height,
            pixel_bytes: MASK_PIXEL_BYTES,
            baseline_px,
            pad,
            pixels: alpha.to_vec(),
        }
    }
}

/// A glyph's coverage in a straight color: premultiplied, `rgb × (coverage × α)` (the
/// coverage is no color, so it is not decoded: m6-plan 3 の 35).
pub(crate) fn coverage(coverage: u8, color: [u8; 4]) -> [u8; 4] {
    let a = mul255(u32::from(coverage), u32::from(color[3]));
    let [r, g, b] = [color[0], color[1], color[2]].map(|c| mul255(u32::from(c), a) as u8);
    [r, g, b, a as u8]
}

/// A color glyph's premultiplied pixel at the style's alpha: straight, times the alpha,
/// premultiplied again (`koke_color::alpha::convert`'s rule), which is the premultiplied
/// pixel times the alpha.
pub(crate) fn color_glyph(premultiplied: [u8; 4], alpha: u8) -> [u8; 4] {
    premultiplied.map(|c| mul255(u32::from(c), u32::from(alpha)) as u8)
}

/// A color glyph's pixel at the style's alpha, premultiplied, by where the image came from:
/// a color bitmap (CBDT, sbix: Noto Color Emoji) is its PNG's straight RGBA, a color outline
/// (COLR) swash's layers premultiplied.
pub(crate) fn color_pixel(source: Source, pixel: [u8; 4], alpha: u8) -> [u8; 4] {
    match source {
        Source::ColorBitmap(_) => {
            let [r, g, b, a] = pixel;
            coverage(a, [r, g, b, alpha])
        }
        _ => color_glyph(pixel, alpha),
    }
}

/// Premultiplied source over the destination.
fn over(destination: &mut [u8], source: [u8; 4]) {
    if source[3] == 0 {
        return;
    }
    let keep = 255 - u32::from(source[3]);
    for (d, s) in destination.iter_mut().zip(source) {
        *d = over_channel(*d, s, keep);
    }
}

/// One channel of a premultiplied source over the destination, `keep` the source's `255 − α`.
pub(crate) fn over_channel(destination: u8, source: u8, keep: u32) -> u8 {
    (u32::from(source) + mul255(u32::from(destination), keep)).min(255) as u8
}

/// `a × b / 255`, rounded.
fn mul255(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_premultiplies_a_straight_color() {
        assert_eq!(coverage(255, [255, 128, 0, 255]), [255, 128, 0, 255]);
        assert_eq!(coverage(255, [255, 128, 0, 128]), [128, 64, 0, 128]);
        assert_eq!(coverage(128, [255, 255, 255, 255]), [128, 128, 128, 128]);
        assert_eq!(coverage(0, [255, 255, 255, 255]), [0, 0, 0, 0]);
    }

    #[test]
    fn a_color_glyph_keeps_its_colors_and_takes_the_alpha() {
        assert_eq!(color_glyph([200, 100, 50, 200], 255), [200, 100, 50, 200]);
        assert_eq!(color_glyph([200, 100, 50, 200], 128), [100, 50, 25, 100]);
        assert_eq!(color_glyph([200, 100, 50, 200], 0), [0, 0, 0, 0]);
    }

    /// A color bitmap (CBDT, sbix: Noto Color Emoji) comes straight from its PNG; a color
    /// outline (COLR) comes premultiplied from swash's layers.
    #[test]
    fn a_color_bitmap_is_premultiplied_and_a_color_outline_kept() {
        use swash::scale::StrikeWith;
        let bitmap = Source::ColorBitmap(StrikeWith::BestFit);
        assert_eq!(
            color_pixel(bitmap, [200, 100, 50, 255], 255),
            [200, 100, 50, 255]
        );
        assert_eq!(
            color_pixel(bitmap, [200, 100, 50, 128], 255),
            [100, 50, 25, 128]
        );
        assert_eq!(
            color_pixel(bitmap, [200, 100, 50, 128], 128),
            [50, 25, 13, 64]
        );
        assert_eq!(color_pixel(bitmap, [200, 100, 50, 0], 255), [0, 0, 0, 0]);
        let outline = Source::ColorOutline(0);
        assert_eq!(
            color_pixel(outline, [100, 50, 25, 128], 255),
            [100, 50, 25, 128]
        );
        assert_eq!(
            color_pixel(outline, [100, 50, 25, 128], 128),
            [50, 25, 13, 64]
        );
    }

    #[test]
    fn premultiplied_sources_composite_over() {
        let mut d = [0, 0, 0, 0];
        over(&mut d, [128, 0, 0, 128]);
        assert_eq!(d, [128, 0, 0, 128]);
        over(&mut d, [0, 128, 0, 128]);
        assert_eq!(d, [64, 128, 0, 192]);
        over(&mut d, [0, 0, 255, 255]);
        assert_eq!(d, [0, 0, 255, 255]);
    }
}
