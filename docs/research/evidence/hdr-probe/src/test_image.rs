// SPDX-License-Identifier: GPL-3.0-or-later
//! The probe's test image (plan 4, step 4): color bars, eleven gray steps from 0 to 100 %
//! in 10 % steps, and the step number as a large seven-segment digit.
//!
//! No channel exceeds `MAX_LEVEL` (148/255): once the connector is in HDR the sink reads
//! the pixels as PQ, and 148/255 is about 203 cd/m², the reference white. A full 255 would
//! drive the panel to its peak.

/// The brightest channel value the image uses.
pub(crate) const MAX_LEVEL: u8 = 148;

/// Draws image `step` (0–9) into `pixels`: `height` rows of `pitch` bytes, each starting
/// with `width` XRGB8888 pixels in memory order B, G, R, X. The row padding is left alone.
pub(crate) fn draw(pixels: &mut [u8], width: usize, height: usize, pitch: usize, step: u8) {
    let bars = row(width, |x| BARS[x * BARS.len() / width]);
    let grays = row(width, |x| [gray(x * 11 / width); 3]);
    let digit = Digit::placed(width, height, step);
    for (y, line) in pixels.chunks_mut(pitch).take(height).enumerate() {
        let line = &mut line[..width * 4];
        if y < height / 2 {
            line.copy_from_slice(&bars);
        } else if y < height * 3 / 4 {
            line.copy_from_slice(&grays);
        } else {
            line.copy_from_slice(&row(width, |x| {
                if digit.lit(x, y) {
                    [MAX_LEVEL; 3]
                } else {
                    [0; 3]
                }
            }));
        }
    }
}

const M: u8 = MAX_LEVEL;
/// White, yellow, cyan, green, magenta, red, blue, black, as (R, G, B).
const BARS: [[u8; 3]; 8] = [
    [M, M, M],
    [M, M, 0],
    [0, M, M],
    [0, M, 0],
    [M, 0, M],
    [M, 0, 0],
    [0, 0, M],
    [0, 0, 0],
];

/// Gray step `k` of 0–10: k tenths of the maximum level.
fn gray(k: usize) -> u8 {
    u8::try_from((usize::from(MAX_LEVEL) * k + 5) / 10).unwrap_or(MAX_LEVEL)
}

/// One row of `width` pixels whose (R, G, B) `color` gives, in memory order.
fn row(width: usize, color: impl Fn(usize) -> [u8; 3]) -> Vec<u8> {
    (0..width)
        .flat_map(|x| {
            let [r, g, b] = color(x);
            [b, g, r, 0]
        })
        .collect()
}

/// A seven-segment digit centred in the bottom quarter of the image.
struct Digit {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    thickness: usize,
    segments: u8,
}

impl Digit {
    /// Segments a–g as bits 0–6 for the digits 0–9.
    const SEGMENTS: [u8; 10] = [0x3f, 0x06, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 0x07, 0x7f, 0x6f];

    fn placed(image_width: usize, image_height: usize, step: u8) -> Self {
        let band_top = image_height * 3 / 4;
        let band = image_height - band_top;
        let height = band * 4 / 5;
        let width = height / 2;
        Self {
            left: image_width.saturating_sub(width) / 2,
            top: band_top + (band - height) / 2,
            width,
            height,
            thickness: (height / 10).max(1),
            segments: Self::SEGMENTS[usize::from(step % 10)],
        }
    }

    fn lit(&self, x: usize, y: usize) -> bool {
        let (Some(x), Some(y)) = (x.checked_sub(self.left), y.checked_sub(self.top)) else {
            return false;
        };
        if x >= self.width || y >= self.height {
            return false;
        }
        let (t, half) = (self.thickness, self.height / 2);
        let (top, bottom) = (y < t, y >= self.height - t);
        let middle = y + t / 2 >= half && y < half + (t - t / 2);
        let (left, right) = (x < t, x >= self.width - t);
        let upper = y < half;
        let on = [
            top,
            right && upper,
            right && !upper,
            bottom,
            left && !upper,
            left && upper,
            middle,
        ];
        on.iter()
            .enumerate()
            .any(|(segment, &on)| on && self.segments & 1 << segment != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 384;
    const H: usize = 216;

    fn image(step: u8) -> Vec<u8> {
        let mut pixels = vec![0u8; W * 4 * H];
        draw(&mut pixels, W, H, W * 4, step);
        pixels
    }

    fn pixel(pixels: &[u8], x: usize, y: usize) -> [u8; 3] {
        let at = y * W * 4 + x * 4;
        [pixels[at + 2], pixels[at + 1], pixels[at]]
    }

    /// The SMPTE ST 2084 EOTF: the luminance a sink shows for `code` (full range, 8 bits).
    fn pq_nits(code: u8) -> f64 {
        let (m1, m2) = (0.159_301_757_812_5, 78.843_75);
        let (c1, c2, c3) = (0.835_937_5, 18.851_562_5, 18.687_5);
        let e = f64::from(code) / 255.0;
        let p = e.powf(1.0 / m2);
        10_000.0 * ((p - c1).max(0.0) / (c2 - c3 * p)).powf(1.0 / m1)
    }

    #[test]
    fn the_brightest_level_is_about_203_nits_as_pq() {
        let nits = pq_nits(MAX_LEVEL);
        assert!((195.0..=210.0).contains(&nits), "{nits}");
        assert!(pq_nits(255) > 9_000.0);
    }

    #[test]
    fn no_channel_exceeds_the_maximum_level() {
        for step in 0..=9 {
            let pixels = image(step);
            let (pixels, rest) = pixels.as_chunks::<4>();
            assert!(rest.is_empty());
            for px in pixels {
                assert!(
                    px[..3].iter().all(|&c| c <= MAX_LEVEL),
                    "step {step}: {px:?}"
                );
                assert_eq!(px[3], 0);
            }
        }
    }

    #[test]
    fn the_top_half_holds_the_eight_color_bars() {
        let pixels = image(1);
        let m = MAX_LEVEL;
        let bars = [
            [m, m, m],
            [m, m, 0],
            [0, m, m],
            [0, m, 0],
            [m, 0, m],
            [m, 0, 0],
            [0, 0, m],
            [0, 0, 0],
        ];
        for (i, bar) in bars.iter().enumerate() {
            assert_eq!(pixel(&pixels, i * W / 8 + W / 16, H / 4), *bar, "bar {i}");
        }
    }

    #[test]
    fn the_gray_steps_rise_by_a_tenth_of_the_maximum() {
        let pixels = image(1);
        for k in 0..=10usize {
            let level = u8::try_from((usize::from(MAX_LEVEL) * k + 5) / 10).unwrap();
            let x = k * W / 11 + W / 22;
            assert_eq!(pixel(&pixels, x, H * 5 / 8), [level; 3], "step {k}");
        }
    }

    #[test]
    fn the_digit_is_the_only_difference_between_steps() {
        let (one, two) = (image(1), image(2));
        let differing_rows: Vec<usize> = (0..H)
            .filter(|&y| one[y * W * 4..(y + 1) * W * 4] != two[y * W * 4..(y + 1) * W * 4])
            .collect();
        assert!(!differing_rows.is_empty());
        assert!(
            differing_rows.iter().all(|&y| y >= H * 3 / 4),
            "{differing_rows:?}"
        );
        let lit = |p: &[u8]| {
            (H * 3 / 4..H)
                .flat_map(|y| (0..W).map(move |x| (x, y)))
                .filter(|&(x, y)| pixel(p, x, y) != [0; 3])
                .count()
        };
        assert!(lit(&one) > 0 && lit(&two) > lit(&one));
    }

    #[test]
    fn row_padding_is_left_alone() {
        let pitch = W * 4 + 64;
        let mut pixels = vec![0xaa_u8; pitch * H];
        draw(&mut pixels, W, H, pitch, 3);
        for y in 0..H {
            assert!(
                pixels[y * pitch + W * 4..(y + 1) * pitch]
                    .iter()
                    .all(|&b| b == 0xaa),
                "row {y}"
            );
        }
    }
}
