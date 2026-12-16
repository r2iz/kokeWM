// SPDX-License-Identifier: GPL-3.0-or-later
//! Color differences for M1b's blend-space comparison: ICtCp (ITU-R BT.2100), ΔE_ITP
//! (ITU-R BT.2124) and the hue angle. Test support only (feature `testing`).

use crate::mat3::Mat3;
use crate::transfer::TransferFunction;

/// BT.2100's linear BT.2020 RGB → LMS.
const LMS: Mat3 = Mat3([
    [1688.0 / 4096.0, 2146.0 / 4096.0, 262.0 / 4096.0],
    [683.0 / 4096.0, 2951.0 / 4096.0, 462.0 / 4096.0],
    [99.0 / 4096.0, 309.0 / 4096.0, 3688.0 / 4096.0],
]);
/// BT.2100's PQ-encoded L'M'S' → ICtCp.
const ICTCP: Mat3 = Mat3([
    [0.5, 0.5, 0.0],
    [6610.0 / 4096.0, -13613.0 / 4096.0, 7003.0 / 4096.0],
    [17933.0 / 4096.0, -17390.0 / 4096.0, -543.0 / 4096.0],
]);

/// A color in ICtCp (ITU-R BT.2100, the PQ variant).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ictcp {
    /// Intensity.
    pub i: f64,
    /// The blue-yellow axis.
    pub ct: f64,
    /// The red-green axis.
    pub cp: f64,
}

impl Ictcp {
    /// The ICtCp of display light: linear BT.2020 RGB in cd/m². Light outside the BT.2020
    /// gamut or above 10000 cd/m² is clamped in LMS (PQ's domain).
    pub fn from_bt2020_nits(rgb: [f64; 3]) -> Self {
        let pq_linear = rgb.map(|v| v / TransferFunction::PQ_PEAK.get());
        let lms = LMS.apply(pq_linear).map(|v| TransferFunction::Pq.encode(v));
        let [i, ct, cp] = ICTCP.apply(lms);
        Self { i, ct, cp }
    }

    /// The hue angle `atan2(Cp, Ct)` in degrees, in [-180, 180]. Meaningless for neutral
    /// colors (Ct = Cp = 0).
    pub fn hue_degrees(&self) -> f64 {
        self.cp.atan2(self.ct).to_degrees()
    }
}

/// ΔE_ITP (ITU-R BT.2124): `720·√(ΔI² + ΔT² + ΔP²)` with T = Ct / 2 and P = Cp. 1.0 is
/// about one just-noticeable difference.
pub fn delta_e_itp(a: &Ictcp, b: &Ictcp) -> f64 {
    let (di, dt, dp) = (a.i - b.i, (a.ct - b.ct) / 2.0, a.cp - b.cp);
    720.0 * (di * di + dt * dt + dp * dp).sqrt()
}

/// How far the hue turns from `from` to `to`, in degrees, in (-180, 180].
pub fn hue_shift(from: &Ictcp, to: &Ictcp) -> f64 {
    let shift = (to.hue_degrees() - from.hue_degrees()).rem_euclid(360.0);
    if shift > 180.0 { shift - 360.0 } else { shift }
}
