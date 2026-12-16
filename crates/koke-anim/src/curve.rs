// SPDX-License-Identifier: GPL-3.0-or-later
//! Easing curves: the progress of an animation as a function of the elapsed fraction of its
//! duration, with the derivative that carries velocity through a retarget.

/// Why a curve could not be built.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum CurveError {
    /// A control point or table value is NaN or infinite.
    #[error("curve value {value} is not finite")]
    NotFinite {
        /// The rejected value.
        value: f64,
    },
    /// A cubic Bézier's control x is outside `[0, 1]`, so progress would not be a function
    /// of time.
    #[error("cubic Bézier control x {x} is outside [0, 1]")]
    ControlXOutOfRange {
        /// The rejected x.
        x: f64,
    },
    /// A table has fewer than 2 or more than [`Lut::MAX_POINTS`] points.
    #[error("a curve table needs 2..={max} points, not {len}", max = Lut::MAX_POINTS)]
    LutLength {
        /// The rejected number of points.
        len: usize,
    },
}

/// A CSS `cubic-bezier(x1, y1, x2, y2)` from (0, 0) to (1, 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicBezier {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

impl CubicBezier {
    /// The curve with control points (x1, y1) and (x2, y2). The x's must lie in `[0, 1]`;
    /// the y's may overshoot.
    pub fn new(x1: f64, y1: f64, x2: f64, y2: f64) -> Result<Self, CurveError> {
        for value in [x1, y1, x2, y2] {
            if !value.is_finite() {
                return Err(CurveError::NotFinite { value });
            }
        }
        for x in [x1, x2] {
            if !(0.0..=1.0).contains(&x) {
                return Err(CurveError::ControlXOutOfRange { x });
            }
        }
        Ok(CubicBezier { x1, y1, x2, y2 })
    }

    /// The progress at elapsed fraction `u` (clamped to `[0, 1]`).
    pub fn value(&self, u: f64) -> f64 {
        let u = clamp_unit(u);
        if u == 0.0 || u == 1.0 {
            return u;
        }
        bernstein(self.y1, self.y2, self.parameter_at(u))
    }

    /// d(progress)/du at `u` (clamped to `[0, 1]`); infinite where the curve is vertical.
    ///
    /// On an end that a control point sits on, the slope is its limit along the curve. At a
    /// cusp inside the curve (x′ = y′ = 0 there, as in (1, 1, 0, 0)) it is 0, not the limit.
    pub fn slope(&self, u: f64) -> f64 {
        let (dx, dy) = self.direction(self.parameter_at(clamp_unit(u)));
        if dx == 0.0 {
            return if dy == 0.0 {
                0.0
            } else {
                dy.signum() * f64::INFINITY
            };
        }
        dy / dx
    }

    /// The derivative of the curve at parameter `s`. On an end where it vanishes, the curve
    /// still leaves (or reaches) that end along the first leg of the control polygon, counted
    /// from that end, that has a length; that leg stands in for it.
    fn direction(&self, s: f64) -> (f64, f64) {
        let derivative = (
            bernstein_derivative(self.x1, self.x2, s),
            bernstein_derivative(self.y1, self.y2, s),
        );
        if derivative != (0.0, 0.0) || (s != 0.0 && s != 1.0) {
            return derivative;
        }
        let mut legs = [
            (self.x1, self.y1),
            (self.x2 - self.x1, self.y2 - self.y1),
            (1.0 - self.x2, 1.0 - self.y2),
        ];
        if s == 1.0 {
            legs.reverse();
        }
        // The legs add up to (1, 1), so they are never all zero.
        legs.into_iter()
            .find(|&leg| leg != (0.0, 0.0))
            .unwrap_or((1.0, 1.0))
    }

    /// The curve parameter `s` at which x(s) = `x`. x(s) is non-decreasing because both
    /// control x's lie in [0, 1]; Newton's steps are kept inside a shrinking bracket.
    fn parameter_at(&self, x: f64) -> f64 {
        let (mut lo, mut hi) = (0.0f64, 1.0f64);
        let mut s = x;
        for _ in 0..64 {
            let err = bernstein(self.x1, self.x2, s) - x;
            if err.abs() < 1e-15 {
                break;
            }
            if err > 0.0 {
                hi = s;
            } else {
                lo = s;
            }
            let d = bernstein_derivative(self.x1, self.x2, s);
            let newton = s - err / d;
            s = if d > 0.0 && newton > lo && newton < hi {
                newton
            } else {
                (lo + hi) / 2.0
            };
        }
        s
    }
}

/// The cubic Bernstein polynomial from 0 to 1 through controls `p1`, `p2`, at `s`.
fn bernstein(p1: f64, p2: f64, s: f64) -> f64 {
    let r = 1.0 - s;
    3.0 * r * r * s * p1 + 3.0 * r * s * s * p2 + s * s * s
}

/// The derivative of [`bernstein`] in `s`.
fn bernstein_derivative(p1: f64, p2: f64, s: f64) -> f64 {
    let r = 1.0 - s;
    3.0 * r * r * p1 + 6.0 * r * s * (p2 - p1) + 3.0 * s * s * (1.0 - p2)
}

/// `u` clamped to [0, 1]; NaN counts as 0.
fn clamp_unit(u: f64) -> f64 {
    if u >= 1.0 {
        1.0
    } else if u > 0.0 {
        u
    } else {
        0.0
    }
}

/// A table of progress values at evenly spaced fractions `i / (n − 1)`, joined linearly.
#[derive(Debug, Clone, PartialEq)]
pub struct Lut {
    /// 2 to [`Lut::MAX_POINTS`] finite values.
    values: Vec<f64>,
}

impl Lut {
    /// The most points a table holds.
    pub const MAX_POINTS: usize = 64;

    /// The table of `values` (2 to [`Lut::MAX_POINTS`] finite values).
    pub fn new(values: &[f64]) -> Result<Self, CurveError> {
        if !(2..=Self::MAX_POINTS).contains(&values.len()) {
            return Err(CurveError::LutLength { len: values.len() });
        }
        if let Some(&value) = values.iter().find(|v| !v.is_finite()) {
            return Err(CurveError::NotFinite { value });
        }
        Ok(Lut {
            values: values.to_vec(),
        })
    }

    /// The progress at elapsed fraction `u` (clamped to `[0, 1]`).
    pub fn value(&self, u: f64) -> f64 {
        let (i, f) = self.segment(u);
        let (a, b) = (self.values[i], self.values[i + 1]);
        if f == 0.0 { a } else { a + (b - a) * f }
    }

    /// d(progress)/du of the segment at `u` (clamped to `[0, 1]`; a knot takes the
    /// segment after it, 1 the last one).
    pub fn slope(&self, u: f64) -> f64 {
        let (i, _) = self.segment(u);
        (self.values[i + 1] - self.values[i]) * self.segments() as f64
    }

    fn segments(&self) -> usize {
        self.values.len() - 1
    }

    /// The segment holding `u` and the fraction of the way along it. 1 is the end of the
    /// last segment.
    fn segment(&self, u: f64) -> (usize, f64) {
        let position = clamp_unit(u) * self.segments() as f64;
        let i = (position.floor() as usize).min(self.segments() - 1);
        (i, position - i as f64)
    }
}

/// An easing curve: progress as a function of the elapsed fraction `u` of a duration.
#[derive(Debug, Clone, PartialEq)]
pub enum Curve {
    /// Progress equals `u`.
    Linear,
    /// A CSS cubic Bézier.
    CubicBezier(CubicBezier),
    /// A table joined linearly.
    Lut(Lut),
}

impl Curve {
    /// Wayfire's `linear` (`x`).
    pub fn wf_linear() -> Self {
        Curve::Linear
    }

    /// Wayfire's `circle` (`sqrt(2x − x²)`) as a cubic Bézier, within 1e-3 of it.
    pub fn wf_circle() -> Self {
        // Fitted to minimise the largest error in progress (5.0e-4, at x ≈ 0.63); the
        // classic circle-arc constant 0.5523 errs by 8.5e-4.
        Curve::CubicBezier(CubicBezier {
            x1: 0.0,
            y1: 0.544,
            x2: 0.44,
            y2: 1.0,
        })
    }

    /// Wayfire's `sigmoid` (`(1 + e⁻⁶) / (1 + e^(6 − 12x))`) as a 64-point table, within
    /// 1e-3 of it. It starts at about 0.0025, as Wayfire's does.
    pub fn wf_sigmoid() -> Self {
        let n = Lut::MAX_POINTS;
        let max = 1.0 + (-6.0f64).exp();
        let values = (0..n)
            .map(|i| {
                let x = i as f64 / (n - 1) as f64;
                max / (1.0 + (-12.0 * x + 6.0).exp())
            })
            .collect();
        Curve::Lut(Lut { values })
    }

    /// The progress at elapsed fraction `u` (clamped to `[0, 1]`).
    pub fn value(&self, u: f64) -> f64 {
        match self {
            Curve::Linear => clamp_unit(u),
            Curve::CubicBezier(bezier) => bezier.value(u),
            Curve::Lut(lut) => lut.value(u),
        }
    }

    /// d(progress)/du at `u` (clamped to `[0, 1]`); infinite where the curve is vertical.
    pub fn slope(&self, u: f64) -> f64 {
        match self {
            Curve::Linear => 1.0,
            Curve::CubicBezier(bezier) => bezier.slope(u),
            Curve::Lut(lut) => lut.slope(u),
        }
    }
}
