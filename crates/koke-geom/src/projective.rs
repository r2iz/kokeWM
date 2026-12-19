// SPDX-License-Identifier: GPL-3.0-or-later
//! Maps between coordinate spaces beyond the eight output transforms: 2D affine maps of a
//! space ([`Affine2`]), homographies of the plane ([`Homography`]) and projective maps of
//! space ([`Projective`]), whose only use is the map of a window plane (`z = 0`) that
//! [`Projective::plane`] gives (m4-plan 3 の 12, 3 の 13). The matrices are glam's inside;
//! no glam type is part of the API.
//!
//! A projected point is only defined in front of the near plane: its homogeneous `w` is
//! above [`MIN_W`] and every value is finite ([`ProjectionError`]). A rectangle projects
//! only if all four corners do and their bounding box and area are finite, and then the
//! outline of its image is the convex quad of the projected corners ([`ProjectedQuad`]).

use std::fmt;
use std::marker::PhantomData;

use glam::{DAffine2, DMat3, DMat4, DQuat, DVec2, DVec3};

use crate::point::Point;
use crate::rect::Rect;
use crate::size::Size;
use crate::space::{Framebuffer, OutputPhysical};
use crate::transform::Transform;

/// The smallest homogeneous `w` of a projected point: a point at `w <= MIN_W` lies on or
/// behind the near plane and does not project.
pub const MIN_W: f64 = 1e-6;

/// The smallest area, in square units of the target space, of a projected rectangle that
/// is drawn; a smaller one is seen edge-on.
pub const MIN_AREA: f64 = 1e-9;

/// Why a point or rectangle does not project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ProjectionError {
    /// A coordinate or matrix entry is NaN or infinite, or the result is: also a projected
    /// rectangle's corners, each finite, too far apart for their bounding box or area to be.
    #[error("a projected value is not finite")]
    NotFinite,
    /// A point lies on or behind the near plane (`w <= MIN_W`).
    #[error("a point lies on or behind the near plane")]
    NearPlane,
    /// The projected rectangle has no area: the plane is seen edge-on.
    #[error("the projected rectangle has no area")]
    EdgeOn,
}

/// A 2D affine map of space `S`: `x' = a x + b y + tx`, `y' = c x + d y + ty`.
pub struct Affine2<S> {
    m: DAffine2,
    space: PhantomData<fn() -> S>,
}

impl<S> Affine2<S> {
    fn of(m: DAffine2) -> Self {
        Self {
            m,
            space: PhantomData,
        }
    }

    /// The identity.
    pub fn identity() -> Self {
        Self::of(DAffine2::IDENTITY)
    }

    /// The map of the rows `[[a, b, tx], [c, d, ty]]`.
    pub fn from_rows(rows: [[f64; 3]; 2]) -> Self {
        let [[a, b, tx], [c, d, ty]] = rows;
        Self::of(DAffine2::from_cols_array(&[a, c, b, d, tx, ty]))
    }

    /// Its rows `[[a, b, tx], [c, d, ty]]`.
    pub fn rows(&self) -> [[f64; 3]; 2] {
        let [a, c, b, d, tx, ty] = self.m.to_cols_array();
        [[a, b, tx], [c, d, ty]]
    }

    /// A translation by `(dx, dy)`.
    pub fn translation(dx: f64, dy: f64) -> Self {
        Self::of(DAffine2::from_translation(DVec2::new(dx, dy)))
    }

    /// A scaling by `sx` and `sy` about the origin.
    pub fn scaling(sx: f64, sy: f64) -> Self {
        Self::of(DAffine2::from_scale(DVec2::new(sx, sy)))
    }

    /// A rotation by `radians` about the origin; positive turns `+x` towards `+y` (clockwise
    /// on a screen whose `y` grows downwards).
    pub fn rotation(radians: f64) -> Self {
        use std::f64::consts::{FRAC_PI_2, PI};
        // Tiny residuals at right angles can move an edge into the preceding pixel.
        if radians.abs() == FRAC_PI_2 {
            let s = radians.signum();
            return Self::from_rows([[0.0, -s, 0.0], [s, 0.0, 0.0]]);
        }
        if radians.abs() == PI {
            return Self::scaling(-1.0, -1.0);
        }
        Self::of(DAffine2::from_angle(radians))
    }

    /// `self`, then `next`.
    pub fn then(&self, next: &Affine2<S>) -> Affine2<S> {
        Self::of(next.m * self.m)
    }

    /// `self` about `center` instead of the origin: the map that leaves `center` where
    /// `self` leaves the origin.
    pub fn about(&self, center: Point<f64, S>) -> Affine2<S> {
        Self::translation(-center.x(), -center.y())
            .then(self)
            .then(&Self::translation(center.x(), center.y()))
    }

    /// The image of `p`.
    pub fn map(&self, p: Point<f64, S>) -> Point<f64, S> {
        let q = self.m.transform_point2(DVec2::new(p.x(), p.y()));
        Point::new(q.x, q.y)
    }

    /// The inverse map; `None` if `self` is singular or not finite.
    pub fn inverse(&self) -> Option<Affine2<S>> {
        let det = self.m.matrix2.determinant();
        if !det.is_finite() || det == 0.0 || !self.m.is_finite() {
            return None;
        }
        Some(Self::of(self.m.inverse())).filter(|m| m.m.is_finite())
    }

    /// Whether `self` is exactly the identity.
    pub fn is_identity(&self) -> bool {
        self.m == DAffine2::IDENTITY
    }

    /// `self` as a homography of `S`.
    pub fn homography(&self) -> Homography<S, S> {
        Homography::of(DMat3::from(self.m))
    }
}

/// A homography of the plane, from space `From` to space `To`: the map of homogeneous
/// points `(x, y, 1)` by a 3×3 matrix, then the division by the third coordinate `w`.
pub struct Homography<From, To> {
    m: DMat3,
    spaces: PhantomData<fn(From) -> To>,
}

impl<From, To> Homography<From, To> {
    fn of(m: DMat3) -> Self {
        Self {
            m,
            spaces: PhantomData,
        }
    }

    /// The homography of the matrix of `rows`.
    pub fn from_rows(rows: [[f64; 3]; 3]) -> Self {
        Self::of(DMat3::from_cols_array_2d(&rows).transpose())
    }

    /// Its matrix, by rows.
    pub fn rows(&self) -> [[f64; 3]; 3] {
        self.m.transpose().to_cols_array_2d()
    }

    /// `self`, then `next`.
    pub fn then<Next>(&self, next: &Homography<To, Next>) -> Homography<From, Next> {
        Homography::of(next.m * self.m)
    }

    /// The homogeneous image `(x, y, w)` of `p`, before the division by `w`.
    pub fn homogeneous(&self, p: Point<f64, From>) -> [f64; 3] {
        (self.m * DVec3::new(p.x(), p.y(), 1.0)).to_array()
    }

    /// The image of `p`: an error if `p` or the image is not finite, or `p` maps on or
    /// behind the near plane.
    pub fn map(&self, p: Point<f64, From>) -> Result<Point<f64, To>, ProjectionError> {
        let [x, y, w] = self.homogeneous(p);
        if ![x, y, w, p.x(), p.y()].iter().all(|v| v.is_finite()) {
            return Err(ProjectionError::NotFinite);
        }
        if w <= MIN_W {
            return Err(ProjectionError::NearPlane);
        }
        let q = Point::new(x / w, y / w);
        if q.x().is_finite() && q.y().is_finite() {
            Ok(q)
        } else {
            Err(ProjectionError::NotFinite)
        }
    }

    /// The derivative of the map at `p`, by rows: `[[dx'/dx, dx'/dy], [dy'/dx, dy'/dy]]`.
    /// Errors as [`Homography::map`] does.
    pub fn jacobian(&self, p: Point<f64, From>) -> Result<[[f64; 2]; 2], ProjectionError> {
        self.map(p)?;
        let r = self.rows();
        let [x, y, w] = self.homogeneous(p);
        let d = |row: usize, col: usize, num: f64| (r[row][col] * w - num * r[2][col]) / (w * w);
        let j = [[d(0, 0, x), d(0, 1, x)], [d(1, 0, y), d(1, 1, y)]];
        if j.iter().flatten().all(|v| v.is_finite()) {
            Ok(j)
        } else {
            Err(ProjectionError::NotFinite)
        }
    }

    /// The inverse homography (the map back, as hit tests use it); `None` if `self` is
    /// singular or not finite. Whether a map inverts does not depend on its translation:
    /// a small scaling about a point far from the origin inverts as one about the origin.
    pub fn inverse(&self) -> Option<Homography<To, From>> {
        if !self.m.is_finite() {
            return None;
        }
        // Each column is scaled to a largest entry of 1 (a change of units in the source,
        // which keeps singularity), so the threshold does not weigh the translation column
        // against the linear part.
        let mut columns = [DVec3::ZERO; 3];
        for (i, c) in columns.iter_mut().enumerate() {
            let col = self.m.col(i);
            let max = col.abs().max_element();
            if max == 0.0 {
                return None;
            }
            *c = col / max;
        }
        let det = DMat3::from_cols(columns[0], columns[1], columns[2]).determinant();
        if !det.is_finite() || det.abs() <= 1e-12 {
            return None;
        }
        Some(Homography::of(self.m.inverse())).filter(|m| m.m.is_finite())
    }

    /// Whether the map is affine: the third row is `(0, 0, w)` with `w != 0`.
    pub fn is_affine(&self) -> bool {
        let [_, _, [g, h, i]] = self.rows();
        g == 0.0 && h == 0.0 && i != 0.0
    }

    /// The image of `r`: its four corners projected. An error if a corner does not project
    /// ([`Homography::map`]), the corners' bounding box or area is not finite
    /// ([`ProjectionError::NotFinite`]: corners too far apart), or the image has no area
    /// ([`ProjectionError::EdgeOn`]).
    pub fn project(&self, r: Rect<f64, From>) -> Result<ProjectedQuad<To>, ProjectionError> {
        let source = [
            (r.left(), r.top()),
            (r.right(), r.top()),
            (r.right(), r.bottom()),
            (r.left(), r.bottom()),
        ];
        let mut corners = [Point::new(0.0, 0.0); 4];
        let mut w = [0.0; 4];
        for (i, (x, y)) in source.into_iter().enumerate() {
            let p = Point::new(x, y);
            corners[i] = self.map(p)?;
            w[i] = self.homogeneous(p)[2];
        }
        let xs = corners.map(|p| p.x());
        let ys = corners.map(|p| p.y());
        let min = |v: [f64; 4]| v.into_iter().fold(f64::INFINITY, f64::min);
        let max = |v: [f64; 4]| v.into_iter().fold(f64::NEG_INFINITY, f64::max);
        let bounds = Rect::from_edges(min(xs), min(ys), max(xs), max(ys))
            .map_err(|_| ProjectionError::NotFinite)?;
        let quad = ProjectedQuad { corners, w, bounds };
        let area = quad.signed_area();
        if !area.is_finite() {
            return Err(ProjectionError::NotFinite);
        }
        if area.abs() <= MIN_AREA {
            return Err(ProjectionError::EdgeOn);
        }
        Ok(quad)
    }

    /// The same matrix between other spaces: for a map whose spaces the caller relabels,
    /// such as the effect map of a window conjugated into the framebuffer.
    pub fn relabel<A, B>(&self) -> Homography<A, B> {
        Homography::of(self.m)
    }
}

impl<S> Homography<S, S> {
    /// The identity.
    pub fn identity() -> Self {
        Self::of(DMat3::IDENTITY)
    }

    /// Whether `self` is exactly the identity.
    pub fn is_identity(&self) -> bool {
        self.m == DMat3::IDENTITY
    }
}

/// The corners of a projected rectangle, each in front of the near plane: the images of
/// its top-left, top-right, bottom-right and bottom-left corners, and their homogeneous
/// `w` (what a perspective-correct interpolation divides by); their bounding box and area
/// are finite.
pub struct ProjectedQuad<S> {
    corners: [Point<f64, S>; 4],
    w: [f64; 4],
    bounds: Rect<f64, S>,
}

impl<S> ProjectedQuad<S> {
    /// The corners: top-left, top-right, bottom-right, bottom-left of the source.
    pub fn corners(&self) -> [Point<f64, S>; 4] {
        self.corners
    }

    /// The homogeneous `w` of each corner, in the order of [`ProjectedQuad::corners`].
    pub fn w(&self) -> [f64; 4] {
        self.w
    }

    /// The signed (shoelace) area of the corners in their order. Positive while the
    /// quad keeps the source's orientation (it faces front), negative once it is mirrored
    /// (it shows its back).
    pub fn signed_area(&self) -> f64 {
        let c = self.corners;
        (0..4)
            .map(|i| {
                let (a, b) = (c[i], c[(i + 1) % 4]);
                a.x() * b.y() - b.x() * a.y()
            })
            .sum::<f64>()
            / 2.0
    }

    /// Whether the quad faces front ([`ProjectedQuad::signed_area`] is positive).
    pub fn faces_front(&self) -> bool {
        self.signed_area() > 0.0
    }

    /// The bounding box of the corners. With every corner in front of the near plane, the
    /// image of the rectangle is the convex quad of the corners, inside this box.
    pub fn bounds(&self) -> Rect<f64, S> {
        self.bounds
    }
}

/// A finite spatial orientation, initially aligned with the coordinate axes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Orientation(DQuat);

// Only finite unit quaternions are stored.
impl Eq for Orientation {}

impl Orientation {
    /// Rotate about a fixed axis whose vector length gives the angle in radians.
    /// Zero and non-finite rotations leave the orientation unchanged.
    pub fn rotated(self, x: f64, y: f64, z: f64) -> Self {
        let axis = DVec3::new(x, y, z);
        let angle = axis.length();
        if !angle.is_finite() || angle == 0.0 {
            return self;
        }
        let q = (DQuat::from_axis_angle(axis / angle, angle) * self.0).normalize();
        // Whole turns can accumulate rounding error and both signs represent identity.
        if q.xyz().length_squared() < 1e-24 {
            Self::default()
        } else {
            Self(q)
        }
    }

    /// The rotation about the origin, before any translation or perspective.
    pub fn rotation<S>(self) -> Projective<S, S> {
        Projective::of(DMat4::from_quat(self.0))
    }
}

/// A projective map of space, from space `From` to space `To`: the map of homogeneous
/// points `(x, y, z, 1)` by a 4×4 matrix. kokeWM draws only planes with it: the window
/// plane `z = 0` ([`Projective::plane`]), whose image the output shows as `(x, y)` with the
/// depth dropped.
pub struct Projective<From, To> {
    m: DMat4,
    spaces: PhantomData<fn(From) -> To>,
}

impl<From, To> Projective<From, To> {
    fn of(m: DMat4) -> Self {
        Self {
            m,
            spaces: PhantomData,
        }
    }

    /// The map of the matrix of `rows`.
    pub fn from_rows(rows: [[f64; 4]; 4]) -> Self {
        Self::of(DMat4::from_cols_array_2d(&rows).transpose())
    }

    /// Its matrix, by rows.
    pub fn rows(&self) -> [[f64; 4]; 4] {
        self.m.transpose().to_cols_array_2d()
    }

    /// `self`, then `next`.
    pub fn then<Next>(&self, next: &Projective<To, Next>) -> Projective<From, Next> {
        Projective::of(next.m * self.m)
    }

    /// The map of the plane `z = 0`: `(x, y)` to the image's `(x, y)`, its depth dropped.
    pub fn plane(&self) -> Homography<From, To> {
        let r = self.rows();
        let pick = |row: usize| [r[row][0], r[row][1], r[row][3]];
        Homography::from_rows([pick(0), pick(1), pick(3)])
    }
}

impl<S> Projective<S, S> {
    /// The identity.
    pub fn identity() -> Self {
        Self::of(DMat4::IDENTITY)
    }

    /// A translation by `(x, y, z)`.
    pub fn translation(x: f64, y: f64, z: f64) -> Self {
        Self::of(DMat4::from_translation(glam::DVec3::new(x, y, z)))
    }

    /// A scaling by `(x, y, z)` about the origin.
    pub fn scaling(x: f64, y: f64, z: f64) -> Self {
        Self::of(DMat4::from_scale(glam::DVec3::new(x, y, z)))
    }

    /// A rotation by `radians` about the `x` axis.
    pub fn rotation_x(radians: f64) -> Self {
        Self::of(DMat4::from_rotation_x(radians))
    }

    /// A rotation by `radians` about the `y` axis.
    pub fn rotation_y(radians: f64) -> Self {
        Self::of(DMat4::from_rotation_y(radians))
    }

    /// A rotation by `radians` about the `z` axis (in the plane, as [`Affine2::rotation`]).
    pub fn rotation_z(radians: f64) -> Self {
        Self::of(DMat4::from_rotation_z(radians))
    }

    /// The perspective of an eye at `(0, 0, distance)` looking towards `-z`, onto the plane
    /// `z = 0`: a point at depth `z` is scaled by `distance / (distance - z)` about the
    /// origin (`w = 1 - z / distance`). Points at `z >= distance` are on or behind the eye.
    pub fn perspective(distance: f64) -> Self {
        Self::from_rows([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, -1.0 / distance, 1.0],
        ])
    }
}

impl Transform {
    /// The map of output-physical points onto the framebuffer of an output whose physical
    /// size (after the transform) is `physical`: the point map of
    /// [`Transform::inverse_transform_rect_in`].
    pub fn physical_to_framebuffer(
        self,
        physical: Size<f64, OutputPhysical>,
    ) -> Homography<OutputPhysical, Framebuffer> {
        let (aw, ah) = (physical.w(), physical.h());
        // Rows of (x', y') in terms of (x, y, 1), as `map_rect` moves a point.
        let rows = match self.invert() {
            Transform::Normal => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            Transform::_90 => [[0.0, -1.0, ah], [1.0, 0.0, 0.0]],
            Transform::_180 => [[-1.0, 0.0, aw], [0.0, -1.0, ah]],
            Transform::_270 => [[0.0, 1.0, 0.0], [-1.0, 0.0, aw]],
            Transform::Flipped => [[-1.0, 0.0, aw], [0.0, 1.0, 0.0]],
            Transform::Flipped90 => [[0.0, -1.0, ah], [-1.0, 0.0, aw]],
            Transform::Flipped180 => [[1.0, 0.0, 0.0], [0.0, -1.0, ah]],
            Transform::Flipped270 => [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
        };
        Homography::from_rows([rows[0], rows[1], [0.0, 0.0, 1.0]])
    }
}

macro_rules! copy_and_debug {
    ($ty:ident < $($p:ident),+ >, $field:ident) => {
        impl<$($p),+> Clone for $ty<$($p),+> {
            fn clone(&self) -> Self {
                *self
            }
        }

        impl<$($p),+> Copy for $ty<$($p),+> {}

        impl<$($p),+> PartialEq for $ty<$($p),+> {
            fn eq(&self, other: &Self) -> bool {
                self.$field == other.$field
            }
        }

        impl<$($p),+> fmt::Debug for $ty<$($p),+> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($ty))
                    .field("rows", &self.rows())
                    .finish()
            }
        }
    };
}

copy_and_debug!(Affine2<S>, m);
copy_and_debug!(Homography<From, To>, m);
copy_and_debug!(Projective<From, To>, m);

impl<S> Clone for ProjectedQuad<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for ProjectedQuad<S> {}

impl<S> PartialEq for ProjectedQuad<S> {
    fn eq(&self, other: &Self) -> bool {
        self.corners == other.corners && self.w == other.w
    }
}

impl<S> fmt::Debug for ProjectedQuad<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProjectedQuad")
            .field("corners", &self.corners)
            .field("w", &self.w)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_PI_6;

    use proptest::prelude::*;

    use super::*;
    use crate::space::{Framebuffer, OutputPhysical};

    type P = OutputPhysical;

    fn pt(x: f64, y: f64) -> Point<f64, P> {
        Point::new(x, y)
    }

    fn rect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, P> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    fn close(a: Point<f64, impl Sized>, b: (f64, f64)) -> bool {
        (a.x() - b.0).abs() < 1e-9 && (a.y() - b.1).abs() < 1e-9
    }

    #[test]
    fn affine_maps_compose_in_order_and_about_a_center() {
        let scale = Affine2::<P>::scaling(2.0, 3.0);
        let shift = Affine2::<P>::translation(10.0, 20.0);
        assert!(close(scale.then(&shift).map(pt(1.0, 1.0)), (12.0, 23.0)));
        assert!(close(shift.then(&scale).map(pt(1.0, 1.0)), (22.0, 63.0)));
        let zoom = Affine2::<P>::scaling(0.5, 0.5).about(pt(100.0, 50.0));
        assert!(close(zoom.map(pt(100.0, 50.0)), (100.0, 50.0)));
        assert!(close(zoom.map(pt(120.0, 50.0)), (110.0, 50.0)));
        let quarter = Affine2::<P>::rotation(std::f64::consts::FRAC_PI_2);
        assert!(
            close(quarter.map(pt(1.0, 0.0)), (0.0, 1.0)),
            "+x turns to +y"
        );
        assert_eq!(
            Affine2::<P>::from_rows([[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]).rows(),
            [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]
        );
        assert!(Affine2::<P>::identity().is_identity());
    }

    #[test]
    fn quarter_turns_preserve_exact_pixel_edges() {
        use std::f64::consts::{FRAC_PI_2, PI};
        for (angle, edge) in [
            (FRAC_PI_2, pt(0.0, 100.0)),
            (-FRAC_PI_2, pt(0.0, -100.0)),
            (PI, pt(-100.0, 0.0)),
        ] {
            let turn = Affine2::rotation(angle);
            assert_eq!(turn.map(pt(100.0, 0.0)), edge);
            assert_eq!(turn.inverse().unwrap().map(edge), pt(100.0, 0.0));
        }
    }

    #[test]
    fn affine_inverse_round_trips_and_refuses_singular_maps() {
        let m = Affine2::<P>::rotation(0.3)
            .then(&Affine2::scaling(2.0, 0.5))
            .then(&Affine2::translation(-7.0, 3.0));
        let back = m.inverse().unwrap();
        assert!(close(back.map(m.map(pt(13.0, -4.0))), (13.0, -4.0)));
        assert_eq!(Affine2::<P>::scaling(0.0, 1.0).inverse(), None);
        assert_eq!(Affine2::<P>::scaling(f64::NAN, 1.0).inverse(), None);
        let h = m.homography();
        assert!(h.is_affine());
        assert!(close(h.map(pt(13.0, -4.0)).unwrap(), {
            let q = m.map(pt(13.0, -4.0));
            (q.x(), q.y())
        }));
    }

    /// The window plane of switcher's corner: a 400x300 plane turned 30° about its vertical
    /// center line, seen from 1000 units away.
    fn tilted(radians: f64) -> Homography<P, P> {
        Projective::<P, P>::translation(-200.0, -150.0, 0.0)
            .then(&Projective::rotation_y(radians))
            .then(&Projective::perspective(1000.0))
            .then(&Projective::translation(200.0, 150.0, 0.0))
            .plane()
    }

    #[test]
    fn a_plane_turned_about_y_projects_its_near_edge_larger() {
        let quad = tilted(FRAC_PI_6)
            .project(rect(0.0, 0.0, 400.0, 300.0))
            .unwrap();
        let [tl, tr, br, bl] = quad.corners();
        let left = bl.y() - tl.y();
        let right = br.y() - tr.y();
        // A positive turn about y brings the left edge (x < 0 about the center) nearer.
        assert!(left > 300.0 && right < 300.0, "{left} {right}");
        assert!(quad.faces_front());
        assert!(quad.w().iter().all(|&w| w > MIN_W));
        let b = quad.bounds();
        for c in quad.corners() {
            assert!(b.left() <= c.x() && c.x() <= b.right());
            assert!(b.top() <= c.y() && c.y() <= b.bottom());
        }
        // The center line stays where it was.
        let h = tilted(FRAC_PI_6);
        assert!(close(h.map(pt(200.0, 150.0)).unwrap(), (200.0, 150.0)));
    }

    #[test]
    fn a_plane_turned_past_90_degrees_shows_its_back() {
        let quad = tilted(2.0 * std::f64::consts::FRAC_PI_3)
            .project(rect(0.0, 0.0, 400.0, 300.0))
            .unwrap();
        assert!(!quad.faces_front());
        assert!(quad.signed_area() < 0.0);
        let mirrored = Affine2::<P>::scaling(-1.0, 1.0).homography();
        assert!(
            !mirrored
                .project(rect(0.0, 0.0, 4.0, 3.0))
                .unwrap()
                .faces_front()
        );
    }

    #[test]
    fn a_plane_seen_edge_on_does_not_project() {
        assert_eq!(
            tilted(std::f64::consts::FRAC_PI_2).project(rect(0.0, 0.0, 400.0, 300.0)),
            Err(ProjectionError::EdgeOn)
        );
        assert_eq!(
            Affine2::<P>::scaling(1.0, 0.0)
                .homography()
                .project(rect(0.0, 0.0, 4.0, 3.0)),
            Err(ProjectionError::EdgeOn)
        );
    }

    #[test]
    fn corners_past_the_near_plane_do_not_project() {
        // The eye 100 units away: turning a 400-wide plane by 60° brings its far edge
        // behind it.
        let h = Projective::<P, P>::translation(-200.0, -150.0, 0.0)
            .then(&Projective::rotation_y(-std::f64::consts::FRAC_PI_3))
            .then(&Projective::perspective(100.0))
            .plane();
        assert_eq!(
            h.project(rect(0.0, 0.0, 400.0, 300.0)),
            Err(ProjectionError::NearPlane)
        );
        // Exactly on the plane of the eye.
        let on_eye =
            Homography::<P, P>::from_rows([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-0.01, 0.0, 1.0]]);
        assert_eq!(on_eye.map(pt(100.0, 0.0)), Err(ProjectionError::NearPlane));
        assert!(on_eye.map(pt(99.0, 0.0)).is_ok());
    }

    #[test]
    fn non_finite_matrices_and_points_do_not_project() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let h =
                Homography::<P, P>::from_rows([[1.0, 0.0, bad], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
            assert_eq!(h.map(pt(0.0, 0.0)), Err(ProjectionError::NotFinite));
            assert_eq!(h.inverse(), None);
            assert_eq!(
                Homography::<P, P>::identity().map(pt(bad, 0.0)),
                Err(ProjectionError::NotFinite)
            );
            assert!(
                Homography::<P, P>::identity()
                    .jacobian(pt(0.0, bad))
                    .is_err()
            );
        }
        let huge = Affine2::<P>::scaling(1e300, 1e300).homography();
        assert_eq!(huge.map(pt(1e300, 0.0)), Err(ProjectionError::NotFinite));
    }

    /// F3-1 of the m8 R2 review: every corner finite, but the top corners ±1e308 apart (their
    /// `w` just in front of the near plane), so that neither the bounds' width nor the area is
    /// a finite number. The rectangle does not project, rather than giving a quad whose bounds
    /// cannot be made.
    #[test]
    fn corners_too_far_apart_for_their_bounds_do_not_project() {
        let h =
            Homography::<P, P>::from_rows([[2e299, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.0, 2e-6]]);
        let r = rect(-1000.0, 0.0, 1000.0, 100.0);
        assert!(h.map(pt(-1000.0, 0.0)).is_ok() && h.map(pt(1000.0, 0.0)).is_ok());
        assert_eq!(h.project(r), Err(ProjectionError::NotFinite));
    }

    /// W7C-R3-11: corners whose bounding box is finite but whose area is not: [0, 2]² scaled
    /// by 1e154 (an area of +inf), and moved by 1e155 too (+inf less +inf: NaN). Neither
    /// projects.
    #[test]
    fn corners_whose_area_is_not_finite_do_not_project() {
        let r = rect(0.0, 0.0, 2.0, 2.0);
        for (by, what) in [(0.0, "an infinite area"), (1e155, "a NaN area")] {
            let h = Homography::<P, P>::from_rows([
                [1e154, 0.0, by],
                [0.0, 1e154, by],
                [0.0, 0.0, 1.0],
            ]);
            assert_eq!(h.project(r), Err(ProjectionError::NotFinite), "{what}");
        }
    }

    #[test]
    fn singular_homographies_have_no_inverse() {
        let flat =
            Homography::<P, P>::from_rows([[1.0, 2.0, 3.0], [2.0, 4.0, 6.0], [0.0, 0.0, 1.0]]);
        assert_eq!(flat.inverse(), None);
        // Edge-on, the plane maps onto a line.
        assert_eq!(tilted(std::f64::consts::FRAC_PI_2).inverse(), None);
        assert!(tilted(FRAC_PI_6).inverse().is_some());
    }

    /// Whether a map inverts must not depend on where it sits on the screen: a minimize
    /// or zoom-out about a point far from the origin has large translation entries.
    #[test]
    fn a_small_scaling_far_from_the_origin_has_an_inverse() {
        for center in [
            (0.0, 0.0),
            (1000.0, 1000.0),
            (3600.0, 1000.0),
            (7000.0, 4000.0),
        ] {
            let shrink = Affine2::<P>::scaling(0.1, 0.1).about(pt(center.0, center.1));
            let h = shrink.homography();
            let back = h.inverse().unwrap_or_else(|| panic!("about {center:?}"));
            let p = pt(center.0 - 100.0, center.1 - 50.0);
            let q = h.map(p).unwrap();
            assert!(close(back.map(q).unwrap(), (p.x(), p.y())), "{center:?}");
            assert!(close(shrink.inverse().unwrap().map(q), (p.x(), p.y())));
        }
        let h = Affine2::<P>::scaling(0.1, 0.1)
            .about(pt(3600.0, 1000.0))
            .homography();
        assert!(close(
            h.inverse().unwrap().map(pt(3500.0, 950.0)).unwrap(),
            (2600.0, 500.0)
        ));
    }

    #[test]
    fn the_jacobian_matches_finite_differences() {
        let h = tilted(FRAC_PI_6);
        let p = pt(310.0, 40.0);
        let j = h.jacobian(p).unwrap();
        let e = 1e-4;
        let at = |x: f64, y: f64| h.map(pt(x, y)).unwrap();
        for (col, (dx, dy)) in [(e, 0.0), (0.0, e)].into_iter().enumerate() {
            let (a, b) = (at(p.x() + dx, p.y() + dy), at(p.x() - dx, p.y() - dy));
            let num = [(a.x() - b.x()) / (2.0 * e), (a.y() - b.y()) / (2.0 * e)];
            assert!((j[0][col] - num[0]).abs() < 1e-6, "{j:?} {num:?}");
            assert!((j[1][col] - num[1]).abs() < 1e-6, "{j:?} {num:?}");
        }
        let id = Homography::<P, P>::identity().jacobian(p).unwrap();
        assert_eq!(id, [[1.0, 0.0], [0.0, 1.0]]);
    }

    #[test]
    fn non_uniform_scales_and_rotations_compose_into_one_homography() {
        let a = Affine2::<P>::scaling(3.0, 0.25)
            .then(&Affine2::rotation(0.7))
            .then(&Affine2::translation(5.0, -2.0));
        let h = a.homography().then(&tilted(0.4));
        for p in [pt(0.0, 0.0), pt(17.0, -3.0), pt(-40.0, 120.0)] {
            let direct = tilted(0.4).map(a.map(p)).unwrap();
            let composed = h.map(p).unwrap();
            assert!(close(composed, (direct.x(), direct.y())));
        }
    }

    #[test]
    fn the_plane_of_a_projective_map_drops_depth() {
        let m = Projective::<P, P>::from_rows([
            [1.0, 2.0, 3.0, 4.0],
            [5.0, 6.0, 7.0, 8.0],
            [9.0, 10.0, 11.0, 12.0],
            [13.0, 14.0, 15.0, 16.0],
        ]);
        assert_eq!(
            m.plane().rows(),
            [[1.0, 2.0, 4.0], [5.0, 6.0, 8.0], [13.0, 14.0, 16.0]]
        );
        assert_eq!(m.rows()[2], [9.0, 10.0, 11.0, 12.0]);
        assert!(Projective::<P, P>::identity().plane().is_identity());
        assert!(close(
            Projective::<P, P>::scaling(2.0, 3.0, 4.0)
                .then(&Projective::rotation_z(std::f64::consts::FRAC_PI_2))
                .plane()
                .map(pt(1.0, 1.0))
                .unwrap(),
            (-3.0, 2.0)
        ));
        assert!(close(
            Projective::<P, P>::rotation_x(0.0)
                .plane()
                .map(pt(2.0, 3.0))
                .unwrap(),
            (2.0, 3.0)
        ));
    }

    #[test]
    fn the_output_transform_maps_points_like_rectangles() {
        let physical_size = Size::<i32, P>::new(40, 30).unwrap();
        let r = Rect::<i32, P>::from_edges(3, 5, 11, 9).unwrap();
        for t in Transform::ALL {
            let expected = t.inverse_transform_rect_in(r, physical_size).unwrap();
            let h = t.physical_to_framebuffer(
                Size::new(f64::from(physical_size.w()), f64::from(physical_size.h())).unwrap(),
            );
            let quad: ProjectedQuad<Framebuffer> = h.project(r.to_f64()).unwrap();
            let b = quad.bounds();
            assert_eq!(
                (b.left(), b.top(), b.right(), b.bottom()),
                (
                    f64::from(expected.left()),
                    f64::from(expected.top()),
                    f64::from(expected.right()),
                    f64::from(expected.bottom())
                ),
                "{t:?}"
            );
            let flipped = matches!(
                t,
                Transform::Flipped
                    | Transform::Flipped90
                    | Transform::Flipped180
                    | Transform::Flipped270
            );
            assert_eq!(quad.faces_front(), !flipped, "{t:?}");
        }
    }

    proptest! {
        #[test]
        fn inverse_hit_tests_round_trip(
            angle in -1.2f64..1.2,
            tilt in -1.0f64..1.0,
            sx in 0.1f64..4.0,
            sy in 0.1f64..4.0,
            tx in -500.0f64..500.0,
            ty in -500.0f64..500.0,
            x in 0.0f64..400.0,
            y in 0.0f64..300.0,
        ) {
            let h = Affine2::<P>::scaling(sx, sy)
                .then(&Affine2::rotation(angle))
                .then(&Affine2::translation(tx, ty))
                .homography()
                .then(&tilted(tilt));
            let p = pt(x, y);
            if let Ok(q) = h.map(p) {
                let back = h.inverse().unwrap().map(q).unwrap();
                prop_assert!((back.x() - x).abs() < 1e-6 && (back.y() - y).abs() < 1e-6);
            }
        }
    }
}
