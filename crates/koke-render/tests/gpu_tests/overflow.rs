// SPDX-License-Identifier: GPL-3.0-or-later
//! The FP16 scene's non-finite values that no sample brings in (every sample reads NaN and
//! ±∞ as 0: ADR-029 decision 6) but blending makes (J-3062's open item): a premultiplied
//! light over another past FP16's largest value overflows to ±∞, and an opaque color blended
//! over ±∞ is ∞ · 0, NaN, where the device follows IEEE. `encode.frag` (SDR's, PQ's and the
//! tone-mapped capture's) and `invert.frag` (the backdrop that reads the scene) read them by
//! their rules (koke-color's `EncodePlan::apply`: SDR clamps ±∞ and reads NaN as 0, PQ and
//! the tone-mapped capture read NaN and ±∞ as 0; the invert reads NaN as 0 and clamps): every
//! code is the rule's of what the scene holds, and the pixels beside them are untouched.
//!
//! What the scene holds is the device's (a value past FP16's largest may round to ∞ or to
//! the largest, ∞ · 0 may be NaN or 0): each pixel's codes are checked against each of the
//! values the device may hold, and the test reports which one it found.

use koke_color::EncodePlan;
use koke_gpu::testing::{GbmUsage, GpuTestEnv, SecondDevice};
use koke_gpu::{Fourcc, Modifier};
use koke_render::ops::{BackdropEffect, DrawOp, Premultiplied};
use koke_render::{Backdrops, EncodeDamage, Renderer};

use super::support::{hdr10, sdr, target_image, target_image10, tone_mapped};
use super::{assert_matches, frame_size, import_target, rect, wait};

/// The light that overflows when added to itself: twice it is past FP16's 65504.
const BIG: f32 = 60000.0;
/// An opaque color inside SDR, exact in FP16.
const OPAQUE: [f32; 4] = [0.25, 0.5, 0.75, 1.0];

/// What the device may hold where a pixel's draws overflowed, by channel, and the codes are
/// checked against each: (a name, the candidates).
type Held = Vec<(&'static str, [f64; 3])>;

/// The pixels of a row, left to right: `BIG` over `BIG` in red, `−BIG` over `−BIG` in green
/// (premultiplied α 0 over opaque: the sum, ±∞ or FP16's largest); the same with the opaque
/// color blended over it (∞ · 0 in red and green, NaN or 0, if the sum was ±∞); the opaque
/// color alone (a neighbour that nothing spreads into); ±∞ and NaN written by clears (the
/// values the device holds whatever its blending: what the encodes' L3s write too), and the
/// opaque color blended over ±∞ (∞ · 0).
fn row_ops(y: i32) -> Vec<DrawOp<koke_render::Texture>> {
    let px = |x: i32| rect(x, y, x + 1, y + 1);
    let base = Premultiplied([BIG, -BIG, 0.25, 1.0]);
    let add = Premultiplied([BIG, -BIG, 0.25, 0.0]);
    let infinite = Premultiplied([f32::INFINITY, f32::NEG_INFINITY, 0.5, 1.0]);
    vec![
        DrawOp::Clear {
            color: base,
            at: vec![px(0), px(1)],
        },
        DrawOp::Clear {
            color: Premultiplied(OPAQUE),
            at: vec![px(2)],
        },
        DrawOp::Clear {
            color: infinite,
            at: vec![px(3), px(5)],
        },
        DrawOp::Clear {
            color: Premultiplied([f32::NAN, 0.25, f32::NAN, 1.0]),
            at: vec![px(4)],
        },
        DrawOp::Solid {
            dst: px(0),
            damage: vec![px(0)],
            color: add,
        },
        DrawOp::Solid {
            dst: px(1),
            damage: vec![px(1)],
            color: add,
        },
        DrawOp::Solid {
            dst: px(1),
            damage: vec![px(1)],
            color: Premultiplied(OPAQUE),
        },
        DrawOp::Solid {
            dst: px(5),
            damage: vec![px(5)],
            color: Premultiplied(OPAQUE),
        },
    ]
}

/// The pixels of a row.
const PIXELS: i32 = 6;

/// The values the device may hold at each pixel of a row (see [`row_ops`]).
fn held() -> [Held; PIXELS as usize] {
    // FP16's largest finite value.
    let max = 65504.0;
    let opaque = [0.25, 0.5, 0.75];
    let infinite_times_0 = [f64::NAN, f64::NAN, 0.75];
    [
        vec![
            ("±∞", [f64::INFINITY, f64::NEG_INFINITY, 0.5]),
            ("FP16's largest", [max, -max, 0.5]),
        ],
        vec![
            ("NaN (∞ · 0)", infinite_times_0),
            ("the opaque color (∞ · 0 as 0, or a finite sum)", opaque),
        ],
        vec![("the opaque color", opaque)],
        vec![("±∞", [f64::INFINITY, f64::NEG_INFINITY, 0.5])],
        vec![("NaN", [f64::NAN, 0.25, f64::NAN])],
        vec![
            ("NaN (∞ · 0)", infinite_times_0),
            ("the opaque color (∞ · 0 as 0)", opaque),
        ],
    ]
}

/// The invert backdrop of a scene value (`invert.frag`): NaN as 0, clamped to [0, 1], then
/// 1 − c.
fn inverted(rgb: [f64; 3]) -> [f64; 3] {
    rgb.map(|v| 1.0 - if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) })
}

/// The frame of two rows of [`row_ops`], the second read back through an invert backdrop
/// drawn over it, encoded with `plan` into a LINEAR buffer of `format`: each pixel's codes,
/// row by row.
fn drawn(
    env: &GpuTestEnv,
    second: &SecondDevice,
    renderer: &mut Renderer,
    plan: &EncodePlan,
    format: Fourcc,
) -> Vec<[[u16; 3]; PIXELS as usize]> {
    let buffer = env.buffers().allocate(
        PIXELS as u32,
        2,
        format,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    let target = import_target(renderer, &buffer);
    let mut scene = renderer
        .create_scene(frame_size(PIXELS, 2))
        .expect("a scene");
    let mut backdrops = Backdrops::new();
    let mut frame = renderer.frame(&mut scene, &mut backdrops, &target);
    for op in row_ops(0).into_iter().chain(row_ops(1)) {
        frame.record(op);
    }
    let second_row = rect(0, 1, PIXELS, 2);
    let key = frame.capture(second_row, BackdropEffect::Invert);
    frame.record(DrawOp::Backdrop {
        key,
        dst: second_row,
        damage: vec![second_row],
    });
    wait(&frame.finish(EncodeDamage::Full, plan).expect("the frame"));
    let code = |x: u32, y: u32| -> [u16; 3] {
        if format == Fourcc::ARGB8888 {
            let [r, g, b, _] = target_image(second, &buffer).rgba(x, y);
            [r, g, b].map(u16::from)
        } else {
            let [r, g, b, _] = target_image10(second, &buffer).rgba(x, y);
            [r, g, b]
        }
    };
    (0..2)
        .map(|y| std::array::from_fn(|x| code(x as u32, y)))
        .collect()
}

/// The codes `plan` gives the blend-space `rgb` at `max` (255 or 1023).
fn codes(plan: &EncodePlan, rgb: [f64; 3], max: f64) -> [u16; 3] {
    plan.apply(rgb).map(|v| (v * max).round() as u16)
}

/// J-3062's open item (L3): the scene's values of a blend's overflow (±∞, or FP16's largest),
/// of ∞ · 0 (NaN, or 0), and ±∞ and NaN that clears write, encoded by SDR's encode, PQ's (10
/// bits) and the tone-mapped capture's, directly and through the invert backdrop: every
/// pixel is within a code of the rules' codes of one value the device may hold there, the
/// same one through every encode and the invert, and the opaque neighbour is its own color.
#[test]
fn the_encodes_and_the_invert_read_a_blends_overflow_by_their_rules() {
    let env = GpuTestEnv::new("the_encodes_and_the_invert_read_a_blends_overflow_by_their_rules");
    let second = env.second_device();
    let mut renderer = Renderer::new(env.device()).expect("a renderer");
    let encodes: [(&str, EncodePlan, Fourcc, f64, u16); 3] = [
        ("SDR", sdr(), Fourcc::ARGB8888, 255.0, 1),
        ("PQ", hdr10(), Fourcc::XRGB2101010, 1023.0, 2),
        ("tone mapped", tone_mapped(), Fourcc::ARGB8888, 255.0, 1),
    ];
    let frames: Vec<_> = encodes
        .iter()
        .map(|(_, plan, format, _, _)| drawn(&env, &second, &mut renderer, plan, *format))
        .collect();
    let mut failures = Vec::new();
    let mut found = Vec::new();
    // The codes of `value` read directly (row 0) or through the invert (row 1), by encode.
    let wanted = |value: [f64; 3], y: usize| -> Vec<[u16; 3]> {
        let read = if y == 0 { value } else { inverted(value) };
        encodes
            .iter()
            .map(|(_, plan, _, max, _)| codes(plan, read, *max))
            .collect()
    };
    for (x, candidates) in held().iter().enumerate() {
        let matches = |value: [f64; 3]| {
            (0..2).all(|y| {
                wanted(value, y)
                    .iter()
                    .zip(encodes.iter().zip(&frames))
                    .all(|(want, ((_, _, _, _, tol), frame))| {
                        frame[y][x]
                            .iter()
                            .zip(want)
                            .all(|(got, want)| got.abs_diff(*want) <= *tol)
                    })
            })
        };
        match candidates.iter().find(|(_, value)| matches(*value)) {
            Some((name, _)) => found.push(format!("pixel {x}: {name}")),
            None => {
                let got: Vec<String> = encodes
                    .iter()
                    .zip(&frames)
                    .map(|((name, ..), frame)| {
                        format!("{name} {:?} / inverted {:?}", frame[0][x], frame[1][x])
                    })
                    .collect();
                let expected: Vec<String> = candidates
                    .iter()
                    .map(|(name, value)| {
                        format!(
                            "{name}: {:?} / inverted {:?}",
                            wanted(*value, 0),
                            wanted(*value, 1)
                        )
                    })
                    .collect();
                failures.push(format!(
                    "pixel {x}: {} matches none of {}",
                    got.join(", "),
                    expected.join("; ")
                ));
            }
        }
    }
    let record = found.join("\n");
    println!("{record}");
    let path = env.artifact_dir().join("held.txt");
    std::fs::write(&path, &record)
        .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
    assert_matches(failures);
    drop((renderer, second));
    env.finish();
}
