// SPDX-License-Identifier: GPL-3.0-or-later
//! The prism's faces bent ([`Deform`]; ADR-027 decision 4): each stands on the left and the
//! right edge of its flat face, and what lies between bends with [`Pose::bend`], from the flat
//! face at 0.
//!
//! | | The bent face's points, `u` from −1 to 1 across it |
//! |---|---|
//! | cylinder | the arc through the flat face's edges about the prism's axis: every face together is one tube |
//! | star | a parabola inward, [`STAR_DEPTH`] of the way to the axis at its middle (no deeper than that of its half width): the prism's edges are ridges |
//!
//! Neither reaches out of the cylinder through the prism's edges, so every point stays in front
//! of the eye as those do. Where the eye comes near that cylinder (a cube of many faces tilted
//! far), the arc bends less, so that the eye stays outside and sees its front.
//!
//! Each face stays between the planes through the axis and its own two edges: a plane through
//! the axis lies between any two faces, and the one on the eye's side of it is drawn over the
//! other, whatever their forms.
//!
//! Pure.

use super::{Pose, Prism, lit};
use crate::config::Deform;
use crate::elements::fold::{Fold, FoldLine};

/// How deep a star's faces are at their middle.
const STAR_DEPTH: f64 = 0.4;
/// How far a strip may lie from the face it stands for, in the face's pixels.
const SAGITTA_PX: f64 = 0.5;
/// The most strips of a face.
const MAX_STRIPS: f64 = 96.0;
/// How much of the eye's level way to the flat face's plane the middle of its arc takes at
/// most.
const ROOM: f64 = 2.0 / 3.0;

/// A bent face as the eye sees it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BentFace {
    /// Which face, as [`FaceView::index`](super::FaceView).
    pub(crate) index: usize,
    pub(crate) fold: Fold,
    /// The brightness of the flat face, if that is seen.
    pub(crate) flat: Option<f64>,
}

/// How the faces of a prism are bent.
#[derive(Copy, Clone, Debug)]
struct Sheet {
    form: Form,
    /// Half as wide as a face.
    half: f64,
    /// How far it is bent, in (0, 1].
    bend: f64,
}

#[derive(Copy, Clone, Debug)]
enum Form {
    Arc {
        radius: f64,
        /// Half the angle of the arc.
        reach: f64,
        apothem: f64,
    },
    Parabola {
        depth: f64,
    },
}

/// Across a face from its middle, and out of its plane.
type Across = [f64; 2];

impl Sheet {
    /// `None` if `deform` leaves the faces of `prism` flat.
    fn new(prism: &Prism, deform: Deform, bend: f64) -> Option<Self> {
        let (half, apothem) = (prism.size.w() / 2.0, prism.apothem());
        let form = match deform {
            Deform::None => return None,
            Deform::Cylinder => Form::Arc {
                radius: apothem.hypot(half),
                reach: half.atan2(apothem),
                apothem,
            },
            Deform::Star => Form::Parabola {
                depth: STAR_DEPTH * apothem.min(half),
            },
        };
        let flat = matches!(form, Form::Parabola { depth } if depth <= 0.0);
        let bend = bend.min(1.0);
        (bend > 0.0 && !flat).then_some(Self { form, half, bend })
    }

    /// Where its point `u` is, and which way it goes there.
    fn at(&self, u: f64) -> (Across, Across) {
        let (point, way) = match self.form {
            Form::Arc {
                radius,
                reach,
                apothem,
            } => {
                let (sin, cos) = (reach * u).sin_cos();
                (
                    [radius * sin, radius * cos - apothem],
                    [radius * reach * cos, -radius * reach * sin],
                )
            }
            Form::Parabola { depth } => (
                [self.half * u, -depth * (1.0 - u * u)],
                [self.half, 2.0 * depth * u],
            ),
        };
        let bent =
            |flat: Across, form: Across| [0, 1].map(|i| flat[i] + (form[i] - flat[i]) * self.bend);
        (
            bent([self.half * u, 0.0], point),
            bent([self.half, 0.0], way),
        )
    }

    /// How many flat strips stand for it.
    fn strips(&self) -> usize {
        // A curve lies at most an eighth of its second derivative times a step's square from
        // the chord of the step; a step is two over the count.
        let curves = match self.form {
            Form::Arc { radius, reach, .. } => radius * reach * reach,
            Form::Parabola { depth } => 2.0 * depth,
        };
        let count = (curves * self.bend / (2.0 * SAGITTA_PX)).sqrt().ceil();
        count.clamp(1.0, MAX_STRIPS) as usize
    }
}

impl Prism {
    /// The faces that the eye sees at `pose`, bent as `deform` has them, nearest first; all as
    /// bright without `light`. `None` if they are flat ([`Prism::faces`]).
    pub(crate) fn bent(&self, pose: &Pose, deform: Deform, light: bool) -> Option<Vec<BentFace>> {
        let sheet = Sheet::new(self, deform, self.room(pose, deform).min(pose.bend))?;
        let flat = self.faces(pose, light);
        let mut bent = (0..self.faces)
            .map(|index| {
                Some(BentFace {
                    index,
                    fold: self.fold(index, pose, &sheet, light)?,
                    flat: (flat.iter().find(|face| face.index == index))
                        .map(|face| face.brightness),
                })
            })
            .collect::<Option<Vec<BentFace>>>()?;
        bent.retain(|face| face.fold.is_seen());
        let ahead = |face: &BentFace| self.placed(face.index, pose).rows()[2][2];
        bent.sort_by(|a, b| ahead(b).total_cmp(&ahead(a)));
        Some(bent)
    }

    /// How far `deform` may bend the faces at `pose` for the eye to see their fronts.
    fn room(&self, pose: &Pose, deform: Deform) -> f64 {
        if deform != Deform::Cylinder {
            return 1.0;
        }
        let (half, apothem) = (self.size.w() / 2.0, self.apothem());
        let back = pose.back.max(0.0) * self.size.h() / 2.0;
        let from_axis = (self.eye() + apothem + back) * pose.tilt.cos();
        (ROOM * (from_axis - apothem) / (apothem.hypot(half) - apothem)).max(0.0)
    }

    /// Where the eye sees the top of face `index` at `at`, homogeneous.
    fn top(&self, index: usize, pose: &Pose, at: Across) -> [f64; 3] {
        let [x, y, _, w] = self.seen(index, pose).rows();
        [x, y, w].map(|row| row[0] * at[0] + row[2] * at[1] + row[3])
    }

    /// Face `index` bent as `sheet`.
    fn fold(&self, index: usize, pose: &Pose, sheet: &Sheet, light: bool) -> Option<Fold> {
        let middle = self.size.h() / 2.0;
        let flat = lit(
            self.facing(index, pose, [sheet.half, middle, 0.0], [0.0, 1.0]),
            light,
        );
        let strips = sheet.strips();
        let lines = (0..=strips)
            .map(|i| {
                let u = 2.0 * i as f64 / strips as f64 - 1.0;
                let ([across, out], [along, away]) = sheet.at(u);
                let at = [across + sheet.half, middle, out];
                let bent = lit(self.facing(index, pose, at, [-away, along]), light);
                FoldLine {
                    x: sheet.half * (u + 1.0),
                    top: self.top(index, pose, [across + sheet.half, out]),
                    light: flat + (bent - flat) * sheet.bend,
                }
            })
            .collect();
        let [x, y, _, w] = self.seen(index, pose).rows();
        Fold::new(lines, [x, y, w].map(|row| row[1]), self.size.h())
    }
}

#[cfg(test)]
mod tests;
