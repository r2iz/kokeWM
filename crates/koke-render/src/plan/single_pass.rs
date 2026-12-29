// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame that goes to its target in a single pass ([`single_pass`]), and what a frame
//! leaves stale in its scene ([`FramePlan::stale_after`]).
//!
//! A frame draws its operations in the FP16 scene and encodes the scene into its target: 24
//! bytes a pixel for an 8-bit texture (4 read, 8 written; 8 read, 4 written). Where the encode
//! only copies codes, the operations can write the target themselves (4 read, 4 written). The
//! target then holds the same bytes if every value drawn is an 8-bit code: the scene's FP16
//! keeps `k / 255` within an eighth of a code, so both ways round to `k`. A blend, a filter or
//! a 10-bit texel gives values between the codes, which the scene keeps and the target rounds
//! at once: such an operation keeps the frame's two passes. A frame goes in a single pass if
//! all of these hold ([`TwoPasses`] tells the first that does not):
//!
//! - its caller allows it ([`DisplayList::single_pass`]): what the frame draws is then missing
//!   from the scene;
//! - it is encoded into its own target only: no capture rides on it, and it is no offscreen
//!   scene's;
//! - nothing else reads the scene or is drawn between the passes: no post-processing, no
//!   capture inside the scene (a backdrop, a glass's blur), no UI fill in the frame's order, no
//!   cursor in the cursor tile, no scanout operation, no delay;
//! - the target has 8 bits a component; its encode is SDR's, the identity on [0, 1]; and it is
//!   not dithered (the dither compares the scene's values, not the codes, with its thresholds:
//!   an FP16 value a little under its code can go to the code below), nor corrected by a 3D
//!   LUT;
//! - every operation that draws writes codes, without blending ([`TargetDraws::op`]): a clear
//!   or an opaque solid of an 8-bit color, or an 8-bit texture written 1:1 (no scale, turn,
//!   opacity, decode or adaptation);
//! - the operations draw exactly the pixels the frame encodes. A target older than the
//!   previous frame (a swapchain buffer of age 2 or more, or of unknown contents) is encoded
//!   beyond the latest change; if the frame draws the change alone, the rest is in the scene
//!   only. A frame that draws all it encodes (Smithay's damage tracker accumulates the damage
//!   of the buffer's age and draws all of it) meets this at any age.
//!
//! The bytes are the same but for one case: a bilinear texture 1:1 is drawn as its texels, and
//! in the scene as what the sampler makes of coordinates within 1/512 of a texel of their
//! centers. That is the texel where the sampler rounds the coordinates to its 1/256 steps (the
//! least that Vulkan's `subTexelPrecisionBits` of 8 gives); one that truncates them is a code
//! off at most, in the two passes.

use koke_geom::{Buffer, Framebuffer, Rect, Size, Transform};
use koke_gpu::{Filter as GpuFilter, Load};

use super::{
    Capture, DisplayList, Draw, DrawPass, EncodePush, EncodeSpec, FramePlan, Ndc, Pass,
    PipelineKind, PlanePlace, PlaneQuad, Push, SdfPush, Source, TileRead, damage_scissors,
};
use crate::frame::EncodeDamage;
use crate::ops::{CornerRadii, DrawOp, Filter, Premultiplied, RoundedRect, SdfShape, TextureDraw};
use crate::scene::Region;

/// Why a frame keeps its two passes: the first condition of the single pass that it does not
/// meet (the module's documentation).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum TwoPasses {
    /// The caller did not allow it.
    NotAllowed,
    /// It is encoded into a capture, or has no target of its own.
    Captures,
    /// It is post-processed.
    PostProcessed,
    /// It captures parts of its scene, or draws UI fills in its order.
    ReadsScene,
    /// It draws a cursor, or its encode shows the one the cursor tile holds.
    Cursor,
    /// It draws on its target after the encode.
    OnScanout,
    /// It has a debugging delay.
    Delayed,
    /// Its target has more than 8 bits a component.
    Format,
    /// Its encode changes the code values.
    Color,
    /// Its encode is dithered.
    Dithered,
    /// Its colors go through a 3D LUT.
    Corrected,
    /// An operation blends, or writes values that are no 8-bit codes.
    Operation,
    /// It encodes other pixels than it draws, or either is more than [`MAX_RECTS`]
    /// rectangles.
    Damage,
}

/// The most rectangles a frame in a single pass draws, and encodes: comparing the two takes
/// about their product.
const MAX_RECTS: usize = 32;

/// Plans `list`, drawn on a scene of `scene` size and encoded as `encodes` say, in a single
/// pass on its target. `codes` gives the size of a texture whose texels are 8-bit codes
/// (`None` for any other).
pub(crate) fn single_pass<T>(
    list: &DisplayList<T>,
    scene: Size<i32, Framebuffer>,
    encodes: &[EncodeSpec<'_>],
    codes: impl Fn(&T) -> Option<Size<i32, Buffer>>,
) -> Result<FramePlan, TwoPasses> {
    let unless = |met: bool, why: TwoPasses| if met { Ok(()) } else { Err(why) };
    unless(list.single_pass, TwoPasses::NotAllowed)?;
    let [encode] = encodes else {
        return Err(TwoPasses::Captures);
    };
    unless(encode.scanout, TwoPasses::Captures)?;
    unless(encode.warp.is_none(), TwoPasses::PostProcessed)?;
    unless(
        list.captures.is_empty() && list.fills.is_empty(),
        TwoPasses::ReadsScene,
    )?;
    unless(
        list.cursor.is_none() && !matches!(encode.cursor, TileRead::Held(_)),
        TwoPasses::Cursor,
    )?;
    unless(list.scanout.is_empty(), TwoPasses::OnScanout)?;
    unless(list.delay == 0, TwoPasses::Delayed)?;
    unless(encode.format.color_bits() == 8, TwoPasses::Format)?;
    unless(
        encode.color.code_values_pass_through() && encode.color.blends_in_code_space(),
        TwoPasses::Color,
    )?;
    unless(!list.blue_noise, TwoPasses::Dithered)?;
    unless(list.correction.is_none(), TwoPasses::Corrected)?;

    let target = TargetDraws {
        full: Rect::from_size(scene),
        opaque: encode.opaque,
    };
    let mut draws = Vec::new();
    for (index, op) in list.ops.iter().enumerate() {
        target
            .op(index, op, &codes, &mut draws)
            .ok_or(TwoPasses::Operation)?;
    }
    let (load, encoded) = match encode.damage {
        EncodeDamage::Full => (Load::Discard, vec![target.full]),
        EncodeDamage::Partial(rects) => (
            Load::Preserve,
            damage_scissors(rects, target.full, target.full).collect(),
        ),
    };
    let drawn: Vec<_> = draws.iter().map(|d| d.scissor).collect();
    unless(same_pixels(&drawn, &encoded), TwoPasses::Damage)?;
    let pass = DrawPass::new(load, draws).map(|pass| Pass::Direct { target: 0, pass });
    Ok(FramePlan {
        passes: pass.into_iter().collect(),
    })
}

/// Whether `a` and `b`, each of at most [`MAX_RECTS`] rectangles, cover the same pixels.
fn same_pixels(a: &[Rect<i32, Framebuffer>], b: &[Rect<i32, Framebuffer>]) -> bool {
    let within = |a: &[Rect<i32, Framebuffer>], b: &[Rect<i32, Framebuffer>]| {
        let mut left = Region::of(a.iter().copied());
        for r in b {
            left.remove(r);
        }
        left.is_empty()
    };
    a.len() <= MAX_RECTS && b.len() <= MAX_RECTS && within(a, b) && within(b, a)
}

/// Draws operations on a target of 8-bit codes that covers `full`.
struct TargetDraws {
    full: Rect<i32, Framebuffer>,
    /// Whether the target is an X format, which gets alpha 1.
    opaque: bool,
}

impl TargetDraws {
    /// Adds the draws of `op`, the operation at `index` of the display list, on the target;
    /// `None` if it writes anything but 8-bit codes. An operation without damage in the scene
    /// draws nothing, whatever it is.
    fn op<T>(
        &self,
        index: usize,
        op: &DrawOp<T>,
        codes: impl Fn(&T) -> Option<Size<i32, Buffer>>,
        draws: &mut Vec<Draw>,
    ) -> Option<()> {
        let scissors = |dst| damage_scissors(op.damage(), dst, self.full);
        if scissors(self.full).next().is_none() {
            return Some(());
        }
        match op {
            DrawOp::Clear { color, .. } => self.fill(*color, scissors(self.full), draws),
            DrawOp::Solid { dst, color, .. } => self.fill(*color, scissors(*dst), draws),
            DrawOp::Texture {
                tex,
                draw,
                blend: false,
                ..
            } => self.texels(index, draw, codes(tex)?, scissors(draw.dst), draws),
            _ => None,
        }
    }

    /// Fills `scissors` with `color`, if it is opaque and FP16 and the target round it to the
    /// same code. The shape pipeline is the one that draws colors on a target: a rectangle
    /// that reaches past the target covers each of its pixels whole, so nothing blends.
    fn fill(
        &self,
        color: Premultiplied,
        scissors: impl Iterator<Item = Rect<i32, Framebuffer>>,
        draws: &mut Vec<Draw>,
    ) -> Option<()> {
        let [.., alpha] = color.0;
        if alpha != 1.0 || !color.0.iter().all(|&v| rounds_to_a_code(v)) {
            return None;
        }
        let rect = self.full.to_f64().grown(2.0).ok()?;
        let shape = SdfShape::Fill {
            shape: RoundedRect {
                rect,
                radii: CornerRadii::SQUARE,
            },
            color,
        };
        let (quad, _) = PlaneQuad::new(&PlanePlace::at(rect), &Ndc::new(self.full.size()))?;
        let push = Push::Sdf(SdfPush::new(&shape, None, quad));
        draws.extend(scissors.map(|scissor| Draw {
            pipeline: PipelineKind::Sdf,
            scissor,
            push,
            source: None,
            second: None,
        }));
        Some(())
    }

    /// Writes the texels of the texture of `size` texels of operation `index` that `draw`
    /// shows 1:1 in `scissors`, with the encode's shader: it fetches the texel of each pixel,
    /// and gives an X format alpha 1, as it does for the scene.
    fn texels(
        &self,
        index: usize,
        draw: &TextureDraw,
        size: Size<i32, Buffer>,
        scissors: impl Iterator<Item = Rect<i32, Framebuffer>>,
        draws: &mut Vec<Draw>,
    ) -> Option<()> {
        let push = Push::EncodeTile {
            color: EncodePush::Sdr {
                max_code: 0,
                opaque: if self.opaque { 1.0 } else { 0.0 },
            },
            origin: texel_origin(draw, size)?,
        };
        draws.extend(scissors.map(|scissor| Draw {
            pipeline: PipelineKind::Encode,
            scissor,
            push,
            source: Some(Source::OpTexture {
                op: index,
                filter: GpuFilter::Nearest,
            }),
            second: None,
        }));
        Some(())
    }
}

/// Whether `v` lies within a quarter of a code of an 8-bit code: FP16 moves it by an eighth
/// at most, which leaves it nearest to the same code.
fn rounds_to_a_code(v: f32) -> bool {
    let code = v * 255.0;
    (0.0..=255.0).contains(&code.round()) && (code - code.round()).abs() <= 0.25
}

/// The scene's pixel that shows texel (0, 0) of a texture of `size` texels, if each pixel of
/// `draw` shows one texel of it unchanged; `None` otherwise.
fn texel_origin(draw: &TextureDraw, size: Size<i32, Buffer>) -> Option<[i32; 2]> {
    /// The largest texture whose texels a bilinear draw 1:1 gives: past it, the coordinates'
    /// rounding (some 2⁻²³ of the texture) nears half of the sampler's 1/256 steps.
    const MAX_BILINEAR: i32 = 8192;
    /// How far off a whole texel an edge of the source may lie for its rounding.
    const EDGE_EPS: f64 = 1.0 / 2048.0;

    let unchanged = draw.alpha == 1.0
        && draw.color.is_blend_space()
        && draw.uv_transform == Transform::Normal
        && !draw.y_invert;
    let sharp = match draw.filter {
        Filter::Nearest => true,
        Filter::Linear => size.w().max(size.h()) <= MAX_BILINEAR,
        Filter::LinearMipmap => false,
    };
    let whole = |v: f64| {
        let near = v.round();
        ((v - near).abs() <= EDGE_EPS && near.abs() <= f64::from(i32::MAX)).then_some(near as i32)
    };
    let src = Rect::<i32, Buffer>::from_edges(
        whole(draw.src.left())?,
        whole(draw.src.top())?,
        whole(draw.src.right())?,
        whole(draw.src.bottom())?,
    )
    .ok()?;
    let inside = src.intersection(&Rect::from_size(size)) == Some(src);
    let same_size = (src.width(), src.height()) == (draw.dst.width(), draw.dst.height());
    if !(unchanged && sharp && inside && same_size) {
        return None;
    }
    Some([
        draw.dst.left().checked_sub(src.left())?,
        draw.dst.top().checked_sub(src.top())?,
    ])
}

/// A frame reads a part of its scene that single-pass frames left stale and that it does not
/// draw first.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct StaleRead;

impl FramePlan {
    /// The stale part of a scene of `scene` size, `stale` before this frame (of `captures`),
    /// once the frame is drawn: less what its scene passes draw, which gives the frame's
    /// pixels whatever was there (the contract of `FrameRecorder::allow_single_pass`), and
    /// with what a single pass draws. An error if a pass reads a part that is stale at its
    /// point of the frame.
    pub(crate) fn stale_after(
        &self,
        captures: &[Capture],
        scene: Size<i32, Framebuffer>,
        stale: &Region,
    ) -> Result<Region, StaleRead> {
        let mut stale = stale.clone();
        for pass in &self.passes {
            match pass {
                Pass::Scene(pass) => {
                    for draw in &pass.draws {
                        stale.remove(&draw.scissor);
                    }
                }
                Pass::Direct { pass, .. } => {
                    for draw in &pass.draws {
                        stale.add(draw.scissor);
                    }
                }
                _ if stale.is_empty() => {}
                Pass::Effect(effect) => fresh(&stale, &effect.area)?,
                Pass::Blur(batch) => {
                    let blurs = batch
                        .captures
                        .iter()
                        .filter_map(|&c| captures[c].blur.as_ref());
                    for blur in blurs {
                        fresh(&stale, &blur.read_region())?;
                    }
                }
                Pass::Cursor(cursor) => {
                    let region = Rect::new(cursor.origin, cursor.pass.area.size());
                    fresh(&stale, &region.map_err(|_| StaleRead)?)?;
                }
                Pass::Encode { pass, .. } => {
                    for draw in &pass.draws {
                        match draw.source {
                            Some(Source::Scene) => fresh(&stale, &draw.scissor)?,
                            Some(Source::WarpedScene { .. }) => {
                                fresh(&stale, &Rect::from_size(scene))?;
                            }
                            _ => {}
                        }
                    }
                }
                // The delay leaves the scene as it is; the others read other images.
                Pass::Delay(_) | Pass::Fill { .. } | Pass::Cover(_) | Pass::Scanout { .. } => {}
            }
        }
        Ok(stale)
    }
}

/// An error if a pixel of `read` is in `stale`.
fn fresh(stale: &Region, read: &Rect<i32, Framebuffer>) -> Result<(), StaleRead> {
    if stale.meets(read) {
        Err(StaleRead)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
