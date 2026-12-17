// SPDX-License-Identifier: GPL-3.0-or-later
//! A surface's color, from the state its last commit applied ([`SurfaceColorState`]): how
//! its buffer's values read into the blend space ([`SurfaceDecode`], the same on every
//! output) and whether the buffer may bypass composition ([`ScanoutEligibility`]). The pair
//! is the [`SurfaceColorPlan`] (ADR-029 decisions 9, 27 and 28).

use crate::adapt::{AdaptKind, OutputAdapt};
use crate::blend_space::BlendSpace;
use crate::description::ImageDescription;
use crate::error::ColorError;
use crate::luminance::{DisplayLuminance, Nits, SignalLuminance};
use crate::mat3::Mat3;
use crate::output::{EncodePlan, OutputColor};
use crate::primaries::{Primaries, rgb_to_rgb_adapted};
use crate::transfer::{Tf, sanitize};
use crate::ycbcr::{ChromaLocation, CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};

/// How a matrix may differ from the identity and still count as it (m5b-plan 4.5).
const IDENTITY_TOLERANCE: f64 = 1e-6;

/// Relative tolerance on PQ reference-white span `(L_ref - L_B)` against the output's
/// `reference_white`: admits both `L_B = 0` (the compositor's preferred description) and
/// protocol-default PQ `L_B = 0.005` across `80..=480` cd/m² (< 0.02 10-bit LSB) while
/// rejecting mismatched reference whites or elevated black levels.
const PQ_REFERENCE_TOLERANCE: f64 = 1e-4;

fn is_identity_matrix(matrix: Mat3) -> bool {
    matrix
        .0
        .iter()
        .flatten()
        .zip(Mat3::IDENTITY.0.iter().flatten())
        .all(|(m, i)| (m - i).abs() <= IDENTITY_TOLERANCE)
}

/// How the alpha channel weighs the color channels (color-representation-v1's
/// `alpha_mode`). Unset, it is premultiplied electrical, Wayland's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AlphaMode {
    /// The encoded values are multiplied by α.
    #[default]
    PremultipliedElectrical,
    /// The linear values are multiplied by α, then encoded.
    PremultipliedOptical,
    /// α has not been multiplied in.
    Straight,
}

/// What a buffer's values are, as far as the decode cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BufferFormat {
    /// 8-bit RGB (XR24, AR24 and their orders): values in [0, 1].
    Unorm8Rgb,
    /// 10-bit RGB (AR30, XR30, AB30, XB30): values in [0, 1].
    Unorm10Rgb,
    /// Half-float RGB (ABGR16161616F, XBGR16161616F): any FP16 value.
    Float16Rgb,
    /// 4:2:0 YCbCr (NV12, P010) of codes of `CodeDepth` bits.
    Ycbcr420(CodeDepth),
}

impl BufferFormat {
    /// Whether the values are UNORM RGB, which cannot leave [0, 1].
    pub fn is_unorm_rgb(self) -> bool {
        matches!(self, Self::Unorm8Rgb | Self::Unorm10Rgb)
    }

    fn is_ycbcr(self) -> bool {
        matches!(self, Self::Ycbcr420(_))
    }
}

/// A surface's color-representation-v1 state. Unset fields are `None` (and premultiplied
/// electrical α).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Representation {
    /// `set_alpha_mode`.
    pub alpha: AlphaMode,
    /// `set_coefficients_and_range`.
    pub ycbcr: Option<YcbcrModel>,
    /// `set_chroma_location`.
    pub chroma_location: Option<ChromaLocation>,
}

impl Representation {
    /// Whether the coefficients, the range or the chroma location are set: what an
    /// unconverted plane would not show.
    pub fn has_metadata(&self) -> bool {
        self.ycbcr.is_some() || self.chroma_location.is_some()
    }

    /// Whether the representation can describe a buffer of `format` (CR:385-395): the
    /// identity coefficients (full range) belong to RGB formats, the others to YCbCr ones,
    /// and a chroma location to a subsampled format.
    pub fn fits(&self, format: BufferFormat) -> bool {
        let coefficients = self.ycbcr.is_none_or(|m| match m.coefficients {
            YcbcrCoefficients::Identity => !format.is_ycbcr() && m.range == YcbcrRange::Full,
            _ => format.is_ycbcr(),
        });
        let location = self.chroma_location.is_none() || format.is_ycbcr();
        coefficients && location
    }
}

/// The color state a surface's last commit applied: its image description, its
/// representation and its buffer's format (m5b-plan 3 の 14).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceColorState {
    /// color-management-v1's description, or `None` for untagged content.
    pub description: Option<ImageDescription>,
    /// color-representation-v1's state.
    pub representation: Representation,
    /// The buffer's format.
    pub format: BufferFormat,
}

impl SurfaceColorState {
    /// A buffer of `format` with no color state.
    pub fn untagged(format: BufferFormat) -> Self {
        Self {
            description: None,
            representation: Representation::default(),
            format,
        }
    }
}

/// Why a surface's color state has no decode.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum DecodeError {
    /// The representation does not fit the buffer's format ([`Representation::fits`]): the
    /// protocol's `pixel_format` error.
    #[error("the color representation does not fit the buffer's format")]
    RepresentationMismatch,
    /// The description's primaries have no matrix to BT.709 (a white Bradford cannot adapt).
    #[error("the primaries have no matrix to the blend space: {0}")]
    Primaries(ColorError),
}

/// The YCbCr part of a decode: the model, the depth of the codes and where the chroma
/// samples sit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct YcbcrDecode {
    /// The matrix and range.
    pub model: YcbcrModel,
    /// The bits of the codes.
    pub depth: CodeDepth,
    /// The chroma samples' location.
    pub chroma_location: ChromaLocation,
}

/// How a surface's samples read into the [`BlendSpace`] (ADR-029 decision 9): the same on
/// every output (m5b-plan 3 の 16). [`SurfaceDecode::apply`] is the CPU reference of the
/// GPU decode, in its order:
///
/// 1. YCbCr to R'G'B' (K6's [`YcbcrModel`]), unclamped;
/// 2. α sanitized and clamped to [0, 1]; α = 0 is transparent black;
/// 3. the transfer function by α's form: premultiplied electrical `rel(rgb / a)`,
///    premultiplied optical `rel(rgb) / a`, straight `rel(rgb)` ([`Tf::relative`]: the
///    description's black to 0, its reference white to 1);
/// 4. the description's primaries to BT.709 (Bradford included);
/// 5. signed gamma 2.2, within the blend space's ±65504, premultiplied by a again.
///
/// The window's opacity and coverage come after ([`SurfaceDecode::apply_covered`]). NaN
/// and ±∞ read as 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceDecode {
    ycbcr: Option<YcbcrDecode>,
    alpha: AlphaMode,
    tf: Tf,
    luminance: SignalLuminance,
    matrix: Mat3,
    scale: f64,
    coefficients: [f64; 3],
    headroom: f64,
    declared_peak: Option<Nits>,
    format: BufferFormat,
    untagged: bool,
    has_representation_metadata: bool,
}

impl SurfaceDecode {
    /// The decode of `state`. Untagged content reads as the blend space itself (gamma22 on
    /// BT.709, its maximum at the reference white); untagged YCbCr is bt709 limited with
    /// chroma at type 0 (ADR-029 decision 21).
    ///
    /// Fails with [`DecodeError::RepresentationMismatch`] if the representation does not
    /// fit the format, and with [`DecodeError::Primaries`] if the primaries have no matrix
    /// to BT.709.
    pub fn from_state(state: &SurfaceColorState) -> Result<Self, DecodeError> {
        let representation = state.representation;
        if !representation.fits(state.format) {
            return Err(DecodeError::RepresentationMismatch);
        }
        let ycbcr = match state.format {
            BufferFormat::Ycbcr420(depth) => Some(YcbcrDecode {
                model: representation.ycbcr.unwrap_or(YcbcrModel::new(
                    YcbcrCoefficients::Bt709,
                    YcbcrRange::Limited,
                )),
                depth,
                chroma_location: representation
                    .chroma_location
                    .unwrap_or(ChromaLocation::Type0),
            }),
            // (identity, full) on RGB changes nothing.
            _ => None,
        };
        let (tf, luminance, primaries, headroom) = match &state.description {
            Some(d) => (d.tf(), d.luminance(), d.primaries(), d.headroom()),
            None => (
                Tf::Gamma22,
                SignalLuminance::default_for(Tf::Gamma22),
                Primaries::BT709,
                1.0,
            ),
        };
        let matrix = if primaries == Primaries::BT709 {
            Mat3::IDENTITY
        } else {
            rgb_to_rgb_adapted(&primaries, &Primaries::BT709).map_err(DecodeError::Primaries)?
        };
        let (scale, coefficients) = tf.decode_coefficients(&luminance);
        Ok(Self {
            ycbcr,
            alpha: representation.alpha,
            tf,
            luminance,
            matrix,
            scale,
            coefficients,
            headroom,
            declared_peak: state.description.as_ref().and_then(|description| {
                description
                    .max_cll()
                    .or_else(|| description.mastering_luminance().map(|m| m.max()))
            }),
            format: state.format,
            has_representation_metadata: representation.has_metadata(),
            untagged: state.description.is_none()
                && representation == Representation::default()
                && !state.format.is_ycbcr(),
        })
    }

    /// The premultiplied blend-space RGBA of one sample: (R, G, B, α), or for YCbCr
    /// (Y, Cb, Cr, α) normalized as a UNORM view reads them. Filtering comes before: the
    /// reference decodes the filtered sample, as the GPU does. NaN and ±∞ read as 0 first,
    /// whatever the decode (ADR-029 decision 6, CP-M5b-3 J3-2). The identity decode leaves
    /// the sample as it is then, and so does untagged content, which is the blend space as it
    /// is (an FP16 buffer's finite values too, beyond [0, 1]: ADR-029 decision 22, CP-M5b-2
    /// I2-2).
    pub fn apply(&self, sample: [f64; 4]) -> [f64; 4] {
        let sample = sample.map(sanitize);
        if self.is_identity() || self.untagged {
            return sample;
        }
        let [c0, c1, c2, a] = sample;
        let a = a.clamp(0.0, 1.0);
        if a == 0.0 {
            return [0.0; 4];
        }
        let signal = match &self.ycbcr {
            Some(y) => y.model.decode(y.depth).apply([c0, c1, c2]),
            None => [c0, c1, c2],
        };
        let rel = |e: f64| self.tf.relative(e, &self.luminance);
        let linear = signal.map(|e| match self.alpha {
            AlphaMode::PremultipliedElectrical => rel(e / a),
            AlphaMode::PremultipliedOptical => rel(e) / a,
            AlphaMode::Straight => rel(e),
        });
        let [r, g, b] = self.matrix.apply(linear).map(|v| {
            BlendSpace::TRANSFER
                .encode(v)
                .clamp(-BlendSpace::NEG_RANGE, BlendSpace::MAX_HEADROOM)
                * a
        });
        [r, g, b, a]
    }

    /// [`SurfaceDecode::apply`] under the window's opacity and the edge's coverage, both
    /// in `coverage`: they scale the decoded premultiplied RGBA as a whole (the GPU's
    /// `pc.color.a`). A coverage that is not a number is 0; it is clamped to [0, 1].
    pub fn apply_covered(&self, sample: [f64; 4], coverage: f64) -> [f64; 4] {
        let coverage = sanitize(coverage).clamp(0.0, 1.0);
        self.apply(sample).map(|v| v * coverage)
    }

    /// Whether the decode changes nothing (m5b-plan 4.5, ADR-029 decision 9): gamma22 or
    /// v1's srgb with the maximum at the reference white, BT.709 primaries, premultiplied
    /// electrical α, no YCbCr, and a UNORM RGB format (an FP16 buffer's values are not
    /// bounded, so even the identity description gets the clamp of its window).
    pub fn is_identity(&self) -> bool {
        matches!(self.tf, Tf::Gamma22 | Tf::Srgb)
            && self.luminance.unit() == self.luminance.reference_white()
            && is_identity_matrix(self.matrix)
            && self.alpha == AlphaMode::PremultipliedElectrical
            && self.ycbcr.is_none()
            && self.format.is_unorm_rgb()
    }

    /// Whether the surface has no color state at all: no description, no representation
    /// and an RGB format. Untagged content keeps its contract on every output: it is the
    /// blend space as it is, never adapted (ADR-029 decision 10).
    pub fn is_untagged(&self) -> bool {
        self.untagged
    }

    /// The content's declared headroom over its reference white
    /// ([`ImageDescription::headroom`]); 1 for untagged content.
    pub fn headroom(&self) -> f64 {
        self.headroom
    }

    /// The transfer function.
    pub fn tf(&self) -> Tf {
        self.tf
    }

    /// The form of α.
    pub fn alpha(&self) -> AlphaMode {
        self.alpha
    }

    /// The luminances the transfer function reads the signal with.
    pub fn luminance(&self) -> SignalLuminance {
        self.luminance
    }

    /// The matrix from the description's linear primaries to linear BT.709, Bradford
    /// included; the exact identity for BT.709's.
    pub fn matrix(&self) -> Mat3 {
        self.matrix
    }

    /// The GPU decode's scale `s` (m5b-tables 4.5.6.1): `rel = s·O`, 1 for bt1886.
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// The GPU decode's `(p0, p1, p2)` (m5b-tables 4.5.6.1): bt1886's `(b, c, d)`, 0 for
    /// every other function.
    pub fn tf_coefficients(&self) -> [f64; 3] {
        self.coefficients
    }

    /// The YCbCr part, for a YCbCr buffer.
    pub fn ycbcr(&self) -> Option<YcbcrDecode> {
        self.ycbcr
    }

    /// The buffer's format.
    pub fn format(&self) -> BufferFormat {
        self.format
    }
}

/// Why a buffer may not bypass composition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScanoutBlock {
    /// The format does not match the target's RGB depth.
    Format,
    /// α is not premultiplied electrical.
    Alpha,
    /// The representation sets coefficients, a range or a chroma location.
    Representation,
    /// The color transform would change the image.
    ColorManaged,
    /// The output's encode changes code values (HDR): its planes would show the buffer's
    /// values unencoded.
    OutputEncode,
}

/// Whether a surface's buffer may be scanned out as it is (ADR-029 decision 27): only
/// what composition would show unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScanoutEligibility {
    /// The buffer may bypass composition.
    Eligible,
    /// It may not, for the first reason found.
    Ineligible(ScanoutBlock),
}

impl ScanoutEligibility {
    /// The eligibility on an output with `encode`: none where the encode does not pass
    /// code values through ([`EncodePlan::code_values_pass_through`]; HDR outputs).
    pub fn on_output(self, encode: &EncodePlan) -> Self {
        match self {
            Self::Eligible if !encode.code_values_pass_through() => {
                Self::Ineligible(ScanoutBlock::OutputEncode)
            }
            other => other,
        }
    }

    /// Whether the buffer may bypass composition.
    pub fn is_eligible(self) -> bool {
        self == Self::Eligible
    }
}

/// The output format and color mode a surface's buffer is checked against for direct scanout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScanoutTarget {
    /// 8-bit SDR RGB output (`OutputColor::Sdr`, 8 bpc).
    Sdr8,
    /// 10-bit SDR RGB output (`OutputColor::Sdr`, 10 bpc).
    Sdr10,
    /// 10-bit HDR10 PQ/BT.2020. Trusts the client's MaxCLL or mastering peak as a pixel bound.
    Hdr10 {
        /// The output's configured SDR reference white (cd/m²).
        reference_white: Nits,
        /// The output display's luminance range.
        display: DisplayLuminance,
    },
}

/// What a surface's applied color state means (m5b-plan 3 の 23): the decode composition
/// needs and whether the buffer may bypass it, found apart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceColorPlan {
    composite: SurfaceDecode,
}

impl SurfaceColorPlan {
    /// The plan of `state`. Fails as [`SurfaceDecode::from_state`] does.
    pub fn new(state: &SurfaceColorState) -> Result<Self, DecodeError> {
        Ok(Self {
            composite: SurfaceDecode::from_state(state)?,
        })
    }

    /// The decode composition runs.
    pub fn composite(&self) -> &SurfaceDecode {
        &self.composite
    }

    /// Whether the buffer may bypass composition on an 8-bit SDR output, before the output
    /// is known ([`ScanoutEligibility::on_output`]).
    pub fn scanout(&self) -> ScanoutEligibility {
        self.scanout_for(ScanoutTarget::Sdr8)
    }

    /// Whether the buffer may bypass composition on `target`, derived from the actual decode,
    /// adaptation, luminance scale, and encode transform for that output.
    pub fn scanout_for(&self, target: ScanoutTarget) -> ScanoutEligibility {
        self.composite.scanout_for(target)
    }
}

impl SurfaceDecode {
    /// Checks the committed decode against the output without rebuilding the color transform.
    pub fn scanout_for(&self, target: ScanoutTarget) -> ScanoutEligibility {
        use ScanoutEligibility::{Eligible, Ineligible};
        let format = match target {
            ScanoutTarget::Sdr8 => BufferFormat::Unorm8Rgb,
            ScanoutTarget::Sdr10 | ScanoutTarget::Hdr10 { .. } => BufferFormat::Unorm10Rgb,
        };
        if self.format != format {
            return Ineligible(ScanoutBlock::Format);
        }
        if self.alpha != AlphaMode::PremultipliedElectrical {
            return Ineligible(ScanoutBlock::Alpha);
        }
        if self.has_representation_metadata {
            return Ineligible(ScanoutBlock::Representation);
        }
        let identity = match target {
            ScanoutTarget::Sdr8 | ScanoutTarget::Sdr10 => self.is_identity(),
            ScanoutTarget::Hdr10 {
                reference_white,
                display,
            } => {
                let output = OutputColor::Hdr10 {
                    reference_white,
                    display,
                };
                let Ok(target) = output.adapt_target() else {
                    return Ineligible(ScanoutBlock::OutputEncode);
                };
                let span = self.luminance.reference_white().get() - self.luminance.black().get();
                let white = reference_white.get();
                // Direct scanout cannot enforce ClampOnly on pixels above the declared peak.
                self.tf == Tf::St2084Pq
                    && self.declared_peak.is_some_and(|peak| {
                        peak.get() > self.luminance.black().get()
                            && peak.get() <= display.peak.get()
                    })
                    && ((span - white) / white).abs() <= PQ_REFERENCE_TOLERANCE
                    && is_identity_matrix(crate::primaries::bt709_bt2020().0 * self.matrix)
                    && OutputAdapt::for_window(target, [self]).kind() != AdaptKind::Curve
            }
        };
        if identity {
            Eligible
        } else {
            Ineligible(ScanoutBlock::ColorManaged)
        }
    }
}
