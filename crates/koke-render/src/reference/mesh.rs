// SPDX-License-Identifier: GPL-3.0-or-later
//! The CPU model of the GPU's rasterization of a mesh's grid ([`DrawOp::Mesh`]): the
//! triangles in the order `mesh.vert` emits them (cell by cell, row by row, two to a cell),
//! each pixel whose center a triangle covers shaded once for that triangle (a fold blends
//! twice), with the plane's parameters interpolated linearly in the triangle and their
//! screen-space gradient constant across it (what `dFdx` and `dFdy` give a linear varying).
//!
//! Vertices are snapped to 1/256 of a pixel, as the GPU's fixed-point rasterizer snaps them
//! (Intel's 8 subpixel bits), so that a pixel center on an edge is decided exactly; the edge
//! is owned by one of the two triangles that share it (a top-left rule), so a flat grid
//! covers each pixel once.
//!
//! [`DrawOp::Mesh`]: crate::ops::DrawOp::Mesh

use koke_geom::{Framebuffer, Rect};

use crate::ops::MeshVertex;

/// One pixel a triangle covers: the plane's parameters at its center, and how they change
/// one pixel right and one pixel down.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(super) struct Fragment {
    pub(super) uv: [f64; 2],
    pub(super) dx: [f64; 2],
    pub(super) dy: [f64; 2],
}

/// Calls `pixel` for each pixel inside `area` that a triangle of the grid of `vertices`
/// (`cells + 1` to a row, row by row) covers, triangle by triangle in the GPU's order.
pub(super) fn cover(
    vertices: &[MeshVertex],
    cells: u32,
    area: Rect<i32, Framebuffer>,
    mut pixel: impl FnMut(u32, u32, Fragment),
) {
    let row = cells as usize + 1;
    for j in 0..cells as usize {
        for i in 0..cells as usize {
            let corner = |di: usize, dj: usize| &vertices[(j + dj) * row + i + di];
            let cell = [corner(0, 0), corner(1, 0), corner(0, 1), corner(1, 1)];
            for [a, b, c] in [[0, 1, 2], [2, 1, 3]] {
                triangle([cell[a], cell[b], cell[c]], area, &mut pixel);
            }
        }
    }
}

/// The subpixel grid vertices are snapped to.
const SUBPIXEL: f64 = 256.0;

/// Calls `pixel` for each pixel inside `area` whose center triangle `v` covers.
fn triangle(
    v: [&MeshVertex; 3],
    area: Rect<i32, Framebuffer>,
    pixel: &mut impl FnMut(u32, u32, Fragment),
) {
    let s = v.map(|v| v.at.map(|c| (c * SUBPIXEL).round()));
    if !s.iter().flatten().all(|c| c.is_finite()) {
        return;
    }
    // Twice the signed area: the edge function of the third vertex.
    let edge = |a: [f64; 2], b: [f64; 2], p: [f64; 2]| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    let doubled = edge(s[0], s[1], s[2]);
    if doubled == 0.0 {
        return;
    }
    let sign = doubled.signum();
    let size = doubled.abs();
    // The edge opposite each vertex, from `a` to `b`, oriented counter to the sign, and
    // whether a center exactly on it is covered (one of two triangles sharing an edge owns
    // it: the one that runs it upward, or leftward if level).
    let edges = [(1, 2), (2, 0), (0, 1)].map(|(a, b)| {
        let d = [(s[b][0] - s[a][0]) * sign, (s[b][1] - s[a][1]) * sign];
        let owned = d[1] < 0.0 || (d[1] == 0.0 && d[0] > 0.0);
        (s[a], s[b], owned)
    });
    // How each barycentric weight changes one pixel right and one down.
    let gradient = edges.map(|(a, b, _)| {
        [
            -(b[1] - a[1]) * sign * SUBPIXEL / size,
            (b[0] - a[0]) * sign * SUBPIXEL / size,
        ]
    });
    let combine =
        |w: [f64; 3]| [0, 1].map(|axis| (0..3).map(|k| w[k] * v[k].uv[axis]).sum::<f64>());
    let dx = combine(gradient.map(|g| g[0]));
    let dy = combine(gradient.map(|g| g[1]));
    let lo = |axis: usize| s.iter().map(|p| p[axis]).fold(f64::INFINITY, f64::min) / SUBPIXEL;
    let hi = |axis: usize| s.iter().map(|p| p[axis]).fold(f64::NEG_INFINITY, f64::max) / SUBPIXEL;
    let clamp = |v: f64, min: i32, max: i32| v.clamp(f64::from(min), f64::from(max)) as i32;
    let (left, right) = (
        clamp(lo(0).floor(), area.left(), area.right()),
        clamp(hi(0).ceil(), area.left(), area.right()),
    );
    let (top, bottom) = (
        clamp(lo(1).floor(), area.top(), area.bottom()),
        clamp(hi(1).ceil(), area.top(), area.bottom()),
    );
    for y in top..bottom {
        for x in left..right {
            let p = [
                (f64::from(x) + 0.5) * SUBPIXEL,
                (f64::from(y) + 0.5) * SUBPIXEL,
            ];
            let w = edges.map(|(a, b, _)| edge(a, b, p) * sign);
            let inside = w
                .iter()
                .zip(&edges)
                .all(|(&w, &(_, _, owned))| w > 0.0 || (w == 0.0 && owned));
            if !inside {
                continue;
            }
            let uv = combine(w.map(|w| w / size));
            pixel(x as u32, y as u32, Fragment { uv, dx, dy });
        }
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Point, Size, Transform};
    use koke_gpu::Fourcc;

    use crate::frame::EncodeDamage;
    use crate::ops::{
        CornerRadii, DrawOp, Filter, MeshDraw, MeshSurface, PlaneDraw, PlanePlace, Premultiplied,
        Sampling, SqueezeLead,
    };
    use crate::reference::{Image8, RefFrame, RefTexture, Tolerance, compare};

    use super::*;

    const SCENE: (u32, u32) = (80, 60);

    fn frect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, Framebuffer> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    fn full() -> Rect<i32, Framebuffer> {
        Rect::from_edges(0, 0, SCENE.0 as i32, SCENE.1 as i32).unwrap()
    }

    /// A 12x8 premultiplied texture of gradients, translucent towards its right.
    fn texture() -> RefTexture {
        RefTexture {
            image: Image8::from_fn(12, 8, Fourcc::ARGB8888, |x, y| {
                let a = 255 - (x * 12) as u8;
                let c = |v: u32| (v * u32::from(a) / 255) as u8;
                [c(30 + x * 18), c(200 - y * 20), c(90 + (x + y) * 5), a]
            }),
        }
    }

    fn whole() -> Sampling {
        Sampling {
            src: Rect::from_edges(0.0, 0.0, 12.0, 8.0).unwrap(),
            uv_transform: Transform::Normal,
            y_invert: false,
        }
    }

    fn image(ops: Vec<DrawOp<RefTexture>>) -> Image8 {
        let mut frame = RefFrame::new(SCENE.0, SCENE.1, Fourcc::ARGB8888);
        frame.record(DrawOp::Clear {
            color: Premultiplied([0.1, 0.2, 0.3, 1.0]),
            at: vec![full()],
        });
        for op in ops {
            frame.record(op);
        }
        frame.finish(&EncodeDamage::Full, None)
    }

    fn plane(
        rect: Rect<f64, Framebuffer>,
        radii: CornerRadii,
        tint: Premultiplied,
    ) -> DrawOp<RefTexture> {
        DrawOp::Plane {
            tex: texture(),
            draw: PlaneDraw {
                sampling: whole(),
                place: PlanePlace {
                    plane: rect,
                    transform: koke_geom::Homography::identity(),
                    radii,
                },
                tint,
                filter: Filter::Linear,
                color: Default::default(),
            },
            damage: vec![full()],
        }
    }

    fn mesh(
        surface: MeshSurface,
        size: (f64, f64),
        radii: CornerRadii,
        tint: Premultiplied,
        damage: Vec<Rect<i32, Framebuffer>>,
    ) -> DrawOp<RefTexture> {
        DrawOp::Mesh {
            tex: texture(),
            draw: MeshDraw {
                sampling: whole(),
                surface,
                size: Size::new(size.0, size.1).unwrap(),
                radii,
                tint,
                filter: Filter::Linear,
                adapt: None,
            },
            damage,
        }
    }

    /// A flat mesh is its plane: the grid's triangles cover each pixel once (its cells'
    /// edges run through pixel centers: 1.5 by 0.75 pixels), the margin covers the edge
    /// as the plane's grown quad does, and the corners round alike.
    #[test]
    fn a_flat_mesh_draws_as_its_plane() {
        let rect = frect(10.0, 20.0, 58.0, 44.0);
        let radii = CornerRadii([6.0, 0.0, 3.0, 10.0]);
        let tint = Premultiplied([0.8, 0.6, 0.7, 0.8]);
        let flat = mesh(
            MeshSurface::flat(rect),
            (48.0, 24.0),
            radii,
            tint,
            vec![full()],
        );
        assert_eq!(
            compare(
                &image(vec![plane(rect, radii, tint)]),
                &image(vec![flat]),
                Tolerance::Exact
            ),
            Ok(())
        );
    }

    /// The plane's units are its own: a flat mesh of a 24x12 plane stretched over a 48x24
    /// rectangle rounds its corners by half the pixels.
    #[test]
    fn the_corner_radii_are_in_the_planes_units() {
        let rect = frect(10.5, 20.0, 58.5, 44.0);
        let tint = Premultiplied([1.0; 4]);
        let flat = mesh(
            MeshSurface::flat(rect),
            (24.0, 12.0),
            CornerRadii::uniform(4.0),
            tint,
            vec![full()],
        );
        assert_eq!(
            compare(
                &image(vec![plane(rect, CornerRadii::uniform(8.0), tint)]),
                &image(vec![flat]),
                Tolerance::Exact
            ),
            Ok(())
        );
    }

    /// At its end a squeeze is flat on its target.
    #[test]
    fn a_squeeze_at_its_end_is_its_target() {
        let to = frect(20.25, 10.0, 44.25, 26.0);
        let tint = Premultiplied([0.9; 4]);
        let squeeze =
            MeshSurface::squeeze(frect(2.0, 3.0, 70.0, 50.0), to, 1.0, SqueezeLead::Bottom);
        assert_eq!(
            compare(
                &image(vec![plane(to, CornerRadii::SQUARE, tint)]),
                &image(vec![mesh(
                    squeeze,
                    (68.0, 47.0),
                    CornerRadii::SQUARE,
                    tint,
                    vec![full()]
                )]),
                Tolerance::Exact
            ),
            Ok(())
        );
    }

    #[test]
    fn a_mesh_draws_only_within_its_damage() {
        let rect = frect(10.0, 20.0, 58.0, 44.0);
        let tint = Premultiplied([1.0; 4]);
        let damage = Rect::from_edges(30, 0, 40, 60).unwrap();
        let drawn = image(vec![mesh(
            MeshSurface::flat(rect),
            (48.0, 24.0),
            CornerRadii::SQUARE,
            tint,
            vec![damage],
        )]);
        let background = image(Vec::new());
        let whole = image(vec![plane(rect, CornerRadii::SQUARE, tint)]);
        for y in 0..SCENE.1 {
            for x in 0..SCENE.0 {
                let expected = if (30..40).contains(&x) {
                    &whole
                } else {
                    &background
                };
                assert_eq!(drawn.rgba(x, y), expected.rgba(x, y), "({x}, {y})");
            }
        }
    }

    /// A patch whose rows go down and come back up covers the pixels between twice: an
    /// opaque-free tint of a half blends twice there.
    #[test]
    fn a_mesh_folded_over_itself_blends_each_layer() {
        let mut points = [Point::new(0.0, 0.0); 16];
        for (k, p) in points.iter_mut().enumerate() {
            let (i, j) = (k % 4, k / 4);
            let y = [10.0, 50.0, -30.0, 10.0][j];
            *p = Point::new(20.0 + 10.0 * i as f64, y);
        }
        let solid = RefTexture {
            image: Image8::from_fn(2, 2, Fourcc::ARGB8888, |_, _| [255, 255, 255, 255]),
        };
        let mut frame = RefFrame::new(SCENE.0, SCENE.1, Fourcc::ARGB8888);
        frame.record(DrawOp::Mesh {
            tex: solid,
            draw: MeshDraw {
                sampling: Sampling {
                    src: Rect::from_edges(0.0, 0.0, 2.0, 2.0).unwrap(),
                    uv_transform: Transform::Normal,
                    y_invert: false,
                },
                surface: MeshSurface::Bezier(points),
                size: Size::new(30.0, 40.0).unwrap(),
                radii: CornerRadii::SQUARE,
                tint: Premultiplied([0.5; 4]),
                filter: Filter::Nearest,
                adapt: None,
            },
            damage: vec![full()],
        });
        let img = frame.finish(&EncodeDamage::Full, None);
        // Row 15 lies between the first fold's 10 and its turn near 21: two layers of a half.
        assert_eq!(img.rgba(35, 15), [191, 191, 191, 191]);
        // Row 40 lies past every fold: nothing.
        assert_eq!(img.rgba(35, 40), [0, 0, 0, 0]);
    }
}
