// SPDX-License-Identifier: GPL-3.0-or-later
//! The CPU model of the backdrop blur, in f64: what `blur_down.frag` and `glass.frag`
//! compute ([`crate::ops::BlurFilter`], [`crate::blur::BlurLayout`]). The chain's levels are
//! written only within the layout's rectangles; a read of any other texel panics, so the
//! reference also checks that the layout holds every texel the blur reads.

use crate::blur::{BlurLayout, level_size};
use crate::ops::BlurFilter;

/// The salt of the grain's hash (`glass.frag`'s `GRAIN_SALT`).
const GRAIN_SALT: u32 = 0x9e37_79b9;
/// The angle between two taps of the disc: the golden angle.
const GOLDEN: f64 = 2.399_963_229_728_653;

/// lowbias32 of a pixel and a seed: `glass.frag`'s `hash`.
pub(crate) fn hash(x: u32, y: u32, seed: u32) -> u32 {
    let mut h =
        x.wrapping_mul(0x8da6_b343) ^ y.wrapping_mul(0xd816_3841) ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    h
}

/// An image of premultiplied texels, some of which may be unwritten.
#[derive(Clone, Debug)]
struct Level {
    w: i64,
    h: i64,
    px: Vec<Option<[f64; 4]>>,
}

impl Level {
    fn new(w: i32, h: i32) -> Self {
        Self {
            w: i64::from(w),
            h: i64::from(h),
            px: vec![None; w as usize * h as usize],
        }
    }

    /// The texel at (x, y) clamped to the image's edge; panics on one not written.
    fn texel(&self, x: i64, y: i64) -> [f64; 4] {
        let (cx, cy) = (x.clamp(0, self.w - 1), y.clamp(0, self.h - 1));
        self.px[(cy * self.w + cx) as usize].unwrap_or_else(|| {
            panic!("the blur read texel ({cx}, {cy}) that its chain did not write")
        })
    }

    /// The bilinear sample at (x, y) in texel units (texel i spans i to i + 1), clamped to
    /// the edge, NaN and ±Inf read as 0 (`sanitize.glsl`).
    fn sample(&self, x: f64, y: f64) -> [f64; 4] {
        let (fx, fy) = (x - 0.5, y - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let [a, b, c, d] = [
            self.texel(x0, y0),
            self.texel(x0 + 1, y0),
            self.texel(x0, y0 + 1),
            self.texel(x0 + 1, y0 + 1),
        ];
        let v: [f64; 4] = std::array::from_fn(|i| {
            let top = a[i] * (1.0 - tx) + b[i] * tx;
            let bottom = c[i] * (1.0 - tx) + d[i] * tx;
            top * (1.0 - ty) + bottom * ty
        });
        v.map(|c| if c.is_finite() { c } else { 0.0 })
    }
}

/// A glass's blur: its image of the last level of its chain, where it lies in that level,
/// and its filter.
#[derive(Clone, Debug)]
pub(crate) struct Blurred {
    image: Level,
    left: i64,
    top: i64,
    level: u32,
    filter: BlurFilter,
}

/// The blur of `scene` (of `size`, row by row) by `filter`, laid out by `layout`.
pub(crate) fn blur(
    scene: &[[f64; 4]],
    size: (u32, u32),
    layout: &BlurLayout,
    filter: BlurFilter,
) -> Blurred {
    // The scene outside the read region is not there for the blur: reading it panics.
    let read = layout.read_region();
    let mut below = Level {
        w: i64::from(size.0),
        h: i64::from(size.1),
        px: scene
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                let (x, y) = ((i % size.0 as usize) as i32, (i / size.0 as usize) as i32);
                let inside = (read.left()..read.right()).contains(&x)
                    && (read.top()..read.bottom()).contains(&y);
                inside.then_some(c)
            })
            .collect(),
    };
    let scene_size = koke_geom::Size::new(size.0 as i32, size.1 as i32).expect("a scene size");
    let k = layout.level();
    for j in 1..=k {
        let lsize = level_size(scene_size, j);
        let mut level = Level::new(lsize.w(), lsize.h());
        let rect = layout.at(j);
        for y in rect.top()..rect.bottom() {
            for x in rect.left()..rect.right() {
                let (cx, cy) = (f64::from(2 * x + 1), f64::from(2 * y + 1));
                let taps = [
                    below.sample(cx, cy),
                    below.sample(cx + 1.0, cy + 1.0),
                    below.sample(cx - 1.0, cy - 1.0),
                    below.sample(cx + 1.0, cy - 1.0),
                    below.sample(cx - 1.0, cy + 1.0),
                ];
                let v = std::array::from_fn(|i| {
                    (taps[0][i] * 4.0 + taps[1][i] + taps[2][i] + taps[3][i] + taps[4][i]) / 8.0
                });
                level.px[(i64::from(y) * level.w + i64::from(x)) as usize] = Some(v);
            }
        }
        below = level;
    }
    let rect = layout.at(k);
    let mut image = Level::new(rect.width(), rect.height());
    for y in 0..image.h {
        for x in 0..image.w {
            image.px[(y * image.w + x) as usize] =
                Some(below.texel(x + i64::from(rect.left()), y + i64::from(rect.top())));
        }
    }
    Blurred {
        image,
        left: i64::from(rect.left()),
        top: i64::from(rect.top()),
        level: k,
        filter,
    }
}

impl Blurred {
    /// The glass's color at scene pixel (`x`, `y`), before its coverage.
    pub(crate) fn at(&self, x: u32, y: u32) -> [f64; 4] {
        let f = &self.filter;
        let scale = 1.0 / f64::from(1u32 << self.level);
        let at = [
            (f64::from(x) + 0.5) * scale - self.left as f64,
            (f64::from(y) + 0.5) * scale - self.top as f64,
        ];
        let taps = f.taps();
        let turn = f64::from(hash(x, y, f.seed())) * (std::f64::consts::TAU / 4_294_967_296.0);
        let mut sum = [0.0; 4];
        for i in 0..taps {
            let r = f.disc() * ((f64::from(i) + 0.5) / f64::from(taps)).sqrt();
            let a = turn + f64::from(i) * GOLDEN;
            let s = self.image.sample(at[0] + r * a.cos(), at[1] + r * a.sin());
            for c in 0..4 {
                sum[c] += s[c];
            }
        }
        let mut c = sum.map(|v| v / f64::from(taps));
        let grain = f64::from(hash(x, y, f.seed() ^ GRAIN_SALT)) / 4_294_967_296.0 - 0.5;
        let g = 2.0 * grain * f64::from(f.grain()) * c[3];
        for v in &mut c[..3] {
            *v += g;
        }
        let luma = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let sat = f64::from(f.saturation());
        let hi = c.iter().fold(f64::NEG_INFINITY, |m, &v| m.max(v));
        for v in &mut c[..3] {
            *v = luma + (*v - luma) * sat;
            // Past 1 the mix leaves the colors' range: no channel below 0 nor above the
            // brighter of the alpha and the brightest channel.
            if sat > 1.0 {
                *v = v.clamp(0.0, hi.max(0.0));
            }
        }
        let m = f.multiply().0;
        std::array::from_fn(|i| c[i] * f64::from(m[i]))
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Framebuffer, Rect, Size};

    use super::*;

    fn scene(w: u32, h: u32) -> Vec<[f64; 4]> {
        (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| {
                let v = if (x / 5 + y / 3) % 2 == 0 { 0.9 } else { 0.1 };
                [v, 0.5 * v, 1.0 - v, 1.0]
            })
            .collect()
    }

    /// A flat scene blurs to itself (every tap of every level is the same color), whatever
    /// the radius and wherever the glass lies, the edges included; the grain is 0 there.
    #[test]
    fn a_flat_scene_blurs_to_itself() {
        let (w, h) = (96u32, 64u32);
        let flat = vec![[0.25, 0.5, 0.75, 1.0]; (w * h) as usize];
        let size = Size::<i32, Framebuffer>::new(w as i32, h as i32).unwrap();
        for (region, radius) in [
            (Rect::from_edges(10, 8, 60, 40).unwrap(), 6.0),
            (Rect::from_edges(-10, -10, 30, 30).unwrap(), 20.0),
            (Rect::from_edges(0, 0, 96, 64).unwrap(), 64.0),
        ] {
            let filter = BlurFilter::new(radius).with_grain(0.0);
            let layout = BlurLayout::new(size, region, &filter).unwrap();
            let blurred = blur(&flat, (w, h), &layout, filter);
            let visible = region.intersection(&Rect::from_size(size)).unwrap();
            for y in visible.top()..visible.bottom() {
                for x in visible.left()..visible.right() {
                    let c = blurred.at(x as u32, y as u32);
                    for (i, (a, b)) in c.iter().zip([0.25, 0.5, 0.75, 1.0]).enumerate() {
                        assert!((a - b).abs() < 1e-12, "{radius} ({x}, {y})[{i}]: {a}");
                    }
                }
            }
        }
    }

    /// A saturation above 1 makes no channel negative nor brighter than the brighter of the
    /// blur's alpha and its brightest channel (an SDR backdrop stays within SDR, an HDR one
    /// keeps its headroom); at or below 1 it is the luma mix as it is (m6-plan U8's row:
    /// "彩度が 1 を越えるときの縛り").
    #[test]
    fn a_saturation_above_one_is_clamped_to_the_colors_range() {
        let (w, h) = (32u32, 32u32);
        let size = Size::<i32, Framebuffer>::new(w as i32, h as i32).unwrap();
        let region = Rect::from_edges(8, 8, 24, 24).unwrap();
        let at = |color: [f64; 4], s: f32| {
            let flat = vec![color; (w * h) as usize];
            let filter = BlurFilter::new(4.0).with_grain(0.0).with_saturation(s);
            let layout = BlurLayout::new(size, region, &filter).unwrap();
            blur(&flat, (w, h), &layout, filter).at(16, 16)
        };
        let near = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9);
        let red = [0.9, 0.1, 0.1, 1.0];
        assert!(
            near(at(red, 2.0), [1.0, 0.0, 0.0, 1.0]),
            "{:?}",
            at(red, 2.0)
        );
        // Premultiplied at a half: within the alpha.
        let half = [0.45, 0.05, 0.05, 0.5];
        assert!(
            near(at(half, 2.0), [0.5, 0.0, 0.0, 0.5]),
            "{:?}",
            at(half, 2.0)
        );
        // HDR: up to its brightest channel.
        let bright = [3.0, 1.0, 1.0, 1.0];
        let c = at(bright, 2.0);
        assert!(
            (c[0] - 3.0).abs() < 1e-9 && c[1] >= 0.0 && c[2] >= 0.0,
            "{c:?}"
        );
        // At 1 and below, as it was.
        let luma = 0.2126 * 0.9 + 0.7152 * 0.1 + 0.0722 * 0.1;
        let g = at(red, 0.5);
        assert!((g[0] - (luma + (0.9 - luma) * 0.5)).abs() < 1e-6, "{g:?}");
        assert!(near(at(red, 1.0), red));
    }

    /// The blur of a checkered scene is smooth (no pixel differs much from its neighbor)
    /// and keeps the scene's mean, and a wider radius smooths more.
    #[test]
    fn a_wider_blur_smooths_more_and_keeps_the_mean() {
        let (w, h) = (160u32, 120u32);
        let s = scene(w, h);
        let size = Size::<i32, Framebuffer>::new(w as i32, h as i32).unwrap();
        let region = Rect::from_edges(40, 30, 120, 90).unwrap();
        let spread = |radius: f64| {
            let filter = BlurFilter::new(radius).with_grain(0.0);
            let layout = BlurLayout::new(size, region, &filter).unwrap();
            let b = blur(&s, (w, h), &layout, filter);
            let (mut mean, mut steps, mut n) = (0.0, 0.0f64, 0.0);
            for y in 30..90 {
                for x in 40..119 {
                    let (a, c) = (b.at(x, y)[0], b.at(x + 1, y)[0]);
                    mean += a;
                    steps = steps.max((a - c).abs());
                    n += 1.0;
                }
            }
            (mean / n, steps)
        };
        let (mean6, step6) = spread(6.0);
        let (mean16, step16) = spread(16.0);
        assert!(
            (mean6 - 0.5).abs() < 0.05 && (mean16 - 0.5).abs() < 0.05,
            "{mean6} {mean16}"
        );
        assert!(step16 < step6, "{step16} < {step6}");
        assert!(step16 < 0.05, "{step16}");
    }

    #[test]
    fn the_hash_is_the_shaders() {
        assert_eq!(hash(0, 0, 0), 0);
        assert_ne!(hash(1, 0, 0), hash(0, 1, 0));
        assert_ne!(hash(5, 7, 1), hash(5, 7, 2));
        // lowbias32 by hand for (1, 0, 0): h = 0x8da6b343.
        let mut h: u32 = 0x8da6_b343;
        h ^= h >> 16;
        h = h.wrapping_mul(0x7feb_352d);
        h ^= h >> 15;
        h = h.wrapping_mul(0x846c_a68b);
        h ^= h >> 16;
        assert_eq!(hash(1, 0, 0), h);
    }
}
