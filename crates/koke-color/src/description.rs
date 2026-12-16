// SPDX-License-Identifier: GPL-3.0-or-later
use crate::error::ColorError;
use crate::luminance::{Nits, SignalLuminance};
use crate::primaries::{NamedPrimaries, Primaries};
use crate::transfer::Tf;

/// Windows-scRGB's largest value, 125.0, is 10000 cd/m²: its content peak when nothing
/// else is known.
const SCRGB_PEAK: Nits = Nits(10000.0);
/// The precision of an xy on the wire (1 / 1M).
const XY_STEP: f64 = 1e-6;
/// The precision of a luminance on the wire (the minimums carry 4 decimals), in cd/m².
const NITS_STEP: f64 = 1e-4;

/// Why a parametric set is no image description. The checks follow color-management-v1's
/// `wp_image_description_creator_params_v1` (m5b-tables 2.2 to 2.4): every variant but
/// [`DescriptionError::Primaries`] is a protocol error of the request that made the set
/// (`incomplete_set` or `invalid_luminance`); [`DescriptionError::Primaries`] is a set the
/// compositor does not support (`failed(unsupported)`), and comes last.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum DescriptionError {
    /// No transfer function was set.
    #[error("no transfer function was set")]
    NoTransferFunction,
    /// No primaries were set.
    #[error("no primaries were set")]
    NoPrimaries,
    /// `set_luminances`' reference white is not above its minimum.
    #[error("the reference white {reference} cd/m² is not above the minimum {min} cd/m²")]
    ReferenceNotAboveMinimum {
        /// The minimum luminance, in cd/m².
        min: f64,
        /// The reference white, in cd/m².
        reference: f64,
    },
    /// `set_luminances`' maximum is not above its minimum (not checked with st2084_pq,
    /// whose maximum is the minimum + 10000 cd/m²).
    #[error("the maximum {max} cd/m² is not above the minimum {min} cd/m²")]
    LuminanceRange {
        /// The minimum luminance, in cd/m².
        min: f64,
        /// The maximum luminance, in cd/m².
        max: f64,
    },
    /// `set_mastering_luminance`'s maximum is not above its minimum.
    #[error("the mastering maximum {max} cd/m² is not above the minimum {min} cd/m²")]
    MasteringLuminanceRange {
        /// The minimum luminance, in cd/m².
        min: f64,
        /// The maximum luminance, in cd/m².
        max: f64,
    },
    /// max_fall is above max_cll.
    #[error("max_fall {max_fall} cd/m² is above max_cll {max_cll} cd/m²")]
    MaxFallAboveMaxCll {
        /// max_cll, in cd/m².
        max_cll: f64,
        /// max_fall, in cd/m².
        max_fall: f64,
    },
    /// With [`ParametricParams::light_levels_within_mastering`] (version 1): max_cll or
    /// max_fall is not above the mastering minimum or is above its maximum.
    #[error("the light level {level} cd/m² is outside the mastering range {min}–{max} cd/m²")]
    LightLevelOutsideMastering {
        /// The light level, in cd/m².
        level: f64,
        /// The effective mastering minimum, in cd/m².
        min: f64,
        /// The effective mastering maximum, in cd/m².
        max: f64,
    },
    /// A luminance is too large for the normalized key ([`DescriptionKey`]: whole 1e-4
    /// cd/m² in an i64, below 2^63 × 1e-4 ≈ 9.22e14 cd/m²). A Wayland uint cannot reach it.
    #[error("the luminance {value} cd/m² is beyond the largest kokeWM keys")]
    KeyValueOutOfRange {
        /// The luminance, in cd/m².
        value: f64,
    },
    /// The primaries are no gamut ([`Primaries::validated`]).
    #[error(transparent)]
    Primaries(ColorError),
}

/// The values of `set_luminances` as the client sent them: the primary color volume's
/// minimum and maximum and the reference white. The maximum is checked when the set is
/// complete ([`ImageDescription::parametric`]), because st2084_pq ignores it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Luminances {
    min: Nits,
    max: Nits,
    reference: Nits,
}

impl Luminances {
    /// The request's values. Fails with [`DescriptionError::ReferenceNotAboveMinimum`]
    /// unless the reference white is above the minimum (the reference white may be above
    /// the maximum).
    pub fn new(min: Nits, max: Nits, reference: Nits) -> Result<Self, DescriptionError> {
        if reference > min {
            Ok(Self {
                min,
                max,
                reference,
            })
        } else {
            Err(DescriptionError::ReferenceNotAboveMinimum {
                min: min.get(),
                reference: reference.get(),
            })
        }
    }
}

/// The mastering display's luminance range of `set_mastering_luminance`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MasteringLuminance {
    min: Nits,
    max: Nits,
}

impl MasteringLuminance {
    /// The range. Fails with [`DescriptionError::MasteringLuminanceRange`] unless the
    /// maximum is above the minimum.
    pub fn new(min: Nits, max: Nits) -> Result<Self, DescriptionError> {
        if max > min {
            Ok(Self { min, max })
        } else {
            Err(DescriptionError::MasteringLuminanceRange {
                min: min.get(),
                max: max.get(),
            })
        }
    }

    /// The minimum.
    pub const fn min(&self) -> Nits {
        self.min
    }

    /// The maximum.
    pub const fn max(&self) -> Nits {
        self.max
    }
}

/// How a parametric set names its primaries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PrimariesParam {
    /// `set_primaries_named`.
    Named(NamedPrimaries),
    /// `set_primaries`: the xy of red, green, blue and the white, unchecked.
    Chromaticities([[f64; 2]; 4]),
}

/// A parametric set as a client builds it with color-management-v1's
/// `wp_image_description_creator_params_v1`: each request fills one field. Unset fields
/// are `None`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ParametricParams {
    /// `set_tf_named`. Required.
    pub tf: Option<Tf>,
    /// `set_primaries_named` or `set_primaries`. Required.
    pub primaries: Option<PrimariesParam>,
    /// `set_luminances`; unset, the transfer function's defaults
    /// ([`SignalLuminance::default_for`]).
    pub luminances: Option<Luminances>,
    /// `set_mastering_display_primaries`: the xy of red, green, blue and the white,
    /// unchecked. Metadata only: primaries that are no gamut count as unset.
    pub mastering_primaries: Option<[[f64; 2]; 4]>,
    /// `set_mastering_luminance`.
    pub mastering_luminance: Option<MasteringLuminance>,
    /// `set_max_cll`. 0 is "none" (CTA-861-H's unknown; J-2357).
    pub max_cll: Option<Nits>,
    /// `set_max_fall`. 0 is "none".
    pub max_fall: Option<Nits>,
    /// Version 1's rule of `create`: max_cll and max_fall must be above the minimum and at
    /// most the maximum of the mastering luminance range, or of the primary range when the
    /// mastering one is unset (CM:1100-1106, CM:1349-1351; J-2356).
    pub light_levels_within_mastering: bool,
}

/// Where an image description comes from. Descriptions of different kinds are different
/// even with equal numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DescriptionKind {
    /// A parametric set ([`ImageDescription::parametric`]).
    Parametric,
    /// Windows-scRGB ([`ImageDescription::windows_scrgb`]).
    WindowsScrgb,
    /// Windows-BT.2100 ([`ImageDescription::windows_bt2100`]).
    WindowsBt2100,
}

/// The normalized identity of an [`ImageDescription`]: equal for equal sets, defaults
/// filled in. Names key by name; numbers by their value rounded to the wire's precision
/// (xy to 1e-6, luminances to 1e-4 cd/m²; m5b-plan 4.3).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DescriptionKey {
    kind: DescriptionKind,
    tf: Tf,
    primaries: PrimariesKey,
    luminance: [i64; 3],
    mastering_primaries: Option<[i64; 8]>,
    mastering_luminance: Option<[i64; 2]>,
    max_cll: Option<i64>,
    max_fall: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum PrimariesKey {
    Named(NamedPrimaries),
    Xy([i64; 8]),
}

/// A checked image description of color-management-v1 (ADR-029 decision 8): how a
/// surface's signal is to be read. Made by [`ImageDescription::parametric`] or as one of
/// the fixed Windows descriptions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageDescription {
    kind: DescriptionKind,
    tf: Tf,
    primaries: Primaries,
    named_primaries: Option<NamedPrimaries>,
    luminance: SignalLuminance,
    mastering_primaries: Option<Primaries>,
    mastering_luminance: Option<MasteringLuminance>,
    max_cll: Option<Nits>,
    max_fall: Option<Nits>,
}

impl ImageDescription {
    /// The description of a parametric set, with the defaults of what it leaves unset.
    ///
    /// The checks, in order: a transfer function and primaries are set; with any function
    /// but st2084_pq, `set_luminances`' maximum is above its minimum (st2084_pq's maximum
    /// is the minimum + 10000 cd/m²); max_fall is at most max_cll; with
    /// [`ParametricParams::light_levels_within_mastering`], both are inside the effective
    /// mastering range; every luminance kept fits the key
    /// ([`DescriptionError::KeyValueOutOfRange`]); last, the primaries are a gamut
    /// ([`Primaries::validated`]). The
    /// target volume is metadata: mastering primaries that are no gamut count as unset, and
    /// a target beyond the primaries is accepted (m5b-tables 2.4).
    pub fn parametric(params: ParametricParams) -> Result<Self, DescriptionError> {
        let tf = params.tf.ok_or(DescriptionError::NoTransferFunction)?;
        let primaries = params.primaries.ok_or(DescriptionError::NoPrimaries)?;
        let luminance = match params.luminances {
            None => SignalLuminance::default_for(tf),
            Some(Luminances {
                min,
                max,
                reference,
            }) => {
                let checked = if tf == Tf::St2084Pq {
                    SignalLuminance::pq(min, reference)
                } else {
                    SignalLuminance::new(min, max, reference)
                };
                // `Luminances` holds a reference white above the minimum.
                checked.map_err(|_| DescriptionError::LuminanceRange {
                    min: min.get(),
                    max: max.get(),
                })?
            }
        };
        let known = |level: Option<Nits>| level.filter(|l| l.get() > 0.0);
        let (max_cll, max_fall) = (known(params.max_cll), known(params.max_fall));
        if let (Some(cll), Some(fall)) = (max_cll, max_fall)
            && fall > cll
        {
            return Err(DescriptionError::MaxFallAboveMaxCll {
                max_cll: cll.get(),
                max_fall: fall.get(),
            });
        }
        if params.light_levels_within_mastering {
            let (min, max) = params
                .mastering_luminance
                .map_or((luminance.black(), luminance.unit()), |m| (m.min, m.max));
            if let Some(level) = [max_cll, max_fall]
                .into_iter()
                .flatten()
                .find(|&l| !(l > min && l <= max))
            {
                return Err(DescriptionError::LightLevelOutsideMastering {
                    level: level.get(),
                    min: min.get(),
                    max: max.get(),
                });
            }
        }
        let keyed = [
            luminance.black(),
            luminance.unit(),
            luminance.reference_white(),
        ]
        .into_iter()
        .chain(
            params
                .mastering_luminance
                .into_iter()
                .flat_map(|m| [m.min, m.max]),
        )
        .chain(max_cll)
        .chain(max_fall);
        if let Some(value) = keyed.into_iter().find(|&n| !fits_key(n)) {
            return Err(DescriptionError::KeyValueOutOfRange { value: value.get() });
        }
        let (primaries, named_primaries) = match primaries {
            PrimariesParam::Named(name) => (name.primaries(), Some(name)),
            PrimariesParam::Chromaticities([r, g, b, w]) => (
                Primaries::validated(r, g, b, w).map_err(DescriptionError::Primaries)?,
                None,
            ),
        };
        let mastering_primaries = params
            .mastering_primaries
            .and_then(|[r, g, b, w]| Primaries::validated(r, g, b, w).ok());
        Ok(Self {
            kind: DescriptionKind::Parametric,
            tf,
            primaries,
            named_primaries,
            luminance,
            mastering_primaries,
            mastering_luminance: params.mastering_luminance,
            max_cll,
            max_fall,
        })
    }

    /// Windows-scRGB (`create_windows_scrgb`, CM:474-502): ext_linear on BT.709, 1.0 =
    /// 80 cd/m², 0.0 = 0 cd/m², reference white 2.5375 = 203 cd/m², content peak 125.0 =
    /// 10000 cd/m².
    pub fn windows_scrgb() -> Self {
        Self::fixed(
            DescriptionKind::WindowsScrgb,
            Tf::ExtLinear,
            NamedPrimaries::Srgb,
            SignalLuminance::WINDOWS_SCRGB,
        )
    }

    /// Windows-BT.2100 (`create_windows_bt2100`, CM:601-620): st2084_pq on BT.2020 with
    /// PQ's default luminances (reference white 203 cd/m²).
    pub fn windows_bt2100() -> Self {
        Self::fixed(
            DescriptionKind::WindowsBt2100,
            Tf::St2084Pq,
            NamedPrimaries::Bt2020,
            SignalLuminance::default_for(Tf::St2084Pq),
        )
    }

    fn fixed(
        kind: DescriptionKind,
        tf: Tf,
        primaries: NamedPrimaries,
        luminance: SignalLuminance,
    ) -> Self {
        Self {
            kind,
            tf,
            primaries: primaries.primaries(),
            named_primaries: Some(primaries),
            luminance,
            mastering_primaries: None,
            mastering_luminance: None,
            max_cll: None,
            max_fall: None,
        }
    }

    /// Where the description comes from.
    pub fn kind(&self) -> DescriptionKind {
        self.kind
    }

    /// The transfer function.
    pub fn tf(&self) -> Tf {
        self.tf
    }

    /// The primaries (the primary color volume's).
    pub fn primaries(&self) -> Primaries {
        self.primaries
    }

    /// The name of the primaries, if they were set by name.
    pub fn named_primaries(&self) -> Option<NamedPrimaries> {
        self.named_primaries
    }

    /// The luminances of the signal, defaults filled in.
    pub fn luminance(&self) -> SignalLuminance {
        self.luminance
    }

    /// The mastering display's primaries, if set and a gamut.
    pub fn mastering_primaries(&self) -> Option<Primaries> {
        self.mastering_primaries
    }

    /// The mastering display's luminance range, if set.
    pub fn mastering_luminance(&self) -> Option<MasteringLuminance> {
        self.mastering_luminance
    }

    /// max_cll, if set and not 0.
    pub fn max_cll(&self) -> Option<Nits> {
        self.max_cll
    }

    /// max_fall, if set and not 0.
    pub fn max_fall(&self) -> Option<Nits> {
        self.max_fall
    }

    /// The brightest light the content declares: max_cll, else the mastering maximum, else
    /// the primary maximum (Windows-scRGB's 10000 cd/m²).
    pub fn content_peak(&self) -> Nits {
        self.max_cll
            .or(self.mastering_luminance.map(|m| m.max))
            .unwrap_or(match self.kind {
                DescriptionKind::WindowsScrgb => SCRGB_PEAK,
                DescriptionKind::Parametric | DescriptionKind::WindowsBt2100 => {
                    self.luminance.unit()
                }
            })
    }

    /// The content's headroom over its reference white, in reading B:
    /// `(content peak − L_B) / (L_ref − L_B)` (m5b-tables 4.5.3). A declaration, not a
    /// bound on the pixels (ADR-029 decision 10).
    pub fn headroom(&self) -> f64 {
        self.luminance.relative(self.content_peak())
    }

    /// The normalized key of the description.
    pub fn key(&self) -> DescriptionKey {
        let xy = |p: &Primaries| {
            let [r, g, b, w] = [p.red(), p.green(), p.blue(), p.white()];
            [r[0], r[1], g[0], g[1], b[0], b[1], w[0], w[1]].map(|v| step(v, XY_STEP))
        };
        let nits = |n: Nits| step(n.get(), NITS_STEP);
        let l = &self.luminance;
        DescriptionKey {
            kind: self.kind,
            tf: self.tf,
            primaries: match self.named_primaries {
                Some(name) => PrimariesKey::Named(name),
                None => PrimariesKey::Xy(xy(&self.primaries)),
            },
            luminance: [l.black(), l.unit(), l.reference_white()].map(nits),
            mastering_primaries: self.mastering_primaries.as_ref().map(xy),
            mastering_luminance: self.mastering_luminance.map(|m| [m.min, m.max].map(nits)),
            max_cll: self.max_cll.map(nits),
            max_fall: self.max_fall.map(nits),
        }
    }
}

/// Whether `luminance` in whole [`NITS_STEP`]s fits an i64 (below 2^63, which `as` would
/// saturate at, so that larger values would share a key).
fn fits_key(luminance: Nits) -> bool {
    (luminance.get() / NITS_STEP).round() < i64::MAX as f64
}

/// `value` in whole `step`s, rounded. The values are finite and checked: xy are inside [0, 1]
/// ([`Primaries::validated`]) and luminances [`fits_key`].
fn step(value: f64, step: f64) -> i64 {
    (value / step).round() as i64
}
