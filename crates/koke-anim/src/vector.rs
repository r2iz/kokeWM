// SPDX-License-Identifier: GPL-3.0-or-later
use std::fmt::Debug;

use koke_geom::Point;

/// A value an animation moves through: a vector space over `f64` with a length.
///
/// Velocities are values of the same type, per second.
pub trait VectorSpace: Copy + PartialEq + Debug {
    /// The zero vector.
    const ZERO: Self;

    /// `self + other`.
    fn add(self, other: Self) -> Self;

    /// `self - other`.
    fn sub(self, other: Self) -> Self;

    /// `self × k`.
    fn scale(self, k: f64) -> Self;

    /// The Euclidean length, which rest thresholds compare against.
    fn length(self) -> f64;
}

impl VectorSpace for f64 {
    const ZERO: Self = 0.0;

    fn add(self, other: Self) -> Self {
        self + other
    }

    fn sub(self, other: Self) -> Self {
        self - other
    }

    fn scale(self, k: f64) -> Self {
        self * k
    }

    fn length(self) -> f64 {
        self.abs()
    }
}

impl<S> VectorSpace for Point<f64, S> {
    const ZERO: Self = Point::new(0.0, 0.0);

    fn add(self, other: Self) -> Self {
        Point::new(self.x() + other.x(), self.y() + other.y())
    }

    fn sub(self, other: Self) -> Self {
        Point::new(self.x() - other.x(), self.y() - other.y())
    }

    fn scale(self, k: f64) -> Self {
        Point::new(self.x() * k, self.y() * k)
    }

    fn length(self) -> f64 {
        self.x().hypot(self.y())
    }
}
