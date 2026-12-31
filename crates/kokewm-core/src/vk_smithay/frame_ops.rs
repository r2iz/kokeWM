// SPDX-License-Identifier: GPL-3.0-or-later
//! Converts Smithay `Frame` calls, and the effect calls of `EffectOps`, into the scene's
//! Framebuffer space (`DrawOp`s, capture regions). Pure.
//!
//! Rectangles arrive in Smithay's Physical space (after the frame transform); each op is
//! mapped back to Framebuffer space once. Damage becomes absolute and clipped to `dst` and
//! to the output. Rectangles that koke-geom cannot represent (overflowing edges) are not
//! drawn.
//!
//! A texture op keeps the sampling of Smithay's GLES renderer: its `TextureDraw` shows
//! `src` in `dst` exactly as `render_texture_from_to(src, dst, uv_transform)` would on an
//! untransformed frame (`build_texture_mat`), with Y_INVERT reading rows bottom-up.
//!
//! The planes and shapes of the elements (`elements::effect`) are mapped here too, in the
//! one place that folds the output's transform into them (ADR-027 decision 2): a plane's
//! rectangle and a shape's rectangles are mapped as rectangles (their corner radii follow
//! their corners), a plane's map is conjugated by the output's map, and a plane is drawn on
//! the framebuffer exactly where it is drawn on the output, turned.

use std::borrow::Cow;
use std::sync::Once;

use koke_geom::{
    Affine2, Framebuffer, Homography, OutputPhysical, Point, Rect, Size as GeomSize,
    Transform as GeomTransform,
};
use koke_render::ops::{
    BackdropEffect as RenderEffect, CornerRadii, CrossfadeDraw, DrawOp, Filter, MeshDraw,
    Piece as RenderPiece, PlaneDraw, PlanePlace, Premultiplied, RoundedRect, Sampling, ScanoutOp,
    SdfShape as RenderShape, SkyDraw, TextureColor, TextureDraw,
};
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::renderer::{Color32F, TextureFilter};
use smithay::utils::{Buffer, Physical, Rectangle, Size, Transform};

use super::formats::is_opaque;
use crate::elements::effect::{
    BackdropEffect, MeshEffect, PlaneEffect, PlaneTexture, RoundedArea, SdfShape, ShapePlace,
};
use crate::elements::fold::Piece;
use crate::elements::sky::SkyLook;
use crate::geom_bridge::{
    buffer_size_from_smithay, buffer_src_from_smithay, rect_from_smithay, size_from_smithay,
    transform_from_smithay,
};

/// The space of one frame, as `Renderer::render(framebuffer, output_size, dst_transform)`
/// describes it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct FrameSpace {
    /// The mode, in the framebuffer's orientation.
    pub(crate) output_size: Size<i32, Physical>,
    /// The `dst_transform` of `Renderer::render`, which `Frame::transformation` returns:
    /// the inverse of the wl_output transform. A Physical rectangle `r` lands on the
    /// framebuffer at `render_transform.transform_rect_in(r, physical size)`, as in
    /// Smithay's renderers.
    pub(crate) render_transform: Transform,
}

impl FrameSpace {
    /// The output in Physical coordinates (after the transform).
    fn output(&self) -> Option<Rect<i32, OutputPhysical>> {
        size_from_smithay(self.render_transform.transform_size(self.output_size))
            .ok()
            .map(Rect::from_size)
    }

    /// The wl_output transform, which koke-geom's output transforms take.
    fn output_transform(&self) -> Transform {
        self.render_transform.invert()
    }

    /// The part of `r` on the output, mapped to the framebuffer.
    fn visible(&self, r: Rect<i32, OutputPhysical>) -> Option<Rect<i32, Framebuffer>> {
        let output = self.output()?;
        self.onto_framebuffer(r.intersection(&output)?)
    }

    /// `r` mapped to the framebuffer (the inverse of the wl_output transform).
    fn onto_framebuffer(&self, r: Rect<i32, OutputPhysical>) -> Option<Rect<i32, Framebuffer>> {
        let output = self.output()?;
        if self.render_transform == Transform::Normal {
            return retag_rect_i32(r);
        }
        transform_from_smithay(self.output_transform())
            .inverse_transform_rect_in(r, output.size())
            .ok()
    }

    /// Damage relative to `dst`, made absolute and clipped to `dst` and the output.
    fn damage_on(
        &self,
        dst: Rect<i32, OutputPhysical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Vec<Rect<i32, Framebuffer>> {
        if damage.is_empty() {
            return Vec::new();
        }
        let Some(output) = self.output() else {
            return Vec::new();
        };
        let mut on_framebuffer = Vec::with_capacity(damage.len());
        if self.render_transform == Transform::Normal {
            on_framebuffer.extend(damage.iter().filter_map(|d| {
                let d = rect_from_smithay(*d).ok()?;
                let abs = Rect::new(
                    Point::new(
                        dst.left().checked_add(d.left())?,
                        dst.top().checked_add(d.top())?,
                    ),
                    d.size(),
                )
                .ok()?;
                let vis = abs.intersection(&dst)?.intersection(&output)?;
                retag_rect_i32(vis)
            }));
        } else {
            let inv = transform_from_smithay(self.output_transform());
            let out_size = output.size();
            on_framebuffer.extend(damage.iter().filter_map(|d| {
                let d = rect_from_smithay(*d).ok()?;
                let abs = Rect::new(
                    Point::new(
                        dst.left().checked_add(d.left())?,
                        dst.top().checked_add(d.top())?,
                    ),
                    d.size(),
                )
                .ok()?;
                let vis = abs.intersection(&dst)?.intersection(&output)?;
                inv.inverse_transform_rect_in(vis, out_size).ok()
            }));
        }
        on_framebuffer
    }
}

/// What a texture draw needs to know about the texture.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextureInfo {
    pub(crate) size: Size<i32, Buffer>,
    /// The size of the image its draws sample: `size`, or a 4:2:0 import's even extent,
    /// whose top-left `size` is the picture.
    pub(crate) image: Size<i32, Buffer>,
    pub(crate) y_invert: bool,
    pub(crate) opaque: bool,
    /// It has a filled mip chain (a thumbnail): drawn smaller with the linear filter, it is
    /// sampled through its mips ([`Filter::LinearMipmap`]).
    pub(crate) mip_chain: bool,
}

impl TextureInfo {
    /// A texture of `size` and `format` (`None`: no fourcc, drawn as translucent) whose
    /// rows are stored bottom-up if `y_invert`. It is opaque if its format ignores alpha.
    /// It has no mip chain.
    pub(crate) fn new(size: Size<i32, Buffer>, format: Option<DrmFourcc>, y_invert: bool) -> Self {
        Self {
            size,
            image: size,
            y_invert,
            opaque: format.is_some_and(is_opaque),
            mip_chain: false,
        }
    }

    /// The same texture, with a mip chain if `mip_chain`.
    pub(crate) fn with_mip_chain(self, mip_chain: bool) -> Self {
        Self { mip_chain, ..self }
    }

    /// The same texture, whose draws sample an image of `image` texels.
    pub(crate) fn with_image(self, image: Size<i32, Buffer>) -> Self {
        Self { image, ..self }
    }

    /// The filter of a draw of this texture that Smithay's `filter` (as
    /// [`TextureFilters::for_draw`] chose it) samples with, `shrinks` if the draw is smaller
    /// than its source on an axis: the mips of a texture with a chain where it shrinks with
    /// the linear filter.
    fn sampled_with(self, filter: TextureFilter, shrinks: bool) -> Filter {
        match filter {
            TextureFilter::Linear if self.mip_chain && shrinks => Filter::LinearMipmap,
            filter => render_filter(filter),
        }
    }
}

/// One drawing call of Smithay's `Frame`. `VkFrame` and the replay of recorded frames both
/// convert calls with [`FrameSpace::ops`], so a replayed frame is drawn as the adapter
/// draws it.
#[derive(Clone, Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "one call's arguments, converted at once and never stored"
)]
pub(crate) enum FrameCall<'a, T> {
    /// `Frame::clear`.
    Clear {
        color: Color32F,
        at: &'a [Rectangle<i32, Physical>],
    },
    /// `Frame::draw_solid`.
    Solid {
        dst: Rectangle<i32, Physical>,
        damage: &'a [Rectangle<i32, Physical>],
        color: Color32F,
    },
    /// `Frame::render_texture_from_to`, with what the draw needs to know about `tex`, and
    /// the color its samples are read in (`ColorRenderer::draw_surface_color`; Smithay's
    /// own call draws them as they are: [`TextureColor::BLEND_SPACE`]).
    Texture {
        tex: T,
        info: TextureInfo,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &'a [Rectangle<i32, Physical>],
        opaque: &'a [Rectangle<i32, Physical>],
        src_transform: Transform,
        alpha: f32,
        color: TextureColor,
    },
}

/// The filters set with `Renderer::upscale_filter` and `downscale_filter`. Both are
/// `Linear` by default, as in Smithay's GLES renderer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct TextureFilters {
    pub(crate) upscale: TextureFilter,
    pub(crate) downscale: TextureFilter,
}

impl Default for TextureFilters {
    fn default() -> Self {
        Self {
            upscale: TextureFilter::Linear,
            downscale: TextureFilter::Linear,
        }
    }
}

impl TextureFilters {
    /// The filter GL samples with when `src`, turned by `src_transform`, is drawn into
    /// `dst`: the magnification (upscale) filter when no axis shrinks, otherwise the
    /// minification (downscale) filter.
    fn for_draw(
        self,
        src: Size<f64, Buffer>,
        dst: Size<i32, Physical>,
        src_transform: Transform,
    ) -> TextureFilter {
        if shrinks(src, dst, src_transform) {
            self.downscale
        } else {
            self.upscale
        }
    }
}

/// Whether `src`, turned by `src_transform`, drawn into `dst` shrinks on an axis.
fn shrinks(src: Size<f64, Buffer>, dst: Size<i32, Physical>, src_transform: Transform) -> bool {
    let src = src_transform.transform_size(src);
    f64::from(dst.w) < src.w || f64::from(dst.h) < src.h
}

impl FrameSpace {
    /// The operations that `call` draws on the scene (at most two), textures sampled with the
    /// filter that `filters` gives for the draw's scale.
    pub(crate) fn ops<T: Clone>(
        &self,
        call: FrameCall<'_, T>,
        filters: TextureFilters,
    ) -> impl Iterator<Item = DrawOp<T>> + use<T> {
        let ops = match call {
            FrameCall::Clear { color, at } => [clear_op(self, color, at), None],
            FrameCall::Solid { dst, damage, color } => [solid_op(self, dst, damage, color), None],
            FrameCall::Texture {
                tex,
                info,
                src,
                dst,
                damage,
                opaque,
                src_transform,
                alpha,
                color,
            } => {
                let filter = filters.for_draw(src.size, dst.size, src_transform);
                texture_ops(
                    self,
                    tex,
                    info,
                    src,
                    dst,
                    damage,
                    opaque,
                    src_transform,
                    alpha,
                    filter,
                    color,
                )
            }
        };
        ops.into_iter().flatten()
    }
}

/// `Frame::clear`: an unblended fill of `at`.
fn clear_op<T>(
    s: &FrameSpace,
    color: Color32F,
    at: &[Rectangle<i32, Physical>],
) -> Option<DrawOp<T>> {
    let at: Vec<_> = at
        .iter()
        .filter_map(|r| s.visible(rect_from_smithay(*r).ok()?))
        .collect();
    (!at.is_empty()).then(|| DrawOp::Clear {
        color: Premultiplied(color.components()),
        at,
    })
}

/// [`clear_op`] as the first of a test's list of operations.
#[cfg(test)]
pub(crate) fn clear<T>(
    s: &FrameSpace,
    color: Color32F,
    at: &[Rectangle<i32, Physical>],
) -> Vec<DrawOp<T>> {
    clear_op(s, color, at).into_iter().collect()
}

/// `Frame::draw_solid`: a premultiplied fill of `dst` limited to `damage` (relative to `dst`).
fn solid_op<T>(
    s: &FrameSpace,
    dst: Rectangle<i32, Physical>,
    damage: &[Rectangle<i32, Physical>],
    color: Color32F,
) -> Option<DrawOp<T>> {
    let dst = rect_from_smithay(dst).ok()?;
    let damage = s.damage_on(dst, damage);
    let dst = s.onto_framebuffer(dst)?;
    (!damage.is_empty()).then(|| DrawOp::Solid {
        dst,
        damage,
        color: Premultiplied(color.components()),
    })
}

/// `Frame::render_texture_from_to`: the same texture coordinate mapping as Smithay's
/// `build_texture_mat` composed with Y_INVERT, split into opaque and blended parts, its
/// samples read in `color`: a YCbCr decode draws the texture's two planes
/// (`DrawOp::TextureYuv`), any other color the texture. An empty source or texture draws
/// nothing. The blended part comes first.
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors Frame::render_texture_from_to, and the color"
)]
fn texture_ops<T: Clone>(
    s: &FrameSpace,
    tex: T,
    src_info: TextureInfo,
    src: Rectangle<f64, Buffer>,
    dst: Rectangle<i32, Physical>,
    damage: &[Rectangle<i32, Physical>],
    opaque: &[Rectangle<i32, Physical>],
    src_transform: Transform,
    alpha: f32,
    filter: TextureFilter,
    color: TextureColor,
) -> [Option<DrawOp<T>>; 2] {
    if src.size.is_empty() || src_info.size.is_empty() {
        return [None, None];
    }
    let (Ok(src), Ok(dst_physical)) = (buffer_src_from_smithay(src), rect_from_smithay(dst)) else {
        return [None, None];
    };
    let Some(dst_fb) = s.onto_framebuffer(dst_physical) else {
        return [None, None];
    };
    let shrunk = shrinks(
        Size::from((src.width(), src.height())),
        dst.size,
        src_transform,
    );
    let draw = TextureDraw {
        src,
        dst: dst_fb,
        uv_transform: uv_transform(s.output_transform(), src_transform),
        y_invert: src_info.y_invert,
        alpha,
        filter: src_info.sampled_with(filter, shrunk),
        color,
        added_rows: 0,
    };
    // An odd 4:2:0 import's picture is the crop of its image (koke-render).
    let draw = match (
        buffer_size_from_smithay(src_info.size),
        buffer_size_from_smithay(src_info.image),
    ) {
        (Ok(picture), Ok(image)) => draw.within_picture(picture, image),
        _ => draw,
    };
    let yuv = color.ycbcr().is_some();
    let split = OpaqueSplit::new(damage, opaque, src_info.opaque, alpha);
    [(split.blended, true), (split.written, false)].map(|(damage, blend)| {
        if damage.is_empty() {
            return None;
        }
        let damage = s.damage_on(dst_physical, &damage);
        (!damage.is_empty()).then(|| {
            let tex = tex.clone();
            match yuv {
                true => DrawOp::TextureYuv {
                    tex,
                    draw,
                    damage,
                    blend,
                },
                false => DrawOp::Texture {
                    tex,
                    draw,
                    damage,
                    blend,
                },
            }
        })
    })
}

/// The damage of a texture draw split as Smithay's GLES renderer splits it: an opaque
/// texture at full alpha is written everywhere; otherwise only its opaque regions at full
/// alpha are written, and the rest is blended.
struct OpaqueSplit<'d> {
    blended: Cow<'d, [Rectangle<i32, Physical>]>,
    written: Cow<'d, [Rectangle<i32, Physical>]>,
}

impl<'d> OpaqueSplit<'d> {
    fn new(
        damage: &'d [Rectangle<i32, Physical>],
        opaque: &[Rectangle<i32, Physical>],
        texture_opaque: bool,
        alpha: f32,
    ) -> Self {
        const NOTHING: Cow<'_, [Rectangle<i32, Physical>]> = Cow::Borrowed(&[]);
        let full_alpha = alpha >= 1.0;
        if texture_opaque && full_alpha {
            return Self {
                blended: NOTHING,
                written: Cow::Borrowed(damage),
            };
        }
        if !full_alpha || opaque.is_empty() {
            return Self {
                blended: Cow::Borrowed(damage),
                written: NOTHING,
            };
        }
        let blended =
            Rectangle::subtract_rects_many_in_place(damage.to_vec(), opaque.iter().copied());
        let written = if blended.is_empty() {
            Cow::Borrowed(damage)
        } else {
            Cow::Owned(Rectangle::subtract_rects_many_in_place(
                damage.to_vec(),
                blended.iter().copied(),
            ))
        };
        Self {
            blended: Cow::Owned(blended),
            written,
        }
    }
}

/// The source transform that draws on the framebuffer what `src_transform` draws on an
/// output whose wl_output transform is `output`.
fn uv_transform(output: Transform, src_transform: Transform) -> GeomTransform {
    if output == Transform::Normal {
        return transform_from_smithay(src_transform);
    }
    let (output, src) = (
        transform_from_smithay(output),
        transform_from_smithay(src_transform),
    );
    let corners = [(0, 0), (1, 0), (0, 1)];
    GeomTransform::ALL
        .into_iter()
        .find(|&uv| {
            corners
                .into_iter()
                .all(|c| unit_map(uv, unit_map(output, c)) == unit_map(src, c))
        })
        .expect("the eight transforms form a group")
}

/// Where the transform `t` takes the corner `c` of a unit square, as Smithay maps it: a
/// destination corner to a source corner in `build_texture_mat`, and a Physical corner
/// to a framebuffer corner for a wl_output transform.
fn unit_map(t: GeomTransform, (u, v): (u8, u8)) -> (u8, u8) {
    match t {
        GeomTransform::Normal => (u, v),
        GeomTransform::_90 => (v, 1 - u),
        GeomTransform::_180 => (1 - u, 1 - v),
        GeomTransform::_270 => (1 - v, u),
        GeomTransform::Flipped => (1 - u, v),
        GeomTransform::Flipped90 => (v, u),
        GeomTransform::Flipped180 => (u, 1 - v),
        GeomTransform::Flipped270 => (1 - v, 1 - u),
    }
}

/// `op` (a plane or a mesh of a user's surface, as `FrameSpace::plane` and `FrameSpace::mesh`
/// make them) drawn by the user's shader `shade`, `second` at binding 1; any other operation
/// as it is.
pub(crate) fn user_draw<T>(
    op: DrawOp<T>,
    second: koke_render::ops::UserSecond<T>,
    shade: &crate::elements::effect::UserShade,
) -> DrawOp<T> {
    use koke_render::ops::{UserDraw, UserSurface};
    let (tex, surface, damage) = match op {
        DrawOp::Plane { tex, draw, damage } => (tex, UserSurface::Plane(draw), damage),
        DrawOp::Mesh { tex, draw, damage } => (tex, UserSurface::Mesh(draw), damage),
        other => return other,
    };
    DrawOp::User {
        tex,
        second,
        draw: UserDraw {
            pipeline: shade.pipeline,
            surface,
            time: shade.time,
            scale: shade.scale,
            size: shade.size,
            values: shade.values,
        },
        damage,
    }
}

/// What a plane draws its texture with: the texture, what the draw needs to know about it,
/// and how much of it, turned how (`EffectOps::draw_plane`'s [`PlaneTexture`] resolved).
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
    )
)]
#[derive(Clone, Debug)]
pub(crate) struct PlaneSource<T> {
    pub(crate) tex: T,
    pub(crate) info: TextureInfo,
    pub(crate) src: Rectangle<f64, Buffer>,
    pub(crate) src_transform: Transform,
}

#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
    )
)]
impl<T> PlaneSource<T> {
    /// The source of `texture`, drawn with `tex` (its resolved texture) of `info`.
    pub(crate) fn of<U>(texture: PlaneTexture<'_, U>, tex: T, info: TextureInfo) -> Self {
        Self {
            tex,
            info,
            src: texture.src,
            src_transform: texture.transform,
        }
    }
}

#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
    )
)]
impl FrameSpace {
    /// `EffectOps::begin_pieces`: `pieces` on the framebuffer.
    pub(crate) fn pieces(&self, pieces: &[Piece]) -> Option<Vec<RenderPiece>> {
        let physical = self.physical_map()?;
        let on_framebuffer = |piece: &Piece| {
            let [a, b, c, d] = piece.part.map(|p| physical.map(p).ok());
            Some(RenderPiece {
                part: [a?, b?, c?, d?],
                map: framebuffer_homography(&physical, &piece.map)?,
            })
        };
        pieces.iter().map(on_framebuffer).collect()
    }

    /// The map of output-physical points onto the framebuffer.
    pub(crate) fn physical_map(&self) -> Option<Homography<OutputPhysical, Framebuffer>> {
        let size = self.output()?.size();
        let physical = GeomSize::new(f64::from(size.w()), f64::from(size.h())).ok()?;
        Some(transform_from_smithay(self.output_transform()).physical_to_framebuffer(physical))
    }

    /// `area` on the framebuffer: its rectangle mapped (one of the eight transforms maps a
    /// rectangle onto a rectangle), each radius at the corner its corner lands on.
    fn rounded_rect(
        map: &Homography<OutputPhysical, Framebuffer>,
        area: &RoundedArea,
    ) -> Option<RoundedRect> {
        let quad = map.project(area.rect).ok()?;
        let rect = quad.bounds();
        let mut radii = [0.0; 4];
        for (corner, radius) in quad.corners().into_iter().zip(area.radii.0) {
            let left = (corner.x() - rect.left()).abs() <= (corner.x() - rect.right()).abs();
            let top = (corner.y() - rect.top()).abs() <= (corner.y() - rect.bottom()).abs();
            let index = match (left, top) {
                (true, true) => 0,
                (false, true) => 1,
                (false, false) => 2,
                (true, false) => 3,
            };
            radii[index] = radius;
        }
        Some(RoundedRect {
            rect,
            radii: CornerRadii(radii),
        })
    }

    /// The place of `effect`'s plane on the framebuffer, and its projected size on the output
    /// (for the filter); `None` if the plane is not drawn (warned once, at debug).
    fn plane_place(&self, effect: &PlaneEffect) -> Option<(PlanePlace, Size<i32, Physical>)> {
        let projected = match effect.projected() {
            Ok(projected) => projected,
            Err(e) => {
                static DROPPED: Once = Once::new();
                DROPPED.call_once(|| tracing::debug!("a plane is not drawn: {e} (told once)"));
                return None;
            }
        };
        let place = if self.render_transform == Transform::Normal {
            self.output()?;
            let transform = if effect.transform.is_identity() {
                Homography::identity()
            } else {
                Homography::from_rows(effect.transform.rows())
            };
            PlanePlace {
                plane: retag_rect_f64(effect.area.rect)?,
                transform,
                radii: CornerRadii(effect.area.radii.0),
            }
        } else {
            let map = self.physical_map()?;
            let back = map.inverse()?;
            let rounded = Self::rounded_rect(&map, &effect.area)?;
            PlanePlace {
                plane: rounded.rect,
                transform: back.then(&effect.transform).then(&map),
                radii: rounded.radii,
            }
        };
        let size = projected.round_out().ok()?.size();
        Some((place, (size.w(), size.h()).into()))
    }

    /// The sampling of `source` on a plane of this frame.
    pub(crate) fn sampling<T>(&self, source: &PlaneSource<T>) -> Option<Sampling> {
        if source.src.size.is_empty() || source.info.size.is_empty() {
            return None;
        }
        Some(Sampling {
            src: buffer_src_from_smithay(source.src).ok()?,
            uv_transform: uv_transform(self.output_transform(), source.src_transform),
            y_invert: source.info.y_invert,
        })
    }

    /// [`FrameSpace::plane_op`] as the list a layer or a thumbnail draws.
    pub(crate) fn plane<T>(
        &self,
        source: PlaneSource<T>,
        effect: &PlaneEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        filters: TextureFilters,
    ) -> Vec<DrawOp<T>> {
        let op = self.plane_op(source, effect, dst, damage, filters);
        op.into_iter().collect()
    }

    /// `EffectOps::draw_plane`: the texture of `source` on `effect`'s plane, sampled with the
    /// filter that `filters` gives for the plane's projected size, limited to `damage`
    /// (relative to `dst`).
    pub(crate) fn plane_op<T>(
        &self,
        source: PlaneSource<T>,
        effect: &PlaneEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        filters: TextureFilters,
    ) -> Option<DrawOp<T>> {
        let (place, size) = self.plane_place(effect)?;
        let sampling = self.sampling(&source)?;
        let damage = self.damage_on_dst(dst, damage);
        if damage.is_empty() {
            return None;
        }
        let filter = filters.for_draw(source.src.size, size, source.src_transform);
        let shrunk = shrinks(source.src.size, size, source.src_transform);
        Some(DrawOp::Plane {
            tex: source.tex,
            draw: PlaneDraw {
                sampling,
                place,
                tint: Premultiplied(effect.tint),
                filter: source.info.sampled_with(filter, shrunk),
                color: effect.color,
            },
            damage,
        })
    }

    /// `EffectOps::draw_crossfade`: as [`FrameSpace::plane`], from `old` to `new` at `t`
    /// (both sampled with the filter of `new`'s scale).
    #[expect(
        clippy::too_many_arguments,
        reason = "two sources, the mix and the plane"
    )]
    pub(crate) fn crossfade<T>(
        &self,
        old: PlaneSource<T>,
        new: PlaneSource<T>,
        t: f32,
        effect: &PlaneEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        filters: TextureFilters,
    ) -> Option<DrawOp<T>> {
        let (place, size) = self.plane_place(effect)?;
        let (old_sampling, new_sampling) = (self.sampling(&old)?, self.sampling(&new)?);
        let damage = self.damage_on_dst(dst, damage);
        if damage.is_empty() {
            return None;
        }
        let filter = filters.for_draw(new.src.size, size, new.src_transform);
        let filter = new
            .info
            .sampled_with(filter, shrinks(new.src.size, size, new.src_transform));
        Some(DrawOp::Crossfade {
            old: old.tex,
            new: new.tex,
            draw: CrossfadeDraw {
                old: old_sampling,
                new: new_sampling,
                place,
                t,
                tint: Premultiplied(effect.tint),
                filter,
                adapt: effect.color.adapt,
            },
            damage,
        })
    }

    /// [`FrameSpace::mesh_op`] as the list a layer draws.
    pub(crate) fn mesh<T>(
        &self,
        source: PlaneSource<T>,
        effect: &MeshEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        filters: TextureFilters,
    ) -> Vec<DrawOp<T>> {
        let op = self.mesh_op(source, effect, dst, damage, filters);
        op.into_iter().collect()
    }

    /// `EffectOps::draw_mesh`: the texture of `source` stretched over `effect`'s surface,
    /// mapped onto the framebuffer by the output's transform (the surface's parameters keep
    /// the plane's own orientation, so the texture is sampled as its own transform says),
    /// sampled with the filter that `filters` gives for the surface's reach, limited to
    /// `damage` (relative to `dst`).
    pub(crate) fn mesh_op<T>(
        &self,
        source: PlaneSource<T>,
        effect: &MeshEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        filters: TextureFilters,
    ) -> Option<DrawOp<T>> {
        let map = self.physical_map()?;
        let [row0, row1, _] = map.rows();
        let onto = Affine2::<Framebuffer>::from_rows([row0, row1]);
        let surface = effect.surface().mapped(&onto);
        let reach = surface.bounds()?.round_out().ok()?;
        let size = GeomSize::<f64, Framebuffer>::new(effect.size.w(), effect.size.h()).ok()?;
        if source.src.size.is_empty() || source.info.size.is_empty() || size.is_empty() {
            return None;
        }
        let src = buffer_src_from_smithay(source.src).ok()?;
        let damage = self.damage_on_dst(dst, damage);
        if damage.is_empty() {
            return None;
        }
        let reach = Size::from((reach.width(), reach.height()));
        let filter = filters.for_draw(source.src.size, reach, source.src_transform);
        Some(DrawOp::Mesh {
            tex: source.tex,
            draw: MeshDraw {
                sampling: Sampling {
                    src,
                    uv_transform: uv_transform(Transform::Normal, source.src_transform),
                    y_invert: source.info.y_invert,
                },
                surface,
                size,
                radii: CornerRadii(effect.radii.0),
                tint: Premultiplied(effect.tint),
                filter: render_filter(filter),
                adapt: effect.adapt,
            },
            damage,
        })
    }

    /// `EffectOps::draw_sdf`: `shape` on the framebuffer, limited to `damage` (relative to
    /// `dst`).
    pub(crate) fn sdf<T>(
        &self,
        shape: &SdfShape,
        place: &ShapePlace,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Option<DrawOp<T>> {
        let (scene_map, clip, shape) = if self.render_transform == Transform::Normal {
            self.output()?;
            let scene_map = if place.map.is_identity() {
                Homography::identity()
            } else {
                Homography::from_rows(place.map.rows())
            };
            let clip = match &place.clip {
                Some(clip) => Some(retag_rect_f64(*clip)?),
                None => None,
            };
            let color = |c: &Color32F| Premultiplied(c.components());
            let area = |a: &RoundedArea| {
                retag_rect_f64(a.rect).map(|rect| RoundedRect {
                    rect,
                    radii: CornerRadii(a.radii.0),
                })
            };
            let shape = match shape {
                SdfShape::Fill { area: a, color: c } => area(a).map(|shape| RenderShape::Fill {
                    shape,
                    color: color(c),
                }),
                SdfShape::Border {
                    area: a,
                    width,
                    color: c,
                } => area(a).map(|shape| RenderShape::Border {
                    shape,
                    width: *width,
                    color: color(c),
                }),
                SdfShape::Shadow {
                    area: a,
                    sigma,
                    color: c,
                    cutout,
                } => area(a).and_then(|shape| {
                    let cutout = match cutout {
                        Some(cut) => Some(area(cut)?),
                        None => None,
                    };
                    Some(RenderShape::Shadow {
                        shape,
                        sigma: *sigma,
                        color: color(c),
                        cutout,
                    })
                }),
                SdfShape::Segment {
                    from,
                    to,
                    width,
                    color: c,
                } => Some(RenderShape::Segment {
                    from: Point::new(from.x(), from.y()),
                    to: Point::new(to.x(), to.y()),
                    width: *width,
                    color: color(c),
                }),
            }?;
            (scene_map, clip, shape)
        } else {
            let map = self.physical_map()?;
            let scene_map = framebuffer_homography(&map, &place.map)?;
            let clip = match &place.clip {
                Some(clip) => Some(map.project(*clip).ok()?.bounds()),
                None => None,
            };
            let color = |c: &Color32F| Premultiplied(c.components());
            let area = |a: &RoundedArea| Self::rounded_rect(&map, a);
            let shape = match shape {
                SdfShape::Fill { area: a, color: c } => area(a).map(|shape| RenderShape::Fill {
                    shape,
                    color: color(c),
                }),
                SdfShape::Border {
                    area: a,
                    width,
                    color: c,
                } => area(a).map(|shape| RenderShape::Border {
                    shape,
                    width: *width,
                    color: color(c),
                }),
                SdfShape::Shadow {
                    area: a,
                    sigma,
                    color: c,
                    cutout,
                } => area(a).and_then(|shape| {
                    let cutout = match cutout {
                        Some(cut) => Some(area(cut)?),
                        None => None,
                    };
                    Some(RenderShape::Shadow {
                        shape,
                        sigma: *sigma,
                        color: color(c),
                        cutout,
                    })
                }),
                SdfShape::Segment {
                    from,
                    to,
                    width,
                    color: c,
                } => map
                    .map(*from)
                    .ok()
                    .zip(map.map(*to).ok())
                    .map(|(from, to)| RenderShape::Segment {
                        from,
                        to,
                        width: *width,
                        color: color(c),
                    }),
            }?;
            (scene_map, clip, shape)
        };
        let damage = self.damage_on_dst(dst, damage);
        (!damage.is_empty() && shape.scene_bounds(&scene_map, clip).is_some()).then(|| {
            DrawOp::Sdf {
                shape,
                map: scene_map,
                clip,
                damage,
            }
        })
    }

    /// `EffectOps::draw_sky`: `tex` seen over `dst` as `look` says of the output's points,
    /// limited to `damage` (relative to `dst`).
    pub(crate) fn sky<T>(
        &self,
        tex: T,
        look: &SkyLook,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Option<DrawOp<T>> {
        let back = self.physical_map()?.inverse()?.rows();
        let view = look
            .view
            .map(|row| [0, 1, 2].map(|c| (0..3).map(|k| row[k] * back[k][c]).sum()));
        let damage = self.damage_on_dst(dst, damage);
        if damage.is_empty() {
            return None;
        }
        Some(DrawOp::Sky {
            tex,
            draw: SkyDraw {
                dst: self.onto_framebuffer(rect_from_smithay(dst).ok()?)?,
                view,
                wrap: look.wrap,
                alpha: look.alpha,
            },
            damage,
        })
    }

    /// `ScanoutOps::draw_on_scanout`: as [`FrameSpace::sdf`], where the shape lies.
    pub(crate) fn shape_on_scanout<T>(
        &self,
        shape: &SdfShape,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Option<ScanoutOp<T>> {
        match self.sdf::<()>(shape, &ShapePlace::identity(), dst, damage)? {
            DrawOp::Sdf {
                shape,
                map,
                clip,
                damage,
            } => Some(ScanoutOp::Shape {
                shape,
                map,
                clip,
                damage,
            }),
            _ => None,
        }
    }

    /// `ScanoutOps::draw_texture_on_scanout`: `tex` upright on the output at `place` (its
    /// size), within the damage of the element at `dst`.
    pub(crate) fn texture_on_scanout<T>(
        &self,
        tex: T,
        place: Rectangle<i32, Physical>,
        tint: Color32F,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Option<ScanoutOp<T>> {
        let damage = self.damage_on_dst(dst, damage);
        if damage.is_empty() {
            return None;
        }
        Some(ScanoutOp::Texture {
            tex,
            dst: self.onto_framebuffer(rect_from_smithay(place).ok()?)?,
            uv_transform: uv_transform(self.output_transform(), Transform::Normal),
            tint: Premultiplied(tint.components()),
            damage,
        })
    }

    /// Damage relative to `dst`, made absolute and clipped to `dst` and the output, on the
    /// framebuffer; empty if `dst` cannot be represented.
    fn damage_on_dst(
        &self,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Vec<Rect<i32, Framebuffer>> {
        rect_from_smithay(dst)
            .map(|dst| self.damage_on(dst, damage))
            .unwrap_or_default()
    }
}

/// Re-tags an output-physical rectangle as framebuffer space under `Transform::Normal`.
fn retag_rect_i32(r: Rect<i32, OutputPhysical>) -> Option<Rect<i32, Framebuffer>> {
    Rect::from_edges(r.left(), r.top(), r.right(), r.bottom()).ok()
}

/// Re-tags a floating output-physical rectangle as framebuffer space under `Transform::Normal`.
fn retag_rect_f64(r: Rect<f64, OutputPhysical>) -> Option<Rect<f64, Framebuffer>> {
    Rect::from_edges(r.left(), r.top(), r.right(), r.bottom()).ok()
}

/// `shape_map` (of the output's physical space) as the same map of the framebuffer that
/// `physical` (an affine map: one of the eight transforms) turns the output into: the
/// identity stays the identity. `None` if `physical` does not invert.
fn framebuffer_homography(
    physical: &Homography<OutputPhysical, Framebuffer>,
    shape_map: &Homography<OutputPhysical, OutputPhysical>,
) -> Option<Homography<Framebuffer, Framebuffer>> {
    if shape_map.is_identity() {
        return Some(Homography::identity());
    }
    Some(physical.inverse()?.then(shape_map).then(physical))
}

/// koke-render's filter of Smithay's.
fn render_filter(filter: TextureFilter) -> Filter {
    match filter {
        TextureFilter::Nearest => Filter::Nearest,
        TextureFilter::Linear => Filter::Linear,
    }
}

impl FrameSpace {
    /// `EffectOps::capture_backdrop`: the part of `region` on the output, on the
    /// framebuffer; an empty rectangle (a capture of nothing) if none.
    pub(crate) fn capture_region(
        &self,
        region: Rectangle<i32, Physical>,
    ) -> Rect<i32, Framebuffer> {
        rect_from_smithay(region)
            .ok()
            .and_then(|r| self.visible(r))
            .unwrap_or_else(|| Rect::from_size(koke_geom::Size::new(0, 0).expect("an empty size")))
    }

    /// `EffectOps::draw_backdrop` of a backdrop that draws `area` of the scene: `dst` on the
    /// framebuffer (whole, as a solid's), and `damage` (relative to `dst`) made absolute and
    /// clipped to `dst`, the output and `area`. `None` if that leaves nothing to draw.
    pub(crate) fn backdrop_draw(
        &self,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        area: Rect<i32, Framebuffer>,
    ) -> Option<BackdropPlace> {
        let dst = rect_from_smithay(dst).ok()?;
        let mut damage = self.damage_on(dst, damage);
        clip_damage(&mut damage, &area);
        let dst = self.onto_framebuffer(dst)?;
        (!damage.is_empty()).then_some(BackdropPlace { dst, damage })
    }
}

/// Limits `damage` to `area`; what does not reach it goes.
pub(crate) fn clip_damage(damage: &mut Vec<Rect<i32, Framebuffer>>, area: &Rect<i32, Framebuffer>) {
    damage.retain_mut(|d| {
        let within = d.intersection(area).filter(|d| !d.is_empty());
        within.map(|within| *d = within).is_some()
    });
}

/// Where a backdrop draw lands on the framebuffer: the `dst` and `damage` of its
/// `DrawOp::Backdrop`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BackdropPlace {
    pub(crate) dst: Rect<i32, Framebuffer>,
    pub(crate) damage: Vec<Rect<i32, Framebuffer>>,
}

/// An effect of the elements as koke-render's: the one place they are converted (ADR-003
/// decision 1).
pub(crate) fn backdrop_effect(effect: BackdropEffect) -> RenderEffect {
    match effect {
        BackdropEffect::Copy => RenderEffect::Copy,
        BackdropEffect::Invert => RenderEffect::Invert,
    }
}

/// The rectangles `op` draws on the scene.
pub(crate) fn drawn_rects<T>(op: &DrawOp<T>) -> impl Iterator<Item = Rect<i32, Framebuffer>> {
    op.damage().iter().copied()
}

/// A frame recorded by the testkit's `RecordingRenderer`, converted as the adapter converts
/// its calls: textures sampled with `filters` and represented by `texture(recorded
/// texture)`.
///
/// # Panics
/// If the frame holds a backdrop operation: a backdrop's key comes only from koke-render's
/// `FrameRecorder::capture` on the GPU path, so `replay` does not model them (planes,
/// crossfades and shapes it does). Nor does it model the cursor's tile: a frame that draws
/// a cursor panics too.
#[cfg(test)]
pub(crate) fn replay<T: Clone>(
    frame: &crate::testkit::recording::RecordedFrame,
    filters: TextureFilters,
    mut texture: impl FnMut(&crate::testkit::recording::RecordingTexture) -> T,
) -> Vec<DrawOp<T>> {
    use crate::testkit::recording::{RecordedOp, RecordingTexture};
    use smithay::backend::renderer::Texture as _;

    let space = FrameSpace {
        output_size: frame.output_size,
        render_transform: frame.transform,
    };
    let source = |recorded: &RecordingTexture,
                  src,
                  src_transform,
                  texture: &mut dyn FnMut(&RecordingTexture) -> T| PlaneSource {
        tex: texture(recorded),
        info: TextureInfo::new(recorded.size(), recorded.format(), recorded.y_invert()),
        src,
        src_transform,
    };
    frame
        .ops
        .iter()
        .flat_map(|op| {
            let call = match op {
                RecordedOp::Plane {
                    texture: recorded,
                    src,
                    src_transform,
                    effect,
                    dst,
                    damage,
                } => {
                    let s = source(recorded, *src, *src_transform, &mut texture);
                    return [space.plane_op(s, effect, *dst, damage, filters), None];
                }
                RecordedOp::Crossfade {
                    old,
                    new,
                    t,
                    effect,
                    dst,
                    damage,
                } => {
                    let old = source(&old.0, old.1, old.2, &mut texture);
                    let new = source(&new.0, new.1, new.2, &mut texture);
                    return [
                        space.crossfade(old, new, *t, effect, *dst, damage, filters),
                        None,
                    ];
                }
                RecordedOp::Mesh {
                    texture: recorded,
                    src,
                    src_transform,
                    effect,
                    dst,
                    damage,
                } => {
                    let s = source(recorded, *src, *src_transform, &mut texture);
                    return [space.mesh_op(s, effect, *dst, damage, filters), None];
                }
                RecordedOp::Sdf {
                    shape,
                    place,
                    dst,
                    damage,
                } => return [space.sdf(shape, place, *dst, damage), None],
                RecordedOp::Sky {
                    texture: recorded,
                    look,
                    dst,
                    damage,
                } => return [space.sky(texture(recorded), look, *dst, damage), None],
                RecordedOp::Clear { color, at } => FrameCall::Clear { color: *color, at },
                RecordedOp::Solid { dst, damage, color } => FrameCall::Solid {
                    dst: *dst,
                    damage,
                    color: *color,
                },
                RecordedOp::Texture {
                    texture: recorded,
                    src,
                    dst,
                    damage,
                    opaque_regions,
                    src_transform,
                    alpha,
                } => FrameCall::Texture {
                    tex: texture(recorded),
                    info: TextureInfo::new(recorded.size(), recorded.format(), recorded.y_invert()),
                    src: *src,
                    dst: *dst,
                    damage,
                    opaque: opaque_regions,
                    src_transform: *src_transform,
                    alpha: *alpha,
                    color: TextureColor::BLEND_SPACE,
                },
                RecordedOp::SurfaceColor {
                    texture: recorded,
                    src,
                    dst,
                    damage,
                    opaque_regions,
                    src_transform,
                    alpha,
                    color,
                } => FrameCall::Texture {
                    tex: texture(recorded),
                    info: TextureInfo::new(recorded.size(), recorded.format(), recorded.y_invert()),
                    src: *src,
                    dst: *dst,
                    damage,
                    opaque: opaque_regions,
                    src_transform: *src_transform,
                    alpha: *alpha,
                    color: *color,
                },
                other => panic!("{other:?} cannot be replayed by the adapter"),
            };
            let mut ops = space.ops(call, filters);
            [ops.next(), ops.next()]
        })
        .flatten()
        .collect()
}

#[cfg(test)]
mod tests {
    use koke_geom::{Framebuffer, Rect};
    use koke_render::ops::{DrawOp, Filter, Premultiplied};
    use smithay::backend::renderer::{Color32F, TextureFilter};
    use smithay::utils::{Buffer, Physical, Rectangle, Size, Transform};

    use super::*;

    /// The operations of `Frame::draw_solid` as a list.
    fn solid<T>(
        s: &FrameSpace,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        color: Color32F,
    ) -> Vec<DrawOp<T>> {
        solid_op(s, dst, damage, color).into_iter().collect()
    }

    /// The operations of `Frame::render_texture_from_to` as a list.
    #[expect(clippy::too_many_arguments, reason = "those of `texture_ops`")]
    fn texture<T: Clone>(
        s: &FrameSpace,
        tex: T,
        info: TextureInfo,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque: &[Rectangle<i32, Physical>],
        src_transform: Transform,
        alpha: f32,
        filter: TextureFilter,
        color: TextureColor,
    ) -> Vec<DrawOp<T>> {
        let ops = texture_ops(
            s,
            tex,
            info,
            src,
            dst,
            damage,
            opaque,
            src_transform,
            alpha,
            filter,
            color,
        );
        ops.into_iter().flatten().collect()
    }

    const TRANSFORMS: [Transform; 8] = [
        Transform::Normal,
        Transform::_90,
        Transform::_180,
        Transform::_270,
        Transform::Flipped,
        Transform::Flipped90,
        Transform::Flipped180,
        Transform::Flipped270,
    ];

    const RED: Color32F = Color32F::new(0.5, 0.0, 0.0, 0.5);

    /// Under every output transform a piece is drawn on the framebuffer where it is on the
    /// output, turned, whole: its corners and its middle.
    #[test]
    fn pieces_turn_with_the_output() {
        let piece = Piece {
            part: [(10.0, 5.0), (70.0, 8.0), (12.0, 55.0), (66.0, 60.0)]
                .map(|(x, y)| Point::new(x, y)),
            map: Homography::from_rows([[0.9, 0.1, 4.0], [-0.05, 1.1, 7.0], [1e-3, 2e-4, 1.0]]),
        };
        for t in TRANSFORMS {
            let s = FrameSpace {
                output_size: (300, 200).into(),
                render_transform: t,
            };
            let physical = s.physical_map().expect("a map");
            let drawn = s.pieces(&[piece]).expect("pieces");
            let [on_framebuffer] = &drawn[..] else {
                panic!("{t:?}: {drawn:?}");
            };
            let middle = Point::new(40.0, 32.0);
            let points = piece.part.into_iter().chain([middle]);
            let mapped = (on_framebuffer.part.into_iter())
                .chain([physical.map(middle).expect("on the framebuffer")]);
            for (p, q) in points.zip(mapped) {
                let seen = piece.map.map(p).expect("seen");
                let seen = physical.map(seen).expect("on the framebuffer");
                let drawn = on_framebuffer.map.map(q).expect("drawn");
                assert!(
                    (drawn.x() - seen.x()).hypot(drawn.y() - seen.y()) < 1e-9,
                    "{t:?}: {drawn:?} for {seen:?}"
                );
            }
        }
    }

    /// The output shows each direction of the sky at the same point, whichever of the eight
    /// ways it is turned.
    #[test]
    fn a_turned_output_sees_the_same_sky() {
        let look = SkyLook {
            view: [[0.02, 0.001, -0.9], [0.0, 0.03, -0.6], [-0.004, 0.002, 1.0]],
            wrap: koke_render::ops::SkyWrap::Around,
            alpha: 0.5,
        };
        let upright = SkyDraw {
            dst: fb(0, 0, 60, 60),
            view: look.view,
            wrap: look.wrap,
            alpha: look.alpha,
        };
        let image = GeomSize::new(361, 180).unwrap();
        for t in TRANSFORMS {
            let s = space(t);
            let place = phys(0, 0, 60, 60);
            let Some(DrawOp::Sky { tex, draw, damage }) = s.sky(7u32, &look, place, &[place])
            else {
                panic!("{t:?}: a sky");
            };
            assert_eq!((tex, draw.wrap, draw.alpha), (7, look.wrap, look.alpha));
            let whole = s.onto_framebuffer(rect_from_smithay(place).unwrap());
            assert_eq!(Some(draw.dst), whole, "{t:?}");
            assert_eq!(damage, s.damage_on_dst(place, &[place]), "{t:?}");
            let map = s.physical_map().expect("a map");
            for (x, y) in [(0.5, 0.5), (59.5, 0.5), (12.5, 40.5), (30.0, 30.0)] {
                let there = map.map(koke_geom::Point::new(x, y)).expect("a point");
                let seen = draw.texture_point(there, image).expect("a direction");
                let expected = upright.texture_point(koke_geom::Point::new(x, y), image);
                let expected = expected.expect("a direction");
                let off = (seen.x() - expected.x()).hypot(seen.y() - expected.y());
                assert!(off < 1e-6, "{t:?} at ({x}, {y}): {seen:?} for {expected:?}");
            }
        }
    }

    /// A panel's text keeps upright and texel for pixel on an output of each of the eight
    /// transforms: a texel of its corner goes where the output shows that corner.
    #[test]
    fn a_scanout_texture_lands_where_the_output_shows_it() {
        let place = Rectangle::<i32, Physical>::new((10, 5).into(), (20, 8).into());
        let panel = Rectangle::<i32, Physical>::new((4, 2).into(), (40, 30).into());
        let whole = [Rectangle::from_size(panel.size)];
        for t in TRANSFORMS {
            let s = space(t);
            let Some(ScanoutOp::Texture {
                dst,
                uv_transform,
                damage,
                tint,
                ..
            }) = s.texture_on_scanout(7u32, place, RED, panel, &whole)
            else {
                panic!("{t:?}: a texture");
            };
            assert_eq!(tint.0, RED.components());
            let expected = s.onto_framebuffer(rect_from_smithay(place).unwrap());
            assert_eq!(Some(dst), expected, "{t:?}");
            assert_eq!(damage, s.damage_on_dst(panel, &whole), "{t:?}");
            let turned = matches!(
                t,
                Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270
            );
            let size = if turned { (8, 20) } else { (20, 8) };
            assert_eq!((dst.width(), dst.height()), size, "{t:?}: texel for pixel");
            let as_surface = texture(
                &s,
                7u32,
                TextureInfo::new((20, 8).into(), None, false),
                Rectangle::from_size((20., 8.).into()),
                place,
                &[Rectangle::from_size(place.size)],
                &[],
                Transform::Normal,
                1.,
                TextureFilter::Nearest,
                TextureColor::BLEND_SPACE,
            );
            let [DrawOp::Texture { draw, .. }] = &as_surface[..] else {
                panic!("{as_surface:?}");
            };
            assert_eq!((draw.dst, draw.uv_transform), (dst, uv_transform), "{t:?}");
            let none: Option<ScanoutOp<u32>> = s.texture_on_scanout(7, place, RED, panel, &[]);
            assert!(none.is_none());
        }
    }

    /// m4-plan E3, E5: a mesh is drawn on the framebuffer where the output shows it, under
    /// each of the eight transforms: its surface's points are the output's map of the
    /// element's, the texture keeps its own orientation over the surface's parameters, and
    /// the damage is clipped to the output.
    #[test]
    fn a_mesh_lands_on_the_framebuffer_where_the_output_shows_it() {
        use crate::elements::effect::{MeshEffect, MeshPart, MeshShape, Radii};
        let pt = |x: f64, y: f64| Point::<f64, OutputPhysical>::new(x, y);
        let bent: [Point<f64, OutputPhysical>; 16] = std::array::from_fn(|k| {
            let (i, j) = ((k % 4) as f64, (k / 4) as f64);
            pt(10.0 + 12.0 * i + j, 5.0 + 9.0 * j - i)
        });
        let rect = |l, t, r, b| Rect::<f64, OutputPhysical>::from_edges(l, t, r, b).unwrap();
        let shapes = [
            MeshShape::Bezier(bent),
            MeshShape::Squeeze {
                from: rect(10.0, 5.0, 70.0, 40.0),
                to: rect(48.0, 59.0, 52.0, 60.0),
                t: 0.5,
                leads: koke_render::ops::SqueezeLead::Bottom,
            },
        ];
        // Where the shape lies, and placed as a turned window that slides is (CP-M4-4 R1-1).
        let placements = [
            Affine2::identity(),
            Affine2::rotation(0.3)
                .about(pt(40.0, 22.0))
                .then(&Affine2::translation(5.0, -3.0)),
        ];
        let cases = shapes
            .into_iter()
            .flat_map(|shape| placements.map(|placed| (shape, placed)));
        for t in TRANSFORMS {
            let frame = space(t);
            let map = frame.physical_map().expect("a map");
            for (shape, placed) in cases.clone() {
                let effect = MeshEffect {
                    shape,
                    map: placed,
                    part: MeshPart {
                        u: [-0.1, 1.0],
                        v: [0.0, 1.2],
                    },
                    size: GeomSize::new(66.0, 42.0).unwrap(),
                    radii: Radii::SQUARE,
                    tint: [1.0; 4],
                    adapt: None,
                };
                let source = PlaneSource {
                    tex: 7u32,
                    info: info(66, 42, false),
                    src: whole(66.0, 42.0),
                    src_transform: Transform::Flipped90,
                };
                let dst = phys(0, 0, 200, 200);
                let ops = frame.mesh(source, &effect, dst, &[dst], TextureFilters::default());
                let [DrawOp::Mesh { tex, draw, damage }] = &ops[..] else {
                    panic!("{t:?} {shape:?}: {ops:?}");
                };
                assert_eq!(*tex, 7);
                assert_eq!(
                    draw.sampling.uv_transform,
                    GeomTransform::Flipped90,
                    "{t:?}: the texture's own orientation"
                );
                let own = effect.surface();
                let lying = MeshEffect {
                    map: Affine2::identity(),
                    adapt: None,
                    ..effect
                }
                .surface();
                for (u, v) in [(0.0, 0.0), (1.0, 0.0), (0.4, 0.8), (1.0, 1.0)] {
                    let at = own.point(u, v);
                    let lies = lying.point(u, v);
                    let placed_at = placed.map(pt(lies.x(), lies.y()));
                    assert!(
                        (at.x() - placed_at.x()).abs() < 1e-9
                            && (at.y() - placed_at.y()).abs() < 1e-9,
                        "{shape:?} placed at {u} {v}: {at:?} != {placed_at:?}"
                    );
                    let want = map.map(pt(at.x(), at.y())).expect("affine");
                    let got = draw.surface.point(u, v);
                    assert!(
                        (got.x() - want.x()).abs() < 1e-9 && (got.y() - want.y()).abs() < 1e-9,
                        "{t:?} {shape:?} at {u} {v}: {got:?} != {want:?}"
                    );
                }
                let size = frame.output_size;
                assert_eq!(damage, &vec![fb(0, 0, size.w, size.h)], "{t:?}");
            }
        }
    }

    /// A 100x60 mode rendered with the render transform `t`.
    fn space(t: Transform) -> FrameSpace {
        FrameSpace {
            output_size: (100, 60).into(),
            render_transform: t,
        }
    }

    fn fb(x: i32, y: i32, w: i32, h: i32) -> Rect<i32, Framebuffer> {
        Rect::from_edges(x, y, x + w, y + h).expect("a valid rectangle")
    }

    fn phys(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    fn info(w: i32, h: i32, opaque: bool) -> TextureInfo {
        TextureInfo {
            size: (w, h).into(),
            image: (w, h).into(),
            y_invert: false,
            opaque,
            mip_chain: false,
        }
    }

    fn whole(w: f64, h: f64) -> Rectangle<f64, Buffer> {
        Rectangle::from_size((w, h).into())
    }

    fn draw_texture(
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque: &[Rectangle<i32, Physical>],
        texture_opaque: bool,
        alpha: f32,
    ) -> Vec<DrawOp<u32>> {
        texture(
            &space(Transform::Normal),
            7,
            info(20, 10, texture_opaque),
            whole(20.0, 10.0),
            dst,
            damage,
            opaque,
            Transform::Normal,
            alpha,
            TextureFilter::Nearest,
            TextureColor::BLEND_SPACE,
        )
    }

    /// dog3: a texture whose image is larger than its picture (an odd 4:2:0 import) is
    /// drawn by the picture's crop: scaled, its src keeps half a texel off the added column
    /// and row; 1:1 it is the picture.
    #[test]
    fn an_odd_import_draws_its_picture_only() {
        let src = |ops: &[DrawOp<u32>]| match &ops[0] {
            DrawOp::Texture { draw, .. } => (
                draw.src.left(),
                draw.src.top(),
                draw.src.right(),
                draw.src.bottom(),
            ),
            other => panic!("expected a texture op, got {other:?}"),
        };
        let odd = TextureInfo {
            image: (854, 480).into(),
            ..info(853, 479, true)
        };
        let draw = |dst: Rectangle<i32, Physical>| {
            texture(
                &space(Transform::Normal),
                7,
                odd,
                whole(853.0, 479.0),
                dst,
                &[dst],
                &[],
                Transform::Normal,
                1.0,
                TextureFilter::Linear,
                TextureColor::BLEND_SPACE,
            )
        };
        assert_eq!(src(&draw(phys(0, 0, 1280, 720))), (0.0, 0.0, 852.5, 478.5));
        assert_eq!(src(&draw(phys(0, 0, 853, 479))), (0.0, 0.0, 853.0, 479.0));
    }

    /// The damage rectangles and the blend flag of each texture op.
    fn texture_damage(ops: &[DrawOp<u32>]) -> Vec<(Vec<Rect<i32, Framebuffer>>, bool)> {
        ops.iter()
            .map(|op| match op {
                DrawOp::Texture { damage, blend, .. } => (damage.clone(), *blend),
                other => panic!("expected a texture op, got {other:?}"),
            })
            .collect()
    }

    /// Where Smithay's renderers put a Physical rectangle on the framebuffer of a frame that
    /// `Renderer::render` started with `render` (pixman/mod.rs:314, 416; GLES agrees).
    fn smithay_onto_framebuffer(
        s: &FrameSpace,
        r: Rectangle<i32, Physical>,
    ) -> Rect<i32, Framebuffer> {
        let render = s.render_transform;
        let on_fb = render.transform_rect_in(r, &render.transform_size(s.output_size));
        fb(on_fb.loc.x, on_fb.loc.y, on_fb.size.w, on_fb.size.h)
    }

    #[test]
    fn frame_ops_map_all_8_transforms() {
        let dst = phys(5, 10, 20, 30);
        let expected = [
            (Transform::Normal, fb(5, 10, 20, 30)),
            (Transform::_90, fb(60, 5, 30, 20)),
            (Transform::_180, fb(75, 20, 20, 30)),
            (Transform::_270, fb(10, 35, 30, 20)),
            (Transform::Flipped, fb(75, 10, 20, 30)),
            (Transform::Flipped90, fb(60, 35, 30, 20)),
            (Transform::Flipped180, fb(5, 20, 20, 30)),
            (Transform::Flipped270, fb(10, 5, 30, 20)),
        ];
        let color = Premultiplied(RED.components());

        for (t, want) in expected {
            let s = space(t);
            assert_eq!(
                smithay_onto_framebuffer(&s, dst),
                want,
                "Smithay disagrees with the table for {t:?}"
            );

            assert_eq!(
                clear::<u32>(&s, RED, &[dst]),
                [DrawOp::Clear {
                    color,
                    at: vec![want]
                }],
                "{t:?}"
            );
            assert_eq!(
                solid::<u32>(&s, dst, &[Rectangle::from_size(dst.size)], RED),
                [DrawOp::Solid {
                    dst: want,
                    damage: vec![want],
                    color,
                }],
                "{t:?}"
            );
            let ops = texture(
                &s,
                7u32,
                info(20, 30, true),
                whole(20.0, 30.0),
                dst,
                &[Rectangle::from_size(dst.size)],
                &[],
                Transform::Normal,
                1.0,
                TextureFilter::Linear,
                TextureColor::BLEND_SPACE,
            );
            let [
                DrawOp::Texture {
                    tex,
                    draw,
                    damage,
                    blend,
                },
            ] = &ops[..]
            else {
                panic!("expected one texture op for {t:?}, got {ops:?}");
            };
            assert_eq!(
                (*tex, draw.dst, damage, *blend),
                (7, want, &vec![want], false)
            );
            assert_eq!(
                (draw.alpha, draw.filter, draw.y_invert),
                (1.0, Filter::Linear, false)
            );
        }
    }

    #[test]
    fn damage_offset_and_clamped_to_dst() {
        let normal = space(Transform::Normal);
        let damage = [
            phys(-5, -5, 10, 10),
            phys(15, 15, 10, 10),
            phys(30, 30, 5, 5),
        ];
        let expected = vec![fb(10, 10, 5, 5), fb(25, 25, 5, 5)];

        assert_eq!(
            solid::<u32>(&normal, phys(10, 10, 20, 20), &damage, RED),
            [DrawOp::Solid {
                dst: fb(10, 10, 20, 20),
                damage: expected.clone(),
                color: Premultiplied(RED.components()),
            }]
        );
        assert_eq!(
            texture_damage(&texture(
                &normal,
                1u32,
                info(20, 20, true),
                whole(20.0, 20.0),
                phys(10, 10, 20, 20),
                &damage,
                &[],
                Transform::Normal,
                1.0,
                TextureFilter::Nearest,
                TextureColor::BLEND_SPACE,
            )),
            [(expected, false)]
        );

        // Parts outside the output are not drawn; `dst` keeps its size for the mapping.
        assert_eq!(
            solid::<u32>(&normal, phys(90, 50, 20, 20), &[phys(0, 0, 20, 20)], RED),
            [DrawOp::Solid {
                dst: fb(90, 50, 20, 20),
                damage: vec![fb(90, 50, 10, 10)],
                color: Premultiplied(RED.components()),
            }]
        );
        assert_eq!(
            clear::<u32>(&normal, RED, &[phys(-10, -10, 20, 20), phys(200, 0, 5, 5)]),
            [DrawOp::Clear {
                color: Premultiplied(RED.components()),
                at: vec![fb(0, 0, 10, 10)],
            }]
        );

        // Damage is offset in Physical space, then mapped to the framebuffer once.
        assert_eq!(
            solid::<u32>(
                &space(Transform::_90),
                phys(0, 0, 10, 10),
                &[phys(0, 0, 5, 5)],
                RED
            ),
            [DrawOp::Solid {
                dst: fb(90, 0, 10, 10),
                damage: vec![fb(95, 0, 5, 5)],
                color: Premultiplied(RED.components()),
            }]
        );
    }

    #[test]
    fn empty_src_records_nothing() {
        let s = space(Transform::Normal);
        let dst = phys(0, 0, 10, 10);
        let full = [Rectangle::from_size(dst.size)];
        let draw = |tex: TextureInfo, src: Rectangle<f64, Buffer>, dst, damage: &[_]| {
            texture(
                &s,
                1u32,
                tex,
                src,
                dst,
                damage,
                &[],
                Transform::Normal,
                1.0,
                TextureFilter::Nearest,
                TextureColor::BLEND_SPACE,
            )
        };

        assert_eq!(draw(info(10, 10, true), whole(0.0, 10.0), dst, &full), []);
        assert_eq!(draw(info(10, 10, true), whole(10.0, 0.0), dst, &full), []);
        assert_eq!(draw(info(0, 10, true), whole(10.0, 10.0), dst, &full), []);
        assert_eq!(draw(info(10, 10, true), whole(10.0, 10.0), dst, &[]), []);
        assert_eq!(
            draw(
                info(10, 10, true),
                whole(10.0, 10.0),
                phys(0, 0, 0, 10),
                &full
            ),
            []
        );
        assert_eq!(solid::<u32>(&s, dst, &[], RED), []);
        assert_eq!(clear::<u32>(&s, RED, &[]), []);
    }

    #[test]
    fn opaque_regions_split_draws() {
        let dst = phys(0, 0, 20, 10);
        let full = [Rectangle::from_size(dst.size)];
        let left = [phys(0, 0, 10, 10)];

        assert_eq!(
            texture_damage(&draw_texture(dst, &full, &left, false, 1.0)),
            [
                (vec![fb(10, 0, 10, 10)], true),
                (vec![fb(0, 0, 10, 10)], false)
            ]
        );
        assert_eq!(
            texture_damage(&draw_texture(dst, &full, &full, false, 1.0)),
            [(vec![fb(0, 0, 20, 10)], false)]
        );
        assert_eq!(
            texture_damage(&draw_texture(dst, &full, &left, false, 0.5)),
            [(vec![fb(0, 0, 20, 10)], true)]
        );
        assert_eq!(
            texture_damage(&draw_texture(dst, &full, &[], false, 1.0)),
            [(vec![fb(0, 0, 20, 10)], true)]
        );
        assert_eq!(
            texture_damage(&draw_texture(dst, &full, &[], true, 1.0)),
            [(vec![fb(0, 0, 20, 10)], false)]
        );
        assert_eq!(
            texture_damage(&draw_texture(dst, &full, &left, true, 0.5)),
            [(vec![fb(0, 0, 20, 10)], true)]
        );
    }

    /// The filter of each texture draw of `call` with distinct up- and downscale filters.
    fn chosen_filters(
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        src_transform: Transform,
    ) -> Vec<Filter> {
        let damage = [Rectangle::from_size(dst.size)];
        let call = FrameCall::Texture {
            tex: 7u32,
            info: info(20, 10, true),
            src,
            dst,
            damage: &damage,
            opaque: &[],
            src_transform,
            alpha: 1.0,
            color: TextureColor::BLEND_SPACE,
        };
        let filters = TextureFilters {
            upscale: TextureFilter::Linear,
            downscale: TextureFilter::Nearest,
        };
        space(Transform::Normal)
            .ops(call, filters)
            .map(|op| match op {
                DrawOp::Texture { draw, .. } => draw.filter,
                other => panic!("expected a texture op, got {other:?}"),
            })
            .collect()
    }

    /// As GL chooses between the magnification and minification filters: magnified when no
    /// axis of the source shrinks on the output (the source's axes as `src_transform`
    /// turns them).
    #[test]
    fn texture_filter_follows_the_scale_like_gl() {
        let src = whole(20.0, 10.0);
        let cases = [
            (phys(0, 0, 40, 20), Transform::Normal, Filter::Linear),
            (phys(0, 0, 20, 10), Transform::Normal, Filter::Linear),
            (phys(0, 0, 10, 5), Transform::Normal, Filter::Nearest),
            (phys(0, 0, 40, 5), Transform::Normal, Filter::Nearest),
            (phys(0, 0, 10, 20), Transform::_90, Filter::Linear),
            (phys(0, 0, 20, 10), Transform::_90, Filter::Nearest),
            (phys(0, 0, 10, 20), Transform::Flipped270, Filter::Linear),
        ];
        for (dst, t, want) in cases {
            assert_eq!(chosen_filters(src, dst, t), [want], "{dst:?} {t:?}");
        }
        let cropped = Rectangle::new((2.0, 2.0).into(), (5.0, 2.5).into());
        assert_eq!(
            chosen_filters(cropped, phys(0, 0, 10, 5), Transform::Normal),
            [Filter::Linear],
            "the cropped source is what is scaled"
        );
    }

    /// Every call goes through one dispatch, which converts as the per-call converters do.
    #[test]
    fn frame_calls_convert_like_the_converters() {
        let s = space(Transform::_90);
        let ops = |call, filters| s.ops::<u32>(call, filters).collect::<Vec<_>>();
        let at = [phys(0, 0, 30, 40)];
        let dst = phys(5, 10, 20, 30);
        let damage = [phys(1, 1, 5, 5)];
        let opaque = [phys(0, 0, 10, 10)];
        let filters = TextureFilters {
            upscale: TextureFilter::Nearest,
            downscale: TextureFilter::Nearest,
        };

        assert_eq!(
            ops(
                FrameCall::Clear {
                    color: RED,
                    at: &at
                },
                filters
            ),
            clear::<u32>(&s, RED, &at)
        );
        assert_eq!(
            ops(
                FrameCall::Solid {
                    dst,
                    damage: &damage,
                    color: RED
                },
                filters
            ),
            solid::<u32>(&s, dst, &damage, RED)
        );
        let call = FrameCall::Texture {
            tex: 3u32,
            info: info(20, 30, false),
            src: whole(20.0, 30.0),
            dst,
            damage: &damage,
            opaque: &opaque,
            src_transform: Transform::Flipped,
            alpha: 1.0,
            color: TextureColor::BLEND_SPACE,
        };
        assert_eq!(
            ops(call, filters),
            texture(
                &s,
                3u32,
                info(20, 30, false),
                whole(20.0, 30.0),
                dst,
                &damage,
                &opaque,
                Transform::Flipped,
                1.0,
                TextureFilter::Nearest,
                TextureColor::BLEND_SPACE,
            )
        );
    }

    /// A PQ surface's decode on BT.2020 and its curve to SDR white.
    fn pq_color() -> TextureColor {
        use koke_color::{
            AdaptTarget, BufferFormat, ImageDescription, NamedPrimaries, OutputAdapt,
            ParametricParams, PrimariesParam, Representation, SurfaceColorState, SurfaceDecode, Tf,
        };
        let description = ImageDescription::parametric(ParametricParams {
            tf: Some(Tf::St2084Pq),
            primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
            ..ParametricParams::default()
        })
        .expect("a description");
        let decode = SurfaceDecode::from_state(&SurfaceColorState {
            description: Some(description),
            representation: Representation::default(),
            format: BufferFormat::Unorm8Rgb,
        })
        .expect("a decode");
        let adapt = OutputAdapt::for_window(AdaptTarget::sdr(), [&decode]);
        TextureColor::decoded(decode, Some(adapt))
    }

    /// m5b-plan 4.2 step 5 (W1, J-2778): a texture drawn in a color carries its decode and
    /// its adaptation into each of its draws (its opaque part and its blended part alike);
    /// a plane carries its effect's color, a crossfade and a mesh the adaptation alone.
    #[test]
    fn draws_in_color_carry_their_decode_and_adaptation() {
        let s = space(Transform::Normal);
        let color = pq_color();
        let dst = phys(0, 0, 20, 10);
        let damage = [Rectangle::from_size(dst.size)];
        let opaque = [phys(0, 0, 10, 10)];
        let ops = s.ops(
            FrameCall::Texture {
                tex: 1u32,
                info: info(20, 10, false),
                src: whole(20.0, 10.0),
                dst,
                damage: &damage,
                opaque: &opaque,
                src_transform: Transform::Normal,
                alpha: 1.0,
                color,
            },
            TextureFilters::default(),
        );
        let colors: Vec<TextureColor> = ops
            .map(|op| match op {
                DrawOp::Texture { draw, .. } => draw.color,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(colors, [color, color], "blended and written");

        let source = || PlaneSource {
            tex: 2u32,
            info: info(20, 10, false),
            src: whole(20.0, 10.0),
            src_transform: Transform::Normal,
        };
        let plane = PlaneEffect {
            area: rounded(0.0, 0.0, 20.0, 10.0, [0.0; 4]),
            transform: koke_geom::Homography::identity(),
            tint: [1.0; 4],
            color,
        };
        let reach = plane.reach().expect("drawn");
        let full = [Rectangle::from_size(reach.size)];
        match s
            .plane(source(), &plane, reach, &full, TextureFilters::default())
            .as_slice()
        {
            [DrawOp::Plane { draw, .. }] => assert_eq!(draw.color, color),
            other => panic!("{other:?}"),
        }
        let adapted = TextureColor {
            decode: None,
            adapt: color.adapt,
        };
        let fade = PlaneEffect {
            color: adapted,
            ..plane
        };
        match s
            .crossfade(
                source(),
                source(),
                0.5,
                &fade,
                reach,
                &full,
                TextureFilters::default(),
            )
            .as_slice()
        {
            [DrawOp::Crossfade { draw, .. }] => assert_eq!(draw.adapt, color.adapt),
            other => panic!("{other:?}"),
        }
        let mesh = MeshEffect {
            shape: crate::elements::effect::MeshShape::Squeeze {
                from: koke_geom::Rect::from_edges(0.0, 0.0, 20.0, 10.0).expect("a rect"),
                to: koke_geom::Rect::from_edges(0.0, 0.0, 20.0, 10.0).expect("a rect"),
                t: 0.0,
                leads: koke_render::ops::SqueezeLead::Bottom,
            },
            map: koke_geom::Affine2::identity(),
            part: crate::elements::effect::MeshPart::WHOLE,
            size: koke_geom::Size::new(20.0, 10.0).expect("a size"),
            radii: crate::elements::effect::Radii::SQUARE,
            tint: [1.0; 4],
            adapt: color.adapt,
        };
        let reach = mesh.reach().expect("drawn");
        match s
            .mesh(
                source(),
                &mesh,
                reach,
                &[Rectangle::from_size(reach.size)],
                TextureFilters::default(),
            )
            .as_slice()
        {
            [DrawOp::Mesh { draw, .. }] => assert_eq!(draw.adapt, color.adapt),
            other => panic!("{other:?}"),
        }
    }

    /// m5b-plan 4.2 step 5 (ADR-029 decision 29): a surface drawn in a YCbCr decode is a
    /// draw of its two planes (`DrawOp::TextureYuv`), mapped and split into opaque and
    /// blended parts as any texture is, with the decode; in any other color it is a texture
    /// draw that carries the color.
    #[test]
    fn a_texture_in_a_ycbcr_decode_is_a_draw_of_its_planes() {
        use koke_color::ycbcr::{
            ChromaLocation, CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange,
        };
        use koke_color::{BufferFormat, Representation, SurfaceColorState, SurfaceDecode};

        let decode = |format| {
            SurfaceDecode::from_state(&SurfaceColorState {
                description: None,
                representation: Representation {
                    ycbcr: (format != BufferFormat::Unorm8Rgb)
                        .then_some(YcbcrModel::new(YcbcrCoefficients::Bt2020, YcbcrRange::Full)),
                    chroma_location: (format != BufferFormat::Unorm8Rgb)
                        .then_some(ChromaLocation::Type2),
                    ..Representation::default()
                },
                format,
            })
            .expect("a decode")
        };
        let s = space(Transform::_90);
        let dst = phys(0, 0, 20, 10);
        let damage = [Rectangle::from_size(dst.size)];
        let opaque = [phys(0, 0, 10, 10)];
        let call = |color| {
            s.ops(
                FrameCall::Texture {
                    tex: 3u32,
                    info: info(20, 30, false),
                    src: whole(20.0, 30.0),
                    dst,
                    damage: &damage,
                    opaque: &opaque,
                    src_transform: Transform::Flipped,
                    alpha: 1.0,
                    color,
                },
                TextureFilters::default(),
            )
            .collect::<Vec<_>>()
        };
        let plain = call(TextureColor::BLEND_SPACE);
        assert_eq!(plain.len(), 2, "blended and written parts");

        for depth in [CodeDepth::Bits8, CodeDepth::Bits10] {
            let color = TextureColor::decoded(decode(BufferFormat::Ycbcr420(depth)), None);
            let ops = call(color);
            let expected: Vec<DrawOp<u32>> = plain
                .iter()
                .map(|op| match op {
                    DrawOp::Texture {
                        tex,
                        draw,
                        damage,
                        blend,
                    } => DrawOp::TextureYuv {
                        tex: *tex,
                        draw: TextureDraw { color, ..*draw },
                        damage: damage.clone(),
                        blend: *blend,
                    },
                    other => panic!("not a texture draw: {other:?}"),
                })
                .collect();
            assert_eq!(ops, expected, "{depth:?}");
        }

        let rgb = TextureColor::decoded(decode(BufferFormat::Unorm8Rgb), None);
        let ops = call(rgb);
        assert!(
            ops.iter().all(|op| matches!(
                op,
                DrawOp::Texture { draw, .. } if draw.color == rgb
            )),
            "{ops:?}"
        );
    }

    /// The one conversion of the elements' effects into koke-render's (ADR-003 decision 1).
    #[test]
    fn backdrop_effects_convert_one_to_one() {
        use crate::elements::effect::BackdropEffect as Element;
        use koke_render::ops::BackdropEffect as Render;

        assert_eq!(backdrop_effect(Element::Copy), Render::Copy);
        assert_eq!(backdrop_effect(Element::Invert), Render::Invert);
    }

    /// A capture region lands where Smithay's renderers put the rectangle, clipped to the
    /// output; a region off the output captures nothing.
    #[test]
    fn capture_regions_map_all_8_transforms_and_clip_to_the_output() {
        for t in TRANSFORMS {
            let s = space(t);
            let inside = phys(5, 10, 20, 30);

            assert_eq!(
                s.capture_region(inside),
                smithay_onto_framebuffer(&s, inside),
                "{t:?}"
            );
            assert_eq!(
                s.capture_region(phys(-5, -10, 20, 30)),
                smithay_onto_framebuffer(&s, phys(0, 0, 15, 20)),
                "{t:?}: clipped to the output"
            );
            assert!(
                s.capture_region(phys(200, 5, 10, 10)).is_empty(),
                "{t:?}: off the output"
            );
        }
    }

    /// A backdrop draw keeps its dst (as a solid's) and draws its damage clipped to dst, the
    /// output and the part of the scene the backdrop draws.
    #[test]
    fn backdrop_draws_are_clipped_to_dst_the_output_and_the_drawn_area() {
        let s = space(Transform::Normal);
        let dst = phys(-10, 5, 40, 30);
        let whole = [phys(0, 0, 40, 30)];

        assert_eq!(
            s.backdrop_draw(dst, &whole, fb(0, 0, 20, 20)),
            Some(BackdropPlace {
                dst: fb(-10, 5, 40, 30),
                damage: vec![fb(0, 5, 20, 15)]
            })
        );
        assert_eq!(
            s.backdrop_draw(dst, &[phys(0, 0, 10, 30)], fb(0, 0, 20, 20)),
            None,
            "the damage is off the output"
        );
        assert_eq!(
            s.backdrop_draw(dst, &whole, fb(50, 50, 10, 10)),
            None,
            "the damage misses the drawn area"
        );

        for t in TRANSFORMS {
            let s = space(t);
            let dst = phys(5, 10, 20, 30);
            let area = smithay_onto_framebuffer(&s, phys(5, 10, 20, 15));

            assert_eq!(
                s.backdrop_draw(dst, &[phys(0, 0, 20, 30)], area),
                Some(BackdropPlace {
                    dst: smithay_onto_framebuffer(&s, dst),
                    damage: vec![area]
                }),
                "{t:?}"
            );
        }
    }

    #[test]
    fn drawn_rects_are_the_clipped_damage() {
        let s = space(Transform::Normal);
        let ops = [
            clear::<u32>(&s, RED, &[phys(0, 0, 5, 5)]),
            solid(&s, phys(10, 10, 10, 10), &[phys(0, 0, 2, 2)], RED),
            draw_texture(
                phys(0, 0, 20, 10),
                &[phys(0, 0, 20, 10)],
                &[phys(0, 0, 10, 10)],
                false,
                1.0,
            ),
        ]
        .concat();

        let drawn: Vec<_> = ops.iter().flat_map(drawn_rects).collect();

        assert_eq!(
            drawn,
            [
                fb(0, 0, 5, 5),
                fb(10, 10, 2, 2),
                fb(10, 0, 10, 10),
                fb(0, 0, 10, 10)
            ]
        );
    }

    /// Smithay's GLES texture mapping (`build_texture_mat`, gles/mod.rs:3301-3341) of a point
    /// relative to `dst`: the sampled buffer coordinate. Y_INVERT reads rows bottom-up
    /// (y → texture height − y); Smithay's GLES negates v, which means the same.
    fn smithay_sample(
        src: Rectangle<f64, Buffer>,
        dst: Size<i32, Physical>,
        tex: Size<i32, Buffer>,
        t: Transform,
        y_invert: bool,
        (x, y): (f64, f64),
    ) -> (f64, f64) {
        let dst_src = t.transform_size(src.size);
        let (x, y) = (
            x * dst_src.w / f64::from(dst.w),
            y * dst_src.h / f64::from(dst.h),
        );
        let [a, b, c, d, _, _] = t.matrix().to_cols_array().map(f64::from);
        let (w, h) = (dst_src.w, dst_src.h);
        let (tx, ty) = match t {
            Transform::Normal | Transform::Flipped90 => (0.0, 0.0),
            Transform::_90 => (0.0, w),
            Transform::_180 => (w, h),
            Transform::_270 => (h, 0.0),
            Transform::Flipped => (w, 0.0),
            Transform::Flipped180 => (0.0, h),
            Transform::Flipped270 => (h, w),
        };
        let bx = src.loc.x + tx + a * x + c * y;
        let by = src.loc.y + ty + b * x + d * y;
        if y_invert {
            (bx, f64::from(tex.h) - by)
        } else {
            (bx, by)
        }
    }

    /// The contract of `TextureDraw`: `dst` shows `src` as Smithay's GLES renderer would draw
    /// it on an untransformed frame with `uv_transform` as the source transform.
    fn texture_draw_sample(
        draw: &koke_render::ops::TextureDraw,
        tex: Size<i32, Buffer>,
        (x, y): (f64, f64),
    ) -> (f64, f64) {
        let src = Rectangle::new(
            (draw.src.left(), draw.src.top()).into(),
            (draw.src.width(), draw.src.height()).into(),
        );
        smithay_sample(
            src,
            (draw.dst.width(), draw.dst.height()).into(),
            tex,
            crate::geom_bridge::transform_to_smithay(draw.uv_transform),
            draw.y_invert,
            (
                x - f64::from(draw.dst.left()),
                y - f64::from(draw.dst.top()),
            ),
        )
    }

    #[test]
    fn texture_mapping_matches_smithay_matrix() {
        let tex: Size<i32, Buffer> = (16, 12).into();
        let crops = [
            whole(16.0, 12.0),
            Rectangle::new((2.0, 1.0).into(), (6.0, 9.0).into()),
            Rectangle::new((0.5, 1.25).into(), (7.5, 4.75).into()),
        ];

        for render in TRANSFORMS {
            let s = space(render);
            for src_transform in TRANSFORMS {
                for src in crops {
                    for y_invert in [false, true] {
                        let dst = phys(3, 7, 24, 18);
                        let ops = texture(
                            &s,
                            (),
                            TextureInfo {
                                size: tex,
                                image: tex,
                                y_invert,
                                opaque: true,
                                mip_chain: false,
                            },
                            src,
                            dst,
                            &[Rectangle::from_size(dst.size)],
                            &[],
                            src_transform,
                            1.0,
                            TextureFilter::Nearest,
                            TextureColor::BLEND_SPACE,
                        );
                        let [DrawOp::Texture { draw, .. }] = &ops[..] else {
                            panic!("expected one texture op, got {ops:?}");
                        };
                        assert_eq!(
                            draw.src,
                            crate::geom_bridge::buffer_src_from_smithay(src).expect("finite")
                        );

                        assert_eq!(draw.dst, smithay_onto_framebuffer(&s, dst));

                        for ly in 0..dst.size.h {
                            for lx in 0..dst.size.w {
                                let pixel = smithay_onto_framebuffer(
                                    &s,
                                    phys(dst.loc.x + lx, dst.loc.y + ly, 1, 1),
                                );
                                let want = smithay_sample(
                                    src,
                                    dst.size,
                                    tex,
                                    src_transform,
                                    y_invert,
                                    (f64::from(lx) + 0.5, f64::from(ly) + 0.5),
                                );
                                let got = texture_draw_sample(
                                    draw,
                                    tex,
                                    (f64::from(pixel.left()) + 0.5, f64::from(pixel.top()) + 0.5),
                                );
                                assert!(
                                    (want.0 - got.0).abs() < 1e-9 && (want.1 - got.1).abs() < 1e-9,
                                    "render {render:?}, src {src_transform:?} {src:?}, \
                                     y_invert {y_invert}, physical ({lx}, {ly}) of dst: \
                                     Smithay samples {want:?}, the op samples {got:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    /// The texel color of the test texture: unique per texel, XRGB8888 bytes (B, G, R, X).
    fn texel(x: u32, y: u32) -> [u8; 4] {
        [200, (50 * y + 30) as u8, (40 * x + 20) as u8, 255]
    }

    #[test]
    fn ops_render_on_ref_frame_like_smithay() {
        use koke_render::EncodeDamage;
        use koke_render::reference::{Image8, RefFrame, RefTexture};

        let (tw, th) = (4u32, 3u32);
        let image = Image8 {
            width: tw,
            height: th,
            stride: tw * 4,
            format: koke_gpu::Fourcc::XRGB8888,
            bytes: (0..th)
                .flat_map(|y| (0..tw).flat_map(move |x| texel(x, y)))
                .collect(),
        };
        let tex_size: Size<i32, Buffer> = (4, 3).into();
        let black = Color32F::new(0.0, 0.0, 0.0, 1.0);
        let (fw, fh) = (12, 8);

        for render in TRANSFORMS {
            for src_transform in TRANSFORMS {
                for y_invert in [false, true] {
                    let s = FrameSpace {
                        output_size: (fw, fh).into(),
                        render_transform: render,
                    };
                    let physical = render.transform_size(s.output_size);
                    let dst_size = src_transform.transform_size(tex_size);
                    let dst = phys(1, 0, dst_size.w * 2, dst_size.h * 2);
                    let mut frame = RefFrame::new(fw as u32, fh as u32, koke_gpu::Fourcc::ARGB8888);
                    let ops = [
                        clear(&s, black, &[Rectangle::from_size(physical)]),
                        texture(
                            &s,
                            RefTexture {
                                image: image.clone(),
                            },
                            TextureInfo {
                                size: tex_size,
                                image: tex_size,
                                y_invert,
                                opaque: true,
                                mip_chain: false,
                            },
                            Rectangle::from_size(tex_size.to_f64()),
                            dst,
                            &[Rectangle::from_size(dst.size)],
                            &[],
                            src_transform,
                            1.0,
                            TextureFilter::Nearest,
                            TextureColor::BLEND_SPACE,
                        ),
                    ]
                    .concat();
                    for op in ops {
                        frame.record(op);
                    }
                    let actual = frame.finish(&EncodeDamage::Full, None);

                    for py in 0..physical.h {
                        for px in 0..physical.w {
                            let (lx, ly) = (px - dst.loc.x, py - dst.loc.y);
                            let want =
                                if (0..dst.size.w).contains(&lx) && (0..dst.size.h).contains(&ly) {
                                    let (bx, by) = smithay_sample(
                                        Rectangle::from_size(tex_size.to_f64()),
                                        dst.size,
                                        tex_size,
                                        src_transform,
                                        y_invert,
                                        (f64::from(lx) + 0.5, f64::from(ly) + 0.5),
                                    );
                                    texel(bx.floor() as u32, by.floor() as u32)
                                } else {
                                    [0, 0, 0, 255]
                                };
                            let pixel = smithay_onto_framebuffer(&s, phys(px, py, 1, 1));
                            let at = (pixel.top() as u32 * actual.stride + pixel.left() as u32 * 4)
                                as usize;
                            assert_eq!(
                                actual.bytes[at..at + 4],
                                want,
                                "render {render:?}, src {src_transform:?}, y_invert {y_invert}, \
                                 physical ({px}, {py})"
                            );
                        }
                    }
                }
            }
        }
    }

    /// Acceptance 4 without a GPU: a real element list rendered by Smithay's damage tracker
    /// on the recording renderer, replayed through `frame_ops` and the coverage check onto
    /// the CPU reference, shows what Smithay's renderers show; the second, partial frame
    /// repairs the persistent scene.
    #[test]
    fn recorded_element_list_replays_on_ref_frame() {
        use koke_render::reference::{Image8, RefFrame, RefTexture, Tolerance, compare};
        use koke_render::{EncodeDamage, history::SceneContents};
        use smithay::backend::renderer::ImportMem;
        use smithay::backend::renderer::damage::OutputDamageTracker;
        use smithay::backend::renderer::element::memory::{
            MemoryRenderBuffer, MemoryRenderBufferRenderElement,
        };
        use smithay::backend::renderer::element::solid::SolidColorRenderElement;
        use smithay::backend::renderer::element::{Id, Kind, render_elements};
        use smithay::backend::renderer::utils::CommitCounter;

        use crate::testkit::recording::{RecordedFrame, RecordingFramebuffer, RecordingRenderer};
        use crate::vk_smithay::coverage::check;

        render_elements! {
            Replayed<R> where R: ImportMem;
            Solid = SolidColorRenderElement,
            Memory = MemoryRenderBufferRenderElement<R>,
        }

        const GREEN: Color32F = Color32F::new(0.0, 1.0, 0.0, 1.0);
        let (fw, fh) = (12, 8);
        let (tw, th) = (4u32, 3u32);
        let pixels: Vec<u8> = (0..th)
            .flat_map(|y| (0..tw).flat_map(move |x| texel(x, y)))
            .collect();
        let image = Image8 {
            width: tw,
            height: th,
            stride: tw * 4,
            format: koke_gpu::Fourcc::XRGB8888,
            bytes: pixels.clone(),
        };
        let buffer = MemoryRenderBuffer::from_slice(
            &pixels,
            smithay::backend::allocator::Fourcc::Xrgb8888,
            (4, 3),
            1,
            Transform::_90,
            None,
        );
        let memory_at = phys(1, 2, 3, 4);
        let solid_id = Id::new();
        let mut solid_commit = CommitCounter::default();
        let mut tracker = OutputDamageTracker::new((fw, fh), 1.0, Transform::_90);
        let mut renderer = RecordingRenderer::new();
        let mut framebuffer = RecordingFramebuffer::new((fw, fh).into());

        let mut render = |renderer: &mut RecordingRenderer,
                          solid_at: Rectangle<i32, Physical>,
                          commit: CommitCounter,
                          age: usize| {
            let memory = MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                (1.0, 2.0),
                &buffer,
                None,
                None,
                None,
                Kind::Unspecified,
            )
            .expect("the recording renderer imports anything");
            let elements: [Replayed<RecordingRenderer>; 2] = [
                Replayed::from(SolidColorRenderElement::new(
                    solid_id.clone(),
                    solid_at,
                    commit,
                    GREEN,
                    Kind::Unspecified,
                )),
                Replayed::from(memory),
            ];
            tracker
                .render_output(renderer, &mut framebuffer, age, &elements, Color32F::BLACK)
                .expect("the recording renderer does not fail");
        };
        // What Smithay's renderers show: each Physical pixel placed on the framebuffer.
        let expected = |frame: &RecordedFrame, solid_at: Rectangle<i32, Physical>| {
            let s = FrameSpace {
                output_size: frame.output_size,
                render_transform: frame.transform,
            };
            let physical = s.render_transform.transform_size(s.output_size);
            let mut rgba = vec![[0u8; 4]; (fw * fh) as usize];
            for py in 0..physical.h {
                for px in 0..physical.w {
                    let (lx, ly) = (px - memory_at.loc.x, py - memory_at.loc.y);
                    let color = if solid_at.contains((px, py)) {
                        [0, 255, 0, 255]
                    } else if memory_at.contains((px, py)) {
                        let (bx, by) = smithay_sample(
                            Rectangle::from_size((4.0, 3.0).into()),
                            memory_at.size,
                            (4, 3).into(),
                            Transform::_90,
                            false,
                            (f64::from(lx) + 0.5, f64::from(ly) + 0.5),
                        );
                        let [b, g, r, _] = texel(bx.floor() as u32, by.floor() as u32);
                        [r, g, b, 255]
                    } else {
                        [0, 0, 0, 255]
                    };
                    let at = smithay_onto_framebuffer(&s, phys(px, py, 1, 1));
                    rgba[(at.top() * fw + at.left()) as usize] = color;
                }
            }
            Image8::from_fn(fw as u32, fh as u32, koke_gpu::Fourcc::ARGB8888, |x, y| {
                rgba[(y * fw as u32 + x) as usize]
            })
        };
        let convert = |frame: &RecordedFrame| {
            replay(
                frame,
                TextureFilters {
                    upscale: TextureFilter::Nearest,
                    downscale: TextureFilter::Nearest,
                },
                |t| {
                    assert_eq!((t.size(), t.y_invert()), ((4, 3).into(), false));
                    RefTexture {
                        image: image.clone(),
                    }
                },
            )
        };
        let size = koke_geom::Size::new(fw, fh).expect("a valid size");

        let first_at = phys(4, 7, 3, 3);
        render(&mut renderer, first_at, solid_commit, 0);
        solid_commit.increment();
        let second_at = phys(0, 0, 2, 2);
        render(&mut renderer, second_at, solid_commit, 1);

        let [first, second] = renderer.frames() else {
            panic!("expected two frames, got {:?}", renderer.frames());
        };
        assert_eq!(
            (first.output_size, first.transform),
            ((fw, fh).into(), Transform::_270),
            "the tracker renders with the inverse of the wl_output transform"
        );
        let first_ops = convert(first);
        let first_drawn: Vec<_> = first_ops.iter().flat_map(drawn_rects).collect();
        let first_encode = check(&first_drawn, size, SceneContents::Unknown)
            .expect("the first frame redraws the whole output");
        assert_eq!(first_encode, EncodeDamage::Full);
        let mut scene = RefFrame::new(fw as u32, fh as u32, koke_gpu::Fourcc::ARGB8888);
        for op in first_ops.iter().cloned() {
            scene.record(op);
        }
        let first_image = scene.finish(&first_encode, None);
        compare(&expected(first, first_at), &first_image, Tolerance::Exact)
            .expect("the first frame matches Smithay's renderers");

        let second_ops = convert(second);
        let second_drawn: Vec<_> = second_ops.iter().flat_map(drawn_rects).collect();
        let second_encode = check(&second_drawn, size, SceneContents::Known)
            .expect("a known scene needs no full repair");
        assert!(
            matches!(&second_encode, EncodeDamage::Partial(rects) if !rects.is_empty()),
            "{second_encode:?}"
        );
        let mut scene = RefFrame::new(fw as u32, fh as u32, koke_gpu::Fourcc::ARGB8888);
        for op in first_ops.into_iter().chain(second_ops) {
            scene.record(op);
        }
        let second_image = scene.finish(&second_encode, Some(&first_image));
        compare(
            &expected(second, second_at),
            &second_image,
            Tolerance::Exact,
        )
        .expect("the partial frame repairs the scene");
    }

    mod replayed {
        use koke_render::ops::{DrawOp, Filter, Premultiplied};
        use smithay::backend::allocator::Fourcc;
        use smithay::backend::renderer::{Color32F, Frame, ImportMem, Renderer, TextureFilter};
        use smithay::utils::{Rectangle, Transform};

        use super::super::{TextureFilters, replay};
        use super::{fb, phys};
        use crate::elements::effect::{BackdropEffect, EffectOps, EffectRenderer};
        use crate::testkit::recording::{RecordingFrame, RecordingFramebuffer, RecordingRenderer};

        /// A 20x10 mode drawn with the render transform `_90` (so Physical is 10x20).
        fn render(renderer: &mut RecordingRenderer, draw: impl FnOnce(&mut RecordingFrame<'_>)) {
            let mut framebuffer = RecordingFramebuffer::new((20, 10).into());
            let mut frame = renderer
                .render(&mut framebuffer, (20, 10).into(), Transform::_90)
                .expect("rendering never fails");
            draw(&mut frame);
        }

        #[test]
        fn replay_maps_to_the_framebuffer_and_keeps_texture_facts() {
            let color = Color32F::new(0.5, 0.0, 0.0, 0.5);
            let mut renderer = RecordingRenderer::new();
            let opaque = renderer
                .import_memory(&[0; 4 * 4 * 4], Fourcc::Xrgb8888, (4, 4).into(), true)
                .expect("importing never fails");
            let translucent = renderer
                .import_memory(&[0; 4 * 4 * 4], Fourcc::Argb8888, (4, 4).into(), false)
                .expect("importing never fails");
            render(&mut renderer, |frame| {
                frame
                    .clear(color, &[phys(0, 0, 10, 20)])
                    .expect("never fails");
                frame
                    .draw_solid(phys(0, 0, 5, 5), &[phys(0, 0, 5, 5)], color)
                    .expect("never fails");
                for texture in [&opaque, &translucent] {
                    frame
                        .render_texture_from_to(
                            texture,
                            Rectangle::from_size((4.0, 4.0).into()),
                            phys(2, 3, 4, 4),
                            &[phys(0, 0, 4, 4)],
                            &[],
                            Transform::Normal,
                            1.0,
                        )
                        .expect("never fails");
                }
            });

            let ops = replay(
                &renderer.frames()[0],
                TextureFilters {
                    upscale: TextureFilter::Linear,
                    downscale: TextureFilter::Linear,
                },
                |t| t.id(),
            );

            let [
                DrawOp::Clear { at, .. },
                DrawOp::Solid { dst, .. },
                DrawOp::Texture {
                    tex: 0,
                    draw: opaque_draw,
                    blend: false,
                    ..
                },
                DrawOp::Texture {
                    tex: 1,
                    draw: translucent_draw,
                    blend: true,
                    ..
                },
            ] = &ops[..]
            else {
                panic!("unexpected replay {ops:?}");
            };
            assert_eq!(at, &[fb(0, 0, 20, 10)]);
            assert_eq!(
                *dst,
                fb(15, 0, 5, 5),
                "Physical (0, 0) is the framebuffer's top right"
            );
            assert_eq!(
                (opaque_draw.dst, opaque_draw.y_invert, opaque_draw.filter),
                (fb(13, 2, 4, 4), true, Filter::Linear)
            );
            assert!(!translucent_draw.y_invert);
            assert_eq!(
                ops[0],
                DrawOp::Clear {
                    color: Premultiplied(color.components()),
                    at: vec![fb(0, 0, 20, 10)],
                }
            );
        }

        #[test]
        #[should_panic(expected = "cannot be replayed")]
        fn effects_cannot_be_replayed() {
            let mut renderer = RecordingRenderer::new();
            render(&mut renderer, |frame| {
                <RecordingRenderer as EffectRenderer>::effects(frame)
                    .capture_backdrop(phys(0, 0, 4, 4), BackdropEffect::Copy)
                    .expect("never fails");
            });

            replay(
                &renderer.frames()[0],
                TextureFilters {
                    upscale: TextureFilter::Nearest,
                    downscale: TextureFilter::Nearest,
                },
                |t| t.id(),
            );
        }
    }

    /// A 6x4 premultiplied texture of gradients whose alpha varies.
    fn plane_texture() -> koke_render::reference::RefTexture {
        use koke_render::reference::{Image8, RefTexture};
        RefTexture {
            image: Image8::from_fn(6, 4, koke_gpu::Fourcc::ARGB8888, |x, y| {
                let a = 255 - 20 * (x + y) as u8;
                let c = |v: u32| (v * u32::from(a) / 255) as u8;
                [c(40 * x + 30), c(60 * y + 20), c(100), a]
            }),
        }
    }

    fn rounded(l: f64, t: f64, r: f64, b: f64, radii: [f64; 4]) -> RoundedArea {
        RoundedArea {
            rect: koke_geom::Rect::from_edges(l, t, r, b).expect("a rectangle"),
            radii: crate::elements::effect::Radii(radii),
        }
    }

    /// The effects of the transform tests on a 48x32 output: a plane turned, scaled down,
    /// with asymmetric corners and a tint, and shapes with asymmetric corners.
    fn effects_scene(s: &FrameSpace) -> Vec<DrawOp<koke_render::reference::RefTexture>> {
        use koke_geom::{Affine2, Point as GeomPoint};
        let whole = Rectangle::from_size((48, 32).into());
        let plane = PlaneEffect {
            area: rounded(10.5, 6.0, 34.5, 22.0, [5.0, 1.5, 0.0, 3.0]),
            transform: Affine2::rotation(0.4)
                .then(&Affine2::scaling(0.9, 1.1))
                .about(GeomPoint::new(22.5, 14.0))
                .homography(),
            tint: [0.8, 0.6, 0.9, 0.9],
            color: TextureColor::BLEND_SPACE,
        };
        let source = PlaneSource {
            tex: plane_texture(),
            info: TextureInfo {
                size: (6, 4).into(),
                image: (6, 4).into(),
                y_invert: false,
                opaque: false,
                mip_chain: false,
            },
            src: Rectangle::from_size((6.0, 4.0).into()),
            src_transform: Transform::_90,
        };
        let shapes = [
            SdfShape::Shadow {
                area: rounded(4.0, 3.0, 20.0, 13.0, [4.0, 0.0, 2.0, 1.0]),
                sigma: 2.0,
                color: Color32F::new(0.0, 0.0, 0.0, 0.44),
                cutout: Some(rounded(4.0, 3.0, 20.0, 13.0, [4.0, 0.0, 2.0, 1.0])),
            },
            SdfShape::Border {
                area: rounded(26.0, 18.0, 45.0, 30.0, [6.0, 2.0, 0.0, 4.0]),
                width: 1.5,
                color: Color32F::new(0.2, 0.3, 0.1, 0.6),
            },
            SdfShape::Segment {
                from: GeomPoint::new(2.0, 28.0),
                to: GeomPoint::new(20.5, 25.0),
                width: 2.0,
                color: Color32F::new(0.9, 0.0, 0.0, 0.9),
            },
        ];
        let mut ops = clear(s, Color32F::new(0.1, 0.2, 0.3, 1.0), &[whole]);
        ops.extend(s.plane(source, &plane, whole, &[whole], TextureFilters::default()));
        for shape in &shapes {
            let reach = shape.reach().expect("a shape that draws");
            ops.extend(s.sdf(
                shape,
                &ShapePlace::identity(),
                reach,
                &[Rectangle::from_size(reach.size)],
            ));
        }
        // m4-plan E12: a shape on a cube's face, in perspective and cut off at the face's
        // edge (its clip, in its own units).
        let face = ShapePlace {
            map: koke_geom::Projective::translation(-24.0, -16.0, 0.0)
                .then(&koke_geom::Projective::rotation_y(0.5))
                .then(&koke_geom::Projective::perspective(120.0))
                .then(&koke_geom::Projective::translation(24.0, 16.0, 0.0))
                .plane(),
            clip: Some(koke_geom::Rect::from_edges(6.0, 0.0, 30.0, 32.0).expect("a clip")),
        };
        let on_face = SdfShape::Fill {
            area: rounded(10.0, 8.0, 40.0, 24.0, [3.0; 4]),
            color: Color32F::new(0.0, 0.7, 0.2, 0.8),
        };
        let reach = on_face.reach_on(&face).expect("a shape that draws");
        ops.extend(s.sdf(&on_face, &face, reach, &[Rectangle::from_size(reach.size)]));
        ops
    }

    /// ADR-027 decision 2: `frame_ops` folds the output's transform into planes and shapes
    /// in one place. A scene of them drawn on an output with each of the eight transforms is
    /// the scene drawn on an untransformed output, turned: every physical pixel shows the
    /// same color (within a code of rounding), corner radii following their corners.
    #[test]
    fn planes_and_shapes_on_turned_outputs_draw_the_turned_scene() {
        use koke_render::EncodeDamage;
        use koke_render::reference::RefFrame;

        let physical: Size<i32, Physical> = (48, 32).into();
        let draw = |render: Transform| {
            let s = FrameSpace {
                output_size: render.transform_size(physical),
                render_transform: render,
            };
            let size = s.output_size;
            let mut frame = RefFrame::new(size.w as u32, size.h as u32, koke_gpu::Fourcc::ARGB8888);
            let ops = effects_scene(&s);
            assert!(ops.len() >= 6, "{render:?}: every effect draws: {ops:?}");
            for op in ops {
                frame.record(op);
            }
            (s, frame.finish(&EncodeDamage::Full, None))
        };
        let (_, upright) = draw(Transform::Normal);
        for render in TRANSFORMS {
            let (s, turned) = draw(render);
            for py in 0..physical.h {
                for px in 0..physical.w {
                    let pixel = smithay_onto_framebuffer(&s, phys(px, py, 1, 1));
                    let got = turned.rgba(pixel.left() as u32, pixel.top() as u32);
                    let want = upright.rgba(px as u32, py as u32);
                    let off = got.iter().zip(want).map(|(a, b)| a.abs_diff(b)).max();
                    assert!(
                        off <= Some(1),
                        "{render:?} at physical ({px}, {py}): {got:?}, upright {want:?}"
                    );
                }
            }
        }
    }

    /// A shape element's reach, on the framebuffer, holds what the renderer may draw of its
    /// shape there (koke-render's bounds): the persistent scene repaints the element's whole
    /// geometry, so nothing it draws is left behind (ADR-027 decision 2), for every transform.
    #[test]
    fn a_shapes_reach_holds_its_bounds_on_every_output_transform() {
        use koke_geom::Point as GeomPoint;
        let shapes = [
            SdfShape::Shadow {
                area: rounded(4.0, 3.0, 40.0, 25.5, [4.0, 0.0, 2.0, 1.0]),
                sigma: 3.3,
                color: Color32F::new(0.0, 0.0, 0.0, 0.44),
                cutout: None,
            },
            SdfShape::Fill {
                area: rounded(0.25, 1.0, 9.0, 7.75, [1.0; 4]),
                color: Color32F::new(1.0, 1.0, 1.0, 1.0),
            },
            SdfShape::Segment {
                from: GeomPoint::new(2.0, 28.0),
                to: GeomPoint::new(20.5, 25.0),
                width: 3.0,
                color: Color32F::new(1.0, 0.0, 0.0, 1.0),
            },
        ];
        assert_eq!(SdfShape::MIN_SIGMA, RenderShape::MIN_SIGMA);
        assert_eq!(SdfShape::SHADOW_REACH, RenderShape::SHADOW_REACH);
        for render in TRANSFORMS {
            let s = FrameSpace {
                output_size: render.transform_size((48, 32).into()),
                render_transform: render,
            };
            for shape in &shapes {
                let reach = shape.reach().expect("a shape that draws");
                let op: Option<DrawOp<u32>> = s.sdf(
                    shape,
                    &ShapePlace::identity(),
                    reach,
                    &[Rectangle::from_size(reach.size)],
                );
                let Some(DrawOp::Sdf { shape: drawn, .. }) = &op else {
                    panic!("{render:?}: {op:?}");
                };
                let bounds = drawn.bounds().expect("bounds").round_out().expect("pixels");
                let on_fb = smithay_onto_framebuffer(&s, reach);
                assert_eq!(
                    on_fb.intersection(&bounds),
                    Some(bounds),
                    "{render:?}: {shape:?}"
                );
            }
        }
    }

    #[test]
    fn a_plane_draws_on_both_sides_but_must_project() {
        use koke_geom::{Affine2, Homography};
        let s = space(Transform::Normal);
        let whole = Rectangle::from_size((100, 60).into());
        let source = || PlaneSource {
            tex: 1u32,
            info: info(6, 4, false),
            src: whole_f(6.0, 4.0),
            src_transform: Transform::Normal,
        };
        let effect = |transform| PlaneEffect {
            area: rounded(10.0, 10.0, 50.0, 40.0, [0.0; 4]),
            transform,
            tint: [1.0; 4],
            color: TextureColor::BLEND_SPACE,
        };
        let mirrored = Affine2::scaling(-1.0, 1.0)
            .about(koke_geom::Point::new(30.0, 25.0))
            .homography();
        let behind = Homography::from_rows([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-0.05, 0.0, 1.0]]);
        let back = effect(mirrored);
        assert_eq!(back.reach(), Some(phys(9, 9, 42, 32)));
        assert!(
            !s.plane(source(), &back, whole, &[whole], TextureFilters::default())
                .is_empty()
        );
        for transform in [Affine2::scaling(0.0, 1.0).homography(), behind] {
            let e = effect(transform);
            assert_eq!(e.reach(), None);
            let ops = s.plane(source(), &e, whole, &[whole], TextureFilters::default());
            assert!(ops.is_empty(), "{ops:?}");
        }
        let fine = effect(Homography::identity());
        assert_eq!(fine.reach(), Some(phys(9, 9, 42, 32)));
        let ops = s.plane(
            source(),
            &fine,
            whole,
            &[phys(0, 0, 30, 60)],
            TextureFilters::default(),
        );
        let [DrawOp::Plane { damage, draw, .. }] = &ops[..] else {
            panic!("{ops:?}");
        };
        assert_eq!(damage, &[fb(0, 0, 30, 60)]);
        assert_eq!(draw.filter, Filter::Linear);
    }

    fn whole_f(w: f64, h: f64) -> Rectangle<f64, Buffer> {
        Rectangle::from_size((w, h).into())
    }

    /// m4-plan E9, E13: a texture with a mip chain (a thumbnail) drawn smaller with the
    /// linear filter is sampled through its mips; drawn at its size or larger, or with the
    /// nearest filter, it is not. A texture without a chain never is.
    #[test]
    fn a_mipmapped_texture_drawn_smaller_samples_its_mips() {
        use crate::elements::effect::Radii;

        let s = space(Transform::Normal);
        let filter_of = |mipmapped: bool, dst: Rectangle<i32, Physical>, filter| {
            let ops = texture(
                &s,
                7u32,
                info(40, 40, false).with_mip_chain(mipmapped),
                whole(40.0, 40.0),
                dst,
                &[Rectangle::from_size(dst.size)],
                &[],
                Transform::Normal,
                1.0,
                filter,
                TextureColor::BLEND_SPACE,
            );
            match &ops[..] {
                [DrawOp::Texture { draw, .. }] => draw.filter,
                other => panic!("one texture op: {other:?}"),
            }
        };
        let small = phys(0, 0, 10, 10);
        let same = phys(0, 0, 40, 40);
        assert_eq!(
            filter_of(true, small, TextureFilter::Linear),
            Filter::LinearMipmap
        );
        assert_eq!(filter_of(true, same, TextureFilter::Linear), Filter::Linear);
        assert_eq!(
            filter_of(true, small, TextureFilter::Nearest),
            Filter::Nearest
        );
        assert_eq!(
            filter_of(false, small, TextureFilter::Linear),
            Filter::Linear
        );

        let plane_filter = |mipmapped: bool, k: f64| {
            let source = PlaneSource {
                tex: 7u32,
                info: info(40, 40, false).with_mip_chain(mipmapped),
                src: whole(40.0, 40.0),
                src_transform: Transform::Normal,
            };
            let effect = PlaneEffect {
                area: RoundedArea {
                    rect: Rect::from_edges(0.0, 0.0, 40.0 * k, 40.0 * k).expect("a rect"),
                    radii: Radii::SQUARE,
                },
                transform: Homography::identity(),
                tint: [1.0; 4],
                color: TextureColor::BLEND_SPACE,
            };
            let dst = effect.reach().expect("drawn");
            match &s.plane(
                source,
                &effect,
                dst,
                &[Rectangle::from_size(dst.size)],
                TextureFilters::default(),
            )[..]
            {
                [DrawOp::Plane { draw, .. }] => draw.filter,
                other => panic!("one plane op: {other:?}"),
            }
        };
        assert_eq!(plane_filter(true, 0.25), Filter::LinearMipmap);
        assert_eq!(plane_filter(true, 1.0), Filter::Linear);
        assert_eq!(plane_filter(false, 0.25), Filter::Linear);
    }
}
