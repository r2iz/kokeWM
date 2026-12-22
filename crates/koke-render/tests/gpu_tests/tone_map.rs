// SPDX-License-Identifier: GPL-3.0-or-later
//! The tone-mapped capture's encode (m5b-plan D2, ADR-029 decision 25): the scene of an HDR
//! output tone mapped toward SDR white on BT.2020's maxRGB, gamut-mapped into BT.709, then
//! SDR's encode, within one code of koke-color's `EncodePlan::apply` of the values the FP16
//! scene stores (as `pq`'s tests compare). SDR white drops to 243 at 8 bits (m5b-plan 4.11's
//! hand value); colors outside BT.709 (BT.2020's primaries, scRGB's negative and large
//! values) are mapped where SDR's encode clips them; inside the knee and the gamut the
//! encode is SDR's.

use std::fmt::Write as _;

use koke_color::{BlendSpace, EncodePlan, Nits, Primaries};
use koke_geom::Point;
use koke_gpu::testing::{GbmUsage, GpuTestEnv, TestBuffer};
use koke_gpu::{Fourcc, Modifier};
use koke_render::ops::{DrawOp, Filter, Premultiplied};
use koke_render::reference::{Image8, RefFrame, RefTexture};
use koke_render::{Backdrops, EncodeDamage, Renderer, Texture, Warp};

use super::support::{check10, fp16_color, target_image, target_image10, tone_mapped};
use super::{assert_matches, device_modifiers, frame_size, full, import_target, rect, sdr, wait};

/// The SDR white of the HDR output whose capture is tone mapped.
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

/// The stimuli inside the knee (BT.2020's maxRGB at most 0.8 of SDR white) and inside
/// BT.709, which the tone-mapped encode leaves as SDR's encodes them (none a rounding tie
/// away from a code, where the two formulas' f64 round-off could round either way).
const INSIDE: [&str; 6] = [
    "black",
    "gray 0.25",
    "gray 0.4",
    "gray 0.9",
    "BT.709 red",
    "a color inside",
];

/// The stimuli outside BT.709, which SDR's encode clips and the tone-mapped one maps.
const OUTSIDE: [&str; 3] = [
    "scRGB negative",
    "scRGB wide red",
    "BT.2020 green 100 cd/m²",
];

/// The stimuli as blend-space values (the f64 ideal), by name: SDR white (the hand value
/// 243), grays inside and above the knee, highlights up to 10000 cd/m², BT.709's and
/// BT.2020's primaries, scRGB's values outside BT.709, FP16's extremes, NaN and infinities.
fn stimuli() -> Vec<(String, [f64; 3])> {
    let named: [(&str, [f64; 3]); 22] = [
        ("SDR white", [1.0; 3]),
        ("black", [0.0; 3]),
        ("gray 0.25", [0.25; 3]),
        ("gray 0.4", [0.4; 3]),
        ("gray 0.9", [0.9; 3]),
        ("gray 0.95", [0.95; 3]),
        ("gray 2", [2.0; 3]),
        ("BT.709 red", [1.0, 0.0, 0.0]),
        ("BT.709 green", [0.0, 1.0, 0.0]),
        ("BT.709 blue", [0.0, 0.0, 1.0]),
        ("a color inside", [0.375, 0.25, 0.625]),
        ("scRGB negative", [-0.5, 0.25, -2.0]),
        ("scRGB wide red", [1.2, -0.1, -0.05]),
        ("scRGB bright", [1.5, 3.0, 5.88]),
        ("FP16 max", [65504.0, 2.0, 1.0]),
        ("negative max", [-65504.0, 1.0, 0.5]),
        ("overflow to infinity", [1.0e6, 0.5, 0.0]),
        ("NaN", [f64::NAN, 0.5, 1.0]),
        ("infinities", [f64::INFINITY, f64::NEG_INFINITY, 0.25]),
        ("all NaN", [f64::NAN; 3]),
        ("negative infinity", [f64::NEG_INFINITY, 1.0, 1.0]),
        ("a highlight", [2.0, 0.5, 0.25]),
    ];
    let mut s: Vec<(String, [f64; 3])> = named.map(|(n, v)| (n.to_owned(), v)).into();
    for l in [100.0, 203.0, 400.0, 1000.0, 4000.0, 10000.0] {
        s.push((format!("gray {l} cd/m²"), bt709_light([l; 3])));
    }
    for l in [100.0, 203.0, 1000.0] {
        for (name, rgb) in [
            ("red", [l, 0.0, 0.0]),
            ("green", [0.0, l, 0.0]),
            ("blue", [0.0, 0.0, l]),
        ] {
            s.push((format!("BT.2020 {name} {l} cd/m²"), bt2020_light(rgb)));
        }
    }
    s
}

/// Pixels whose alpha the encode scrubs of NaN and clamps as SDR's does (X formats get
/// alpha 1 instead), by name. Their color is exact in FP16.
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

/// The values the scene stores for `rgb`.
fn stored(rgb: [f64; 3]) -> [f64; 3] {
    fp16_color(rgb).0.map(f64::from)[..3]
        .try_into()
        .expect("three channels")
}

/// The 8-bit codes of `plan` for blend-space `rgb`.
fn codes(plan: &EncodePlan, rgb: [f64; 3]) -> [u8; 3] {
    plan.apply(rgb).map(|v| (v * 255.0).round() as u8)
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

/// Encodes `ops` on a `w`x`h` scene with `plan` into a new buffer of `format` and
/// `modifier`, through `warp` if any.
fn encode(
    env: &GpuTestEnv,
    renderer: &mut Renderer,
    (w, h): (u32, u32),
    (format, modifier): (Fourcc, Modifier),
    (plan, warp): (&EncodePlan, Option<Warp>),
    ops: Vec<DrawOp<Texture>>,
) -> TestBuffer {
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
    if let Some(warp) = warp {
        frame.post_process(warp);
    }
    wait(&frame.finish(EncodeDamage::Full, plan).expect("the frame"));
    buffer
}

/// The CPU reference of `ops` on a `w`x`h` scene encoded with `plan` into the 8-bit
/// `format`, through `warp` if any.
fn reference8(
    (w, h): (u32, u32),
    format: Fourcc,
    (plan, warp): (&EncodePlan, Option<Warp>),
    ops: Vec<DrawOp<RefTexture>>,
) -> Image8 {
    let mut r = RefFrame::new(w, h, format);
    for op in ops {
        r.record(op);
    }
    if let Some(warp) = warp {
        r.post_process(warp);
    }
    r.finish_8bit(plan, &EncodeDamage::Full, None)
}

/// Every channel within one code, alpha included. Prints how many codes are off by one. On
/// failure, writes each mismatched pixel, named by `what_at`, to `<name>-mismatches.txt`.
fn check8(
    env: &GpuTestEnv,
    name: &str,
    expected: &Image8,
    actual: &Image8,
    what_at: impl Fn(u32, u32) -> String,
) -> Result<(), String> {
    let mut report = String::new();
    let (mut off, mut off_by_one) = (0, 0);
    for y in 0..expected.height {
        for x in 0..expected.width {
            let (e, a) = (expected.rgba(x, y), actual.rgba(x, y));
            off_by_one += (0..4).filter(|&c| e[c].abs_diff(a[c]) == 1).count();
            if (0..4).any(|c| e[c].abs_diff(a[c]) > 1) {
                off += 1;
                let _ = writeln!(
                    report,
                    "({x}, {y}) {}: expected {e:?}, actual {a:?}",
                    what_at(x, y)
                );
            }
        }
    }
    if off == 0 {
        let codes = expected.width * expected.height * 4;
        println!("{name}: within one code; {off_by_one} of {codes} codes off by one");
        return Ok(());
    }
    let file: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let path = env.artifact_dir().join(format!("{file}-mismatches.txt"));
    if let Err(e) = std::fs::write(&path, &report) {
        eprintln!("cannot write {}: {e}", path.display());
    }
    Err(format!("{name}: {off} px off by more than one\n{report}"))
}

/// D2's L3: the stimuli encoded with the tone-mapped capture's plan into 8-bit targets
/// (XRGB8888 on every DG2 modifier, the other three on LINEAR, and ARGB8888 through a
/// post-processed zoom) and 10-bit ones (XR30, AR30):
/// every code within one of `EncodePlan::apply` of the stored values, SDR white 243 at 8
/// bits on the GPU too, alpha as SDR's. The reference itself keeps SDR's codes inside the
/// knee and the gamut and maps the colors outside BT.709 where SDR's encode clips.
#[test]
fn the_tone_mapped_encode_matches_the_encode_plan_within_one_code() {
    let env = GpuTestEnv::new("the_tone_mapped_encode_matches_the_encode_plan_within_one_code");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let plan = tone_mapped();
    let stimuli = stimuli();
    let mut colors: Vec<Premultiplied> = stimuli.iter().map(|(_, v)| fp16_color(*v)).collect();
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
    let at = |name: &str| {
        let i = names.iter().position(|n| n == name).expect(name) as u32;
        (i % W, i / W)
    };
    let value = |name: &str| stored(stimuli.iter().find(|(n, _)| n == name).expect(name).1);

    let mut record = String::from("stimulus: SDR's codes -> the tone-mapped capture's codes\n");
    for (name, ideal) in &stimuli {
        let v = stored(*ideal);
        let _ = writeln!(
            record,
            "{name}: {:?} -> {:?}",
            codes(&sdr(), v),
            codes(&plan, v)
        );
    }
    let path = env.artifact_dir().join("codes.txt");
    std::fs::write(&path, &record)
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
    println!("{record}");
    assert_eq!(codes(&plan, value("SDR white")), [243; 3], "the hand value");
    for name in INSIDE {
        assert_eq!(
            codes(&plan, value(name)),
            codes(&sdr(), value(name)),
            "{name}"
        );
    }
    for name in OUTSIDE {
        assert_ne!(
            codes(&plan, value(name)),
            codes(&sdr(), value(name)),
            "{name}"
        );
    }

    let mut targets: Vec<(String, Fourcc, Modifier)> =
        device_modifiers(env.device(), Fourcc::XRGB8888)
            .into_iter()
            .map(|(name, m)| (format!("XRGB8888/{name}"), Fourcc::XRGB8888, m))
            .collect();
    for format in [Fourcc::ARGB8888, Fourcc::ABGR8888, Fourcc::XBGR8888] {
        let modifier = koke_gpu::testing::render_modifier(env.device(), format);
        targets.push((format!("{format:?}/default"), format, modifier));
    }
    let mut failures = Vec::new();
    for (case, format, modifier) in targets {
        let buffer = encode(
            &env,
            &mut renderer,
            size,
            (format, modifier),
            (&plan, None),
            grid(W, &colors),
        );
        let actual = target_image(&second, &buffer);
        let expected = reference8(size, format, (&plan, None), grid(W, &colors));
        let (x, y) = at("SDR white");
        assert_eq!(actual.rgba(x, y)[..3], [243; 3], "{case}: SDR white");
        failures.extend(check8(&env, &case, &expected, &actual, name_at).err());
    }
    // Through a post-processed encode: a zoom by 2 about the origin, nearest, whose pixel
    // centers fall a quarter texel from every texel edge (target pixel x shows texel x / 2).
    let zoom = Some(Warp::Zoom {
        center: Point::new(0.0, 0.0),
        factor: 2.0,
        filter: Filter::Nearest,
    });
    let format = Fourcc::ARGB8888;
    let modifier = koke_gpu::testing::render_modifier(env.device(), format);
    let buffer = encode(
        &env,
        &mut renderer,
        size,
        (format, modifier),
        (&plan, zoom),
        grid(W, &colors),
    );
    let expected = reference8(size, format, (&plan, zoom), grid(W, &colors));
    let zoomed_at = |x: u32, y: u32| name_at(x / 2, y / 2);
    failures.extend(
        check8(
            &env,
            "ARGB8888/zoom",
            &expected,
            &target_image(&second, &buffer),
            zoomed_at,
        )
        .err(),
    );
    for format in [Fourcc::XRGB2101010, Fourcc::ARGB2101010] {
        let modifier = koke_gpu::testing::render_modifier(env.device(), format);
        let buffer = encode(
            &env,
            &mut renderer,
            size,
            (format, modifier),
            (&plan, None),
            grid(W, &colors),
        );
        let actual = target_image10(&second, &buffer);
        let mut r = RefFrame::new(size.0, size.1, format);
        for op in grid(W, &colors) {
            r.record(op);
        }
        let expected = r.finish_10bit(&plan, &EncodeDamage::Full, None);
        let case = format!("{format:?}/LINEAR");
        failures.extend(check10(&env, &case, &expected, &actual, name_at).err());
    }
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}

/// J-3043's L3: the gamut-mapped capture's encode (koke-color's
/// `EncodePlan::sdr_gamut_mapped`: a wide-gamut SDR window's layer clamped at SDR white and
/// gamut-mapped into BT.709) of the stimuli into XRGB8888 and ARGB8888, every code within
/// one of `EncodePlan::apply` of the stored values; it keeps SDR's codes inside BT.709 and
/// SDR white (SDR white 255, not the tone map's 243) and maps the colors outside BT.709
/// where SDR's encode clips them.
#[test]
fn the_gamut_mapped_encode_matches_the_encode_plan_within_one_code() {
    let env = GpuTestEnv::new("the_gamut_mapped_encode_matches_the_encode_plan_within_one_code");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let plan = EncodePlan::sdr_gamut_mapped();
    let stimuli = stimuli();
    let mut colors: Vec<Premultiplied> = stimuli.iter().map(|(_, v)| fp16_color(*v)).collect();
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
    let value = |name: &str| stored(stimuli.iter().find(|(n, _)| n == name).expect(name).1);
    assert_eq!(codes(&plan, value("SDR white")), [255; 3]);
    for name in INSIDE {
        assert_eq!(
            codes(&plan, value(name)),
            codes(&sdr(), value(name)),
            "{name}"
        );
    }
    for name in OUTSIDE {
        assert_ne!(
            codes(&plan, value(name)),
            codes(&sdr(), value(name)),
            "{name}"
        );
    }
    let mut failures = Vec::new();
    for format in [Fourcc::XRGB8888, Fourcc::ARGB8888] {
        let modifier = koke_gpu::testing::render_modifier(env.device(), format);
        let buffer = encode(
            &env,
            &mut renderer,
            size,
            (format, modifier),
            (&plan, None),
            grid(W, &colors),
        );
        let actual = target_image(&second, &buffer);
        let expected = reference8(size, format, (&plan, None), grid(W, &colors));
        let case = format!("gamut mapped {format:?}/LINEAR");
        failures.extend(check8(&env, &case, &expected, &actual, name_at).err());
    }
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}
