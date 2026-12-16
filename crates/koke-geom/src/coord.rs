// SPDX-License-Identifier: GPL-3.0-or-later
use std::fmt::Debug;

/// A scalar coordinate type: `i32` for pixel grids, `f64` for unrounded positions.
///
/// Arithmetic is checked. For `f64`, a non-finite result counts as overflow.
pub trait Coord: Copy + PartialOrd + Debug + sealed::Sealed {
    /// The additive identity.
    const ZERO: Self;
    /// `self + rhs`, or `None` if the result is not representable.
    fn checked_add(self, rhs: Self) -> Option<Self>;
    /// `self - rhs`, or `None` if the result is not representable.
    fn checked_sub(self, rhs: Self) -> Option<Self>;
    /// Whether the value is finite (always true for integers).
    fn is_finite(self) -> bool;
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for i32 {}
    impl Sealed for f64 {}
}

impl Coord for i32 {
    const ZERO: Self = 0;

    fn checked_add(self, rhs: Self) -> Option<Self> {
        i32::checked_add(self, rhs)
    }

    fn checked_sub(self, rhs: Self) -> Option<Self> {
        i32::checked_sub(self, rhs)
    }

    fn is_finite(self) -> bool {
        true
    }
}

impl Coord for f64 {
    const ZERO: Self = 0.0;

    fn checked_add(self, rhs: Self) -> Option<Self> {
        Some(self + rhs).filter(|v| v.is_finite())
    }

    fn checked_sub(self, rhs: Self) -> Option<Self> {
        Some(self - rhs).filter(|v| v.is_finite())
    }

    fn is_finite(self) -> bool {
        f64::is_finite(self)
    }
}

/// Why a geometry value could not be constructed or converted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum GeomError {
    /// A width or height was negative, or a rectangle's far edge lay before its near edge.
    #[error("size must not be negative")]
    NegativeSize,
    /// A coordinate was NaN or infinite.
    #[error("coordinate is not finite")]
    NotFinite,
    /// The result does not fit the coordinate type.
    #[error("coordinate arithmetic overflowed")]
    Overflow,
}
