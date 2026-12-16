// SPDX-License-Identifier: GPL-3.0-or-later
use crate::adapt::{AdaptKind, AdaptTarget, OutputAdapt, TargetGamut};
use crate::blend_space::BlendSpace;
use crate::error::ColorError;
use crate::luminance::{DisplayLuminance, Nits};
use crate::mat3::Mat3;
use crate::primaries::bt709_bt2020;
use crate::tonemap::ToneCurve;
use crate::transfer::{TransferFunction, sanitize};

/// How an output shows color. The encode, the scanout depth and the connector state all
/// follow this one choice. A capture's encode target is one too: an HDR output's capture
/// is [`OutputColor::Sdr`] (clipped) or [`OutputColor::SdrToneMapped`] (ADR-029 decision
/// 25).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OutputColor {
    /// SDR: BT.709, gamma 2.2, the same encoding as the blend space; blend-space 1.0 is
    /// the display's white.
    Sdr,
    /// HDR10: BT.2020 primaries and PQ.
    Hdr10 {
        /// The luminance of blend-space 1.0, the white of SDR content.
        reference_white: Nits,
        /// What the display can show (its HDR metadata). The encode does not tone map:
        /// the windows whose content is brighter are adapted to the peak before they are
        /// composited ([`OutputAdapt`], [`OutputColor::adapt_target`]).
        display: DisplayLuminance,
    },
    /// The SDR capture of an HDR10 output that shows HDR content (ADR-029 decision 25):
    /// the whole output tone mapped to SDR white (limit 1) and gamut-mapped into BT.709,
    /// then SDR's encode. SDR white drops to linear 0.9 (8-bit 243). Never an output's own
    /// color.
    SdrToneMapped {
        /// The HDR output's reference white: the luminance of blend-space 1.0.
        reference_white: Nits,
        /// What the HDR output's display shows. The capture's curve does not depend on it.
        source: DisplayLuminance,
    },
}

impl OutputColor {
    /// What the output asks of the windows it shows (ADR-029 decision 10): limit 1 in
    /// BT.709 for SDR and the capture, the display's peak over the reference white in
    /// BT.2020 for HDR10. Fails with [`ColorError::InvalidLimit`] if that ratio is not a
    /// finite, positive number (a peak or a reference white of 0).
    pub fn adapt_target(&self) -> Result<AdaptTarget, ColorError> {
        match self {
            Self::Sdr | Self::SdrToneMapped { .. } => Ok(AdaptTarget::sdr()),
            Self::Hdr10 {
                reference_white,
                display,
            } => AdaptTarget::new(
                display.peak.get() / reference_white.get(),
                TargetGamut::Bt2020,
            ),
        }
    }

    /// The encode of this output.
    pub fn encode_plan(&self) -> EncodePlan {
        match self {
            Self::Sdr => EncodePlan(Plan::Sdr),
            Self::Hdr10 {
                reference_white, ..
            } => {
                let (matrix, inverse) = bt709_bt2020();
                EncodePlan(Plan::Pq {
                    matrix,
                    inverse,
                    scale: reference_white.get() / TransferFunction::PQ_PEAK.get(),
                })
            }
            Self::SdrToneMapped { .. } => EncodePlan(Plan::SdrAdapted {
                adapt: OutputAdapt::tone_mapping(AdaptTarget::sdr()),
            }),
        }
    }
}

/// The encode pass's formula for one output: blend-space values to the output's code
/// values in [0, 1]. Made only by [`OutputColor::encode_plan`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EncodePlan(Plan);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Plan {
    Sdr,
    Pq {
        matrix: Mat3,
        inverse: Mat3,
        scale: f64,
    },
    /// SDR's encode after `adapt`, an adaptation toward SDR: the tone-mapped capture's
    /// curve, or the gamut-mapped capture's clamp.
    SdrAdapted {
        adapt: OutputAdapt,
    },
}

/// The parameters of a PQ encode, for the encode shader.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PqParams {
    /// From linear BT.709 to linear output primaries.
    pub matrix: Mat3,
    /// The factor from linear light (1.0 = reference white) to PQ's linear (1.0 =
    /// 10000 cd/m²): reference white / 10000 cd/m².
    pub scale: f64,
}

impl EncodePlan {
    /// The capture of an image of decoded values whose window is adapted to SDR by the clamp
    /// (a wide-gamut SDR window's layer, [`AdaptKind::ClampOnly`](crate::AdaptKind): its
    /// headroom is SDR white's): the clamp at SDR white on BT.2020's maxRGB and the gamut
    /// map into BT.709, then SDR's encode, so that it shows what an SDR output shows of the
    /// window (J-3043; SDR's encode alone would clip the colors outside BT.709 channel by
    /// channel). Inside BT.709 and SDR white it is SDR's encode. Never an output's own.
    pub fn sdr_gamut_mapped() -> Self {
        EncodePlan(Plan::SdrAdapted {
            adapt: OutputAdapt::clamping(AdaptTarget::sdr()),
        })
    }

    /// The adaptation toward SDR that the encode runs before SDR's encode (the tone-mapped
    /// capture's curve, the gamut-mapped capture's clamp), or `None` for SDR and PQ.
    pub fn sdr_adaptation(&self) -> Option<OutputAdapt> {
        match self.0 {
            Plan::SdrAdapted { adapt } => Some(adapt),
            Plan::Sdr | Plan::Pq { .. } => None,
        }
    }

    /// Whether the encode leaves code values as they are: a client buffer scanned out on a
    /// plane, which bypasses the encode, shows what the encode would have shown. True for
    /// SDR (its clamp leaves every value in [0, 1] as it is), false for PQ and the
    /// tone-mapped capture.
    pub fn code_values_pass_through(&self) -> bool {
        match self.0 {
            Plan::Sdr => true,
            Plan::Pq { .. } | Plan::SdrAdapted { .. } => false,
        }
    }

    /// Whether blending code values gives what blending in the blend space and encoding
    /// gives: a plane that KMS blends over the output's code values (the cursor plane)
    /// looks as it would composited. True for SDR (the encode is the identity on [0, 1]),
    /// false for PQ and the tone-mapped capture (non-linear).
    pub fn blends_in_code_space(&self) -> bool {
        match self.0 {
            Plan::Sdr => true,
            Plan::Pq { .. } | Plan::SdrAdapted { .. } => false,
        }
    }

    /// The tone curve of the tone-mapped capture's encode (before its gamut map into
    /// BT.709 and SDR's encode), or `None` for SDR, PQ and the gamut-mapped capture, which
    /// have none.
    pub fn tone_curve(&self) -> Option<ToneCurve> {
        match self.0 {
            Plan::SdrAdapted { adapt } if adapt.kind() == AdaptKind::Curve => {
                Some(adapt.target().curve())
            }
            Plan::Sdr | Plan::Pq { .. } | Plan::SdrAdapted { .. } => None,
        }
    }

    /// The parameters of a PQ encode, or `None` for SDR and the tone-mapped capture.
    pub fn pq(&self) -> Option<PqParams> {
        match self.0 {
            Plan::Sdr | Plan::SdrAdapted { .. } => None,
            Plan::Pq { matrix, scale, .. } => Some(PqParams { matrix, scale }),
        }
    }

    /// Encodes one pixel's blend-space RGB into code values in [0, 1], with the formula
    /// the GPU encode runs:
    /// - SDR (M1a's encode, unchanged): NaN becomes 0, then each value is clamped to
    ///   [0, 1] (so +∞ becomes 1).
    /// - PQ: NaN and ±∞ become 0 ([`sanitize`](crate::sanitize)), then signed gamma 2.2
    ///   decode, BT.709 → BT.2020, × reference white / 10000 cd/m², clamp to [0, 1], PQ.
    ///   There is no tone mapping and no gamut mapping beyond the clamp.
    /// - The tone-mapped capture: the whole output adapted as a window under the curve
    ///   toward SDR white is ([`OutputAdapt::apply`] on an opaque pixel: the curve on
    ///   BT.2020's maxRGB, the gamut map into BT.709's [0, 1]), then SDR's encode. Inside
    ///   the knee and the gamut it is the identity.
    /// - The gamut-mapped capture: likewise with the clamp at SDR white instead of the curve
    ///   ([`EncodePlan::sdr_gamut_mapped`]). Inside SDR white and the gamut it is the
    ///   identity.
    pub fn apply(&self, blend_rgb: [f64; 3]) -> [f64; 3] {
        match self.0 {
            Plan::Sdr => blend_rgb.map(clamp_code),
            Plan::SdrAdapted { adapt } => {
                let [r, g, b, _] = adapt.apply([blend_rgb[0], blend_rgb[1], blend_rgb[2], 1.0]);
                [r, g, b].map(clamp_code)
            }
            Plan::Pq { matrix, scale, .. } => {
                let linear = blend_rgb.map(|v| BlendSpace::TRANSFER.decode(sanitize(v)));
                matrix
                    .apply(linear)
                    .map(|v| TransferFunction::Pq.encode(clamp_code(v * scale)))
            }
        }
    }

    /// The blend-space RGB that [`EncodePlan::apply`] encodes into `code`: `apply(invert(c))`
    /// is `c` for every code PQ reaches (from PQ(0) ≈ 7.3e-7 to 1), and `invert(apply(x))`
    /// is `x` wherever `apply` does not clamp.
    ///
    /// Fails with [`ColorError::CodeOutOfRange`] if a value is outside [0, 1] or not finite,
    /// with [`ColorError::ZeroReferenceWhite`] if the plan encodes everything as black, and
    /// with [`ColorError::NotOneToOne`] for the tone-mapped and the gamut-mapped capture,
    /// whose gamut maps take many colors to one.
    pub fn invert(&self, code: [f64; 3]) -> Result<[f64; 3], ColorError> {
        if let Some(&bad) = code.iter().find(|v| !(0.0..=1.0).contains(*v)) {
            return Err(ColorError::CodeOutOfRange(bad));
        }
        match self.0 {
            Plan::Sdr => Ok(code),
            Plan::SdrAdapted { .. } => Err(ColorError::NotOneToOne),
            Plan::Pq { scale: 0.0, .. } => Err(ColorError::ZeroReferenceWhite),
            Plan::Pq { inverse, scale, .. } => {
                let linear = inverse.apply(code.map(|v| TransferFunction::Pq.decode(v) / scale));
                Ok(linear.map(|v| BlendSpace::TRANSFER.encode(v)))
            }
        }
    }
}

/// M1a's clamp of a code value: NaN becomes 0, then [0, 1]. In the PQ encode no NaN is
/// left after `sanitize` for values the FP16 scene holds; the rule only keeps `apply`
/// total for larger f64 inputs, whose decode overflows.
fn clamp_code(v: f64) -> f64 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}
