// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 of the Aero calls as koke-render's: a glass's region, context and filter under the
//! eight transforms, its draw limited to what its blur draws, the fills' geometry mapped as
//! the shape is, and what a blend mixes.

use koke_geom::{Framebuffer, OutputPhysical, Point, Rect};
use koke_render::ops::{BackdropEffect, BlendMode, DrawOp, Paint, Premultiplied};
use koke_render::reference::RefFrame;
use smithay::utils::{Buffer, Physical, Rectangle, Transform};

use super::*;
use crate::elements::effect::{GradientFill, GradientLine, Radii, RoundedArea, ShapePlace};
use crate::vk_smithay::frame_ops::{FrameSpace, TextureFilters, TextureInfo};

const TRANSFORMS: [Transform; 8] = [
    Transform::Normal,
    Transform::_90,
    Transform::_180,
    Transform::_270,
    Transform::Flipped,
    Transform::Flipped90,
    Transform::Flipped180,
    Transform::Flipped270,
];

/// An output of 100 × 60 px as shown (its mode turned by `t`).
fn space(t: Transform) -> FrameSpace {
    let shown = smithay::utils::Size::<i32, Physical>::from((100, 60));
    FrameSpace {
        output_size: t.invert().transform_size(shown),
        render_transform: t.invert(),
    }
}

fn phys(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

fn blur(region: Rectangle<i32, Physical>) -> GlassBlur {
    GlassBlur {
        id: 0x1234_5678_9abc_def0,
        region,
        radius: 12.0,
        saturation: 1.5,
        multiply: [0.5; 4],
        epoch: 0,
    }
}

fn area(l: f64, t: f64, r: f64, b: f64) -> RoundedArea {
    RoundedArea {
        rect: Rect::<f64, OutputPhysical>::from_edges(l, t, r, b).expect("a box"),
        radii: Radii([4.0; 4]),
    }
}

#[test]
fn a_glass_lands_where_the_output_shows_it_with_its_filter_and_seed() {
    let region = phys(10, 5, 30, 20);
    for t in TRANSFORMS {
        let s = space(t);
        let g = glass(&s, &blur(region)).expect("on the output");
        assert_eq!(g.region, s.capture_region(region), "{t:?}");
        assert_eq!(g.region.width() * g.region.height(), 600, "{t:?}");
        assert_eq!(g.id.0, 0x1234_5678_9abc_def0);
        assert_eq!(g.filter.radius(), 12.0);
        assert_eq!(g.filter.saturation(), 1.5);
        assert_eq!(g.filter.multiply(), Premultiplied([0.5; 4]));
        assert_eq!(g.filter.seed(), 0x1234_5678 ^ 0x9abc_def0);
    }
    assert!(glass(&space(Transform::Normal), &blur(phys(200, 0, 10, 10))).is_none());
    // The context follows the output's transform and size (and the render epoch:
    // `a_glass_s_context_holds_its_render_epoch`), nothing else.
    let normal = context(&space(Transform::Normal), 0);
    assert_eq!(normal, context(&space(Transform::Normal), 0));
    assert_ne!(normal, context(&space(Transform::_90), 0));
    let bigger = FrameSpace {
        output_size: (120, 60).into(),
        ..space(Transform::Normal)
    };
    assert_ne!(normal, context(&bigger, 0));
}

/// Judgment-log 134 (J-10045): a glass's blur is kept under the render epoch its frame draws
/// at, so that no blur kept before an invalidation of the render state (a render error, a
/// color or mode change) is reused or drawn kept after it: the same glass at another epoch has
/// another context, at the same epoch the same.
#[test]
fn a_glass_s_context_holds_its_render_epoch() {
    let s = space(Transform::Normal);
    let region = phys(10, 5, 30, 20);
    let at = |epoch: u64| {
        glass(
            &s,
            &GlassBlur {
                epoch,
                ..blur(region)
            },
        )
        .expect("on the output")
        .context
    };
    assert_eq!(at(3), at(3));
    assert_ne!(at(3), at(4), "another render epoch");
    assert_ne!(at(0), at(1));
    assert_eq!(at(7), context(&s, 7));
}

#[test]
fn what_changed_below_is_mapped_and_clipped() {
    for t in TRANSFORMS {
        let s = space(t);
        let b = below(&s, &[phys(90, 50, 20, 20), phys(200, 200, 5, 5)]);
        assert_eq!(b, vec![s.capture_region(phys(90, 50, 10, 10))], "{t:?}");
    }
}

#[test]
fn a_glass_draws_within_what_its_blur_draws() {
    let s = space(Transform::Normal);
    let mut reference = RefFrame::new(100, 60, koke_gpu::Fourcc::XRGB8888);
    let drawn = Rect::<i32, Framebuffer>::from_edges(10, 10, 40, 30).expect("a rect");
    let key = reference.capture(
        drawn,
        BackdropEffect::Blur(filter(&blur(phys(10, 10, 30, 20)))),
    );
    let a = area(5.0, 5.0, 50.0, 40.0);
    let dst = phys(5, 5, 45, 35);
    let op: DrawOp<()> = glass_draw(
        &s,
        &key,
        drawn,
        &a,
        &ShapePlace::identity(),
        dst,
        &[phys(0, 0, 45, 35)],
    )
    .expect("a draw");
    let DrawOp::Glass { damage, shape, .. } = &op else {
        panic!("{op:?}")
    };
    assert_eq!(damage, &vec![drawn]);
    assert_eq!(shape.rect.left(), 5.0);
    // Nothing of the damage within: no draw.
    let none: Option<DrawOp<()>> = glass_draw(
        &s,
        &key,
        drawn,
        &a,
        &ShapePlace::identity(),
        dst,
        &[phys(40, 0, 5, 5)],
    );
    assert!(none.is_none());
}

/// Judgment-log 145 (W2C-3 of the W2 review): a bent window's glass draws within its mesh's
/// bounds, under the eight transforms: damage in its read margin alone (past the mesh, where its
/// element's geometry reaches) draws nothing, so that its frame does not count it drawn; damage
/// on the mesh draws there alone.
#[test]
fn a_mesh_glass_draws_within_its_mesh() {
    use koke_geom::Affine2;

    use crate::elements::effect::{MeshEffect, MeshPart, MeshShape};
    use crate::vk_smithay::frame_ops::PlaneSource;

    let flat: [Point<f64, OutputPhysical>; 16] = std::array::from_fn(|k| {
        let (i, j) = ((k % 4) as f64, (k / 4) as f64);
        Point::new(20.0 + 10.0 * i, 10.0 + 10.0 * j)
    });
    let effect = MeshEffect {
        shape: MeshShape::Bezier(flat),
        map: Affine2::identity(),
        part: MeshPart::WHOLE,
        size: koke_geom::Size::new(30.0, 30.0).expect("a size"),
        radii: Radii::SQUARE,
        tint: [1.0; 4],
        adapt: None,
    };
    let mut reference = RefFrame::new(100, 60, koke_gpu::Fourcc::XRGB8888);
    let key = reference.capture(
        Rect::<i32, Framebuffer>::from_edges(0, 0, 60, 50).expect("a rect"),
        BackdropEffect::Blur(filter(&blur(phys(10, 0, 50, 50)))),
    );
    let dst = phys(0, 0, 100, 60);
    for t in TRANSFORMS {
        let s = space(t);
        let drawn = |damage: Rectangle<i32, Physical>| -> Vec<DrawOp<u32>> {
            let source = PlaneSource {
                tex: 7u32,
                info: TextureInfo::new((30, 30).into(), None, false),
                src: Rectangle::<f64, Buffer>::from_size((30.0, 30.0).into()),
                src_transform: Transform::Normal,
            };
            s.mesh(source, &effect, dst, &[damage], TextureFilters::default())
                .into_iter()
                .filter_map(|op| mesh_glass_draw(&key, op, None))
                .collect()
        };
        assert!(
            drawn(phys(80, 45, 15, 10)).is_empty(),
            "{t:?}: damage in the read margin alone"
        );
        let on = drawn(phys(25, 15, 10, 10));
        let [DrawOp::MeshGlass { damage, draw, .. }] = &on[..] else {
            panic!("{t:?}: {on:?}")
        };
        let bounds = draw
            .bounds()
            .expect("bounds")
            .round_out()
            .expect("whole px");
        assert!(
            !damage.is_empty() && damage.iter().all(|d| d.intersection(&bounds) == Some(*d)),
            "{t:?}: {damage:?} within {bounds:?}"
        );
    }
}

#[test]
fn a_gradient_is_mapped_with_its_shape() {
    let fill = GradientFill {
        line: GradientLine::Linear {
            from: Point::new(10.0, 20.0),
            to: Point::new(50.0, 20.0),
        },
        stops: vec![(0.0, [1.0, 0.0, 0.0, 1.0]), (1.0, [0.0, 0.0, 1.0, 0.5])],
    };
    for t in TRANSFORMS {
        let s = space(t);
        let map = s.physical_map().expect("a map");
        let op: DrawOp<()> = super::fill(
            &s,
            ResolvedFill::Gradient(&fill),
            &area(10.0, 10.0, 50.0, 30.0),
            &ShapePlace::identity(),
            phys(9, 9, 42, 22),
            &[phys(0, 0, 42, 22)],
            TextureFilters::default(),
        )
        .expect("a draw");
        let DrawOp::Paint {
            paint: Paint::Gradient(g),
            shape,
            ..
        } = &op
        else {
            panic!("{op:?}")
        };
        let koke_render::ops::GradientShape::Linear { from, to } = g.shape() else {
            panic!("linear")
        };
        assert_eq!(
            from,
            map.map(Point::new(10.0, 20.0)).expect("mapped"),
            "{t:?}"
        );
        assert_eq!(
            to,
            map.map(Point::new(50.0, 20.0)).expect("mapped"),
            "{t:?}"
        );
        assert_eq!(g.stops().len(), 2);
        let on_fb = map
            .project(area(10.0, 10.0, 50.0, 30.0).rect)
            .expect("mapped")
            .bounds();
        assert_eq!(shape.rect, on_fb, "{t:?}");
    }
}

#[test]
fn an_image_fill_is_mapped_and_sampled_as_a_plane() {
    for t in TRANSFORMS {
        let s = space(t);
        let map = s.physical_map().expect("a map");
        let copy = Rect::<f64, OutputPhysical>::from_edges(10.0, 10.0, 18.0, 14.0).expect("a copy");
        let op: DrawOp<u32> = super::fill(
            &s,
            ResolvedFill::Image {
                tex: 7,
                info: TextureInfo::new((8, 4).into(), None, false),
                src: Rectangle::<f64, Buffer>::from_size((8.0, 4.0).into()),
                src_transform: Transform::Normal,
                copy,
                anchor: koke_render::ops::ImageAnchor::Shape,
                tile: true,
                over_black: false,
                tint: [0.25; 4],
            },
            &area(10.0, 10.0, 50.0, 30.0),
            &ShapePlace::identity(),
            phys(9, 9, 42, 22),
            &[phys(0, 0, 42, 22)],
            TextureFilters::default(),
        )
        .expect("a draw");
        let DrawOp::Paint {
            paint: Paint::Image { tex, image },
            ..
        } = &op
        else {
            panic!("{op:?}")
        };
        assert_eq!(*tex, 7);
        assert_eq!(
            image.copy,
            map.project(copy).expect("mapped").bounds(),
            "{t:?}"
        );
        assert!(image.tile);
        assert_eq!(image.tint, Premultiplied([0.25; 4]));
        assert_eq!(image.sampling.src.width(), 8.0);
    }
}

#[test]
fn a_blend_mixes_what_blends_and_leaves_the_rest() {
    let solid = DrawOp::<()>::Solid {
        dst: Rect::from_edges(0, 0, 4, 4).expect("a rect"),
        damage: vec![Rect::from_edges(0, 0, 4, 4).expect("a rect")],
        color: Premultiplied([0.5; 4]),
    };
    let clear = DrawOp::<()>::Clear {
        color: Premultiplied([0.0; 4]),
        at: vec![],
    };
    assert!(matches!(
        blended(Some(BlendMode::Add), solid.clone()),
        DrawOp::Blended {
            blend: BlendMode::Add,
            ..
        }
    ));
    assert_eq!(blended(Some(BlendMode::Normal), solid.clone()), solid);
    assert_eq!(blended(None, solid.clone()), solid);
    assert_eq!(blended(Some(BlendMode::Screen), clear.clone()), clear);
}

#[test]
fn a_blur_out_of_memory_is_told_apart() {
    use koke_gpu::{GpuError, MemoryCategory};
    use koke_render::RenderError;

    use crate::vk_smithay::VkSmithayError;
    use crate::vk_smithay::frame::is_blur_allocation;
    let oom = GpuError::OutOfMemory {
        category: MemoryCategory::EffectCache,
    };
    assert!(is_blur_allocation(&VkSmithayError::Render(
        RenderError::BlurImages(oom)
    )));
    assert!(!is_blur_allocation(&VkSmithayError::Render(
        RenderError::Gpu(GpuError::DeviceLost)
    )));
}

/// Judgment-log 146.1: the context takes the output's transform by its `Hash` (no longer its
/// Debug text): at one size, each of the eight transforms has a context of its own.
#[test]
fn each_transform_has_a_context_of_its_own() {
    let contexts: Vec<u64> = TRANSFORMS
        .iter()
        .map(|&t| {
            let space = FrameSpace {
                output_size: (100, 60).into(),
                render_transform: t,
            };
            context(&space, 0)
        })
        .collect();
    for (i, a) in contexts.iter().enumerate() {
        for b in &contexts[i + 1..] {
            assert_ne!(a, b);
        }
    }
}
