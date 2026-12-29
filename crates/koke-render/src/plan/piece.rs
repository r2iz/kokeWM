// SPDX-License-Identifier: GPL-3.0-or-later
//! The quad of a piece ([`Piece`]): any four corners in the units of what it draws, its edges
//! where they are.

use koke_geom::{Framebuffer, Rect};

use super::{Ndc, PlaneQuad};
use crate::ops::Piece;

impl PlaneQuad {
    /// The quad that draws `piece` on `target`, without a margin, and the pixels it may change.
    pub(super) fn of_piece(piece: &Piece, target: &Ndc) -> Option<(Self, Rect<i32, Framebuffer>)> {
        let bounds = piece.bounds()?;
        let seen = piece.part.map(|p| piece.map.homogeneous(p));
        let largest = seen.iter().flatten().fold(0.0_f64, |m, v| m.max(v.abs()));
        // Scaled to fit `f32` by a power of two, which rounds nothing: a corner that two pieces
        // share stays one point.
        let scale = (-largest.log2().ceil()).exp2();
        let mut corners = seen.map(|p| target.clip(p.map(|v| v * scale)));
        let [a, b, c, d] = piece.part;
        let drawn = [a.x(), b.y(), d.x(), c.y()].map(|v| v as f32);
        let off = [a.y() - b.y(), b.x() - d.x(), c.x() - a.x(), d.y() - c.y()];
        for (corner, off) in corners.iter_mut().zip(off) {
            corner[2] = off as f32;
        }
        let quad = Self { corners, drawn };
        let finite = quad.corners.iter().flatten().all(|v| v.is_finite())
            && quad.drawn.iter().all(|v| v.is_finite());
        finite.then_some((quad, bounds))
    }

    /// The drawn quad's corners in the plane's units, as `plane.vert` reads them.
    #[cfg(test)]
    fn local(&self) -> [[f32; 2]; 4] {
        let [l, t, r, b] = self.drawn;
        let [a, b_, c, d] = self.corners.map(|corner| corner[2]);
        [[l, t + a], [r + b_, t], [l + c, b], [r, b + d]]
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Homography, Point, Size};

    use super::*;

    fn target() -> Ndc {
        Ndc::new(Size::new(200, 100).expect("a size"))
    }

    fn seen(corner: [f32; 4]) -> (f32, f32) {
        let [x, y, _, w] = corner;
        ((x / w + 1.0) * 100.0, (y / w + 1.0) * 50.0)
    }

    /// Any four corners go to the shader as they are, each seen where the map takes it; pieces
    /// that share an edge share its two corners to the last bit, though their maps' scales
    /// differ.
    #[test]
    fn pieces_that_share_an_edge_share_its_corners() {
        let p = Point::new;
        let (a, b, c, d) = (p(10.0, 3.0), p(60.0, 8.0), p(12.0, 90.0), p(57.0, 71.0));
        let (e, f) = (p(130.0, 1.0), p(120.0, 95.0));
        let map = |rows| Homography::from_rows(rows);
        let left = Piece {
            part: [a, b, c, d],
            map: map([[0.9, 0.1, 4.0], [0.05, 0.8, 7.0], [0.001, 0.0005, 1.0]]),
        };
        let (quad, bounds) = PlaneQuad::of_piece(&left, &target()).expect("drawn");
        for (local, p) in quad.local().iter().zip(left.part) {
            assert!(
                (f64::from(local[0]) - p.x()).abs() < 1e-4,
                "{local:?} {p:?}"
            );
            assert!(
                (f64::from(local[1]) - p.y()).abs() < 1e-4,
                "{local:?} {p:?}"
            );
        }
        let corners = left.corners().expect("in front");
        for (corner, p) in quad.corners.into_iter().zip(corners) {
            let (x, y) = seen(corner);
            assert!((f64::from(x) - p.x()).abs() < 1e-3 && (f64::from(y) - p.y()).abs() < 1e-3);
            assert!(bounds.to_f64().contains_point(p));
        }

        let right = Piece {
            part: [b, e, d, f],
            map: map([[0.9, 0.1, 4.0], [0.05, 0.8, 7.0], [0.001, 0.0005, 1.0]]
                .map(|row| row.map(|v: f64| v * 1024.0))),
        };
        let (other, _) = PlaneQuad::of_piece(&right, &target()).expect("drawn");
        for (mine, theirs) in [(1, 0), (3, 2)] {
            let (m, t) = (quad.corners[mine], other.corners[theirs]);
            assert_eq!((m[0] / m[3], m[1] / m[3]), (t[0] / t[3], t[1] / t[3]));
        }
    }

    #[test]
    fn a_piece_behind_the_eye_is_not_drawn() {
        let piece = Piece {
            part: [
                Point::new(0.0, 0.0),
                Point::new(10.0, 0.0),
                Point::new(0.0, 10.0),
                Point::new(10.0, 10.0),
            ],
            map: Homography::from_rows([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-0.2, 0.0, 1.0]]),
        };
        assert!(PlaneQuad::of_piece(&piece, &target()).is_none());
    }
}
