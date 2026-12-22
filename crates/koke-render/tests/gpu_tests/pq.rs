// SPDX-License-Identifier: GPL-3.0-or-later
//! The encode into 10-bit targets (M1b G2): PQ within one code of koke-color's
//! `EncodePlan::apply` (plan 6.2), SDR into 10 bits, and the comparison strip's round trip.
//!
//! The expected codes are those of the values the FP16 scene stores, not of the f64 ideal:
//! the stimuli are rounded to FP16 first (`support::fp16`). How far storage moves each stimulus
//! from its ideal codes is recorded in the test's artifact directory: C2 found that BT.2020
//! primaries stored in the BT.709 FP16 scene leave 0.1–0.4 cd/m² in their zero channels,
//! which PQ shows as many codes.

use std::fmt::Write as _;

use koke_color::blend_models::{LinearLight, PeakRelative};
use koke_color::{BlendModel, BlendSpace, EncodePlan, Nits, Primaries, TransferFunction};
use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice};
use koke_gpu::{Fourcc, Modifier};
use koke_render::ops::{DrawOp, Premultiplied};
use koke_render::reference::{Image10, RefFrame};
use koke_render::{Backdrops, EncodeDamage, Renderer};

use super::support::{check10, fp16_color, target_image10};
use super::{
    FrameFixture, assert_matches, device_modifiers, frame_size, full, hdr10, import_target, rect,
    sdr, wait,
};

/// The SDR white of [`hdr10`].
const REFERENCE_WHITE: f64 = 203.0;

fn nits(v: f64) -> Nits {
    Nits::new(v).expect("a luminance")
}

/// Display light in linear BT.709 cd/m² as blend-space values.
fn bt709_light(rgb: [f64; 3]) -> [f64; 3] {
    BlendSpace::from_display_nits(rgb, nits(REFERENCE_WHITE))
}

/// Display light in linear BT.2020 cd/m² as blend-space values.
fn bt2020_light(rgb: [f64; 3]) -> [f64; 3] {
    let to_bt709 = koke_color::rgb_to_rgb(&Primaries::BT2020, &Primaries::BT709).expect("a matrix");
    bt709_light(to_bt709.apply(rgb))
}

/// The plan's PQ stimuli as blend-space values (the f64 ideal), by name: luminance steps,
/// BT.2020 and BT.709 primaries, white and black (C1's goldens), negatives, values above 1,
/// NaN and infinities.
fn stimuli() -> Vec<(String, [f64; 3])> {
    let mut s = Vec::new();
    for l in [
        0.005, 0.1, 0.5, 1.0, 5.0, 10.0, 50.0, 100.0, 203.0, 400.0, 1000.0, 2000.0, 4000.0, 10000.0,
    ] {
        s.push((format!("gray {l} cd/m²"), bt709_light([l; 3])));
    }
    for l in [100.0, 1000.0, 4000.0] {
        for (name, rgb) in [
            ("red", [l, 0.0, 0.0]),
            ("green", [0.0, l, 0.0]),
            ("blue", [0.0, 0.0, l]),
        ] {
            s.push((format!("BT.2020 {name} {l} cd/m²"), bt2020_light(rgb)));
        }
    }
    let named: [(&str, [f64; 3]); 16] = [
        ("white", [1.0; 3]),
        ("black", [0.0; 3]),
        ("BT.709 red", [1.0, 0.0, 0.0]),
        ("BT.709 green", [0.0, 1.0, 0.0]),
        ("BT.709 blue", [0.0, 0.0, 1.0]),
        ("negative", [-0.5, 0.25, -2.0]),
        ("negative max", [-65504.0, 1.0, 0.5]),
        ("negative small", [-1.0e-3, 0.0, 0.0]),
        ("above 1", [1.5, 3.0, 5.88]),
        ("FP16 max", [65504.0, 2.0, 1.0]),
        ("above 10000 cd/m²", [8.0; 3]),
        ("overflow to infinity", [1.0e6, 0.5, 0.0]),
        ("NaN", [f64::NAN, 0.5, 1.0]),
        ("infinities", [f64::INFINITY, f64::NEG_INFINITY, 0.25]),
        ("all NaN", [f64::NAN; 3]),
        ("negative infinity", [f64::NEG_INFINITY, 1.0, 1.0]),
    ];
    s.extend(named.map(|(n, v)| (n.to_owned(), v)));
    s
}

/// Pixels whose alpha the encode scrubs of NaN and clamps, by name (X formats get alpha 1
/// instead): 0.25 and 0.75 (the alpha codes 1 and 2, away from a rounding tie), NaN, -1 and
/// 2. Their color is exact in FP16.
fn alpha_stimuli() -> [(&'static str, Premultiplied); 5] {
    let rgb = |a| Premultiplied([1.0, 0.5, 0.25, a]);
    [
        ("alpha 0.25", rgb(0.25)),
        ("alpha 0.75", rgb(0.75)),
        ("alpha NaN", rgb(f32::NAN)),
        ("alpha -1", rgb(-1.0)),
        ("alpha 2", rgb(2.0)),
    ]
}

/// The 10-bit codes of `plan` for blend-space `rgb`.
fn codes(plan: &EncodePlan, rgb: [f64; 3]) -> [u16; 3] {
    plan.apply(rgb).map(|v| (v * 1023.0).round() as u16)
}

/// The values the scene stores for `rgb`.
fn stored(rgb: [f64; 3]) -> [f64; 3] {
    fp16_color(rgb).0.map(f64::from)[..3]
        .try_into()
        .expect("three channels")
}

/// Writes each of `colors` into a pixel of a `w`-wide grid over opaque black.
fn grid<T>(w: u32, colors: &[Premultiplied]) -> Vec<DrawOp<T>> {
    let h = colors.len().div_ceil(w as usize) as i32;
    let mut ops = vec![DrawOp::Clear {
        color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
        at: vec![full(w as i32, h)],
    }];
    for (i, &color) in colors.iter().enumerate() {
        let (x, y) = ((i as u32 % w) as i32, (i as u32 / w) as i32);
        ops.push(DrawOp::Clear {
            color,
            at: vec![rect(x, y, x + 1, y + 1)],
        });
    }
    ops
}

/// Each of `values` as an opaque color that the scene stores exactly.
fn opaque(values: &[[f64; 3]]) -> Vec<Premultiplied> {
    values.iter().map(|&v| fp16_color(v)).collect()
}

/// Encodes `ops` on a `w`x`h` scene with `plan` into a new buffer of `format` and
/// `modifier`, and reads it back.
fn encode_10bit(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    (w, h): (u32, u32),
    (format, modifier): (Fourcc, Modifier),
    plan: &EncodePlan,
    ops: Vec<DrawOp<koke_render::Texture>>,
) -> Image10 {
    let buffer = env
        .buffers()
        .allocate_with_fallback(w, h, format, modifier, GbmUsage::Rendering);
    let target = import_target(renderer, &buffer);
    let mut scene = renderer
        .create_scene(frame_size(w as i32, h as i32))
        .expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    for op in ops {
        frame.record(op);
    }
    wait(&frame.finish(EncodeDamage::Full, plan).expect("the frame"));
    target_image10(second, &buffer)
}

/// The CPU reference of `ops` on a `w`x`h` scene encoded with `plan` into `format`.
fn reference10(
    (w, h): (u32, u32),
    format: Fourcc,
    plan: &EncodePlan,
    ops: Vec<DrawOp<koke_render::reference::RefTexture>>,
) -> Image10 {
    let mut r = RefFrame::new(w, h, format);
    for op in ops {
        r.record(op);
    }
    r.finish_10bit(plan, &EncodeDamage::Full, None)
}

/// The 10-bit formats on the default render modifier, and XR30 on every device modifier.
fn ten_bit_targets(device: &koke_gpu::GpuDevice) -> Vec<(String, Fourcc, Modifier)> {
    let mut targets: Vec<_> = device_modifiers(device, Fourcc::XRGB2101010)
        .into_iter()
        .map(|(name, m)| (format!("XRGB2101010/{name}"), Fourcc::XRGB2101010, m))
        .collect();
    for format in [
        Fourcc::XBGR2101010,
        Fourcc::ARGB2101010,
        Fourcc::ABGR2101010,
    ] {
        let modifier = koke_gpu::testing::render_modifier(device, format);
        targets.push((format!("{format:?}/default"), format, modifier));
    }
    targets
}

/// The stimuli encoded with PQ on the GPU, in every 10-bit format: every color code within
/// one of `EncodePlan::apply` of the stored values (C1's golden: white is code 594), and
/// the alpha of [`alpha_stimuli`] as the reference encodes it. How far FP16 storage moves
/// each stimulus is written to `fp16-storage.txt`; a neutral one moves by at most one code.
#[test]
fn pq_encode_matches_the_encode_plan_within_one_code() {
    let env = GpuTestEnv::new("pq_encode_matches_the_encode_plan_within_one_code");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let plan = hdr10();
    let stimuli = stimuli();
    let values: Vec<[f64; 3]> = stimuli.iter().map(|(_, v)| *v).collect();
    let mut colors = opaque(&values);
    colors.extend(alpha_stimuli().map(|(_, c)| c));
    let names: Vec<String> = stimuli
        .iter()
        .map(|(n, _)| n.clone())
        .chain(alpha_stimuli().map(|(n, _)| n.to_owned()))
        .collect();
    const W: u32 = 8;
    let size = (W, colors.len().div_ceil(W as usize) as u32);
    let name_at = |x: u32, y: u32| {
        names
            .get((y * W + x) as usize)
            .map_or("background".to_owned(), String::clone)
    };

    let mut record = String::from(
        "stimulus: codes of the f64 ideal -> codes of the FP16-stored value (largest change)\n",
    );
    for (name, ideal) in &stimuli {
        let (ideal_codes, stored_codes) = (codes(&plan, *ideal), codes(&plan, stored(*ideal)));
        let moved = (0..3)
            .map(|c| ideal_codes[c].abs_diff(stored_codes[c]))
            .max()
            .unwrap_or(0);
        let _ = writeln!(
            record,
            "{name}: {ideal_codes:?} -> {stored_codes:?} ({moved})"
        );
        if name.starts_with("gray") || name == "white" || name == "black" {
            assert!(
                moved <= 1,
                "{name}: FP16 storage moves a neutral by {moved}"
            );
        }
    }
    let path = env.artifact_dir().join("fp16-storage.txt");
    std::fs::write(&path, &record)
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
    println!("{record}");

    let mut failures = Vec::new();
    for (case, format, modifier) in ten_bit_targets(env.device()) {
        let actual = encode_10bit(
            &env,
            &second,
            &mut renderer,
            size,
            (format, modifier),
            &plan,
            grid(W, &colors),
        );
        let expected = reference10(size, format, &plan, grid(W, &colors));
        let white = stimuli
            .iter()
            .position(|(n, _)| n == "white")
            .expect("white") as u32;
        assert_eq!(
            expected.rgba(white % W, white / W)[..3],
            [594; 3],
            "C1's golden"
        );
        failures.extend(check10(&env, &case, &expected, &actual, name_at).err());
    }
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}

/// 2048 values swept over the blend space, PQ-encoded on the GPU: gray from 0 to 6, colors
/// with negative and large channels, saturated BT.2020 mixes, and pseudo-random values in
/// [-1, 6]. Every code within one of `EncodePlan::apply` of the stored values.
#[test]
fn pq_encode_sweep_within_one_code() {
    let env = GpuTestEnv::new("pq_encode_sweep_within_one_code");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let plan = hdr10();
    let mut values = Vec::with_capacity(2048);
    for k in 0..512 {
        let v = f64::from(k) / 511.0 * 6.0;
        values.push([v; 3]);
    }
    for k in 0..512 {
        let t = f64::from(k) / 511.0 * 2.5 - 0.5;
        values.push([t, 1.0 - t, t * t * 2.0]);
    }
    for k in 0..512 {
        let (l, mix) = (10.0 + f64::from(k % 64) * 60.0, f64::from(k / 64) / 16.0);
        let light = match k % 3 {
            0 => [l, l * mix, 0.0],
            1 => [l * mix, l, 0.0],
            _ => [0.0, l * mix, l],
        };
        values.push(bt2020_light(light));
    }
    let mut seed = 0x2545_f491_u32;
    for _ in 0..512 {
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(seed >> 8) / f64::from(1u32 << 24) * 7.0 - 1.0
        };
        values.push([next(), next(), next()]);
    }
    const W: u32 = 64;
    let size = (W, 32);
    let modifier = koke_gpu::testing::render_modifier(env.device(), Fourcc::XRGB2101010);
    let actual = encode_10bit(
        &env,
        &second,
        &mut renderer,
        size,
        (Fourcc::XRGB2101010, modifier),
        &plan,
        grid(W, &opaque(&values)),
    );
    let expected = reference10(size, Fourcc::XRGB2101010, &plan, grid(W, &opaque(&values)));
    let value_at = |x: u32, y: u32| format!("{:?}", stored(values[(y * W + x) as usize]));
    check10(&env, "sweep", &expected, &actual, value_at).unwrap_or_else(|e| panic!("{e}"));
    drop((renderer, second));
    env.finish();
}

/// The SDR plan into XR30 and XB30: [`super::frame_ops`]' scene within one 10-bit code of
/// the reference (M1a's encode at 10 bits).
#[test]
fn sdr_encode_into_10_bit_targets_matches_the_reference() {
    let env = GpuTestEnv::new("sdr_encode_into_10_bit_targets_matches_the_reference");
    let second = env.second_device();
    let mut fx = FrameFixture::new(&env, &second);
    let mut failures = Vec::new();
    for format in [Fourcc::XRGB2101010, Fourcc::XBGR2101010] {
        let buffer =
            env.buffers()
                .allocate_default(env.device(), 64, 64, format, GbmUsage::Rendering);
        let target = import_target(&fx.renderer, &buffer);
        let mut scene = fx
            .renderer
            .create_scene(frame_size(64, 64))
            .expect("a scene");
        let ops = fx.ops();
        let mut frame = fx.frame(&mut scene, &target);
        for op in ops {
            frame.record(op);
        }
        wait(&frame.finish(EncodeDamage::Full, &sdr()).expect("the frame"));
        let actual = target_image10(&second, &buffer);
        let mut reference = RefFrame::new(64, 64, format);
        for op in fx.ref_ops() {
            reference.record(op);
        }
        let expected = reference.finish_10bit(&sdr(), &EncodeDamage::Full, None);
        let case = format!("{format:?}");
        failures.extend(check10(&env, &case, &expected, &actual, |_, _| String::new()).err());
    }
    assert_matches(failures);
    drop((fx, second));
    env.finish();
}

/// The target PQ codes of the comparison strip's other columns (plan 4.5): a neutral SDR
/// white over BT.2020 red and green highlights of 1000 cd/m² (below the monitor's peak) at
/// α = 0.25, 0.5 and 0.75, composited by KWin's model and in linear light; neutral and
/// SDR-range colors; and last, the bare highlights ([`HIGHLIGHTS`]).
fn strip_targets() -> Vec<(String, [u16; 3])> {
    let peak = PeakRelative::new(&Primaries::BT2020, nits(1000.0)).expect("a model");
    let models: [(&str, &dyn BlendModel); 2] = [("KWin", &peak), ("linear", &LinearLight)];
    let pq_code = |light: f64| {
        (TransferFunction::Pq.encode(light / TransferFunction::PQ_PEAK.get()) * 1023.0).round()
            as u16
    };
    let white = [REFERENCE_WHITE; 3];
    let mut targets = Vec::new();
    for (model, m) in models {
        for (name, highlight) in [("red", [1000.0, 0.0, 0.0]), ("green", [0.0, 1000.0, 0.0])] {
            for alpha in [0.25, 0.5, 0.75] {
                let light = m.composite(highlight, white, alpha);
                targets.push((
                    format!("{model} white over {name} at {alpha}"),
                    light.map(pq_code),
                ));
            }
        }
    }
    for code in [64, 200, 400, 520, 594, 700, 850, 1000] {
        targets.push((format!("gray {code}"), [code; 3]));
    }
    for rgb in [[520, 400, 300], [300, 594, 450], [450, 380, 594]] {
        targets.push((format!("color {rgb:?}"), rgb));
    }
    for (name, highlight) in [("red", [1000.0, 0.0, 0.0]), ("green", [0.0, 1000.0, 0.0])] {
        targets.push((format!("highlight {name}"), highlight.map(pq_code)));
    }
    targets
}

/// The bare BT.2020 highlights at the end of [`strip_targets`]: FP16 storage leaves light in
/// their zero channels (C2), so only their storage is recorded.
const HIGHLIGHTS: usize = 2;

/// The comparison strip's round trip (plan G2): each target code → `EncodePlan::invert` →
/// an opaque solid → FP16 → the GPU's PQ encode. The GPU is within one code of the stored
/// values' codes, and every target but the bare highlights comes back within one code of
/// itself. How far FP16 storage moves each target is recorded in `strip-storage.txt`: the
/// bare BT.2020 highlights move by tens of codes in their zero channels.
#[test]
fn comparison_strip_round_trips_within_one_code() {
    let env = GpuTestEnv::new("comparison_strip_round_trips_within_one_code");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let plan = hdr10();
    let targets = strip_targets();
    let values: Vec<[f64; 3]> = targets
        .iter()
        .map(|(name, code)| {
            plan.invert(code.map(|c| f64::from(c) / 1023.0))
                .unwrap_or_else(|e| panic!("{name}: {e}"))
        })
        .collect();
    /// Each value as an opaque solid pixel over black, in rows of `W`.
    fn solids<T>(values: &[[f64; 3]]) -> Vec<DrawOp<T>> {
        let h = values.len().div_ceil(W as usize) as i32;
        let mut ops = vec![DrawOp::Clear {
            color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
            at: vec![full(W as i32, h)],
        }];
        for (i, v) in values.iter().enumerate() {
            let (x, y) = ((i as u32 % W) as i32, (i as u32 / W) as i32);
            let dst = rect(x, y, x + 1, y + 1);
            ops.push(DrawOp::Solid {
                dst,
                damage: vec![dst],
                color: fp16_color(*v),
            });
        }
        ops
    }
    const W: u32 = 8;
    let size = (W, targets.len().div_ceil(W as usize) as u32);
    let modifier = koke_gpu::testing::render_modifier(env.device(), Fourcc::XRGB2101010);
    let actual = encode_10bit(
        &env,
        &second,
        &mut renderer,
        size,
        (Fourcc::XRGB2101010, modifier),
        &plan,
        solids(&values),
    );
    let expected = reference10(size, Fourcc::XRGB2101010, &plan, solids(&values));
    let name_at = |x: u32, y: u32| {
        targets
            .get((y * W + x) as usize)
            .map_or("background".to_owned(), |(n, _)| n.clone())
    };
    let mut failures: Vec<String> = check10(&env, "strip", &expected, &actual, name_at)
        .err()
        .into_iter()
        .collect();

    let mut record =
        String::from("target codes -> codes of the FP16-stored value (largest change)\n");
    let round_trips = targets.len() - HIGHLIGHTS;
    for (i, ((name, target), value)) in targets.iter().zip(&values).enumerate() {
        let stored_codes = codes(&plan, stored(*value));
        let moved = (0..3)
            .map(|c| target[c].abs_diff(stored_codes[c]))
            .max()
            .unwrap_or(0);
        let _ = writeln!(record, "{name}: {target:?} -> {stored_codes:?} ({moved})");
        let (x, y) = (i as u32 % W, i as u32 / W);
        let gpu = actual.rgba(x, y);
        if i < round_trips && (0..3).any(|c| target[c].abs_diff(gpu[c]) > 1) {
            failures.push(format!("{name}: target {target:?}, GPU {gpu:?}"));
        }
    }
    let path = env.artifact_dir().join("strip-storage.txt");
    std::fs::write(&path, &record)
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
    println!("{record}");
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}
