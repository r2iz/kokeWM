// SPDX-License-Identifier: GPL-3.0-or-later

/// The errors of koke-color's constructors and conversions.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum ColorError {
    /// A luminance was negative, NaN or infinite.
    #[error("luminance {0} cd/m² is not a finite, non-negative number")]
    InvalidLuminance(f64),
    /// A chromaticity was not finite, or its y was not positive.
    #[error("chromaticity ({0}, {1}) is not finite with a positive y")]
    InvalidChromaticity(f64, f64),
    /// The primaries have different white points: converting between them needs chromatic
    /// adaptation, which [`rgb_to_rgb`](crate::rgb_to_rgb) does not do
    /// ([`rgb_to_rgb_adapted`](crate::rgb_to_rgb_adapted) does).
    #[error("the white points differ")]
    WhitePointMismatch,
    /// A matrix had no inverse.
    #[error("the matrix is singular")]
    SingularMatrix,
    /// A code value was outside [0, 1] or not finite.
    #[error("code value {0} is outside [0, 1]")]
    CodeOutOfRange(f64),
    /// The plan has a zero reference white: it encodes every color as black, so a code
    /// value has no blend-space value.
    #[error("an encode with a zero reference white has no inverse")]
    ZeroReferenceWhite,
    /// The primaries' xy triangle is too small to be a gamut
    /// ([`Primaries::MIN_TRIANGLE_AREA`](crate::Primaries::MIN_TRIANGLE_AREA)).
    #[error("the primaries are (nearly) collinear")]
    DegeneratePrimaries,
    /// The white point is not strictly inside the primaries' triangle.
    #[error("the white point is outside the primaries")]
    WhitePointOutside,
    /// A black level was not below the maximum and the reference white.
    #[error("the black level is not below the maximum and the reference white")]
    LuminanceOrder,
    /// A tone curve's limit (relative light: a peak over a reference white) was not a
    /// finite, positive number.
    #[error("the tone curve's limit {0} is not a finite, positive ratio")]
    InvalidLimit(f64),
    /// The encode takes many colors to one, so a code value has no single blend-space value
    /// (the tone-mapped capture).
    #[error("the encode is not one to one")]
    NotOneToOne,
    /// A 3D LUT may not have that many nodes an axis ([`Lut3::SIZES`](crate::Lut3::SIZES)).
    #[error("a 3D LUT has 2 to 65 nodes an axis, not {0}")]
    LutSize(usize),
}
