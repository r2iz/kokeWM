// SPDX-License-Identifier: GPL-3.0-or-later
//! How kokeWM's camera sees an output's cube (m4-plan E12; 3 の 12): the groups of a row of
//! the output's grid on the faces of a prism (four of them for Wayfire's 4x3 grid: a cube),
//! each face as large as the output, turned about the prism's vertical axis (`spin`), tilted
//! towards or away from the eye (`tilt`) and moved back from it (`back`). Each face is a
//! window plane in perspective: a homography of the output's physical space onto itself
//! (the identity for the face shown at rest), its corners always in front of the eye. A bent
//! face ([`Prism::bent`]) is flat strips, each with a homography of its own.
//!
//! Our own model, from Wayfire's configured values and what its cube shows (推論; no code of
//! Wayfire's): the eye sees the output at a vertical field of view of 45°, and stands at
//! least half again as far from the plane of the face shown at rest as the prism's corners
//! reach past that plane (so that no turn brings a corner nearer than a third of the way to
//! the eye: `w` ≥ 1/3); a face seen square-on is as bright as it is, one seen
//! edge-on [`AMBIENT`] of that (with `light`).
//!
//! Pure.

mod bent;

use std::f64::consts::{PI, TAU};

use koke_geom::{Homography, OutputPhysical, Projective, Rect, Size};

pub(crate) use self::bent::BentFace;

/// The vertical field of view of the eye.
const FIELD_OF_VIEW: f64 = PI / 4.0;
/// How far back an open cube stands beyond its zoom, in half-heights of the output.
pub(crate) const OPEN_BACK: f64 = 1.5;
/// The farthest zoom, in half-heights of the output (the nearest is −[`OPEN_BACK`]).
pub(crate) const MAX_ZOOM: f64 = 10.0;
/// How far the cube tilts up or down.
pub(crate) const MAX_TILT: f64 = PI / 4.0;
/// The brightness of a face seen edge-on, with light.
const AMBIENT: f64 = 0.3;

/// How the cube stands before the eye.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Pose {
    /// The turn about the vertical axis, in radians: positive turns the face shown to the
    /// right (and brings the one left of it in).
    pub(crate) spin: f64,
    /// The tilt about the horizontal axis, in radians (within ±[`MAX_TILT`]): positive
    /// lifts the face shown (its bottom comes towards the eye).
    pub(crate) tilt: f64,
    /// How far back from where the face shown fills the output, in half-heights of the
    /// output (at least 0).
    pub(crate) back: f64,
    /// How far its faces are bent (0 to 1), where the configuration bends them.
    pub(crate) bend: f64,
}

impl Pose {
    /// The face shown filling the output.
    pub(crate) const REST: Self = Self {
        spin: 0.0,
        tilt: 0.0,
        back: 0.0,
        bend: 0.0,
    };

    /// `self` moved `t` of the way (in [0, 1]) to `to`.
    pub(crate) fn towards(&self, to: &Pose, t: f64) -> Pose {
        let lerp = |a: f64, b: f64| a + (b - a) * t;
        Pose {
            spin: lerp(self.spin, to.spin),
            tilt: lerp(self.tilt, to.tilt),
            back: lerp(self.back, to.back),
            bend: lerp(self.bend, to.bend),
        }
    }
}

/// A prism of faces as large as an output, seen by the eye.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Prism {
    faces: usize,
    size: Size<f64, OutputPhysical>,
}

/// A face as the eye sees it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct FaceView {
    /// Which face: the one shown at rest is 0, the next to its right 1, and so on round.
    pub(crate) index: usize,
    /// The map of the output's physical space (the face's contents) onto the output.
    pub(crate) map: Homography<OutputPhysical, OutputPhysical>,
    /// In (0, 1]: what the light leaves of its colors.
    pub(crate) brightness: f64,
}

impl Prism {
    /// The prism of `faces` faces (at least 2) of the output's physical `size`; `None`
    /// otherwise.
    pub(crate) fn new(faces: usize, size: Size<f64, OutputPhysical>) -> Option<Self> {
        (faces >= 2 && !size.is_empty()).then_some(Self { faces, size })
    }

    /// The angle between two faces.
    pub(crate) fn step(&self) -> f64 {
        TAU / self.faces as f64
    }

    /// How far a face lies from the prism's vertical axis.
    fn apothem(&self) -> f64 {
        // Two faces lie back to back on the axis.
        if self.faces == 2 {
            return 0.0;
        }
        self.size.w() / 2.0 / (PI / self.faces as f64).tan()
    }

    /// How far the eye is from the plane of the face shown at rest: at the field of view, or
    /// farther, half again as far as the prism's corners reach past that plane (so that no
    /// turn brings a corner near the eye).
    fn eye(&self) -> f64 {
        let (w, h) = (self.size.w() / 2.0, self.size.h() / 2.0);
        let a = self.apothem();
        let reach = (a * a + w * w + h * h).sqrt() - a;
        (h / (FIELD_OF_VIEW / 2.0).tan()).max(1.5 * reach)
    }

    /// The map of the space of face `index` (the output's physical space) into the eye's,
    /// before the perspective: the prism's middle `back` half-heights behind the plane of
    /// the face shown at rest.
    fn placed(&self, index: usize, pose: &Pose) -> Projective<OutputPhysical, OutputPhysical> {
        let (w, h) = (self.size.w() / 2.0, self.size.h() / 2.0);
        let a = self.apothem();
        let angle = index as f64 * self.step() + pose.spin;
        Projective::translation(-w, -h, a)
            .then(&Projective::rotation_y(angle))
            .then(&Projective::rotation_x(pose.tilt))
            .then(&Projective::translation(
                0.0,
                0.0,
                -a - pose.back.max(0.0) * h,
            ))
    }

    /// The map of the space of face `index`, its plane at 0 and its front above it, onto the
    /// output at `pose`.
    fn seen(&self, index: usize, pose: &Pose) -> Projective<OutputPhysical, OutputPhysical> {
        let (w, h) = (self.size.w() / 2.0, self.size.h() / 2.0);
        self.placed(index, pose)
            .then(&Projective::perspective(self.eye()))
            .then(&Projective::translation(w, h, 0.0))
    }

    /// The map of face `index`'s plane onto the output at `pose`.
    pub(crate) fn map(
        &self,
        index: usize,
        pose: &Pose,
    ) -> Homography<OutputPhysical, OutputPhysical> {
        self.seen(index, pose).plane()
    }

    /// The matrix, by rows, that takes a point `(x, y, 1)` of the output to the direction the
    /// eye sees it in, as the cube has its directions: right and down along the face shown at
    /// rest, and ahead through it. A sky that stands still in them turns and tilts with the
    /// cube.
    pub(crate) fn directions(&self, pose: &Pose) -> Option<[[f64; 3]; 3]> {
        let [x, y, _, w] = self.seen(0, pose).rows();
        let seen: Homography<OutputPhysical, OutputPhysical> =
            Homography::from_rows([x, y, w].map(|row| [row[0], row[1], -row[2]]));
        seen.inverse().map(|directions| directions.rows())
    }

    /// The faces the eye sees at `pose` (none edge-on or from behind), nearest first; all at
    /// full brightness without `light`.
    pub(crate) fn faces(&self, pose: &Pose, light: bool) -> Vec<FaceView> {
        let rect = Rect::from_size(self.size);
        let middle = [self.size.w() / 2.0, self.size.h() / 2.0, 0.0];
        let mut seen: Vec<(f64, FaceView)> = (0..self.faces)
            .filter_map(|index| {
                let facing = self.facing(index, pose, middle, [0.0, 1.0]);
                if facing.is_nan() || facing <= FACING {
                    return None;
                }
                let map = self.map(index, pose);
                map.project(rect).ok().filter(|quad| quad.faces_front())?;
                let face = FaceView {
                    index,
                    map,
                    brightness: lit(facing, light),
                };
                Some((self.in_eye_space(index, pose, middle)[2], face))
            })
            .collect();
        seen.sort_by(|a, b| b.0.total_cmp(&a.0));
        seen.into_iter().map(|(_, face)| face).collect()
    }

    /// The point `at` of the space of face `index` (its plane at 0), in the eye's space.
    fn in_eye_space(&self, index: usize, pose: &Pose, at: [f64; 3]) -> [f64; 3] {
        let [x, y, z, _] = self.placed(index, pose).rows();
        [x, y, z].map(|row| row[0] * at[0] + row[1] * at[1] + row[2] * at[2] + row[3])
    }

    /// The cosine between the way from the point `at` of the space of face `index` to the eye
    /// and the level `normal` of a surface there: right along the face, and out of it.
    fn facing(&self, index: usize, pose: &Pose, at: [f64; 3], normal: [f64; 2]) -> f64 {
        let [x, y, z] = self.in_eye_space(index, pose, at);
        let to_eye = [-x, -y, self.eye() - z];
        let placed = self.placed(index, pose).rows();
        let normal = [0, 1, 2].map(|row| placed[row][0] * normal[0] + placed[row][2] * normal[1]);
        let length = |v: [f64; 3]| v.iter().map(|v| v * v).sum::<f64>().sqrt();
        let along: f64 = normal.iter().zip(&to_eye).map(|(n, v)| n * v).sum();
        along / (length(normal) * length(to_eye))
    }

    /// The face nearest the front at `spin`, and the spin that brings it there (the nearest
    /// such).
    pub(crate) fn nearest(&self, spin: f64) -> (usize, f64) {
        let turns = (-spin / self.step()).round();
        let faces = self.faces as f64;
        let index = turns.rem_euclid(faces) as usize % self.faces;
        (index, -turns * self.step())
    }

    /// The spin nearest `spin` that brings face `index` to the front.
    pub(crate) fn spin_to(&self, index: usize, spin: f64) -> f64 {
        let (nearest, at) = self.nearest(spin);
        // Face `index` is `index - nearest` steps right of the nearest one: a spin that many
        // steps less, or a whole turn either way of it, whichever is nearest.
        let faces = self.faces as i64;
        let ahead = (index as i64 - nearest as i64).rem_euclid(faces);
        [ahead, ahead - faces]
            .into_iter()
            .map(|steps| at - steps as f64 * self.step())
            .min_by(|a, b| (a - spin).abs().total_cmp(&(b - spin).abs()))
            .unwrap_or(at)
    }

    /// The homogeneous `w` of each corner of each face at `pose` (seen or not), for the
    /// checks of the near plane.
    #[cfg(test)]
    fn corner_ws(&self, pose: &Pose) -> Vec<f64> {
        let (w, h) = (self.size.w(), self.size.h());
        (0..self.faces)
            .flat_map(|index| {
                let map = self.map(index, pose);
                [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)]
                    .map(|(x, y)| map.homogeneous(koke_geom::Point::new(x, y))[2])
            })
            .collect()
    }
}

/// The brightness of what stands at the cosine `facing` to the way to the eye, with `light`.
fn lit(facing: f64, light: bool) -> f64 {
    if light {
        AMBIENT + (1.0 - AMBIENT) * facing.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// The least cosine between a face's normal and the way to the eye at which the face is
/// seen: nearer edge-on, it is not drawn.
const FACING: f64 = 1e-6;

#[cfg(test)]
mod tests {
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, TAU};

    use koke_geom::{OutputPhysical, Point, Size};

    use super::{FaceView, MAX_TILT, OPEN_BACK, Pose, Prism};

    fn size(w: f64, h: f64) -> Size<f64, OutputPhysical> {
        Size::new(w, h).expect("a size")
    }

    fn uhd() -> Prism {
        Prism::new(4, size(3840.0, 2160.0)).expect("a cube")
    }

    fn at(face: &FaceView, x: f64, y: f64) -> (f64, f64) {
        let p = face.map.map(Point::new(x, y)).expect("maps");
        (p.x(), p.y())
    }

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
    }

    /// At rest the face shown fills the output exactly (the identity), at full brightness,
    /// and no other face shows (the side faces are edge-on).
    #[test]
    fn at_rest_the_face_shown_is_the_output_itself() {
        let faces = uhd().faces(&Pose::REST, true);
        let [front] = &faces[..] else {
            panic!("one face: {faces:?}");
        };
        assert_eq!(front.index, 0);
        assert!(front.map.is_identity() || close(at(front, 3840.0, 2160.0), (3840.0, 2160.0)));
        for (x, y) in [(0.0, 0.0), (1000.0, 500.0), (3840.0, 2160.0)] {
            assert!(close(at(front, x, y), (x, y)), "({x}, {y})");
        }
        assert!((front.brightness - 1.0).abs() < 1e-12);
    }

    /// Moved back, the face shown shrinks about the output's middle; turned right, the face
    /// left of it (index 3) comes in at the left, behind the face shown (whose left edge it
    /// shares), and the face shown leans away at its right edge; both are darker for their
    /// lean, with light.
    #[test]
    fn a_spin_brings_the_left_face_in_and_turns_the_shown_one_away() {
        let prism = uhd();
        let back = Pose {
            back: OPEN_BACK,
            ..Pose::REST
        };
        let [front] = &prism.faces(&back, true)[..] else {
            panic!("one face");
        };
        let (l, t) = at(front, 0.0, 0.0);
        let (r, b) = at(front, 3840.0, 2160.0);
        assert!(
            l > 0.0 && t > 0.0 && r < 3840.0 && b < 2160.0,
            "{l} {t} {r} {b}"
        );
        assert!(((l + r) / 2.0 - 1920.0).abs() < 1e-6 && ((t + b) / 2.0 - 1080.0).abs() < 1e-6);
        // The left face shows once the turn passes ~0.32 here (its plane passes the eye).
        let turned = Pose { spin: 0.5, ..back };
        let faces = prism.faces(&turned, true);
        let indices: Vec<usize> = faces.iter().map(|f| f.index).collect();
        assert_eq!(indices, [0, 3], "the face shown is nearer");
        let left = &faces[1];
        let shown = &faces[0];
        assert!(at(left, 3840.0, 1080.0).0 <= at(shown, 0.0, 1080.0).0 + 1e-6);
        let near = at(shown, 0.0, 0.0);
        let far = at(shown, 3840.0, 0.0);
        let near_bottom = at(shown, 0.0, 2160.0);
        let far_bottom = at(shown, 3840.0, 2160.0);
        assert!(
            far_bottom.1 - far.1 < near_bottom.1 - near.1,
            "the right edge is farther: shorter"
        );
        assert!(shown.brightness < 1.0 && left.brightness < shown.brightness);
        let dark = prism.faces(&turned, false);
        assert!(dark.iter().all(|f| f.brightness == 1.0), "without light");
    }

    /// A quarter turn left (−π/2) brings face 1 (right of the face shown) square on.
    #[test]
    fn a_quarter_turn_brings_the_next_face_to_the_front() {
        let prism = uhd();
        let pose = Pose {
            spin: -FRAC_PI_2,
            ..Pose::REST
        };
        let faces = prism.faces(&pose, true);
        let [front] = &faces[..] else {
            panic!("one face: {faces:?}");
        };
        assert_eq!(front.index, 1);
        assert!(close(at(front, 1000.0, 500.0), (1000.0, 500.0)));
    }

    /// The face nearest the front, and the spin that brings it there, for spins round and
    /// round either way; the spin that brings a face to the front nearest a spin.
    #[test]
    fn the_nearest_face_and_its_spin() {
        let prism = uhd();
        assert!((prism.step() - FRAC_PI_2).abs() < 1e-12);
        for (spin, face, to) in [
            (0.0, 0, 0.0),
            (0.7, 0, 0.0),
            (0.8, 3, FRAC_PI_2),
            (-0.8, 1, -FRAC_PI_2),
            (-2.5, 2, -2.0 * FRAC_PI_2),
            (2.5, 2, 2.0 * FRAC_PI_2),
            (TAU + 0.1, 0, TAU),
            (-TAU - 1.0, 1, -TAU - FRAC_PI_2),
        ] {
            let (f, s) = prism.nearest(spin);
            assert_eq!(f, face, "{spin}");
            assert!((s - to).abs() < 1e-12, "{spin}: {s}");
        }
        assert!((prism.spin_to(0, 5.0) - TAU).abs() < 1e-12);
        assert!((prism.spin_to(3, 0.2) - FRAC_PI_2).abs() < 1e-12);
        assert!((prism.spin_to(1, 0.2) + FRAC_PI_2).abs() < 1e-12);
    }

    /// m4-plan E12's L0: over every spin, the whole tilt, any distance back (from where the
    /// face shown fills the output to far away) and outputs of many shapes, every corner of
    /// every face stays well in front of the eye (`w` above 0.25), for prisms of 2 to 8
    /// faces.
    #[test]
    fn every_corner_stays_in_front_of_the_eye() {
        let sizes = [
            (3840.0, 2160.0),
            (2560.0, 1440.0),
            (5120.0, 1440.0),
            (1080.0, 1920.0),
            (1024.0, 768.0),
            (8000.0, 1000.0),
            (1.0, 1.0),
        ];
        let mut least = f64::INFINITY;
        for faces in 2..=8 {
            for (w, h) in sizes {
                let prism = Prism::new(faces, size(w, h)).expect("a prism");
                for spin_step in 0..72 {
                    for tilt_step in -4..=4 {
                        for back in [0.0, 0.5, OPEN_BACK, 4.0, 11.5] {
                            let pose = Pose {
                                spin: f64::from(spin_step) * TAU / 72.0,
                                tilt: f64::from(tilt_step) * MAX_TILT / 4.0,
                                back,
                                bend: 0.0,
                            };
                            for w in prism.corner_ws(&pose) {
                                least = least.min(w);
                            }
                        }
                    }
                }
            }
        }
        assert!(least > 0.25, "{least}");
    }

    /// Tilted up, the face shown lifts (its middle goes up) and its bottom edge comes nearer
    /// (wider than its top).
    #[test]
    fn a_tilt_lifts_the_face_shown() {
        let prism = uhd();
        let pose = Pose {
            tilt: FRAC_PI_4 / 2.0,
            back: OPEN_BACK,
            ..Pose::REST
        };
        let faces = prism.faces(&pose, true);
        let front = faces.iter().find(|f| f.index == 0).expect("the face shown");
        let middle = at(front, 1920.0, 1080.0);
        let level = prism.faces(
            &Pose {
                back: OPEN_BACK,
                ..Pose::REST
            },
            true,
        )[0];
        assert!(middle.1 < at(&level, 1920.0, 1080.0).1, "lifted");
        let top = at(front, 3840.0, 0.0).0 - at(front, 0.0, 0.0).0;
        let bottom = at(front, 3840.0, 2160.0).0 - at(front, 0.0, 2160.0).0;
        assert!(bottom > top, "{bottom} > {top}");
    }

    /// The direction that `prism` at `pose` sees output point `(x, y)` in, of length 1.
    fn direction(prism: &Prism, pose: &Pose, x: f64, y: f64) -> [f64; 3] {
        let rows = prism.directions(pose).expect("the eye sees");
        let d = rows.map(|[a, b, c]| a * x + b * y + c);
        let length = d.iter().map(|v| v * v).sum::<f64>().sqrt();
        d.map(|v| v / length)
    }

    fn towards(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-9)
    }

    /// Through the output's middle the eye looks ahead of the cube's own directions, whatever
    /// its distance. What lies behind the cube turns with it, as its far side does: with the
    /// face shown a quarter turn to the right, the eye looks through the left face to the right
    /// one; with it lifted, up from below.
    #[test]
    fn the_directions_turn_and_tilt_with_the_cube() {
        let prism = uhd();
        let middle = |pose: Pose| direction(&prism, &pose, 1920.0, 1080.0);
        for back in [0.0, OPEN_BACK, 6.0] {
            let pose = Pose { back, ..Pose::REST };
            assert!(towards(middle(pose), [0.0, 0.0, 1.0]), "{back}");
        }
        let pose = |spin, tilt| Pose {
            spin,
            tilt,
            back: OPEN_BACK,
            bend: 0.0,
        };
        assert!(towards(middle(pose(FRAC_PI_2, 0.0)), [1.0, 0.0, 0.0]));
        let (s, c) = FRAC_PI_4.sin_cos();
        assert!(towards(middle(pose(0.0, FRAC_PI_4)), [0.0, -s, c]));
        let half_up = (1080.0 / prism.eye()).atan().sin_cos();
        assert!(towards(
            direction(&prism, &Pose::REST, 1920.0, 0.0),
            [0.0, -half_up.0, half_up.1]
        ));
    }

    /// The directions are those of the faces: a point far away in the plane of the face shown
    /// is seen at the output point that shows its direction, however the cube stands.
    #[test]
    fn the_directions_are_where_the_faces_planes_vanish() {
        let far = 1e12;
        for pose in [
            Pose {
                spin: 0.9,
                tilt: 0.3,
                back: OPEN_BACK,
                bend: 0.0,
            },
            Pose {
                spin: -0.7,
                tilt: -MAX_TILT,
                back: 0.4,
                bend: 0.0,
            },
        ] {
            let prism = uhd();
            for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (1.0, 0.2), (-1.0, -0.4)] {
                let map = prism.map(0, &pose);
                let Ok(p) = map.map(Point::new(dx * far, dy * far)) else {
                    continue;
                };
                let length = f64::hypot(dx, dy);
                let seen = direction(&prism, &pose, p.x(), p.y());
                assert!(
                    (seen[0] - dx / length).abs() < 1e-6
                        && (seen[1] - dy / length).abs() < 1e-6
                        && seen[2].abs() < 1e-6,
                    "{seen:?} for ({dx}, {dy})"
                );
            }
        }
    }

    /// No prism of fewer than two faces, nor of an empty output.
    #[test]
    fn a_prism_has_two_faces_or_more() {
        assert!(Prism::new(1, size(100.0, 100.0)).is_none());
        assert!(Prism::new(0, size(100.0, 100.0)).is_none());
        assert!(Prism::new(2, size(0.0, 100.0)).is_none());
        assert!(Prism::new(2, size(100.0, 100.0)).is_some());
    }
}
