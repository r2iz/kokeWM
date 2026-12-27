// SPDX-License-Identifier: GPL-3.0-or-later
//! The passes and draws of the Aero paints (ADR-031 decision 38): the blur of a batch of
//! captures ([`BlurBatch`]: the chain's halvings, then each capture's last one into its own
//! image, `blur_down.frag`), the draw of a blurred backdrop (`glass.frag`, [`GlassPush`]), a
//! rounded rectangle's gradient or image fill (`gradient.frag`, `image_fill.frag`,
//! [`PaintPush`]), and the
//! pipelines of the blend modes ([`BlendBase`], [`BlendPass`]).

use koke_geom::{Framebuffer, Homography, Rect, Size};
use koke_gpu::Blend;
use koke_gpu::Load;

use super::{Capture, Draw, DrawPass, PipelineKind, PlaneQuad, Push, QuadPush, Source};
use crate::blur::{BlurLayout, level_size};
use crate::ops::{
    BlendMode, BlurFilter, CornerRadii, GradientShape, ImageAnchor, Paint, RoundedRect,
};

/// The blur of a batch of captures at one point of the frame (m6-plan 4.12's CP-M6-1 note
/// (1)): the halvings of the scene into the output's chain, level by level, each over every
/// capture's rectangle of that level, then each capture's last halving into its image.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BlurBatch {
    /// The captures, by index in the display list.
    pub(crate) captures: Vec<usize>,
    /// The chain's passes: level `j`'s at index `j − 1`, each reading level `j − 1` (the
    /// scene for level 1).
    pub(crate) levels: Vec<DrawPass>,
    /// Each capture's pass on its image, reading the level below its own.
    pub(crate) finals: Vec<(usize, DrawPass)>,
}

impl BlurBatch {
    /// The batch of the blur captures `batch` (indices into `captures`) of a scene of
    /// `scene` size.
    pub(crate) fn new(
        captures: &[Capture],
        batch: &[usize],
        scene: Size<i32, Framebuffer>,
    ) -> Self {
        let layouts: Vec<(usize, &BlurLayout)> = batch
            .iter()
            .filter_map(|&c| Some((c, captures[c].blur.as_ref()?)))
            .collect();
        let top = layouts.iter().map(|(_, l)| l.level()).max().unwrap_or(1);
        let levels = (1..top)
            .map(|j| {
                let target = level_size(scene, j);
                let source = level_size(scene, j - 1);
                let draws = layouts
                    .iter()
                    .filter(|(_, l)| l.level() > j)
                    .map(|(_, l)| {
                        let rect = l.at(j);
                        halving(target, rect, rect, source, j - 1)
                    })
                    .collect();
                DrawPass::new(Load::Discard, draws).expect("a level some capture needs")
            })
            .collect();
        let finals = layouts
            .iter()
            .map(|&(c, l)| {
                let k = l.level();
                let rect = l.at(k);
                let image = Rect::from_size(rect.size());
                let draw = halving(rect.size(), image, rect, level_size(scene, k - 1), k - 1);
                let pass = DrawPass {
                    load: Load::Discard,
                    area: image,
                    draws: vec![draw],
                };
                (c, pass)
            })
            .collect();
        Self {
            captures: batch.to_vec(),
            levels,
            finals,
        }
    }

    /// The highest level of the chain the batch draws.
    pub(crate) fn chain_levels(&self) -> u32 {
        self.levels.len() as u32
    }
}

/// The draw of one halving on a target of `target` size: its pixels `dst` show level-`at`
/// texels `of` of the level below (of `source` size, `from`), each from that level's texels
/// `2x − 1` to `2x + 2` (`blur_down.frag`: the bilinear taps at the 2x2 block's center and a
/// texel off along the diagonals).
fn halving(
    target: Size<i32, Framebuffer>,
    dst: Rect<i32, Framebuffer>,
    of: Rect<i32, Framebuffer>,
    source: Size<i32, Framebuffer>,
    from: u32,
) -> Draw {
    let (w, h) = (f64::from(source.w()), f64::from(source.h()));
    let ndc = |v: i32, len: i32| (2.0 * f64::from(v) / f64::from(len) - 1.0) as f32;
    let push = QuadPush {
        dst: [
            ndc(dst.left(), target.w()),
            ndc(dst.top(), target.h()),
            ndc(dst.right(), target.w()),
            ndc(dst.bottom(), target.h()),
        ],
        color: [1.0; 4],
        uv_origin: [
            (2.0 * f64::from(of.left()) / w) as f32,
            (2.0 * f64::from(of.top()) / h) as f32,
        ],
        uv_s: [(2.0 * f64::from(of.width()) / w) as f32, 0.0],
        uv_t: [0.0, (2.0 * f64::from(of.height()) / h) as f32],
    };
    Draw::quad(
        PipelineKind::BlurDown,
        dst,
        push,
        Some(Source::BlurLevel { level: from }),
    )
}

/// The push constant block `Glass` of `glass.frag` (192 bytes): the drawn quad, the shape and
/// its clip as an SDF fill's, then where the capture's image lies in its level, the disc,
/// the grain, the saturation and the multiply, the taps and the seed.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct GlassPush {
    pub(crate) quad: PlaneQuad,
    pub(crate) rect: [f32; 4],
    pub(crate) radii: [f32; 4],
    pub(crate) clip: [f32; 4],
    /// The image's left and top texel in its level, 1 / 2^level, and the disc's radius in
    /// texels.
    pub(crate) level: [f32; 4],
    /// The grain, the saturation, 0, 0.
    pub(crate) params: [f32; 4],
    pub(crate) multiply: [f32; 4],
    /// The taps, the seed, 0, 0.
    pub(crate) ints: [u32; 4],
}

impl GlassPush {
    /// The draw of the blur `filter` laid out by `layout` within `shape` (and `clip`).
    pub(crate) fn new(
        quad: PlaneQuad,
        shape: &RoundedRect,
        clip: Option<Rect<f64, Framebuffer>>,
        filter: &BlurFilter,
        layout: &BlurLayout,
    ) -> Self {
        let k = layout.level();
        let image = layout.at(k);
        Self {
            quad,
            rect: rect4(&shape.rect),
            radii: fitted(shape),
            clip: clip.as_ref().map_or(NO_CLIP, rect4),
            level: [
                image.left() as f32,
                image.top() as f32,
                1.0 / (1u32 << k) as f32,
                filter.disc() as f32,
            ],
            params: [filter.grain(), filter.saturation(), 0.0, 0.0],
            multiply: filter.multiply().0,
            ints: [filter.taps(), filter.seed(), 0, 0],
        }
    }

    pub(crate) fn write_to(&self, out: &mut super::PushBytes) {
        self.quad.write_to(out);
        out.push_f32s(&self.rect);
        out.push_f32s(&self.radii);
        out.push_f32s(&self.clip);
        out.push_f32s(&self.level);
        out.push_f32s(&self.params);
        out.push_f32s(&self.multiply);
        for &v in &self.ints {
            out.push_u32(v);
        }
    }
}

/// The push constant block `Paint` of `gradient.frag` and `image_fill.frag` (256 bytes): the drawn quad, the shape and
/// its clip as an SDF fill's, the kind and its counts, then seven words of four: a gradient's
/// geometry, its stops' colors (two halves each in two words) and offsets (two halves a
/// word); an image's copy, tint and texture coordinates, and for an image fixed to the
/// target the shape's map, a row a word ([`ImageAnchor::Target`]: the shader samples the
/// image where the shape lands).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct PaintPush {
    pub(crate) quad: PlaneQuad,
    pub(crate) rect: [f32; 4],
    pub(crate) radii: [f32; 4],
    pub(crate) clip: [f32; 4],
    /// The kind ([`PaintPush::LINEAR`], [`PaintPush::RADIAL`], [`PaintPush::IMAGE`]), the
    /// stops, whether an image tiles, whether it is fixed to the target.
    pub(crate) meta: [u32; 4],
    pub(crate) data: [[u32; 4]; 7],
}

impl PaintPush {
    pub(crate) const LINEAR: u32 = 0;
    pub(crate) const RADIAL: u32 = 1;
    pub(crate) const IMAGE: u32 = 2;

    /// The draw of `paint` within `shape` (and `clip`), which `map` maps onto the target; an
    /// image's texture is mapped by `uv`.
    pub(crate) fn new<T>(
        quad: PlaneQuad,
        shape: &RoundedRect,
        map: &Homography<Framebuffer, Framebuffer>,
        clip: Option<Rect<f64, Framebuffer>>,
        paint: &Paint<T>,
        uv: Option<[[f32; 2]; 3]>,
    ) -> Self {
        let bits = |v: [f32; 4]| v.map(f32::to_bits);
        let mut data = [[0u32; 4]; 7];
        let meta = match paint {
            Paint::Gradient(g) => {
                let (kind, geometry) = match g.shape() {
                    GradientShape::Linear { from, to } => (
                        Self::LINEAR,
                        [from.x(), from.y(), to.x(), to.y()].map(|v| v as f32),
                    ),
                    GradientShape::Radial { center, radius } => (
                        Self::RADIAL,
                        [center.x() as f32, center.y() as f32, radius as f32, 0.0],
                    ),
                };
                data[0] = bits(geometry);
                let stops = g.stops();
                for (i, stop) in stops.iter().enumerate() {
                    let [r, gr, b, a] = stop.color.0;
                    let word = 4 + 2 * i;
                    data[word / 4][word % 4] = half2(r, gr);
                    data[(word + 1) / 4][(word + 1) % 4] = half2(b, a);
                }
                let at = |i: usize| stops.get(i).map_or(1.0, |s| s.offset);
                for (pair, word) in data[5].iter_mut().enumerate() {
                    *word = half2(at(2 * pair), at(2 * pair + 1));
                }
                [kind, stops.len() as u32, 0, 0]
            }
            Paint::Image { image, .. } => {
                data[0] = bits(rect4(&image.copy));
                data[1] = bits(image.tint.0);
                let [o, s, t] = uv.unwrap_or([[0.0; 2]; 3]);
                data[2] = bits([o[0], o[1], s[0], s[1]]);
                data[3] = bits([t[0], t[1], 0.0, 0.0]);
                let on_target = image.anchor == ImageAnchor::Target;
                if on_target {
                    for (word, [a, b, c]) in data[4..].iter_mut().zip(map.rows()) {
                        *word = bits([a as f32, b as f32, c as f32, 0.0]);
                    }
                }
                let over_black = u32::from(image.over_black);
                [
                    Self::IMAGE,
                    over_black,
                    u32::from(image.tile),
                    u32::from(on_target),
                ]
            }
        };
        Self {
            quad,
            rect: rect4(&shape.rect),
            radii: fitted(shape),
            clip: clip.as_ref().map_or(NO_CLIP, rect4),
            meta,
            data,
        }
    }

    pub(crate) fn write_to(&self, out: &mut super::PushBytes) {
        self.quad.write_to(out);
        out.push_f32s(&self.rect);
        out.push_f32s(&self.radii);
        out.push_f32s(&self.clip);
        for &v in &self.meta {
            out.push_u32(v);
        }
        for row in &self.data {
            for &v in row {
                out.push_u32(v);
            }
        }
    }
}

/// No clip: left past right (as an SDF's).
const NO_CLIP: [f32; 4] = [0.0, 0.0, -1.0, -1.0];

fn rect4(r: &Rect<f64, Framebuffer>) -> [f32; 4] {
    [r.left(), r.top(), r.right(), r.bottom()].map(|v| v as f32)
}

fn fitted(r: &RoundedRect) -> [f32; 4] {
    let radii: CornerRadii = r.radii.fitted(r.rect.width(), r.rect.height());
    radii.0.map(|v| v as f32)
}

/// `a` and `b` as halves of one word, `a` in the low bits (GLSL's `packHalf2x16`).
fn half2(a: f32, b: f32) -> u32 {
    u32::from(f16_bits(a)) | (u32::from(f16_bits(b)) << 16)
}

/// The binary16 of `v`, rounded to the nearest (ties to even); past the largest, infinite.
pub(crate) fn f16_bits(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x007f_ffff;
    if exp == 0xff {
        return sign | 0x7c00 | if mant != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    let round = |m: u32, shift: u32| {
        let half = 1u32 << (shift - 1);
        let rest = m & ((1u32 << shift) - 1);
        let mut out = m >> shift;
        if rest > half || (rest == half && out & 1 == 1) {
            out += 1;
        }
        out
    };
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = mant | 0x0080_0000;
        return sign | round(m, (14 - e) as u32) as u16;
    }
    let m = round(mant, 13);
    // A carry out of the mantissa moves to the next exponent (to infinity past the largest).
    sign | ((((e as u32) << 10) + m) as u16)
}

/// The value of binary16 `h`.
#[cfg(any(test, feature = "testing"))]
pub(crate) fn f16_value(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = i32::from((h >> 10) & 0x1f);
    let mant = f32::from(h & 0x3ff);
    sign * match exp {
        0 => mant * 2f32.powi(-24),
        0x1f if mant == 0.0 => f32::INFINITY,
        0x1f => f32::NAN,
        _ => (1.0 + mant / 1024.0) * 2f32.powi(exp - 15),
    }
}

/// The pipeline whose shaders a blended draw uses: a source-over pipeline of a blending
/// operation ([`DrawOp::Blended`](crate::ops::DrawOp::Blended)).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum BlendBase {
    /// `solid.frag` on a quad.
    Solid,
    /// `texture.frag` on a quad.
    Texture,
    /// `plane.frag` on a plane.
    Plane,
    /// `sdf.frag`.
    Sdf,
    /// `gradient.frag`.
    Gradient,
    /// `image_fill.frag`.
    Image,
    /// `texture_color.frag` on a quad: a texture that decodes or adapts its samples (G4-4).
    TextureColor,
    /// `plane_color.frag` on a plane: a plane that decodes or adapts its samples (G4-4).
    PlaneColor,
}

/// The fixed-function blending of a blended draw.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum BlendPass {
    Add,
    Screen,
    /// The multiply's first draw (its whole over an opaque target).
    MultiplyProduct,
    /// The multiply's second draw, on a target that may be translucent (a layer).
    MultiplyRest,
}

impl BlendBase {
    /// Every base.
    pub(crate) const ALL: [Self; 8] = [
        Self::Solid,
        Self::Texture,
        Self::Plane,
        Self::Sdf,
        Self::Gradient,
        Self::Image,
        Self::TextureColor,
        Self::PlaneColor,
    ];

    /// The base of a draw of `pipeline`; `None` for one that cannot blend otherwise.
    pub(crate) fn of(pipeline: PipelineKind) -> Option<Self> {
        match pipeline {
            PipelineKind::Solid => Some(Self::Solid),
            PipelineKind::TextureOver => Some(Self::Texture),
            PipelineKind::Plane => Some(Self::Plane),
            PipelineKind::Sdf => Some(Self::Sdf),
            PipelineKind::GradientFill => Some(Self::Gradient),
            PipelineKind::ImageFill => Some(Self::Image),
            PipelineKind::TextureColorOver => Some(Self::TextureColor),
            PipelineKind::PlaneColor => Some(Self::PlaneColor),
            _ => None,
        }
    }

    /// Its source-over pipeline.
    pub(crate) fn over(self) -> PipelineKind {
        match self {
            Self::Solid => PipelineKind::Solid,
            Self::Texture => PipelineKind::TextureOver,
            Self::Plane => PipelineKind::Plane,
            Self::Sdf => PipelineKind::Sdf,
            Self::Gradient => PipelineKind::GradientFill,
            Self::Image => PipelineKind::ImageFill,
            Self::TextureColor => PipelineKind::TextureColorOver,
            Self::PlaneColor => PipelineKind::PlaneColor,
        }
    }
}

impl BlendPass {
    /// Every pass.
    pub(crate) const ALL: [Self; 4] = [
        Self::Add,
        Self::Screen,
        Self::MultiplyProduct,
        Self::MultiplyRest,
    ];

    /// The passes `mode` draws on a target, which is opaque (the scene, the cursor tile) or
    /// may be translucent (a layer); none for source-over.
    pub(crate) fn of(mode: BlendMode, opaque: bool) -> &'static [Self] {
        match mode {
            BlendMode::Normal => &[],
            BlendMode::Add => &[Self::Add],
            BlendMode::Screen => &[Self::Screen],
            BlendMode::Multiply if opaque => &[Self::MultiplyProduct],
            BlendMode::Multiply => &[Self::MultiplyProduct, Self::MultiplyRest],
        }
    }

    /// Its blending.
    pub(crate) fn blend(self) -> Blend {
        match self {
            Self::Add => Blend::Add,
            Self::Screen => Blend::Screen,
            Self::MultiplyProduct => Blend::MultiplyProduct,
            Self::MultiplyRest => Blend::MultiplyRest,
        }
    }
}

/// The draws `draws` (an operation's) mixed by `mode` on a target that is `opaque` or not:
/// each blending draw becomes its mode's passes in order; a draw that cannot blend otherwise
/// is dropped, and one already blended (an inner [`DrawOp::Blended`]) is kept.
///
/// [`DrawOp::Blended`]: crate::ops::DrawOp::Blended
pub(crate) fn blended(draws: Vec<Draw>, mode: BlendMode, opaque: bool) -> Vec<Draw> {
    if mode == BlendMode::Normal {
        return draws;
    }
    let mut out = Vec::with_capacity(draws.len());
    for draw in draws {
        if matches!(draw.pipeline, PipelineKind::Blended { .. }) {
            out.push(draw);
            continue;
        }
        let Some(base) = BlendBase::of(draw.pipeline) else {
            continue;
        };
        for &pass in BlendPass::of(mode, opaque) {
            out.push(Draw {
                pipeline: PipelineKind::Blended { base, pass },
                ..draw
            });
        }
    }
    out
}

impl Push {
    /// Writes the Aero blocks to `out`; returns `false` for another push.
    pub(crate) fn write_aero_to(&self, out: &mut super::PushBytes) -> bool {
        match self {
            Push::Glass(p) => {
                p.write_to(out);
                true
            }
            Push::Paint(p) => {
                p.write_to(out);
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_round_to_the_nearest_and_saturate() {
        for (v, h) in [
            (0.0f32, 0x0000u16),
            (1.0, 0x3c00),
            (-2.0, 0xc000),
            (0.5, 0x3800),
            (65504.0, 0x7bff),
            (65520.0, 0x7c00),
            (1e9, 0x7c00),
            (6.0e-8, 0x0001),
            (1.0 + 1.0 / 2048.0, 0x3c00),
            (1.0 + 3.0 / 2048.0, 0x3c02),
        ] {
            assert_eq!(f16_bits(v), h, "{v}");
        }
        for v in [0.1f32, 0.2, 0.7, 0.999, 123.456, 1.0 / 3.0] {
            let back = f16_value(f16_bits(v));
            assert!((back - v).abs() <= v.abs() / 2048.0, "{v} -> {back}");
        }
    }

    #[test]
    fn a_multiply_draws_its_rest_only_on_a_translucent_target() {
        assert_eq!(
            BlendPass::of(BlendMode::Multiply, true),
            [BlendPass::MultiplyProduct]
        );
        assert_eq!(
            BlendPass::of(BlendMode::Multiply, false),
            [BlendPass::MultiplyProduct, BlendPass::MultiplyRest]
        );
        assert_eq!(BlendPass::of(BlendMode::Normal, false), []);
        assert_eq!(BlendPass::of(BlendMode::Add, false), [BlendPass::Add]);
        assert_eq!(BlendPass::of(BlendMode::Screen, true), [BlendPass::Screen]);
    }
}
