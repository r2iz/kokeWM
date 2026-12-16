// SPDX-License-Identifier: GPL-3.0-or-later
//! YCbCr signals (ITU-T H.273, as color-representation-v1 names them): the matrix and range
//! that turn code values into R'G'B' ([`YcbcrModel`]), their quantization, the six chroma
//! sample locations of 4:2:0 ([`ChromaLocation`]), and the 10-bit signal values of P010
//! ([`P010View`]). This is the CPU reference the GPU's YUV import is compared with
//! (m5b-plan 4.7).
//!
//! The decode does not clamp: codes outside the nominal range give R'G'B' below 0 or above
//! 1, which the transfer function's decode takes (gamma 2.2 extends with the sign).

use std::num::NonZeroU32;

use crate::mat3::Mat3;

/// H.273's MatrixCoefficients that kokeWM decodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum YcbcrCoefficients {
    /// MatrixCoefficients 0 (GBR): Y is G, Cb is B and Cr is R.
    Identity,
    /// BT.601 (MatrixCoefficients 5 and 6): Kr 0.299, Kb 0.114.
    Bt601,
    /// BT.709 (MatrixCoefficients 1): Kr 0.2126, Kb 0.0722.
    Bt709,
    /// BT.2020 non-constant luminance (MatrixCoefficients 9): Kr 0.2627, Kb 0.0593.
    Bt2020,
}

/// Kr and Kb in ten-thousandths, the precision H.273 states them in.
const K: i128 = 10_000;

impl YcbcrCoefficients {
    /// (Kr, Kb) in ten-thousandths; none for the identity.
    fn kr_kb(self) -> Option<(i128, i128)> {
        match self {
            Self::Identity => None,
            Self::Bt601 => Some((2990, 1140)),
            Self::Bt709 => Some((2126, 722)),
            Self::Bt2020 => Some((2627, 593)),
        }
    }
}

/// H.273's VideoFullRangeFlag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum YcbcrRange {
    /// Codes span 0 to 2^n − 1; Cb and Cr are centered on 2^(n − 1).
    Full,
    /// Y (and every component of the identity) spans 16 to 235, Cb and Cr 16 to 240 around
    /// 128, each times 2^(n − 8).
    Limited,
}

/// The bits of a code value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CodeDepth {
    /// 8 bits (NV12).
    Bits8,
    /// 10 bits (P010's signal).
    Bits10,
}

impl CodeDepth {
    /// The number of bits, n.
    pub fn bits(self) -> u32 {
        match self {
            Self::Bits8 => 8,
            Self::Bits10 => 10,
        }
    }

    /// The largest code, 2^n − 1.
    pub fn max_code(self) -> u16 {
        (1 << self.bits()) - 1
    }
}

/// How a YCbCr signal maps to R'G'B': its coefficients and its range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct YcbcrModel {
    /// The matrix coefficients.
    pub coefficients: YcbcrCoefficients,
    /// The range of the codes.
    pub range: YcbcrRange,
}

/// An affine map of three values: `matrix · v + offset`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct YcbcrAffine {
    /// The linear part.
    pub matrix: Mat3,
    /// The constant part.
    pub offset: [f64; 3],
}

impl YcbcrAffine {
    /// `matrix · v + offset`.
    pub fn apply(&self, v: [f64; 3]) -> [f64; 3] {
        let m = self.matrix.apply(v);
        std::array::from_fn(|i| m[i] + self.offset[i])
    }
}

/// How one stored component relates to its signal value E: `code = scale · E + center`.
#[derive(Clone, Copy)]
struct Quantization {
    scale: f64,
    center: f64,
}

impl YcbcrModel {
    /// The model of `coefficients` over `range`.
    pub const fn new(coefficients: YcbcrCoefficients, range: YcbcrRange) -> Self {
        Self {
            coefficients,
            range,
        }
    }

    /// The quantization of Y (and of every component of the identity), and of Cb and Cr.
    fn quantization(&self, depth: CodeDepth) -> (Quantization, Quantization) {
        let m = f64::from(1u32 << (depth.bits() - 8));
        let max = f64::from(depth.max_code());
        let half = f64::from(1u32 << (depth.bits() - 1));
        let luma = match self.range {
            YcbcrRange::Limited => Quantization {
                scale: 219.0 * m,
                center: 16.0 * m,
            },
            YcbcrRange::Full => Quantization {
                scale: max,
                center: 0.0,
            },
        };
        let chroma = match (self.coefficients, self.range) {
            (YcbcrCoefficients::Identity, _) => luma,
            (_, YcbcrRange::Limited) => Quantization {
                scale: 224.0 * m,
                center: 128.0 * m,
            },
            (_, YcbcrRange::Full) => Quantization {
                scale: max,
                center: half,
            },
        };
        (luma, chroma)
    }

    /// The matrix from (E'Y, E'PB, E'PR) to R'G'B'.
    fn ycbcr_to_rgb(&self) -> Mat3 {
        let Some((kr, kb)) = self.coefficients.kr_kb() else {
            return Mat3([[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
        };
        let (kr, kb) = (kr as f64 / K as f64, kb as f64 / K as f64);
        let kg = 1.0 - kr - kb;
        Mat3([
            [1.0, 0.0, 2.0 * (1.0 - kr)],
            [
                1.0,
                -2.0 * kb * (1.0 - kb) / kg,
                -2.0 * kr * (1.0 - kr) / kg,
            ],
            [1.0, 2.0 * (1.0 - kb), 0.0],
        ])
    }

    /// The code values (Y, Cb, Cr) of R'G'B' `rgb` before rounding (H.273's quantization
    /// without its `Round` and clip), in f64.
    pub fn code_values(&self, depth: CodeDepth, rgb: [f64; 3]) -> [f64; 3] {
        let [r, g, b] = rgb;
        let signal = match self.coefficients.kr_kb() {
            None => [g, b, r],
            Some((kr, kb)) => {
                let (kr, kb) = (kr as f64 / K as f64, kb as f64 / K as f64);
                let y = kr * r + (1.0 - kr - kb) * g + kb * b;
                [
                    y,
                    (b - y) / (2.0 * (1.0 - kb)),
                    (r - y) / (2.0 * (1.0 - kr)),
                ]
            }
        };
        let (luma, chroma) = self.quantization(depth);
        let q = [luma, chroma, chroma];
        std::array::from_fn(|i| q[i].scale * signal[i] + q[i].center)
    }

    /// The stored codes (Y, Cb, Cr) of R'G'B' `rgb`: H.273's quantization rounded with its
    /// `Round` (a code value of exactly k + 0.5 goes to k + 1) and clipped to [0, 2^n − 1].
    ///
    /// The rounding is exact: each input is taken on a grid of 2^−64 and the arithmetic is
    /// on integers, so a code value exactly halfway rounds the way H.273 says even where f64
    /// would come out a hair under it. What is not a number is 0, and inputs beyond ±256
    /// are taken as ±256 (far past every code).
    pub fn to_codes(&self, depth: CodeDepth, rgb: [f64; 3]) -> [u16; 3] {
        let [r, g, b] = rgb.map(on_grid);
        let n = depth.bits();
        let m = 1i128 << (n - 8);
        let max = i128::from(depth.max_code());
        let half = 1i128 << (n - 1);
        // Each code is `num / den` before rounding.
        let fractions: [(i128, i128); 3] = match (self.coefficients.kr_kb(), self.range) {
            (None, range) => [g, b, r].map(|e| match range {
                YcbcrRange::Limited => (219 * m * e + 16 * m * GRID, GRID),
                YcbcrRange::Full => (max * e, GRID),
            }),
            (Some((kr, kb)), range) => {
                // Y = y / (K · GRID); Pb = pb / (2 (K − Kb) GRID); Pr likewise.
                let y = kr * r + (K - kr - kb) * g + kb * b;
                let (pb, pb_den) = (K * b - y, 2 * (K - kb) * GRID);
                let (pr, pr_den) = (K * r - y, 2 * (K - kr) * GRID);
                match range {
                    YcbcrRange::Limited => [
                        (219 * m * y + 16 * m * K * GRID, K * GRID),
                        (224 * m * pb + 128 * m * pb_den, pb_den),
                        (224 * m * pr + 128 * m * pr_den, pr_den),
                    ],
                    YcbcrRange::Full => [
                        (max * y, K * GRID),
                        (max * pb + half * pb_den, pb_den),
                        (max * pr + half * pr_den, pr_den),
                    ],
                }
            }
        };
        fractions.map(|(num, den)| {
            let rounded = (2 * num + den).div_euclid(2 * den);
            rounded.clamp(0, max) as u16
        })
    }

    /// The R'G'B' of stored codes (Y, Cb, Cr), unclamped.
    pub fn from_codes(&self, depth: CodeDepth, codes: [u16; 3]) -> [f64; 3] {
        let max = f64::from(depth.max_code());
        self.decode(depth)
            .apply(codes.map(|code| f64::from(code) / max))
    }

    /// The map from normalized samples (code / (2^n − 1), what a UNORM view of the plane
    /// reads; for P010 after [`P010View::signal`]) in the order (Y, Cb, Cr) to R'G'B'.
    pub fn decode(&self, depth: CodeDepth) -> YcbcrAffine {
        let max = f64::from(depth.max_code());
        let (luma, chroma) = self.quantization(depth);
        let q = [luma, chroma, chroma];
        // E = (max · v − center) / scale for each component.
        let gain = q.map(|q| max / q.scale);
        let shift = q.map(|q| -q.center / q.scale);
        let to_rgb = self.ycbcr_to_rgb();
        let matrix = Mat3(
            to_rgb
                .0
                .map(|row| std::array::from_fn(|c| row[c] * gain[c])),
        );
        YcbcrAffine {
            matrix,
            offset: to_rgb.apply(shift),
        }
    }
}

/// The grid [`YcbcrModel::to_codes`] takes its inputs on: 2^64 steps per unit.
const GRID: i128 = 1 << 64;

/// `v` in steps of 1 / [`GRID`]: NaN is 0 and the value is clamped to ±256.
fn on_grid(v: f64) -> i128 {
    let v = if v.is_nan() {
        0.0
    } else {
        v.clamp(-256.0, 256.0)
    };
    // Scaling by a power of two is exact; the rounding only moves values finer than the grid.
    (v * GRID as f64).round() as i128
}

/// H.273's Chroma420SampleLocType: where the chroma samples of 4:2:0 sit among the luma
/// samples (color-representation-v1's chroma_location type_0 to type_5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChromaLocation {
    /// Horizontally on the even luma samples, vertically between two rows (MPEG-2, H.264's
    /// default).
    Type0,
    /// Between luma samples in both directions (MPEG-1, JPEG).
    Type1,
    /// On the even luma samples in both directions (BT.2020's and HEVC UHD's).
    Type2,
    /// Horizontally between luma samples, vertically on the even rows.
    Type3,
    /// Horizontally on the even luma samples, vertically on the odd rows.
    Type4,
    /// Horizontally between luma samples, vertically on the odd rows.
    Type5,
}

/// The chroma texture coordinate of a luma texture coordinate, per axis:
/// `scale · u + offset` (both normalized to their plane).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChromaUv {
    /// The scale of (u, v): `W / (2 · ceil(W / 2))`, 1 on an even side.
    pub scale: [f64; 2],
    /// The offset of (u, v): `(0.25 − off / 2) / ceil(W / 2)`.
    pub offset: [f64; 2],
}

impl ChromaUv {
    /// The chroma coordinate of luma coordinate `uv`.
    pub fn apply(&self, uv: [f64; 2]) -> [f64; 2] {
        std::array::from_fn(|i| self.scale[i] * uv[i] + self.offset[i])
    }
}

impl ChromaLocation {
    /// The six types, in order.
    pub const ALL: [ChromaLocation; 6] = [
        ChromaLocation::Type0,
        ChromaLocation::Type1,
        ChromaLocation::Type2,
        ChromaLocation::Type3,
        ChromaLocation::Type4,
        ChromaLocation::Type5,
    ];

    /// Where a chroma sample sits, per axis, in luma samples: chroma sample `k` is on luma
    /// sample `2k + off` (m5b-tables 4.7.5).
    pub fn luma_offset(self) -> [f64; 2] {
        match self {
            Self::Type0 => [0.0, 0.5],
            Self::Type1 => [0.5, 0.5],
            Self::Type2 => [0.0, 0.0],
            Self::Type3 => [0.5, 0.0],
            Self::Type4 => [0.0, 1.0],
            Self::Type5 => [0.5, 1.0],
        }
    }

    /// The chroma coordinates of a buffer `width` × `height` (luma samples, in buffer
    /// coordinates: before the viewport's crop and the buffer transform). With texel
    /// centers at `j + 0.5`, luma coordinate `p` is chroma coordinate `p / 2 + 0.25 − off / 2`
    /// (m5b-tables 4.7.5). The chroma plane is `ceil(W / 2)` wide; kokeWM's 4:2:0 buffers
    /// have even sides, where the scale is 1.
    pub fn chroma_uv(self, width: NonZeroU32, height: NonZeroU32) -> ChromaUv {
        let off = self.luma_offset();
        let luma = [width.get(), height.get()].map(f64::from);
        let chroma = [width.get(), height.get()].map(|side| f64::from(side.div_ceil(2)));
        ChromaUv {
            scale: std::array::from_fn(|i| luma[i] / (2.0 * chroma[i])),
            offset: std::array::from_fn(|i| (0.25 - off[i] / 2.0) / chroma[i]),
        }
    }
}

/// A chroma plane of (Cb, Cr) samples, row by row, sampled as the GPU samples it: linear
/// filtering with texel centers at `j + 0.5` and the edges clamped.
#[derive(Debug, Clone, Copy)]
pub struct ChromaPlane<'a> {
    width: u32,
    height: u32,
    samples: &'a [[f64; 2]],
}

impl<'a> ChromaPlane<'a> {
    /// The plane of `width` × `height` `samples`; none if a side is 0 or the samples are not
    /// `width · height`.
    pub fn new(width: u32, height: u32, samples: &'a [[f64; 2]]) -> Option<Self> {
        let count = usize::try_from(u64::from(width) * u64::from(height)).ok()?;
        (count > 0 && samples.len() == count).then_some(Self {
            width,
            height,
            samples,
        })
    }

    /// The sample at normalized coordinate `uv`.
    pub fn sample(&self, uv: [f64; 2]) -> [f64; 2] {
        let axis = |u: f64, side: u32| {
            let x = u * f64::from(side) - 0.5;
            let i = x.floor();
            let last = i64::from(side) - 1;
            let index = |i: f64| (i as i64).clamp(0, last) as usize;
            (index(i), index(i + 1.0), x - i)
        };
        let (x0, x1, fx) = axis(uv[0], self.width);
        let (y0, y1, fy) = axis(uv[1], self.height);
        let at = |x: usize, y: usize| self.samples[y * self.width as usize + x];
        let lerp = |a: [f64; 2], b: [f64; 2], t: f64| -> [f64; 2] {
            std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
        };
        lerp(
            lerp(at(x0, y0), at(x1, y0), fx),
            lerp(at(x0, y1), at(x1, y1), fx),
            fy,
        )
    }
}

/// How the planes of P010 (10-bit codes in the top bits of 16-bit words) are viewed by the
/// GPU (m5b-plan 4.7). kokeWM's shader path uses [`P010View::R16`] (CP-M5b-1, ADR-029
/// decision 29).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum P010View {
    /// R10X6 (and R10X6G10X6) as Vulkan defines them: the sample is the 10-bit signal,
    /// `v / 1023`. ANV (Mesa 26.2.4) samples these views as R16, `64v / 65535` (m5b Y0a), so
    /// kokeWM does not use them; this variant is the definition, kept for comparisons.
    R10x6,
    /// R16 (and R16G16): the sample is the word, `64v / 65535`.
    R16,
}

impl P010View {
    /// What the view samples for 10-bit `code`.
    pub fn sample(self, code: u16) -> f64 {
        match self {
            Self::R10x6 => f64::from(code) / 1023.0,
            Self::R16 => f64::from(p010_word(code)) / 65535.0,
        }
    }

    /// The 10-bit signal value (`v / 1023`) of what the view sampled: an R16 sample is
    /// brought back by `65535 / 65472` (= 1.000962…), an R10X6 one is the signal.
    pub fn signal(self, sample: f64) -> f64 {
        match self {
            Self::R10x6 => sample,
            Self::R16 => sample * (65535.0 / 65472.0),
        }
    }
}

/// The 16-bit P010 word of 10-bit `code` (`code << 6`); a code past 10 bits saturates at
/// 1023.
pub fn p010_word(code: u16) -> u16 {
    code.min(1023) << 6
}

/// The 10-bit code of a P010 word: its top 10 bits (the low 6 are padding).
pub fn p010_code(word: u16) -> u16 {
    word >> 6
}
