// SPDX-License-Identifier: GPL-3.0-or-later
//! The sky ([`DrawOp::Sky`]) drawn as the CPU reference draws it: ahead, turned, tilted, on a
//! turned output, across the joint behind, part transparent and limited to its damage; and
//! no line where the image joins itself.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use koke_gpu::Fourcc;
use koke_gpu::testing::GpuTestEnv;
use koke_render::EncodeDamage;
use koke_render::ops::{DrawOp, SkyDraw, SkyWrap};
use koke_render::reference::{Image8, RefFrame, RefTexture, Tolerance};

use super::effects::{Fixture, background};
use super::support::{full, rect};

const SCENE: (i32, i32) = (128, 96);
/// 128 columns round the sky, and a copy of the first.
const TEXTURE: (u32, u32) = (129, 64);

/// An opaque image that goes round smoothly: its last column is its first.
fn sky_image() -> Image8 {
    let (w, h) = TEXTURE;
    let code = |v: f64| (127.5 + 120.0 * v).round() as u8;
    Image8::from_fn(w, h, Fourcc::ARGB8888, |x, y| {
        let turn = TAU * f64::from(x) / f64::from(w - 1);
        let down = (f64::from(y) + 0.5) / f64::from(h);
        [
            code(2.0 * down - 1.0),
            code(turn.sin()),
            code((2.0 * turn).cos()),
            255,
        ]
    })
}

/// The reference looks where it is told: straight ahead it shows the middle of the image, and
/// turned an eighth to the right, the eighth right of it.
#[test]
fn the_reference_shows_the_direction_it_looks_in() {
    let image = sky_image();
    let looking = |turn: f64| {
        let mut frame = RefFrame::new(SCENE.0 as u32, SCENE.1 as u32, Fourcc::ARGB8888);
        frame.record(DrawOp::Sky {
            tex: RefTexture {
                image: image.clone(),
            },
            draw: sky(view(turn, 0.0, 0), SkyWrap::Around),
            damage: vec![full(SCENE.0, SCENE.1)],
        });
        let drawn = frame.finish(&EncodeDamage::Full, None);
        drawn.rgba(SCENE.0 as u32 / 2, SCENE.1 as u32 / 2)
    };
    for (turn, column) in [(0.0, 64), (TAU / 8.0, 80), (-TAU / 8.0, 48)] {
        let (seen, there) = (looking(turn), image.rgba(column, 32));
        assert!(
            seen.iter().zip(there).all(|(a, b)| a.abs_diff(b) <= 4),
            "{turn}: {seen:?} for {there:?}"
        );
    }
}

/// The view of an eye 100 px before the middle of the scene, turned by `turn` to the right
/// and by `tilt` down, on an output turned by `quarters` quarter turns.
fn view(turn: f64, tilt: f64, quarters: i32) -> [[f64; 3]; 3] {
    let (w, h) = (f64::from(SCENE.0), f64::from(SCENE.1));
    let (sq, cq) = (f64::from(quarters) * FRAC_PI_2).sin_cos();
    let from_middle = [[cq, -sq], [sq, cq]];
    let eye = |x: f64, y: f64, one: f64| {
        let (x, y) = (x - w / 2.0 * one, y - h / 2.0 * one);
        let (right, down, ahead) = (
            from_middle[0][0] * x + from_middle[0][1] * y,
            from_middle[1][0] * x + from_middle[1][1] * y,
            100.0 * one,
        );
        let (s, c) = tilt.sin_cos();
        let (down, ahead) = (c * down + s * ahead, c * ahead - s * down);
        let (s, c) = turn.sin_cos();
        [c * right + s * ahead, down, c * ahead - s * right]
    };
    let columns = [eye(1.0, 0.0, 0.0), eye(0.0, 1.0, 0.0), eye(0.0, 0.0, 1.0)];
    std::array::from_fn(|row| columns.map(|column| column[row]))
}

fn sky(view: [[f64; 3]; 3], wrap: SkyWrap) -> SkyDraw {
    SkyDraw {
        dst: full(SCENE.0, SCENE.1),
        view,
        wrap,
        alpha: 1.0,
    }
}

#[test]
fn skies_match_the_reference() {
    let env = GpuTestEnv::new("skies_match_the_reference");
    let second = env.second_device();
    let mut fx = Fixture::new(&env, &[sky_image()]);
    let mut failures = Vec::new();
    for wrap in [SkyWrap::Around, SkyWrap::Mirrored] {
        for (name, draw) in [
            ("ahead", sky(view(0.0, 0.0, 0), wrap)),
            ("turned", sky(view(1.0, 0.0, 0), wrap)),
            ("to the right", sky(view(FRAC_PI_2, 0.0, 0), wrap)),
            ("across the joint", sky(view(PI - 0.1, 0.4, 0), wrap)),
            ("looking up", sky(view(0.7, -1.2, 0), wrap)),
            ("on a turned output", sky(view(0.4, 0.3, 1), wrap)),
            (
                "half there",
                SkyDraw {
                    dst: rect(10, 20, 100, 90),
                    alpha: 0.5,
                    ..sky(view(2.0, 0.2, 0), wrap)
                },
            ),
        ] {
            let name = format!("{name} {wrap:?}");
            let damage = vec![rect(0, 0, 70, 96), rect(70, 30, 128, 80)];
            let result = fx.check(&env, &second, &name, SCENE, Tolerance::FILTERED, |tex| {
                vec![
                    background(SCENE),
                    DrawOp::Sky {
                        tex: tex(0),
                        draw,
                        damage: damage.clone(),
                    },
                ]
            });
            failures.extend(result.err());
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop(fx);
    env.finish();
}

/// Looking straight at the joint of an image whose colors go round smoothly, no two
/// neighboring pixels differ more than they do anywhere else.
#[test]
fn no_line_shows_where_the_sky_joins_itself() {
    let env = GpuTestEnv::new("no_line_shows_where_the_sky_joins_itself");
    let second = env.second_device();
    let mut fx = Fixture::new(&env, &[sky_image()]);
    let mut steepest = |turn: f64, wrap: SkyWrap| {
        let op = DrawOp::Sky {
            tex: fx.texture(0),
            draw: sky(view(turn, 0.0, 0), wrap),
            damage: vec![full(SCENE.0, SCENE.1)],
        };
        let drawn = fx.draw(&env, &second, SCENE, vec![op]);
        let row = |x: u32| drawn.rgba(x, SCENE.1 as u32 / 2);
        (1..SCENE.0 as u32)
            .map(|x| {
                let (a, b) = (row(x - 1), row(x));
                (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0)
            })
            .max()
            .expect("a row")
    };
    let elsewhere = steepest(0.0, SkyWrap::Around);
    assert!(elsewhere > 0, "the image has colors to compare");
    let joint = steepest(PI, SkyWrap::Around);
    assert!(joint <= elsewhere + 1, "{joint} against {elsewhere}");
    let elsewhere = steepest(0.0, SkyWrap::Mirrored);
    for turn in [FRAC_PI_2, -FRAC_PI_2] {
        let joint = steepest(turn, SkyWrap::Mirrored);
        assert!(joint <= elsewhere + 1, "{joint} against {elsewhere}");
    }
    drop(fx);
    env.finish();
}
