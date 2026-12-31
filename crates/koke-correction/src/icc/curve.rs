// SPDX-License-Identifier: GPL-3.0-or-later
//! The curves of a profile: a channel's values in [0, 1] to values in [0, 1].

use super::file::{Data, IccError, Tag};

/// How far a tone curve may fall where its two parts meet: what their numbers are rounded by
/// comes to less, in a file (16 binary places) and in the standards (BT.709's fall by 6e-5).
const MAX_FALL: f64 = 1.0 / 4096.0;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Curve {
    /// Values equally spaced from 0 to 1, at least two; between them, straight lines.
    Sampled(Box<[u16]>),
    Power(Power),
}

/// `(a·x + b)^g + e` from `d` up, and `c·x + f` below it: every parametric curve is one
/// (ICC.1:2022, 10.18). Where `a·x + b` is below 0, which the standard says nothing of, it is
/// taken as 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Power {
    g: f64,
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Power {
    fn gamma(g: f64) -> Self {
        Self {
            g,
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 0.0,
            e: 0.0,
            f: 0.0,
        }
    }

    fn apply(&self, x: f64) -> f64 {
        if x >= self.d {
            self.above(x)
        } else {
            self.below(x)
        }
    }

    fn above(&self, x: f64) -> f64 {
        (self.a * x + self.b).max(0.0).powf(self.g) + self.e
    }

    fn below(&self, x: f64) -> f64 {
        self.c * x + self.f
    }

    /// Whether it falls somewhere in [0, 1]: `a` and `g` are above 0, so below `d`, or there.
    fn falls(&self) -> bool {
        let breaks = self.d > 0.0 && self.d <= 1.0;
        self.c < 0.0 || breaks && self.below(self.d) - self.above(self.d) > MAX_FALL
    }

    /// The least x, within the curve's two parts, that gives `y`.
    fn invert(&self, y: f64) -> f64 {
        let line = (y - self.f) / self.c;
        if self.c > 0.0 && line < self.d {
            line
        } else {
            (((y - self.e).max(0.0).powf(1.0 / self.g) - self.b) / self.a).max(self.d)
        }
    }
}

impl Curve {
    /// Reads a `curveType` or a `parametricCurveType` element, and past it.
    pub(super) fn read(data: &mut Data<'_>) -> Result<Self, IccError> {
        match &data.kind()? {
            b"curv" => Self::read_curv(data),
            b"para" => Self::read_para(data),
            other => Err(data.wrong_type(*other)),
        }
    }

    fn read_curv(data: &mut Data<'_>) -> Result<Self, IccError> {
        let count = data.u32()?;
        match count {
            0 => Ok(Self::Power(Power::gamma(1.0))),
            // A u8Fixed8Number.
            1 => Self::power(data.u16()?.into(), data).map(|power| {
                Self::Power(Power {
                    g: power.g / 256.0,
                    ..power
                })
            }),
            _ => Ok(Self::Sampled(data.samples(count as usize, 2)?)),
        }
    }

    fn power(g: f64, data: &Data<'_>) -> Result<Power, IccError> {
        if g > 0.0 {
            Ok(Power::gamma(g))
        } else {
            Err(data.invalid("a curve's gamma is not above 0"))
        }
    }

    fn read_para(data: &mut Data<'_>) -> Result<Self, IccError> {
        let form = data.u16()?;
        data.u16()?;
        let mut power = Self::power(data.s15f16()?, data)?;
        if form == 0 {
            return Ok(Self::Power(power));
        }
        power.a = data.s15f16()?;
        power.b = data.s15f16()?;
        if power.a <= 0.0 {
            return Err(data.invalid("a curve does not rise"));
        }
        match form {
            1 => power.d = -power.b / power.a,
            2 => {
                power.d = -power.b / power.a;
                power.e = data.s15f16()?;
                power.f = power.e;
            }
            3 | 4 => {
                power.c = data.s15f16()?;
                power.d = data.s15f16()?;
                if form == 4 {
                    power.e = data.s15f16()?;
                    power.f = data.s15f16()?;
                }
            }
            _ => return Err(data.invalid("a curve is of an unknown form")),
        }
        Ok(Self::Power(power))
    }

    /// A tone curve: one that rises from black to white, so that it can be inverted. A dip of
    /// a measured one is taken as flat.
    pub(super) fn tone(tag: Tag<'_>) -> Result<Self, IccError> {
        let mut data = tag.data()?;
        let mut curve = Self::read(&mut data)?;
        if let Self::Sampled(samples) = &mut curve {
            let mut most = 0;
            for sample in samples {
                most = most.max(*sample);
                *sample = most;
            }
        }
        let falls = matches!(&curve, Self::Power(power) if power.falls());
        if falls || curve.apply(1.0) <= curve.apply(0.0) {
            return Err(data.invalid("the tone curve does not rise"));
        }
        Ok(curve)
    }

    /// The curves of a `vcgt` tag (Apple's; it is no part of the standard): a table of 1 or 3
    /// channels, or a gamma between a least and a greatest value of each.
    pub(super) fn calibration(tag: Tag<'_>) -> Result<[Self; 3], IccError> {
        let mut data = tag.of_type(b"vcgt")?;
        match data.u32()? {
            0 => {
                let (channels, count) = (data.u16()?, data.u16()?);
                let width = match data.u16()? {
                    // Adobe Gamma wrote 16-bit tables so, in a tag of this one length.
                    1 if (channels, count, data.len()) == (3, 256, 1584) => 2,
                    width => width,
                };
                if count < 2 {
                    return Err(data.invalid("its table has fewer than 2 entries"));
                }
                let mut channel = || data.samples(count.into(), width.into()).map(Self::Sampled);
                match channels {
                    1 => channel().map(|curve| [curve.clone(), curve.clone(), curve]),
                    3 => Ok([channel()?, channel()?, channel()?]),
                    _ => Err(data.invalid("its table has neither 1 nor 3 channels")),
                }
            }
            1 => {
                let mut channel = || {
                    let (g, least, most) = (data.s15f16()?, data.s15f16()?, data.s15f16()?);
                    if g <= 0.0 || most < least {
                        return Err(data.invalid("a channel does not rise"));
                    }
                    Ok(Self::Power(Power {
                        a: (most - least).powf(1.0 / g),
                        e: least,
                        ..Power::gamma(g)
                    }))
                };
                Ok([channel()?, channel()?, channel()?])
            }
            _ => Err(data.invalid("it is neither a table nor a formula")),
        }
    }

    /// `x`, clamped to [0, 1], through the curve.
    pub(super) fn apply(&self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        let y = match self {
            Self::Power(power) => power.apply(x),
            Self::Sampled(samples) => {
                #[expect(clippy::cast_precision_loss, reason = "a file has far fewer than 2^52")]
                let at = x * (samples.len() - 1) as f64;
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "within the samples"
                )]
                let low = (at as usize).min(samples.len() - 2);
                let [from, to] = [samples[low], samples[low + 1]].map(f64::from);
                #[expect(clippy::cast_precision_loss, reason = "as above")]
                let fraction = at - low as f64;
                (from + (to - from) * fraction) / f64::from(u16::MAX)
            }
        };
        koke_color::sanitize(y).clamp(0.0, 1.0)
    }

    /// The least value that a rising curve ([`Self::tone`]) takes to `y` or above; 1 if none
    /// does.
    pub(super) fn invert(&self, y: f64) -> f64 {
        if y <= self.apply(0.0) {
            return 0.0;
        }
        let x = match self {
            Self::Power(power) => power.invert(y),
            Self::Sampled(samples) => {
                let y = y * f64::from(u16::MAX);
                let above = samples.partition_point(|&sample| f64::from(sample) < y);
                if above == 0 || above == samples.len() {
                    return if above == 0 { 0.0 } else { 1.0 };
                }
                let [from, to] = [samples[above - 1], samples[above]].map(f64::from);
                #[expect(clippy::cast_precision_loss, reason = "a file has far fewer than 2^52")]
                let (low, last) = ((above - 1) as f64, (samples.len() - 1) as f64);
                (low + (y - from) / (to - from)) / last
            }
        };
        x.clamp(0.0, 1.0)
    }
}
