// SPDX-License-Identifier: GPL-3.0-or-later
//! The one path of the UI's colors and alphas (m6-plan 3 の 35, ADR-031 decision 22): what a
//! decoration's colors become where they are drawn.
//!
//! | Input | Rule |
//! |---|---|
//! | a contract color (`koke_ui::Color`, RGBA8, straight alpha) | the blend space's encoded values as they are: SDR, 1.0 is the reference white, no transfer function is applied (design 6.6, ADR-004) |
//! | a fill, a border, a shadow, an icon | premultiplied in the blend space: `rgb × (α × opacity)`, then the tint, premultiplied (`rgb × α`), multiplies every channel |
//! | a text | its raster is made by the text worker with [`raster_color`], the color opaque (coverage there; a color glyph keeps its colors); the color's α ([`text_alpha`]), the opacity and the tint multiply the premultiplied raster when it is drawn ([`texture_tint`]), which is the raster made at α but where two glyphs' images overlap (there the run is drawn at α as one layer, a little lighter than glyphs laid one over another at α) (J-4798: a color whose α springs draws one raster) |
//! | a declared image (premultiplied SDR pixels) | drawn as it is, multiplied like a text's raster |
//! | an HDR output | the same values: the output's encode maps the blend space; the UI has no brightness of its own |
//!
//! A text's raster and an image are multiplied by [`texture_tint`] on the GPU, so that a
//! raster does not change while its opacity, its tint or its color's α moves. For a texel `p` (premultiplied)
//! under a white tint that gives `p × α_draw` per channel, which is what making it straight, multiplying its
//! alpha and premultiplying again gives ([`koke_color::alpha::convert`]'s rule) for any
//! texel whose alpha is not 0.

pub(crate) mod captures;
pub(crate) mod cards;
pub(crate) mod decorations;
pub(crate) mod fills;
pub(crate) mod frames;
pub(crate) mod images;
pub(crate) mod scene;
pub(crate) mod shots;
#[cfg(all(test, feature = "testkit"))]
pub(crate) mod testing;
pub(crate) mod window_icons;

use koke_ui::Color;
use smithay::backend::renderer::Color32F;

/// `color` premultiplied in the blend space at `opacity`, then multiplied by `tint`
/// premultiplied, channel by channel: what a shape (a fill, a border, a shadow, an icon's
/// strokes) is drawn with, a texel of `color` drawn with [`texture_tint`]. An opacity outside
/// `0..=1` (or not a number) is clamped (not a number: 0).
pub(crate) fn premultiplied(color: Color, opacity: f32, tint: Color) -> Color32F {
    let [r, g, b, a] = unit(color);
    let alpha = a * clamped(opacity);
    let [tr, tg, tb, ta] = texture_tint(1.0, tint);
    Color32F::new(r * alpha * tr, g * alpha * tg, b * alpha * tb, alpha * ta)
}

/// What a premultiplied texture (a text's raster, a declared image) is multiplied by,
/// channel by channel, to be drawn at `opacity` under `tint`: the tint premultiplied at the
/// opacity (`rgb × α × opacity`, `α × opacity`), so that a premultiplied texel stays
/// premultiplied (CP-M6-3 G3-1).
pub(crate) fn texture_tint(opacity: f32, tint: Color) -> [f32; 4] {
    let [r, g, b, a] = unit(tint);
    let alpha = a * clamped(opacity);
    [r * alpha, g * alpha, b * alpha, alpha]
}

/// A text's color as the text worker takes it (`koke_text::RasterPaint::Color`): the blend
/// space's straight RGB8, which is the contract's value as it is, opaque; its α multiplies
/// the raster when it is drawn ([`text_alpha`]).
pub(crate) fn raster_color(color: Color) -> [u8; 4] {
    let [r, g, b, _] = color.rgba();
    [r, g, b, u8::MAX]
}

/// The α of a text's color, which multiplies its raster (of the color opaque:
/// [`raster_color`]) with the opacity when it is drawn.
pub(crate) fn text_alpha(color: Color) -> f32 {
    f32::from(color.rgba()[3]) / 255.0
}

/// The channels of `color` in `0..=1`.
fn unit(color: Color) -> [f32; 4] {
    color.rgba().map(|c| f32::from(c) / 255.0)
}

fn clamped(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}

#[cfg(test)]
mod tests;
