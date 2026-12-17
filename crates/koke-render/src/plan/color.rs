// SPDX-License-Identifier: GPL-3.0-or-later
//! The push constants of the color decode and the adaptation (ADR-029 decision 24,
//! m5b-tables 4.5.6.1, frozen at CP-M5b-0 and widened at CP-M5b-1): the 96-byte decode block
//! of `texture_color.frag` (from byte 64, 160 bytes in all) and `plane_color.frag` (from
//! byte 160, 256 bytes), and the 16-byte block of the adaptation alone of
//! `crossfade_adapt.frag` (from byte 192, 208 bytes), `mesh_adapt.frag` (from byte 240, 256
//! bytes) and the tone-mapped capture's encode. The shaders read them through
//! `decode.glsl` and `tonemap.glsl`; koke-color's `SurfaceDecode::apply` and
//! `OutputAdapt::apply` are their CPU reference.

use std::num::NonZeroU32;

use koke_color::ycbcr::{CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use koke_color::{AdaptKind, AlphaMode, BlendSpace, OutputAdapt, TargetGamut, YcbcrDecode};
use koke_geom::{Buffer, Size};

use crate::ops::TextureColor;

/// The block of the decode (96 bytes), `B` being its first byte:
///
/// | offset | type | contents |
/// |---|---|---|
/// | `B+0`, `B+16`, `B+32` | `vec4` | the rows of the matrix from the description's linear primaries to linear BT.709 (Bradford included) in `xyz`, the transfer function's `p0`, `p1`, `p2` in `w` |
/// | `B+48` | `ivec4` | the transfer function ([`koke_color::Tf::index`]), α's form, the YUV table's row, the adaptation's flags |
/// | `B+64` | `vec4` | the scale `s`, the limit `Lt`, the knee `k`, the decode's range: the blend space's ±65504 as linear light, which a decode's light is clamped to before the adaptation (0 for a layer's identity: its values are the blend space's; CP-M5b-3 J1-4) |
/// | `B+80` | `vec4` | the chroma texture coordinates of the luma ones: horizontal and vertical scale, horizontal and vertical offset |
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct DecodePush {
    pub(crate) rows: [[f32; 4]; 3],
    pub(crate) tf: i32,
    pub(crate) alpha: i32,
    pub(crate) yuv: i32,
    pub(crate) flags: i32,
    pub(crate) levels: [f32; 4],
    pub(crate) chroma: [f32; 4],
}

/// The block of the adaptation alone (16 bytes): the limit `Lt` and the knee `k` (`vec2`),
/// the flags (`uint`), and a word of 0.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct AdaptPush {
    pub(crate) limit: f32,
    pub(crate) knee: f32,
    pub(crate) flags: u32,
}

/// The adaptation's flags (m5b-tables 4.5.6.1): the kind in the low two bits, then whether
/// the target is HDR (BT.2020) and whether the gamut is mapped.
pub(crate) mod flags {
    /// The clamp at the limit.
    pub(crate) const CLAMP_ONLY: u32 = 1;
    /// The tone curve toward the limit.
    pub(crate) const CURVE: u32 = 2;
    /// The target's primaries are BT.2020's (an HDR10 output); BT.709's without.
    pub(crate) const HDR_TARGET: u32 = 1 << 2;
    /// The gamut map into the target's primaries.
    pub(crate) const GAMUT_MAP: u32 = 1 << 3;
}

impl AdaptPush {
    /// The size of the block.
    pub(crate) const SIZE: usize = 16;

    /// The push constants of `adapt`; `None` and an adaptation that does nothing are zeros.
    pub(crate) fn new(adapt: Option<&OutputAdapt>) -> Self {
        let Some(adapt) = adapt else {
            return Self::NONE;
        };
        let kind = match adapt.kind() {
            AdaptKind::None => return Self::NONE,
            AdaptKind::ClampOnly => flags::CLAMP_ONLY,
            AdaptKind::Curve => flags::CURVE,
        };
        // koke-color's clamp and curve both map the gamut (its J-2585).
        let mut bits = kind | flags::GAMUT_MAP;
        if adapt.target().gamut() == TargetGamut::Bt2020 {
            bits |= flags::HDR_TARGET;
        }
        let curve = adapt.target().curve();
        Self {
            limit: curve.limit() as f32,
            knee: curve.knee() as f32,
            flags: bits,
        }
    }

    const NONE: Self = Self {
        limit: 0.0,
        knee: 0.0,
        flags: 0,
    };

    /// The bytes of the block, in native order.
    pub(crate) fn bytes(&self) -> [u8; Self::SIZE] {
        let mut out = [0u8; Self::SIZE];
        out[0..4].copy_from_slice(&self.limit.to_ne_bytes());
        out[4..8].copy_from_slice(&self.knee.to_ne_bytes());
        out[8..12].copy_from_slice(&self.flags.to_ne_bytes());
        out
    }
}

impl DecodePush {
    /// The size of the block.
    pub(crate) const SIZE: usize = 96;

    /// The push constants of `color` for a texture of `texture` size (luma samples, as
    /// stored: its rows bottom-up if `y_invert`, a picture's moved down by `added_rows` onto
    /// its image's: `TextureDraw::added_rows`). Without a decode they are the identity's
    /// (gamma22 with `s` = 1, the unit matrix, premultiplied electrical α, RGB, no range):
    /// the adaptation of a layer. `None` if a value does not fit `f32` or the texture is empty,
    /// and for YCbCr coefficients without a row of the table (the identity's, which no
    /// YCbCr buffer has): nothing is drawn.
    pub(crate) fn new(
        color: &TextureColor,
        texture: Size<i32, Buffer>,
        y_invert: bool,
        added_rows: u32,
    ) -> Option<Self> {
        let adapt = AdaptPush::new(color.adapt.as_ref());
        let Some(decode) = color.decode else {
            return Some(Self {
                rows: [
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                ],
                tf: 0,
                alpha: 0,
                yuv: 0,
                flags: adapt.flags as i32,
                levels: [1.0, adapt.limit, adapt.knee, 0.0],
                chroma: RGB_CHROMA,
            });
        };
        let m = decode.matrix().0;
        let p = decode.tf_coefficients();
        let rows: [[f64; 4]; 3] = std::array::from_fn(|r| [m[r][0], m[r][1], m[r][2], p[r]]);
        let rows = rows.map(|row| row.map(|v| v as f32));
        let scale = decode.scale() as f32;
        let finite = rows.iter().flatten().all(|v| v.is_finite()) && scale.is_finite();
        let (yuv, chroma) = match decode.ycbcr() {
            None => (0, RGB_CHROMA),
            Some(ycbcr) => (
                yuv_row(ycbcr.model, ycbcr.depth)?,
                chroma(ycbcr, texture, y_invert, added_rows)?,
            ),
        };
        finite.then_some(Self {
            rows,
            tf: decode.tf().index() as i32,
            alpha: alpha_form(decode.alpha()),
            yuv,
            flags: adapt.flags as i32,
            levels: [scale, adapt.limit, adapt.knee, decode_range()],
            chroma,
        })
    }

    /// The bytes of the block, in native order.
    pub(crate) fn bytes(&self) -> [u8; Self::SIZE] {
        let mut out = [0u8; Self::SIZE];
        let words = self
            .rows
            .iter()
            .flatten()
            .copied()
            .map(f32::to_bits)
            .chain([self.tf, self.alpha, self.yuv, self.flags].map(|v| v as u32))
            .chain(self.levels.map(f32::to_bits))
            .chain(self.chroma.map(f32::to_bits));
        for (chunk, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *chunk = word.to_ne_bytes();
        }
        out
    }
}

/// The blend space's range as linear light, `65504^2.2` (koke-color's `BlendSpace`): a
/// decode's light within it is the light of a value the blend space holds.
fn decode_range() -> f32 {
    BlendSpace::TRANSFER.decode(BlendSpace::MAX_HEADROOM) as f32
}

/// The chroma coordinates of an RGB texture: unused.
const RGB_CHROMA: [f32; 4] = [1.0, 1.0, 0.0, 0.0];

/// α's form in the block: 0 premultiplied electrical, 1 premultiplied optical, 2 straight.
fn alpha_form(alpha: AlphaMode) -> i32 {
    match alpha {
        AlphaMode::PremultipliedElectrical => 0,
        AlphaMode::PremultipliedOptical => 1,
        AlphaMode::Straight => 2,
    }
}

/// The row of the shaders' YUV table (`decode.glsl`'s `YUV`) of `model` on codes of `depth`
/// bits: 1 to 6 for 8 bits, 7 to 12 for 10 (P010's, sampled through R16 views), each in the
/// order (bt601, bt709, bt2020) × (limited, full) (CP-M5b-1's J-2532). `None` for the
/// identity coefficients, which no YCbCr buffer has.
pub(crate) fn yuv_row(model: YcbcrModel, depth: CodeDepth) -> Option<i32> {
    let coefficients = match model.coefficients {
        YcbcrCoefficients::Identity => return None,
        YcbcrCoefficients::Bt601 => 0,
        YcbcrCoefficients::Bt709 => 1,
        YcbcrCoefficients::Bt2020 => 2,
    };
    let range = match model.range {
        YcbcrRange::Limited => 0,
        YcbcrRange::Full => 1,
    };
    let depth = match depth {
        CodeDepth::Bits8 => 0,
        CodeDepth::Bits10 => 6,
    };
    Some(1 + depth + 2 * coefficients + range)
}

/// The model and depth of each row of the YUV table, in order from row 1.
#[cfg(test)]
pub(crate) fn yuv_rows() -> impl Iterator<Item = (YcbcrModel, CodeDepth)> {
    let coefficients = [
        YcbcrCoefficients::Bt601,
        YcbcrCoefficients::Bt709,
        YcbcrCoefficients::Bt2020,
    ];
    [CodeDepth::Bits8, CodeDepth::Bits10]
        .into_iter()
        .flat_map(move |depth| {
            coefficients.into_iter().flat_map(move |c| {
                [YcbcrRange::Limited, YcbcrRange::Full]
                    .into_iter()
                    .map(move |r| (YcbcrModel::new(c, r), depth))
            })
        })
}

/// The chroma texture coordinates of the luma ones on a texture of `texture` size, as
/// stored (bottom-up rows if `y_invert`; the luma's moved down by `added_rows` onto the
/// image's: `TextureDraw::added_rows`): koke-color's `ChromaLocation::chroma_uv` per axis,
/// `(scale x, scale y, offset x, offset y)`. `None` for an empty texture.
fn chroma(
    ycbcr: YcbcrDecode,
    texture: Size<i32, Buffer>,
    y_invert: bool,
    added_rows: u32,
) -> Option<[f32; 4]> {
    let side = |v: i32| NonZeroU32::new(u32::try_from(v).ok()?);
    let uv = ycbcr
        .chroma_location
        .chroma_uv(side(texture.w())?, side(texture.h())?);
    let [sx, sy] = uv.scale;
    let [ox, mut oy] = uv.offset;
    if y_invert {
        // Stored row v is buffer row 1 − v, and so for the chroma plane: 1 − (s·(1 − v) + o).
        // The luma's buffer rows were moved down by the added ones, the chroma's were not
        // (CXM4-1): v is `added / height` further than the picture's own row.
        oy = 1.0 - sy - oy + sy * f64::from(added_rows) / f64::from(texture.h());
    }
    Some([sx, sy, ox, oy].map(|v| v as f32))
}

#[cfg(test)]
mod tests;
