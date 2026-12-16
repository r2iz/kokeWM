// SPDX-License-Identifier: GPL-3.0-or-later
//! The backdrop blur's parameters (m6-plan 4.12's CP-M6-1 note, ADR-031 decision 38 and the
//! user's answer J-3649): not a Gaussian, but one that looks like it and is fast. The scene
//! under a glass is halved, level by level, by the dual Kawase filter into a chain of images
//! anchored to the scene's pixel grid ([`BlurFilter::level`] halvings); each pixel of the
//! glass then samples the last level at a few taps on a disc ([`BlurFilter::taps`],
//! [`BlurFilter::disc`]), the disc turned by a hash of the pixel and the filter's seed, and
//! adds a little grain of the same hash ([`BlurFilter::grain`]). Its saturation and color
//! multiply follow.
//!
//! The radius is a Gaussian's standard deviation, as a CSS `blur()` radius: the chain and
//! the disc together spread about as much as a Gaussian of that deviation.

use koke_geom::{Framebuffer, Rect, Size};

use super::Premultiplied;

/// A blur of the scene under a glass ([`BackdropEffect::Blur`](super::BackdropEffect::Blur)).
/// Its values are kept in fixed point, so that two filters that draw alike compare equal
/// (the content cache's key, m6-plan 4.12's CP-M6-1 note (2)).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct BlurFilter {
    /// The radius in 1/16 physical px.
    radius_16ths: u32,
    /// The saturation in 1/256.
    saturation_256ths: u16,
    /// The color multiply, premultiplied, in 1/4096.
    multiply_4096ths: [u16; 4],
    /// The grain's amplitude in 1/4096 of the color.
    grain_4096ths: u16,
    /// The taps of the disc; 0: as the disc's size wants ([`BlurFilter::taps`]).
    taps: u8,
    /// Added to the halvings the radius chooses (a measurement's candidate).
    level_shift: i8,
    /// The seed of the disc's turns and the grain.
    seed: u32,
}

impl BlurFilter {
    /// The largest radius, physical px (64 logical px at scale 4).
    pub const MAX_RADIUS: f64 = 256.0;
    /// The most halvings.
    pub const MAX_LEVEL: u32 = 8;
    /// The most taps of the disc.
    pub const MAX_TAPS: u32 = 16;
    /// The taps of a disc of up to [`BlurFilter::WIDE_DISC`] texels unless
    /// [`BlurFilter::with_taps`] says otherwise (U8's measurement:
    /// docs/research/evidence/m6-p0/README.md 10 章); a wider disc takes
    /// [`BlurFilter::WIDE_TAPS`].
    pub const TAPS: u32 = 8;
    /// The taps of a disc wider than [`BlurFilter::WIDE_DISC`] texels.
    pub const WIDE_TAPS: u32 = 12;
    /// The widest disc of [`BlurFilter::TAPS`] taps, in texels.
    pub const WIDE_DISC: f64 = 2.25;
    /// The narrowest disc of the level past ⌊log2 radius⌋, in texels: a narrower one leaves
    /// the bilinear grid of its level to show, and the level below is taken.
    pub const MIN_DISC: f64 = 0.9;
    /// The grain unless [`BlurFilter::with_grain`] says otherwise: about a third of an
    /// 8-bit code each way.
    pub const GRAIN: f32 = 1.0 / 384.0;

    /// A blur of `radius` physical px (clamped to 1 to [`BlurFilter::MAX_RADIUS`], NaN read
    /// as 1), saturation 1, no color multiply, the taps its disc wants ([`BlurFilter::taps`]),
    /// [`BlurFilter::GRAIN`] and seed 0.
    pub fn new(radius: f64) -> Self {
        let radius = if radius.is_nan() { 1.0 } else { radius };
        let radius = radius.clamp(1.0, Self::MAX_RADIUS);
        Self {
            radius_16ths: (radius * 16.0).round() as u32,
            saturation_256ths: 256,
            multiply_4096ths: [4096; 4],
            grain_4096ths: (Self::GRAIN * 4096.0).round() as u16,
            taps: 0,
            level_shift: 0,
            seed: 0,
        }
    }

    /// With saturation `s` (0: gray, 1: as it is, up to 2; NaN read as 1).
    pub fn with_saturation(self, s: f32) -> Self {
        let s = if s.is_nan() { 1.0 } else { s.clamp(0.0, 2.0) };
        Self {
            saturation_256ths: (s * 256.0).round() as u16,
            ..self
        }
    }

    /// Multiplied by the premultiplied color `c` (each channel 0 to 8, NaN read as 1).
    pub fn with_multiply(self, c: Premultiplied) -> Self {
        let q = |v: f32| {
            let v = if v.is_nan() { 1.0 } else { v.clamp(0.0, 8.0) };
            (v * 4096.0).round() as u16
        };
        Self {
            multiply_4096ths: c.0.map(q),
            ..self
        }
    }

    /// With a grain of amplitude `g` of the color each way (0 to 1/16; NaN read as 0).
    pub fn with_grain(self, g: f32) -> Self {
        let g = if g.is_nan() {
            0.0
        } else {
            g.clamp(0.0, 1.0 / 16.0)
        };
        Self {
            grain_4096ths: (g * 4096.0).round() as u16,
            ..self
        }
    }

    /// With `taps` taps on the disc (1 to [`BlurFilter::MAX_TAPS`]).
    pub fn with_taps(self, taps: u32) -> Self {
        Self {
            taps: taps.clamp(1, Self::MAX_TAPS) as u8,
            ..self
        }
    }

    /// With `shift` more halvings than the radius chooses (a measurement's candidate; the
    /// level stays within 1 to [`BlurFilter::MAX_LEVEL`]).
    pub fn with_level_shift(self, shift: i8) -> Self {
        Self {
            level_shift: shift.clamp(-6, 6),
            ..self
        }
    }

    /// With the seed `seed` of the disc's turns and the grain. A glass keeps its seed while
    /// its blur is reused (m6-plan 4.12's CP-M6-1 note (2)).
    pub fn with_seed(self, seed: u32) -> Self {
        Self { seed, ..self }
    }

    /// The radius, physical px.
    pub fn radius(&self) -> f64 {
        f64::from(self.radius_16ths) / 16.0
    }

    /// The saturation.
    pub fn saturation(&self) -> f32 {
        f32::from(self.saturation_256ths) / 256.0
    }

    /// The color multiply, premultiplied.
    pub fn multiply(&self) -> Premultiplied {
        Premultiplied(self.multiply_4096ths.map(|v| f32::from(v) / 4096.0))
    }

    /// The grain's amplitude.
    pub fn grain(&self) -> f32 {
        f32::from(self.grain_4096ths) / 4096.0
    }

    /// The taps of the disc: as [`BlurFilter::with_taps`] set them, else [`BlurFilter::TAPS`]
    /// for a disc of up to [`BlurFilter::WIDE_DISC`] texels and [`BlurFilter::WIDE_TAPS`] for
    /// a wider one.
    pub fn taps(&self) -> u32 {
        match self.taps {
            0 if self.disc() > Self::WIDE_DISC => Self::WIDE_TAPS,
            0 => Self::TAPS,
            taps => u32::from(taps),
        }
    }

    /// The seed.
    pub fn seed(&self) -> u32 {
        self.seed
    }

    /// The halvings (and the shift), 1 to [`BlurFilter::MAX_LEVEL`]: ⌊log2 radius⌋ + 1 if its
    /// disc is at least [`BlurFilter::MIN_DISC`] texels, else ⌊log2 radius⌋. The disc is then
    /// 0.9 to 2.5 texels (U8's measurement chose it: a disc of nearly nothing shows its
    /// level's bilinear grid, and one of nearly three texels the dashes of a dashed edge
    /// through 8 to 16 taps). Each level's texel is 2^level scene px.
    pub fn level(&self) -> u32 {
        let n = self.radius().log2().floor() as i32;
        let natural = if Self::disc_at(self.radius(), n + 1) >= Self::MIN_DISC {
            n + 1
        } else {
            n
        };
        let shifted = natural.clamp(1, Self::MAX_LEVEL as i32) + i32::from(self.level_shift);
        shifted.clamp(1, Self::MAX_LEVEL as i32) as u32
    }

    /// The radius of the disc, in texels of the last level: what is left of the radius's
    /// variance once the chain's halvings spread `(4^level − 1) / 4` px² on each axis, as a
    /// uniform disc's (radius² / 4).
    pub fn disc(&self) -> f64 {
        Self::disc_at(self.radius(), self.level() as i32)
    }

    /// The disc of a blur of `radius` px over `level` halvings (0 past the radius).
    fn disc_at(radius: f64, level: i32) -> f64 {
        let k = level.clamp(1, Self::MAX_LEVEL as i32);
        let chain = 0.25 * (4f64.powi(k) - 1.0);
        2.0 * (radius * radius - chain).max(0.0).sqrt() / f64::from(1u32 << k)
    }

    /// The texels of the last level the disc's taps may read around a pixel's own: the
    /// disc and the bilinear sample's neighbor.
    pub(crate) fn margin(&self) -> i32 {
        self.disc().ceil() as i32 + 1
    }

    /// The part of a scene of `scene` size a glass over `region` reads: `region` in the
    /// last level's texels grown by the disc, then each level's texels grown by the
    /// halving's reach, clipped to the scene. `None` if `region` lies outside the scene.
    /// Whatever is drawn under the glass there must be drawn before the glass captures it.
    pub fn read_region(
        &self,
        region: Rect<i32, Framebuffer>,
        scene: Size<i32, Framebuffer>,
    ) -> Option<Rect<i32, Framebuffer>> {
        crate::blur::BlurLayout::new(scene, region, self).map(|l| l.read_region())
    }
}

/// Which glass a [`Glass`] is: a value its caller keeps for the same glass from frame to
/// frame (a window's decoration node), under which the output's
/// [`Backdrops`](crate::Backdrops) keep its blur for reuse.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlassId(pub u64);

/// A glass of one frame ([`FrameRecorder::glass`](crate::FrameRecorder::glass)): the blur of
/// the scene under `region` by `filter`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Glass {
    /// Which glass.
    pub id: GlassId,
    /// The rest of the content cache's key (m6-plan 4.12's CP-M6-1 note (2)), which the
    /// caller changes whenever any of it changes: the output's transform and scale, and
    /// the drawing order under the glass (which elements are below it, and in what order).
    pub context: u64,
    /// Where the glass draws.
    pub region: Rect<i32, Framebuffer>,
    /// The blur.
    pub filter: BlurFilter,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_radius_chooses_the_halvings_and_the_disc_keeps_its_spread() {
        for (radius, level) in [
            (1.0, 1),
            (3.0, 2),
            (4.0, 2),
            (12.0, 4),
            (16.0, 4),
            (24.0, 5),
            (36.0, 5),
            (45.0, 6),
            (64.0, 6),
            (128.0, 7),
            (256.0, 8),
        ] {
            let f = BlurFilter::new(radius);
            assert_eq!(f.level(), level, "{radius}");
            let k = f64::from(1u32 << level);
            let chain = 0.25 * (k * k - 1.0);
            let disc_px = f.disc() * k;
            let total = chain + disc_px * disc_px / 4.0;
            assert!(
                (total - radius * radius).abs() < 1e-9,
                "{radius}: chain {chain} + disc {disc_px} px"
            );
            if radius >= 2.0 {
                let d = f.disc();
                assert!((0.9..=2.55).contains(&d), "{radius}: a disc of {d} texels");
                assert_eq!(f.taps(), if d > 2.25 { 12 } else { 8 }, "{radius}");
            }
        }
    }

    #[test]
    fn values_are_clamped_and_compare_in_fixed_point() {
        let f = BlurFilter::new(f64::NAN)
            .with_saturation(9.0)
            .with_multiply(Premultiplied([0.5, f32::NAN, 99.0, -1.0]))
            .with_grain(1.0)
            .with_taps(0);
        assert_eq!(f.radius(), 1.0);
        assert_eq!(f.saturation(), 2.0);
        assert_eq!(f.multiply(), Premultiplied([0.5, 1.0, 8.0, 0.0]));
        assert_eq!(f.grain(), 1.0 / 16.0);
        assert_eq!(f.taps(), 1);
        assert_eq!(BlurFilter::new(1000.0).radius(), BlurFilter::MAX_RADIUS);
        assert_eq!(BlurFilter::new(24.0), BlurFilter::new(24.0 + 1e-6));
        assert_ne!(BlurFilter::new(24.0), BlurFilter::new(24.0).with_seed(1));
        assert_eq!(BlurFilter::new(36.0).with_level_shift(-9).level(), 1);
        assert_eq!(BlurFilter::new(36.0).with_level_shift(1).level(), 6);
        assert_eq!(BlurFilter::new(36.0).with_taps(16).taps(), 16);
    }
}
