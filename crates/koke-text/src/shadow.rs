// SPDX-License-Identifier: GPL-3.0-or-later
//! A text shadow's mask (m8-plan 3.1): grows one run's coverage by a spread and blurs it into
//! a shadow's mask.
//!
//! | Step | Rule |
//! |---|---|
//! | coverage | the run's glyphs as its raster has them (the shape, the scale, the subpixel offset, cut at the box), each pixel their alpha (a color glyph's too) |
//! | room | [`ShadowSpec::pad_px`] on each side of the box; a mask past one raster's bounds is not made ([`RasterError::PastBounds`]) |
//! | spread | each pixel `max(coverage, clamp(spread × s + 0.5 − d, 0, 1))`, `d` the exact Euclidean distance to the nearest pixel of at least half coverage, found only where it can change a pixel (Meijster's first phase as two integer scans of the rows; the second the lower envelope of the parabolas of the columns within reach alone, a row with none skipped; J-8462) |
//! | blur | σ = radius × s / 3 (the box shadow's reading of a radius): three box blurs for σ ≥ [`SMALL_SIGMA`] physical px, a sampled Gaussian of `ceil(3σ)` taps a side in 16-bit weights below it (J-8464); radius 0: none, a hard edge |
//! | mask | the result, one byte a pixel: the alpha of white premultiplied pixels ([`TextRaster::pad_px`]: the room) |
//! | work area | [`ShadowWork`]: the mask's planes (4 bytes a pixel) and a row's lines, reused from mask to mask, kept between masks up to [`KEEP_BYTES`] (J-8466), let go of whole when the worker idles ([`crate::WorkerLimits::shadow_work_idle`]) |

use koke_geom::Scale120;

use crate::raster::{self, Canvas, MAX_RASTER_PIXELS, MAX_RASTER_SIDE, RasterError, TextRaster};

/// A text shadow's mask as a raster's key holds it (m8-plan 3.1): its blur radius and its
/// spread in 64ths of a logical px. Its color, offsets and blend are not in it: one mask
/// serves every shadow of the same radius and spread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ShadowSpec {
    radius_64: u16,
    spread_64: u16,
}

impl ShadowSpec {
    /// A shadow whose blur reaches `radius` (a Gaussian of a third of it; 0: a hard edge)
    /// past its coverage grown by `spread`, logical px: each rounded to a 64th and clamped to
    /// `0..=1023 63/64` (one that is not a number: 0).
    pub fn new(radius: f32, spread: f32) -> Self {
        Self {
            radius_64: in_64ths(radius),
            spread_64: in_64ths(spread),
        }
    }

    /// The blur's reach, logical px.
    pub fn radius(self) -> f32 {
        f32::from(self.radius_64) / 64.0
    }

    /// The coverage's growth, logical px.
    pub fn spread(self) -> f32 {
        f32::from(self.spread_64) / 64.0
    }

    /// The room a mask of it takes around a run's box at `scale` on each side, physical px:
    /// `ceil((radius + spread) × s) + 1`.
    pub fn pad_px(self, scale: Scale120) -> u32 {
        let logical = f64::from(u32::from(self.radius_64) + u32::from(self.spread_64)) / 64.0;
        (logical * scale.as_f64()).ceil() as u32 + 1
    }
}

fn in_64ths(v: f32) -> u16 {
    if v.is_nan() {
        0
    } else {
        (f64::from(v) * 64.0)
            .round()
            .clamp(0.0, f64::from(u16::MAX)) as u16
    }
}

/// Below this σ (physical px) a sampled Gaussian blurs instead of three boxes, which do not
/// approximate it there (J-8464).
pub(crate) const SMALL_SIGMA: f64 = 3.0;

/// The most a work area keeps between masks (J-8466); past it, it lets go of all it holds.
pub(crate) const KEEP_BYTES: usize = 1 << 20;

/// A work area's bytes of a row's lines a column of the mask (the envelope's columns, its
/// parabolas' heights and starts, a blur's column sums).
const LINE_BYTES: usize = 4 + 8 + 8 + 4;

/// The most a work area holds while it makes a mask within one raster's bounds: 4 bytes a
/// pixel of the largest mask (16 MiB) and the lines of its widest row (J-8466), and the
/// Gaussian's weights.
pub(crate) const MAX_WORK_BYTES: usize = 4 * MAX_RASTER_PIXELS as usize
    + LINE_BYTES * (MAX_RASTER_SIDE as usize + 1)
    + 4 * (2 * SMALL_SIGMA as usize * 3 + 1);

/// The work area masks are made in (J-8466): the mask's coverage (a byte a pixel), a blur
/// pass's plane (a byte), the spread's vertical distances (two) and a row's lines. Reused
/// from mask to mask: [`Self::settle`] after each.
#[derive(Debug, Default)]
pub(crate) struct ShadowWork {
    plane: Vec<u8>,
    pass: Vec<u8>,
    vertical: Vec<u16>,
    columns: Vec<u32>,
    heights: Vec<f64>,
    starts: Vec<f64>,
    sums: Vec<u32>,
    weights: Vec<u32>,
}

impl ShadowWork {
    /// The bytes it holds.
    pub(crate) fn bytes(&self) -> usize {
        self.plane.capacity()
            + self.pass.capacity()
            + self.vertical.capacity() * 2
            + self.columns.capacity() * 4
            + (self.heights.capacity() + self.starts.capacity()) * 8
            + (self.sums.capacity() + self.weights.capacity()) * 4
    }

    /// After a mask: lets go of all it holds when that is past [`KEEP_BYTES`].
    pub(crate) fn settle(&mut self) {
        if self.bytes() > KEEP_BYTES {
            *self = Self::default();
        }
    }
}

/// `v` as `len` copies of `value`, its capacity grown to exactly `len` when short (so that the
/// work area is bounded by the masks it makes, not by a growth policy).
fn sized<T: Clone>(v: &mut Vec<T>, len: usize, value: T) -> &mut [T] {
    v.clear();
    v.reserve_exact(len);
    v.resize(len, value);
    v
}

/// A mask's coverage as a run's glyphs are composited onto it: the run's box `pad` px in from
/// the plane's top-left, alpha alone (as a [`TextRaster`]'s alpha takes them).
pub(crate) struct Coverage<'a> {
    plane: &'a mut [u8],
    stride: usize,
    pad: u32,
    size: (u32, u32),
}

impl Canvas for Coverage<'_> {
    fn size(&self) -> (u32, u32) {
        self.size
    }

    fn over(&mut self, x: u32, y: u32, source: [u8; 4]) {
        if source[3] == 0 {
            return;
        }
        let i = (y + self.pad) as usize * self.stride + (x + self.pad) as usize;
        self.plane[i] = raster::over_channel(self.plane[i], source[3], 255 - u32::from(source[3]));
    }
}

/// The size of a mask of a run's box of `size` with `pad` around it, within one raster's
/// bounds.
pub(crate) fn mask_size((width, height): (u32, u32), pad: u32) -> Result<(u32, u32), RasterError> {
    let size = (
        width.saturating_add(pad.saturating_mul(2)),
        height.saturating_add(pad.saturating_mul(2)),
    );
    if raster::within_bounds(size) {
        Ok(size)
    } else {
        Err(RasterError::PastBounds {
            width: size.0,
            height: size.1,
        })
    }
}

/// The mask of `spec` at `scale` of a run's box of `boxed` physical px whose baseline is
/// `baseline_px` below its top: `draw` composites the run's glyphs onto its coverage, `work`
/// holds the planes (call [`ShadowWork::settle`] after).
pub(crate) fn mask(
    work: &mut ShadowWork,
    spec: ShadowSpec,
    scale: Scale120,
    boxed: (u32, u32),
    baseline_px: u32,
    draw: impl FnOnce(&mut Coverage<'_>),
) -> Result<TextRaster, RasterError> {
    let pad = spec.pad_px(scale);
    let size = mask_size(boxed, pad)?;
    let (w, h) = (size.0 as usize, size.1 as usize);
    let plane = sized(&mut work.plane, w * h, 0);
    draw(&mut Coverage {
        plane,
        stride: w,
        pad,
        size: boxed,
    });
    let s = scale.as_f64();
    if spec.spread_64 > 0 {
        grow(work, w, h, f64::from(spec.spread()) * s);
    }
    if spec.radius_64 > 0 {
        let sigma = f64::from(spec.radius()) * s / 3.0;
        if sigma < SMALL_SIGMA {
            blur_gaussian(work, w, h, sigma);
        } else {
            blur_boxes(work, w, h, sigma);
        }
    }
    debug_assert!(work.bytes() <= MAX_WORK_BYTES, "{}", work.bytes());
    Ok(TextRaster::of_alpha(
        size,
        baseline_px + pad,
        pad,
        &work.plane,
    ))
}

/// Grows the plane by `spread` physical px: the exact Euclidean distance `d` to the nearest
/// pixel of at least half coverage gives `max(coverage, clamp(spread + 0.5 − d, 0, 1))`. Only
/// a `d` under `spread + 0.5` changes a pixel, so the vertical distances are capped past it
/// (two integer scans of the rows: Meijster's first phase) and each row's lower envelope is
/// of the parabolas of the columns within it alone, a row with none left as it is.
fn grow(work: &mut ShadowWork, w: usize, h: usize, spread: f64) {
    let reach = spread + 0.5;
    let within = reach.ceil() as u16;
    let far = within + 1;
    let ShadowWork {
        plane,
        vertical,
        columns,
        heights,
        starts,
        ..
    } = work;
    let vertical = sized(vertical, w * h, far);
    for y in 0..h {
        let (above, here) = vertical.split_at_mut(y * w);
        let here = &mut here[..w];
        let row = &plane[y * w..(y + 1) * w];
        if y == 0 {
            for (g, &c) in here.iter_mut().zip(row) {
                *g = if c >= 128 { 0 } else { far };
            }
        } else {
            let previous = &above[(y - 1) * w..];
            for ((g, &c), &p) in here.iter_mut().zip(row).zip(previous) {
                *g = if c >= 128 { 0 } else { (p + 1).min(far) };
            }
        }
    }
    for y in (0..h.saturating_sub(1)).rev() {
        let (here, below) = vertical.split_at_mut((y + 1) * w);
        for (g, &b) in here[y * w..].iter_mut().zip(&below[..w]) {
            *g = (*g).min(b + 1);
        }
    }
    let columns = sized(columns, w, 0);
    let heights = sized(heights, w, 0.0);
    let starts = sized(starts, w + 1, 0.0);
    let reach2 = reach * reach;
    for y in 0..h {
        let row = &vertical[y * w..(y + 1) * w];
        let mut k = 0usize;
        for (u, &gu) in row.iter().enumerate() {
            if gu > within {
                continue;
            }
            let uf = u as f64;
            let fu = f64::from(gu) * f64::from(gu);
            let mut s = f64::NEG_INFINITY;
            while k > 0 {
                let pf = f64::from(columns[k - 1]);
                s = ((fu + uf * uf) - (heights[k - 1] + pf * pf)) / (2.0 * (uf - pf));
                if k > 1 && s <= starts[k - 1] {
                    k -= 1;
                } else {
                    break;
                }
            }
            if k == 0 {
                s = f64::NEG_INFINITY;
            }
            columns[k] = u as u32;
            heights[k] = fu;
            starts[k] = s;
            k += 1;
        }
        if k == 0 {
            continue;
        }
        let out = &mut plane[y * w..(y + 1) * w];
        let mut j = 0usize;
        for (x, m) in out.iter_mut().enumerate() {
            let xf = x as f64;
            while j + 1 < k && starts[j + 1] < xf {
                j += 1;
            }
            let dx = xf - f64::from(columns[j]);
            let d2 = dx * dx + heights[j];
            if d2 < reach2 {
                *m = (*m).max(grown(reach, d2));
            }
        }
    }
}

/// A pixel's value at the squared distance `d2` (under `reach²`) from the grown coverage.
pub(crate) fn grown(reach: f64, d2: f64) -> u8 {
    ((reach - d2.sqrt()).min(1.0) * 255.0).round() as u8
}

/// A sampled Gaussian of σ, `ceil(3σ)` taps a side, its weights normalized in 16 bits, across
/// then down, in bytes (outside the plane is 0).
fn blur_gaussian(work: &mut ShadowWork, w: usize, h: usize, sigma: f64) {
    let ShadowWork {
        plane,
        pass,
        weights,
        ..
    } = work;
    let k = (3.0 * sigma).ceil() as usize;
    let tap = |i: usize| {
        let d = i as f64 - k as f64;
        (-(d * d) / (2.0 * sigma * sigma)).exp()
    };
    let sum: f64 = (0..=2 * k).map(tap).sum();
    let weights = sized(weights, 2 * k + 1, 0);
    for (i, weight) in weights.iter_mut().enumerate() {
        *weight = (tap(i) / sum * 65536.0).round() as u32;
    }
    let pass = sized(pass, w * h, 0);
    let weighed = |acc: u32| ((acc + 32768) >> 16).min(255) as u8;
    for y in 0..h {
        let row = &plane[y * w..(y + 1) * w];
        for x in 0..w {
            let first = x.saturating_sub(k);
            let last = (x + k).min(w - 1);
            let acc: u32 = (first..=last)
                .map(|sx| weights[sx + k - x] * u32::from(row[sx]))
                .sum();
            pass[y * w + x] = weighed(acc);
        }
    }
    for y in 0..h {
        let first = y.saturating_sub(k);
        let last = (y + k).min(h - 1);
        for x in 0..w {
            let acc: u32 = (first..=last)
                .map(|sy| weights[sy + k - y] * u32::from(pass[sy * w + x]))
                .sum();
            plane[y * w + x] = weighed(acc);
        }
    }
}

/// Three odd box widths whose variances sum to about σ² (Kutskir's boxes for a Gaussian).
pub(crate) fn boxes(sigma: f64) -> [usize; 3] {
    let n = 3.0;
    let ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = ideal.floor() as i64;
    if wl % 2 == 0 {
        wl -= 1;
    }
    let wl = wl.max(1);
    let wu = wl + 2;
    let m_ideal = (12.0 * sigma * sigma - n * (wl * wl) as f64 - 4.0 * n * wl as f64 - 3.0 * n)
        / (-4.0 * wl as f64 - 4.0);
    let m = m_ideal.round().clamp(0.0, 3.0) as usize;
    std::array::from_fn(|i| if i < m { wl as usize } else { wu as usize })
}

/// Three box blurs of σ's [`boxes`], each across then down, in bytes (outside the plane is
/// 0).
fn blur_boxes(work: &mut ShadowWork, w: usize, h: usize, sigma: f64) {
    let ShadowWork {
        plane, pass, sums, ..
    } = work;
    let pass = sized(pass, w * h, 0);
    let sums = sized(sums, w, 0);
    for width in boxes(sigma) {
        if width <= 1 {
            continue;
        }
        let r = (width - 1) / 2;
        box_across(plane, pass, w, h, r);
        box_down(pass, plane, w, h, r, sums);
    }
}

/// The reciprocal of `width` in 32-bit fixed point.
fn reciprocal(width: usize) -> u64 {
    ((1u64 << 32) as f64 / width as f64).round() as u64
}

/// `acc` times a [`reciprocal`], rounded.
fn divide(acc: u32, m: u64) -> u8 {
    ((u64::from(acc) * m + (1 << 31)) >> 32) as u8
}

fn box_across(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let m = reciprocal(2 * r + 1);
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let out = &mut dst[y * w..(y + 1) * w];
        let mut acc: u32 = row[..=r.min(w - 1)].iter().map(|&v| u32::from(v)).sum();
        for (x, o) in out.iter_mut().enumerate() {
            *o = divide(acc, m);
            if x + r + 1 < w {
                acc += u32::from(row[x + r + 1]);
            }
            if x >= r {
                acc -= u32::from(row[x - r]);
            }
        }
    }
}

fn box_down(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, sums: &mut [u32]) {
    let m = reciprocal(2 * r + 1);
    sums.fill(0);
    for y in 0..=r.min(h - 1) {
        for (a, &v) in sums.iter_mut().zip(&src[y * w..(y + 1) * w]) {
            *a += u32::from(v);
        }
    }
    for y in 0..h {
        for (o, &a) in dst[y * w..(y + 1) * w].iter_mut().zip(sums.iter()) {
            *o = divide(a, m);
        }
        if y + r + 1 < h {
            for (a, &v) in sums.iter_mut().zip(&src[(y + r + 1) * w..(y + r + 2) * w]) {
                *a += u32::from(v);
            }
        }
        if y >= r {
            for (a, &v) in sums.iter_mut().zip(&src[(y - r) * w..(y - r + 1) * w]) {
                *a -= u32::from(v);
            }
        }
    }
}

#[cfg(test)]
mod tests;
