// SPDX-License-Identifier: GPL-3.0-or-later
use crate::blend_space::BlendSpace;
use crate::decode::SurfaceDecode;
use crate::error::ColorError;
use crate::mat3::Mat3;
use crate::primaries::{Primaries, bt709_bt2020};
use crate::tonemap::ToneCurve;
use crate::transfer::sanitize;

/// How far above the limit a window's declared headroom must be before the curve runs.
/// Reading B puts a description mastered at exactly the display's peak a hair above it
/// (`(1000 − 0.005) / (203 − 0.005)` against `1000 / 203`: 2e-5); such content fits the
/// display, and m5b-tables 4.6.2 wants it shown unchanged (the clamp is then a no-op). A
/// thousandth is 1 cd/m² at 1000 cd/m².
const HEADROOM_SLACK: f64 = 1e-3;

/// The primaries an adaptation maps into: the output's encode primaries (BT.709 on SDR
/// and for the capture, BT.2020 on HDR10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetGamut {
    /// SDR's.
    Bt709,
    /// HDR10's.
    Bt2020,
}

impl TargetGamut {
    /// The primaries.
    pub fn primaries(self) -> Primaries {
        match self {
            Self::Bt709 => Primaries::BT709,
            Self::Bt2020 => Primaries::BT2020,
        }
    }

    /// The gamut map (ADR-029 decision 11, m5b-tables 4.6.4) of linear RGB in these
    /// primaries into [0, `limit`]: NaN and ±∞ read as 0; then a color whose luminance Y
    /// is not positive is black, one at or above `limit` is white (`limit` on every
    /// channel), and any other moves toward (Y, Y, Y) by the least amount that brings every
    /// channel into [0, `limit`]. Y is kept, and so is the hue around the white (the color
    /// moves on the line to the white); inside the range the map is the identity.
    pub fn map_into(self, linear: [f64; 3], limit: f64) -> [f64; 3] {
        let rgb = linear.map(sanitize);
        let row = self
            .primaries()
            .luminance_row()
            .expect("the named primaries have a matrix to XYZ");
        let y = row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2];
        if y <= 0.0 {
            return [0.0; 3];
        }
        if y >= limit {
            return [limit; 3];
        }
        let t = rgb.iter().fold(1.0f64, |t, &c| {
            if c < 0.0 {
                t.min(y / (y - c))
            } else if c > limit {
                t.min((limit - y) / (c - y))
            } else {
                t
            }
        });
        if t == 1.0 {
            return rgb;
        }
        rgb.map(|c| (y + t * (c - y)).clamp(0.0, limit))
    }
}

/// What an output asks of the content it shows (ADR-029 decision 10): a limit `Lt` of
/// relative light (its peak over its reference white) and the gamut it encodes into.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdaptTarget {
    curve: ToneCurve,
    gamut: TargetGamut,
}

impl AdaptTarget {
    /// The target of `limit` and `gamut`. Fails with [`ColorError::InvalidLimit`] unless
    /// the limit is a finite, positive number.
    pub fn new(limit: f64, gamut: TargetGamut) -> Result<Self, ColorError> {
        Ok(Self {
            curve: ToneCurve::new(limit)?,
            gamut,
        })
    }

    /// An SDR output's (and the capture's): limit 1, BT.709.
    pub fn sdr() -> Self {
        Self::new(1.0, TargetGamut::Bt709).expect("1 is a limit")
    }

    /// The limit `Lt`.
    pub fn limit(&self) -> f64 {
        self.curve.limit()
    }

    /// The gamut.
    pub fn gamut(&self) -> TargetGamut {
        self.gamut
    }

    /// The tone curve toward the limit.
    pub fn curve(&self) -> ToneCurve {
        self.curve
    }
}

/// What a window's adaptation does to its pixels (ADR-029 decision 10, CP-M5b-0's J-2358).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdaptKind {
    /// Nothing: every surface is untagged or the identity.
    None,
    /// The ratio clamp of BT.2020's maxRGB at the limit, then the gamut map: the content
    /// declares no more than the output shows, but its pixels are not bounded by it.
    ClampOnly,
    /// The tone curve on BT.2020's maxRGB, then the gamut map.
    Curve,
}

/// Where a window's adaptation runs (CP-M5b-0's D-2, J-2353).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdaptStage {
    /// On each surface as it is drawn (in the decode's push).
    PerSurface,
    /// Once, on the window's surfaces composited into its layer: the curve does not commute
    /// with blending, so a window of two or more surfaces under the curve goes through it.
    AfterComposite,
}

/// The adaptation of one window to one output (m5b-plan 3 の 16): the same for all of the
/// window's surfaces, decided from their decodes and the output's [`AdaptTarget`].
/// [`OutputAdapt::apply`] is the CPU reference of the GPU's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutputAdapt {
    kind: AdaptKind,
    target: AdaptTarget,
    to_bt2020: Mat3,
    to_bt709: Mat3,
}

impl OutputAdapt {
    /// The adaptation of a window of `surfaces` (popups included) to `target`:
    /// - [`AdaptKind::None`] when every surface is untagged or the identity: such pixels
    ///   are SDR content as kokeWM has always shown it, on every output (the identity
    ///   invariant comes first, also when the limit is below 1);
    /// - otherwise [`AdaptKind::Curve`] when the window's headroom (the largest of its
    ///   surfaces') is above the limit by more than a thousandth, and
    ///   [`AdaptKind::ClampOnly`] when it is not. Metadata only chooses the curve: the
    ///   clamp bounds the pixels whatever they declare.
    ///
    /// Untagged and identity surfaces count as an effective headroom of 1 whatever their
    /// description declares (J-2584): their pixels cannot go above the reference white.
    pub fn for_window<'a>(
        target: AdaptTarget,
        surfaces: impl IntoIterator<Item = &'a SurfaceDecode>,
    ) -> Self {
        let (mut headroom, mut managed) = (0.0f64, false);
        for surface in surfaces {
            let passthrough = surface.is_untagged() || surface.is_identity();
            headroom = headroom.max(if passthrough { 1.0 } else { surface.headroom() });
            managed |= !passthrough;
        }
        let kind = if !managed {
            AdaptKind::None
        } else if headroom > target.limit() * (1.0 + HEADROOM_SLACK) {
            AdaptKind::Curve
        } else {
            AdaptKind::ClampOnly
        };
        Self::of(kind, target)
    }

    /// The tone map of a whole output (the capture's, ADR-029 decision 25).
    pub(crate) fn tone_mapping(target: AdaptTarget) -> Self {
        Self::of(AdaptKind::Curve, target)
    }

    /// The clamp of a window whose headroom is within `target`'s limit (a wide-gamut SDR
    /// window's capture's, J-3043).
    pub(crate) fn clamping(target: AdaptTarget) -> Self {
        Self::of(AdaptKind::ClampOnly, target)
    }

    fn of(kind: AdaptKind, target: AdaptTarget) -> Self {
        let (to_bt2020, to_bt709) = bt709_bt2020();
        Self {
            kind,
            target,
            to_bt2020,
            to_bt709,
        }
    }

    /// What the adaptation does.
    pub fn kind(&self) -> AdaptKind {
        self.kind
    }

    /// The output's target.
    pub fn target(&self) -> AdaptTarget {
        self.target
    }

    /// Where the adaptation runs for a window that shows `visible_surfaces` surfaces: after
    /// their composite under the curve when there are two or more, else on each surface
    /// (the clamp and the gamut map differ between the two orders only where an
    /// out-of-range color shows through another surface: a known difference that does not
    /// force a layer).
    pub fn stage(&self, visible_surfaces: usize) -> AdaptStage {
        if self.kind == AdaptKind::Curve && visible_surfaces >= 2 {
            AdaptStage::AfterComposite
        } else {
            AdaptStage::PerSurface
        }
    }

    /// The adapted premultiplied blend-space RGBA of a premultiplied blend-space pixel:
    /// unpremultiplied, to linear BT.2020, scaled by the curve's ratio (or clamped) on
    /// maxRGB, gamut-mapped into the target's primaries under the limit, back to the blend
    /// space and premultiplied again. α is sanitized and clamped to [0, 1]; α = 0 is
    /// transparent black. [`AdaptKind::None`] returns the pixel as it is.
    pub fn apply(&self, premultiplied: [f64; 4]) -> [f64; 4] {
        if self.kind == AdaptKind::None {
            return premultiplied;
        }
        let [r, g, b, a] = premultiplied.map(sanitize);
        let a = a.clamp(0.0, 1.0);
        if a == 0.0 {
            return [0.0; 4];
        }
        let linear = [r, g, b].map(|v| BlendSpace::TRANSFER.decode(v / a));
        let wide = self.to_bt2020.apply(linear);
        let limit = self.target.limit();
        let m = wide.iter().fold(0.0f64, |m, &v| m.max(v));
        let scale = match self.kind {
            AdaptKind::Curve => self.target.curve.ratio(m),
            _ if m > limit => limit / m,
            _ => 1.0,
        };
        let wide = wide.map(|v| v * scale);
        let mapped = match self.target.gamut {
            TargetGamut::Bt709 => TargetGamut::Bt709.map_into(self.to_bt709.apply(wide), limit),
            TargetGamut::Bt2020 => self
                .to_bt709
                .apply(TargetGamut::Bt2020.map_into(wide, limit)),
        };
        let [r, g, b] = mapped.map(|v| BlendSpace::TRANSFER.encode(v) * a);
        [r, g, b, a]
    }
}
