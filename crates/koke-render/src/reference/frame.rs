// SPDX-License-Identifier: GPL-3.0-or-later
//! A frame drawn on the CPU: the scene in f64, its captures, and its 8-bit or 10-bit encode.

use koke_color::{EncodePlan, OutputColor};
use koke_geom::{Framebuffer, Homography, Point, Rect, Size};
use koke_gpu::Fourcc;

use super::blur::{self, Blurred};
use super::image::{Image8, Image10, Layout, Layout10};
use super::mesh;
use super::paint::{mixed, paint_color};
use super::shapes::{self, coverage};
use crate::backdrop::{BackdropKey, Backdrops};
use crate::blur::BlurLayout;
use crate::frame::EncodeDamage;
use crate::ops::{
    BackdropEffect, BlendMode, CornerRadii, DrawOp, Filter, ImageAnchor, MESH_CELLS,
    MESH_MARGIN_PX, MeshDraw, Paint, Piece, PlaneDraw, PlanePlace, Premultiplied, Sampling,
    SdfShape, TextureColor, TextureDraw,
};
use crate::post::Warp;
use crate::ycbcr::YcbcrPicture;

/// A texture of the CPU reference: 8-bit premultiplied pixels and their format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefTexture {
    /// The pixels.
    pub image: Image8,
}

impl RefTexture {
    /// The premultiplied color of `draw` at framebuffer point `p`, before `draw.alpha`.
    fn sample(&self, draw: &TextureDraw, p: Point<f64, Framebuffer>) -> [f64; 4] {
        self.sample_at(draw.src_point(p), draw.y_invert, draw.filter)
    }

    /// The premultiplied color at `(s, t)` of a plane that `sampling` stretches the texture
    /// over, clamped to the plane, and half a texel inside the sampled rectangle: nothing from
    /// beyond it (`plane.frag`).
    pub(super) fn sample_plane(
        &self,
        sampling: &Sampling,
        (s, t): (f64, f64),
        filter: Filter,
    ) -> [f64; 4] {
        let at = sampling.at(s.clamp(0.0, 1.0), t.clamp(0.0, 1.0));
        let src = sampling.src;
        let within = |v: f64, lo: f64, hi: f64| {
            let (lo, hi) = (lo + 0.5, hi - 0.5);
            v.clamp(lo, hi.max(lo))
        };
        let at = Point::new(
            within(at.x(), src.left(), src.right()),
            within(at.y(), src.top(), src.bottom()),
        );
        self.sample_at(at, sampling.y_invert, filter)
    }

    /// The premultiplied color at buffer point `b`. The reference holds one level of each
    /// texture, so `LinearMipmap` samples it as `Linear` does.
    fn sample_at(
        &self,
        b: Point<f64, koke_geom::Buffer>,
        y_invert: bool,
        filter: Filter,
    ) -> [f64; 4] {
        let height = f64::from(self.image.height);
        let (x, y) = (b.x(), if y_invert { height - b.y() } else { b.y() });
        match filter {
            Filter::Nearest => self.texel(x.floor(), y.floor()),
            Filter::Linear | Filter::LinearMipmap => {
                let (fx, fy) = (x - 0.5, y - 0.5);
                let (x0, y0) = (fx.floor(), fy.floor());
                let (wx, wy) = (fx - x0, fy - y0);
                let lerp = |a: [f64; 4], b: [f64; 4], w: f64| {
                    std::array::from_fn(|c| a[c] * (1.0 - w) + b[c] * w)
                };
                let top = lerp(self.texel(x0, y0), self.texel(x0 + 1.0, y0), wx);
                let bottom = lerp(self.texel(x0, y0 + 1.0), self.texel(x0 + 1.0, y0 + 1.0), wx);
                lerp(top, bottom, wy)
            }
        }
    }

    /// The texel at (x, y) clamped to the edge, in [0, 1]; X formats have alpha 1.
    fn texel(&self, x: f64, y: f64) -> [f64; 4] {
        let clamp = |v: f64, len: u32| v.clamp(0.0, f64::from(len - 1)) as u32;
        let [r, g, b, a] = self
            .image
            .rgba(clamp(x, self.image.width), clamp(y, self.image.height));
        let alpha = if Layout::of(self.image.format).opaque {
            1.0
        } else {
            f64::from(a) / 255.0
        };
        [
            f64::from(r) / 255.0,
            f64::from(g) / 255.0,
            f64::from(b) / 255.0,
            alpha,
        ]
    }

    fn is_empty(&self) -> bool {
        self.image.width == 0 || self.image.height == 0
    }
}

/// A frame drawn on the CPU. The scene starts transparent black; replay earlier frames'
/// operations to model a persistent scene. Backdrops draw only in the frame that captured
/// them.
#[derive(Debug)]
pub struct RefFrame {
    width: u32,
    height: u32,
    format: Fourcc,
    /// Premultiplied red, green, blue, alpha of each pixel, row by row.
    scene: Vec<[f64; 4]>,
    /// Gives the keys of the captures.
    backdrops: Backdrops,
    captured: Vec<Captured>,
    /// What the encode shows the scene through ([`RefFrame::post_process`]).
    warp: Option<Warp>,
    /// How the blending draws mix ([`DrawOp::Blended`]).
    mode: BlendMode,
}

/// A backdrop the frame captured: the processed pixels of `area`, row by row, or its blur.
#[derive(Clone, Debug)]
struct Captured {
    key: BackdropKey,
    area: Rect<i32, Framebuffer>,
    pixels: Vec<[f64; 4]>,
    blur: Option<Blurred>,
}

impl RefFrame {
    /// A frame with a `width`x`height` scene, encoded into an image of `format`: an 8-bit
    /// format for [`RefFrame::finish`], a 10-bit one for [`RefFrame::finish_10bit`].
    ///
    /// Panics on a format the reference does not support.
    pub fn new(width: u32, height: u32, format: Fourcc) -> Self {
        assert!(
            Layout::get(format).is_some() || Layout10::get(format).is_some(),
            "format {format:?} is not supported by the reference"
        );
        Self {
            width,
            height,
            format,
            scene: vec![[0.0; 4]; width as usize * height as usize],
            backdrops: Backdrops::new(),
            captured: Vec::new(),
            warp: None,
            mode: BlendMode::Normal,
        }
    }

    /// Captures `region` of the scene as drawn so far, processed by `effect`, like
    /// [`FrameRecorder::capture`](crate::FrameRecorder::capture). The backdrop draws in this
    /// frame only.
    pub fn capture(
        &mut self,
        region: Rect<i32, Framebuffer>,
        effect: BackdropEffect,
    ) -> BackdropKey {
        let area = region
            .intersection(&self.bounds())
            .filter(|r| !r.is_empty());
        let layout = match effect {
            BackdropEffect::Blur(filter) => BlurLayout::new(self.bounds().size(), region, &filter),
            BackdropEffect::Copy | BackdropEffect::Invert => None,
        };
        let key = self.backdrops.reserve(area, effect, layout.clone());
        if let Some(area) = area {
            let (pixels, blur) = match (effect, layout) {
                (BackdropEffect::Blur(filter), Some(layout)) => {
                    let size = (self.width, self.height);
                    (
                        Vec::new(),
                        Some(blur::blur(&self.scene, size, &layout, filter)),
                    )
                }
                _ => (
                    self.pixels(area)
                        .map(|(x, y)| processed(effect, self.scene[self.index(x, y)]))
                        .collect(),
                    None,
                ),
            };
            self.captured.push(Captured {
                key: key.clone(),
                area,
                pixels,
                blur,
            });
        }
        key
    }

    /// Draws `op` on the scene.
    pub fn record(&mut self, op: DrawOp<RefTexture>) {
        match op {
            DrawOp::Clear { color, at } => {
                for rect in at {
                    self.draw(rect, false, |_| color.0.map(f64::from));
                }
            }
            DrawOp::Solid { dst, damage, color } => {
                for rect in damage.iter().filter_map(|d| d.intersection(&dst)) {
                    self.draw(rect, true, |_| color.0.map(f64::from));
                }
            }
            DrawOp::Texture {
                tex,
                draw,
                damage,
                blend,
            } => {
                if draw.src.is_empty() || draw.dst.is_empty() || tex.is_empty() {
                    return;
                }
                if draw.color.ycbcr().is_some() {
                    return;
                }
                let alpha = f64::from(draw.alpha);
                for rect in damage.iter().filter_map(|d| d.intersection(&draw.dst)) {
                    self.draw(rect, blend, |p| {
                        colored(&draw.color, tex.sample(&draw, p)).map(|c| c * alpha)
                    });
                }
            }
            DrawOp::TextureYuv { .. } => {
                panic!(
                    "the reference has no YCbCr textures of 8-bit RGB: a YCbCr texture is \
                     drawn by RefFrame::record_ycbcr"
                )
            }
            DrawOp::Backdrop { key, dst, damage } => {
                let Some(captured) = self.captured.iter().find(|c| c.key == key).cloned() else {
                    return;
                };
                let Some(bounds) = dst.intersection(&captured.area) else {
                    return;
                };
                for rect in damage.iter().filter_map(|d| d.intersection(&bounds)) {
                    match &captured.blur {
                        Some(blurred) => self.draw(rect, false, |p| {
                            blurred.at(p.x().floor() as u32, p.y().floor() as u32)
                        }),
                        None => self.draw(rect, false, |p| captured.at(p)),
                    }
                }
            }
            DrawOp::Glass {
                key,
                shape,
                map,
                clip,
                damage,
            } => {
                let Some(captured) = self.captured.iter().find(|c| c.key == key).cloned() else {
                    return;
                };
                let Some(blurred) = captured.blur else {
                    return;
                };
                let fill = SdfShape::Fill {
                    shape,
                    color: Premultiplied([1.0; 4]),
                };
                let Some(bounds) = fill.scene_bounds(&map, clip) else {
                    return;
                };
                let (Ok(bounds), Some(back)) = (bounds.round_out(), map.inverse()) else {
                    return;
                };
                let Some(bounds) = bounds.intersection(&captured.area) else {
                    return;
                };
                for rect in damage.iter().filter_map(|d| d.intersection(&bounds)) {
                    self.draw(rect, true, |p| {
                        let cover = shapes::sdf_color_mapped(&fill, &back, clip.as_ref(), p)[3];
                        let c = blurred.at(p.x().floor() as u32, p.y().floor() as u32);
                        c.map(|v| v * cover)
                    });
                }
            }
            DrawOp::Paint {
                shape,
                paint,
                map,
                clip,
                damage,
            } => {
                let fill = SdfShape::Fill {
                    shape,
                    color: Premultiplied([1.0; 4]),
                };
                let Some(bounds) = fill.scene_bounds(&map, clip) else {
                    return;
                };
                let (Ok(bounds), Some(back)) = (bounds.round_out(), map.inverse()) else {
                    return;
                };
                for rect in damage.iter().filter_map(|d| d.intersection(&bounds)) {
                    self.draw(rect, true, |p| {
                        painted(&fill, &paint, clip.as_ref(), &back, p)
                    });
                }
            }
            DrawOp::Pieces { op, pieces } => {
                for piece in &pieces {
                    self.draw_piece(&op, piece);
                }
            }
            DrawOp::Sky { tex, draw, damage } => {
                if tex.is_empty() {
                    return;
                }
                let size = Size::new(tex.image.width as i32, tex.image.height as i32)
                    .expect("a texture's size");
                let alpha = f64::from(draw.alpha);
                for rect in damage.iter().filter_map(|d| d.intersection(&draw.dst)) {
                    self.draw(rect, true, |p| match draw.texture_point(p, size) {
                        Some(at) => tex.sample_at(at, false, Filter::Linear).map(|c| c * alpha),
                        None => [0.0; 4],
                    });
                }
            }
            DrawOp::Blended { blend, op } => {
                let blends = match &*op {
                    DrawOp::Solid { .. }
                    | DrawOp::Plane { .. }
                    | DrawOp::Sdf { .. }
                    | DrawOp::Paint { .. }
                    | DrawOp::Blended { .. } => true,
                    DrawOp::Texture { blend, .. } => *blend,
                    DrawOp::Pieces { op, .. } => matches!(
                        **op,
                        DrawOp::Plane { .. } | DrawOp::Sdf { .. } | DrawOp::Paint { .. }
                    ),
                    _ => false,
                };
                if blends {
                    let outer = std::mem::replace(&mut self.mode, blend);
                    self.record(*op);
                    self.mode = outer;
                }
            }
            DrawOp::Plane { tex, draw, damage } => {
                self.draw_plane(&draw.place, &damage, |at| plane_color(&tex, &draw, at));
            }
            DrawOp::Crossfade {
                old,
                new,
                draw,
                damage,
            } => {
                if draw.old.src.is_empty() || draw.new.src.is_empty() {
                    return;
                }
                if old.is_empty() || new.is_empty() {
                    return;
                }
                let t = f64::from(draw.t.clamp(0.0, 1.0));
                let tint = draw.tint.0.map(f64::from);
                self.draw_plane(&draw.place, &damage, |at| {
                    let a = old.sample_plane(&draw.old, at, draw.filter);
                    let b = new.sample_plane(&draw.new, at, draw.filter);
                    let mixed = std::array::from_fn(|i| a[i] * (1.0 - t) + b[i] * t);
                    let c = adapted(draw.adapt.as_ref(), mixed);
                    std::array::from_fn(|i| c[i] * tint[i])
                });
            }
            DrawOp::Sdf {
                shape,
                map,
                clip,
                damage,
            } => {
                let Some(bounds) = shape.scene_bounds(&map, clip) else {
                    return;
                };
                let Ok(bounds) = bounds.round_out() else {
                    return;
                };
                let Some(back) = map.inverse() else {
                    return;
                };
                for rect in damage.iter().filter_map(|d| d.intersection(&bounds)) {
                    self.draw(rect, true, |p| {
                        shapes::sdf_color_mapped(&shape, &back, clip.as_ref(), p)
                    });
                }
            }
            // The reference draws the built-in path a user draw falls back to.
            DrawOp::User {
                tex, draw, damage, ..
            } => self.record(draw.fallback(tex, damage)),
            DrawOp::Mesh { tex, draw, damage } => {
                if draw.sampling.src.is_empty() || tex.is_empty() {
                    return;
                }
                self.draw_mesh(&draw, &damage, |_, at| {
                    adapted(
                        draw.adapt.as_ref(),
                        tex.sample_plane(&draw.sampling, at, draw.filter),
                    )
                });
            }
            // The reference runs no user's shader.
            DrawOp::ShadedGlass { .. } => {}
            DrawOp::MeshGlass {
                key,
                mask,
                draw,
                damage,
            } => {
                let Some(captured) = self.captured.iter().find(|c| c.key == key).cloned() else {
                    return;
                };
                let Some(blurred) = captured.blur else {
                    return;
                };
                if draw.sampling.src.is_empty() || mask.is_empty() {
                    return;
                }
                let damage: Vec<_> = damage
                    .iter()
                    .filter_map(|d| d.intersection(&captured.area))
                    .collect();
                let square = MeshDraw {
                    radii: CornerRadii::SQUARE,
                    ..draw
                };
                self.draw_mesh(&square, &damage, |(x, y), at| {
                    let cover = mask.sample_plane(&draw.sampling, at, draw.filter)[3];
                    blurred.at(x, y).map(|c| c * cover)
                });
            }
        }
    }

    /// Draws the YCbCr picture `picture` as [`DrawOp::TextureYuv`] draws a YCbCr texture with
    /// `draw`, limited to `damage`, blended over the scene if `blend`: at each pixel center,
    /// what the shader path samples of the picture ([`YcbcrPicture::sample`]) decoded and
    /// adapted by `draw.color` (koke-color's `SurfaceDecode::apply`, then
    /// `OutputAdapt::apply`), times the opacity. A decode without YCbCr (or none) draws
    /// nothing, as on the GPU.
    pub fn record_ycbcr(
        &mut self,
        picture: &YcbcrPicture,
        draw: &TextureDraw,
        damage: &[Rect<i32, Framebuffer>],
        blend: bool,
    ) {
        let Some(ycbcr) = draw.color.ycbcr() else {
            return;
        };
        if draw.src.is_empty() || draw.dst.is_empty() {
            return;
        }
        let alpha = f64::from(draw.alpha);
        for rect in damage.iter().filter_map(|d| d.intersection(&draw.dst)) {
            self.draw(rect, blend, |p| {
                let sample = picture.sample(
                    draw.src_point(p),
                    draw.y_invert,
                    draw.filter,
                    ycbcr.chroma_location,
                );
                colored(&draw.color, sample).map(|c| c * alpha)
            });
        }
    }

    /// Blends what `shade` gives (from the pixel and the plane's fraction `(s, t)`) times the
    /// tint and the coverage at each pixel that a triangle of `draw`'s grid covers within
    /// `damage`, once for each triangle that covers it.
    fn draw_mesh(
        &mut self,
        draw: &MeshDraw,
        damage: &[Rect<i32, Framebuffer>],
        shade: impl Fn((u32, u32), (f64, f64)) -> [f64; 4],
    ) {
        let Some(bounds) = draw.bounds().and_then(|b| b.round_out().ok()) else {
            return;
        };
        let (w, h) = (draw.size.w(), draw.size.h());
        let plane = Rect::from_size(draw.size);
        let tint = draw.tint.0.map(f64::from);
        let vertices = draw.surface.vertices(MESH_CELLS, MESH_MARGIN_PX);
        for rect in damage.iter().filter_map(|d| d.intersection(&bounds)) {
            let Some(rect) = rect.intersection(&self.bounds()) else {
                continue;
            };
            mesh::cover(&vertices, MESH_CELLS, rect, |x, y, f| {
                let scale = |v: [f64; 2]| [v[0] * w, v[1] * h];
                let local = scale(f.uv);
                let d = shapes::rounded_rect(local, &plane, draw.radii);
                let cover = coverage(d, scale(f.dx), scale(f.dy));
                if cover == 0.0 {
                    return;
                }
                let c = shade((x, y), (f.uv[0], f.uv[1]));
                let src: [f64; 4] = std::array::from_fn(|i| c[i] * tint[i] * cover);
                let i = self.index(x, y);
                let dst = self.scene[i];
                self.scene[i] = std::array::from_fn(|c| src[c] + dst[c] * (1.0 - src[3]));
            });
        }
    }

    /// Blends what `shade` gives at each covered pixel of `place` (from the plane's fraction
    /// `(s, t)` at the pixel center), times the pixel's coverage, over `damage`.
    fn draw_plane(
        &mut self,
        place: &PlanePlace,
        damage: &[Rect<i32, Framebuffer>],
        shade: impl Fn((f64, f64)) -> [f64; 4],
    ) {
        if place.plane.is_empty() {
            return;
        }
        let Ok(quad) = place.transform.project(place.plane) else {
            return;
        };
        let Some(inverse) = place.transform.inverse() else {
            return;
        };
        let Ok(bounds) = quad.bounds().grown(1.0).and_then(|b| b.round_out()) else {
            return;
        };
        for rect in damage.iter().filter_map(|d| d.intersection(&bounds)) {
            self.draw(rect, true, |p| on_plane(place, &inverse, p, &shade));
        }
    }

    /// Draws what `op` shows in `piece` ([`DrawOp::Pieces`]).
    fn draw_piece(&mut self, op: &DrawOp<RefTexture>, piece: &Piece) {
        let (Some(corners), Some(bounds), Some(back)) =
            (piece.corners(), piece.bounds(), piece.map.inverse())
        else {
            return;
        };
        let mut bounds = bounds;
        let mut blur = None;
        if let DrawOp::Glass { key, .. } = op {
            let captured = self.captured.iter().find(|c| c.key == *key);
            let Some((area, blurred)) = captured.and_then(|c| Some((c.area, c.blur.clone()?)))
            else {
                return;
            };
            let Some(within) = bounds.intersection(&area) else {
                return;
            };
            (bounds, blur) = (within, Some(blurred));
        }
        let shade = |p: Point<f64, Framebuffer>| match op {
            DrawOp::Glass { shape, clip, .. } => {
                let fill = SdfShape::Fill {
                    shape: *shape,
                    color: Premultiplied([1.0; 4]),
                };
                let cover = shapes::sdf_color_mapped(&fill, &back, clip.as_ref(), p)[3];
                let blurred = blur.as_ref().expect("a glass has its blur");
                let c = blurred.at(p.x().floor() as u32, p.y().floor() as u32);
                c.map(|v| v * cover)
            }
            DrawOp::Plane { tex, draw, .. } => {
                on_plane(&draw.place, &back, p, &|at| plane_color(tex, draw, at))
            }
            DrawOp::Sdf { shape, clip, .. } => {
                shapes::sdf_color_mapped(shape, &back, clip.as_ref(), p)
            }
            DrawOp::Paint {
                shape, paint, clip, ..
            } => {
                let fill = SdfShape::Fill {
                    shape: *shape,
                    color: Premultiplied([1.0; 4]),
                };
                painted(&fill, paint, clip.as_ref(), &back, p)
            }
            _ => [0.0; 4],
        };
        for rect in op.damage().iter().filter_map(|d| d.intersection(&bounds)) {
            self.draw(rect, true, |p| {
                if within(corners, p) {
                    shade(p)
                } else {
                    [0.0; 4]
                }
            });
        }
    }

    /// Post-processes the frame as
    /// [`FrameRecorder::post_process`](crate::FrameRecorder::post_process) does: its encode
    /// shows the scene through `warp`, sampled at each pixel center's source with the warp's
    /// filter, and encodes the whole frame.
    pub fn post_process(&mut self, warp: Warp) {
        self.warp = Some(warp);
    }

    /// Encodes the scene into an 8-bit image with the SDR plan (M1a's encode):
    /// [`RefFrame::finish_8bit`] with `OutputColor::Sdr`'s plan.
    ///
    /// Panics as [`RefFrame::finish_8bit`] does.
    pub fn finish(self, encode: &EncodeDamage, previous: Option<&Image8>) -> Image8 {
        self.finish_8bit(&OutputColor::Sdr.encode_plan(), encode, previous)
    }

    /// Encodes the scene into an 8-bit image with `color` (an SDR plan: SDR's own, or the
    /// tone-mapped capture of an HDR output). Pixels outside `encode` come from `previous`,
    /// or are zero without it.
    ///
    /// Panics if the frame's format is not an 8-bit format, if `color` is a PQ plan (which
    /// needs 10 bits, as the renderer's `ContractError::EncodeTarget` says), or if
    /// `previous` differs in size or format.
    pub fn finish_8bit(
        self,
        color: &EncodePlan,
        encode: &EncodeDamage,
        previous: Option<&Image8>,
    ) -> Image8 {
        assert!(
            color.pq().is_none(),
            "a PQ encode needs a 10-bit format (finish_10bit)"
        );
        let layout = Layout::get(self.format).unwrap_or_else(|| {
            panic!(
                "{:?} is not an 8-bit format (finish_10bit encodes 10-bit ones)",
                self.format
            )
        });
        if let Some(p) = previous {
            assert!(
                (p.width, p.height, p.format) == (self.width, self.height, self.format),
                "the previous image differs in size or format from the frame"
            );
        }
        let mut out = Image8::from_fn(self.width, self.height, self.format, |x, y| {
            previous.map_or([0; 4], |p| p.rgba(x, y))
        });
        for (x, y, c) in self.encoded(color, encode, layout.opaque) {
            let at = y as usize * out.stride as usize + x as usize * 4;
            layout.store(
                &mut out.bytes[at..at + 4],
                c.map(|v| (v * 255.0).round() as u8),
            );
        }
        out
    }

    /// Encodes the scene into a 10-bit image with `color`. Pixels outside `encode` come
    /// from `previous`, or are zero without it.
    ///
    /// Panics if the frame's format is not a 10-bit format, or if `previous` differs in
    /// size or format.
    pub fn finish_10bit(
        self,
        color: &EncodePlan,
        encode: &EncodeDamage,
        previous: Option<&Image10>,
    ) -> Image10 {
        let layout = Layout10::get(self.format).unwrap_or_else(|| {
            panic!(
                "{:?} is not a 10-bit format (finish encodes 8-bit ones)",
                self.format
            )
        });
        if let Some(p) = previous {
            assert!(
                (p.width, p.height, p.format) == (self.width, self.height, self.format),
                "the previous image differs in size or format from the frame"
            );
        }
        let mut out = Image10::from_fn(self.width, self.height, self.format, |x, y| {
            previous.map_or([0; 4], |p| p.rgba(x, y))
        });
        for (x, y, [r, g, b, a]) in self.encoded(color, encode, layout.opaque) {
            let code = |v: f64, max: u16| (v * f64::from(max)).round() as u16;
            let color = |v| code(v, Image10::MAX_COLOR);
            let at = y as usize * out.stride as usize + x as usize * 4;
            layout.store(
                &mut out.bytes[at..at + 4],
                [color(r), color(g), color(b), code(a, Image10::MAX_ALPHA)],
            );
        }
        out
    }

    /// The pixels of `encode` and their encoded values in [0, 1]: red, green and blue
    /// through `color`, alpha with NaN as 0 clamped to [0, 1] (1 for an `opaque` target).
    fn encoded(
        &self,
        color: &EncodePlan,
        encode: &EncodeDamage,
        opaque: bool,
    ) -> Vec<(u32, u32, [f64; 4])> {
        let rects = match (encode, self.warp) {
            (EncodeDamage::Full, _) | (_, Some(_)) => vec![self.bounds()],
            (EncodeDamage::Partial(rects), None) => rects.clone(),
        };
        let mut out = Vec::new();
        for rect in rects {
            for (x, y) in self.pixels(rect) {
                let [r, g, b, a] = match &self.warp {
                    None => self.scene[self.index(x, y)],
                    Some(warp) => {
                        let at = Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
                        self.sample_scene(warp.source(at), warp.filter())
                    }
                };
                let [r, g, b] = color.apply([r, g, b]);
                let a = if opaque {
                    1.0
                } else if a.is_nan() {
                    0.0
                } else {
                    a.clamp(0.0, 1.0)
                };
                out.push((x, y, [r, g, b, a]));
            }
        }
        out
    }

    /// The scene at point `p` as the encode's sampler reads it: the texel there (nearest),
    /// or the four around it weighed (linear); clamped to the scene's edge.
    fn sample_scene(&self, p: Point<f64, Framebuffer>, filter: Filter) -> [f64; 4] {
        let (w, h) = (i64::from(self.width), i64::from(self.height));
        let texel = |x: i64, y: i64| {
            let (x, y) = (x.clamp(0, w - 1), y.clamp(0, h - 1));
            self.scene[self.index(x as u32, y as u32)]
        };
        match filter {
            Filter::Nearest => texel(p.x().floor() as i64, p.y().floor() as i64),
            Filter::Linear | Filter::LinearMipmap => {
                let (fx, fy) = (p.x() - 0.5, p.y() - 0.5);
                let (x0, y0) = (fx.floor(), fy.floor());
                let (tx, ty) = (fx - x0, fy - y0);
                let (x0, y0) = (x0 as i64, y0 as i64);
                let [a, b, c, d] = [
                    texel(x0, y0),
                    texel(x0 + 1, y0),
                    texel(x0, y0 + 1),
                    texel(x0 + 1, y0 + 1),
                ];
                std::array::from_fn(|i| {
                    let top = a[i] * (1.0 - tx) + b[i] * tx;
                    let bottom = c[i] * (1.0 - tx) + d[i] * tx;
                    top * (1.0 - ty) + bottom * ty
                })
            }
        }
    }

    /// Writes `shade` (premultiplied, at each pixel center) over `rect` clipped to the
    /// scene, blended with premultiplied source-over or replacing.
    fn draw(
        &mut self,
        rect: Rect<i32, Framebuffer>,
        blend: bool,
        mut shade: impl FnMut(Point<f64, Framebuffer>) -> [f64; 4],
    ) {
        for (x, y) in self.pixels(rect) {
            let src = shade(Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
            let i = self.index(x, y);
            let dst = self.scene[i];
            self.scene[i] = if blend {
                mixed(self.mode, src, dst)
            } else {
                src
            };
        }
    }

    fn bounds(&self) -> Rect<i32, Framebuffer> {
        let dim = |v: u32| i32::try_from(v).expect("the frame size fits in i32");
        Rect::from_size(Size::new(dim(self.width), dim(self.height)).expect("a valid size"))
    }

    /// The pixels of `rect` inside the scene, row by row.
    fn pixels(&self, rect: Rect<i32, Framebuffer>) -> impl Iterator<Item = (u32, u32)> + use<> {
        let r = rect.intersection(&self.bounds());
        let (left, top, right, bottom) =
            r.map_or((0, 0, 0, 0), |r| (r.left(), r.top(), r.right(), r.bottom()));
        (top..bottom).flat_map(move |y| (left..right).map(move |x| (x as u32, y as u32)))
    }

    fn index(&self, x: u32, y: u32) -> usize {
        y as usize * self.width as usize + x as usize
    }
}

/// What `shade` gives at the fraction `(s, t)` of the plane at `place` that the scene's pixel
/// center `p` shows, times how far the plane covers the pixel; `back` maps the scene onto the
/// plane's units.
fn on_plane(
    place: &PlanePlace,
    back: &Homography<Framebuffer, Framebuffer>,
    p: Point<f64, Framebuffer>,
    shade: &impl Fn((f64, f64)) -> [f64; 4],
) -> [f64; 4] {
    let (Ok(local), Ok(j)) = (back.map(p), back.jacobian(p)) else {
        return [0.0; 4];
    };
    let plane = place.plane;
    let d = shapes::rounded_rect([local.x(), local.y()], &plane, place.radii);
    let cover = coverage(d, [j[0][0], j[1][0]], [j[0][1], j[1][1]]);
    if cover == 0.0 {
        return [0.0; 4];
    }
    let at = (
        (local.x() - plane.left()) / plane.width(),
        (local.y() - plane.top()) / plane.height(),
    );
    shade(at).map(|c| c * cover)
}

/// What the plane `draw` of `tex` shows at its fraction `at`, uncovered.
fn plane_color(tex: &RefTexture, draw: &PlaneDraw, at: (f64, f64)) -> [f64; 4] {
    if draw.sampling.src.is_empty() || tex.is_empty() || draw.color.ycbcr().is_some() {
        return [0.0; 4];
    }
    let c = colored(
        &draw.color,
        tex.sample_plane(&draw.sampling, at, draw.filter),
    );
    std::array::from_fn(|i| c[i] * f64::from(draw.tint.0[i]))
}

/// What `fill` filled by `paint` within `clip` leaves at the scene's pixel center `p`; `back`
/// maps the scene onto the shape's units.
fn painted(
    fill: &SdfShape,
    paint: &Paint<RefTexture>,
    clip: Option<&Rect<f64, Framebuffer>>,
    back: &Homography<Framebuffer, Framebuffer>,
    p: Point<f64, Framebuffer>,
) -> [f64; 4] {
    if paint.texture().is_some_and(RefTexture::is_empty) {
        return [0.0; 4];
    }
    let cover = shapes::sdf_color_mapped(fill, back, clip, p)[3];
    let (Ok(local), Ok([[a, b], [c, d]])) = (back.map(p), back.jacobian(p)) else {
        return [0.0; 4];
    };
    // An image fixed to the target is read where the pixel lies.
    let color = match paint {
        Paint::Image { image, .. } if image.anchor == ImageAnchor::Target => {
            paint_color(paint, p, [1.0, 0.0], [0.0, 1.0])
        }
        _ => paint_color(paint, local, [a, c], [b, d]),
    };
    color.map(|v| v * cover)
}

/// Whether the convex quadrilateral of `corners` (in a triangle strip's order) holds `p`; of
/// two that share an edge, one alone holds a point on it.
fn within([a, b, c, d]: [Point<f64, Framebuffer>; 4], p: Point<f64, Framebuffer>) -> bool {
    let round = [a, b, d, c];
    let across = |from: Point<f64, _>, to: Point<f64, _>, p: Point<f64, _>| {
        (to.x() - from.x()) * (p.y() - from.y()) - (to.y() - from.y()) * (p.x() - from.x())
    };
    let turn = across(a, b, d) + across(a, d, c);
    (0..4).all(|i| {
        let (from, to) = if turn > 0.0 {
            (round[i], round[(i + 1) % 4])
        } else {
            (round[(i + 1) % 4], round[i])
        };
        let side = across(from, to, p);
        let (dx, dy) = (to.x() - from.x(), to.y() - from.y());
        from == to || side > 0.0 || (side == 0.0 && (dy > 0.0 || (dy == 0.0 && dx > 0.0)))
    })
}

/// The blend-space color of a texture's premultiplied `sample` (what texture_color.frag,
/// plane_color.frag, crossfade_adapt.frag and mesh_adapt.frag compute): decoded by koke-color's
/// `SurfaceDecode::apply`, then adapted by its `OutputAdapt::apply`; as it is without either.
fn colored(color: &TextureColor, sample: [f64; 4]) -> [f64; 4] {
    let decoded = color.decode.map_or(sample, |d| d.apply(sample));
    adapted(color.adapt.as_ref(), decoded)
}

/// A premultiplied blend-space `color` adapted by `adapt` (koke-color's `OutputAdapt::apply`);
/// as it is without one.
fn adapted(adapt: Option<&koke_color::OutputAdapt>, color: [f64; 4]) -> [f64; 4] {
    adapt.map_or(color, |a| a.apply(color))
}

impl Captured {
    /// The captured pixel at framebuffer point `p`, which lies in the area.
    fn at(&self, p: Point<f64, Framebuffer>) -> [f64; 4] {
        let x = p.x().floor() as i32 - self.area.left();
        let y = p.y().floor() as i32 - self.area.top();
        let width = self.area.width();
        self.pixels[(y * width + x) as usize]
    }
}

/// The scene pixel `c` processed by `effect`.
fn processed(effect: BackdropEffect, c: [f64; 4]) -> [f64; 4] {
    match effect {
        BackdropEffect::Copy | BackdropEffect::Blur(_) => c,
        BackdropEffect::Invert => {
            let invert = |v: f64| 1.0 - if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
            [invert(c[0]), invert(c[1]), invert(c[2]), c[3]]
        }
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Framebuffer, Rect, Transform};

    use super::*;
    use crate::ops::{Filter, Premultiplied, TextureDraw};

    const BLUE: Premultiplied = Premultiplied([0.0, 0.0, 1.0, 1.0]);

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    fn frame(format: Fourcc) -> RefFrame {
        let mut f = RefFrame::new(4, 3, format);
        f.record(DrawOp::Clear {
            color: BLUE,
            at: vec![rect(0, 0, 4, 3)],
        });
        f
    }

    fn solid(dst: Rect<i32, Framebuffer>, color: [f32; 4]) -> DrawOp<RefTexture> {
        DrawOp::Solid {
            dst,
            damage: vec![dst],
            color: Premultiplied(color),
        }
    }

    /// A 3x2 texture whose texel (x, y) is [10 x + 1, 10 y + 1, 7, 255].
    fn texture(format: Fourcc) -> RefTexture {
        RefTexture {
            image: Image8::from_fn(3, 2, format, |x, y| {
                [10 * x as u8 + 1, 10 * y as u8 + 1, 7, 255]
            }),
        }
    }

    fn draw_1to1(uv_transform: Transform, y_invert: bool) -> TextureDraw {
        let dst = if matches!(
            uv_transform,
            Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270
        ) {
            rect(1, 0, 3, 3)
        } else {
            rect(1, 1, 4, 3)
        };
        TextureDraw {
            src: Rect::from_edges(0.0, 0.0, 3.0, 2.0).unwrap(),
            dst,
            uv_transform,
            y_invert,
            alpha: 1.0,
            filter: Filter::Nearest,
            color: Default::default(),
            added_rows: 0,
        }
    }

    fn textured(tex: RefTexture, draw: TextureDraw, blend: bool) -> DrawOp<RefTexture> {
        DrawOp::Texture {
            tex,
            draw,
            damage: vec![draw.dst],
            blend,
        }
    }

    fn encode(f: RefFrame) -> Image8 {
        f.finish(&EncodeDamage::Full, None)
    }

    /// m4-plan E16 (a window wrot turns, its decoration with it): a 20x20 white square
    /// turned by 45° about its middle (10, 10) leaves its old corners and reaches its tips
    /// (10 ± 14.14); unturned it is the square.
    #[test]
    fn a_turned_shape_draws_turned_about_its_map() {
        use koke_geom::{Affine2, Point};

        use crate::ops::{CornerRadii, RoundedRect, SdfShape};

        let square = |map: Affine2<Framebuffer>| {
            let mut f = RefFrame::new(32, 32, Fourcc::ARGB8888);
            f.record(DrawOp::Clear {
                color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
                at: vec![rect(0, 0, 32, 32)],
            });
            f.record(DrawOp::Sdf {
                shape: SdfShape::Fill {
                    shape: RoundedRect {
                        rect: Rect::from_edges(0.0, 0.0, 20.0, 20.0).unwrap(),
                        radii: CornerRadii::SQUARE,
                    },
                    color: Premultiplied([1.0; 4]),
                },
                map: map.homography(),
                clip: None,
                damage: vec![rect(0, 0, 32, 32)],
            });
            encode(f)
        };
        let straight = square(Affine2::identity());
        assert_eq!(straight.rgba(1, 1)[0], 255);
        assert_eq!(straight.rgba(22, 10)[0], 0);
        let turned =
            square(Affine2::rotation(std::f64::consts::FRAC_PI_4).about(Point::new(10.0, 10.0)));
        assert_eq!(turned.rgba(1, 1)[0], 0, "the old corner is out");
        assert_eq!(turned.rgba(22, 10)[0], 255, "the right tip reaches 24.1");
        assert_eq!(turned.rgba(10, 10)[0], 255);
        assert_eq!(turned.rgba(25, 10)[0], 0, "past the tip");
    }

    /// m4-plan E12 (a shape on a cube's face): a 20x20 white square seen in perspective
    /// (`x' = x / (1 + x / 40)`) and clipped to its left half in its own units: covered
    /// left of the clip's image (10 / 1.25 = 8), not right of it; the clip's edge is covered
    /// by a scene pixel's image there (the pixel at 8.5, 0.49 of a pixel past it). Unclipped, the square reaches 20 / 1.5 = 13.3.
    #[test]
    fn a_projected_shape_draws_within_its_clip() {
        use koke_geom::Homography;

        use crate::ops::{CornerRadii, RoundedRect, SdfShape};

        let square = |clip: Option<Rect<f64, Framebuffer>>| {
            let mut f = RefFrame::new(32, 32, Fourcc::ARGB8888);
            f.record(DrawOp::Clear {
                color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
                at: vec![rect(0, 0, 32, 32)],
            });
            f.record(DrawOp::Sdf {
                shape: SdfShape::Fill {
                    shape: RoundedRect {
                        rect: Rect::from_edges(0.0, 0.0, 20.0, 20.0).unwrap(),
                        radii: CornerRadii::SQUARE,
                    },
                    color: Premultiplied([1.0; 4]),
                },
                map: Homography::from_rows([
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [1.0 / 40.0, 0.0, 1.0],
                ]),
                clip,
                damage: vec![rect(0, 0, 32, 32)],
            });
            encode(f)
        };
        let whole = square(None);
        assert_eq!(whole.rgba(12, 4)[0], 255, "x = 12.5 is 18.2 on the square");
        assert_eq!(whole.rgba(14, 4)[0], 0);
        let clipped = square(Some(Rect::from_edges(-5.0, -5.0, 10.0, 30.0).unwrap()));
        assert_eq!(clipped.rgba(7, 4)[0], 255);
        assert_eq!(clipped.rgba(9, 4)[0], 0, "x = 9.5 is 12.5, past the clip");
        let edge = clipped.rgba(8, 4)[0];
        assert!(edge > 0 && edge < 255, "the clip's edge is covered: {edge}");
    }

    /// m4-plan E18: a frame zoomed 2× about (4, 4), sampled nearest, shows at its left
    /// and right ends the green stripe of its middle (sources 2.25 and 5.75), whatever the
    /// damage asked; a fisheye there leaves the ends as they are.
    #[test]
    fn a_warped_frame_shows_its_scene_through_the_warp() {
        use crate::ops::Filter;

        let stripes = |warp: Option<Warp>| {
            let mut f = RefFrame::new(8, 8, Fourcc::ARGB8888);
            for (l, r, color) in [
                (0, 2, [1.0, 0.0, 0.0, 1.0]),
                (2, 6, [0.0, 1.0, 0.0, 1.0]),
                (6, 8, [0.0, 0.0, 1.0, 1.0]),
            ] {
                f.record(DrawOp::Clear {
                    color: Premultiplied(color),
                    at: vec![rect(l, 0, r, 8)],
                });
            }
            if let Some(warp) = warp {
                f.post_process(warp);
            }
            f.finish(&EncodeDamage::Partial(vec![rect(3, 3, 4, 4)]), None)
        };
        let center = Point::new(4.0, 4.0);
        let zoomed = stripes(Some(Warp::Zoom {
            center,
            factor: 2.0,
            filter: Filter::Nearest,
        }));
        assert_eq!(zoomed.rgba(0, 4), [0, 255, 0, 255]);
        assert_eq!(zoomed.rgba(7, 4), [0, 255, 0, 255]);
        let lens = stripes(Some(Warp::Fisheye {
            center,
            radius: 3.0,
            zoom: 7.0,
        }));
        assert_eq!(lens.rgba(0, 0), [255, 0, 0, 255]);
        assert_eq!(lens.rgba(7, 7), [0, 0, 255, 255]);
        let plain = stripes(None);
        assert_eq!(plain.rgba(0, 4), [0, 0, 0, 0], "outside the damage");
    }

    #[test]
    fn premultiplied_src_over_by_hand() {
        let mut f = frame(Fourcc::ARGB8888);
        f.record(solid(rect(0, 0, 1, 1), [0.4, 0.0, 0.0, 0.4]));
        let img = encode(f);
        // 0.4 red over opaque blue: (0.4, 0, 0.6, 1).
        assert_eq!(img.rgba(0, 0), [102, 0, 153, 255]);
        assert_eq!(img.rgba(1, 0), [0, 0, 255, 255]);
    }

    #[test]
    fn clear_replaces_without_blending() {
        let mut f = frame(Fourcc::ARGB8888);
        f.record(DrawOp::Clear {
            color: Premultiplied([0.2, 0.0, 0.0, 0.2]),
            at: vec![rect(0, 0, 1, 1)],
        });
        assert_eq!(encode(f).rgba(0, 0), [51, 0, 0, 51]);
    }

    #[test]
    fn encode_clamps_and_scrubs_nan() {
        let mut f = frame(Fourcc::ABGR8888);
        f.record(DrawOp::Clear {
            color: Premultiplied([2.0, -1.0, f32::NAN, 0.6]),
            at: vec![rect(0, 0, 1, 1)],
        });
        assert_eq!(encode(f).rgba(0, 0), [255, 0, 0, 153]);
    }

    #[test]
    fn damage_limits_the_draw() {
        let mut f = frame(Fourcc::ARGB8888);
        f.record(DrawOp::Solid {
            dst: rect(0, 0, 4, 3),
            damage: vec![rect(1, 1, 2, 2), rect(3, 2, 9, 9)],
            color: Premultiplied([1.0, 0.0, 0.0, 1.0]),
        });
        let img = encode(f);
        let red: Vec<(u32, u32)> = (0..3)
            .flat_map(|y| (0..4).map(move |x| (x, y)))
            .filter(|&(x, y)| img.rgba(x, y) == [255, 0, 0, 255])
            .collect();
        assert_eq!(red, [(1, 1), (3, 2)]);
    }

    #[test]
    fn damage_is_clipped_to_dst() {
        let mut f = frame(Fourcc::ARGB8888);
        f.record(DrawOp::Solid {
            dst: rect(0, 0, 1, 1),
            damage: vec![rect(0, 0, 4, 3)],
            color: Premultiplied([1.0, 0.0, 0.0, 1.0]),
        });
        let img = encode(f);
        assert_eq!(img.rgba(0, 0), [255, 0, 0, 255]);
        assert_eq!(img.rgba(1, 0), [0, 0, 255, 255]);
    }

    /// The texel of the 3x2 texture shown at dst pixel (x, y) of `draw_1to1(t, false)`.
    fn expected_texel(t: Transform, x: u32, y: u32) -> (u32, u32) {
        match t {
            Transform::Normal => (x - 1, y - 1),
            Transform::_90 => (y, 2 - x),
            Transform::_180 => (3 - x, 2 - y),
            Transform::_270 => (2 - y, x - 1),
            Transform::Flipped => (3 - x, y - 1),
            Transform::Flipped90 => (y, x - 1),
            Transform::Flipped180 => (x - 1, 2 - y),
            Transform::Flipped270 => (2 - y, 2 - x),
        }
    }

    #[test]
    fn nearest_texture_maps_texels_for_all_8() {
        for t in Transform::ALL {
            let draw = draw_1to1(t, false);
            let mut f = frame(Fourcc::ARGB8888);
            f.record(textured(texture(Fourcc::ARGB8888), draw, false));
            let img = encode(f);
            for y in draw.dst.top()..draw.dst.bottom() {
                for x in draw.dst.left()..draw.dst.right() {
                    let (x, y) = (x as u32, y as u32);
                    let (tx, ty) = expected_texel(t, x, y);
                    assert_eq!(
                        img.rgba(x, y),
                        [10 * tx as u8 + 1, 10 * ty as u8 + 1, 7, 255],
                        "{t:?} at ({x}, {y})"
                    );
                }
            }
        }
    }

    #[test]
    fn y_invert_flips_the_stored_rows() {
        let mut f = frame(Fourcc::ARGB8888);
        f.record(textured(
            texture(Fourcc::ARGB8888),
            draw_1to1(Transform::Normal, true),
            false,
        ));
        let img = encode(f);
        assert_eq!(img.rgba(1, 1), [1, 11, 7, 255]);
        assert_eq!(img.rgba(3, 2), [21, 1, 7, 255]);
    }

    #[test]
    fn texture_alpha_scales_premultiplied_texels() {
        let tex = RefTexture {
            image: Image8::from_fn(1, 1, Fourcc::ABGR8888, |_, _| [204, 0, 0, 204]),
        };
        let mut draw = draw_1to1(Transform::Normal, false);
        draw.src = Rect::from_edges(0.0, 0.0, 1.0, 1.0).unwrap();
        draw.dst = rect(0, 0, 1, 1);
        draw.alpha = 0.5;
        let mut f = frame(Fourcc::ARGB8888);
        f.record(textured(tex, draw, true));
        // 0.8 * 0.5 = 0.4 red over opaque blue.
        assert_eq!(encode(f).rgba(0, 0), [102, 0, 153, 255]);
    }

    #[test]
    fn x_format_texture_samples_alpha_one() {
        let tex = RefTexture {
            image: Image8::from_fn(1, 1, Fourcc::XRGB8888, |_, _| [255, 0, 0, 0]),
        };
        let mut draw = draw_1to1(Transform::Normal, false);
        draw.src = Rect::from_edges(0.0, 0.0, 1.0, 1.0).unwrap();
        draw.dst = rect(0, 0, 1, 1);
        let mut f = frame(Fourcc::ARGB8888);
        f.record(textured(tex, draw, true));
        assert_eq!(encode(f).rgba(0, 0), [255, 0, 0, 255]);
    }

    #[test]
    fn x_format_target_encodes_alpha_one() {
        let mut f = RefFrame::new(1, 1, Fourcc::XBGR8888);
        f.record(solid(rect(0, 0, 1, 1), [0.2, 0.0, 0.0, 0.2]));
        assert_eq!(encode(f).rgba(0, 0), [51, 0, 0, 255]);
    }

    #[test]
    fn linear_filter_interpolates_between_texel_centers() {
        let tex = RefTexture {
            image: Image8::from_fn(2, 1, Fourcc::ABGR8888, |x, _| {
                let v = if x == 0 { 0 } else { 255 };
                [v, v, v, 255]
            }),
        };
        let draw = TextureDraw {
            src: Rect::from_edges(0.0, 0.0, 2.0, 1.0).unwrap(),
            dst: rect(0, 0, 4, 1),
            uv_transform: Transform::Normal,
            y_invert: false,
            alpha: 1.0,
            filter: Filter::Linear,
            color: Default::default(),
            added_rows: 0,
        };
        let mut f = RefFrame::new(4, 1, Fourcc::ABGR8888);
        f.record(textured(tex, draw, false));
        let img = encode(f);
        let reds: Vec<u8> = (0..4).map(|x| img.rgba(x, 0)[0]).collect();
        assert_eq!(reds, [0, 64, 191, 255]);
    }

    #[test]
    fn empty_src_draws_nothing() {
        let mut draw = draw_1to1(Transform::Normal, false);
        draw.src = Rect::from_edges(1.0, 0.0, 1.0, 2.0).unwrap();
        let mut f = frame(Fourcc::ARGB8888);
        f.record(textured(texture(Fourcc::ARGB8888), draw, false));
        assert_eq!(encode(f).rgba(2, 2), [0, 0, 255, 255]);
    }

    #[test]
    fn partial_encode_keeps_previous_outside_damage() {
        let previous = Image8::from_fn(4, 3, Fourcc::ARGB8888, |_, _| [9, 9, 9, 9]);
        let f = frame(Fourcc::ARGB8888);
        let damage = EncodeDamage::Partial(vec![rect(1, 1, 2, 2), rect(3, 0, 5, 1)]);
        let img = f.finish(&damage, Some(&previous));
        assert_eq!(img.rgba(1, 1), [0, 0, 255, 255]);
        assert_eq!(img.rgba(3, 0), [0, 0, 255, 255]);
        assert_eq!(img.rgba(0, 0), [9, 9, 9, 9]);
        assert_eq!(img.rgba(2, 2), [9, 9, 9, 9]);

        let without = frame(Fourcc::ARGB8888).finish(&damage, None);
        assert_eq!(without.rgba(0, 0), [0, 0, 0, 0]);
        assert_eq!(without.rgba(1, 1), [0, 0, 255, 255]);
    }

    fn clear(at: Rect<i32, Framebuffer>, color: [f32; 4]) -> DrawOp<RefTexture> {
        DrawOp::Clear {
            color: Premultiplied(color),
            at: vec![at],
        }
    }

    fn backdrop(key: &BackdropKey, dst: Rect<i32, Framebuffer>) -> DrawOp<RefTexture> {
        DrawOp::Backdrop {
            key: key.clone(),
            dst,
            damage: vec![dst],
        }
    }

    #[test]
    fn invert_by_hand() {
        let mut f = RefFrame::new(4, 3, Fourcc::XRGB8888);
        f.record(clear(rect(0, 0, 4, 3), [0.2, 0.4, 0.6, 1.0]));
        let region = rect(1, 0, 3, 2);
        let key = f.capture(region, BackdropEffect::Invert);
        f.record(backdrop(&key, region));
        let img = encode(f);
        for (x, y) in (0..3).flat_map(|y| (0..4).map(move |x| (x, y))) {
            let inside = (1..3).contains(&x) && y < 2;
            let expected = if inside {
                [204, 153, 102, 255]
            } else {
                [51, 102, 153, 255]
            };
            assert_eq!(img.rgba(x, y), expected, "({x}, {y})");
        }
    }

    #[test]
    fn invert_scrubs_nan_clamps_and_keeps_alpha() {
        let mut f = RefFrame::new(1, 1, Fourcc::ABGR8888);
        f.record(clear(rect(0, 0, 1, 1), [2.0, -1.0, f32::NAN, 0.6]));
        let key = f.capture(rect(0, 0, 1, 1), BackdropEffect::Invert);
        f.record(backdrop(&key, rect(0, 0, 1, 1)));
        assert_eq!(encode(f).rgba(0, 0), [0, 255, 255, 153]);
    }

    #[test]
    fn copy_keeps_the_scene_as_captured() {
        let mut f = RefFrame::new(1, 1, Fourcc::ABGR8888);
        f.record(clear(rect(0, 0, 1, 1), [2.0, 0.25, 0.5, 1.0]));
        let key = f.capture(rect(0, 0, 1, 1), BackdropEffect::Copy);
        f.record(clear(rect(0, 0, 1, 1), [0.0; 4]));
        f.record(backdrop(&key, rect(0, 0, 1, 1)));
        f.record(solid(rect(0, 0, 1, 1), [0.0, 0.0, 0.0, 0.5]));
        // Out-of-range values survive the copy: (2.0, 0.25, 0.5) at half, then clamped.
        assert_eq!(encode(f).rgba(0, 0), [255, 32, 64, 255]);
    }

    #[test]
    fn a_capture_sees_what_was_drawn_before_it_and_the_scene_resumes() {
        let mut f = frame(Fourcc::ARGB8888);
        f.record(solid(rect(0, 0, 1, 1), [1.0, 0.0, 0.0, 1.0]));
        let key = f.capture(rect(0, 0, 2, 1), BackdropEffect::Copy);
        f.record(solid(rect(0, 0, 2, 1), [0.0, 1.0, 0.0, 1.0]));
        f.record(backdrop(&key, rect(0, 0, 2, 1)));
        f.record(solid(rect(1, 0, 2, 1), [0.5, 0.5, 0.5, 0.5]));
        let img = encode(f);
        assert_eq!(
            img.rgba(0, 0),
            [255, 0, 0, 255],
            "captured before the green"
        );
        assert_eq!(
            img.rgba(1, 0),
            [128, 128, 255, 255],
            "drawn over the backdrop"
        );
        assert_eq!(img.rgba(2, 0), [0, 0, 255, 255]);
    }

    #[test]
    fn a_backdrop_draws_inside_dst_damage_and_the_captured_area() {
        let mut f = RefFrame::new(4, 3, Fourcc::XRGB8888);
        f.record(clear(rect(0, 0, 4, 3), [0.0, 0.0, 0.0, 1.0]));
        // Captured: (0, 0)-(2, 2) of the scene.
        let key = f.capture(rect(-5, -5, 2, 2), BackdropEffect::Invert);
        f.record(DrawOp::Backdrop {
            key,
            dst: rect(1, 0, 4, 3),
            damage: vec![rect(0, 1, 4, 3)],
        });
        let img = encode(f);
        let white: Vec<(u32, u32)> = (0..3)
            .flat_map(|y| (0..4).map(move |x| (x, y)))
            .filter(|&(x, y)| img.rgba(x, y) == [255, 255, 255, 255])
            .collect();
        assert_eq!(white, [(1, 1)]);
    }

    /// A 4x4 frame whose pixel (x, y) has red x / 4 and green y / 4.
    fn gradient() -> RefFrame {
        let mut f = RefFrame::new(4, 4, Fourcc::XRGB8888);
        for (x, y) in (0..4).flat_map(|y| (0..4).map(move |x| (x, y))) {
            let color = [x as f32 / 4.0, y as f32 / 4.0, 0.5, 1.0];
            f.record(clear(rect(x, y, x + 1, y + 1), color));
        }
        f
    }

    #[test]
    fn a_backdrop_reads_each_pixel_from_where_it_was_captured() {
        let region = rect(1, 1, 3, 3);
        let mut f = gradient();
        let key = f.capture(region, BackdropEffect::Copy);
        f.record(clear(region, [0.0; 4]));
        f.record(backdrop(&key, region));
        assert_eq!(encode(f), encode(gradient()));

        let mut f = gradient();
        let key = f.capture(region, BackdropEffect::Invert);
        f.record(DrawOp::Backdrop {
            key,
            dst: region,
            damage: vec![rect(2, 1, 3, 2)],
        });
        let img = encode(f);
        // (2, 1) was (0.5, 0.25, 0.5): inverted (0.5, 0.75, 0.5).
        assert_eq!(img.rgba(2, 1), [128, 191, 128, 255]);
        assert_eq!(
            img.rgba(2, 2),
            encode(gradient()).rgba(2, 2),
            "outside damage"
        );
    }

    #[test]
    fn foreign_and_empty_backdrops_draw_nothing() {
        let mut other = RefFrame::new(4, 3, Fourcc::XRGB8888);
        let foreign = other.capture(rect(0, 0, 4, 3), BackdropEffect::Invert);
        let mut f = frame(Fourcc::XRGB8888);
        let outside = f.capture(rect(10, 10, 20, 20), BackdropEffect::Invert);
        f.record(backdrop(&foreign, rect(0, 0, 4, 3)));
        f.record(backdrop(&outside, rect(0, 0, 4, 3)));
        assert_eq!(encode(f), encode(frame(Fourcc::XRGB8888)));
    }

    /// One window of [`glasses`]: its glass and its client inside it.
    struct GlassWindow {
        glass: Rect<i32, Framebuffer>,
        client: Rect<i32, Framebuffer>,
        client_color: [f32; 4],
    }

    /// Three windows on a 12x1 gray (0.6) wallpaper, in drawing order, each drawn as its
    /// glass (the inverted capture of its glass drawn back), a black tint at half and its
    /// client on top: A (glass 0..6, client 1..3), B over it (glass 2..9, client 8..9) and
    /// C apart (glass 10..12, client 11..12). Invert stands in for the blur: the order is
    /// the point, not the filter (a blur's read region adds its reach).
    ///
    /// `capture_at[i]` is the window before whose operations window `i`'s glass is
    /// captured: `[0, 1, 2]` is the drawing order, `[0, 0, 0]` one batch of every glass.
    fn glasses(capture_at: [usize; 3]) -> Image8 {
        let windows = [
            GlassWindow {
                glass: rect(0, 0, 6, 1),
                client: rect(1, 0, 3, 1),
                client_color: [0.2, 1.0, 0.6, 1.0],
            },
            GlassWindow {
                glass: rect(2, 0, 9, 1),
                client: rect(8, 0, 9, 1),
                client_color: [0.0, 0.0, 1.0, 1.0],
            },
            GlassWindow {
                glass: rect(10, 0, 12, 1),
                client: rect(11, 0, 12, 1),
                client_color: [1.0, 0.0, 0.0, 1.0],
            },
        ];
        let mut f = RefFrame::new(12, 1, Fourcc::XRGB8888);
        f.record(clear(rect(0, 0, 12, 1), [0.6, 0.6, 0.6, 1.0]));
        let mut keys: [Option<BackdropKey>; 3] = Default::default();
        for (i, window) in windows.iter().enumerate() {
            for (j, other) in windows.iter().enumerate() {
                if capture_at[j] == i {
                    keys[j] = Some(f.capture(other.glass, BackdropEffect::Invert));
                }
            }
            let key = keys[i].as_ref().expect("captured before it is drawn");
            f.record(backdrop(key, window.glass));
            f.record(solid(window.glass, [0.0, 0.0, 0.0, 0.5]));
            f.record(solid(window.client, window.client_color));
        }
        encode(f)
    }

    /// In drawing order, B's glass sees A's client (x = 2) and A's tinted glass (x = 3..6),
    /// not the wallpaper: 0.6 inverted and halved is 0.2 (51); under B again, 0.4 (102).
    #[test]
    fn overlapping_glasses_read_the_lower_glass_its_tint_and_client() {
        let img = glasses([0, 1, 2]);
        let gray = |v| [v, v, v, 255];
        let expected = [
            gray(51),
            [51, 255, 153, 255],
            [102, 0, 51, 255],
            gray(102),
            gray(102),
            gray(102),
            gray(51),
            gray(51),
            [0, 0, 255, 255],
            gray(153),
            gray(51),
            [255, 0, 0, 255],
        ];
        for (x, expected) in (0..).zip(expected) {
            assert_eq!(img.rgba(x, 0), expected, "x = {x}");
        }
    }

    /// One batch of every glass of the output (all captured before any is drawn back)
    /// reads the wallpaper under B where A and its client are: a batched blur has to
    /// differ from the drawing order in this scene.
    #[test]
    fn one_batch_of_every_glass_breaks_the_drawing_order() {
        let (batched, ordered) = (glasses([0, 0, 0]), glasses([0, 1, 2]));
        let differing: Vec<u32> = (0..12)
            .filter(|&x| batched.rgba(x, 0) != ordered.rgba(x, 0))
            .collect();
        assert_eq!(differing, [2, 3, 4, 5]);
    }

    /// A glass may join an earlier capture when its read region meets nothing recorded
    /// between that capture and its own place in the drawing order: C may be captured with
    /// A or with B; B reads what A drew, so it may not be captured with A.
    #[test]
    fn glasses_whose_read_regions_nothing_between_touches_may_share_a_batch() {
        assert_eq!(glasses([0, 1, 0]), glasses([0, 1, 2]));
        assert_eq!(glasses([0, 1, 1]), glasses([0, 1, 2]));
        assert_ne!(glasses([0, 0, 2]), glasses([0, 1, 2]));
    }

    fn sdr() -> EncodePlan {
        OutputColor::Sdr.encode_plan()
    }

    fn hdr10() -> EncodePlan {
        let nits = |v| koke_color::Nits::new(v).unwrap();
        OutputColor::Hdr10 {
            reference_white: nits(203.0),
            display: koke_color::DisplayLuminance {
                peak: nits(1000.0),
                max_frame_average: nits(400.0),
                min: nits(0.005),
            },
        }
        .encode_plan()
    }

    #[test]
    fn sdr_10_bit_quantizes_to_the_nearest_code() {
        let mut f = RefFrame::new(5, 1, Fourcc::ARGB2101010);
        for (x, v) in [0.5f32, 0.25, 1.0, 2.0, f32::NAN].into_iter().enumerate() {
            let x = x as i32;
            f.record(clear(rect(x, 0, x + 1, 1), [v, v, v, 0.5]));
        }
        let img = f.finish_10bit(&sdr(), &EncodeDamage::Full, None);
        let codes: Vec<_> = (0..5).map(|x| img.rgba(x, 0)).collect();
        // 511.5 and 255.75 round to 512 and 256; alpha 0.5 is 1.5, which rounds to 2.
        assert_eq!(
            codes,
            [
                [512, 512, 512, 2],
                [256, 256, 256, 2],
                [1023, 1023, 1023, 2],
                [1023, 1023, 1023, 2],
                [0, 0, 0, 2],
            ]
        );
    }

    #[test]
    fn pq_10_bit_follows_the_encode_plan() {
        let mut f = RefFrame::new(3, 1, Fourcc::XBGR2101010);
        f.record(clear(rect(0, 0, 1, 1), [1.0, 1.0, 1.0, 1.0]));
        f.record(clear(rect(1, 0, 2, 1), [0.0, 0.0, 0.0, 1.0]));
        f.record(clear(rect(2, 0, 3, 1), [1.0, 0.0, 0.0, 0.0]));
        let plan = hdr10();
        let img = f.finish_10bit(&plan, &EncodeDamage::Full, None);
        // The plan's independent golden: blend-space white at 203 cd/m² is PQ 0.5806, code
        // 594; black is 0. X formats get alpha 3.
        assert_eq!(img.rgba(0, 0), [594, 594, 594, 3]);
        assert_eq!(img.rgba(1, 0), [0, 0, 0, 3]);
        let red = plan
            .apply([1.0, 0.0, 0.0])
            .map(|v| (v * 1023.0).round() as u16);
        assert_eq!(img.rgba(2, 0), [red[0], red[1], red[2], 3]);
        assert!(red[1] > 0, "BT.709 red has green in BT.2020: {red:?}");
    }

    #[test]
    fn partial_10_bit_encode_keeps_previous_outside_damage() {
        let previous = Image10::from_fn(2, 1, Fourcc::XRGB2101010, |_, _| [7, 8, 9, 1]);
        let mut f = RefFrame::new(2, 1, Fourcc::XRGB2101010);
        f.record(clear(rect(0, 0, 2, 1), [1.0, 1.0, 1.0, 1.0]));
        let img = f.finish_10bit(
            &sdr(),
            &EncodeDamage::Partial(vec![rect(1, 0, 2, 1)]),
            Some(&previous),
        );
        assert_eq!(img.rgba(0, 0), [7, 8, 9, 1]);
        assert_eq!(img.rgba(1, 0), [1023, 1023, 1023, 3]);
    }

    /// The tone-mapped capture of [`hdr10`]'s output (ADR-029 decision 25).
    fn tone_mapped() -> EncodePlan {
        let nits = |v| koke_color::Nits::new(v).unwrap();
        OutputColor::SdrToneMapped {
            reference_white: nits(203.0),
            source: koke_color::DisplayLuminance {
                peak: nits(1000.0),
                max_frame_average: nits(400.0),
                min: nits(0.005),
            },
        }
        .encode_plan()
    }

    /// D2: an 8-bit encode follows its plan. With the tone-mapped capture's, SDR white drops
    /// to 243 (m5b-plan 4.11's hand value), a highlight is compressed below SDR white
    /// instead of clipped, a color inside the knee and the gamut keeps SDR's codes, and
    /// alpha is encoded as SDR's; `finish` is `finish_8bit` with SDR's plan.
    #[test]
    fn an_8_bit_encode_follows_its_plan() {
        let scene = || {
            let mut f = RefFrame::new(4, 1, Fourcc::ARGB8888);
            for (x, c) in [
                [1.0, 1.0, 1.0, 1.0],
                [1.5, 1.5, 1.5, 1.0],
                [0.375, 0.25, 0.625, 1.0],
                [0.25, 0.25, 0.25, 0.5],
            ]
            .into_iter()
            .enumerate()
            {
                let x = x as i32;
                f.record(clear(rect(x, 0, x + 1, 1), c));
            }
            f
        };
        let plan = tone_mapped();
        let img = scene().finish_8bit(&plan, &EncodeDamage::Full, None);
        let sdr_img = scene().finish(&EncodeDamage::Full, None);
        assert_eq!(img.rgba(0, 0), [243, 243, 243, 255], "SDR white");
        let highlight = plan.apply([1.5; 3]).map(|v| (v * 255.0).round() as u8);
        assert_eq!(img.rgba(1, 0)[..3], highlight);
        assert_eq!(highlight, [252; 3], "compressed, not clipped");
        assert_eq!(sdr_img.rgba(1, 0)[0], 255, "SDR clips it");
        assert_eq!(img.rgba(2, 0), sdr_img.rgba(2, 0), "inside the knee");
        assert_eq!(img.rgba(3, 0)[3], 128, "alpha as SDR's");
        assert_eq!(
            scene().finish_8bit(&sdr(), &EncodeDamage::Full, None),
            sdr_img
        );
    }

    #[test]
    #[should_panic(expected = "not an 8-bit format")]
    fn finish_8bit_refuses_a_10_bit_format() {
        let _ = RefFrame::new(1, 1, Fourcc::XRGB2101010).finish_8bit(
            &tone_mapped(),
            &EncodeDamage::Full,
            None,
        );
    }

    #[test]
    #[should_panic(expected = "a PQ encode needs a 10-bit format")]
    fn finish_8bit_refuses_a_pq_plan() {
        let _ =
            RefFrame::new(1, 1, Fourcc::XRGB8888).finish_8bit(&hdr10(), &EncodeDamage::Full, None);
    }

    #[test]
    #[should_panic(expected = "not an 8-bit format")]
    fn finish_refuses_a_10_bit_format() {
        let _ = RefFrame::new(1, 1, Fourcc::XRGB2101010).finish(&EncodeDamage::Full, None);
    }

    #[test]
    #[should_panic(expected = "not a 10-bit format")]
    fn finish_10bit_refuses_an_8_bit_format() {
        let _ =
            RefFrame::new(1, 1, Fourcc::XRGB8888).finish_10bit(&sdr(), &EncodeDamage::Full, None);
    }

    /// A minimize-like shrink about a point far from the origin: the plane
    /// (2600, 500)–(3800, 1500) scaled by 0.1 about (3600, 1000) shows at
    /// (3500, 950)–(3620, 1050) of a 4K-wide scene.
    #[test]
    fn a_plane_shrunk_far_from_the_origin_draws() {
        use crate::ops::{CornerRadii, PlaneDraw};
        let mut f = RefFrame::new(3840, 1100, Fourcc::ARGB8888);
        let tex = RefTexture {
            image: Image8::from_fn(2, 2, Fourcc::ARGB8888, |_, _| [255, 0, 0, 255]),
        };
        let place = PlanePlace {
            plane: Rect::from_edges(2600.0, 500.0, 3800.0, 1500.0).unwrap(),
            transform: koke_geom::Affine2::scaling(0.1, 0.1)
                .about(Point::new(3600.0, 1000.0))
                .homography(),
            radii: CornerRadii::SQUARE,
        };
        let near = rect(3400, 900, 3700, 1100);
        f.record(DrawOp::Plane {
            tex,
            draw: PlaneDraw {
                sampling: Sampling {
                    src: Rect::from_edges(0.0, 0.0, 2.0, 2.0).unwrap(),
                    uv_transform: Transform::Normal,
                    y_invert: false,
                },
                place,
                tint: Premultiplied([1.0; 4]),
                filter: Filter::Nearest,
                color: Default::default(),
            },
            damage: vec![near],
        });
        let img = f.finish(&EncodeDamage::Partial(vec![near]), None);
        assert_eq!(img.rgba(3560, 1000), [255, 0, 0, 255]);
        assert_eq!(img.rgba(3450, 1000), [0, 0, 0, 0], "outside the plane");
    }

    #[test]
    fn ops_outside_the_scene_are_clipped() {
        let mut f = frame(Fourcc::ARGB8888);
        f.record(solid(rect(-5, -5, 50, 50), [1.0, 0.0, 0.0, 1.0]));
        let img = encode(f);
        assert_eq!((img.width, img.height), (4, 3));
        assert_eq!(img.rgba(3, 2), [255, 0, 0, 255]);
    }

    mod color {
        //! D1's CPU reference of the color variants: a texture's decode, then its window's
        //! adaptation, then its opacity (texture_color.frag); a plane's before its tint
        //! (plane_color.frag); a crossfade's adaptation once, on the mix (crossfade_adapt.frag,
        //! ADR-029 decision 23); a mesh's before its tint (mesh_adapt.frag).

        use koke_color::{
            AdaptTarget, BufferFormat, ImageDescription, NamedPrimaries, OutputAdapt,
            ParametricParams, PrimariesParam, Representation, SurfaceColorState, SurfaceDecode, Tf,
            ycbcr::CodeDepth,
        };

        use super::*;
        use crate::ops::{
            CornerRadii, CrossfadeDraw, MeshSurface, PlaneDraw, Premultiplied, TextureColor,
        };

        fn decode(tf: Tf, primaries: NamedPrimaries, format: BufferFormat) -> SurfaceDecode {
            let description = ImageDescription::parametric(ParametricParams {
                tf: Some(tf),
                primaries: Some(PrimariesParam::Named(primaries)),
                ..Default::default()
            })
            .unwrap();
            SurfaceDecode::from_state(&SurfaceColorState {
                description: Some(description),
                representation: Representation::default(),
                format,
            })
            .unwrap()
        }

        fn pq() -> SurfaceDecode {
            decode(
                Tf::St2084Pq,
                NamedPrimaries::Bt2020,
                BufferFormat::Unorm8Rgb,
            )
        }

        fn sdr_curve() -> OutputAdapt {
            OutputAdapt::for_window(AdaptTarget::sdr(), [&pq()])
        }

        fn one_texel(rgba: [u8; 4]) -> RefTexture {
            RefTexture {
                image: Image8::from_fn(1, 1, Fourcc::ABGR8888, |_, _| rgba),
            }
        }

        fn unit(rgba: [u8; 4]) -> [f64; 4] {
            rgba.map(|v| f64::from(v) / 255.0)
        }

        /// The 10-bit SDR codes of blend-space `c` (a premultiplied pixel over black).
        fn codes(c: [f64; 4]) -> [u16; 4] {
            let [r, g, b] = OutputColor::Sdr.encode_plan().apply([c[0], c[1], c[2]]);
            [
                (r * 1023.0).round() as u16,
                (g * 1023.0).round() as u16,
                (b * 1023.0).round() as u16,
                (c[3].clamp(0.0, 1.0) * 3.0).round() as u16,
            ]
        }

        fn finish(f: RefFrame) -> Image10 {
            let sdr = OutputColor::Sdr.encode_plan();
            f.finish_10bit(&sdr, &EncodeDamage::Full, None)
        }

        fn texture_op(color: TextureColor, texel: [u8; 4], alpha: f32) -> DrawOp<RefTexture> {
            DrawOp::Texture {
                tex: one_texel(texel),
                draw: TextureDraw {
                    src: Rect::from_edges(0.0, 0.0, 1.0, 1.0).unwrap(),
                    dst: rect(0, 0, 2, 2),
                    uv_transform: Transform::Normal,
                    y_invert: false,
                    alpha,
                    filter: Filter::Nearest,
                    color,
                    added_rows: 0,
                },
                damage: vec![rect(0, 0, 2, 2)],
                blend: true,
            }
        }

        #[test]
        fn a_texture_is_decoded_adapted_then_faded() {
            let texel = [200, 120, 40, 255];
            let color = TextureColor::decoded(pq(), Some(sdr_curve()));
            let mut f = RefFrame::new(2, 2, Fourcc::ABGR2101010);
            f.record(texture_op(color, texel, 0.5));
            let expected = sdr_curve().apply(pq().apply(unit(texel))).map(|v| v * 0.5);
            assert_eq!(finish(f).rgba(1, 1), codes(expected));
            let mut plain = RefFrame::new(2, 2, Fourcc::ABGR2101010);
            plain.record(texture_op(TextureColor::BLEND_SPACE, texel, 0.5));
            let as_is = unit(texel).map(|v| v * 0.5);
            assert_eq!(finish(plain).rgba(1, 1), codes(as_is));
            assert_ne!(
                codes(expected),
                codes(as_is),
                "the decode changes the texel"
            );
        }

        /// A layer's texture (no decode) is only adapted: white under SDR's curve is 0.9 in
        /// linear light (m5b-plan 2.1 の 6).
        #[test]
        fn a_layer_is_only_adapted() {
            let mut f = RefFrame::new(2, 2, Fourcc::ABGR2101010);
            f.record(texture_op(
                TextureColor::adapted(sdr_curve()),
                [255; 4],
                1.0,
            ));
            let white = 0.9f64.powf(1.0 / 2.2);
            let code = (white * 1023.0).round() as u16;
            assert_eq!(finish(f).rgba(0, 0), [code, code, code, 3]);
        }

        /// A YCbCr decode draws nothing as a texture of one plane, as the plan does.
        #[test]
        fn a_ycbcr_decode_draws_nothing_as_a_texture() {
            let nv12 = SurfaceDecode::from_state(&SurfaceColorState::untagged(
                BufferFormat::Ycbcr420(CodeDepth::Bits8),
            ))
            .unwrap();
            let mut f = RefFrame::new(2, 2, Fourcc::ABGR2101010);
            f.record(texture_op(TextureColor::decoded(nv12, None), [255; 4], 1.0));
            assert_eq!(finish(f).rgba(0, 0), [0; 4]);
        }

        #[test]
        #[should_panic(expected = "drawn by RefFrame::record_ycbcr")]
        fn the_reference_draws_no_ycbcr_texture() {
            let mut f = RefFrame::new(2, 2, Fourcc::ABGR2101010);
            let DrawOp::Texture {
                tex,
                draw,
                damage,
                blend,
            } = texture_op(TextureColor::BLEND_SPACE, [255; 4], 1.0)
            else {
                unreachable!()
            };
            f.record(DrawOp::TextureYuv {
                tex,
                draw,
                damage,
                blend,
            });
        }

        fn plane() -> PlanePlace {
            PlanePlace::at(Rect::from_edges(0.0, 0.0, 2.0, 2.0).unwrap())
        }

        fn whole() -> Sampling {
            Sampling {
                src: Rect::from_edges(0.0, 0.0, 1.0, 1.0).unwrap(),
                uv_transform: Transform::Normal,
                y_invert: false,
            }
        }

        #[test]
        fn a_plane_is_decoded_and_adapted_before_its_tint() {
            let texel = [90, 200, 250, 255];
            let mut f = RefFrame::new(2, 2, Fourcc::ABGR2101010);
            f.record(DrawOp::Plane {
                tex: one_texel(texel),
                draw: PlaneDraw {
                    sampling: whole(),
                    place: plane(),
                    tint: Premultiplied([0.25; 4]),
                    filter: Filter::Nearest,
                    color: TextureColor::decoded(pq(), Some(sdr_curve())),
                },
                damage: vec![rect(0, 0, 2, 2)],
            });
            let expected = sdr_curve().apply(pq().apply(unit(texel))).map(|v| v * 0.25);
            assert_eq!(finish(f).rgba(0, 0), codes(expected));
        }

        /// The crossfade mixes, then adapts once (ADR-029 decision 23): white and black at
        /// t = 0.25 mix to blend-space 0.75 (linear 0.53, below the knee), which the curve
        /// keeps; adapting each first would give 0.75 of 0.9's encode. At t = 0 the mix is
        /// the white, which the curve takes to 0.9.
        #[test]
        fn a_crossfade_adapts_the_mix() {
            let crossfade = |t| {
                let mut f = RefFrame::new(2, 2, Fourcc::ABGR2101010);
                f.record(DrawOp::Crossfade {
                    old: one_texel([255; 4]),
                    new: one_texel([0, 0, 0, 255]),
                    draw: CrossfadeDraw {
                        old: whole(),
                        new: whole(),
                        place: plane(),
                        t,
                        tint: Premultiplied([1.0; 4]),
                        filter: Filter::Nearest,
                        adapt: Some(sdr_curve()),
                    },
                    damage: vec![rect(0, 0, 2, 2)],
                });
                finish(f).rgba(0, 0)
            };
            assert_eq!(crossfade(0.25), codes([0.75, 0.75, 0.75, 1.0]));
            let each_first = 0.75 * 0.9f64.powf(1.0 / 2.2);
            assert_ne!(codes([0.75; 4])[0], codes([each_first; 4])[0]);
            let white = 0.9f64.powf(1.0 / 2.2);
            assert_eq!(crossfade(0.0), codes([white, white, white, 1.0]));
        }

        #[test]
        fn a_mesh_adapts_before_its_tint() {
            let mut f = RefFrame::new(4, 4, Fourcc::ABGR2101010);
            f.record(DrawOp::Mesh {
                tex: one_texel([255; 4]),
                draw: MeshDraw {
                    sampling: whole(),
                    surface: MeshSurface::flat(Rect::from_edges(0.0, 0.0, 4.0, 4.0).unwrap()),
                    size: koke_geom::Size::new(4.0, 4.0).unwrap(),
                    radii: CornerRadii::SQUARE,
                    tint: Premultiplied([0.5; 4]),
                    filter: Filter::Nearest,
                    adapt: Some(sdr_curve()),
                },
                damage: vec![rect(0, 0, 4, 4)],
            });
            let white = 0.9f64.powf(1.0 / 2.2);
            assert_eq!(
                finish(f).rgba(2, 2),
                codes([white * 0.5, white * 0.5, white * 0.5, 0.5])
            );
        }
    }

    /// The image fills of ADR-031 decision 38 under a shape's map: one fixed to the target
    /// (a window's or the screen's) shows the same image at each target pixel whatever moves,
    /// scales or turns the shape over it; one fixed to the shape moves with it.
    mod anchored_images {
        use koke_geom::{Affine2, Buffer, Homography, Point, Rect, Transform};

        use super::*;
        use crate::ops::{
            CornerRadii, Filter, ImageAnchor, ImagePaint, Paint, Premultiplied, RoundedRect,
            Sampling,
        };

        const W: u32 = 64;
        const H: u32 = 48;

        /// 16 x 12 texels, each its own color.
        fn texels() -> RefTexture {
            RefTexture {
                image: Image8::from_fn(16, 12, Fourcc::ARGB8888, |x, y| {
                    [(x * 15) as u8, (y * 20) as u8, ((x + y) * 9) as u8, 255]
                }),
            }
        }

        fn shape() -> RoundedRect {
            RoundedRect {
                rect: Rect::from_edges(8.0, 8.0, 40.0, 32.0).unwrap(),
                radii: CornerRadii::SQUARE,
            }
        }

        fn drawn(anchor: ImageAnchor, map: Homography<Framebuffer, Framebuffer>) -> Image8 {
            let mut f = RefFrame::new(W, H, Fourcc::XRGB8888);
            let image = ImagePaint {
                sampling: Sampling {
                    src: Rect::<f64, Buffer>::from_edges(0.0, 0.0, 16.0, 12.0).unwrap(),
                    uv_transform: Transform::Normal,
                    y_invert: false,
                },
                copy: Rect::from_edges(0.0, 0.0, f64::from(W), f64::from(H)).unwrap(),
                anchor,
                tile: false,
                over_black: false,
                tint: Premultiplied([1.0; 4]),
                filter: Filter::Nearest,
            };
            f.record(DrawOp::Paint {
                shape: shape(),
                paint: Paint::Image {
                    tex: texels(),
                    image,
                },
                map,
                clip: None,
                damage: vec![rect(0, 0, W as i32, H as i32)],
            });
            f.finish(&EncodeDamage::Full, None)
        }

        /// The pixels whose centers lie at least 1.5 px inside the shape mapped by `map`.
        fn inside(map: &Homography<Framebuffer, Framebuffer>) -> Vec<(u32, u32)> {
            let back = map.inverse().unwrap();
            let r = shape().rect;
            (0..H)
                .flat_map(|y| (0..W).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    let p = back
                        .map(Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5))
                        .unwrap();
                    p.x() > r.left() + 1.5
                        && p.x() < r.right() - 1.5
                        && p.y() > r.top() + 1.5
                        && p.y() < r.bottom() - 1.5
                })
                .collect()
        }

        fn maps() -> Vec<(&'static str, Homography<Framebuffer, Framebuffer>)> {
            let center = Point::new(24.0, 20.0);
            vec![
                ("moved", Affine2::translation(1.0, 0.0).homography()),
                (
                    "scaled",
                    Affine2::scaling(1.25, 1.25).about(center).homography(),
                ),
                ("turned", Affine2::rotation(0.3).about(center).homography()),
            ]
        }

        #[test]
        fn an_image_fixed_to_the_target_stays_and_one_fixed_to_the_shape_moves() {
            let still = Homography::identity();
            let target = drawn(ImageAnchor::Target, still);
            let shape = drawn(ImageAnchor::Shape, still);
            let both = inside(&still);
            for (name, map) in maps() {
                let cells: Vec<_> = inside(&map)
                    .into_iter()
                    .filter(|p| both.contains(p))
                    .collect();
                assert!(cells.len() > 300, "{name}: {} pixels", cells.len());
                let moved = drawn(ImageAnchor::Target, map);
                for &(x, y) in &cells {
                    assert_eq!(moved.rgba(x, y), target.rgba(x, y), "{name} at {x}, {y}");
                }
                let carried = drawn(ImageAnchor::Shape, map);
                let differ = cells
                    .iter()
                    .filter(|&&(x, y)| carried.rgba(x, y) != shape.rgba(x, y))
                    .count();
                assert!(differ * 8 > cells.len(), "{name}: {differ} moved");
            }
        }
    }

    /// An image over black in a rounded shape hides what lies behind it as the black alone
    /// does, whatever alpha the image has there: the shape's edge is covered once.
    mod images_over_black {
        use koke_geom::{Affine2, Buffer, Homography, Rect, Transform};

        use super::*;
        use crate::ops::{
            CornerRadii, Filter, ImageAnchor, ImagePaint, Paint, Premultiplied, RoundedRect,
            Sampling,
        };

        fn over_white(
            map: Homography<Framebuffer, Framebuffer>,
            draw: &Paint<RefTexture>,
        ) -> Image8 {
            let mut f = RefFrame::new(48, 48, Fourcc::XRGB8888);
            let whole = vec![rect(0, 0, 48, 48)];
            f.record(DrawOp::Clear {
                color: Premultiplied([1.0; 4]),
                at: whole.clone(),
            });
            f.record(DrawOp::Paint {
                shape: RoundedRect {
                    rect: Rect::from_edges(8.0, 8.0, 40.0, 40.0).unwrap(),
                    radii: CornerRadii([9.0; 4]),
                },
                paint: draw.clone(),
                map,
                clip: None,
                damage: whole,
            });
            f.finish(&EncodeDamage::Full, None)
        }

        /// Black of `alpha`, once over the shape, or `tile`d (with no edge of its own).
        fn black_image(alpha: u8, over_black: bool, tile: bool) -> Paint<RefTexture> {
            Paint::Image {
                tex: RefTexture {
                    image: Image8::from_fn(4, 4, Fourcc::ARGB8888, |_, _| [0, 0, 0, alpha]),
                },
                image: ImagePaint {
                    sampling: Sampling {
                        src: Rect::<f64, Buffer>::from_edges(0.0, 0.0, 4.0, 4.0).unwrap(),
                        uv_transform: Transform::Normal,
                        y_invert: false,
                    },
                    copy: Rect::from_edges(8.0, 8.0, 40.0, 40.0).unwrap(),
                    anchor: ImageAnchor::Shape,
                    tile,
                    over_black,
                    tint: Premultiplied([1.0; 4]),
                    filter: Filter::Nearest,
                },
            }
        }

        #[test]
        fn its_alpha_does_not_change_what_the_shape_hides() {
            let center = koke_geom::Point::new(24.0, 24.0);
            for map in [Affine2::identity(), Affine2::rotation(0.3).about(center)] {
                let map = map.homography();
                let opaque = over_white(map, &black_image(255, false, true));
                let corner = |image: &Image8| {
                    (0..48)
                        .flat_map(|y| (0..48).map(move |x| (x, y)))
                        .filter(|&(x, y)| !matches!(image.rgba(x, y)[0], 0 | 255))
                        .count()
                };
                assert!(corner(&opaque) > 8, "its corners are smoothed");
                for alpha in [0, 100, 255] {
                    let drawn = over_white(map, &black_image(alpha, true, false));
                    assert_eq!(drawn.bytes, opaque.bytes, "an alpha of {alpha}");
                }
                assert_ne!(
                    over_white(map, &black_image(100, false, true)).bytes,
                    opaque.bytes
                );
            }
        }
    }
}
