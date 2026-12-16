// SPDX-License-Identifier: GPL-3.0-or-later
use crate::luminance::Nits;
use crate::primaries::Primaries;
use crate::transfer::TransferFunction;

/// kokeWM's blend space, the color space of the FP16 scene (ADR-004 decision 1): BT.709
/// primaries, signed gamma 2.2, 1.0 = reference white, extended range.
///
/// Values above 1.0 are brighter than SDR white and negative values are colors outside
/// BT.709. The scene neither clamps nor clips the gamut; the encode does (ADR-004).
pub struct BlendSpace;

impl BlendSpace {
    /// The primaries.
    pub const PRIMARIES: Primaries = Primaries::BT709;
    /// The transfer function.
    pub const TRANSFER: TransferFunction = TransferFunction::Gamma22;
    /// The largest value the FP16 scene keeps: the largest finite FP16. The scene never
    /// clamps; the brightest light an output shows is far below (PQ's 10000 cd/m² is
    /// `(10000 / reference white)^(1/2.2)`, 5.88 at 203 cd/m²).
    pub const MAX_HEADROOM: f64 = 65504.0;
    /// How far below 0 the FP16 scene keeps values: the same FP16 limit, as a magnitude.
    /// Negative values are colors outside BT.709 (BT.2020's red is -0.125 green in linear
    /// BT.709).
    pub const NEG_RANGE: f64 = 65504.0;

    /// Blend-space values to the display light they stand for: linear BT.709 in cd/m², 1.0
    /// becoming `reference_white`. Negative values stay negative.
    pub fn to_display_nits(rgb: [f64; 3], reference_white: Nits) -> [f64; 3] {
        rgb.map(|v| Self::TRANSFER.decode(v) * reference_white.get())
    }

    /// Display light (linear BT.709 in cd/m²) to blend-space values: the inverse of
    /// [`BlendSpace::to_display_nits`]. A zero `reference_white` gives non-finite values.
    pub fn from_display_nits(nits: [f64; 3], reference_white: Nits) -> [f64; 3] {
        nits.map(|v| Self::TRANSFER.encode(v / reference_white.get()))
    }
}
