// SPDX-License-Identifier: GPL-3.0-or-later
//! 3D lookup tables of an SDR signal ([`Lut3`]) and the interpolation between their nodes
//! ([`tetrahedral`]).

use std::fmt;
use std::ops::RangeInclusive;

use crate::error::ColorError;

/// A 3D LUT of an SDR output's signal: what each color, as code values in [0, 1], becomes. It
/// holds what the GPU's image of it holds, 16 bits a channel.
#[derive(Clone, PartialEq, Eq)]
pub struct Lut3 {
    size: usize,
    /// Red's steps fastest, then green's, then blue's.
    nodes: Box<[[u16; 3]]>,
}

impl Lut3 {
    /// How many nodes an axis may have.
    pub const SIZES: RangeInclusive<usize> = 2..=65;

    /// The LUT of `size` nodes an axis, equally spaced from 0 to 1, that takes each node to
    /// what `f` gives of it. NaN becomes 0, and the rest is clamped to [0, 1]. Fails with
    /// [`ColorError::LutSize`] for a size outside [`Lut3::SIZES`].
    pub fn bake(size: usize, f: impl Fn([f64; 3]) -> [f64; 3]) -> Result<Self, ColorError> {
        if !Self::SIZES.contains(&size) {
            return Err(ColorError::LutSize(size));
        }
        let nodes = grid(size).map(|node| f(node).map(quantize)).collect();
        Ok(Self { size, nodes })
    }

    /// The number of nodes an axis.
    pub fn size(&self) -> usize {
        self.size
    }

    /// The nodes' 16-bit code values, red's steps fastest, then green's, then blue's.
    pub fn nodes(&self) -> impl ExactSizeIterator<Item = [u16; 3]> {
        self.nodes.iter().copied()
    }

    /// Whether the LUT changes no color: each node keeps its own, within the rounding of a
    /// table written with six decimals.
    pub fn is_identity(&self) -> bool {
        grid(self.size).zip(&self.nodes).all(|(node, value)| {
            node.iter()
                .zip(value)
                .all(|(&own, &value)| quantize(own).abs_diff(value) <= 1)
        })
    }

    /// What the LUT makes of the code values `rgb`, by [`tetrahedral`] interpolation: the
    /// formula the GPU's encode runs. NaN is read as 0, and the rest clamped to [0, 1].
    pub fn apply(&self, rgb: [f64; 3]) -> [f64; 3] {
        let n = self.size;
        tetrahedral([n; 3], rgb, |[r, g, b]| {
            self.nodes[r + n * (g + n * b)].map(|v| f64::from(v) / f64::from(u16::MAX))
        })
    }

    /// Corrects premultiplied `ARGB8888` pixels (`[B, G, R, A]`) in place, by their straight
    /// colors: an opaque pixel becomes what the encode makes of it. A color over its alpha is
    /// light the pixel adds: what is over it gains what the same light gains over black, so a
    /// pixel of alpha 0 and no light stays transparent. The alpha and the bytes past the last
    /// whole pixel stay.
    pub fn apply_argb8888(&self, pixels: &mut [u8]) {
        // Cursors are mostly runs of one color.
        let mut last = ([0; 4], [0; 4]);
        for pixel in pixels.as_chunks_mut::<4>().0 {
            if *pixel != last.0 {
                last = (*pixel, self.corrected_argb8888(*pixel));
            }
            *pixel = last.1;
        }
    }

    fn corrected_argb8888(&self, [b, g, r, a]: [u8; 4]) -> [u8; 4] {
        let full = f64::from(u8::MAX);
        let alpha = f64::from(a);
        let color = [r, g, b];
        let under = color.map(|v| v.min(a));
        let mut out = if a == 0 {
            [0.0; 3]
        } else {
            self.apply(under.map(|v| f64::from(v) / alpha))
                .map(|v| v * alpha)
        };
        if under != color {
            let light = self.apply(std::array::from_fn(|i| {
                f64::from(color[i] - under[i]) / full
            }));
            let black = self.apply([0.0; 3]);
            for (out, (light, black)) in out.iter_mut().zip(light.into_iter().zip(black)) {
                *out += (light - black).max(0.0) * full;
            }
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "rounded and not negative; more light than a byte holds is full"
        )]
        let [r, g, b] = out.map(|v| v.round() as u8);
        [b, g, r, a]
    }
}

impl fmt::Debug for Lut3 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lut3")
            .field("size", &self.size)
            .field("white", &self.nodes.last())
            .finish_non_exhaustive()
    }
}

/// The nodes of a LUT of `size` nodes an axis, in the order it holds them.
fn grid(size: usize) -> impl Iterator<Item = [f64; 3]> {
    #[expect(clippy::cast_precision_loss, reason = "at most 65 nodes")]
    let at = move |i: usize| i as f64 / (size - 1) as f64;
    (0..size.pow(3)).map(move |i| [i % size, i / size % size, i / (size * size)].map(at))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to [0, 1] before scaling to 16 bits; NaN casts to 0"
)]
fn quantize(v: f64) -> u16 {
    (v.clamp(0.0, 1.0) * f64::from(u16::MAX)).round() as u16
}

/// Interpolates the table of `sizes` nodes an axis (each at least 1), whose value at the node
/// of the given indices is `node`, at `at` ([0, 1] an axis; NaN is read as 0, and the rest
/// clamped): the weighted sum of the four corners of the tetrahedron it lies in. The cell's
/// tetrahedra share its diagonal from the least corner to the greatest, so that a gray reads
/// the grays alone. A map linear in each of them is exact, and one that is continuous at the
/// nodes stays so.
pub fn tetrahedral(
    sizes: [usize; 3],
    at: [f64; 3],
    node: impl Fn([usize; 3]) -> [f64; 3],
) -> [f64; 3] {
    let mut low = [0; 3];
    let mut fraction = [0.0; 3];
    for axis in 0..3 {
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a table's sizes are far below 2^52, and the position is within them"
        )]
        {
            let last = sizes[axis] - 1;
            let at = if at[axis].is_nan() {
                0.0
            } else {
                at[axis].clamp(0.0, 1.0)
            };
            let position = at * last as f64;
            low[axis] = (position as usize).min(last.saturating_sub(1));
            fraction[axis] = position - low[axis] as f64;
        }
    }
    // From the least corner, a step along each axis, the one furthest along first.
    let mut axes = [0, 1, 2];
    axes.sort_by(|&a, &b| fraction[b].total_cmp(&fraction[a]));
    let mut corner = low;
    let mut value = node(corner).map(|v| v * (1.0 - fraction[axes[0]]));
    for (i, &axis) in axes.iter().enumerate() {
        corner[axis] += 1;
        let next = axes.get(i + 1).map_or(0.0, |&next| fraction[next]);
        let weight = fraction[axis] - next;
        if weight > 0.0 {
            let v = node(corner);
            value = std::array::from_fn(|c| value[c] + v[c] * weight);
        }
    }
    value
}
