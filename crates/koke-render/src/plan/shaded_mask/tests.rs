// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: a frame's resolution of the glass masks a user's shader draws.

use std::convert::Infallible;

use koke_geom::{Affine2, Buffer, Framebuffer, Homography, Rect, Size, Transform};

use super::{ShadedMask, resolve_shaded_masks};
use crate::backdrop::Backdrops;
use crate::ops::{
    BackdropEffect, CornerRadii, DrawOp, Filter, MeshDraw, MeshSurface, PlaneDraw, PlanePlace,
    Premultiplied, Sampling, UserDraw, UserSecond, UserSurface, UserValues,
};
use crate::plan::user::resolve_user_draws;
use crate::user_budget::{UserBudget, UserBudgetLimits, UserShaderCost};
use crate::user_lookup::UserDrawKey;
use crate::validated_spirv::UserVertex;

/// The glass's mask, and the first image a mask is drawn in.
const MASK: u32 = 7;
const IMAGE: u32 = 100;

fn scene() -> Size<i32, Framebuffer> {
    Size::new(200, 100).unwrap()
}

fn whole() -> Rect<i32, Framebuffer> {
    Rect::from_size(scene())
}

fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
    Rect::from_edges(l, t, r, b).unwrap()
}

fn key(n: u8) -> UserDrawKey {
    UserDrawKey {
        shader: [n; 32],
        vertex: UserVertex::Mesh,
    }
}

fn values() -> UserValues {
    UserValues::packed(&[0.5], &[0.25], UserVertex::Mesh).unwrap()
}

/// The window's mesh: a flat surface at 10..50 × 20..30 (its bounds: 6..54 × 16..34), drawn at
/// an opacity of a half.
fn mesh() -> MeshDraw {
    MeshDraw {
        sampling: Sampling {
            src: Rect::from_edges(0.0, 0.0, 20.0, 10.0).unwrap(),
            uv_transform: Transform::Normal,
            y_invert: false,
        },
        surface: MeshSurface::flat(Rect::from_edges(10.0, 20.0, 50.0, 30.0).unwrap()),
        size: Size::new(40.0, 10.0).unwrap(),
        radii: CornerRadii::SQUARE,
        tint: Premultiplied([0.5; 4]),
        filter: Filter::Linear,
        adapt: None,
    }
}

fn bounds(draw: &MeshDraw) -> Rect<i32, Framebuffer> {
    draw.bounds().unwrap().round_out().unwrap()
}

/// How shader `n` draws on `surface`.
fn user(n: u8, surface: UserSurface) -> UserDraw {
    UserDraw {
        pipeline: key(n),
        surface,
        time: 0.75,
        scale: 1.5,
        size: [40.0, 10.0, 26.0, 7.0],
        values: values(),
    }
}

/// A glass whose mask `draw` draws.
fn shaded(draw: UserDraw, damage: Vec<Rect<i32, Framebuffer>>) -> DrawOp<u32> {
    DrawOp::ShadedGlass {
        key: Backdrops::new().reserve(None, BackdropEffect::Copy, None),
        mask: MASK,
        draw,
        damage,
    }
}

/// A glass on `draw` whose mask shader `n` draws.
fn glass(n: u8, draw: MeshDraw, damage: Vec<Rect<i32, Framebuffer>>) -> DrawOp<u32> {
    shaded(user(n, UserSurface::Mesh(draw)), damage)
}

/// The window over it, drawn by the same shader on the same mesh.
fn window(n: u8, draw: MeshDraw) -> DrawOp<u32> {
    DrawOp::User {
        tex: 3,
        second: UserSecond::Clear,
        draw: user(n, UserSurface::Mesh(draw)),
        damage: vec![whole()],
    }
}

const CHEAP: UserShaderCost = UserShaderCost {
    instructions: 10,
    samples: 1,
};

/// `ops` resolved within `budget`, its images numbered from [`IMAGE`]; their sizes.
fn resolved(
    ops: &mut [DrawOp<u32>],
    budget: &mut UserBudget,
) -> (Vec<ShadedMask<u32>>, Vec<Size<i32, Buffer>>) {
    let mut sizes = Vec::new();
    let masks = resolve_shaded_masks(
        ops,
        scene(),
        budget,
        |k| (k.shader != [9; 32]).then_some(CHEAP),
        |size| {
            sizes.push(size);
            Ok::<_, Infallible>(Some(IMAGE + sizes.len() as u32 - 1))
        },
    )
    .unwrap();
    (masks, sizes)
}

fn draws_nothing(op: &DrawOp<u32>) -> bool {
    matches!(op, DrawOp::ShadedGlass { damage, .. } if damage.is_empty())
}

/// The shader draws the glass's mask as it draws the window: on the same mesh with the same
/// tint and values, moved into an image of the pixels the mesh may cover on the scene, within
/// the damage. The glass then reads that image pixel for pixel, and is not tinted again.
#[test]
fn a_users_shader_draws_the_mask_in_an_image_the_glass_reads_pixel_for_pixel() {
    // Its bounds reach past the scene's left edge.
    let draw = MeshDraw {
        surface: MeshSurface::flat(Rect::from_edges(-10.0, 20.0, 50.0, 30.0).unwrap()),
        ..mesh()
    };
    let on_scene = bounds(&draw).intersection(&whole()).unwrap();
    assert_eq!(on_scene.left(), 0);
    let damage = vec![rect(0, 0, 20, 100), rect(30, 0, 200, 100)];
    let mut ops = vec![glass(1, draw, damage.clone())];
    let DrawOp::ShadedGlass { key: blur, .. } = ops[0].clone() else {
        unreachable!();
    };
    let (masks, sizes) = resolved(&mut ops, &mut UserBudget::new(200 * 100));

    let (w, h) = (on_scene.width(), on_scene.height());
    assert_eq!(sizes, [Size::new(w, h).unwrap()]);
    let [ShadedMask { image: IMAGE, op }] = &masks[..] else {
        panic!("one mask: {masks:?}");
    };
    let DrawOp::User {
        tex: MASK,
        second: UserSecond::Clear,
        draw: drew,
        damage: drawn,
    } = op
    else {
        panic!("the shader draws the mask: {op:?}");
    };
    let top = f64::from(on_scene.top());
    let moved = MeshDraw {
        surface: draw.surface.mapped(&Affine2::translation(0.0, -top)),
        ..draw
    };
    assert_eq!(*drew, user(1, UserSurface::Mesh(moved)), "as the window");
    assert_eq!(drawn[..], [rect(0, 0, 20, h), rect(30, 0, w, h)]);

    let DrawOp::MeshGlass {
        key,
        mask: IMAGE,
        draw: flat,
        damage: glassed,
    } = &ops[0]
    else {
        panic!("a glass of the image: {:?}", ops[0]);
    };
    assert_eq!((key, glassed), (&blur, &damage), "the same blur");
    assert_eq!(flat.surface, MeshSurface::flat(on_scene.to_f64()));
    assert_eq!(
        flat.sampling.src,
        Rect::from_edges(0.0, 0.0, f64::from(w), f64::from(h)).unwrap()
    );
    assert_eq!(flat.tint, Premultiplied([1.0; 4]), "tinted by the shader");
}

/// A shader that draws a window's plane, turned and tilted, draws the glass's mask on it with
/// the time, the scale and the size it draws the window with, in an image of the pixels the
/// plane covers on the scene.
#[test]
fn a_planes_shader_draws_the_mask_where_it_draws_the_plane() {
    let place = PlanePlace {
        transform: Homography::from_rows([[0.9, -0.3, 40.0], [0.4, 0.8, -5.0], [0.0, 0.002, 1.0]]),
        ..PlanePlace::at(Rect::from_edges(10.0, 20.0, 50.0, 30.0).unwrap())
    };
    let plane = PlaneDraw {
        sampling: mesh().sampling,
        place,
        tint: Premultiplied([0.5; 4]),
        filter: Filter::Linear,
        color: Default::default(),
    };
    let seen = place.transform.project(place.plane).unwrap().bounds();
    let on_scene = seen.grown(1.0).unwrap().round_out().unwrap();
    assert_eq!(on_scene.intersection(&whole()), Some(on_scene));
    let mut ops = vec![shaded(user(1, UserSurface::Plane(plane)), vec![whole()])];
    let (masks, sizes) = resolved(&mut ops, &mut UserBudget::new(200 * 100));

    let size = Size::new(on_scene.width(), on_scene.height()).unwrap();
    assert_eq!(sizes, [size]);
    let [ShadedMask { op, .. }] = &masks[..] else {
        panic!("one mask: {masks:?}");
    };
    let into_image =
        Affine2::translation(-f64::from(on_scene.left()), -f64::from(on_scene.top())).homography();
    let moved = PlaneDraw {
        place: PlanePlace {
            transform: place.transform.then(&into_image),
            ..place
        },
        ..plane
    };
    assert!(
        matches!(op, DrawOp::User { draw, .. } if *draw == user(1, UserSurface::Plane(moved))),
        "{op:?}"
    );
    let DrawOp::MeshGlass {
        mask: IMAGE, draw, ..
    } = &ops[0]
    else {
        panic!("a glass of the image: {:?}", ops[0]);
    };
    assert_eq!(draw.surface, MeshSurface::flat(on_scene.to_f64()));
}

/// A glass whose mask no shader draws stays as it is, and costs nothing.
#[test]
fn a_glass_of_a_plain_mask_stays_as_it_is() {
    let plain = DrawOp::MeshGlass {
        key: Backdrops::new().reserve(None, BackdropEffect::Copy, None),
        mask: MASK,
        draw: mesh(),
        damage: vec![whole()],
    };
    let mut ops = vec![plain.clone()];
    let mut budget = UserBudget::new(200 * 100);
    let (masks, sizes) = resolved(&mut ops, &mut budget);
    assert!(masks.is_empty() && sizes.is_empty());
    assert_eq!((ops, budget.draws()), (vec![plain], 0));
}

/// The masks take what the frame's windows leave of the common budget: a window over the glass
/// (drawn after it) and one far above it both draw, and the mask is left out; its glass then
/// draws nothing, rather than its mask uncut (J-8077: a blur where the shader made the window
/// clear).
#[test]
fn a_mask_takes_no_windows_place_in_the_budget() {
    let area = {
        let b = bounds(&mesh());
        (b.width() * b.height()) as u64
    };
    let limits = UserBudgetLimits {
        weight: 2 * area * 26,
        ..UserBudgetLimits::PRODUCT
    };
    let mut ops = vec![
        glass(1, mesh(), vec![whole()]),
        window(1, mesh()),
        window(2, mesh()),
    ];
    let mut budget = UserBudget::with_limits(200 * 100, limits);
    let drawn = resolve_user_draws(&mut ops, whole(), &mut budget, |_| Some(CHEAP));
    assert_eq!(drawn, [key(1), key(2)], "both windows");
    let (masks, sizes) = resolved(&mut ops, &mut budget);
    assert!(masks.is_empty() && sizes.is_empty(), "{masks:?}");
    assert!(draws_nothing(&ops[0]), "{:?}", ops[0]);
}

/// A mask counts all that its surface may shade on the scene, whatever part of it is damaged:
/// a glass past the budget whole is past it too in a frame that damaged a corner of it, which
/// would show the blur in that corner alone.
#[test]
fn a_mask_counts_its_whole_surface_whatever_the_damage() {
    let area = {
        let b = bounds(&mesh());
        (b.width() * b.height()) as u64
    };
    for (weight, draws) in [(area * 26, true), (area * 26 - 1, false)] {
        for damage in [whole(), rect(10, 20, 12, 22)] {
            let limits = UserBudgetLimits {
                weight,
                ..UserBudgetLimits::PRODUCT
            };
            let mut ops = vec![glass(1, mesh(), vec![damage])];
            let mut budget = UserBudget::with_limits(200 * 100, limits);
            let (masks, _) = resolved(&mut ops, &mut budget);
            assert_eq!(masks.len(), usize::from(draws), "{weight} {damage:?}");
            assert_eq!(!draws_nothing(&ops[0]), draws, "{weight} {damage:?}");
        }
    }
}

/// A glass draws nothing, and leases no image, whose shader has no ready pipeline, whose
/// surface lies off the scene, or no part of which is damaged; the next one still draws.
#[test]
fn a_glass_without_a_mask_to_draw_draws_nothing() {
    let off = MeshDraw {
        surface: MeshSurface::flat(Rect::from_edges(300.0, 20.0, 340.0, 30.0).unwrap()),
        ..mesh()
    };
    let mut ops = vec![
        glass(9, mesh(), vec![whole()]),
        glass(1, off, vec![whole()]),
        glass(1, mesh(), vec![rect(100, 0, 200, 100)]),
        glass(1, mesh(), vec![whole()]),
    ];
    let mut budget = UserBudget::new(200 * 100);
    let (masks, sizes) = resolved(&mut ops, &mut budget);
    assert_eq!((masks.len(), sizes.len(), budget.draws()), (1, 1, 1));
    for op in &ops[..3] {
        assert!(draws_nothing(op), "{op:?}");
    }
    assert!(matches!(&ops[3], DrawOp::MeshGlass { mask: IMAGE, .. }));
}

/// Without an image to draw the mask in (the pool's budget is full) the glass draws nothing and
/// the frame goes on; an error (a lost device) ends the frame.
#[test]
fn a_mask_without_an_image_leaves_no_glass_and_an_error_ends_the_frame() {
    let mut ops = vec![glass(1, mesh(), vec![whole()])];
    let mut budget = UserBudget::new(200 * 100);
    let masks = resolve_shaded_masks(
        &mut ops,
        scene(),
        &mut budget,
        |_| Some(CHEAP),
        |_| Ok::<_, Infallible>(None),
    )
    .unwrap();
    assert!(masks.is_empty() && draws_nothing(&ops[0]), "{:?}", ops[0]);

    let mut ops = vec![glass(1, mesh(), vec![whole()])];
    let lost = resolve_shaded_masks(
        &mut ops,
        scene(),
        &mut budget,
        |_| Some(CHEAP),
        |_| Err("lost"),
    );
    assert_eq!(lost, Err("lost"));
}
