// SPDX-License-Identifier: GPL-3.0-or-later
//! The blend models M1b compares (ADR-004 decision 5): kokeWM's [`RefWhiteExtended`],
//! KWin's [`PeakRelative`] and [`LinearLight`].
//!
//! Every model takes and returns display light: linear BT.2020 RGB in cd/m², the light the
//! display emits. Colors of BT.709 content are in it too (BT.709 lies inside BT.2020), and
//! it is what ICtCp measures.

use crate::blend_space::BlendSpace;
use crate::error::ColorError;
use crate::luminance::Nits;
use crate::mat3::Mat3;
use crate::primaries::{Primaries, bt709_bt2020, rgb_to_rgb};
use crate::transfer::TransferFunction;

/// A way to composite semi-transparent content, judged by the light it puts on the display.
pub trait BlendModel {
    /// The light of `top`, with coverage `alpha` in [0, 1], composited over the opaque
    /// `bottom`. All colors are display light (linear BT.2020 in cd/m²).
    fn composite(&self, bottom: [f64; 3], top: [f64; 3], alpha: f64) -> [f64; 3];
}

/// kokeWM's model: source-over in the [`BlendSpace`] (BT.709, signed gamma 2.2, 1.0 =
/// reference white, extended range), shown through the output's
/// [`EncodePlan`](crate::EncodePlan).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RefWhiteExtended {
    reference_white: Nits,
    to_bt709: Mat3,
    to_bt2020: Mat3,
}

impl RefWhiteExtended {
    /// The model with blend-space 1.0 at `reference_white`.
    pub fn new(reference_white: Nits) -> Self {
        let (to_bt2020, to_bt709) = bt709_bt2020();
        Self {
            reference_white,
            to_bt709,
            to_bt2020,
        }
    }

    /// The composite as the scene holds it, in blend space. The output's
    /// [`EncodePlan::apply`](crate::EncodePlan::apply) turns it into code values; on an
    /// HDR10 output with the same reference white, those are the PQ code values of
    /// [`BlendModel::composite`].
    pub fn blend(&self, bottom: [f64; 3], top: [f64; 3], alpha: f64) -> [f64; 3] {
        let to_blend =
            |light| BlendSpace::from_display_nits(self.to_bt709.apply(light), self.reference_white);
        source_over(to_blend(bottom), to_blend(top), alpha)
    }
}

impl BlendModel for RefWhiteExtended {
    fn composite(&self, bottom: [f64; 3], top: [f64; 3], alpha: f64) -> [f64; 3] {
        let blend = self.blend(bottom, top, alpha);
        self.to_bt2020
            .apply(BlendSpace::to_display_nits(blend, self.reference_white))
    }
}

/// KWin's model (Plasma 6.2): source-over in gamma 2.2 of the output's primaries with 1.0
/// = the display's peak and no extended range: light is clamped to [0, peak] per channel
/// of the output's primaries before the blend.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PeakRelative {
    from_bt2020: Mat3,
    to_bt2020: Mat3,
    peak: Nits,
}

impl PeakRelative {
    /// The model on an output with `primaries` (BT.2020 for HDR10, BT.709 for SDR) whose
    /// 1.0 is `peak` (the SDR display's white on SDR). Fails like [`rgb_to_rgb`].
    pub fn new(primaries: &Primaries, peak: Nits) -> Result<Self, ColorError> {
        Ok(Self {
            from_bt2020: rgb_to_rgb(&Primaries::BT2020, primaries)?,
            to_bt2020: rgb_to_rgb(primaries, &Primaries::BT2020)?,
            peak,
        })
    }
}

impl BlendModel for PeakRelative {
    fn composite(&self, bottom: [f64; 3], top: [f64; 3], alpha: f64) -> [f64; 3] {
        let gamma = TransferFunction::Gamma22;
        let to_blend = |light| {
            let output = self.from_bt2020.apply(light);
            output.map(|v| gamma.encode((v / self.peak.get()).clamp(0.0, 1.0)))
        };
        let blend = source_over(to_blend(bottom), to_blend(top), alpha);
        self.to_bt2020
            .apply(blend.map(|v| gamma.decode(v) * self.peak.get()))
    }
}

/// Source-over in linear light.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinearLight;

impl BlendModel for LinearLight {
    fn composite(&self, bottom: [f64; 3], top: [f64; 3], alpha: f64) -> [f64; 3] {
        source_over(bottom, top, alpha)
    }
}

/// Source-over of the straight color `top` with coverage `alpha` on an opaque `bottom`, in
/// the values the model blends: `top·α + bottom·(1 − α)`, the GPU's premultiplied blend.
fn source_over(bottom: [f64; 3], top: [f64; 3], alpha: f64) -> [f64; 3] {
    std::array::from_fn(|c| top[c] * alpha + bottom[c] * (1.0 - alpha))
}
