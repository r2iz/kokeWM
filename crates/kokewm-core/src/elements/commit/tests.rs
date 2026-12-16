// SPDX-License-Identifier: GPL-3.0-or-later
//! The bits an element's commit takes (judgment-log 146.1): over each type's neighbourhood
//! they tell apart exactly what the old commit's Debug text did ([`assert_drawn_bits`]), no
//! value's bits are a prefix of another's, and each leaf of what is drawn is fed.

use koke_color::{AdaptKind, TargetGamut};
use koke_geom::{Affine2, GlobalLogical, Homography, OutputPhysical, Point, Rect, Size};
use koke_render::ops::{BlendMode, TextureColor};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::{Physical, Rectangle};

use super::oracle::{
    F32_POOL, F64_POOL, Moved, adaptation, assert_drawn_bits, assert_feeds_like_debug,
    old_debug_commit, stream,
};
use super::{DebugText, commit_of};
use crate::elements::effect::{
    GlassBlur, GradientFill, GradientLine, MeshEffect, MeshPart, MeshShape, PlaneEffect, Radii,
    RoundedArea, SdfShape, ShapePlace, UserBinding, UserShade,
};
use crate::elements::scene::PostWarp;

type Area = Rect<f64, OutputPhysical>;

#[test]
fn a_float_is_fed_by_its_bits_which_its_shortest_text_tells_apart() {
    let f64s: Vec<f64> = F64_POOL
        .into_iter()
        .chain(F64_POOL.into_iter().flat_map(|x| x.moved()))
        .collect();
    assert_feeds_like_debug(&f64s);
    let f32s: Vec<f32> = F32_POOL
        .into_iter()
        .chain(F32_POOL.into_iter().flat_map(|x| x.moved()))
        .collect();
    assert_feeds_like_debug(&f32s);
    assert_ne!(stream(&0.0f64), stream(&-0.0f64));
    assert_eq!(stream(&1.5f64), 1.5f64.to_bits().to_ne_bytes());
    // Two NaNs of other payloads feed other bits (one redraw too many), where the old text
    // read "NaN" for both.
    let other_nan = f64::from_bits(f64::NAN.to_bits() ^ 1);
    assert_ne!(stream(&f64::NAN), stream(&other_nan));
    assert_eq!(old_debug_commit(&f64::NAN), old_debug_commit(&other_nan));
}

#[test]
fn integers_flags_and_their_sequences_are_fed_whole() {
    for base in [0u64, 1, u64::MAX] {
        assert_drawn_bits(&base);
    }
    assert_drawn_bits(&-3i64);
    assert_drawn_bits(&7u8);
    assert_drawn_bits(&(17u32, 9u32));
    assert_drawn_bits(&true);
    assert_drawn_bits(&[[1i64, -2, 3]; 3]);
    assert_drawn_bits(&(Some(3u64), None::<u64>));
    assert_drawn_bits(&(None::<u64>, Some(3u64)));
    assert_drawn_bits(&(None::<u64>, None::<u64>));
    assert_drawn_bits(&(Vec::<u64>::new(), vec![4u64]));
    assert_drawn_bits(&(vec![4u64, 5], Vec::<u64>::new()));
}

#[test]
fn geometry_is_fed_by_what_its_debug_prints() {
    assert_drawn_bits(&Point::<f64, OutputPhysical>::sample());
    assert_drawn_bits(&Size::<f64, OutputPhysical>::sample());
    assert_drawn_bits(&Area::sample());
    assert_drawn_bits(&Some(Area::sample()));
    assert_drawn_bits(&None::<Area>);
    assert_drawn_bits(&vec![Area::sample()]);
    assert_drawn_bits(&Vec::<Area>::new());
    assert_drawn_bits(&Homography::<OutputPhysical, OutputPhysical>::sample());
    assert_drawn_bits(&Homography::<OutputPhysical, OutputPhysical>::identity());
    assert_drawn_bits(&Affine2::<OutputPhysical>::sample());
    assert_drawn_bits(&Color32F::sample());
    assert_drawn_bits(&Rectangle::<i32, Physical>::sample());
    assert_drawn_bits(&CommitCounter::sample());
    assert_drawn_bits(&BlendMode::sample());
}

/// Codex's CPU-1: an id is fed by its Debug text (its number, never reused until it wraps), not
/// by its `Hash` (its allocation's address, which the next id may take once it is dropped).
#[test]
fn an_id_is_fed_by_its_debug_text() {
    let id = Id::new();
    for id in [id.clone(), id.namespaced(9)] {
        let mut text = format!("{id:?}").into_bytes();
        text.push(0xff);
        assert_eq!(stream(&id), text);
        assert_eq!(commit_of(&id), old_debug_commit(&id));
    }
    assert_drawn_bits(&id);
    assert_drawn_bits(&Some(id.clone()));
    assert_drawn_bits(&(CommitCounter::sample(), Some(id)));
}

#[test]
fn the_debug_feed_commits_as_the_old_text_did() {
    let decode = koke_color::SurfaceDecode::sample();
    assert_eq!(commit_of(&DebugText(&decode)), old_debug_commit(&decode));
    let shape = SdfShape::sample();
    assert_eq!(commit_of(&DebugText(&shape)), old_debug_commit(&shape));
}

#[test]
fn each_shape_feeds_all_it_draws() {
    let area = RoundedArea::sample();
    let color = Color32F::sample();
    let shapes = [
        SdfShape::Fill { area, color },
        SdfShape::Border {
            area,
            width: 2.5,
            color,
        },
        SdfShape::sample(),
        SdfShape::Shadow {
            area,
            sigma: 4.5,
            color,
            cutout: None,
        },
        SdfShape::Segment {
            from: Point::sample(),
            to: Point::new(30.25, 12.5),
            width: 1.75,
            color,
        },
    ];
    for shape in shapes {
        assert_drawn_bits(&shape);
        // As the decorations' shapes and the cube's fills take it (`ui.rs`, `cube.rs`), and
        // the overlay's alone.
        assert_drawn_bits(&(shape, ShapePlace::sample()));
        assert_drawn_bits(&(shape, ShapePlace::identity()));
    }
    assert_drawn_bits(&RoundedArea::sample());
    assert_drawn_bits(&Radii::sample());
    assert_drawn_bits(&ShapePlace::sample());
    assert_drawn_bits(&ShapePlace::identity());
}

#[test]
fn a_plane_feeds_its_area_map_tint_and_color() {
    let colors = [
        TextureColor::BLEND_SPACE,
        TextureColor::sample(),
        TextureColor::decoded(koke_color::SurfaceDecode::sample(), None),
        TextureColor::adapted(
            adaptation(AdaptKind::ClampOnly, 1.5, TargetGamut::Bt709).expect("a clamp"),
        ),
    ];
    for color in colors {
        let effect = PlaneEffect {
            color,
            ..PlaneEffect::sample()
        };
        assert_drawn_bits(&effect);
        // As the decorations' planes take it (`ui.rs`: what the texture shows, then how).
        assert_drawn_bits(&(0x5eed_u64, effect));
    }
}

#[test]
fn a_mesh_feeds_its_surface_and_all_it_draws_it_with() {
    let bezier = MeshShape::Bezier(std::array::from_fn(|i| {
        Point::new(i as f64 * 1.5, 40.0 - i as f64 * 0.25)
    }));
    for shape in [MeshShape::sample(), bezier] {
        for adapt in [None, Some(koke_color::OutputAdapt::sample())] {
            let effect = MeshEffect {
                shape,
                adapt,
                ..MeshEffect::sample()
            };
            assert_drawn_bits(&effect);
            // As the bent glass takes it (`aero/bent.rs`).
            assert_drawn_bits(&(CommitCounter::sample(), effect, GlassBlur::sample()));
        }
    }
    assert_drawn_bits(&MeshPart::sample());
}

#[test]
fn a_users_shader_feeds_its_pipeline_and_values() {
    for second in [UserBinding::Clear, UserBinding::Old, UserBinding::Backdrop] {
        let shade = UserShade {
            second,
            ..UserShade::sample()
        };
        assert_drawn_bits(&shade);
        // As `plane::shade_commit` takes it.
        assert_drawn_bits(&(CommitCounter::sample(), shade));
    }
}

#[test]
fn a_glass_and_a_gradient_feed_all_they_draw() {
    assert_drawn_bits(&GlassBlur::sample());
    let lines = [
        GradientLine::sample(),
        GradientLine::Linear {
            from: Point::sample(),
            to: Point::new(30.0, -4.5),
        },
    ];
    for line in lines {
        assert_drawn_bits(&line);
        assert_drawn_bits(&GradientFill {
            line,
            ..GradientFill::sample()
        });
    }
    assert_drawn_bits(&GradientFill {
        stops: vec![],
        ..GradientFill::sample()
    });
}

#[test]
fn a_warp_feeds_its_kind_and_numbers() {
    let zoom = PostWarp::Zoom {
        center: Point::<f64, GlobalLogical>::sample(),
        factor: 2.5,
        nearest: true,
    };
    for warp in [PostWarp::sample(), zoom] {
        assert_drawn_bits(&warp);
        assert_drawn_bits(&(Some(warp), 9u64));
    }
    assert_drawn_bits(&(None::<PostWarp>, 9u64));
}

/// The other inputs of `commit_of` as their call sites build them (the glass's, the fill's
/// and the faces' own are in their modules' tests).
#[test]
fn the_call_sites_inputs_feed_like_their_text() {
    // A blended element (`aero/blend.rs`), a bent glass's mask (`scene.rs`), a kept glass
    // (`aero/glass.rs`), the cube's background (`cube.rs`).
    assert_drawn_bits(&(CommitCounter::sample(), BlendMode::Multiply));
    assert_drawn_bits(&(CommitCounter::sample(), 41u64));
    assert_drawn_bits(&(CommitCounter::sample(), 3u64, false));
    assert_drawn_bits(&Color32F::sample());
    // A layer on a face (`cube.rs`) and a declared mode's node (`declared.rs`).
    let homography = Homography::<OutputPhysical, OutputPhysical>::sample();
    let tint = [0.5f32, 0.25, 0.75, 1.0];
    assert_drawn_bits(&(17u64, homography, tint, Area::sample(), Some(5usize)));
    assert_drawn_bits(&(
        1u8,
        17u64,
        Area::sample(),
        homography,
        Area::sample(),
        tint,
        None::<usize>,
    ));
    // A fill cut around the client (`aero/fill.rs`'s `around_client`) and one moved into a
    // bent layer (its `with_layer_commit`).
    assert_drawn_bits(&(CommitCounter::sample(), vec![Area::sample()]));
    assert_drawn_bits(&(
        CommitCounter::sample(),
        [1i64, 2, 3, 4],
        [5i64, 6, 7, 8],
        [[9i64, 10, 11]; 3],
        (2u8, [12i64, 13, 14, 15]),
        Some([16i64, 17, 18, 19]),
        vec![[20i64, 21, 22, 23]],
    ));
}
