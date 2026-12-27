// SPDX-License-Identifier: GPL-3.0-or-later
//! The Aero calls of the adapter's frame (m6-plan U8) as koke-render's: a glass, its draw, a
//! gradient or image fill, and a blend. Pure: the frame records what these give.
//!
//! The shapes go through [`FrameSpace::sdf`], the one place that maps a shape (its rectangle,
//! its corners, its map and clip, its damage) onto the framebuffer, and the paints' geometry
//! (a gradient's line, an image's copy) through the same physical map.

use std::hash::{Hash, Hasher};

use koke_geom::{Framebuffer, Homography, OutputPhysical, Point, Rect};
use koke_render::BackdropKey;
use koke_render::ops::{
    BlendMode, BlurFilter, DrawOp, Filter, Glass, GlassId, Gradient, GradientShape, GradientStop,
    ImageAnchor, ImagePaint, Paint, Piece, Premultiplied, RoundedRect, SdfShape as RenderShape,
    Straight,
};
use smithay::backend::renderer::{Color32F, TextureFilter};
use smithay::utils::{Physical, Rectangle};

use crate::elements::effect::{
    FillPaint, GlassBlur, GradientFill, GradientLine, RoundedArea, SdfShape, ShapePlace,
};
use crate::vk_smithay::frame_ops::{
    FrameSpace, PlaneSource, TextureFilters, TextureInfo, clip_damage,
};

/// The part of the content cache's key that the frame knows (koke-render's `Glass::context`):
/// the output's transform and size, and the blur epoch the glass's frame draws at (`epoch`:
/// no blur kept across an invalidation of the render state but a new plane path's is reused
/// or drawn kept; judgment-log 134, J-10045, J-10098). What lies under a glass, and in what order, changes the damage
/// under it (Smithay damages an element whose place in the order changed), which the cache
/// reads through `below`.
pub(crate) fn context(space: &FrameSpace, epoch: u64) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    space.render_transform.hash(&mut h);
    (space.output_size.w, space.output_size.h).hash(&mut h);
    epoch.hash(&mut h);
    h.finish()
}

/// The seed of a glass's disc turns and grain: fixed for the glass (m6-plan 4.12's CP-M6-1
/// note (2): the seed stays while its blur is reused).
pub(crate) fn seed(id: u64) -> u32 {
    (id as u32) ^ ((id >> 32) as u32)
}

/// The blur of `glass`.
pub(crate) fn filter(glass: &GlassBlur) -> BlurFilter {
    BlurFilter::new(glass.radius)
        .with_saturation(glass.saturation)
        .with_multiply(Premultiplied(glass.multiply))
        .with_seed(seed(glass.id))
}

/// koke-render's glass of `glass` on the framebuffer of `space`: `None` if it lies off the
/// output.
pub(crate) fn glass(space: &FrameSpace, glass: &GlassBlur) -> Option<Glass> {
    let region = space.capture_region(glass.region);
    (!region.is_empty()).then(|| Glass {
        id: GlassId(glass.id),
        context: context(space, glass.epoch),
        region,
        filter: filter(glass),
    })
}

/// `below` (absolute, the output's physical px) on the framebuffer, clipped to the output.
pub(crate) fn below(
    space: &FrameSpace,
    below: &[Rectangle<i32, Physical>],
) -> Vec<Rect<i32, Framebuffer>> {
    below
        .iter()
        .map(|r| space.capture_region(*r))
        .filter(|r| !r.is_empty())
        .collect()
}

/// The shape of `area` at `place` on the framebuffer, with its map, clip and damage (relative
/// to `dst`), as a shape's draw has them; `None` if nothing of it is drawn.
#[expect(clippy::type_complexity, reason = "a shape's draw, taken apart")]
fn shape(
    space: &FrameSpace,
    area: &RoundedArea,
    place: &ShapePlace,
    dst: Rectangle<i32, Physical>,
    damage: &[Rectangle<i32, Physical>],
) -> Option<(
    RoundedRect,
    Homography<Framebuffer, Framebuffer>,
    Option<Rect<f64, Framebuffer>>,
    Vec<Rect<i32, Framebuffer>>,
)> {
    let fill = SdfShape::Fill {
        area: *area,
        color: Color32F::TRANSPARENT,
    };
    match space.sdf::<()>(&fill, place, dst, damage)? {
        DrawOp::Sdf {
            shape: RenderShape::Fill { shape, .. },
            map,
            clip,
            damage,
        } => Some((shape, map, clip, damage)),
        _ => None,
    }
}

/// The glass of the blur of `key` that `drawn`, the draw of its mask, covers: a mesh's, or a
/// user's shader's of a plane or a mesh; limited to what that draw may cover (its damage in the
/// glass's read margin alone draws nothing: judgment-log 145). `None` for another draw, or for
/// one that draws nothing.
pub(crate) fn masked_glass_draw<T>(key: &BackdropKey, drawn: DrawOp<T>) -> Option<DrawOp<T>> {
    let key = key.clone();
    let within = |mut damage, reach: Rect<i32, Framebuffer>| {
        clip_damage(&mut damage, &reach);
        (!damage.is_empty()).then_some(damage)
    };
    Some(match drawn {
        DrawOp::Mesh { tex, draw, damage } => DrawOp::MeshGlass {
            key,
            mask: tex,
            damage: within(damage, draw.bounds()?.round_out().ok()?)?,
            draw,
        },
        DrawOp::User {
            tex, draw, damage, ..
        } => DrawOp::ShadedGlass {
            key,
            mask: tex,
            damage: within(damage, draw.surface.reach()?)?,
            draw,
        },
        _ => return None,
    })
}

/// The draw of `key` (a glass's blur that draws `drawn` of the scene in this frame) within
/// `area` at `place`, limited to `damage` (relative to `dst`) and to `drawn`.
pub(crate) fn glass_draw<T>(
    space: &FrameSpace,
    key: &BackdropKey,
    drawn: Rect<i32, Framebuffer>,
    area: &RoundedArea,
    place: &ShapePlace,
    dst: Rectangle<i32, Physical>,
    damage: &[Rectangle<i32, Physical>],
) -> Option<DrawOp<T>> {
    let (shape, map, clip, mut damage) = shape(space, area, place, dst, damage)?;
    clip_damage(&mut damage, &drawn);
    (!damage.is_empty()).then(|| DrawOp::Glass {
        key: key.clone(),
        shape,
        map,
        clip,
        damage,
    })
}

/// A fill's paint with its texture (if any) resolved to `tex` (of `info`).
pub(crate) enum ResolvedFill<'a, T> {
    Gradient(&'a GradientFill),
    Image {
        tex: T,
        info: TextureInfo,
        src: Rectangle<f64, smithay::utils::Buffer>,
        src_transform: smithay::utils::Transform,
        copy: Rect<f64, OutputPhysical>,
        anchor: ImageAnchor,
        tile: bool,
        over_black: bool,
        tint: [f32; 4],
    },
}

impl<'a, T> ResolvedFill<'a, T> {
    /// `paint` with its texture (if any) resolved by `resolve`.
    pub(crate) fn of<U, E>(
        paint: FillPaint<'a, U>,
        resolve: impl FnOnce(&U) -> Result<(T, TextureInfo), E>,
    ) -> Result<Self, E> {
        Ok(match paint {
            FillPaint::Gradient(g) => Self::Gradient(g),
            FillPaint::Image(image) => {
                let (tex, info) = resolve(image.texture.texture)?;
                Self::Image {
                    tex,
                    info,
                    src: image.texture.src,
                    src_transform: image.texture.transform,
                    copy: image.copy,
                    anchor: image.anchor,
                    tile: image.tile,
                    over_black: image.over_black,
                    tint: image.tint,
                }
            }
        })
    }
}

/// The draw of `area` at `place` filled with `paint`, limited to `damage` (relative to
/// `dst`); `None` if nothing of it is drawn (off the output, a paint of values that are not
/// finite, an empty image).
pub(crate) fn fill<T>(
    space: &FrameSpace,
    paint: ResolvedFill<'_, T>,
    area: &RoundedArea,
    place: &ShapePlace,
    dst: Rectangle<i32, Physical>,
    damage: &[Rectangle<i32, Physical>],
    filters: TextureFilters,
) -> Option<DrawOp<T>> {
    let (shape, map, clip, damage) = shape(space, area, place, dst, damage)?;
    let physical = space.physical_map()?;
    let point = |p: Point<f64, OutputPhysical>| physical.map(p).ok();
    let paint = match paint {
        ResolvedFill::Gradient(g) => {
            let shape = match g.line {
                GradientLine::Linear { from, to } => GradientShape::Linear {
                    from: point(from)?,
                    to: point(to)?,
                },
                GradientLine::Radial { center, radius } => GradientShape::Radial {
                    center: point(center)?,
                    radius,
                },
            };
            let stops: Vec<_> = g
                .stops
                .iter()
                .map(|&(offset, color)| GradientStop {
                    offset,
                    color: Straight(color),
                })
                .collect();
            Paint::Gradient(Gradient::new(shape, &stops)?)
        }
        ResolvedFill::Image {
            tex,
            info,
            src,
            src_transform,
            copy,
            anchor,
            tile,
            over_black,
            tint,
        } => {
            let copy = physical.project(copy).ok()?.bounds();
            let source = PlaneSource {
                tex: (),
                info,
                src,
                src_transform,
            };
            let sampling = space.sampling(&source)?;
            let turned = src_transform.transform_size(src.size);
            let filter = if copy.width() < turned.w || copy.height() < turned.h {
                filters.downscale
            } else {
                filters.upscale
            };
            Paint::Image {
                tex,
                image: ImagePaint {
                    sampling,
                    copy,
                    anchor,
                    tile,
                    over_black,
                    tint: Premultiplied(tint),
                    filter: match filter {
                        TextureFilter::Nearest => Filter::Nearest,
                        TextureFilter::Linear => Filter::Linear,
                    },
                },
            }
        }
    };
    Some(DrawOp::Paint {
        shape,
        paint,
        map,
        clip,
        damage,
    })
}

/// `op` drawn in `pieces` between `EffectOps::begin_pieces` and `end_pieces`, else whole.
pub(crate) fn in_pieces<T>(pieces: Option<&[Piece]>, op: DrawOp<T>) -> DrawOp<T> {
    match pieces {
        Some(pieces) => DrawOp::Pieces {
            op: Box::new(op),
            pieces: pieces.to_vec(),
        },
        None => op,
    }
}

/// `op` mixed by `blend`: as it is for source-over and for an operation that does not blend
/// (koke-render's `DrawOp::Blended` draws only shapes, planes, fills, solids and blending
/// textures, and the first three in pieces).
pub(crate) fn blended<T>(blend: Option<BlendMode>, op: DrawOp<T>) -> DrawOp<T> {
    let mixes = matches!(
        op,
        DrawOp::Solid { .. }
            | DrawOp::Texture { blend: true, .. }
            | DrawOp::Plane { .. }
            | DrawOp::Sdf { .. }
            | DrawOp::Paint { .. }
            | DrawOp::Pieces { .. }
    );
    match blend {
        Some(blend) if blend != BlendMode::Normal && mixes => DrawOp::Blended {
            blend,
            op: Box::new(op),
        },
        _ => op,
    }
}

/// The CPU reference's frame of the recorded `frame` (the recording renderer's), each call
/// converted as the adapter converts it (`frame_ops::replay`, and here a glass's capture of
/// its blur, its draws, the fills and the blends), the recorded textures resolved by
/// `texture`; the caller finishes it. The L3 compare a GPU frame with it. Of an 8-bit
/// target ([`reference_of_in`] of another).
#[cfg(all(test, feature = "gpu-tests"))]
pub(crate) fn reference_of(
    frame: &crate::testkit::recording::RecordedFrame,
    texture: impl Fn(&crate::testkit::recording::RecordingTexture) -> koke_render::reference::RefTexture,
) -> koke_render::reference::RefFrame {
    reference_of_in(
        frame,
        texture,
        smithay::backend::allocator::Fourcc::Xrgb8888,
    )
}

/// [`reference_of`] for a target of `format` (XRGB2101010 for an HDR output's PQ encode,
/// finished with `RefFrame::finish_10bit`).
#[cfg(all(test, feature = "gpu-tests"))]
pub(crate) fn reference_of_in(
    frame: &crate::testkit::recording::RecordedFrame,
    texture: impl Fn(&crate::testkit::recording::RecordingTexture) -> koke_render::reference::RefTexture,
    format: smithay::backend::allocator::Fourcc,
) -> koke_render::reference::RefFrame {
    use std::collections::HashMap;

    use koke_render::ops::BackdropEffect;
    use koke_render::reference::{RefFrame, RefTexture};
    use smithay::backend::renderer::Texture as _;

    use crate::testkit::recording::{RecordedFill, RecordedFrame, RecordedOp};
    use crate::vk_smithay::frame_ops::replay;

    let space = FrameSpace {
        output_size: frame.output_size,
        render_transform: frame.transform,
    };
    let (w, h) = (frame.output_size.w, frame.output_size.h);
    let mut scene = RefFrame::new(
        w as u32,
        h as u32,
        crate::vk_smithay::formats::fourcc_to_gpu(format),
    );
    let bounds = Rect::<i32, Framebuffer>::from_edges(0, 0, w, h).expect("the scene");
    let mut blurs = HashMap::new();
    let mut blend = None;
    let mut pieces: Option<Vec<Piece>> = None;
    let record = |scene: &mut RefFrame, op: DrawOp<RefTexture>, blend, pieces: &Option<Vec<_>>| {
        scene.record(blended(blend, in_pieces(pieces.as_deref(), op)));
    };
    for op in &frame.ops {
        match op {
            RecordedOp::Glass {
                glass: g, backdrop, ..
            } => {
                if let Some(g) = glass(&space, g) {
                    let key = scene.capture(g.region, BackdropEffect::Blur(g.filter));
                    let drawn = g.region.intersection(&bounds).expect("on the scene");
                    blurs.insert(*backdrop, (key, drawn));
                }
            }
            RecordedOp::DrawGlass {
                backdrop,
                area,
                place,
                dst,
                damage,
            } => {
                if let Some((key, drawn)) = blurs.get(backdrop)
                    && let Some(op) = glass_draw(&space, key, *drawn, area, place, *dst, damage)
                {
                    record(&mut scene, op, blend, &pieces);
                }
            }
            RecordedOp::DrawShadedGlass { .. } => {
                unreachable!("the reference runs no user's shader")
            }
            RecordedOp::DrawMeshGlass {
                backdrop,
                mask,
                effect,
                dst,
                damage,
            } => {
                let Some((key, _)) = blurs.get(backdrop) else {
                    continue;
                };
                let source = crate::vk_smithay::frame_ops::PlaneSource {
                    tex: texture(&mask.0),
                    info: TextureInfo::new(mask.0.size(), mask.0.format(), mask.0.y_invert()),
                    src: mask.1,
                    src_transform: mask.2,
                };
                let ops = space.mesh(source, effect, *dst, damage, TextureFilters::default());
                for op in ops.into_iter().filter_map(|op| masked_glass_draw(key, op)) {
                    record(&mut scene, op, blend, &pieces);
                }
            }
            RecordedOp::Fill {
                paint,
                area,
                place,
                dst,
                damage,
            } => {
                let resolved = match paint {
                    RecordedFill::Gradient(g) => ResolvedFill::Gradient(g),
                    RecordedFill::Image {
                        texture: t,
                        src,
                        transform,
                        copy,
                        anchor,
                        tile,
                        over_black,
                        tint,
                    } => ResolvedFill::Image {
                        tex: texture(t),
                        info: TextureInfo::new(t.size(), t.format(), t.y_invert()),
                        src: *src,
                        src_transform: *transform,
                        copy: *copy,
                        anchor: *anchor,
                        tile: *tile,
                        over_black: *over_black,
                        tint: *tint,
                    },
                };
                if let Some(op) = fill(
                    &space,
                    resolved,
                    area,
                    place,
                    *dst,
                    damage,
                    TextureFilters::default(),
                ) {
                    record(&mut scene, op, blend, &pieces);
                }
            }
            // A kept blur is an earlier frame's, which the reference has not: its draws draw
            // nothing here (an L3 compares it with that frame's readback).
            RecordedOp::GlassKept { .. } => {}
            RecordedOp::BeginBlend(b) => blend = Some(*b),
            RecordedOp::EndBlend => blend = None,
            RecordedOp::BeginPieces(p) => pieces = Some(space.pieces(p).unwrap_or_default()),
            RecordedOp::EndPieces => pieces = None,
            other => {
                let single = RecordedFrame {
                    output_size: frame.output_size,
                    transform: frame.transform,
                    ops: vec![other.clone()],
                };
                for op in replay(&single, TextureFilters::default(), &texture) {
                    record(&mut scene, op, blend, &pieces);
                }
            }
        }
    }
    scene
}

#[cfg(test)]
mod tests;
