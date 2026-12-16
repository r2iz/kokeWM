// SPDX-License-Identifier: GPL-3.0-or-later
use crate::luminance::{Nits, SignalLuminance};

// SMPTE ST 2084's constants, exact in binary.
const M1: f64 = 2610.0 / 16384.0;
const M2: f64 = 2523.0 / 4096.0 * 128.0;
const C1: f64 = 3424.0 / 4096.0;
const C2: f64 = 2413.0 / 4096.0 * 32.0;
const C3: f64 = 2392.0 / 4096.0 * 32.0;
const GAMMA: f64 = 2.2;

/// A transfer function: the relation between linear light and encoded values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransferFunction {
    /// Signed gamma 2.2: `encode(x) = sign(x)·|x|^(1/2.2)`, `decode(x) = sign(x)·|x|^2.2`.
    /// Defined on all reals, so values below 0 and above 1 survive a round trip.
    Gamma22,
    /// SMPTE ST 2084 (PQ). Linear light is normalized to 1.0 = 10000 cd/m²
    /// ([`TransferFunction::PQ_PEAK`]). PQ is defined on [0, 1]: both directions clamp
    /// their input to it first.
    Pq,
    /// The identity.
    Linear,
}

impl TransferFunction {
    /// The luminance of PQ's linear 1.0.
    pub const PQ_PEAK: Nits = Nits(10000.0);

    /// Linear light to an encoded value. NaN stays NaN.
    pub fn encode(self, linear: f64) -> f64 {
        match self {
            Self::Gamma22 => linear.abs().powf(1.0 / GAMMA).copysign(linear),
            Self::Pq => {
                let ym = linear.clamp(0.0, 1.0).powf(M1);
                ((C1 + C2 * ym) / (1.0 + C3 * ym)).powf(M2)
            }
            Self::Linear => linear,
        }
    }

    /// An encoded value to linear light. NaN stays NaN.
    pub fn decode(self, encoded: f64) -> f64 {
        match self {
            Self::Gamma22 => encoded.abs().powf(GAMMA).copysign(encoded),
            Self::Pq => {
                let p = encoded.clamp(0.0, 1.0).powf(1.0 / M2);
                ((p - C1).max(0.0) / (C2 - C3 * p)).powf(1.0 / M1)
            }
            Self::Linear => encoded,
        }
    }
}

/// Replaces NaN and ±infinity with 0, and keeps every finite value.
pub fn sanitize(x: f64) -> f64 {
    if x.is_finite() { x } else { 0.0 }
}

/// A named transfer function of a surface's image description: those of color-management-v1
/// (`wp_color_manager_v1.transfer_function`) that kokeWM decodes (ADR-029 decision 3,
/// m5b-tables 1.2). [`Tf::index`] is the integer the GPU decode reads, one to one.
///
/// Each function turns a signal E into light in two readings, both from the normative
/// appendix of color-management-v1 (docs/research/m5b-cm-appendix.md):
/// - [`Tf::light`], the appendix's light L in cd/m², with the black level L_B and the
///   maximum L_W of a [`SignalLuminance`];
/// - [`Tf::relative`], reading B of ADR-029 decision 5: `rel = (L − L_B) / (L_ref − L_B)`,
///   which takes the description's black to 0 and its reference white to 1.0, the blend
///   space's linear light before its signed gamma 2.2.
///
/// Outside the appendix's domain each function has its own rule (ADR-029 decision 6): NaN
/// and ±∞ read as 0 ([`sanitize`]); gamma22 and srgb extend signed over every real;
/// compound_power_2_4 and st2084_pq clamp to [0, 1]; bt1886 evaluates `max(E + b, 0)` without
/// clamping E; ext_linear keeps every finite value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tf {
    /// gamma22: `O = E^2.2`, `L = (L_W − L_B)·O + L_B`.
    Gamma22,
    /// srgb, advertised to version 1 only: decoded as gamma22 (ADR-029 decision 3), but a
    /// name of its own.
    Srgb,
    /// compound_power_2_4: IEC 61966-2-1's piecewise function, `L = (L_W − L_B)·O + L_B`.
    CompoundPower24,
    /// bt1886: ITU-R BT.1886, `L = a·max(E + b, 0)^2.4` with `a`, `b` from L_W and L_B.
    Bt1886,
    /// ext_linear: `O = E` over all reals, `L = (L_W − L_B)·O + L_B`.
    ExtLinear,
    /// st2084_pq: SMPTE ST 2084, `L = 10000 cd/m²·O + L_B` (L_W is unused).
    St2084Pq,
}

impl Tf {
    /// Every function, in the order of [`Tf::index`].
    pub const ALL: [Tf; 6] = [
        Self::Gamma22,
        Self::Srgb,
        Self::CompoundPower24,
        Self::Bt1886,
        Self::ExtLinear,
        Self::St2084Pq,
    ];

    /// The integer that names this function to the GPU decode (m5b-tables 4.5.6.1): its
    /// place in [`Tf::ALL`], so that 0 is the blend space's own gamma 2.2.
    pub const fn index(self) -> u32 {
        match self {
            Self::Gamma22 => 0,
            Self::Srgb => 1,
            Self::CompoundPower24 => 2,
            Self::Bt1886 => 3,
            Self::ExtLinear => 4,
            Self::St2084Pq => 5,
        }
    }

    /// The function [`Tf::index`] names, if any.
    pub fn from_index(index: u32) -> Option<Tf> {
        Self::ALL.get(usize::try_from(index).ok()?).copied()
    }

    /// The appendix's light L in cd/m² of `signal`.
    pub fn light(self, signal: f64, luminance: &SignalLuminance) -> f64 {
        let (black, unit) = (luminance.black().get(), luminance.unit().get());
        match self {
            Self::Bt1886 => Bt1886::new(luminance).light(sanitize(signal)),
            Self::St2084Pq => TransferFunction::PQ_PEAK.get() * self.optical(signal) + black,
            _ => (unit - black) * self.optical(signal) + black,
        }
    }

    /// The relative value of `signal` (reading B): `(L − L_B) / (L_ref − L_B)`.
    pub fn relative(self, signal: f64, luminance: &SignalLuminance) -> f64 {
        match self.curve(luminance) {
            Curve::Scaled(scale) => scale * self.optical(signal),
            Curve::Bt1886(c) => c.relative(sanitize(signal)),
        }
    }

    /// The signal whose relative value is `relative`: the inverse of [`Tf::relative`] where
    /// that is one to one. Below a function's range it gives the signal of its smallest
    /// value, above a clamped function's range its largest; NaN and ±∞ read as 0.
    pub fn signal(self, relative: f64, luminance: &SignalLuminance) -> f64 {
        let relative = sanitize(relative);
        match self.curve(luminance) {
            Curve::Scaled(scale) => self.electrical(relative / scale),
            Curve::Bt1886(c) => c.signal(relative),
        }
    }

    /// The normalized light O of `signal`, by this function's domain rule.
    fn optical(self, signal: f64) -> f64 {
        let e = sanitize(signal);
        match self {
            Self::Gamma22 | Self::Srgb => TransferFunction::Gamma22.decode(e),
            Self::CompoundPower24 => {
                let e = e.clamp(0.0, 1.0);
                if e < IEC_BREAK {
                    e / IEC_SLOPE
                } else {
                    ((e + IEC_OFFSET) / (1.0 + IEC_OFFSET)).powf(IEC_POWER)
                }
            }
            Self::ExtLinear => e,
            Self::St2084Pq => TransferFunction::Pq.decode(e),
            Self::Bt1886 => unreachable!("bt1886 has no normalized light in the appendix"),
        }
    }

    /// The signal of the normalized light `optical`: the inverse of [`Tf::optical`].
    fn electrical(self, optical: f64) -> f64 {
        let o = sanitize(optical);
        match self {
            Self::Gamma22 | Self::Srgb => TransferFunction::Gamma22.encode(o),
            Self::CompoundPower24 => {
                let o = o.clamp(0.0, 1.0);
                if o <= IEC_BREAK / IEC_SLOPE {
                    o * IEC_SLOPE
                } else {
                    // The power piece starts 2.3e-9 below the break (the standard's rounded
                    // constants): held at the break, the inverse never decreases (J-2421).
                    ((1.0 + IEC_OFFSET) * o.powf(1.0 / IEC_POWER) - IEC_OFFSET).max(IEC_BREAK)
                }
            }
            Self::ExtLinear => o,
            Self::St2084Pq => TransferFunction::Pq.encode(o),
            Self::Bt1886 => unreachable!("bt1886 has no normalized light in the appendix"),
        }
    }

    /// The GPU decode's coefficients of this function under `luminance` (m5b-tables
    /// 4.5.6.1): the scale `s` and `(p0, p1, p2)`, which are bt1886's `(b, c, d)` and 0 for
    /// every other function.
    pub(crate) fn decode_coefficients(self, luminance: &SignalLuminance) -> (f64, [f64; 3]) {
        match self.curve(luminance) {
            Curve::Scaled(scale) => (scale, [0.0; 3]),
            Curve::Bt1886(c) => (1.0, [c.b, c.c, c.d]),
        }
    }

    /// The shape of [`Tf::relative`] under `luminance`: the GPU decode's `s` and, for
    /// bt1886, its `b`, `c` and `d` (m5b-tables 4.5.6.1).
    fn curve(self, luminance: &SignalLuminance) -> Curve {
        let black = luminance.black().get();
        let span = luminance.reference_white().get() - black;
        match self {
            Self::St2084Pq => Curve::Scaled(TransferFunction::PQ_PEAK.get() / span),
            Self::Bt1886 => Curve::Bt1886(Bt1886::new(luminance)),
            _ => Curve::Scaled((luminance.unit().get() - black) / span),
        }
    }
}

// IEC 61966-2-1's piecewise function (the appendix's compound_power_2_4).
const IEC_BREAK: f64 = 0.04045;
const IEC_SLOPE: f64 = 12.92;
const IEC_OFFSET: f64 = 0.055;
const IEC_POWER: f64 = 2.4;
const BT1886_GAMMA: f64 = 2.4;

enum Curve {
    /// `rel = s·O`.
    Scaled(f64),
    Bt1886(Bt1886),
}

/// ITU-R BT.1886 under one pair of luminances: `L = a·max(E + b, 0)^2.4` and its reading B,
/// `rel = c·max(E + b, 0)^2.4 − d` with `c = a / (L_ref − L_B)`, `d = L_B / (L_ref − L_B)`.
struct Bt1886 {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
}

impl Bt1886 {
    fn new(luminance: &SignalLuminance) -> Self {
        let black = luminance.black().get();
        let root = |l: f64| l.powf(1.0 / BT1886_GAMMA);
        let span = root(luminance.unit().get()) - root(black);
        let (a, b) = (span.powf(BT1886_GAMMA), root(black) / span);
        let reference_span = luminance.reference_white().get() - black;
        Self {
            a,
            b,
            c: a / reference_span,
            d: black / reference_span,
        }
    }

    fn base(&self, e: f64) -> f64 {
        (e + self.b).max(0.0).powf(BT1886_GAMMA)
    }

    fn light(&self, e: f64) -> f64 {
        self.a * self.base(e)
    }

    fn relative(&self, e: f64) -> f64 {
        self.c * self.base(e) - self.d
    }

    fn signal(&self, relative: f64) -> f64 {
        ((relative + self.d) / self.c)
            .max(0.0)
            .powf(1.0 / BT1886_GAMMA)
            - self.b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AP-13: the appendix's PQ constants, as decimals.
    #[test]
    fn the_pq_constants_are_the_appendix_values() {
        assert_eq!(M1, 0.1593017578125);
        assert_eq!(M2, 78.84375);
        assert_eq!(C1, 0.8359375);
        assert_eq!(C1, C3 - C2 + 1.0);
        assert_eq!(C2, 18.8515625);
        assert_eq!(C3, 18.6875);
    }
}
