// SPDX-License-Identifier: GPL-3.0-or-later
use crate::error::ColorError;
use crate::transfer::{Tf, TransferFunction};

/// A luminance in cd/m² (nits): finite and not negative.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Nits(pub(crate) f64);

impl Nits {
    /// A luminance of `cd_per_m2`. Fails with [`ColorError::InvalidLuminance`] if it is
    /// negative, NaN or infinite.
    pub fn new(cd_per_m2: f64) -> Result<Self, ColorError> {
        if cd_per_m2.is_finite() && cd_per_m2 >= 0.0 {
            Ok(Self(cd_per_m2))
        } else {
            Err(ColorError::InvalidLuminance(cd_per_m2))
        }
    }

    /// The luminance in cd/m².
    pub const fn get(self) -> f64 {
        self.0
    }
}

/// What a display can show, as its HDR metadata states it (from the EDID or the user).
/// The encode does not tone map (M5), so these only describe the display.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayLuminance {
    /// The largest luminance of a small area (and MaxCLL).
    pub peak: Nits,
    /// The largest average luminance of a full frame (MaxFALL).
    pub max_frame_average: Nits,
    /// The smallest luminance.
    pub min: Nits,
}

/// The luminances that tie a signal to light (ADR-029 decisions 4 and 5): the black level
/// L_B, the maximum L_W (the light of a normalized 1.0) and the reference white L_ref, in
/// the sense of color-management-v1's `set_luminances` and its appendix. [`Tf::light`] and
/// [`Tf::relative`] read a signal through them.
///
/// [`Tf::light`]: crate::Tf::light
/// [`Tf::relative`]: crate::Tf::relative
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SignalLuminance {
    black: Nits,
    unit: Nits,
    reference_white: Nits,
}

impl SignalLuminance {
    /// Windows-scRGB's: 1.0 is 80 cd/m², 0.0 is 0 cd/m² and the reference white is
    /// 2.5375 = 203 cd/m² (color-management-v1's `create_windows_scrgb`).
    pub const WINDOWS_SCRGB: SignalLuminance = SignalLuminance {
        black: Nits(0.0),
        unit: Nits(80.0),
        reference_white: Nits(203.0),
    };

    // color-management-v1's defaults: `set_luminances` (from srgb.xalter), and the ones
    // bt1886 (BT.2035) and st2084_pq imply.
    const GENERAL: SignalLuminance = SignalLuminance {
        black: Nits(0.2),
        unit: Nits(80.0),
        reference_white: Nits(80.0),
    };
    const BT1886: SignalLuminance = SignalLuminance {
        black: Nits(0.01),
        unit: Nits(100.0),
        reference_white: Nits(100.0),
    };
    const PQ_BLACK: Nits = Nits(0.005);
    const PQ_REFERENCE_WHITE: Nits = Nits(203.0);

    /// Luminances whose black is below both the maximum and the reference white. The
    /// reference white may be above the maximum. Fails with [`ColorError::LuminanceOrder`]
    /// otherwise.
    pub fn new(black: Nits, unit: Nits, reference_white: Nits) -> Result<Self, ColorError> {
        if unit > black && reference_white > black {
            Ok(Self {
                black,
                unit,
                reference_white,
            })
        } else {
            Err(ColorError::LuminanceOrder)
        }
    }

    /// PQ's luminances: the maximum is always the black plus 10000 cd/m², the swing of ST
    /// 2084 (color-management-v1 ignores `set_luminances`' maximum with st2084_pq). Fails
    /// with [`ColorError::LuminanceOrder`] unless the reference white is above the black.
    pub fn pq(black: Nits, reference_white: Nits) -> Result<Self, ColorError> {
        let unit = Nits::new(black.get() + TransferFunction::PQ_PEAK.get())?;
        Self::new(black, unit, reference_white)
    }

    /// The luminances a named transfer function implies when `set_luminances` is not used:
    /// bt1886 0.01 / 100 / 100 cd/m², st2084_pq 0.005 / 10000.005 / 203 cd/m², every other
    /// 0.2 / 80 / 80 cd/m² (black / maximum / reference white).
    pub fn default_for(tf: Tf) -> Self {
        match tf {
            Tf::Bt1886 => Self::BT1886,
            Tf::St2084Pq => Self::pq(Self::PQ_BLACK, Self::PQ_REFERENCE_WHITE)
                .expect("the default black is below the default reference white"),
            Tf::Gamma22 | Tf::Srgb | Tf::CompoundPower24 | Tf::ExtLinear => Self::GENERAL,
        }
    }

    /// The black level L_B.
    pub const fn black(&self) -> Nits {
        self.black
    }

    /// The maximum L_W: the light of a normalized 1.0.
    pub const fn unit(&self) -> Nits {
        self.unit
    }

    /// The reference white L_ref.
    pub const fn reference_white(&self) -> Nits {
        self.reference_white
    }

    /// The relative value of the light `light` (reading B): `(L − L_B) / (L_ref − L_B)`.
    pub fn relative(&self, light: Nits) -> f64 {
        (light.get() - self.black.get()) / (self.reference_white.get() - self.black.get())
    }
}
