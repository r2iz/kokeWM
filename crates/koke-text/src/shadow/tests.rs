// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m8-plan 3.1's table, koke-text): a dot's spread is a disc of its area, spread 0 and
//! radius 0 are the coverage's alpha, a blur keeps the alpha's sum within 1%, the blurs
//! against an exact Gaussian (recorded at radius 2, 8 and 32), the room and the size, a mask
//! past the bounds is not made, a color glyph casts its alpha, the key holds the subpixel
//! offset and the cut, the bounded spread is the full transform's bytes, and the work area is
//! bounded and reused.

use std::path::Path;

use koke_geom::Scale120;

use super::*;
use crate::cache::{RasterCache, RasterCacheLimits};
use crate::fonts::FontLibrary;
use crate::raster::{RasterKey, RasterPaint, RasterSpec};
use crate::shape::Typesetter;
use crate::style::{FontFamily, Overflow, TextStyle};
use crate::worker::WorkerLimits;

fn scale(wire: u32) -> Scale120 {
    Scale120::from_wire(wire).expect("a scale")
}

fn typesetter() -> Typesetter {
    Typesetter::load(
        &FontLibrary::from_dirs(
            [Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fonts")],
            "ja-JP",
        ),
        WorkerLimits::default().typesetter,
    )
}

fn title() -> TextStyle {
    TextStyle::new(FontFamily::SansSerif, 20.0, 400, Overflow::Ellipsis)
}

fn white(wire: u32) -> RasterSpec {
    RasterSpec {
        scale: scale(wire),
        paint: RasterPaint::Color([255; 4]),
        subpixel_x: 0,
    }
}

fn shadow(wire: u32, radius: f32, spread: f32) -> RasterSpec {
    RasterSpec {
        paint: RasterPaint::Shadow(ShadowSpec::new(radius, spread)),
        ..white(wire)
    }
}

/// Each pixel's alpha: a mask's only byte, the last of the glyphs' four.
fn alpha(raster: &TextRaster) -> Vec<u8> {
    let pixel = raster.row_bytes() / raster.size_px().0 as usize;
    raster
        .pixels()
        .chunks_exact(pixel)
        .map(|p| p[pixel - 1])
        .collect()
}

/// `values` (row-major, `size`) as a coverage: each pixel that value of alpha.
fn drawn(values: &[u8], size: (u32, u32)) -> impl FnOnce(&mut Coverage<'_>) + '_ {
    move |coverage| {
        for (i, &v) in values.iter().enumerate() {
            let (x, y) = (i as u32 % size.0, i as u32 / size.0);
            coverage.over(x, y, [v; 4]);
        }
    }
}

/// The mask of `values` (a coverage of `size`) by `spec` at `wire`, its alpha.
fn mask_of(values: &[u8], size: (u32, u32), spec: ShadowSpec, wire: u32) -> (TextRaster, Vec<u8>) {
    let mut work = ShadowWork::default();
    let raster = mask(&mut work, spec, scale(wire), size, 0, drawn(values, size)).expect("within");
    let a = alpha(&raster);
    (raster, a)
}

fn sum(values: &[u8]) -> f64 {
    values.iter().map(|&v| f64::from(v)).sum()
}

/// A title's coverage at `wire`, padded by `pad` (a plane as a mask starts from).
fn title_plane(wire: u32, pad: usize) -> (Vec<u8>, usize, usize) {
    let mut t = typesetter();
    let shape = t.shape("端末 — kokeWM: ~/git/kokeWM", &title(), 400.0);
    let raster = t.raster(shape.id, white(wire)).expect("cached");
    let (cw, ch) = raster.size_px();
    let (cw, ch) = (cw as usize, ch as usize);
    let (w, h) = (cw + 2 * pad, ch + 2 * pad);
    let mut plane = vec![0u8; w * h];
    for (i, a) in alpha(&raster).into_iter().enumerate() {
        plane[(i / cw + pad) * w + i % cw + pad] = a;
    }
    (plane, w, h)
}

/// m8-plan 3.1: a dot grown by r px is a disc: its alpha is a function of the distance alone,
/// opaque within r − ½ and none past r + ½, of an area about πr² (π(r² + 1/12) for the ramp
/// of one px at its edge) within 2%.
#[test]
fn a_dot_s_spread_is_a_disc_of_its_area() {
    for (wire, spread, r) in [
        (120, 8.0, 8.0),
        (120, 16.0, 16.0),
        (240, 4.0, 8.0),
        (180, 5.0, 7.5),
    ] {
        let spec = ShadowSpec::new(0.0, spread);
        let (raster, a) = mask_of(&[255], (1, 1), spec, wire);
        let (w, h) = raster.size_px();
        let pad = raster.pad_px() as i64;
        let mut by_distance = std::collections::HashMap::new();
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let v = a[(y * i64::from(w) + x) as usize];
                let d2 = (x - pad).pow(2) + (y - pad).pow(2);
                let d = (d2 as f64).sqrt();
                if d <= r - 0.5 {
                    assert_eq!(v, 255, "inside at {d} of r {r}");
                }
                if d >= r + 0.5 {
                    assert_eq!(v, 0, "outside at {d} of r {r}");
                }
                assert_eq!(*by_distance.entry(d2).or_insert(v), v, "a disc: at d² {d2}");
            }
        }
        let area = sum(&a) / 255.0;
        let disc = std::f64::consts::PI * (r * r + 1.0 / 12.0);
        assert!(
            (area / disc - 1.0).abs() < 0.02,
            "r {r} at {wire}: {area} against {disc}"
        );
    }
}

/// m8-plan 3.1: no spread and no radius is the coverage's alpha as the glyphs' raster has it,
/// in the room of one px, one byte a pixel.
#[test]
fn spread_and_radius_zero_are_the_coverage_s_alpha() {
    let mut t = typesetter();
    let shape = t.shape("端末 — kokeWM", &title(), 400.0);
    for wire in [120, 150, 180, 240] {
        for subpixel_x in [0, 3] {
            let text = t
                .raster(
                    shape.id,
                    RasterSpec {
                        subpixel_x,
                        ..white(wire)
                    },
                )
                .expect("cached");
            let spec = RasterSpec {
                subpixel_x,
                ..shadow(wire, 0.0, 0.0)
            };
            let mask = t.raster(shape.id, spec).expect("within");
            assert_eq!(mask.pad_px(), 1);
            let (w, h) = text.size_px();
            assert_eq!(mask.size_px(), (w + 2, h + 2));
            assert_eq!(mask.baseline_px(), text.baseline_px() + 1);
            let a = alpha(&mask);
            for y in 0..h + 2 {
                for x in 0..w + 2 {
                    let m = a[(y * (w + 2) + x) as usize];
                    let inside = (1..=w).contains(&x) && (1..=h).contains(&y);
                    let want = if inside {
                        text.pixels()[(((y - 1) * w + x - 1) * 4 + 3) as usize]
                    } else {
                        0
                    };
                    assert_eq!(m, want, "{wire} +{subpixel_x}/4 at {x},{y}");
                }
            }
            assert_eq!(mask.row_bytes(), w as usize + 2);
            assert_eq!(mask.bytes(), mask.row_bytes() * (h as usize + 2));
            assert_eq!(text.row_bytes(), w as usize * 4);
        }
    }
}

/// m8-plan 3.1: a blur keeps the alpha's sum within 1% (the room holds its reach), with the
/// sampled Gaussian below σ 3 px and the boxes above, and with a spread before it.
#[test]
fn a_blur_keeps_the_alpha_s_sum_within_one_percent() {
    let mut t = typesetter();
    let shape = t.shape("端末 — kokeWM", &title(), 400.0);
    for wire in [120, 240] {
        for (radius, spread) in [
            (1.0, 0.0),
            (2.0, 0.0),
            (8.0, 0.0),
            (8.0, 2.0),
            (32.0, 0.0),
            (64.0, 16.0),
        ] {
            let grown = t
                .raster(shape.id, shadow(wire, 0.0, spread))
                .expect("within");
            let blurred = t
                .raster(shape.id, shadow(wire, radius, spread))
                .expect("within");
            let (before, after) = (sum(&alpha(&grown)), sum(&alpha(&blurred)));
            assert!(
                (after / before - 1.0).abs() < 0.01,
                "r {radius} s {spread} at {wire}: {after} against {before}"
            );
        }
    }
}

/// A plane blurred by an exact Gaussian of σ (f64, `ceil(4σ)` taps a side, normalized; outside
/// is 0): the reference of the record below.
fn exact_gaussian(plane: &[u8], w: usize, h: usize, sigma: f64) -> Vec<f64> {
    let k = (4.0 * sigma).ceil() as i64;
    let taps: Vec<f64> = (-k..=k)
        .map(|d| (-((d * d) as f64) / (2.0 * sigma * sigma)).exp())
        .collect();
    let total: f64 = taps.iter().sum();
    let taps: Vec<f64> = taps.iter().map(|t| t / total).collect();
    let mut across = vec![0.0; w * h];
    for y in 0..h {
        for x in 0..w {
            across[y * w + x] = (-k..=k)
                .filter_map(|d| {
                    let sx = x as i64 + d;
                    (0..w as i64)
                        .contains(&sx)
                        .then(|| taps[(d + k) as usize] * f64::from(plane[y * w + sx as usize]))
                })
                .sum();
        }
    }
    let mut out = vec![0.0; w * h];
    for y in 0..h {
        for x in 0..w {
            out[y * w + x] = (-k..=k)
                .filter_map(|d| {
                    let sy = y as i64 + d;
                    (0..h as i64)
                        .contains(&sy)
                        .then(|| taps[(d + k) as usize] * across[sy as usize * w + x])
                })
                .sum();
        }
    }
    out
}

/// The largest and the mean difference of `got` from `exact`, in 8-bit codes.
fn differences(got: &[u8], exact: &[f64]) -> (f64, f64) {
    let d: Vec<f64> = got
        .iter()
        .zip(exact)
        .map(|(&g, &e)| (f64::from(g) - e).abs())
        .collect();
    (
        d.iter().copied().fold(0.0, f64::max),
        d.iter().sum::<f64>() / d.len() as f64,
    )
}

/// m8-plan 3.1 (recorded, J-8464): the three boxes and the sampled Gaussian against an exact
/// Gaussian at radius 2, 8 and 32 (scale 1) of a title's coverage. The product's mask
/// ([`mask`], which picks the Gaussian below σ 3 px and the boxes above) stays within 2 codes
/// of it at radius 2 and 8 (σ 0.67 and 2.67) and 8 at radius 32 (σ 10.67); the figures print
/// (`--nocapture`).
#[test]
fn the_blurs_against_an_exact_gaussian_are_recorded() {
    let (coverage, cw, ch) = title_plane(120, 0);
    let boxed = (cw as u32, ch as u32);
    for (radius, bound) in [(2.0, 2.0), (8.0, 2.0), (32.0, 8.0)] {
        let sigma = radius / 3.0;
        let pad = (radius as usize) + 1;
        let (plane, w, h) = title_plane(120, pad);
        let exact = exact_gaussian(&plane, w, h, sigma);
        let mut work = ShadowWork::default();
        sized(&mut work.plane, w * h, 0).copy_from_slice(&plane);
        blur_boxes(&mut work, w, h, sigma);
        let (box_max, box_mean) = differences(&work.plane, &exact);
        sized(&mut work.plane, w * h, 0).copy_from_slice(&plane);
        blur_gaussian(&mut work, w, h, sigma);
        let (gauss_max, gauss_mean) = differences(&work.plane, &exact);
        let spec = ShadowSpec::new(radius as f32, 0.0);
        let product = mask(
            &mut work,
            spec,
            scale(120),
            boxed,
            0,
            drawn(&coverage, boxed),
        )
        .expect("within");
        assert_eq!(product.pad_px() as usize, pad, "radius {radius}");
        assert_eq!(product.size_px(), (w as u32, h as u32), "radius {radius}");
        let (product_max, product_mean) = differences(&alpha(&product), &exact);
        eprintln!(
            "radius {radius} (σ {sigma:.2} px): three boxes {:?} max {box_max:.2} mean \
             {box_mean:.3}; sampled Gaussian max {gauss_max:.2} mean {gauss_mean:.3}; the \
             product's mask max {product_max:.2} mean {product_mean:.3} (codes)",
            boxes(sigma)
        );
        assert!(product_max <= bound, "radius {radius}: {product_max}");
    }
}

/// m8-plan 3.1: the room is `ceil((radius + spread) × s) + 1` physical px a side, the mask
/// the box and the room around it, its baseline the box's below the room; the spec keeps
/// 64ths of a px.
#[test]
fn the_room_and_the_size_follow_the_radius_the_spread_and_the_scale() {
    for (radius, spread, wire, pad) in [
        (0.0, 0.0, 120, 1),
        (8.0, 0.0, 120, 9),
        (8.0, 2.0, 120, 11),
        (8.0, 2.0, 180, 16),
        (8.0, 2.0, 240, 21),
        (64.0, 16.0, 240, 161),
        (0.5, 0.25, 150, 2),
    ] {
        assert_eq!(
            ShadowSpec::new(radius, spread).pad_px(scale(wire)),
            pad,
            "r {radius} s {spread} at {wire}"
        );
    }
    let mut t = typesetter();
    let shape = t.shape("kokeWM", &title(), 200.0);
    let text = t.raster(shape.id, white(180)).expect("cached");
    let mask = t.raster(shape.id, shadow(180, 8.0, 2.0)).expect("within");
    let (w, h) = text.size_px();
    assert_eq!(mask.pad_px(), 16);
    assert_eq!(mask.size_px(), (w + 32, h + 32));
    assert_eq!(mask.bytes(), ((w + 32) * (h + 32)) as usize);
    assert_eq!(mask.baseline_px(), text.baseline_px() + 16);
    assert_eq!(text.pad_px(), 0);
    assert_eq!(ShadowSpec::new(8.005, 2.0), ShadowSpec::new(8.0, 2.0));
    assert_eq!(
        ShadowSpec::new(8.0 + 1.0 / 64.0, 2.0).radius(),
        8.0 + 1.0 / 64.0
    );
    assert_eq!(ShadowSpec::new(f32::NAN, -3.0), ShadowSpec::new(0.0, 0.0));
}

/// m8-plan 3.1, J-8465: a mask past one raster's bounds (8192 a side, 4 M px) is not made, and
/// the run is not set narrower for it: its glyphs' raster is as it was. The bounds are of the
/// mask, its room included, and the work area is not touched for it.
#[test]
fn a_mask_past_the_bounds_is_not_made() {
    assert_eq!(mask_size((8000, 50), 96), Ok((8192, 242)));
    assert_eq!(
        mask_size((8000, 50), 97),
        Err(RasterError::PastBounds {
            width: 8194,
            height: 244
        })
    );
    assert_eq!(
        mask_size((4000, 1100), 2),
        Err(RasterError::PastBounds {
            width: 4004,
            height: 1104
        })
    );
    let mut work = ShadowWork::default();
    let past = mask(
        &mut work,
        ShadowSpec::new(64.0, 16.0),
        scale(240),
        (8100, 50),
        0,
        |_| panic!("no coverage is drawn past the bounds"),
    );
    assert_eq!(
        past,
        Err(RasterError::PastBounds {
            width: 8422,
            height: 372
        })
    );
    assert_eq!(work.bytes(), 0);

    let mut t = typesetter();
    let shape = t.shape(&"kokeWM ".repeat(80), &title(), 4096.0);
    let text = t.raster(shape.id, white(240)).expect("cached");
    let (w, h) = text.size_px();
    assert!(w > 8000, "{w}");
    assert_eq!(
        t.raster(shape.id, shadow(240, 64.0, 16.0)),
        Err(RasterError::PastBounds {
            width: w + 2 * 161,
            height: h + 2 * 161
        })
    );
    assert_eq!(t.raster(shape.id, white(240)).expect("cached"), text);
    assert_eq!(t.shadow_work_bytes(), 0);
}

/// m8-plan 3.1: a color glyph casts its alpha (its colors are not the shadow's).
#[test]
fn a_color_glyph_casts_its_alpha() {
    let mut t = typesetter();
    let shape = t.shape("🟥🟦", &title(), 200.0);
    let text = t.raster(shape.id, white(120)).expect("cached");
    let mask = t.raster(shape.id, shadow(120, 0.0, 0.0)).expect("within");
    let (w, h) = text.size_px();
    let a = alpha(&mask);
    let a = &a;
    let inner: Vec<u8> = (0..h)
        .flat_map(|y| (0..w).map(move |x| a[((y + 1) * (w + 2) + x + 1) as usize]))
        .collect();
    assert_eq!(inner, alpha(&text));
    let opaque = inner.iter().filter(|&&a| a == 255).count();
    assert!(opaque > 100, "the squares' alpha: {opaque} of {w}x{h}");
    assert!(
        text.pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] == 255 && p[0] != p[1]),
        "the text keeps its colors"
    );
}

/// The alpha's centroid across a raster, physical px.
fn centroid_x(raster: &TextRaster) -> f64 {
    let w = raster.size_px().0 as usize;
    let a = alpha(raster);
    let moment: f64 = a
        .iter()
        .enumerate()
        .map(|(i, &v)| (i % w) as f64 * f64::from(v))
        .sum();
    moment / sum(&a)
}

/// m8-plan 3.1 (J-8431): a mask's key is the shape (its text, style, room and font epoch),
/// the scale, the subpixel offset, the radius and the spread; never a color, an offset or a
/// blend (it has none). Another offset or a cut box is another mask; one key is one mask in
/// the cache, whatever shadows draw it.
#[test]
fn a_mask_s_key_holds_the_subpixel_offset_and_the_cut_not_a_color() {
    let mut t = typesetter();
    let whole = t.shape("kokeWM 端末", &title(), 400.0);
    let cut = t.shape("kokeWM 端末", &title(), 60.0);
    assert_ne!(whole.id, cut.id);
    let key = |shape, subpixel_x| RasterKey {
        shape,
        spec: RasterSpec {
            subpixel_x,
            ..shadow(120, 3.0, 0.0)
        },
    };
    let mut text = |subpixel_x| {
        let spec = RasterSpec {
            subpixel_x,
            ..white(120)
        };
        centroid_x(&t.raster(whole.id, spec).expect("cached"))
    };
    let text_shift = text(1) - text(0);
    let mut make = |k: RasterKey| t.raster(k.shape, k.spec).expect("within");
    let a = make(key(whole.id, 0));
    let quarter = make(key(whole.id, 1));
    let short = make(key(cut.id, 0));
    assert_ne!(key(whole.id, 0), key(whole.id, 1));
    assert_eq!(quarter.size_px().0, a.size_px().0 + 1);
    let shift = centroid_x(&quarter) - centroid_x(&a);
    assert!(text_shift > 0.1, "{text_shift}");
    assert!(
        (shift - text_shift).abs() < 0.05,
        "the glyphs' quarter px: {shift} against {text_shift}"
    );
    assert_ne!(key(whole.id, 0), key(cut.id, 0));
    assert!(short.size_px().0 < a.size_px().0);
    assert_eq!(make(key(whole.id, 0)), a, "the same key, the same mask");
    assert_ne!(
        key(whole.id, 0).spec,
        RasterSpec {
            paint: RasterPaint::Shadow(ShadowSpec::new(3.0, 1.0)),
            ..key(whole.id, 0).spec
        }
    );
    let mut cache = RasterCache::new(RasterCacheLimits::default());
    let held = cache.insert(key(whole.id, 0), a);
    assert!(std::sync::Arc::ptr_eq(
        &held,
        &cache.acquire(&key(whole.id, 0)).expect("held")
    ));
}

/// The full transform (Felzenszwalb–Huttenlocher, every pixel): the reference the bounded
/// one is held to.
fn grown_by_the_full_transform(plane: &[u8], w: usize, h: usize, spread: f64) -> Vec<u8> {
    fn line(f: &[f64], d: &mut [f64]) {
        let n = f.len();
        let mut v = vec![0usize; n];
        let mut z = vec![0.0f64; n + 1];
        z[0] = f64::NEG_INFINITY;
        z[1] = f64::INFINITY;
        let mut k = 0usize;
        for q in 1..n {
            let qf = q as f64;
            let fq = f[q] + qf * qf;
            let mut s;
            loop {
                let p = v[k];
                let pf = p as f64;
                s = (fq - (f[p] + pf * pf)) / (2.0 * (qf - pf));
                if s <= z[k] && k > 0 {
                    k -= 1;
                } else {
                    break;
                }
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f64::INFINITY;
        }
        k = 0;
        for (q, out) in d.iter_mut().enumerate() {
            let qf = q as f64;
            while z[k + 1] < qf {
                k += 1;
            }
            let pf = v[k] as f64;
            *out = (qf - pf) * (qf - pf) + f[v[k]];
        }
    }
    let mut grid: Vec<f64> = plane
        .iter()
        .map(|&c| if c >= 128 { 0.0 } else { 1e20 })
        .collect();
    let mut d = vec![0.0; w.max(h)];
    for x in 0..w {
        let column: Vec<f64> = (0..h).map(|y| grid[y * w + x]).collect();
        line(&column, &mut d[..h]);
        for y in 0..h {
            grid[y * w + x] = f64::from(d[y] as f32);
        }
    }
    let reach = spread + 0.5;
    let mut out = plane.to_vec();
    for y in 0..h {
        line(&grid[y * w..(y + 1) * w], &mut d[..w]);
        for (m, &d2) in out[y * w..(y + 1) * w].iter_mut().zip(&d[..w]) {
            if d2 < reach * reach {
                *m = (*m).max(grown(reach, d2));
            }
        }
    }
    out
}

fn grown_bounded(plane: &[u8], w: usize, h: usize, spread: f64) -> Vec<u8> {
    let mut work = ShadowWork::default();
    sized(&mut work.plane, w * h, 0).copy_from_slice(plane);
    grow(&mut work, w, h, spread);
    work.plane
}

/// m8-plan 3.1 (J-8462): the spread bounded to its reach is the full transform's bytes, for
/// a title's coverage at three scales and for planes of scattered coverage, at spreads from
/// under a px to 32 px.
#[test]
fn the_bounded_spread_is_the_full_transform_s_bytes() {
    for wire in [120, 180, 240] {
        let (plane, w, h) = title_plane(wire, 34);
        for spread in [0.4, 1.0, 2.0, 5.3, 16.0, 32.0] {
            assert!(
                grown_bounded(&plane, w, h, spread)
                    == grown_by_the_full_transform(&plane, w, h, spread),
                "a title at {wire}, spread {spread}"
            );
        }
    }
    let mut seed = 0x2545_f491_u32;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for (w, h, density) in [(61, 37, 3), (40, 90, 40), (128, 16, 1), (7, 7, 50)] {
        let plane: Vec<u8> = (0..w * h)
            .map(|_| {
                if next() % 100 < density {
                    (next() % 256) as u8
                } else {
                    0
                }
            })
            .collect();
        for spread in [0.6, 1.5, 3.0, 9.75, 24.0] {
            assert!(
                grown_bounded(&plane, w, h, spread)
                    == grown_by_the_full_transform(&plane, w, h, spread),
                "{w}x{h} at {density}%, spread {spread}"
            );
        }
    }
}

/// J-8466: making a mask holds 4 bytes a pixel of it and a row's lines; between masks the
/// work area keeps at most 1 MiB (it is reused: a mask of the same size takes the same
/// planes) and lets go of all past that; the most it holds within one raster's bounds is 16
/// MiB of planes and the widest row's lines.
#[test]
fn the_work_area_is_bounded_and_reused() {
    let spec = ShadowSpec::new(8.0, 2.0);
    let (plane, w, h) = title_plane(240, 0);
    let size = (w as u32, h as u32);
    let mut work = ShadowWork::default();
    let first = mask(&mut work, spec, scale(240), size, 0, drawn(&plane, size)).expect("within");
    let (mw, mh) = first.size_px();
    let (mw, mh) = (mw as usize, mh as usize);
    assert!(
        work.bytes() <= 4 * mw * mh + LINE_BYTES * (mw + 1) + 4 * 19,
        "{} for {mw}x{mh}",
        work.bytes()
    );
    assert!(work.bytes() >= 4 * mw * mh, "{}", work.bytes());
    work.settle();
    let kept = work.bytes();
    assert!(kept > 0 && kept <= KEEP_BYTES, "{kept}");
    let planes = work.plane.as_ptr();
    let again = mask(&mut work, spec, scale(240), size, 0, drawn(&plane, size)).expect("within");
    assert_eq!(again, first);
    assert_eq!(work.plane.as_ptr(), planes, "the same plane");
    work.settle();
    assert_eq!(work.bytes(), kept);

    let big = (2000u32, 200u32);
    let ink = vec![255u8; (big.0 * big.1) as usize];
    let large = mask(&mut work, spec, scale(120), big, 0, drawn(&ink, big)).expect("within");
    assert!(work.bytes() > KEEP_BYTES);
    let (lw, lh) = large.size_px();
    assert!(work.bytes() <= 4 * (lw * lh) as usize + LINE_BYTES * (lw as usize + 1) + 4 * 19);
    work.settle();
    assert_eq!(work.bytes(), 0, "let go past 1 MiB");

    const { assert!(MAX_WORK_BYTES >= 16 << 20) };
    const { assert!(MAX_WORK_BYTES < (16 << 20) + (256 << 10)) };
}
