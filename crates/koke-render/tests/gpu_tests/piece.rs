// SPDX-License-Identifier: GPL-3.0-or-later
//! Planes, shapes and fills drawn in pieces ([`DrawOp::Pieces`]): as the CPU reference draws
//! them, and with no line where two pieces meet, within one draw or between two.

use koke_geom::{Affine2, Framebuffer, Homography, Point, Rect, Transform};
use koke_gpu::Fourcc;
use koke_gpu::testing::GpuTestEnv;
use koke_render::ops::{
    CornerRadii, DrawOp, Filter, Gradient, GradientShape, GradientStop, Paint, Piece, PlaneDraw,
    PlanePlace, Premultiplied, RoundedRect, Sampling, SdfShape, Straight,
};
use koke_render::reference::{Image8, Tolerance};

use super::effects::{Fixture, background};
use super::support::{full, rect};

const SCENE: (i32, i32) = (128, 96);

type Map = Homography<Framebuffer, Framebuffer>;

fn frect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, Framebuffer> {
    Rect::from_edges(l, t, r, b).expect("a rectangle")
}

fn image() -> Image8 {
    Image8::from_fn(24, 16, Fourcc::ARGB8888, |x, y| {
        let code = |v: u32| (v * 9 % 200) as u8;
        [code(x), code(3 * y), code(x + 2 * y), 220]
    })
}

/// A plane of the whole image over `place`, half there in its blue.
fn plane<T>(tex: T, place: Rect<f64, Framebuffer>) -> DrawOp<T> {
    DrawOp::Plane {
        tex,
        draw: PlaneDraw {
            sampling: Sampling {
                src: Rect::from_edges(0.0, 0.0, 24.0, 16.0).expect("a source"),
                uv_transform: Transform::Normal,
                y_invert: false,
            },
            place: PlanePlace {
                radii: CornerRadii([9.0, 0.0, 14.0, 4.0]),
                ..PlanePlace::at(place)
            },
            tint: Premultiplied([0.9, 0.9, 0.5, 0.9]),
            filter: Filter::Linear,
            color: Default::default(),
        },
        damage: vec![full(SCENE.0, SCENE.1)],
    }
}

/// The strips of `area` between the lines `xs`, each under its map.
fn strips(area: Rect<f64, Framebuffer>, xs: &[f64], map: impl Fn(usize) -> Map) -> Vec<Piece> {
    let (t, b) = (area.top(), area.bottom());
    let strip = |(i, ends): (usize, &[f64])| Piece {
        part: [(0, t), (1, t), (0, b), (1, b)].map(|(end, y)| Point::new(ends[end], y)),
        map: map(i),
    };
    xs.windows(2).enumerate().map(strip).collect()
}

/// A bent sheet's maps: strip `i` starts where the one before ends, each narrower and farther.
fn bent(xs: &[f64]) -> impl Fn(usize) -> Map {
    let seen: Vec<[f64; 3]> = (0..xs.len())
        .map(|i| {
            let (x, i) = (xs[i], i as f64);
            let w = 1.0 + 0.008 * i * i;
            [x * (1.0 - 0.02 * i) + 20.0 * (w - 1.0), 30.0 * (w - 1.0), w]
        })
        .collect();
    let xs = xs.to_vec();
    move |i| {
        let across: [f64; 3] =
            std::array::from_fn(|r| (seen[i + 1][r] - seen[i][r]) / (xs[i + 1] - xs[i]));
        Homography::from_rows(std::array::from_fn(|r| {
            [
                across[r],
                [0.05, 0.9, 0.0][r],
                seen[i][r] - across[r] * xs[i],
            ]
        }))
    }
}

fn gradient<T>(shape: Rect<f64, Framebuffer>) -> DrawOp<T> {
    let stop = |offset, color| GradientStop {
        offset,
        color: Straight(color),
    };
    let across = GradientShape::Linear {
        from: Point::new(shape.left(), 0.0),
        to: Point::new(shape.right(), 0.0),
    };
    let stops = [
        stop(0.0, [0.0, 0.0, 0.0, 0.1]),
        stop(1.0, [0.2, 0.0, 0.4, 0.9]),
    ];
    DrawOp::Paint {
        shape: RoundedRect {
            rect: shape,
            radii: CornerRadii([5.0; 4]),
        },
        paint: Paint::Gradient(Gradient::new(across, &stops).expect("a gradient")),
        map: Homography::identity(),
        clip: None,
        damage: vec![rect(0, 0, 70, 96), rect(70, 20, 128, 70)],
    }
}

fn fill<T>(shape: Rect<f64, Framebuffer>, color: [f32; 4]) -> DrawOp<T> {
    DrawOp::Sdf {
        shape: SdfShape::Fill {
            shape: RoundedRect {
                rect: shape,
                radii: CornerRadii([12.0; 4]),
            },
            color: Premultiplied(color),
        },
        map: Homography::identity(),
        clip: Some(frect(10.0, 20.0, 80.0, 90.0)),
        damage: vec![full(SCENE.0, SCENE.1)],
    }
}

fn pieces<T>(op: DrawOp<T>, pieces: Vec<Piece>) -> DrawOp<T> {
    DrawOp::Pieces {
        op: Box::new(op),
        pieces,
    }
}

#[test]
fn pieces_match_the_reference() {
    let env = GpuTestEnv::new("pieces_match_the_reference");
    let second = env.second_device();
    let mut fx = Fixture::new(&env, &[image()]);
    let area = frect(8.3, 12.6, 101.4, 81.2);
    let xs = [5.0, 20.0, 31.5, 48.0, 66.0, 81.3, 104.0];
    let around = Affine2::rotation(0.5)
        .about(Point::new(60.0, 40.0))
        .homography();
    // A fan of quadrilaterals that are no rectangles in the plane's units.
    let slanted = |i: usize| {
        let p = Point::new;
        let map = around.then(&bent(&xs)(i));
        let part = [
            [p(6.0, 10.0), p(50.0, 9.0), p(7.0, 70.0), p(33.0, 84.0)],
            [p(50.0, 9.0), p(104.0, 20.0), p(33.0, 84.0), p(90.0, 84.0)],
        ][i];
        Piece { part, map }
    };
    let grown = area.grown(3.0).expect("a margin");
    let mut failures = Vec::new();
    for (name, whole, parts) in [
        ("a bent plane", 0, strips(grown, &xs, bent(&xs))),
        ("a slanted plane", 0, vec![slanted(0), slanted(1)]),
        ("a bent fill", 1, strips(grown, &xs, bent(&xs))),
        ("a bent gradient", 2, strips(grown, &xs, bent(&xs))),
        ("a slanted gradient", 2, vec![slanted(1), slanted(0)]),
    ] {
        let result = fx.check(&env, &second, name, SCENE, Tolerance::FILTERED, |tex| {
            let op = match whole {
                0 => plane(tex(0), area),
                1 => fill(area, [0.1, 0.4, 0.3, 0.6]),
                _ => gradient(area),
            };
            vec![background(SCENE), pieces(op, parts.clone())]
        });
        failures.extend(result.err());
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop(fx);
    env.finish();
}

/// A plane that is half there, cut in strips under one map, is the plane it was to the last
/// bit but for rounding: no pixel along a cut is drawn twice or left out.
#[test]
fn no_line_shows_where_pieces_meet() {
    let env = GpuTestEnv::new("no_line_shows_where_pieces_meet");
    let second = env.second_device();
    let mut fx = Fixture::new(&env, &[image()]);
    let area = frect(8.3, 12.6, 101.4, 81.2);
    let map: Map =
        Homography::from_rows([[1.1, 0.13, 2.0], [-0.06, 0.98, 8.0], [0.0011, -0.0007, 1.0]]);
    let whole = DrawOp::Plane {
        tex: fx.texture(0),
        draw: match plane((), area) {
            DrawOp::Plane { mut draw, .. } => {
                draw.place.transform = map;
                draw
            }
            _ => unreachable!("a plane"),
        },
        damage: vec![full(SCENE.0, SCENE.1)],
    };
    let expected = fx.draw(&env, &second, SCENE, vec![background(SCENE), whole]);
    let xs: Vec<f64> = (0..=37).map(|i| 5.0 + 2.7 * f64::from(i)).collect();
    let cut = strips(area.grown(3.0).expect("a margin"), &xs, |_| map);
    let ops = vec![background(SCENE), pieces(plane(fx.texture(0), area), cut)];
    let drawn = fx.draw(&env, &second, SCENE, ops);
    for y in 0..SCENE.1 as u32 {
        for x in 0..SCENE.0 as u32 {
            let (a, b) = (drawn.rgba(x, y), expected.rgba(x, y));
            let near = a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1);
            assert!(near, "({x}, {y}): {a:?} for {b:?}");
        }
    }
    drop(fx);
    env.finish();
}

/// Two opaque fills that go on past the edge where both are cut hide all that lies behind
/// along it.
#[test]
fn nothing_shows_between_two_joined_fills() {
    let env = GpuTestEnv::new("nothing_shows_between_two_joined_fills");
    let second = env.second_device();
    let mut fx = Fixture::new(&env, &[]);
    let xs = [-20.0, 57.3, 140.0];
    let maps = bent(&xs);
    let everywhere = frect(-60.0, -60.0, 200.0, 200.0);
    let solid = |color| match fill::<koke_render::Texture>(everywhere, color) {
        DrawOp::Sdf {
            shape, map, damage, ..
        } => DrawOp::Sdf {
            shape,
            map,
            clip: None,
            damage,
        },
        _ => unreachable!("a fill"),
    };
    let area = frect(0.0, -30.0, 1.0, 130.0);
    let [left, right] = strips(area, &xs, &maps)[..] else {
        panic!("two strips");
    };
    let ops = vec![
        background(SCENE),
        pieces(solid([0.0, 0.0, 1.0, 1.0]), vec![left]),
        pieces(solid([0.0, 1.0, 0.0, 1.0]), vec![right]),
    ];
    let drawn = fx.draw(&env, &second, SCENE, ops);
    let mut meet = 0;
    for y in 30..SCENE.1 as u32 - 20 {
        let row: Vec<[u8; 4]> = (20..100).map(|x| drawn.rgba(x, y)).collect();
        let turn = row
            .iter()
            .position(|c| *c == [0, 255, 0, 255])
            .expect("the right fill");
        assert!(
            row[..turn].iter().all(|c| *c == [0, 0, 255, 255]),
            "row {y}"
        );
        assert!(
            row[turn..].iter().all(|c| *c == [0, 255, 0, 255]),
            "row {y}"
        );
        meet += 1;
    }
    assert!(meet > 40, "{meet}");
    drop(fx);
    env.finish();
}
