// SPDX-License-Identifier: GPL-3.0-or-later
use crate::error::ColorError;
use crate::mat3::Mat3;

const D65: [f64; 2] = [0.3127, 0.3290];
const P3_RED: [f64; 2] = [0.680, 0.320];
const P3_GREEN: [f64; 2] = [0.265, 0.690];
const P3_BLUE: [f64; 2] = [0.150, 0.060];
/// The barycentric weight at or below which a white point counts as on an edge: far below
/// the weight of the wire's 1e-6 step (about 3e-6 for BT.709), far above rounding.
const WHITE_EDGE_WEIGHT: f64 = 1e-9;
/// Bradford's cone response matrix (Lam 1985): XYZ to the sharpened LMS of chromatic
/// adaptation.
const BRADFORD: Mat3 = Mat3([
    [0.8951, 0.2664, -0.1614],
    [-0.7502, 1.7135, 0.0367],
    [0.0389, -0.0685, 1.0296],
]);

/// The white of an ICC profile's connection space: D50, as ICC.1 writes it (7.2.16).
pub const PCS_WHITE: [f64; 3] = [0.9642, 1.0, 0.8249];

/// The CIE 1931 xy chromaticities of an RGB space's red, green and blue primaries and of
/// its white point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Primaries {
    red: [f64; 2],
    green: [f64; 2],
    blue: [f64; 2],
    white: [f64; 2],
}

impl Primaries {
    /// ITU-R BT.709 (and sRGB), D65 white.
    pub const BT709: Primaries = Primaries {
        red: [0.640, 0.330],
        green: [0.300, 0.600],
        blue: [0.150, 0.060],
        white: D65,
    };

    /// ITU-R BT.2020 (and BT.2100), D65 white.
    pub const BT2020: Primaries = Primaries {
        red: [0.708, 0.292],
        green: [0.170, 0.797],
        blue: [0.131, 0.046],
        white: D65,
    };

    /// Display P3 (SMPTE EG 432-1): DCI-P3's primaries with the D65 white.
    pub const DISPLAY_P3: Primaries = Primaries {
        red: P3_RED,
        green: P3_GREEN,
        blue: P3_BLUE,
        white: D65,
    };

    /// DCI-P3 (SMPTE RP 431-2), whose white (0.314, 0.351) is not D65.
    pub const DCI_P3: Primaries = Primaries {
        red: P3_RED,
        green: P3_GREEN,
        blue: P3_BLUE,
        white: [0.314, 0.351],
    };

    /// The smallest area of the primaries' xy triangle [`Primaries::validated`] accepts:
    /// a thousandth of BT.709's 0.112, far below any display's gamut.
    pub const MIN_TRIANGLE_AREA: f64 = 1e-4;

    /// Primaries that make a gamut: the one check of color-management-v1's `set_primaries`,
    /// its mastering primaries and an EDID's chromaticities (ADR-029 decision 8). Fails with
    /// - [`ColorError::InvalidChromaticity`] unless every xy is finite with `0 ≤ x ≤ 1`,
    ///   `0 < y ≤ 1` and `x + y ≤ 1`;
    /// - [`ColorError::DegeneratePrimaries`] if the triangle's area is below
    ///   [`Primaries::MIN_TRIANGLE_AREA`];
    /// - [`ColorError::WhitePointOutside`] unless the white is strictly inside the
    ///   triangle;
    /// - [`ColorError::SingularMatrix`] if the matrix to XYZ or its inverse is not finite.
    pub fn validated(
        red: [f64; 2],
        green: [f64; 2],
        blue: [f64; 2],
        white: [f64; 2],
    ) -> Result<Self, ColorError> {
        for [x, y] in [red, green, blue, white] {
            let in_range = (0.0..=1.0).contains(&x) && y > 0.0 && y <= 1.0 && x + y <= 1.0;
            if !in_range {
                return Err(ColorError::InvalidChromaticity(x, y));
            }
        }
        // Twice the signed area of the triangle (a, b, c).
        let cross = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };
        let doubled = cross(red, green, blue);
        if doubled.abs() / 2.0 < Self::MIN_TRIANGLE_AREA {
            return Err(ColorError::DegeneratePrimaries);
        }
        // The white's barycentric weights, each the area of the triangle it makes with an
        // edge; all positive when it is inside. A weight within rounding of 0 is on an edge.
        let weights = [
            cross(white, green, blue),
            cross(red, white, blue),
            cross(red, green, white),
        ]
        .map(|w| w / doubled);
        if weights.iter().any(|&w| w <= WHITE_EDGE_WEIGHT) {
            return Err(ColorError::WhitePointOutside);
        }
        let primaries = Self {
            red,
            green,
            blue,
            white,
        };
        primaries.xyz_matrix()?.inverse()?;
        Ok(primaries)
    }

    /// The red primary's xy.
    pub fn red(&self) -> [f64; 2] {
        self.red
    }

    /// The green primary's xy.
    pub fn green(&self) -> [f64; 2] {
        self.green
    }

    /// The blue primary's xy.
    pub fn blue(&self) -> [f64; 2] {
        self.blue
    }

    /// Primaries from xy chromaticities. Fails with [`ColorError::InvalidChromaticity`]
    /// unless every coordinate is finite and every y is positive.
    pub fn new(
        red: [f64; 2],
        green: [f64; 2],
        blue: [f64; 2],
        white: [f64; 2],
    ) -> Result<Self, ColorError> {
        for [x, y] in [red, green, blue, white] {
            if !(x.is_finite() && y.is_finite() && y > 0.0) {
                return Err(ColorError::InvalidChromaticity(x, y));
            }
        }
        Ok(Self {
            red,
            green,
            blue,
            white,
        })
    }

    /// The white point's xy.
    pub fn white(&self) -> [f64; 2] {
        self.white
    }

    /// The luminance Y of linear RGB (white = 1): the middle row of the matrix to XYZ.
    pub(crate) fn luminance_row(&self) -> Result<[f64; 3], ColorError> {
        Ok(self.xyz_matrix()?.0[1])
    }

    /// The matrix from linear RGB to CIE XYZ, white at Y = 1 (SMPTE RP 177).
    fn xyz_matrix(&self) -> Result<Mat3, ColorError> {
        let xyz = |[x, y]: [f64; 2]| [x / y, 1.0, (1.0 - x - y) / y];
        let [r, g, b] = [self.red, self.green, self.blue].map(xyz);
        let primaries = Mat3([[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]]);
        // Each primary's weight is chosen so that RGB (1, 1, 1) is the white point.
        let s = primaries.inverse()?.apply(xyz(self.white));
        Ok(Mat3(
            primaries
                .0
                .map(|row| [row[0] * s[0], row[1] * s[1], row[2] * s[2]]),
        ))
    }
}

/// The matrix from linear RGB in `from` to linear RGB in `to`.
///
/// Fails with [`ColorError::WhitePointMismatch`] if the white points differ (no chromatic
/// adaptation), or [`ColorError::SingularMatrix`] if the primaries do not span a space.
pub fn rgb_to_rgb(from: &Primaries, to: &Primaries) -> Result<Mat3, ColorError> {
    if from.white != to.white {
        return Err(ColorError::WhitePointMismatch);
    }
    Ok(to.xyz_matrix()?.inverse()? * from.xyz_matrix()?)
}

/// BT.709 → BT.2020 and back, the conversion between the blend space and an HDR10 output.
pub(crate) fn bt709_bt2020() -> (Mat3, Mat3) {
    static MATRICES: std::sync::LazyLock<(Mat3, Mat3)> = std::sync::LazyLock::new(|| {
        let shared_white = "BT.709 and BT.2020 share the D65 white";
        (
            rgb_to_rgb(&Primaries::BT709, &Primaries::BT2020).expect(shared_white),
            rgb_to_rgb(&Primaries::BT2020, &Primaries::BT709).expect(shared_white),
        )
    });
    *MATRICES
}

/// The named primaries kokeWM advertises in color-management-v1
/// (`wp_color_manager_v1.primaries`; m5b-tables 1.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NamedPrimaries {
    /// srgb: BT.709.
    Srgb,
    /// bt2020: BT.2020 and BT.2100.
    Bt2020,
    /// dci_p3: SMPTE RP 431-2, white (0.314, 0.351).
    DciP3,
    /// display_p3: SMPTE EG 432-1, white D65.
    DisplayP3,
}

impl NamedPrimaries {
    /// Every named set kokeWM knows.
    pub const ALL: [NamedPrimaries; 4] = [Self::Srgb, Self::Bt2020, Self::DciP3, Self::DisplayP3];

    /// The chromaticities of the name.
    pub fn primaries(self) -> Primaries {
        match self {
            Self::Srgb => Primaries::BT709,
            Self::Bt2020 => Primaries::BT2020,
            Self::DciP3 => Primaries::DCI_P3,
            Self::DisplayP3 => Primaries::DISPLAY_P3,
        }
    }
}

/// The matrix from linear RGB in `from` to linear RGB in `to`, with the Bradford chromatic
/// adaptation from `from`'s white to `to`'s (ADR-029 decision 7: the viewer is adapted to
/// the white of what they look at). Equal whites need no adaptation: the matrix is then
/// [`rgb_to_rgb`]'s.
///
/// Fails with [`ColorError::SingularMatrix`] if the primaries do not span a space.
pub fn rgb_to_rgb_adapted(from: &Primaries, to: &Primaries) -> Result<Mat3, ColorError> {
    if from.white == to.white {
        return rgb_to_rgb(from, to);
    }
    let adaptation = bradford(white_xyz(from.white), white_xyz(to.white))?;
    let m = to.xyz_matrix()?.inverse()? * adaptation * from.xyz_matrix()?;
    if m.0.iter().flatten().all(|v| v.is_finite()) {
        Ok(m)
    } else {
        Err(ColorError::SingularMatrix)
    }
}

/// The matrix from linear RGB in `from` to the XYZ of an ICC profile's connection space, whose
/// white is D50 ([`PCS_WHITE`]) at Y = 1, with the Bradford chromatic adaptation.
///
/// Fails with [`ColorError::SingularMatrix`] if the primaries do not span a space.
pub fn rgb_to_pcs(from: &Primaries) -> Result<Mat3, ColorError> {
    Ok(bradford(white_xyz(from.white), PCS_WHITE)? * from.xyz_matrix()?)
}

/// The XYZ of the white point `[x, y]` at Y = 1.
fn white_xyz([x, y]: [f64; 2]) -> [f64; 3] {
    [x / y, 1.0, (1.0 - x - y) / y]
}

/// The Bradford adaptation of XYZ from the white `from` to the white `to` (both at Y = 1):
/// a von Kries scaling in Bradford's cone space.
fn bradford(from: [f64; 3], to: [f64; 3]) -> Result<Mat3, ColorError> {
    let (source, target) = (BRADFORD.apply(from), BRADFORD.apply(to));
    let gain = |i: usize| target[i] / source[i];
    let scale = Mat3([
        [gain(0), 0.0, 0.0],
        [0.0, gain(1), 0.0],
        [0.0, 0.0, gain(2)],
    ]);
    Ok(BRADFORD.inverse()? * scale * BRADFORD)
}
