// SPDX-License-Identifier: GPL-3.0-or-later
use std::num::NonZeroU32;

/// An exact output scale in units of 1/120, as carried by `wp_fractional_scale_v1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Scale120(NonZeroU32);

/// Why a scale could not be created or applied.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum ScaleError {
    /// The wire value is outside `1..=Scale120::MAX_WIRE`.
    #[error("scale wire value {wire} is outside 1..={max}", max = Scale120::MAX_WIRE)]
    OutOfRange {
        /// The rejected wire value.
        wire: u32,
    },
    /// The value is not finite, or rounds to a wire value outside `1..=Scale120::MAX_WIRE`.
    #[error("scale {value} does not round to a wire value in 1..={max}", max = Scale120::MAX_WIRE)]
    NotRepresentable {
        /// The rejected value.
        value: f64,
    },
    /// The scaled coordinate does not fit in `i32`.
    #[error("scaled coordinate does not fit in i32")]
    Overflow,
}

const DENOMINATOR: u32 = 120;

impl Scale120 {
    /// Scale 1.0.
    pub const ONE: Self = Self(NonZeroU32::new(DENOMINATOR).unwrap());

    /// The largest accepted wire value (scale 16.0).
    pub const MAX_WIRE: u32 = DENOMINATOR * 16;

    /// Creates a scale from its wire value `scale × 120`.
    pub fn from_wire(n: u32) -> Result<Self, ScaleError> {
        match NonZeroU32::new(n) {
            Some(nz) if n <= Self::MAX_WIRE => Ok(Self(nz)),
            _ => Err(ScaleError::OutOfRange { wire: n }),
        }
    }

    /// The scale nearest to `value` (such as a configuration's `1.5`): `value × 120`
    /// rounded half away from zero.
    pub fn from_f64_rounded(value: f64) -> Result<Self, ScaleError> {
        let wire = (value * f64::from(DENOMINATOR)).round();
        // NaN fails both comparisons.
        if wire >= 1.0 && wire <= f64::from(Self::MAX_WIRE) {
            Self::from_wire(wire as u32)
        } else {
            Err(ScaleError::NotRepresentable { value })
        }
    }

    /// The wire value `scale × 120`.
    pub fn wire(self) -> NonZeroU32 {
        self.0
    }

    /// The scale as a float, for APIs that need one. Do not compute geometry with it.
    pub fn as_f64(self) -> f64 {
        f64::from(self.0.get()) / f64::from(DENOMINATOR)
    }

    /// The smallest integer scale not below this one (for `wl_surface.preferred_buffer_scale`).
    pub fn ceil_int(self) -> NonZeroU32 {
        self.0.div_ceil(NonZeroU32::new(DENOMINATOR).unwrap())
    }

    /// Converts a logical edge to physical pixels: `edge × scale`, rounded half away from zero.
    pub fn logical_edge_to_physical(self, edge: i32) -> Result<i32, ScaleError> {
        scale_edge(edge, self.0.get(), DENOMINATOR)
    }

    /// Converts a physical edge to logical units: `edge / scale`, rounded half away from zero.
    pub fn physical_edge_to_logical(self, edge: i32) -> Result<i32, ScaleError> {
        scale_edge(edge, DENOMINATOR, self.0.get())
    }
}

impl Scale120 {
    /// Whether a physical extent is a whole number of logical units at this scale.
    pub(crate) fn divides_physical(self, edge: i32) -> bool {
        (i64::from(edge) * i64::from(DENOMINATOR)) % i64::from(self.0.get()) == 0
    }

    /// Unrounded logical-to-physical conversion. Exact for integral inputs of
    /// moderate size, so rounding the result agrees with `logical_edge_to_physical`.
    pub fn logical_to_physical_f64(self, v: f64) -> f64 {
        v * f64::from(self.0.get()) / f64::from(DENOMINATOR)
    }

    /// Unrounded physical-to-logical conversion.
    pub(crate) fn physical_to_logical_f64(self, v: f64) -> f64 {
        v * f64::from(DENOMINATOR) / f64::from(self.0.get())
    }
}

/// `edge × num / den` in exact integer arithmetic, rounded half away from zero.
fn scale_edge(edge: i32, num: u32, den: u32) -> Result<i32, ScaleError> {
    let product = i64::from(edge) * i64::from(num);
    let den = i64::from(den);
    let quotient = product / den;
    let remainder = product % den;
    let rounded = if 2 * remainder.abs() >= den {
        quotient + product.signum()
    } else {
        quotient
    };
    i32::try_from(rounded).map_err(|_| ScaleError::Overflow)
}
