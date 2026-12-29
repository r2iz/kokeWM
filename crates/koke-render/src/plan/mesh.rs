// SPDX-License-Identifier: GPL-3.0-or-later
//! The draws of a mesh ([`DrawOp::Mesh`](crate::ops::DrawOp::Mesh)): `mesh.vert` computes the
//! grid of the surface from the push constants (koke-gpu's `Geometry::Grid`), and
//! `plane.frag` covers and shades it as a plane's, so the block extends `plane.frag`'s.
//! A mesh that adapts its texture to the output is shaded by `mesh_adapt.frag`, whose block
//! is `mesh.vert`'s and the adaptation's from byte 240; a glass on a mesh
//! ([`DrawOp::MeshGlass`](crate::ops::DrawOp::MeshGlass)) by `mesh_glass.frag`, whose block is
//! `mesh.vert`'s, its radii holding the blur's level and its tint the multiply, and the
//! blur's from byte 240 ([`MeshGlassPush`]).

use koke_geom::{Buffer, Framebuffer, Rect, Size};

use super::{
    AdaptPush, Draw, Ndc, PipelineKind, Push, Source, damage_scissors, gpu_filter, plane_uv,
};
use crate::blur::BlurLayout;
use crate::ops::{BlurFilter, MESH_CELLS, MESH_MARGIN_PX, MeshDraw, MeshSurface, SqueezeLead};

/// The push constant block `Mesh` of `mesh.vert` (240 bytes), whose first members are the
/// block `Plane` of `plane.frag`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct MeshPush {
    /// A Bézier patch's control points; a squeeze's `from` and `to` rectangles (left, top,
    /// right, bottom) in the first four, its part (u0, v0, u1, v1) in the next two, and the
    /// rows of its map onto the framebuffer (a, b, tx, 0, c, d, ty, 0) in the 9th to 12th, 1
    /// in place of the first 0 where its top rows go first ([`SqueezeLead::Top`]).
    pub(crate) points: [[f32; 2]; 16],
    /// Framebuffer pixels to clip coordinates: `x · ndc[0] + ndc[2]`, `y · ndc[1] + ndc[3]`.
    pub(crate) ndc: [f32; 4],
    /// The plane in its units: 0, 0, width, height.
    pub(crate) plane: [f32; 4],
    /// Its corner radii (fitted).
    pub(crate) radii: [f32; 4],
    /// Multiplies the texture.
    pub(crate) tint: [f32; 4],
    /// The texture's normalized coordinates at the plane's top-left corner, and their change
    /// across its width and down its height.
    pub(crate) uv: [[f32; 2]; 3],
    /// [`MeshPush::BEZIER`] or [`MeshPush::SQUEEZE`].
    pub(crate) kind: u32,
    /// A squeeze's progress, clamped to [0, 1].
    pub(crate) t: f32,
    /// How many screen pixels the boundary vertices reach past the surface.
    pub(crate) margin: f32,
    /// The grid's cells across and down.
    pub(crate) cells: u32,
}

impl MeshPush {
    pub(crate) const BEZIER: u32 = 0;
    pub(crate) const SQUEEZE: u32 = 1;

    /// The push constants of `draw` on `target`, its texture mapped by `uv`.
    pub(super) fn new(draw: &MeshDraw, target: &Ndc, uv: [[f32; 2]; 3]) -> Self {
        let mut points = [[0.0f32; 2]; 16];
        let (kind, t) = match draw.surface {
            MeshSurface::Bezier(control) => {
                for (p, c) in points.iter_mut().zip(control) {
                    *p = [c.x() as f32, c.y() as f32];
                }
                (Self::BEZIER, 0.0)
            }
            MeshSurface::Squeeze {
                from,
                to,
                t,
                leads,
                part,
                onto,
            } => {
                for (k, r) in [from, to].iter().enumerate() {
                    points[2 * k] = [r.left() as f32, r.top() as f32];
                    points[2 * k + 1] = [r.right() as f32, r.bottom() as f32];
                }
                points[4] = [part.u[0] as f32, part.v[0] as f32];
                points[5] = [part.u[1] as f32, part.v[1] as f32];
                // The map's rows as two vec4 (a, b, tx, top_leads) and (c, d, ty, 0).
                let top_leads = match leads {
                    SqueezeLead::Bottom => 0.0,
                    SqueezeLead::Top => 1.0,
                };
                for (k, [a, b, tx]) in onto.rows().into_iter().enumerate() {
                    points[8 + 2 * k] = [a as f32, b as f32];
                    points[9 + 2 * k] = [tx as f32, [top_leads, 0.0][k]];
                }
                (Self::SQUEEZE, t.clamp(0.0, 1.0) as f32)
            }
        };
        let (w, h) = (draw.size.w(), draw.size.h());
        let (ox, oy) = (f64::from(target.origin.x()), f64::from(target.origin.y()));
        let ndc = [
            2.0 / target.width,
            2.0 / target.height,
            -2.0 * ox / target.width - 1.0,
            -2.0 * oy / target.height - 1.0,
        ];
        Self {
            points,
            ndc: ndc.map(|v| v as f32),
            plane: [0.0, 0.0, w as f32, h as f32],
            radii: draw.radii.fitted(w, h).0.map(|v| v as f32),
            tint: draw.tint.0,
            uv,
            kind,
            t,
            margin: MESH_MARGIN_PX as f32,
            cells: MESH_CELLS,
        }
    }

    /// Writes the block: the first eight points (four vec4), the map to clip
    /// coordinates, plane, radii, tint (vec4 each), the three vec2 of the texture
    /// coordinates, then from byte 160 the other eight points, and from byte 224 the kind,
    /// progress, margin and cells (std430).
    #[cfg(test)]
    pub(super) fn bytes(&self) -> super::PushBytes {
        let mut out = super::PushBytes::new();
        self.write_to(&mut out);
        out
    }

    pub(super) fn write_to(&self, out: &mut super::PushBytes) {
        let (first, second) = self.points.split_at(8);
        for pt in first {
            out.push_f32s(pt);
        }
        out.push_f32s(&self.ndc);
        out.push_f32s(&self.plane);
        out.push_f32s(&self.radii);
        out.push_f32s(&self.tint);
        for uv in &self.uv {
            out.push_f32s(uv);
        }
        out.pad_to(160);
        for pt in second {
            out.push_f32s(pt);
        }
        out.push_u32(self.kind);
        out.push_f32(self.t);
        out.push_f32(self.margin);
        out.push_u32(self.cells);
    }
}

/// The push constant block `MeshGlass` of `mesh_glass.frag` (256 bytes): `mesh.vert`'s block
/// with the radii's place holding where the capture's image lies in its level (its left and
/// top texel, 1 / 2^level, the disc's radius in texels) and the tint's the blur's multiply
/// times the mesh's tint; from byte 240 the grain and the saturation, the taps and the seed.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct MeshGlassPush {
    pub(crate) mesh: MeshPush,
    /// The grain, the saturation.
    pub(crate) params: [f32; 2],
    /// The taps, the seed.
    pub(crate) ints: [u32; 2],
}

impl MeshGlassPush {
    /// The draw of the blur `filter` laid out by `layout` on the mesh `draw` on `target`, its
    /// mask mapped by `uv`.
    pub(super) fn new(
        draw: &MeshDraw,
        target: &Ndc,
        uv: [[f32; 2]; 3],
        filter: &BlurFilter,
        layout: &BlurLayout,
    ) -> Self {
        let mut mesh = MeshPush::new(draw, target, uv);
        let k = layout.level();
        let image = layout.at(k);
        mesh.radii = [
            image.left() as f32,
            image.top() as f32,
            1.0 / (1u32 << k) as f32,
            filter.disc() as f32,
        ];
        let multiply = filter.multiply().0;
        mesh.tint = std::array::from_fn(|i| multiply[i] * draw.tint.0[i]);
        Self {
            mesh,
            params: [filter.grain(), filter.saturation()],
            ints: [filter.taps(), filter.seed()],
        }
    }

    pub(super) fn write_to(&self, out: &mut super::PushBytes) {
        self.mesh.write_to(out);
        out.pad_to(240);
        out.push_f32s(&self.params);
        for &v in &self.ints {
            out.push_u32(v);
        }
    }
}

impl<A, S> super::SceneDraws<A, S> {
    /// Adds the draws of mesh `draw` of the texture of `texture` size, the operation at
    /// `index`, limited to `damage`: one per scissor, each drawing the whole grid.
    pub(super) fn mesh(
        &self,
        index: usize,
        draw: &MeshDraw,
        texture: Size<i32, Buffer>,
        damage: &[Rect<i32, Framebuffer>],
        draws: &mut Vec<Draw>,
    ) {
        let Some(uv) = plane_uv(&draw.sampling, texture) else {
            return;
        };
        let Some(bounds) = draw.bounds().and_then(|b| b.round_out().ok()) else {
            return;
        };
        let mesh = MeshPush::new(draw, &self.target, uv);
        let (pipeline, push) = match AdaptPush::new(draw.adapt.as_ref()) {
            adapt if adapt.flags == 0 => (PipelineKind::Mesh, Push::Mesh(mesh)),
            adapt => (PipelineKind::MeshAdapt, Push::MeshAdapt { mesh, adapt }),
        };
        let source = Source::OpTexture {
            op: index,
            filter: gpu_filter(draw.filter),
        };
        for scissor in damage_scissors(damage, bounds, self.full) {
            draws.push(Draw {
                pipeline,
                scissor,
                push,
                source: Some(source),
                second: None,
            });
        }
    }
}

impl<A, S> super::SceneDraws<A, S> {
    /// Adds the draws of the glass on mesh `draw` (the operation at `index`), whose mask is of
    /// `mask` size, of the blur `filter` laid out by `layout` that draws `area` of the scene,
    /// limited to `damage`: one per scissor, each drawing the whole grid.
    pub(super) fn mesh_glass(
        &self,
        index: usize,
        draw: &MeshDraw,
        mask: Size<i32, Buffer>,
        (filter, layout, area): (&BlurFilter, &BlurLayout, Rect<i32, Framebuffer>),
        damage: &[Rect<i32, Framebuffer>],
        draws: &mut Vec<Draw>,
    ) {
        let Some(uv) = plane_uv(&draw.sampling, mask) else {
            return;
        };
        let Some(bounds) = draw
            .bounds()
            .and_then(|b| b.round_out().ok())
            .and_then(|b| b.intersection(&area))
        else {
            return;
        };
        let push = Push::MeshGlass(MeshGlassPush::new(draw, &self.target, uv, filter, layout));
        for scissor in damage_scissors(damage, bounds, self.full) {
            draws.push(Draw {
                pipeline: PipelineKind::MeshGlass,
                scissor,
                push,
                source: Some(Source::BlurredBackdrop { op: index }),
                second: Some(Source::OpTexture {
                    op: index,
                    filter: gpu_filter(draw.filter),
                }),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Point, Transform};

    use super::super::SceneDraws;
    use super::*;
    use crate::backdrop::BackdropKey;
    use crate::ops::{CornerRadii, DrawOp, Filter, Premultiplied, Sampling};
    use koke_gpu::{Blend, Filter as GpuFilter, Geometry};

    fn frect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, Framebuffer> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    fn scene() -> Size<i32, Framebuffer> {
        Size::new(200, 100).unwrap()
    }

    fn draws(op: &DrawOp<u32>) -> Vec<Draw> {
        let draws = SceneDraws {
            target: Ndc::new(scene()),
            full: Rect::from_size(scene()),
            drawable: |_: &BackdropKey| None,
            texture_size: |_: &u32| Size::new(20, 10).unwrap(),
            opaque: true,
            users: false,
        };
        draws.of(std::slice::from_ref(op), 0)
    }

    fn mesh(surface: MeshSurface, damage: Vec<Rect<i32, Framebuffer>>) -> DrawOp<u32> {
        DrawOp::Mesh {
            tex: 3,
            draw: MeshDraw {
                sampling: Sampling {
                    src: Rect::from_edges(0.0, 0.0, 20.0, 10.0).unwrap(),
                    uv_transform: Transform::Normal,
                    y_invert: false,
                },
                surface,
                size: Size::new(40.0, 10.0).unwrap(),
                radii: CornerRadii([3.0, 1.0, 0.0, 9.0]),
                tint: Premultiplied([0.5, 0.25, 1.0, 0.75]),
                filter: Filter::Linear,
                adapt: None,
            },
            damage,
        }
    }

    #[test]
    fn the_mesh_pipeline_draws_the_grid_with_the_planes_fragment_stage() {
        let kind = PipelineKind::Mesh;
        assert_eq!(
            kind.geometry(),
            Geometry::Grid {
                cols: MESH_CELLS,
                rows: MESH_CELLS
            }
        );
        assert_eq!(kind.blend(), Blend::PremultipliedOver);
        assert_eq!(kind.fragment_spirv(), PipelineKind::Plane.fragment_spirv());
        assert_ne!(kind.vertex_spirv(), PipelineKind::Plane.vertex_spirv());
    }

    #[test]
    fn a_mesh_is_drawn_over_its_bounds_within_its_damage() {
        let flat = MeshSurface::flat(frect(10.0, 20.0, 50.0, 30.0));
        let damage = Rect::from_edges(0, 0, 30, 100).unwrap();
        let [draw] = &draws(&mesh(flat, vec![damage]))[..] else {
            panic!("one draw");
        };
        assert_eq!(draw.pipeline, PipelineKind::Mesh);
        // The bounds grow by two margins and a pixel.
        assert_eq!(draw.scissor, Rect::from_edges(7, 17, 30, 33).unwrap());
        assert_eq!(
            draw.source,
            Some(Source::OpTexture {
                op: 0,
                filter: GpuFilter::Linear
            })
        );
        assert_eq!(draw.second, None);
        let Push::Mesh(push) = draw.push else {
            panic!("{:?}", draw.push);
        };
        assert_eq!(push.kind, MeshPush::BEZIER);
        assert_eq!(push.cells, MESH_CELLS);
        assert_eq!(push.margin, MESH_MARGIN_PX as f32);
        assert_eq!(push.points[0], [10.0, 20.0]);
        let third = |from: f64, by: f64| (from + by / 3.0) as f32;
        assert_eq!(push.points[5], [third(10.0, 40.0), third(20.0, 10.0)]);
        assert_eq!(push.points[15], [50.0, 30.0]);
        // The scene's (0, 0) is clip (-1, -1), its (200, 100) clip (1, 1).
        assert_eq!(push.ndc, [0.01, 0.02, -1.0, -1.0]);
        assert_eq!(push.plane, [0.0, 0.0, 40.0, 10.0]);
        assert_eq!(push.radii, [3.0, 1.0, 0.0, 5.0], "fitted");
        assert_eq!(push.tint, [0.5, 0.25, 1.0, 0.75]);
        assert_eq!(push.uv, [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
    }

    #[test]
    fn a_squeeze_pushes_its_rectangles_and_progress() {
        let squeeze = MeshSurface::squeeze(
            frect(10.0, 20.0, 50.0, 30.0),
            frect(100.0, 90.0, 104.0, 92.0),
            1.5,
            SqueezeLead::Top,
        );
        let draws = draws(&mesh(squeeze, vec![Rect::from_size(scene())]));
        let Push::Mesh(push) = draws[0].push else {
            panic!("{:?}", draws[0].push);
        };
        assert_eq!(push.kind, MeshPush::SQUEEZE);
        assert_eq!(push.t, 1.0, "clamped");
        assert_eq!(
            &push.points[..4],
            &[[10.0, 20.0], [50.0, 30.0], [100.0, 90.0], [104.0, 92.0]]
        );
        assert_eq!(push.points[9][1], 1.0, "its top rows first");
        assert_eq!(
            draws[0].scissor,
            Rect::from_edges(97, 87, 107, 95).unwrap(),
            "at its end it is where it goes"
        );
    }

    /// m4-plan E3: a squeeze over a part of its parameters, mapped by an output's transform,
    /// pushes the part (after its rectangles) and the map's rows (where a patch's last eight
    /// points go), which `mesh.vert` reads.
    #[test]
    fn a_squeeze_pushes_its_part_and_map() {
        let onto = koke_geom::Affine2::from_rows([[0.0, -1.0, 100.0], [1.0, 0.0, 5.0]]);
        let squeeze = MeshSurface::squeeze(
            frect(10.0, 20.0, 50.0, 30.0),
            frect(100.0, 90.0, 104.0, 92.0),
            0.5,
            SqueezeLead::Bottom,
        )
        .part(crate::ops::MeshPart {
            u: [-0.25, 1.0],
            v: [0.5, 0.75],
        })
        .mapped(&onto);
        let draws = draws(&mesh(squeeze, vec![Rect::from_size(scene())]));
        let Push::Mesh(push) = draws[0].push else {
            panic!("{:?}", draws[0].push);
        };
        assert_eq!(push.kind, MeshPush::SQUEEZE);
        assert_eq!(&push.points[4..6], &[[-0.25, 0.5], [1.0, 0.75]]);
        assert_eq!(
            &push.points[8..12],
            &[[0.0, -1.0], [100.0, 0.0], [1.0, 0.0], [5.0, 0.0]]
        );
    }

    /// The point of a squeeze that `mesh.vert` draws at `st` of the part in its block, in the
    /// floats it has.
    fn drawn_by_the_shader(push: &MeshPush, st: [f32; 2]) -> [f32; 2] {
        let mix = |a: f32, b: f32, t: f32| a * (1.0 - t) + b * t;
        let smooth = |x: f32| x * x * (3.0 - 2.0 * x);
        let [from, from_end, to, to_end, part, part_end, ..] = push.points;
        let (u, v) = (
            mix(part[0], part_end[0], st[0]),
            mix(part[1], part_end[1], st[1]),
        );
        let bottom_first = push.points[9][1] == 0.0;
        let lead = if bottom_first { v } else { 1.0 - v }.clamp(0.0, 1.0);
        let p = (2.0 * push.t - (1.0 - lead)).clamp(0.0, 1.0);
        let across = smooth(f32::min(1.6 * p, 1.0));
        let down = smooth((1.25 * p - 0.25).clamp(0.0, 1.0));
        let left = mix(from[0], to[0], across);
        let right = mix(from_end[0], to_end[0], across);
        let (y0, y1) = (mix(from[1], from_end[1], v), mix(to[1], to_end[1], v));
        let q = [mix(left, right, u), mix(y0, y1, down)];
        let row = |k: usize| {
            let ([a, b], [t, _]) = (push.points[k], push.points[k + 1]);
            a * q[0] + b * q[1] + t
        };
        [row(8), row(10)]
    }

    /// Finding A of the second look at the bent windows: the shader takes the rows first that the
    /// bounds are worked out for, those the squeeze tells, wherever the target lies beside the
    /// window's middle (one below it, the window turned by a quarter, no f32 tells): a glass's
    /// blur was cut off where the mesh drew it.
    #[test]
    fn a_squeeze_beside_its_target_is_drawn_where_its_bounds_say() {
        let turn = f64::from(std::f32::consts::FRAC_PI_2);
        let about = koke_geom::Affine2::translation(-300.0, -1100.0)
            .then(&koke_geom::Affine2::rotation(turn))
            .then(&koke_geom::Affine2::translation(300.0, 1100.0));
        let into = about.inverse().unwrap().map(Point::new(300.0, 1600.0));
        let beside = [into.y(), 1100.0, 1100.0 + 2e-5];
        for (into_y, leads) in (beside.into_iter())
            .flat_map(|y| [SqueezeLead::Bottom, SqueezeLead::Top].map(move |leads| (y, leads)))
        {
            let window = MeshSurface::squeeze(
                frect(250.0, 1050.0, 350.0, 1150.0),
                frect(into.x(), into_y, into.x(), into_y),
                0.25,
                leads,
            )
            .mapped(&about);
            // A glass 6 to 14 px from the bottom, with the cells of the grid it touches.
            let glass = crate::ops::MeshPart {
                u: [0.0, 1.0],
                v: [0.86 - 1.0 / 32.0, 0.94 + 1.0 / 32.0],
            };
            let bounds = window.part(glass).bounds().expect("bounds");
            let DrawOp::Mesh { draw, .. } = mesh(window, Vec::new()) else {
                unreachable!()
            };
            let output = Ndc::new(Size::new(600, 1600).unwrap());
            let push = MeshPush::new(&draw, &output, [[0.0; 2]; 3]);
            for (i, j) in (0..=MESH_CELLS).flat_map(|j| (0..=MESH_CELLS).map(move |i| (i, j))) {
                let at = [i, j].map(|k| k as f32 / MESH_CELLS as f32);
                let [x, y] = drawn_by_the_shader(&push, at);
                let there = window.point(at[0].into(), at[1].into());
                let apart = (f64::from(x) - there.x()).hypot(f64::from(y) - there.y());
                assert!(
                    apart < 0.01,
                    "{at:?}: {x}, {y}, not {there:?} ({into_y}, {leads:?})"
                );
                let drawn = Point::new(f64::from(x), f64::from(y));
                let in_the_glass = (glass.v[0]..=glass.v[1]).contains(&at[1].into());
                assert!(!in_the_glass || bounds.contains_point(drawn), "{at:?}");
            }
        }
    }

    #[test]
    fn a_mesh_without_bounds_or_texture_draws_nothing() {
        let mut points = [Point::new(0.0, 0.0); 16];
        points[3] = Point::new(f64::INFINITY, 0.0);
        let full = Rect::from_size(scene());
        assert!(draws(&mesh(MeshSurface::Bezier(points), vec![full])).is_empty());
        let mut op = mesh(MeshSurface::flat(frect(0.0, 0.0, 9.0, 9.0)), vec![full]);
        if let DrawOp::Mesh { draw, .. } = &mut op {
            draw.sampling.src = Rect::from_edges(0.0, 0.0, 0.0, 10.0).unwrap();
        }
        assert!(draws(&op).is_empty(), "an empty source");
    }

    #[test]
    fn mesh_push_bytes_follow_the_glsl_block_layout() {
        let f = |v: u32| (v as f32).to_bits();
        let mut points = [[0.0f32; 2]; 16];
        for (k, p) in points.iter_mut().enumerate() {
            *p = [(2 * k + 1) as f32, (2 * k + 2) as f32];
        }
        let push = MeshPush {
            points,
            ndc: [33.0, 34.0, 35.0, 36.0],
            plane: [37.0, 38.0, 39.0, 40.0],
            radii: [41.0, 42.0, 43.0, 44.0],
            tint: [45.0, 46.0, 47.0, 48.0],
            uv: [[49.0, 50.0], [51.0, 52.0], [53.0, 54.0]],
            kind: MeshPush::SQUEEZE,
            t: 55.0,
            margin: 56.0,
            cells: 32,
        };
        let bytes = Push::Mesh(push).bytes();
        assert_eq!(bytes.len(), 240);
        let words: Vec<u32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&c| u32::from_ne_bytes(c))
            .collect();
        // points_a (points 0–7) from byte 0, then ndc, plane, radii, tint, uv: plane.frag's
        // block from byte 64 on, to byte 152.
        let mut expected: Vec<u32> = (1..=16).map(f).collect();
        expected.extend((33..=54).map(f));
        // Padding to 160, points_b (points 8–15), then kind, t, margin, cells.
        expected.extend([0, 0]);
        expected.extend((17..=32).map(f));
        expected.extend([1, f(55), f(56), 32]);
        assert_eq!(words, expected);
    }

    /// A blur over the scene's rectangle (10, 0)–(190, 100), its glass multiplied by a tint.
    fn blur() -> (BlurFilter, BlurLayout, Rect<i32, Framebuffer>) {
        let filter = BlurFilter::new(6.0)
            .with_saturation(0.5)
            .with_multiply(Premultiplied([0.5, 1.0, 0.25, 1.0]))
            .with_grain(0.125)
            .with_taps(4)
            .with_seed(77);
        let area = Rect::from_edges(10, 0, 190, 100).unwrap();
        let layout = BlurLayout::new(scene(), area, &filter).expect("a layout");
        (filter, layout, area)
    }

    fn mesh_glass_draws(op: &DrawOp<u32>, blurred: bool) -> Vec<Draw> {
        let (filter, layout, area) = blur();
        let draws = SceneDraws {
            target: Ndc::new(scene()),
            full: Rect::from_size(scene()),
            drawable: |_: &BackdropKey| {
                blurred.then(|| crate::backdrop::Drawable {
                    area,
                    blur: Some((filter, layout.clone())),
                })
            },
            texture_size: |_: &u32| Size::new(20, 10).unwrap(),
            opaque: true,
            users: false,
        };
        draws.of(std::slice::from_ref(op), 0)
    }

    fn mesh_glass(surface: MeshSurface, damage: Vec<Rect<i32, Framebuffer>>) -> DrawOp<u32> {
        let DrawOp::Mesh { tex, draw, damage } = mesh(surface, damage) else {
            unreachable!("a mesh");
        };
        DrawOp::MeshGlass {
            key: crate::backdrop::Backdrops::new().reserve(
                None,
                crate::ops::BackdropEffect::Copy,
                None,
            ),
            mask: tex,
            draw,
            damage,
        }
    }

    /// A bent window's glass (the user's request of 2026-11-16): the mesh's grid with the
    /// blurred backdrop at binding 0 and the mask at binding 1, within the mesh's bounds, the
    /// damage and the captured area, its block the mesh's with the blur's level in the radii's
    /// place and the multiply times the tint in the tint's.
    #[test]
    fn a_mesh_glass_draws_the_blur_at_binding_0_and_its_mask_at_binding_1() {
        let kind = PipelineKind::MeshGlass;
        assert_eq!(kind.geometry(), PipelineKind::Mesh.geometry());
        assert_eq!(kind.blend(), Blend::PremultipliedOver);
        assert_eq!(kind.vertex_spirv(), PipelineKind::Mesh.vertex_spirv());
        assert_ne!(kind.fragment_spirv(), PipelineKind::Mesh.fragment_spirv());
        assert_ne!(
            kind.fragment_spirv(),
            PipelineKind::GlassOver.fragment_spirv()
        );

        let flat = MeshSurface::flat(frect(5.0, 20.0, 45.0, 30.0));
        let damage = Rect::from_edges(0, 0, 30, 100).unwrap();
        let [draw] = &mesh_glass_draws(&mesh_glass(flat, vec![damage]), true)[..] else {
            panic!("one draw");
        };
        assert_eq!(draw.pipeline, PipelineKind::MeshGlass);
        // The bounds grown by two margins and a pixel (2–48), within the captured area (from
        // 10) and the damage (to 30).
        assert_eq!(draw.scissor, Rect::from_edges(10, 17, 30, 33).unwrap());
        assert_eq!(draw.source, Some(Source::BlurredBackdrop { op: 0 }));
        assert_eq!(
            draw.second,
            Some(Source::OpTexture {
                op: 0,
                filter: GpuFilter::Linear
            })
        );
        let Push::MeshGlass(push) = draw.push else {
            panic!("{:?}", draw.push);
        };
        let (filter, layout, _) = blur();
        let k = layout.level();
        let image = layout.at(k);
        assert_eq!(
            push.mesh.radii,
            [
                image.left() as f32,
                image.top() as f32,
                1.0 / (1u32 << k) as f32,
                filter.disc() as f32
            ]
        );
        assert_eq!(push.mesh.tint, [0.25, 0.25, 0.25, 0.75]);
        assert_eq!(push.mesh.plane, [0.0, 0.0, 40.0, 10.0]);
        assert_eq!(push.mesh.uv, [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
        assert_eq!(push.params, [filter.grain(), 0.5]);
        assert_eq!(push.ints, [4, 77]);
    }

    /// A mesh glass of a key that draws nothing in the frame (or of no blur) draws nothing, nor
    /// one past the captured area.
    #[test]
    fn a_mesh_glass_without_its_blur_draws_nothing() {
        let full = Rect::from_size(scene());
        let flat = MeshSurface::flat(frect(5.0, 20.0, 45.0, 30.0));
        assert!(mesh_glass_draws(&mesh_glass(flat, vec![full]), false).is_empty());
        let outside = MeshSurface::flat(frect(194.0, 20.0, 199.0, 30.0));
        assert!(mesh_glass_draws(&mesh_glass(outside, vec![full]), true).is_empty());
    }

    #[test]
    fn mesh_glass_push_bytes_follow_the_glsl_block_layout() {
        let flat = MeshSurface::flat(frect(5.0, 20.0, 45.0, 30.0));
        let full = Rect::from_size(scene());
        let draws = mesh_glass_draws(&mesh_glass(flat, vec![full]), true);
        let Push::MeshGlass(push) = draws[0].push else {
            panic!("{:?}", draws[0].push);
        };
        let bytes = draws[0].push.bytes();
        assert_eq!(bytes.len(), 256);
        assert_eq!(&bytes[..240], &Push::Mesh(push.mesh).bytes()[..]);
        let words: Vec<u32> = bytes[240..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&c| u32::from_ne_bytes(c))
            .collect();
        assert_eq!(words, [push.params[0].to_bits(), 0.5f32.to_bits(), 4, 77]);
    }
}
