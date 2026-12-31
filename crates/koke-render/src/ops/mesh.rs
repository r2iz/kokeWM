// SPDX-License-Identifier: GPL-3.0-or-later
//! A texture's plane drawn on a bent surface ([`DrawOp::Mesh`](super::DrawOp::Mesh)): wobbly's
//! bicubic Bézier patch, or squeezimize's rectangle squeezed into another (m4-plan G4).
//!
//! The surface maps the unit square of its parameters `(u, v)` (across and down the plane)
//! into the scene's Framebuffer space. It is drawn as the grid of [`MESH_CELLS`] ×
//! [`MESH_CELLS`] cells whose corners lie on the surface, each cell two triangles (koke-gpu's
//! `Geometry::Grid`), the plane interpolated linearly inside each triangle: the grid is the
//! drawn shape, the surface between its vertices is not. The vertices on the grid's boundary
//! reach [`MESH_MARGIN_PX`] screen pixels past it, away from their inner neighbors, and the
//! plane's parameters with them, so that the pixels along the edge are covered by their
//! distance to it, as a plane's are (`plane.frag`).

use koke_geom::{Affine2, Framebuffer, Point, Rect, Size};

use super::{CornerRadii, Filter, Premultiplied, Sampling};

/// The cells of the grid a surface is drawn on, across and down.
pub const MESH_CELLS: u32 = 32;

/// How many screen pixels the grid's boundary vertices reach past the surface.
pub(crate) const MESH_MARGIN_PX: f64 = 1.0;

/// The edge of a squeezed rectangle whose rows go to the target first.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SqueezeLead {
    /// The bottom one: of a window minimized to a panel below it.
    Bottom,
    /// The top one.
    Top,
}

/// A surface over the unit square, in the scene's Framebuffer space.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum MeshSurface {
    /// A bicubic Bézier patch of 16 control points, row by row from the top-left: the
    /// first row is the plane's top edge from left to right (Compiz's and Wayfire's wobbly).
    Bezier([Point<f64, Framebuffer>; 16]),
    /// `from` squeezed into `to` as `t` goes from 0 (`from` as it is) to 1 (`to`): the rows
    /// nearer the edge that `leads` narrow to `to`'s width and move into it first (Wayfire's
    /// squeezimize). The squeeze is computed in its own space, where `from` and `to` lie, and
    /// `onto` maps it onto the framebuffer (an output's transform); the surface covers `part` of
    /// the squeeze's parameters (`from`'s unit square).
    Squeeze {
        /// The rectangle at `t = 0`.
        from: Rect<f64, Framebuffer>,
        /// The rectangle at `t = 1`.
        to: Rect<f64, Framebuffer>,
        /// How far, in [0, 1] (clamped).
        t: f64,
        /// The edge of `from` whose rows go first. The caller tells it, from what both lie at
        /// before they are rounded to px: every draw of one window has to agree on it.
        leads: SqueezeLead,
        /// The part of the squeeze's parameters the surface's unit square covers.
        part: MeshPart,
        /// The map of the squeeze's space onto the framebuffer.
        onto: Affine2<Framebuffer>,
    },
}

/// A part of a surface's parameters: `u` from `u[0]` to `u[1]` across, `v` from `v[0]` to
/// `v[1]` down. Past [0, 1] it reaches beyond the surface's own unit square (its polynomial
/// or squeeze carried on), as a window's subsurface or client-side shadow beyond its frame.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct MeshPart {
    /// Across: where the part's left and right edges are.
    pub u: [f64; 2],
    /// Down: where the part's top and bottom edges are.
    pub v: [f64; 2],
}

impl MeshPart {
    /// The whole unit square.
    pub const WHOLE: Self = Self {
        u: [0.0, 1.0],
        v: [0.0, 1.0],
    };
}

/// A texture drawn on a surface ([`DrawOp::Mesh`](super::DrawOp::Mesh)).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct MeshDraw {
    /// The sampled rectangle, stretched over the whole surface.
    pub sampling: Sampling,
    /// The surface.
    pub surface: MeshSurface,
    /// The plane's size in its own units, before it is bent (a window's frame): `radii` are
    /// in them.
    pub size: Size<f64, Framebuffer>,
    /// The radii of the plane's corners ([`CornerRadii::fitted`] to `size`).
    pub radii: CornerRadii,
    /// Multiplies the premultiplied texture, channel by channel.
    pub tint: Premultiplied,
    /// The filter.
    pub filter: Filter,
    /// The window's adaptation to the output, before the tint (ADR-029 decision 23: the
    /// texture is a decoded layer or snapshot); `None`: none.
    pub adapt: Option<koke_color::OutputAdapt>,
}

/// One vertex of a surface's grid: where it is drawn, and the parameters of the plane there
/// (past [0, 1] on the boundary). The CPU's copy of `mesh.vert`'s grid, for the reference
/// renderer and the tests.
#[cfg(any(test, feature = "testing"))]
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct MeshVertex {
    pub(crate) at: [f64; 2],
    pub(crate) uv: [f64; 2],
}

impl MeshSurface {
    /// The flat surface of `rect`: the Bézier patch whose control points lie evenly on it,
    /// which maps `(u, v)` to the point that far across and down `rect`.
    pub fn flat(rect: Rect<f64, Framebuffer>) -> Self {
        let (w, h) = (rect.width(), rect.height());
        Self::Bezier(std::array::from_fn(|k| {
            let (i, j) = ((k % 4) as f64, (k / 4) as f64);
            Point::new(rect.left() + w * i / 3.0, rect.top() + h * j / 3.0)
        }))
    }

    /// `from` squeezed into `to`, `t` of the way, the edge that `leads` first, in the
    /// framebuffer's space: the whole of it, unmapped.
    pub fn squeeze(
        from: Rect<f64, Framebuffer>,
        to: Rect<f64, Framebuffer>,
        t: f64,
        leads: SqueezeLead,
    ) -> Self {
        Self::Squeeze {
            from,
            to,
            t,
            leads,
            part: MeshPart::WHOLE,
            onto: Affine2::identity(),
        }
    }

    /// The surface over `part` of this one's parameters: its point at `(s, t)` is this one's
    /// at `part`'s `(s, t)`. Exact: a part of a Bézier patch is a Bézier patch.
    pub fn part(&self, part: MeshPart) -> Self {
        match *self {
            Self::Bezier(points) => {
                // Each row across, then each column down, taken over its part (blossoms).
                let mut rows = points;
                for j in 0..4 {
                    let row = std::array::from_fn(|i| points[4 * j + i]);
                    for (i, p) in cubic_part(row, part.u).into_iter().enumerate() {
                        rows[4 * j + i] = p;
                    }
                }
                let mut parted = rows;
                for i in 0..4 {
                    let column = std::array::from_fn(|j| rows[4 * j + i]);
                    for (j, p) in cubic_part(column, part.v).into_iter().enumerate() {
                        parted[4 * j + i] = p;
                    }
                }
                Self::Bezier(parted)
            }
            Self::Squeeze {
                from,
                to,
                t,
                leads,
                part: own,
                onto,
            } => {
                let within = |range: [f64; 2], of: [f64; 2]| of.map(|x| mix(range[0], range[1], x));
                Self::Squeeze {
                    from,
                    to,
                    t,
                    leads,
                    part: MeshPart {
                        u: within(own.u, part.u),
                        v: within(own.v, part.v),
                    },
                    onto,
                }
            }
        }
    }

    /// The surface moved by `onto` (an affine map of the framebuffer): its points are
    /// `onto`'s images of this one's.
    pub fn mapped(&self, onto: &Affine2<Framebuffer>) -> Self {
        match *self {
            Self::Bezier(points) => Self::Bezier(points.map(|p| onto.map(p))),
            Self::Squeeze {
                from,
                to,
                t,
                leads,
                part,
                onto: own,
            } => Self::Squeeze {
                from,
                to,
                t,
                leads,
                part,
                onto: own.then(onto),
            },
        }
    }

    /// The point of the surface at parameters `(u, v)`.
    pub fn point(&self, u: f64, v: f64) -> Point<f64, Framebuffer> {
        let [x, y] = self.at([u, v]);
        Point::new(x, y)
    }

    /// The part of the scene the surface's grid may draw: the bounds of its control points
    /// (a Bézier patch lies in their convex hull) or of the box a squeeze's rows are in `t` of
    /// the way (which holds each of its points), grown by the reach of the boundary vertices (two
    /// margins, one along each axis at a corner) and a pixel. `None` if a value is not finite.
    pub fn bounds(&self) -> Option<Rect<f64, Framebuffer>> {
        let hull = match self {
            Self::Bezier(points) => around(points)?,
            Self::Squeeze {
                from,
                to,
                t,
                leads,
                part,
                onto,
            } => {
                // In the squeeze's own space a row's ends go across at one pace and its height
                // down at another, and both paces only grow (or only shrink) from the part's
                // first row to its last: the points lie in the box of what the four ends
                // give, whose corners are mapped (a turned box is not the box around the
                // turned rectangles).
                if !t.is_finite() || !part.v.iter().all(|v| v.is_finite()) {
                    return None;
                }
                let paces = part.v.map(|v| pace(*leads, *t, v));
                let pairs = |of: [f64; 2], paces: [f64; 2]| {
                    of.into_iter().flat_map(move |x| paces.map(|p| (x, p)))
                };
                let [left, right] =
                    range(pairs(part.u, paces.map(|p| p.across)).map(|(u, across)| {
                        let (left, right) = (
                            mix(from.left(), to.left(), across),
                            mix(from.right(), to.right(), across),
                        );
                        mix(left, right, u)
                    }))?;
                let [top, bottom] =
                    range(pairs(part.v, paces.map(|p| p.down)).map(|(v, down)| {
                        let (there, then) = (
                            mix(from.top(), from.bottom(), v),
                            mix(to.top(), to.bottom(), v),
                        );
                        mix(there, then, down)
                    }))?;
                let corners = [(left, top), (right, top), (left, bottom), (right, bottom)]
                    .map(|(x, y)| onto.map(Point::new(x, y)));
                around(&corners)?
            }
        };
        hull.grown(2.0 * MESH_MARGIN_PX + 1.0).ok()
    }

    /// The vertices of the grid of `cells` × `cells` cells, row by row from the top-left
    /// (`cells + 1` to a row): the surface at `(i / cells, j / cells)`, and on the boundary
    /// moved `margin` pixels away from the inner neighbor along each boundary axis, the
    /// parameter with it as far as the neighbor's distance says (not where the neighbor is
    /// less than 1e-6 pixels away). `mesh.vert` computes the same.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn vertices(&self, cells: u32, margin: f64) -> Vec<MeshVertex> {
        self.grid(cells, margin)
            .map(|(at, uv)| MeshVertex { at, uv })
            .collect()
    }

    /// The bounds of each cell of the grid it is drawn on ([`MESH_CELLS`] × [`MESH_CELLS`],
    /// its vertices where `mesh.vert` places them), row by row; a cell folded across its
    /// diagonal, whose two triangles overlap, is given twice. What its grid may shade, as many
    /// times as it may: where the surface folds over itself, its cells overlap (CX15-2).
    pub(crate) fn cell_bounds(&self) -> impl Iterator<Item = Rect<f64, Framebuffer>> {
        let row = MESH_CELLS as usize + 1;
        let at: Vec<[f64; 2]> = self
            .grid(MESH_CELLS, MESH_MARGIN_PX)
            .map(|(at, _)| at)
            .collect();
        (0..MESH_CELLS as usize * MESH_CELLS as usize).flat_map(move |cell| {
            let (i, j) = (cell % MESH_CELLS as usize, cell / MESH_CELLS as usize);
            let [a, b, c, d] = [
                at[j * row + i],
                at[j * row + i + 1],
                at[(j + 1) * row + i],
                at[(j + 1) * row + i + 1],
            ];
            // The triangles (a, b, c) and (c, b, d) share b–c (koke-gpu's `Geometry::Grid`):
            // they overlap when a and d lie on the same side of it.
            let side = |p: [f64; 2]| (c[0] - b[0]) * (p[1] - b[1]) - (c[1] - b[1]) * (p[0] - b[0]);
            let folded = side(a) * side(d) > 0.0;
            let xs = [a[0], b[0], c[0], d[0]];
            let ys = [a[1], b[1], c[1], d[1]];
            let min = |v: [f64; 4]| v.into_iter().fold(f64::INFINITY, f64::min);
            let max = |v: [f64; 4]| v.into_iter().fold(f64::NEG_INFINITY, f64::max);
            let bounds = Rect::from_edges(min(xs), min(ys), max(xs), max(ys)).ok();
            let times = if folded { 2 } else { 1 };
            std::iter::repeat_n(bounds, times).flatten()
        })
    }

    /// The vertices of [`MeshSurface::vertices`]: where each is drawn, and the parameters
    /// there.
    fn grid(&self, cells: u32, margin: f64) -> impl Iterator<Item = ([f64; 2], [f64; 2])> {
        let n = f64::from(cells);
        (0..=cells).flat_map(move |j| {
            (0..=cells).map(move |i| {
                let g = [i, j];
                let uv = [f64::from(i) / n, f64::from(j) / n];
                let p = self.at(uv);
                let (mut at, mut uv_at) = (p, uv);
                for axis in 0..2 {
                    if g[axis] != 0 && g[axis] != cells {
                        continue;
                    }
                    let step = if g[axis] == 0 { 1.0 / n } else { -1.0 / n };
                    let mut next = uv;
                    next[axis] += step;
                    let q = self.at(next);
                    let d = [p[0] - q[0], p[1] - q[1]];
                    let len = d[0].hypot(d[1]);
                    if len > 1e-6 {
                        at[0] += d[0] / len * margin;
                        at[1] += d[1] / len * margin;
                        uv_at[axis] -= step * margin / len;
                    }
                }
                (at, uv_at)
            })
        })
    }

    /// The point at `[u, v]`, as `mesh.vert` computes it.
    fn at(&self, [u, v]: [f64; 2]) -> [f64; 2] {
        match self {
            Self::Bezier(points) => {
                let (bu, bv) = (bernstein(u), bernstein(v));
                let mut p = [0.0; 2];
                for (j, weight) in bv.into_iter().enumerate() {
                    let mut row = [0.0; 2];
                    for (i, b) in bu.into_iter().enumerate() {
                        let c = points[4 * j + i];
                        row[0] += b * c.x();
                        row[1] += b * c.y();
                    }
                    p[0] += weight * row[0];
                    p[1] += weight * row[1];
                }
                p
            }
            Self::Squeeze {
                from,
                to,
                t,
                leads,
                part,
                onto,
            } => {
                let (u, v) = (mix(part.u[0], part.u[1], u), mix(part.v[0], part.v[1], v));
                let Pace { across, down } = pace(*leads, *t, v);
                let left = mix(from.left(), to.left(), across);
                let right = mix(from.right(), to.right(), across);
                let y0 = mix(from.top(), from.bottom(), v);
                let y1 = mix(to.top(), to.bottom(), v);
                let q = onto.map(Point::new(mix(left, right, u), mix(y0, y1, down)));
                [q.x(), q.y()]
            }
        }
    }
}

/// How far the row at `v` of a squeeze `t` of the way from `from` to `to` has gone, each from
/// 0 to 1.
#[derive(Copy, Clone)]
struct Pace {
    /// Its ends, to those of `to`.
    across: f64,
    /// Its height, to that row's in `to`.
    down: f64,
}

fn pace(leads: SqueezeLead, t: f64, v: f64) -> Pace {
    let t = t.clamp(0.0, 1.0);
    // Past the unit square (a shadow, a popup) a row leads no further than the edge: the part
    // starts from `from` and ends in `to` (CP-M4-4 R1-2).
    let lead = match leads {
        SqueezeLead::Bottom => v,
        SqueezeLead::Top => 1.0 - v,
    };
    let lead = lead.clamp(0.0, 1.0);
    let p = (2.0 * t - (1.0 - lead)).clamp(0.0, 1.0);
    Pace {
        across: smooth(f64::min(1.6 * p, 1.0)),
        down: smooth((1.25 * p - 0.25).clamp(0.0, 1.0)),
    }
}

/// The least and the greatest of `values`; `None` if one is not finite, or there is none.
fn range(values: impl IntoIterator<Item = f64>) -> Option<[f64; 2]> {
    let range = values
        .into_iter()
        .try_fold([f64::INFINITY, f64::NEG_INFINITY], |[least, most], v| {
            v.is_finite().then(|| [least.min(v), most.max(v)])
        })?;
    (range[0] <= range[1]).then_some(range)
}

/// The smallest rectangle that holds `points`; `None` if one is not finite, or there is none.
fn around(points: &[Point<f64, Framebuffer>]) -> Option<Rect<f64, Framebuffer>> {
    let [left, right] = range(points.iter().map(|p| p.x()))?;
    let [top, bottom] = range(points.iter().map(|p| p.y()))?;
    Rect::from_edges(left, top, right, bottom).ok()
}

/// The control points of the cubic of `points` over `[a, b]` of its parameter: its blossoms
/// at (a, a, a), (a, a, b), (a, b, b) and (b, b, b).
fn cubic_part(
    points: [Point<f64, Framebuffer>; 4],
    [a, b]: [f64; 2],
) -> [Point<f64, Framebuffer>; 4] {
    let blossom = |ts: [f64; 3]| {
        let mut level: Vec<[f64; 2]> = points.iter().map(|p| [p.x(), p.y()]).collect();
        for t in ts {
            level = level
                .windows(2)
                .map(|w| [mix(w[0][0], w[1][0], t), mix(w[0][1], w[1][1], t)])
                .collect();
        }
        Point::new(level[0][0], level[0][1])
    };
    [
        blossom([a, a, a]),
        blossom([a, a, b]),
        blossom([a, b, b]),
        blossom([b, b, b]),
    ]
}

/// The cubic Bernstein polynomials at `x`.
fn bernstein(x: f64) -> [f64; 4] {
    let y = 1.0 - x;
    [y * y * y, 3.0 * x * y * y, 3.0 * x * x * y, x * x * x]
}

/// Smoothstep on [0, 1].
fn smooth(x: f64) -> f64 {
    x * x * (3.0 - 2.0 * x)
}

/// GLSL's `mix`.
fn mix(a: f64, b: f64, w: f64) -> f64 {
    a * (1.0 - w) + b * w
}

impl MeshDraw {
    /// The part of the scene it may draw ([`MeshSurface::bounds`]); `None` if it draws
    /// nothing: a value is not finite, or the plane is empty.
    pub fn bounds(&self) -> Option<Rect<f64, Framebuffer>> {
        if self.size.is_empty() {
            return None;
        }
        self.surface.bounds()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn frect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, Framebuffer> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    fn xy(p: Point<f64, Framebuffer>) -> (f64, f64) {
        (p.x(), p.y())
    }

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    /// A patch bent like a wobbly window held at its top-left corner.
    fn bent() -> MeshSurface {
        let mut points = [Point::new(0.0, 0.0); 16];
        for (k, p) in points.iter_mut().enumerate() {
            let (i, j) = ((k % 4) as f64, (k / 4) as f64);
            let pull = (i + j) * 3.5;
            *p = Point::new(20.0 + i * 40.0 + pull, 10.0 + j * 30.0 + pull * 0.5 - i * j);
        }
        MeshSurface::Bezier(points)
    }

    #[test]
    fn a_patch_passes_through_its_corner_control_points() {
        let surface = bent();
        let MeshSurface::Bezier(points) = surface else {
            unreachable!()
        };
        for ((u, v), k) in [
            ((0.0, 0.0), 0),
            ((1.0, 0.0), 3),
            ((0.0, 1.0), 12),
            ((1.0, 1.0), 15),
        ] {
            assert!(close(xy(surface.point(u, v)), xy(points[k])), "{u} {v}");
        }
    }

    #[test]
    fn a_flat_patch_maps_the_unit_square_onto_its_rectangle() {
        let rect = frect(10.5, -4.0, 110.5, 46.0);
        let flat = MeshSurface::flat(rect);
        for (u, v) in [(0.0, 0.0), (0.25, 0.5), (0.7, 0.1), (1.0, 1.0)] {
            let expected = (10.5 + 100.0 * u, -4.0 + 50.0 * v);
            assert!(close(xy(flat.point(u, v)), expected), "{u} {v}");
        }
    }

    #[test]
    fn a_squeeze_goes_from_its_first_rectangle_to_its_second() {
        let from = frect(100.0, 50.0, 500.0, 350.0);
        let to = frect(280.0, 700.0, 320.0, 720.0);
        let at = |t: f64| MeshSurface::squeeze(from, to, t, SqueezeLead::Bottom);
        for (u, v) in [(0.0, 0.0), (0.3, 0.6), (1.0, 1.0)] {
            let start = (100.0 + 400.0 * u, 50.0 + 300.0 * v);
            let end = (280.0 + 40.0 * u, 700.0 + 20.0 * v);
            assert!(close(xy(at(0.0).point(u, v)), start), "{u} {v}");
            assert!(close(xy(at(1.0).point(u, v)), end), "{u} {v}");
            assert!(close(xy(at(-3.0).point(u, v)), start), "clamped below");
            assert!(close(xy(at(7.0).point(u, v)), end), "clamped above");
        }
        // Halfway, the bottom row (nearer the target below) is further on than the top row:
        // narrower, and lower relative to where it started.
        let mid = at(0.5);
        let width = |v: f64| mid.point(1.0, v).x() - mid.point(0.0, v).x();
        assert!(width(1.0) < width(0.0), "{} {}", width(1.0), width(0.0));
        assert!(mid.point(0.5, 1.0).y() - 350.0 > mid.point(0.5, 0.0).y() - 50.0);
    }

    /// CP-M4-4 R1-2: a part of a squeeze past its unit square (a window's client-side shadow,
    /// a layer's popup beyond its frame) is `from` carried on at `t = 0` and `to` carried on
    /// at `t = 1`: the rows past the edges lead no further than the edges do.
    #[test]
    fn a_squeeze_beyond_its_edges_starts_from_and_ends_in_its_rectangles() {
        let from = frect(100.0, 50.0, 500.0, 350.0);
        let to = frect(280.0, 700.0, 320.0, 720.0);
        for (from, to) in [(from, to), (to, from)] {
            let beyond = part([-0.1, 1.1], [-0.2, 1.2]);
            for (s, t) in [(0.0, 0.0), (1.0, 1.0), (0.5, 0.0), (0.5, 1.0), (0.3, 0.9)] {
                let (u, v) = (-0.1 + 1.2 * s, -0.2 + 1.4 * t);
                let carried = |r: Rect<f64, Framebuffer>| {
                    (r.left() + r.width() * u, r.top() + r.height() * v)
                };
                let start = MeshSurface::squeeze(from, to, 0.0, SqueezeLead::Top).part(beyond);
                let end = MeshSurface::squeeze(from, to, 1.0, SqueezeLead::Top).part(beyond);
                assert!(
                    close(xy(start.point(s, t)), carried(from)),
                    "t = 0 at {u} {v}: {:?}",
                    xy(start.point(s, t))
                );
                assert!(
                    close(xy(end.point(s, t)), carried(to)),
                    "t = 1 at {u} {v}: {:?}",
                    xy(end.point(s, t))
                );
            }
        }
    }

    #[test]
    fn the_edge_that_leads_a_squeeze_is_narrower() {
        let from = frect(100.0, 300.0, 500.0, 600.0);
        let to = frect(280.0, 0.0, 320.0, 20.0);
        let ends = |leads| {
            let mid = MeshSurface::squeeze(from, to, 0.5, leads);
            [0.0, 1.0].map(|v| mid.point(1.0, v).x() - mid.point(0.0, v).x())
        };
        let [top, bottom] = ends(SqueezeLead::Top);
        assert!(top < bottom, "{top} {bottom}");
        let [top, bottom] = ends(SqueezeLead::Bottom);
        assert!(bottom < top, "{top} {bottom}");
    }

    #[test]
    fn the_grid_of_a_flat_patch_reaches_a_margin_past_its_edges() {
        let flat = MeshSurface::flat(frect(10.0, 20.0, 74.0, 52.0));
        let vertices = flat.vertices(4, 1.0);
        assert_eq!(vertices.len(), 25);
        let at = |i: usize, j: usize| vertices[j * 5 + i];
        // The top-left corner moves a pixel left and up, its parameters a pixel's worth
        // (1/64 across, 1/32 down) below 0.
        let corner = at(0, 0);
        assert!(
            close((corner.at[0], corner.at[1]), (9.0, 19.0)),
            "{corner:?}"
        );
        assert!(close(
            (corner.uv[0], corner.uv[1]),
            (-1.0 / 64.0, -1.0 / 32.0)
        ));
        // An inner vertex is the surface's point.
        let inner = at(2, 1);
        assert!(close((inner.at[0], inner.at[1]), (42.0, 28.0)), "{inner:?}");
        assert!(close((inner.uv[0], inner.uv[1]), (0.5, 0.25)));
        // A vertex on the right edge moves right only.
        let right = at(4, 2);
        assert!(close((right.at[0], right.at[1]), (75.0, 36.0)), "{right:?}");
        assert!(close((right.uv[0], right.uv[1]), (1.0 + 1.0 / 64.0, 0.5)));
    }

    #[test]
    fn a_collapsed_edge_reaches_no_margin() {
        // Squeezed into a point: every vertex is the point, none moves.
        let to = frect(5.0, 5.0, 5.0, 5.0);
        let surface =
            MeshSurface::squeeze(frect(0.0, 0.0, 10.0, 10.0), to, 1.0, SqueezeLead::Bottom);
        for vertex in surface.vertices(3, 1.0) {
            assert!(
                close((vertex.at[0], vertex.at[1]), (5.0, 5.0)),
                "{vertex:?}"
            );
            assert!((0.0..=1.0).contains(&vertex.uv[0]), "{vertex:?}");
        }
    }

    #[test]
    fn values_not_finite_have_no_bounds() {
        let MeshSurface::Bezier(mut points) = bent() else {
            unreachable!()
        };
        points[5] = Point::new(f64::NAN, 0.0);
        assert_eq!(MeshSurface::Bezier(points).bounds(), None);
        let squeeze = MeshSurface::squeeze(
            frect(0.0, 0.0, 10.0, 10.0),
            frect(0.0, 0.0, 1.0, 1.0),
            f64::NAN,
            SqueezeLead::Bottom,
        );
        assert_eq!(squeeze.bounds(), None);
    }

    fn part(u: [f64; 2], v: [f64; 2]) -> MeshPart {
        MeshPart { u, v }
    }

    fn turned() -> Affine2<Framebuffer> {
        // A quarter turn and a move, as an output turned by 90° maps its physical space.
        Affine2::from_rows([[0.0, -1.0, 600.0], [1.0, 0.0, 15.0]])
    }

    /// m4-plan E3, E5: a surface drawn over a part of another's parameters (a window's
    /// subsurface or layer on its frame's patch or squeeze, past the frame for its client-side
    /// shadow) is the other surface there, point for point.
    #[test]
    fn a_part_of_a_surface_is_the_surface_over_that_part() {
        let squeeze = MeshSurface::squeeze(
            frect(100.0, 50.0, 500.0, 350.0),
            frect(280.0, 700.0, 280.0, 700.0),
            0.4,
            SqueezeLead::Bottom,
        );
        for surface in [bent(), squeeze] {
            for p in [
                part([0.0, 1.0], [0.0, 1.0]),
                part([0.25, 0.75], [0.1, 0.4]),
                part([-0.05, 1.05], [-0.1, 1.2]),
            ] {
                let drawn = surface.part(p);
                for (s, t) in [(0.0, 0.0), (1.0, 1.0), (0.3, 0.7), (0.9, 0.05)] {
                    let u = p.u[0] + (p.u[1] - p.u[0]) * s;
                    let v = p.v[0] + (p.v[1] - p.v[0]) * t;
                    let (a, b) = (xy(drawn.point(s, t)), xy(surface.point(u, v)));
                    assert!(
                        (a.0 - b.0).abs() < 1e-7 && (a.1 - b.1).abs() < 1e-7,
                        "{surface:?} {p:?} at {s} {t}: {a:?} != {b:?}"
                    );
                }
            }
        }
    }

    /// m4-plan E3, E5: a surface mapped onto the framebuffer (an output's transform folded in
    /// by the adapter) is the surface moved by the map, point for point; a squeeze's rows
    /// still narrow in its own space (its target below there), wherever the map turns them.
    #[test]
    fn a_mapped_surface_is_the_surface_moved() {
        let squeeze = MeshSurface::squeeze(
            frect(100.0, 50.0, 500.0, 350.0),
            frect(280.0, 700.0, 320.0, 720.0),
            0.5,
            SqueezeLead::Bottom,
        );
        for surface in [bent(), squeeze] {
            let onto = turned();
            let moved = surface.mapped(&onto);
            for (u, v) in [(0.0, 0.0), (1.0, 1.0), (0.3, 0.7), (0.9, 0.05)] {
                let (a, b) = (xy(moved.point(u, v)), xy(onto.map(surface.point(u, v))));
                assert!(
                    (a.0 - b.0).abs() < 1e-7 && (a.1 - b.1).abs() < 1e-7,
                    "{surface:?} at {u} {v}: {a:?} != {b:?}"
                );
            }
            // A part of the moved surface is the moved part.
            let p = part([0.2, 0.9], [-0.1, 0.6]);
            let (a, b) = (
                xy(moved.part(p).point(0.4, 0.4)),
                xy(surface.part(p).mapped(&onto).point(0.4, 0.4)),
            );
            assert!((a.0 - b.0).abs() < 1e-7 && (a.1 - b.1).abs() < 1e-7);
        }
    }

    fn coordinate() -> impl Strategy<Value = f64> {
        -500.0..2500.0f64
    }

    fn rect() -> impl Strategy<Value = Rect<f64, Framebuffer>> {
        (coordinate(), coordinate(), 0.0..900.0f64, 0.0..900.0f64)
            .prop_map(|(x, y, w, h)| frect(x, y, x + w, y + h))
    }

    fn surface() -> impl Strategy<Value = MeshSurface> {
        prop_oneof![
            prop::array::uniform16((coordinate(), coordinate()))
                .prop_map(|points| MeshSurface::Bezier(points.map(|(x, y)| Point::new(x, y)))),
            (rect(), rect(), -0.5..1.5f64, any::<bool>()).prop_map(|(from, to, t, top)| {
                let leads = if top {
                    SqueezeLead::Top
                } else {
                    SqueezeLead::Bottom
                };
                MeshSurface::squeeze(from, to, t, leads)
            }),
        ]
    }

    /// A part of the parameters, up to a fifth past each side.
    fn any_part() -> impl Strategy<Value = MeshPart> {
        (-0.2..0.6f64, 0.0..0.6f64, -0.2..0.6f64, 0.0..0.6f64)
            .prop_map(|(u, du, v, dv)| part([u, u + du], [v, v + dv]))
    }

    /// A turn by any angle (a rotated window), one of the eight transforms of an output, and a
    /// move.
    fn any_map() -> impl Strategy<Value = Affine2<Framebuffer>> {
        let turn = prop_oneof![Just(0.0), -std::f64::consts::PI..std::f64::consts::PI];
        (turn, 0..8usize, coordinate(), coordinate()).prop_map(|(turn, k, x, y)| {
            let (a, b, c, d) = [
                (1.0, 0.0, 0.0, 1.0),
                (0.0, -1.0, 1.0, 0.0),
                (-1.0, 0.0, 0.0, -1.0),
                (0.0, 1.0, -1.0, 0.0),
                (-1.0, 0.0, 0.0, 1.0),
                (0.0, -1.0, -1.0, 0.0),
                (1.0, 0.0, 0.0, -1.0),
                (0.0, 1.0, 1.0, 0.0),
            ][k];
            let (sin, cos) = f64::sin_cos(turn);
            Affine2::from_rows([[cos, -sin, 0.0], [sin, cos, 0.0]])
                .then(&Affine2::from_rows([[a, b, x], [c, d, y]]))
        })
    }

    /// Codex's finding 2 on bent windows: across and down go at their own pace, so a point of
    /// a squeeze is in the box around both of its rectangles, not between their corners.
    #[test]
    fn the_bounds_of_a_turned_squeeze_hold_the_corner_it_swings_through() {
        let quarter = std::f64::consts::FRAC_PI_4;
        let (sin, cos) = quarter.sin_cos();
        let about = Affine2::from_rows([
            [cos, -sin, 300.0 - cos * 300.0 + sin * 150.0],
            [sin, cos, 150.0 - sin * 300.0 - cos * 150.0],
        ]);
        // The point (300, 1600) of the output, in the window's own space.
        let into = about.inverse().unwrap().map(Point::new(300.0, 1600.0));
        let surface = MeshSurface::squeeze(
            frect(250.0, 100.0, 350.0, 200.0),
            frect(into.x(), into.y(), into.x(), into.y()),
            0.25,
            SqueezeLead::Bottom,
        )
        .mapped(&about);
        let seen = surface.point(0.5, 29.0 / 32.0);
        let bounds = surface.bounds().unwrap();
        assert!(bounds.contains_point(seen), "{seen:?} outside {bounds:?}");
    }

    /// A blur reads what the bounds say: early in a squeeze they are the window, not all the
    /// way to where it goes.
    #[test]
    fn the_bounds_of_a_squeeze_that_starts_are_not_those_of_its_whole_way() {
        let (from, to) = (
            frect(0.0, 0.0, 400.0, 300.0),
            frect(180.0, 1000.0, 220.0, 1020.0),
        );
        let bottom = |t| {
            let bounds = MeshSurface::squeeze(from, to, t, SqueezeLead::Bottom)
                .bounds()
                .unwrap();
            bounds.bottom()
        };
        assert!(bottom(0.0) <= 303.0, "{}", bottom(0.0));
        assert!(bottom(0.1) < 400.0, "{}", bottom(0.1));
        assert!(bottom(1.0) >= 1020.0);
    }

    proptest! {
        /// m4-plan G4's L0: the bounds hold every vertex of the grid the surface is drawn on.
        #[test]
        fn the_bounds_hold_every_vertex(
            surface in surface(),
            part in any_part(),
            onto in any_map(),
        ) {
            let surface = surface.part(part).mapped(&onto);
            let bounds = surface.bounds().expect("finite values have bounds");
            for vertex in surface.vertices(MESH_CELLS, MESH_MARGIN_PX) {
                let [x, y] = vertex.at;
                prop_assert!(
                    bounds.left() <= x && x <= bounds.right()
                        && bounds.top() <= y && y <= bounds.bottom(),
                    "{vertex:?} outside {bounds:?}"
                );
            }
        }
    }
}
