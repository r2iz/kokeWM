// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: the draws of a user's shader (ABI v1's blocks, bindings 0 and 1, the fallback) and the
//! frame's resolution of its user draws (the lookup, the cap).

use koke_geom::{Buffer, Framebuffer, Homography, Point, Rect, Size, Transform};
use koke_gpu::{Blend, Filter as GpuFilter, Geometry};

use super::super::{Draw, Ndc, PipelineKind, Push, SceneDraws, Source};
use super::{UserPush, drawn_area, resolve_user_draws};
use crate::backdrop::{BackdropKey, Backdrops, Drawable};
use crate::ops::{
    BackdropEffect, CornerRadii, DrawOp, Filter, MeshDraw, MeshSurface, PlaneDraw, PlanePlace,
    Premultiplied, Sampling, UserDraw, UserSecond, UserSurface, UserValues,
};
use crate::user_budget::{UserBudget, UserBudgetLimits, UserShaderCost};
use crate::user_lookup::{MAX_USER_DRAWS, UserDrawKey};
use crate::validated_spirv::UserVertex;

fn scene() -> Size<i32, Framebuffer> {
    Size::new(200, 100).unwrap()
}

fn sampling() -> Sampling {
    Sampling {
        src: Rect::from_edges(0.0, 0.0, 20.0, 10.0).unwrap(),
        uv_transform: Transform::Normal,
        y_invert: false,
    }
}

fn plane() -> PlaneDraw {
    PlaneDraw {
        sampling: sampling(),
        place: PlanePlace {
            plane: Rect::from_edges(10.0, 20.0, 50.0, 40.0).unwrap(),
            transform: Homography::identity(),
            radii: CornerRadii([2.0; 4]),
        },
        tint: Premultiplied([0.5; 4]),
        filter: Filter::Linear,
        color: Default::default(),
    }
}

fn mesh() -> MeshDraw {
    MeshDraw {
        sampling: sampling(),
        surface: MeshSurface::flat(Rect::from_edges(10.0, 20.0, 50.0, 30.0).unwrap()),
        size: Size::new(40.0, 10.0).unwrap(),
        radii: CornerRadii([0.0; 4]),
        tint: Premultiplied([1.0; 4]),
        filter: Filter::Nearest,
        adapt: None,
    }
}

fn key(n: u8, vertex: UserVertex) -> UserDrawKey {
    UserDrawKey {
        shader: [n; 32],
        vertex,
    }
}

fn user(surface: UserSurface, second: UserSecond<u32>) -> DrawOp<u32> {
    let vertex = surface.vertex();
    let statics = [1.0, 2.0];
    let animated = [3.0, 4.0];
    DrawOp::User {
        tex: 7,
        second,
        draw: UserDraw {
            pipeline: key(1, vertex),
            surface,
            time: 0.25,
            scale: 1.5,
            size: [60.0, 30.0, 40.0, 20.0],
            values: UserValues::packed(&statics, &animated, vertex).unwrap(),
        },
        damage: vec![Rect::from_size(scene())],
    }
}

fn draws_of(op: &DrawOp<u32>, users: bool, drawable: Option<Drawable>) -> Vec<Draw> {
    let draws = SceneDraws {
        target: Ndc::new(scene()),
        full: Rect::from_size(scene()),
        drawable: |_: &BackdropKey| drawable.clone(),
        texture_size: |_: &u32| Size::<i32, Buffer>::new(20, 10).unwrap(),
        opaque: true,
        users,
    };
    draws.of(std::slice::from_ref(op), 0)
}

fn floats_at(bytes: &[u8], at: usize, n: usize) -> Vec<f32> {
    bytes[at..at + 4 * n]
        .chunks(4)
        .map(|b| f32::from_ne_bytes(b.try_into().unwrap()))
        .collect()
}

/// ABI v1 on a plane: `plane.frag`'s 152 bytes, alignment to 160, `koke_tpsx` (time, 0,
/// scale, 0), `koke_size`, then the static values and the animated ones in `p[4]`: 256 bytes.
#[test]
fn a_user_plane_draws_the_planes_quad_with_the_abi_v1_block() {
    let op = user(UserSurface::Plane(plane()), UserSecond::Clear);
    let [draw] = &draws_of(&op, true, None)[..] else {
        panic!("one draw");
    };
    assert_eq!(draw.pipeline, PipelineKind::User(key(1, UserVertex::Plane)));
    let [plain] = &draws_of(
        &DrawOp::Plane {
            tex: 7,
            draw: plane(),
            damage: vec![Rect::from_size(scene())],
        },
        true,
        None,
    )[..] else {
        panic!("one draw");
    };
    assert_eq!(draw.scissor, plain.scissor, "the plane's quad");
    let bytes = draw.push.bytes();
    assert_eq!(bytes.len(), 256);
    assert_eq!(&bytes[..152], &plain.push.bytes()[..], "plane.frag's block");
    assert_eq!(&bytes[152..160], &[0; 8]);
    assert_eq!(
        floats_at(&bytes, 160, 4),
        [0.25, 0.0, 1.5, 0.0],
        "koke_tpsx"
    );
    assert_eq!(
        floats_at(&bytes, 176, 4),
        [60.0, 30.0, 40.0, 20.0],
        "koke_size"
    );
    let mut p = vec![1.0, 2.0, 3.0, 4.0];
    p.resize(16, 0.0);
    assert_eq!(
        floats_at(&bytes, 192, 16),
        p,
        "static first, animated after"
    );
    assert_eq!(
        draw.source,
        Some(Source::OpTexture {
            op: 0,
            filter: GpuFilter::Linear
        })
    );
    assert_eq!(draw.second, Some(Source::Blank));
}

/// ABI v1 on a mesh: `mesh.vert`'s 240 bytes, then `p0`: 256 bytes.
#[test]
fn a_user_mesh_draws_the_meshs_grid_with_the_abi_v1_block() {
    let op = user(UserSurface::Mesh(mesh()), UserSecond::Clear);
    let [draw] = &draws_of(&op, true, None)[..] else {
        panic!("one draw");
    };
    let k = key(1, UserVertex::Mesh);
    assert_eq!(draw.pipeline, PipelineKind::User(k));
    assert_eq!(k.geometry(), Geometry::Grid { cols: 32, rows: 32 });
    assert_eq!(PipelineKind::User(k).blend(), Blend::PremultipliedOver);
    assert_eq!(
        PipelineKind::User(k).vertex_spirv(),
        PipelineKind::Mesh.vertex_spirv()
    );
    let Push::User(UserPush::Mesh { mesh: block, .. }) = draw.push else {
        panic!("a mesh's block: {draw:?}");
    };
    let bytes = draw.push.bytes();
    assert_eq!(bytes.len(), 256);
    assert_eq!(&bytes[..240], &block.bytes()[..], "mesh.vert's block");
    assert_eq!(floats_at(&bytes, 240, 4), [1.0, 2.0, 3.0, 4.0], "p0");
}

/// Binding 1: the old content's texture, the backdrop where the frame draws it, else (and
/// for nothing) the transparent 1×1 image.
#[test]
fn binding_1_reads_the_second_texture_the_backdrop_or_the_blank() {
    let mut backdrops = Backdrops::new();
    let mut list = crate::plan::DisplayList::<u32>::default();
    let key = list.capture(
        &mut backdrops,
        scene(),
        Rect::from_size(scene()),
        BackdropEffect::Copy,
    );
    let drawable = Drawable {
        area: Rect::from_size(scene()),
        blur: None,
    };
    let second = |second: UserSecond<u32>, drawable: Option<Drawable>| {
        let op = user(UserSurface::Plane(plane()), second);
        draws_of(&op, true, drawable)[0].second
    };
    assert_eq!(
        second(UserSecond::Texture(8), None),
        Some(Source::OpNewTexture {
            op: 0,
            filter: GpuFilter::Linear
        })
    );
    assert_eq!(
        second(UserSecond::Backdrop(key.clone()), Some(drawable)),
        Some(Source::Backdrop { op: 0 })
    );
    assert_eq!(second(UserSecond::Backdrop(key), None), Some(Source::Blank));
    assert_eq!(second(UserSecond::Clear, None), Some(Source::Blank));
}

/// Outside the scene's passes (the cursor's, a layer's) a user draw draws its fallback: the
/// window's built-in plane or mesh.
#[test]
fn outside_the_scene_a_user_draw_draws_its_fallback() {
    for (surface, built_in) in [
        (UserSurface::Plane(plane()), PipelineKind::Plane),
        (UserSurface::Mesh(mesh()), PipelineKind::Mesh),
    ] {
        let op = user(surface, UserSecond::Clear);
        let draws = draws_of(&op, false, None);
        assert_eq!(draws.len(), 1);
        assert_eq!(draws[0].pipeline, built_in);
        assert_eq!(draws[0].second, None);
    }
}

/// The frame's resolution: a user draw whose pipeline the lookup does not hold draws its
/// fallback, as do those past the first [`MAX_USER_DRAWS`] that it does.
#[test]
fn user_draws_without_a_pipeline_or_past_the_cap_draw_their_fallbacks() {
    let mut ops: Vec<DrawOp<u32>> = (0..=MAX_USER_DRAWS + 1)
        .map(|_| user(UserSurface::Plane(plane()), UserSecond::Clear))
        .collect();
    let DrawOp::User { draw, .. } = &mut ops[0] else {
        unreachable!();
    };
    draw.pipeline = key(2, UserVertex::Plane);
    let mut budget = budget();
    resolve_user_draws(&mut ops, Rect::from_size(scene()), &mut budget, |k| {
        (k.shader == [1; 32]).then_some(CHEAP)
    });
    assert!(
        matches!(&ops[0], DrawOp::Plane { tex: 7, draw, .. } if *draw == plane()),
        "no pipeline: {:?}",
        ops[0]
    );
    let users = ops
        .iter()
        .filter(|op| matches!(op, DrawOp::User { .. }))
        .count();
    assert_eq!(users, MAX_USER_DRAWS);
    assert!(
        matches!(ops.last(), Some(DrawOp::Plane { .. })),
        "past the cap"
    );
}

/// A cheap shader's cost.
const CHEAP: UserShaderCost = UserShaderCost {
    instructions: 10,
    samples: 1,
};

/// The product's budget for the test scene.
fn budget() -> UserBudget {
    UserBudget::new(200 * 100)
}

/// G5's common budget (CX2-11): a user draw counts its physical area within its damage and
/// the scene (the plane's bounds and a pixel around them: 42 × 22 here), and those the budget
/// refuses, in order, draw their fallbacks; one without damage draws nothing and never counts
/// (J-7252).
#[test]
fn the_common_budget_counts_each_drawn_area_in_order() {
    let op = || user(UserSurface::Plane(plane()), UserSecond::Clear);
    let undamaged = || {
        let mut op = op();
        if let DrawOp::User { damage, .. } = &mut op {
            damage.clear();
        }
        op
    };
    // 2 planes of 924 px fit an area of 1,848 (no more), whatever comes undamaged between.
    let limits = UserBudgetLimits {
        output_areas: 1,
        ..UserBudgetLimits::PRODUCT
    };
    let mut ops: Vec<DrawOp<u32>> = vec![op(), undamaged(), undamaged(), op(), op()];
    let mut budget = UserBudget::with_limits(2 * 924, limits);
    resolve_user_draws(&mut ops, Rect::from_size(scene()), &mut budget, |_| {
        Some(CHEAP)
    });
    let kinds: Vec<bool> = ops
        .iter()
        .map(|op| matches!(op, DrawOp::User { .. }))
        .collect();
    assert_eq!(kinds, [true, true, true, true, false]);
    assert_eq!(budget.draws(), 2);

    // Half the plane's damage, half its area: the weight 462 × (N + 16·S) is the limit.
    let mut half = op();
    if let DrawOp::User { damage, .. } = &mut half {
        *damage = vec![Rect::from_edges(0, 0, 30, 100).unwrap()];
    }
    let exact = UserBudgetLimits {
        weight: 462 * 26,
        ..UserBudgetLimits::PRODUCT
    };
    let mut ops = vec![half.clone(), half];
    let mut budget = UserBudget::with_limits(200 * 100, exact);
    resolve_user_draws(&mut ops, Rect::from_size(scene()), &mut budget, |_| {
        Some(CHEAP)
    });
    assert!(matches!(ops[0], DrawOp::User { .. }));
    assert!(matches!(ops[1], DrawOp::Plane { .. }));
}

/// J-7397: the pipelines of the draws the budget let through come back, for the app's trials
/// and watch; a refused draw's and an undamaged one's (it shades no pixel) do not.
#[test]
fn the_draws_the_budget_let_through_come_back() {
    let op = |n: u8, damaged: bool| {
        let mut op = user(UserSurface::Plane(plane()), UserSecond::Clear);
        if let DrawOp::User { draw, damage, .. } = &mut op {
            draw.pipeline = key(n, UserVertex::Plane);
            if !damaged {
                damage.clear();
            }
        }
        op
    };
    let limits = UserBudgetLimits {
        output_areas: 1,
        ..UserBudgetLimits::PRODUCT
    };
    let mut ops: Vec<DrawOp<u32>> = vec![op(1, true), op(2, false), op(3, true)];
    let mut budget = UserBudget::with_limits(924, limits);
    let drawn = resolve_user_draws(&mut ops, Rect::from_size(scene()), &mut budget, |_| {
        Some(CHEAP)
    });
    assert_eq!(drawn, [key(1, UserVertex::Plane)]);
}

/// The user values: the static ones first, then the animated ones, the rest 0; at most 16 on
/// a plane and 4 on a mesh.
#[test]
fn user_values_pack_static_first_within_the_kinds_count() {
    let values = UserValues::packed(&[1.0], &[2.0, 3.0], UserVertex::Plane).unwrap();
    assert_eq!(&values.get()[..4], &[1.0, 2.0, 3.0, 0.0]);
    assert!(UserValues::packed(&[0.0; 10], &[0.0; 6], UserVertex::Plane).is_some());
    assert!(UserValues::packed(&[0.0; 10], &[0.0; 7], UserVertex::Plane).is_none());
    assert!(UserValues::packed(&[0.0; 2], &[0.0; 2], UserVertex::Mesh).is_some());
    assert!(UserValues::packed(&[0.0; 2], &[0.0; 3], UserVertex::Mesh).is_none());
}

/// Binding 1 of a user's shader on a bent surface reads nothing (m7-plan 4.7: a bent layer
/// has no backdrop): a backdrop the frame draws is still the transparent 1×1 image there.
#[test]
fn binding_1_of_a_bent_surface_reads_no_backdrop() {
    let mut backdrops = Backdrops::new();
    let mut list = crate::plan::DisplayList::<u32>::default();
    let key = list.capture(
        &mut backdrops,
        scene(),
        Rect::from_size(scene()),
        BackdropEffect::Copy,
    );
    let drawable = Drawable {
        area: Rect::from_size(scene()),
        blur: None,
    };
    let op = user(UserSurface::Mesh(mesh()), UserSecond::Backdrop(key));
    let draws = draws_of(&op, true, Some(drawable));
    assert_eq!(draws.len(), 1);
    assert_eq!(draws[0].second, Some(Source::Blank));
}

/// A user's shader samples its window with a plain sampler (the shared layout): a YCbCr
/// plane, which only `DrawOp::TextureYuv`'s immutable sampler reads, draws its fallback.
#[test]
fn a_user_draw_of_a_ycbcr_plane_draws_its_fallback() {
    use koke_color::ycbcr::{CodeDepth, YcbcrCoefficients, YcbcrModel, YcbcrRange};
    use koke_color::{
        BufferFormat, ImageDescription, NamedPrimaries, ParametricParams, PrimariesParam,
        Representation, SurfaceColorState, SurfaceDecode, Tf,
    };
    let yuv = SurfaceDecode::from_state(&SurfaceColorState {
        description: Some(
            ImageDescription::parametric(ParametricParams {
                tf: Some(Tf::St2084Pq),
                primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
                ..Default::default()
            })
            .unwrap(),
        ),
        representation: Representation {
            ycbcr: Some(YcbcrModel::new(
                YcbcrCoefficients::Bt2020,
                YcbcrRange::Limited,
            )),
            ..Representation::default()
        },
        format: BufferFormat::Ycbcr420(CodeDepth::Bits10),
    })
    .unwrap();
    let mut draw = plane();
    draw.color = crate::ops::TextureColor::decoded(yuv, None);
    assert!(draw.color.ycbcr().is_some());
    let mut ops = vec![user(UserSurface::Plane(draw), UserSecond::Clear)];
    resolve_user_draws(&mut ops, Rect::from_size(scene()), &mut budget(), |_| {
        Some(CHEAP)
    });
    assert!(
        matches!(&ops[0], DrawOp::Plane { .. }),
        "the fallback: {:?}",
        ops[0]
    );
}

/// The area the budget counted for a mesh before CX15-2: its bounds (rounded out) within the
/// damage and the scene.
fn hull_area(mesh: &MeshDraw, damage: Rect<i32, Framebuffer>) -> u64 {
    let bounds = mesh.bounds().unwrap().round_out().unwrap();
    let r = bounds
        .intersection(&damage)
        .unwrap()
        .intersection(&Rect::from_size(scene()))
        .unwrap();
    u64::from(r.width().unsigned_abs()) * u64::from(r.height().unsigned_abs())
}

/// CX15-2: a mesh folded over itself shades its folded part more than once (its grid's
/// cells overlap, and no face is culled): a patch folded in half down its middle (rows of
/// control points at y 10, 110, 110, 10: the surface runs down to y 85 and back) counts both
/// layers, more than its bounds.
#[test]
fn a_folded_mesh_counts_each_layer_of_its_fold() {
    let mut folded = mesh();
    let ys = [10.0, 110.0, 110.0, 10.0];
    folded.surface = MeshSurface::Bezier(std::array::from_fn(|k| {
        let (i, j) = (k % 4, k / 4);
        Point::new(20.0 + 100.0 * i as f64 / 3.0, ys[j])
    }));
    folded.size = Size::new(100.0, 75.0).unwrap();
    let damage = Rect::from_size(scene());
    let area = drawn_area(&UserSurface::Mesh(folded), &[damage], damage);
    let hull = hull_area(&folded, damage);
    // Two layers of 100 × 75 px each, at the least.
    assert!(area >= 2 * 100 * 75, "{area} for a fold of two layers");
    assert!(area > hull, "{area} not above the bounds' {hull}");
}

/// CX15-2: a mesh that does not fold counts as before, its bounds.
#[test]
fn a_flat_mesh_counts_its_bounds_as_before() {
    let flat = mesh();
    let damage = Rect::from_size(scene());
    let half = Rect::from_edges(0, 0, 30, 100).unwrap();
    for damage in [damage, half] {
        assert_eq!(
            drawn_area(
                &UserSurface::Mesh(flat),
                &[damage],
                Rect::from_size(scene())
            ),
            hull_area(&flat, damage)
        );
    }
}

/// CP-M7-5 verify (CX15-2): a mesh mirrored left to right (its control points' columns in the
/// reverse order: every cell flipped, none folded across its diagonal) shades each pixel once,
/// and counts its bounds as the flat one does, not twice.
#[test]
fn a_mirrored_mesh_counts_its_bounds_once() {
    let mut mirrored = mesh();
    mirrored.surface = MeshSurface::Bezier(std::array::from_fn(|k| {
        let (i, j) = (k % 4, k / 4);
        Point::new(120.0 - 100.0 * i as f64 / 3.0, 10.0 + 25.0 * j as f64)
    }));
    mirrored.size = Size::new(100.0, 75.0).unwrap();
    let damage = Rect::from_size(scene());
    assert_eq!(
        drawn_area(&UserSurface::Mesh(mirrored), &[damage], damage),
        hull_area(&mirrored, damage)
    );
}
