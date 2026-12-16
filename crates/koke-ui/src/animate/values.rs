// SPDX-License-Identifier: GPL-3.0-or-later
//! The vectors the models move ([`Values`]) and how near a spring must come to land
//! ([`Precision`]).

use koke_anim::VectorSpace;

use crate::layout::{UiRect, rect};
use crate::style::Color;

/// `N` numbers moved together (a color's channels, a box's edges), a vector space over
/// `f64`: velocities are values of the same type, per second.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Values<const N: usize>(pub [f64; N]);

impl<const N: usize> VectorSpace for Values<N> {
    const ZERO: Self = Values([0.0; N]);

    fn add(self, other: Self) -> Self {
        Values(std::array::from_fn(|i| self.0[i] + other.0[i]))
    }

    fn sub(self, other: Self) -> Self {
        Values(std::array::from_fn(|i| self.0[i] - other.0[i]))
    }

    fn scale(self, k: f64) -> Self {
        Values(self.0.map(|v| v * k))
    }

    fn length(self) -> f64 {
        self.0.iter().map(|v| v * v).sum::<f64>().sqrt()
    }
}

impl Values<4> {
    /// A color's red, green, blue and alpha, straight, `0..=1` (they move in the blend
    /// space's encoded values and are premultiplied after: ADR-031 decision 35).
    pub fn of_color(color: Color) -> Self {
        Values(color.rgba().map(|c| f64::from(c) / 255.0))
    }

    /// The color of these channels, each clamped to `0..=1` and rounded.
    pub fn color(self) -> Color {
        let byte = |v: f64| {
            if v.is_nan() {
                0
            } else {
                (v.clamp(0.0, 1.0) * 255.0).round() as u8
            }
        };
        Color(u32::from_be_bytes(self.0.map(byte)))
    }

    /// A box's left, top, width and height.
    pub fn of_rect(frame: UiRect) -> Self {
        Values([frame.left(), frame.top(), frame.width(), frame.height()])
    }

    /// The box of these edges: a width or a height below 0 is 0, a number that is not
    /// finite 0.
    pub fn rect(self) -> UiRect {
        let [x, y, w, h] = self.0;
        rect(x, y, w, h)
    }
}

/// How near a spring comes to land: its distance under the step and its speed under the
/// step per second (m6-plan 4.3a; the steps are inferred).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Precision {
    /// Logical px (offsets, boxes, radii, widths): 1/8.
    Px,
    /// An opacity, a color's channel, a mix: 1/512.
    Fraction,
    /// Degrees: 1/64.
    Degrees,
    /// A scale: 1/1024.
    Scale,
}

impl Precision {
    /// The step.
    pub fn step(self) -> f64 {
        match self {
            Precision::Px => 1.0 / 8.0,
            Precision::Fraction => 1.0 / 512.0,
            Precision::Degrees => 1.0 / 64.0,
            Precision::Scale => 1.0 / 1024.0,
        }
    }
}
