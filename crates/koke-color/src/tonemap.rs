// SPDX-License-Identifier: GPL-3.0-or-later
use crate::error::ColorError;
use crate::transfer::sanitize;

/// kokeWM's one tone curve (ADR-029 decision 10, m5b-plan 4.6): a closed form on relative
/// light (1.0 = the reference white) that leaves everything up to its knee as it is and
/// rolls the rest off toward its limit `Lt`:
///
/// ```text
/// T(m) = m                              (m ≤ k)
///        k + h·(m − k) / (h + m − k)    (m > k),   k = 0.8·Lt, h = Lt − k
/// ```
///
/// It is C1 at the knee, increases, and stays below `Lt` for every value the blend space
/// holds (65504 decoded is 3.8e10; far beyond, f64 rounds it to `Lt`). The adaptation runs
/// it on BT.2020's linear maxRGB and scales every channel by [`ToneCurve::ratio`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToneCurve {
    limit: f64,
    knee: f64,
}

impl ToneCurve {
    /// Where the knee sits, as a fraction of the limit.
    pub const KNEE_FRACTION: f64 = 0.8;

    /// The curve toward `limit` (`Lt`: the output's peak over its reference white, 1.0 for
    /// SDR and the capture). Fails with [`ColorError::InvalidLimit`] unless the limit is a
    /// finite, positive number.
    pub fn new(limit: f64) -> Result<Self, ColorError> {
        if limit.is_finite() && limit > 0.0 {
            Ok(Self {
                limit,
                knee: Self::KNEE_FRACTION * limit,
            })
        } else {
            Err(ColorError::InvalidLimit(limit))
        }
    }

    /// The limit `Lt`.
    pub fn limit(&self) -> f64 {
        self.limit
    }

    /// The knee `k`, below which the curve is the identity.
    pub fn knee(&self) -> f64 {
        self.knee
    }

    /// `T(m)`. NaN and ±∞ are 0.
    pub fn apply(&self, m: f64) -> f64 {
        let m = sanitize(m);
        let (k, h) = (self.knee, self.limit - self.knee);
        if m <= k {
            m
        } else {
            k + h * (m - k) / (h + m - k)
        }
    }

    /// The factor `T(m) / m` that scales a color whose maxRGB is `m`: 1 where there is no
    /// light (`m ≤ 0`, or not a number).
    pub fn ratio(&self, m: f64) -> f64 {
        let m = sanitize(m);
        if m > 0.0 { self.apply(m) / m } else { 1.0 }
    }
}
