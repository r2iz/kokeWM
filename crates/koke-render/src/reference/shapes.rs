// SPDX-License-Identifier: GPL-3.0-or-later
//! The CPU model of the shapes and edge coverage of the plane and SDF operations, in f64:
//! what `plane.frag`, `crossfade.frag` and `sdf.frag` compute in f32.
//!
//! - A rounded rectangle's signed distance is negative inside; its gradient is the unit
//!   direction away from the nearest edge or corner.
//! - A pixel is covered by `clamp(0.5 − d / s, 0, 1)`, where `d` is the signed distance at
//!   its center in the shape's units and `s` how many shape units a screen pixel spans
//!   across the edge there (the length of the gradient taken in screen pixels): half a
//!   pixel inside is covered, half a pixel outside is not.
//! - A shadow is the shape's indicator blurred by a Gaussian of `sigma`: the square
//!   rectangle's exactly (the product of two erf differences), less what each rounded
//!   corner cuts off, blurred across exactly and down by Gauss–Legendre over the arc's angle
//!   (four nodes for a corner no larger than the blur, else eight on each of up to four
//!   pieces), for the corner's rows within four sigmas (skipped farther from the corner, or
//!   where it cannot reach a fortieth of a code).

use koke_geom::{Framebuffer, Homography, Point, Rect};

use crate::ops::{CornerRadii, RoundedRect, SdfShape};

/// The nodes of each piece of a rounded corner's integral (eight-point Gauss–Legendre).
pub(crate) const SHADOW_CORNER_SAMPLES: u32 = 8;

/// The largest share of a shadow that a rounded corner may leave out without being
/// integrated (a fortieth of an 8-bit code): a corner whose cut-off area, at the blur's
/// density nearest the point, is less is skipped.
pub(crate) const SHADOW_CORNER_SKIP: f64 = 1e-4;

/// How many sigmas around a point the rounded corners of a shadow are sampled.
pub(crate) const SHADOW_SAMPLE_REACH: f64 = 4.0;

/// A signed distance and its gradient (unit length, or zero).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Distance {
    pub(crate) d: f64,
    pub(crate) gradient: [f64; 2],
}

/// The signed distance of `p` to the rounded rectangle `rect` with `radii` (fitted to it).
pub(crate) fn rounded_rect(
    p: [f64; 2],
    rect: &Rect<f64, Framebuffer>,
    radii: CornerRadii,
) -> Distance {
    let half = [rect.width() / 2.0, rect.height() / 2.0];
    let center = [rect.left() + half[0], rect.top() + half[1]];
    let q = [p[0] - center[0], p[1] - center[1]];
    let [tl, tr, br, bl] = radii.fitted(rect.width(), rect.height()).0;
    let r = match (q[0] < 0.0, q[1] < 0.0) {
        (true, true) => tl,
        (false, true) => tr,
        (false, false) => br,
        (true, false) => bl,
    };
    let sign = |v: f64| if v < 0.0 { -1.0 } else { 1.0 };
    let k = [q[0].abs() - half[0] + r, q[1].abs() - half[1] + r];
    if k[0] > 0.0 && k[1] > 0.0 {
        let len = k[0].hypot(k[1]);
        Distance {
            d: len - r,
            gradient: [k[0] / len * sign(q[0]), k[1] / len * sign(q[1])],
        }
    } else if k[0] > k[1] {
        Distance {
            d: k[0] - r,
            gradient: [sign(q[0]), 0.0],
        }
    } else {
        Distance {
            d: k[1] - r,
            gradient: [0.0, sign(q[1])],
        }
    }
}

/// The signed distance of `p` to the segment from `a` to `b`, `width` wide with round caps.
pub(crate) fn segment(p: [f64; 2], a: [f64; 2], b: [f64; 2], width: f64) -> Distance {
    let pa = [p[0] - a[0], p[1] - a[1]];
    let ba = [b[0] - a[0], b[1] - a[1]];
    let len2 = ba[0] * ba[0] + ba[1] * ba[1];
    let h = if len2 > 0.0 {
        ((pa[0] * ba[0] + pa[1] * ba[1]) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let v = [pa[0] - ba[0] * h, pa[1] - ba[1] * h];
    let len = v[0].hypot(v[1]);
    Distance {
        d: len - width / 2.0,
        gradient: if len > 0.0 {
            [v[0] / len, v[1] / len]
        } else {
            [0.0, 0.0]
        },
    }
}

/// The band `width` wide inside the edge of `shape`.
pub(crate) fn border(p: [f64; 2], shape: &RoundedRect, width: f64) -> Distance {
    let outer = rounded_rect(p, &shape.rect, shape.radii);
    let r = &shape.rect;
    let fitted = shape.radii.fitted(r.width(), r.height());
    // A border of half the short side or more leaves no hole (`sdf.frag`'s `<=`).
    let Some(inner_rect) = Rect::from_edges(
        r.left() + width,
        r.top() + width,
        r.right() - width,
        r.bottom() - width,
    )
    .ok()
    .filter(|inner| !inner.is_empty()) else {
        return outer;
    };
    let inner_radii = CornerRadii(fitted.0.map(|v| (v - width).max(0.0)));
    let inner = rounded_rect(p, &inner_rect, inner_radii);
    if outer.d >= -inner.d {
        outer
    } else {
        Distance {
            d: -inner.d,
            gradient: inner.gradient.map(|g| -g),
        }
    }
}

/// The coverage of a pixel whose center lies at signed distance `d.d`, where a screen pixel
/// moves the point by `dx` (one pixel right) and `dy` (one pixel down) in the shape's units.
pub(crate) fn coverage(d: Distance, dx: [f64; 2], dy: [f64; 2]) -> f64 {
    let g = d.gradient;
    let s = (g[0] * dx[0] + g[1] * dx[1]).hypot(g[0] * dy[0] + g[1] * dy[1]);
    let s = s.max(1e-9);
    (0.5 - d.d / s).clamp(0.0, 1.0)
}

/// The error function, by Abramowitz and Stegun 7.1.26 (absolute error below 1.5e-7), as
/// the GPU computes it.
pub(crate) fn erf(x: f64) -> f64 {
    let a = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * a);
    let poly = ((((1.061_405_429 * t - 1.453_152_027) * t + 1.421_413_741) * t - 0.284_496_736)
        * t
        + 0.254_829_592)
        * t;
    (1.0 - poly * (-a * a).exp()).copysign(x)
}

/// The standard normal distribution function of `z`.
fn phi(z: f64) -> f64 {
    0.5 + 0.5 * erf(z * std::f64::consts::FRAC_1_SQRT_2)
}

/// The shadow of `shape` at `p`, blurred by a Gaussian of `sigma`: in [0, 1].
pub(crate) fn shadow(p: [f64; 2], shape: &RoundedRect, sigma: f64) -> f64 {
    shadow_with(p, shape, sigma, SHADOW_CORNER_SAMPLES)
}

/// [`shadow`] with `samples` per corner.
pub(crate) fn shadow_with(p: [f64; 2], shape: &RoundedRect, sigma: f64, samples: u32) -> f64 {
    let sigma = sigma.max(SdfShape::MIN_SIGMA);
    let rect = &shape.rect;
    let half = [rect.width() / 2.0, rect.height() / 2.0];
    let q = [
        p[0] - (rect.left() + half[0]),
        p[1] - (rect.top() + half[1]),
    ];
    let [tl, tr, br, bl] = shape.radii.fitted(rect.width(), rect.height()).0;
    // The square rectangle's shadow, exactly: the product of its blurs across and down.
    let along = |c: f64, h: f64| phi((c + h) / sigma) - phi((c - h) / sigma);
    let square = along(q[0], half[0]) * along(q[1], half[1]);
    let deficit = |r: f64, sx: f64, sy: f64| corner_deficit(q, half, r, (sx, sy), sigma, samples);
    let value = square
        - deficit(tl, -1.0, -1.0)
        - deficit(tr, 1.0, -1.0)
        - deficit(br, 1.0, 1.0)
        - deficit(bl, -1.0, 1.0);
    value.clamp(0.0, 1.0)
}

/// The shadow at `q` (relative to the center of a rectangle of half size `half`) of the part
/// of the rectangle that its corner of radius `r` at side `(sx, sy)` (each −1 or 1) rounds
/// off: the strip of each corner row between the rectangle's edge and the arc, blurred
/// across exactly and down by `samples` samples of the arc's angle ([`quadrature`]) over
/// the rows within [`SHADOW_SAMPLE_REACH`] sigmas (the angle, unlike the row, leaves no
/// steep end where the arc meets the edge). 0 farther than that from the corner, or where it
/// cannot reach [`SHADOW_CORNER_SKIP`].
fn corner_deficit(
    q: [f64; 2],
    half: [f64; 2],
    r: f64,
    (sx, sy): (f64, f64),
    sigma: f64,
    samples: u32,
) -> f64 {
    if r <= 0.0 {
        return 0.0;
    }
    let reach = SHADOW_SAMPLE_REACH * sigma;
    let (edge_x, inner_x) = (sx * half[0], sx * (half[0] - r));
    if q[0] < edge_x.min(inner_x) - reach || q[0] > edge_x.max(inner_x) + reach {
        return 0.0;
    }
    // At most the cut-off area at the Gaussian's density at the corner's square nearest q.
    let inner_y = sy * (half[1] - r);
    let edge_y = sy * half[1];
    let off = |v: f64, a: f64, b: f64| (a.min(b) - v).max(v - a.max(b)).max(0.0);
    let (dx, dy) = (off(q[0], edge_x, inner_x), off(q[1], edge_y, inner_y));
    let area = r * r * (1.0 - std::f64::consts::FRAC_PI_4);
    let most = area / (2.0 * std::f64::consts::PI * sigma * sigma)
        * (-(dx * dx + dy * dy) / (2.0 * sigma * sigma)).exp();
    if most < SHADOW_CORNER_SKIP {
        return 0.0;
    }
    // A corner row at angle a lies sin(a) r from the arc's center row towards the edge.
    let from_center = |y: f64| ((y - inner_y) * sy / r).clamp(0.0, 1.0);
    let (near, far) = (q[1] - reach, q[1] + reach);
    let (a0, a1) = if sy > 0.0 {
        (from_center(near).asin(), from_center(far).asin())
    } else {
        (from_center(far).asin(), from_center(near).asin())
    };
    // Where the arc lies more than the reach inside the rectangle beyond q, its strip
    // leaves nothing at q: the arc at angle a lies cos(a) r from the arc's center column.
    let past = ((q[0] + sx * reach - inner_x) * sx / r).clamp(-1.0, 1.0);
    let a0 = a0.max(past.min(1.0).acos().min(std::f64::consts::FRAC_PI_2));
    if a1 <= a0 {
        return 0.0;
    }
    let at_edge = phi((q[0] - edge_x) / sigma);
    let (mut weight, mut weighted) = (0.0, 0.0);
    for (a, da) in quadrature(a0, a1, samples, r, sigma) {
        let (sin, cos) = a.sin_cos();
        let y = inner_y + sy * r * sin;
        let inset = r * (1.0 - cos);
        let z = (q[1] - y) / sigma;
        let rows = r * cos * da;
        let g = (-0.5 * z * z).exp() / (sigma * (2.0 * std::f64::consts::PI).sqrt()) * rows;
        weight += g;
        weighted += g * phi((q[0] - edge_x + sx * inset) / sigma);
    }
    -sx * (at_edge * weight - weighted)
}

/// The nodes and weights of `[a0, a1]` for a corner of radius `r` blurred by `sigma`, for
/// [`SHADOW_CORNER_SAMPLES`] (what the GPU computes): four-point Gauss–Legendre for a corner
/// no larger than the blur (smooth there), else eight-point on each of [`corner_pieces`]
/// equal pieces; `samples` midpoints otherwise (the fine integrals of the tests).
fn quadrature(a0: f64, a1: f64, samples: u32, r: f64, sigma: f64) -> Vec<(f64, f64)> {
    if samples == SHADOW_CORNER_SAMPLES {
        let pieces = corner_pieces(r, sigma);
        let nodes: &[(f64, f64)] = if r <= sigma {
            &GAUSS_LEGENDRE_4
        } else {
            &GAUSS_LEGENDRE_8
        };
        let width = (a1 - a0) / f64::from(pieces);
        (0..pieces)
            .flat_map(|k| {
                let mid = a0 + (f64::from(k) + 0.5) * width;
                let half = width / 2.0;
                nodes.iter().flat_map(move |&(x, w)| {
                    [(mid - half * x, half * w), (mid + half * x, half * w)]
                })
            })
            .collect()
    } else {
        let step = (a1 - a0) / f64::from(samples);
        (0..samples)
            .map(|i| (a0 + (f64::from(i) + 0.5) * step, step))
            .collect()
    }
}

/// How many pieces the arc's angle is integrated in: one while the blur is at least a third
/// of the radius, up to [`MAX_CORNER_PIECES`] for sharper shadows of larger corners (whose
/// shadow rings are thin, so the cost stays with the plan's soft shadows).
pub(crate) fn corner_pieces(r: f64, sigma: f64) -> u32 {
    (r / (3.0 * sigma))
        .ceil()
        .clamp(1.0, f64::from(MAX_CORNER_PIECES)) as u32
}

/// The most pieces of [`corner_pieces`] (the GPU's constant loop bound).
pub(crate) const MAX_CORNER_PIECES: u32 = 4;

/// The positive nodes of four-point Gauss–Legendre on [−1, 1] and their weights (each node
/// also at its negative).
const GAUSS_LEGENDRE_4: [(f64, f64); 2] = [
    (0.339_981_043_584_856_3, 0.652_145_154_862_546_1),
    (0.861_136_311_594_052_6, 0.347_854_845_137_453_9),
];

/// The positive nodes of eight-point Gauss–Legendre on [−1, 1] and their weights (each node
/// also at its negative).
const GAUSS_LEGENDRE_8: [(f64, f64); 4] = [
    (0.183_434_642_495_649_8, 0.362_683_783_378_362),
    (0.525_532_409_916_329, 0.313_706_645_877_887_3),
    (0.796_666_477_413_626_7, 0.222_381_034_453_374_5),
    (0.960_289_856_497_536_3, 0.101_228_536_290_376_3),
];

/// The premultiplied color `shape` leaves at scene pixel center `p` (the scene's units are
/// screen pixels), before it is blended over the scene, when `back` maps the scene onto the
/// shape's own units (the inverse of the op's map; the identity for a shape drawn where it
/// is) and `clip` (in those units; none: anywhere) limits it: the shape and its clip are
/// evaluated at `p`'s image, their edges covered by a scene pixel's image there (the map's
/// derivative). Nothing where `p` has no image (the map does not invert there).
pub(crate) fn sdf_color_mapped(
    shape: &SdfShape,
    back: &Homography<Framebuffer, Framebuffer>,
    clip: Option<&Rect<f64, Framebuffer>>,
    p: Point<f64, Framebuffer>,
) -> [f64; 4] {
    let (Ok(q), Ok([[a, b], [c, d]])) = (back.map(p), back.jacobian(p)) else {
        return [0.0; 4];
    };
    let at = [q.x(), q.y()];
    let unit = ([a, c], [b, d]);
    let cover = |d: Distance| coverage(d, unit.0, unit.1);
    let alpha = match shape {
        SdfShape::Fill { shape, .. } => cover(rounded_rect(at, &shape.rect, shape.radii)),
        SdfShape::Border { shape, width, .. } => cover(border(at, shape, *width)),
        SdfShape::Shadow {
            shape,
            sigma,
            cutout,
            ..
        } => {
            let outside = cutout.map_or(1.0, |c| 1.0 - cover(rounded_rect(at, &c.rect, c.radii)));
            shadow(at, shape, *sigma) * outside
        }
        SdfShape::Segment {
            from, to, width, ..
        } => cover(segment(at, [from.x(), from.y()], [to.x(), to.y()], *width)),
    };
    let inside = clip.map_or(1.0, |clip| {
        cover(rounded_rect(at, clip, CornerRadii::SQUARE))
    });
    shape.color().0.map(|c| f64::from(c) * alpha * inside)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, Framebuffer> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    #[test]
    fn a_square_rectangle_on_whole_pixels_covers_exactly_its_pixels() {
        let r = rect(2.0, 3.0, 6.0, 5.0);
        for y in 0..8 {
            for x in 0..8 {
                let p = [f64::from(x) + 0.5, f64::from(y) + 0.5];
                let c = coverage(
                    rounded_rect(p, &r, CornerRadii::SQUARE),
                    [1.0, 0.0],
                    [0.0, 1.0],
                );
                let inside = (2..6).contains(&x) && (3..5).contains(&y);
                assert_eq!(c, if inside { 1.0 } else { 0.0 }, "({x}, {y})");
            }
        }
    }

    #[test]
    fn a_half_pixel_edge_covers_half_a_pixel() {
        let r = rect(2.5, 0.0, 6.0, 4.0);
        let c = coverage(
            rounded_rect([2.5, 1.5], &r, CornerRadii::SQUARE),
            [1.0, 0.0],
            [0.0, 1.0],
        );
        assert_eq!(c, 0.5);
        // Where a screen pixel spans two units, a center one unit inside lies half a pixel
        // inside: covered.
        let c = coverage(
            rounded_rect([3.5, 1.5], &r, CornerRadii::SQUARE),
            [2.0, 0.0],
            [0.0, 2.0],
        );
        assert_eq!(c, 1.0);
    }

    #[test]
    fn rounded_corners_follow_their_own_radius() {
        let r = rect(0.0, 0.0, 100.0, 50.0);
        let radii = CornerRadii([10.0, 20.0, 0.0, 5.0]);
        // The corner points of the rectangle are outside a rounded corner by r(√2 − 1).
        let d = |p| rounded_rect(p, &r, radii).d;
        assert!((d([0.0, 0.0]) - 10.0 * (2f64.sqrt() - 1.0)).abs() < 1e-12);
        assert!((d([100.0, 0.0]) - 20.0 * (2f64.sqrt() - 1.0)).abs() < 1e-12);
        assert_eq!(d([100.0, 50.0]), 0.0);
        assert!((d([0.0, 50.0]) - 5.0 * (2f64.sqrt() - 1.0)).abs() < 1e-12);
        // Radii past half the shorter side are fitted to it.
        let big = rounded_rect([0.0, 0.0], &r, CornerRadii::uniform(1000.0));
        assert!((big.d - 25.0 * (2f64.sqrt() - 1.0)).abs() < 1e-12);
    }

    #[test]
    fn a_border_is_the_band_inside_the_edge() {
        let shape = RoundedRect {
            rect: rect(0.0, 0.0, 20.0, 20.0),
            radii: CornerRadii::SQUARE,
        };
        let d = |x: f64| border([x, 10.0], &shape, 3.0).d;
        assert!(d(1.5) < 0.0 && d(2.9) < 0.0);
        assert!(d(3.1) > 0.0 && d(10.0) > 0.0);
        assert!(d(-0.1) > 0.0);
    }

    /// A border as wide as half the short side leaves no hole: `sdf.frag` covers the middle
    /// line wholly, as it does a wider border (CP-M4-2 K1-2).
    #[test]
    fn a_border_of_half_the_short_side_has_no_hole() {
        let shape = RoundedRect {
            rect: rect(0.0, 0.5, 20.0, 6.5),
            radii: CornerRadii::SQUARE,
        };
        let cover =
            |width: f64| coverage(border([10.5, 3.5], &shape, width), [1.0, 0.0], [0.0, 1.0]);
        assert!((cover(2.9) - 0.4).abs() < 1e-9, "{}", cover(2.9));
        assert_eq!(cover(3.0), 1.0);
        assert_eq!(cover(3.1), 1.0);
    }

    #[test]
    fn a_segment_is_a_capsule() {
        let d = |p| segment(p, [0.0, 0.0], [10.0, 0.0], 4.0).d;
        assert_eq!(d([5.0, 0.0]), -2.0);
        assert_eq!(d([5.0, 2.0]), 0.0);
        assert_eq!(d([12.0, 0.0]), 0.0);
        assert_eq!(d([-3.0, 4.0]), 3.0);
        assert_eq!(segment([1.0, 0.0], [0.0, 0.0], [0.0, 0.0], 2.0).d, 0.0);
    }

    #[test]
    fn erf_is_within_its_bound() {
        // Values of erf to 10 digits.
        for (x, e) in [
            (0.0, 0.0),
            (0.5, 0.520_499_877_8),
            (1.0, 0.842_700_792_9),
            (2.0, 0.995_322_265_0),
            (-1.5, -0.966_105_146_5),
        ] {
            assert!((erf(x) - e).abs() < 2e-7, "erf({x}) = {}", erf(x));
        }
    }

    #[test]
    fn a_square_shadow_is_the_product_of_two_edges() {
        let shape = RoundedRect {
            rect: rect(-50.0, -30.0, 50.0, 30.0),
            radii: CornerRadii::SQUARE,
        };
        let sigma = 7.0;
        for p in [
            [0.0, 0.0],
            [50.0, 0.0],
            [50.0, 30.0],
            [60.0, -20.0],
            [-71.0, 51.0],
        ] {
            let along = |c: f64, h: f64| phi((c + h) / sigma) - phi((c - h) / sigma);
            let exact = along(p[0], 50.0) * along(p[1], 30.0);
            assert!((shadow(p, &shape, sigma) - exact).abs() < 1e-12, "{p:?}");
        }
        // A shadow's edge is about half its color, its corner a quarter.
        assert!((shadow([50.0, 0.0], &shape, sigma) - 0.5).abs() < 1e-4);
        assert!((shadow([50.0, 30.0], &shape, sigma) - 0.25).abs() < 1e-4);
    }

    /// The corners' Gauss–Legendre pieces are within a tenth of an 8-bit code of their
    /// integrals (taken with 4096 midpoints), for the plan's shadow (radius 60 as 3 sigmas,
    /// a window radius of 10) at the five scales, and for blurs from a thirtieth of the radius
    /// to more than it, all around the corner.
    #[test]
    fn eight_corner_samples_are_close_to_the_integral() {
        let cases = [1.0, 1.25, 1.5, 1.75, 2.0]
            .map(|scale| (scale, 10.0 * scale, 20.0 * scale))
            .into_iter()
            .chain([2.0, 4.0, 6.0, 10.0, 20.0].map(|sigma| (1.0, 60.0, sigma)))
            .chain([(1.0, 30.0, 30.0), (1.0, 8.0, 1.0), (1.0, 3.0, 0.25)]);
        for (scale, radius, sigma) in cases {
            let shape = RoundedRect {
                rect: rect(0.0, 0.0, 400.0 * scale, 300.0 * scale),
                radii: CornerRadii::uniform(radius),
            };
            let mut worst: f64 = 0.0;
            for step_y in 0..40 {
                for step_x in 0..40 {
                    let p = [
                        -80.0 * scale + f64::from(step_x) * 4.0 * scale,
                        -80.0 * scale + f64::from(step_y) * 4.0 * scale,
                    ];
                    let fine = shadow_with(p, &shape, sigma, 4096);
                    worst = worst.max((shadow(p, &shape, sigma) - fine).abs());
                }
            }
            assert!(
                worst < 0.1 / 255.0,
                "radius {radius} sigma {sigma}: {worst}"
            );
        }
    }

    #[test]
    fn the_shadow_is_gone_three_sigmas_out() {
        let shape = RoundedRect {
            rect: rect(0.0, 0.0, 100.0, 100.0),
            radii: CornerRadii::uniform(20.0),
        };
        let sigma = 10.0;
        let reach = SdfShape::SHADOW_REACH * sigma;
        for p in [[-reach, 50.0], [50.0, 100.0 + reach], [-reach, -reach]] {
            assert!(shadow(p, &shape, sigma) < 0.0014, "{p:?}");
        }
    }

    /// Every pixel center of a shape's hole is left as it is, at sizes, widths and radii
    /// that put the hole's edge on and off the pixel grid.
    #[test]
    fn the_hole_of_a_shape_draws_nothing() {
        let color = crate::ops::Premultiplied([0.2, 0.4, 0.6, 0.8]);
        for (rect, radius, width) in [
            (rect(0.0, 0.0, 100.0, 60.0), 6.0, 3.0),
            (rect(10.5, 3.25, 80.75, 47.5), 9.5, 4.5),
            (rect(-3.0, 2.0, 40.0, 41.0), 0.0, 1.0),
        ] {
            let shape = RoundedRect {
                rect,
                radii: CornerRadii::uniform(radius),
            };
            for s in [
                SdfShape::Border {
                    shape,
                    width,
                    color,
                },
                SdfShape::Shadow {
                    shape,
                    sigma: width,
                    color,
                    cutout: Some(shape),
                },
            ] {
                let hole = s.hole().unwrap().round_in().unwrap();
                for y in hole.top()..hole.bottom() {
                    for x in hole.left()..hole.right() {
                        let p = Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
                        assert_eq!(
                            sdf_color_mapped(&s, &Homography::identity(), None, p),
                            [0.0; 4],
                            "{s:?} at ({x}, {y})"
                        );
                    }
                }
            }
        }
    }
}
