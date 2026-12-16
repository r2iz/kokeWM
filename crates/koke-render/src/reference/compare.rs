// SPDX-License-Identifier: GPL-3.0-or-later
//! Comparing an image with the expected one.

use super::image::{Image8, Image10};

/// How far an image may be from the expected one.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Tolerance {
    /// Every channel is equal.
    Exact,
    /// Every channel is within ±1; at most this fraction of the pixels is off by one.
    PlusMinus1 {
        /// The largest fraction of pixels that are off by one.
        max_off_by_one_fraction: f32,
    },
    /// Planes and shapes: every channel within ±2; at most this fraction of the pixels off
    /// by two (where their edge coverage or filtering rounds the other way).
    PlusMinus2 {
        /// The largest fraction of pixels that are off by two.
        max_off_by_two_fraction: f32,
    },
    /// Filtered draws: the largest and the mean channel difference.
    Filtered {
        /// The largest channel difference.
        max: u8,
        /// The largest mean channel difference.
        mean: f32,
    },
}

impl Tolerance {
    /// The plan's tolerance where colors blend: every channel within ±1, and at most 0.5%
    /// of the pixels off by one.
    pub const BLENDED: Tolerance = Tolerance::PlusMinus1 {
        max_off_by_one_fraction: 0.005,
    };

    /// The plan's tolerance for bilinear draws: every channel within 2, and a mean channel
    /// difference of at most 0.25. Compare only the filtered region: the exact pixels
    /// around it would dilute the mean.
    pub const FILTERED: Tolerance = Tolerance::Filtered { max: 2, mean: 0.25 };

    /// The M4 plan's tolerance of planes and shapes (6.2): every channel of every pixel
    /// within ±2, and at most 0.1 % of the pixels off by two (J-842, J-843: the edges are
    /// not told apart from the inside).
    pub const EDGED: Tolerance = Tolerance::PlusMinus2 {
        max_off_by_two_fraction: 0.001,
    };
}

/// How an image differs from the expected one.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageDiff {
    /// Pixels with a channel difference beyond the tolerance's limit per channel.
    pub mismatched: usize,
    /// Pixels whose largest channel difference is exactly 1.
    pub off_by_one: usize,
    /// Pixels whose largest channel difference is exactly 2.
    pub off_by_two: usize,
    /// The largest channel difference.
    pub max: u8,
    /// The mean channel difference over all channels of all pixels.
    pub mean: f32,
    /// The first mismatched pixel (x, y).
    pub first: Option<(u32, u32)>,
}

/// Compares `actual` with `expected`, channel by channel (the ignored byte of X formats
/// included). Panics if their sizes or formats differ.
pub fn compare(expected: &Image8, actual: &Image8, tol: Tolerance) -> Result<(), ImageDiff> {
    assert_same_shape(expected, actual);
    let per_channel = match tol {
        Tolerance::Exact => 0,
        Tolerance::PlusMinus1 { .. } => 1,
        Tolerance::PlusMinus2 { .. } => 2,
        Tolerance::Filtered { max, .. } => max,
    };
    let mut diff = ImageDiff {
        mismatched: 0,
        off_by_one: 0,
        off_by_two: 0,
        max: 0,
        mean: 0.0,
        first: None,
    };
    let mut sum = 0u64;
    for y in 0..expected.height {
        for x in 0..expected.width {
            let differences = channel_differences(expected, actual, x, y);
            sum += differences.iter().map(|&d| u64::from(d)).sum::<u64>();
            let largest = differences.into_iter().max().unwrap_or(0);
            diff.max = diff.max.max(largest);
            if largest == 1 {
                diff.off_by_one += 1;
            }
            if largest == 2 {
                diff.off_by_two += 1;
            }
            if largest > per_channel {
                diff.mismatched += 1;
                diff.first.get_or_insert((x, y));
            }
        }
    }
    let pixels = expected.width as usize * expected.height as usize;
    let channels = pixels * 4;
    diff.mean = if channels == 0 {
        0.0
    } else {
        (sum as f64 / channels as f64) as f32
    };
    let within = diff.mismatched == 0
        && match tol {
            Tolerance::Exact => true,
            Tolerance::PlusMinus1 {
                max_off_by_one_fraction,
            } => {
                // The f32 fraction is the nearest to a decimal like 0.005 and may lie just
                // below it: allow its rounding error, so that exactly 0.5% passes.
                let limit = f64::from(max_off_by_one_fraction) * pixels as f64;
                diff.off_by_one as f64 <= limit * (1.0 + f64::from(f32::EPSILON))
            }
            Tolerance::PlusMinus2 {
                max_off_by_two_fraction,
            } => {
                let limit = f64::from(max_off_by_two_fraction) * pixels as f64;
                diff.off_by_two as f64 <= limit * (1.0 + f64::from(f32::EPSILON))
            }
            Tolerance::Filtered { mean, .. } => diff.mean <= mean,
        };
    if within { Ok(()) } else { Err(diff) }
}

/// An image of the channel differences, scaled by 32 and saturated so that off-by-one
/// pixels stay visible; alpha is 255. Panics if the sizes or formats differ.
pub fn diff_image(expected: &Image8, actual: &Image8) -> Image8 {
    assert_same_shape(expected, actual);
    Image8::from_fn(expected.width, expected.height, expected.format, |x, y| {
        let [r, g, b, _] =
            channel_differences(expected, actual, x, y).map(|d| d.saturating_mul(32));
        [r, g, b, 255]
    })
}

/// How a 10-bit image differs from the expected one ([`compare_10bit`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ImageDiff10 {
    /// Pixels with a color code further than the tolerance, or a different alpha code.
    pub mismatched: usize,
    /// The largest difference of a color code.
    pub max: u16,
    /// The first mismatched pixel.
    pub first: Option<Mismatch10>,
}

/// A pixel of a 10-bit image that differs from the expected one.
#[derive(Clone, Debug, PartialEq)]
pub struct Mismatch10 {
    /// Its position (x, y).
    pub at: (u32, u32),
    /// The expected codes: red, green, blue, alpha.
    pub expected: [u16; 4],
    /// The actual codes.
    pub actual: [u16; 4],
}

/// Compares the 10-bit `actual` with `expected`: every color code (red, green, blue) within
/// `max_color_difference`, and the 2-bit alpha codes (the ignored bits of X formats
/// included) equal. Panics if their sizes or formats differ.
pub fn compare_10bit(
    expected: &Image10,
    actual: &Image10,
    max_color_difference: u16,
) -> Result<(), ImageDiff10> {
    assert!(
        (expected.width, expected.height, expected.format)
            == (actual.width, actual.height, actual.format),
        "the images differ in size or format: expected {}x{} {:?}, actual {}x{} {:?}",
        expected.width,
        expected.height,
        expected.format,
        actual.width,
        actual.height,
        actual.format
    );
    let mut diff = ImageDiff10 {
        mismatched: 0,
        max: 0,
        first: None,
    };
    for y in 0..expected.height {
        for x in 0..expected.width {
            let (e, a) = (expected.rgba(x, y), actual.rgba(x, y));
            let largest = (0..3).map(|c| e[c].abs_diff(a[c])).max().unwrap_or(0);
            diff.max = diff.max.max(largest);
            if largest > max_color_difference || e[3] != a[3] {
                diff.mismatched += 1;
                diff.first.get_or_insert(Mismatch10 {
                    at: (x, y),
                    expected: e,
                    actual: a,
                });
            }
        }
    }
    if diff.mismatched == 0 {
        Ok(())
    } else {
        Err(diff)
    }
}

/// How far a 10-bit PQ image may be from the expected one where the GPU keeps the scene in
/// FP16 ([`compare_pq`]). The scene keeps BT.709 values, which a saturated BT.2020 color
/// leaves far from 0 in the channels BT.2020 has little of: their storage leaks light into
/// those channels (ADR-029 decision 12), which PQ shows as many codes near its black.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PqTolerance {
    /// The codes any color channel may be off by.
    pub codes: u16,
    /// The FP16 stores between the expected values and the encode: 1 for a draw into the
    /// scene, 2 through a window's layer.
    pub steps: f64,
    /// The largest fraction of the color channels past `codes` within the leak.
    pub max_leaked_fraction: f64,
}

/// How a PQ image matched the expected one ([`compare_pq`]).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PqMatch {
    /// The color channels past [`PqTolerance::codes`] within the FP16 scene's leak.
    pub leaked: usize,
    /// The color channels compared.
    pub channels: usize,
    /// The largest light of a leaked channel's difference as a share of its leak's bound.
    pub largest_share: f64,
}

/// How a PQ image differs from the expected one ([`compare_pq`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PqDiff {
    /// Pixels with a color channel past both the codes and the leak, or a different alpha
    /// code.
    pub mismatched: usize,
    /// The color channels past the codes within the leak.
    pub leaked: usize,
    /// The color channels compared.
    pub channels: usize,
    /// The first mismatched pixel.
    pub first: Option<Mismatch10>,
}

/// The light in cd/m² of a 10-bit PQ code.
fn pq_light(code: u16) -> f64 {
    koke_color::TransferFunction::Pq.decode(f64::from(code) / 1023.0)
        * koke_color::TransferFunction::PQ_PEAK.get()
}

/// Compares the 10-bit PQ `actual` with `expected`: every color code within `tol.codes`,
/// or its light within the FP16 scene's leak into it, and at most
/// `tol.max_leaked_fraction` of the channels on the leak; the 2-bit alpha codes equal.
/// Panics if their sizes or formats differ.
///
/// The leak into a channel is bounded by what `tol.steps` FP16 stores of the pixel's
/// linear BT.709 light bring into it through the matrix to BT.2020,
/// `steps·2.2·2^-10·Σ_j |M[c][j]|·|lin709_j|`, and a code of its light (the expected codes
/// are rounded): a store keeps 11 bits of a gamma 2.2 value and may round it to either
/// neighbor (Vulkan converts to FP16 by RTE or RTZ), which is within `2^-10` of it and
/// `2.2·2^-10` of its light. The expected codes give the light; [`compare_pq_lit`] takes it
/// from the scene where the codes clip it.
pub fn compare_pq(
    expected: &Image10,
    actual: &Image10,
    tol: PqTolerance,
) -> Result<PqMatch, PqDiff> {
    let to_bt709 = koke_color::rgb_to_rgb(
        &koke_color::Primaries::BT2020,
        &koke_color::Primaries::BT709,
    )
    .expect("BT.709 and BT.2020 share D65");
    compare_pq_lit(expected, actual, tol, |x, y| {
        let e = expected.rgba(x, y);
        to_bt709.apply([e[0], e[1], e[2]].map(pq_light))
    })
}

/// [`compare_pq`] with the leak of the expected pixel's linear BT.709 light `light(x, y)` in
/// cd/m² (the scene's, which may be far past what the PQ codes show: a value the encode
/// clips, or a BT.709 color whose BT.2020 channels nearly cancel).
pub fn compare_pq_lit(
    expected: &Image10,
    actual: &Image10,
    tol: PqTolerance,
    light: impl Fn(u32, u32) -> [f64; 3],
) -> Result<PqMatch, PqDiff> {
    assert_same_shape10(expected, actual);
    let to_bt2020 = koke_color::rgb_to_rgb(
        &koke_color::Primaries::BT709,
        &koke_color::Primaries::BT2020,
    )
    .expect("BT.709 and BT.2020 share D65")
    .0;
    let store = tol.steps * 2.2 / 1024.0;
    let mut largest_share = 0.0f64;
    let mut diff = PqDiff {
        mismatched: 0,
        leaked: 0,
        channels: 3 * (expected.width * expected.height) as usize,
        first: None,
    };
    for y in 0..expected.height {
        for x in 0..expected.width {
            let (e, a) = (expected.rgba(x, y), actual.rgba(x, y));
            let bt709 = light(x, y).map(f64::abs);
            let mut bad = e[3] != a[3];
            for c in 0..3 {
                if e[c].abs_diff(a[c]) <= tol.codes {
                    continue;
                }
                let spread: f64 = (0..3).map(|j| to_bt2020[c][j].abs() * bt709[j]).sum();
                let code = pq_light(e[c].saturating_add(1).min(1023)) - pq_light(e[c]);
                let bound = store * spread + code;
                let off = (pq_light(e[c]) - pq_light(a[c])).abs();
                if off <= bound {
                    diff.leaked += 1;
                    largest_share = largest_share.max(off / bound);
                } else {
                    bad = true;
                }
            }
            if bad {
                diff.mismatched += 1;
                diff.first.get_or_insert(Mismatch10 {
                    at: (x, y),
                    expected: e,
                    actual: a,
                });
            }
        }
    }
    if diff.mismatched == 0 && diff.leaked as f64 <= tol.max_leaked_fraction * diff.channels as f64
    {
        Ok(PqMatch {
            leaked: diff.leaked,
            channels: diff.channels,
            largest_share,
        })
    } else {
        Err(diff)
    }
}

/// How far a 10-bit image may be from the expected one where a filter rounds its edges
/// ([`compare_10bit_edged`]).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct EdgedTolerance10 {
    /// The codes any color channel may be off by.
    pub main: u16,
    /// The codes a color channel of an edge's pixel may be off by.
    pub edge: u16,
    /// The largest fraction of the pixels past `main`.
    pub edge_fraction: f64,
    /// How many codes a color channel of the expected image spans in a pixel's 3 x 3
    /// neighbourhood where that pixel is an edge's.
    pub edge_step: u16,
}

/// How a 10-bit image differs from the expected one ([`compare_10bit_edged`]).
#[derive(Clone, Debug, PartialEq)]
pub struct EdgedDiff10 {
    /// Pixels with a color code past what their place allows, or a different alpha code.
    pub mismatched: usize,
    /// The pixels past [`EdgedTolerance10::main`].
    pub past_main: usize,
    /// The pixels compared.
    pub pixels: usize,
    /// The first pixel past [`EdgedTolerance10::main`].
    pub first: Option<Mismatch10>,
}

/// How a 10-bit image matched the expected one ([`compare_10bit_edged`]).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct EdgedMatch10 {
    /// The pixels past [`EdgedTolerance10::main`].
    pub past_main: usize,
    /// The pixels compared.
    pub pixels: usize,
}

/// Compares the 10-bit `actual` with `expected`: every color code within `tol.main`, but at
/// most `tol.edge_fraction` of the pixels, which may be within `tol.edge` where they are an
/// edge's of the expected image (a color channel spans more than `tol.edge_step` codes in
/// their 3 x 3 neighbourhood, clamped to the image); the 2-bit alpha codes equal. Panics if
/// their sizes or formats differ.
pub fn compare_10bit_edged(
    expected: &Image10,
    actual: &Image10,
    tol: EdgedTolerance10,
) -> Result<EdgedMatch10, EdgedDiff10> {
    assert_same_shape10(expected, actual);
    let mut diff = EdgedDiff10 {
        mismatched: 0,
        past_main: 0,
        pixels: (expected.width * expected.height) as usize,
        first: None,
    };
    let is_edge = |x: u32, y: u32| {
        let near = |v: u32, len: u32| v.saturating_sub(1)..=(v + 1).min(len - 1);
        let mut lo = [u16::MAX; 3];
        let mut hi = [0u16; 3];
        for ny in near(y, expected.height) {
            for nx in near(x, expected.width) {
                let p = expected.rgba(nx, ny);
                for c in 0..3 {
                    lo[c] = lo[c].min(p[c]);
                    hi[c] = hi[c].max(p[c]);
                }
            }
        }
        (0..3).any(|c| hi[c] - lo[c] > tol.edge_step)
    };
    for y in 0..expected.height {
        for x in 0..expected.width {
            let (e, a) = (expected.rgba(x, y), actual.rgba(x, y));
            let off = (0..3).map(|c| e[c].abs_diff(a[c])).max().unwrap_or(0);
            if off <= tol.main && e[3] == a[3] {
                continue;
            }
            if e[3] == a[3] && off <= tol.edge && is_edge(x, y) {
                diff.past_main += 1;
            } else {
                diff.mismatched += 1;
            }
            diff.first.get_or_insert(Mismatch10 {
                at: (x, y),
                expected: e,
                actual: a,
            });
        }
    }
    if diff.mismatched == 0 && diff.past_main as f64 <= tol.edge_fraction * diff.pixels as f64 {
        Ok(EdgedMatch10 {
            past_main: diff.past_main,
            pixels: diff.pixels,
        })
    } else {
        Err(diff)
    }
}

fn assert_same_shape10(expected: &Image10, actual: &Image10) {
    assert!(
        (expected.width, expected.height, expected.format)
            == (actual.width, actual.height, actual.format),
        "the images differ in size or format: expected {}x{} {:?}, actual {}x{} {:?}",
        expected.width,
        expected.height,
        expected.format,
        actual.width,
        actual.height,
        actual.format
    );
}

fn assert_same_shape(expected: &Image8, actual: &Image8) {
    assert!(
        (expected.width, expected.height, expected.format)
            == (actual.width, actual.height, actual.format),
        "the images differ in size or format: expected {}x{} {:?}, actual {}x{} {:?}",
        expected.width,
        expected.height,
        expected.format,
        actual.width,
        actual.height,
        actual.format
    );
}

/// The absolute differences of red, green, blue and alpha at (x, y).
fn channel_differences(expected: &Image8, actual: &Image8, x: u32, y: u32) -> [u8; 4] {
    let (e, a) = (expected.rgba(x, y), actual.rgba(x, y));
    std::array::from_fn(|c| e[c].abs_diff(a[c]))
}

#[cfg(test)]
mod tests {
    use koke_gpu::Fourcc;

    use super::*;

    const PLUS_MINUS_1: Tolerance = Tolerance::PlusMinus1 {
        max_off_by_one_fraction: 0.25,
    };

    fn gray(v: u8) -> Image8 {
        Image8::from_fn(2, 2, Fourcc::ARGB8888, |_, _| [v, v, v, 255])
    }

    /// `base` with pixel (x, y) replaced by `rgba`.
    fn with_pixel(base: &Image8, x: u32, y: u32, rgba: [u8; 4]) -> Image8 {
        Image8::from_fn(base.width, base.height, base.format, |px, py| {
            if (px, py) == (x, y) {
                rgba
            } else {
                base.rgba(px, py)
            }
        })
    }

    #[test]
    fn equal_images_pass_every_tolerance() {
        for tol in [
            Tolerance::Exact,
            PLUS_MINUS_1,
            Tolerance::Filtered { max: 0, mean: 0.0 },
        ] {
            assert_eq!(compare(&gray(7), &gray(7), tol), Ok(()));
        }
    }

    #[test]
    fn exact_rejects_off_by_one() {
        let actual = with_pixel(&gray(100), 1, 0, [101, 100, 100, 255]);
        let diff = compare(&gray(100), &actual, Tolerance::Exact).unwrap_err();
        assert_eq!(
            (diff.mismatched, diff.max, diff.first),
            (1, 1, Some((1, 0)))
        );
        assert_eq!(diff.off_by_one, 1);
    }

    #[test]
    fn compare_accepts_off_by_one_rejects_two() {
        let one = with_pixel(&gray(100), 0, 1, [100, 99, 100, 255]);
        assert_eq!(compare(&gray(100), &one, PLUS_MINUS_1), Ok(()));
        let two = with_pixel(&gray(100), 0, 1, [100, 100, 102, 255]);
        let diff = compare(&gray(100), &two, PLUS_MINUS_1).unwrap_err();
        assert_eq!(
            (diff.mismatched, diff.max, diff.first),
            (1, 2, Some((0, 1)))
        );
    }

    #[test]
    fn off_by_one_fraction_tripwire() {
        let one = with_pixel(&gray(100), 0, 0, [101, 100, 100, 255]);
        assert_eq!(compare(&gray(100), &one, PLUS_MINUS_1), Ok(()));
        let two = with_pixel(&one, 1, 1, [100, 100, 100, 254]);
        let diff = compare(&gray(100), &two, PLUS_MINUS_1).unwrap_err();
        assert_eq!((diff.mismatched, diff.off_by_one), (0, 2));
    }

    #[test]
    fn blended_tolerance_allows_half_a_percent_off_by_one() {
        // 400 pixels: 2 may be off by one, 3 may not.
        let base = Image8::from_fn(20, 20, Fourcc::ARGB8888, |_, _| [100, 100, 100, 255]);
        let off = |n: u32| {
            Image8::from_fn(20, 20, Fourcc::ARGB8888, |x, y| {
                if y == 0 && x < n {
                    [101, 100, 100, 255]
                } else {
                    [100, 100, 100, 255]
                }
            })
        };
        assert_eq!(compare(&base, &off(2), Tolerance::BLENDED), Ok(()));
        let diff = compare(&base, &off(3), Tolerance::BLENDED).unwrap_err();
        assert_eq!((diff.mismatched, diff.off_by_one), (0, 3));
    }

    #[test]
    fn edged_tolerance_allows_a_tenth_of_a_percent_off_by_two() {
        // 2000 pixels: 2 may be off by two, 3 may not; any may be off by one; none by 3.
        let base = Image8::from_fn(50, 40, Fourcc::ARGB8888, |_, _| [100, 100, 100, 255]);
        let off = |n: u32, by: u8| {
            Image8::from_fn(50, 40, Fourcc::ARGB8888, |x, y| {
                if y == 0 && x < n {
                    [100 + by, 100, 100, 255]
                } else {
                    [101, 99, 100, 255]
                }
            })
        };
        assert_eq!(compare(&base, &off(2, 2), Tolerance::EDGED), Ok(()));
        let diff = compare(&base, &off(3, 2), Tolerance::EDGED).unwrap_err();
        assert_eq!((diff.mismatched, diff.off_by_two), (0, 3));
        let diff = compare(&base, &off(1, 3), Tolerance::EDGED).unwrap_err();
        assert_eq!((diff.mismatched, diff.max), (1, 3));
    }

    #[test]
    fn filtered_checks_max_and_mean() {
        let actual = with_pixel(&gray(100), 0, 0, [102, 102, 102, 255]);
        // 3 channels of 16 differ by 2: mean 0.375.
        let loose = Tolerance::Filtered { max: 2, mean: 0.4 };
        assert_eq!(compare(&gray(100), &actual, loose), Ok(()));
        let tight_mean = Tolerance::Filtered { max: 2, mean: 0.25 };
        let diff = compare(&gray(100), &actual, tight_mean).unwrap_err();
        assert_eq!((diff.mismatched, diff.mean), (0, 0.375));
        let tight_max = Tolerance::Filtered { max: 1, mean: 0.4 };
        assert_eq!(
            compare(&gray(100), &actual, tight_max)
                .unwrap_err()
                .mismatched,
            1
        );
    }

    /// The plan's tolerance for bilinear draws: every channel within 2, mean at most 0.25.
    #[test]
    fn filtered_tolerance_allows_two_and_a_quarter_mean() {
        // 2x2 pixels, 16 channels: 2 of them off by 2 is a mean of 0.25.
        let two = with_pixel(&gray(100), 0, 0, [102, 98, 100, 255]);
        assert_eq!(compare(&gray(100), &two, Tolerance::FILTERED), Ok(()));
        let three = with_pixel(&gray(100), 0, 0, [103, 100, 100, 255]);
        let diff = compare(&gray(100), &three, Tolerance::FILTERED).unwrap_err();
        assert_eq!((diff.mismatched, diff.max), (1, 3));
        let above_mean = with_pixel(&two, 1, 1, [101, 100, 100, 255]);
        let diff = compare(&gray(100), &above_mean, Tolerance::FILTERED).unwrap_err();
        assert_eq!((diff.mismatched, diff.mean), (0, 0.3125));
    }

    #[test]
    fn compare_honors_strides() {
        let mut padded = gray(9);
        padded.bytes = padded
            .bytes
            .chunks(8)
            .flat_map(|row| row.iter().copied().chain([1, 2, 3, 4]))
            .collect();
        padded.stride = 12;
        assert_eq!(compare(&gray(9), &padded, Tolerance::Exact), Ok(()));
    }

    #[test]
    #[should_panic(expected = "differ")]
    fn different_sizes_panic() {
        let small = Image8::from_fn(1, 1, Fourcc::ARGB8888, |_, _| [0; 4]);
        let _ = compare(&gray(0), &small, Tolerance::Exact);
    }

    fn gray10(v: u16) -> Image10 {
        Image10::from_fn(3, 2, Fourcc::XRGB2101010, |_, _| [v, v, v, 3])
    }

    fn with_pixel10(base: &Image10, x: u32, y: u32, rgba: [u16; 4]) -> Image10 {
        Image10::from_fn(base.width, base.height, base.format, |px, py| {
            if (px, py) == (x, y) {
                rgba
            } else {
                base.rgba(px, py)
            }
        })
    }

    #[test]
    fn compare_10bit_allows_the_color_tolerance_and_nothing_more() {
        let base = gray10(594);
        assert_eq!(compare_10bit(&base, &base, 0), Ok(()));
        let one = with_pixel10(&base, 2, 1, [595, 593, 594, 3]);
        assert_eq!(compare_10bit(&base, &one, 1), Ok(()));
        let diff = compare_10bit(&base, &one, 0).unwrap_err();
        assert_eq!(
            diff,
            ImageDiff10 {
                mismatched: 1,
                max: 1,
                first: Some(Mismatch10 {
                    at: (2, 1),
                    expected: [594, 594, 594, 3],
                    actual: [595, 593, 594, 3],
                }),
            }
        );
        let far = with_pixel10(&one, 0, 1, [594, 594, 1, 3]);
        let diff = compare_10bit(&base, &far, 1).unwrap_err();
        assert_eq!((diff.mismatched, diff.max), (1, 593));
        assert_eq!(diff.first.map(|f| f.at), Some((0, 1)));
    }

    #[test]
    fn compare_10bit_requires_equal_alpha() {
        let base = gray10(7);
        let alpha = with_pixel10(&base, 1, 0, [7, 7, 7, 2]);
        let diff = compare_10bit(&base, &alpha, 1023).unwrap_err();
        assert_eq!((diff.mismatched, diff.max), (1, 0));
    }

    #[test]
    #[should_panic(expected = "differ")]
    fn compare_10bit_panics_on_different_formats() {
        let other = Image10::from_fn(3, 2, Fourcc::XBGR2101010, |_, _| [0, 0, 0, 3]);
        let _ = compare_10bit(&gray10(0), &other, 1);
    }

    const DIRECT: PqTolerance = PqTolerance {
        codes: 2,
        steps: 1.0,
        max_leaked_fraction: 1.0,
    };

    /// The 10-bit PQ code of `nits` cd/m².
    fn pq_code(nits: f64) -> u16 {
        let e = koke_color::TransferFunction::Pq
            .encode(nits / koke_color::TransferFunction::PQ_PEAK.get());
        (e * 1023.0).round() as u16
    }

    fn pixel10(rgba: [u16; 4]) -> Image10 {
        Image10::from_fn(1, 1, Fourcc::XRGB2101010, |_, _| rgba)
    }

    /// CP-M5b-3 J1-1: the FP16 scene's leak into a channel is bounded by that channel's own
    /// share of the pixel's light, not by its brightest channel's: 10 cd/m² of blue next to
    /// 10000 cd/m² of red (about 300 codes over black) is no leak, though one FP16 step of the
    /// red is 10.7 cd/m².
    #[test]
    fn a_pq_leak_is_bounded_by_each_channels_share() {
        let red = pixel10([1023, 0, 0, 3]);
        let blue = pixel10([1023, 0, pq_code(10.0), 3]);
        let diff = compare_pq(&red, &blue, DIRECT).unwrap_err();
        assert_eq!(diff.mismatched, 1);
        assert_eq!(compare_pq(&red, &red, DIRECT).map(|m| m.leaked), Ok(0));
    }

    /// The FP16 neighbors of `v`: the two halves around it (both `v` if it is one).
    fn half_neighbors(v: f64) -> [f64; 2] {
        let exponent = v.abs().log2().floor().max(-14.0);
        let step = 2f64.powf(exponent - 10.0);
        let below = (v / step).floor() * step;
        [below, if below == v { v } else { below + step }]
    }

    /// CP-M5b-3 J1-1: what the FP16 scene does to a saturated BT.2020 color passes: D1's
    /// patch's mixed ramp at x = 2 (8-bit (2, 253, 6) read as PQ on BT.2020), whose BT.709
    /// values stored to either FP16 neighbor leak past two codes into the channels BT.2020
    /// has little of.
    #[test]
    fn the_fp16_scenes_leak_of_a_saturated_color_passes() {
        use koke_color::{
            AlphaMode, BufferFormat, DisplayLuminance, ImageDescription, NamedPrimaries, Nits,
            OutputColor, ParametricParams, PrimariesParam, Representation, SurfaceColorState,
            SurfaceDecode, Tf,
        };
        let nits = |v| Nits::new(v).expect("a luminance");
        let description = ImageDescription::parametric(ParametricParams {
            tf: Some(Tf::St2084Pq),
            primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
            ..Default::default()
        })
        .expect("a description");
        let decode = SurfaceDecode::from_state(&SurfaceColorState {
            description: Some(description),
            representation: Representation {
                alpha: AlphaMode::PremultipliedElectrical,
                ..Default::default()
            },
            format: BufferFormat::Unorm8Rgb,
        })
        .expect("a decode");
        let plan = OutputColor::Hdr10 {
            reference_white: nits(203.0),
            display: DisplayLuminance {
                peak: nits(1000.0),
                max_frame_average: nits(400.0),
                min: nits(0.005),
            },
        }
        .encode_plan();
        let codes = |rgb: [f64; 3]| {
            let [r, g, b] = plan.apply(rgb).map(|v| (v * 1023.0).round() as u16);
            pixel10([r, g, b, 3])
        };
        let [r, g, b, _] = decode.apply([2.0, 253.0, 6.0, 255.0].map(|v| v / 255.0));
        let expected = codes([r, g, b]);
        let [nr, ng, nb] = [r, g, b].map(half_neighbors);
        let mut past_two = 0;
        for stored in (0..8).map(|i| [nr[i & 1], ng[(i >> 1) & 1], nb[i >> 2]]) {
            let actual = codes(stored);
            let leak = compare_pq(&expected, &actual, DIRECT)
                .unwrap_or_else(|e| panic!("{stored:?}: {e:?}"));
            past_two += leak.leaked;
        }
        assert!(past_two > 0, "the case leaks past two codes");
        let capped = PqTolerance {
            max_leaked_fraction: 0.0,
            ..DIRECT
        };
        let leaking = (0..8)
            .map(|i| codes([nr[i & 1], ng[(i >> 1) & 1], nb[i >> 2]]))
            .find(|actual| compare_pq(&expected, actual, DIRECT).is_ok_and(|m| m.leaked > 0))
            .expect("a store that leaks");
        let diff = compare_pq(&expected, &leaking, capped).unwrap_err();
        assert_eq!(
            diff.mismatched, 0,
            "no channel past the leak, only too many on it"
        );
    }

    /// CP-M5b-3 J2-1: the edge's codes are an edge's only: a few pixels past `main` in a flat
    /// part of the picture fail, though they are fewer than `edge_fraction`; at the edges of
    /// the expected picture (a 3 x 3 neighbourhood that spans more than `edge_step` codes) they
    /// pass.
    #[test]
    fn edge_codes_are_allowed_at_the_expected_pictures_edges_only() {
        let tol = EdgedTolerance10 {
            main: 2,
            edge: 4,
            edge_fraction: 0.02,
            edge_step: 256,
        };
        // A flat 400 left half and a 900 right half: the edge is columns 15 and 16.
        let expected = Image10::from_fn(32, 16, Fourcc::XRGB2101010, |x, _| {
            let v = if x < 16 { 400 } else { 900 };
            [v, v, v, 3]
        });
        let off_by_four = |at: &[(u32, u32)]| {
            Image10::from_fn(32, 16, Fourcc::XRGB2101010, |x, y| {
                let [r, g, b, a] = expected.rgba(x, y);
                if at.contains(&(x, y)) {
                    [r + 4, g, b, a]
                } else {
                    [r, g, b, a]
                }
            })
        };
        let flat = off_by_four(&[(4, 3), (8, 9)]);
        let diff = compare_10bit_edged(&expected, &flat, tol).unwrap_err();
        assert_eq!(diff.mismatched, 2);
        let edges = off_by_four(&[(15, 3), (16, 9)]);
        assert_eq!(
            compare_10bit_edged(&expected, &edges, tol).map(|m| m.past_main),
            Ok(2)
        );
        let too_many: Vec<(u32, u32)> = (0..16).map(|y| (15, y)).collect();
        assert!(compare_10bit_edged(&expected, &off_by_four(&too_many), tol).is_err());
    }

    #[test]
    fn diff_image_scales_differences() {
        let actual = with_pixel(&gray(100), 1, 1, [101, 110, 90, 0]);
        let diff = diff_image(&gray(100), &actual);
        assert_eq!(diff.rgba(1, 1), [32, 255, 255, 255]);
        assert_eq!(diff.rgba(0, 0), [0, 0, 0, 255]);
    }
}
