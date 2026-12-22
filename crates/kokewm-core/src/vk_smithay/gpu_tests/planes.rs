// SPDX-License-Identifier: GPL-3.0-or-later
//! The adapter's planes and shapes on the GPU (m4-plan G2, G3, L3): `EffectOps::draw_plane`
//! and `draw_sdf` of a `VkFrame`, on outputs turned three ways, show what the CPU reference
//! shows of the same calls converted by `frame_ops`, within the plan's tolerance.

use koke_geom::{Affine2, Point, Rect};
use koke_gpu::testing::GpuTestEnv;
use koke_render::EncodeDamage;
use koke_render::reference::{Image8, RefFrame, RefTexture, Tolerance, compare, write_ppm};
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::renderer::{Bind, Color32F, Frame, ImportMem, Renderer};
use smithay::utils::{Physical, Rectangle, Size, Transform};

use super::{buffer, linear_dmabuf, renderer, scene_of};
use crate::elements::effect::{
    EffectOps, PlaneEffect, PlaneTexture, Radii, RoundedArea, SdfShape, ShapePlace,
};
use crate::output::OutputViewSource;
use crate::vk_smithay::formats::fourcc_to_gpu;
use crate::vk_smithay::frame_ops::{FrameSpace, PlaneSource, TextureFilters, TextureInfo, clear};
use crate::vk_smithay::testing::read_image;

const BACKGROUND: Color32F = Color32F::new(0.25, 0.5, 0.75, 1.0);

/// A 6x4 premultiplied ARGB8888 texture of gradients whose alpha varies.
fn texture_image() -> Image8 {
    Image8::from_fn(6, 4, fourcc_to_gpu(DrmFourcc::Argb8888), |x, y| {
        let a = 255 - 25 * (x + y) as u8;
        let c = |v: u32| (v * u32::from(a) / 255) as u8;
        [c(40 * x + 30), c(60 * y + 20), c(120), a]
    })
}

fn rounded(l: f64, t: f64, r: f64, b: f64, radii: [f64; 4]) -> RoundedArea {
    RoundedArea {
        rect: Rect::from_edges(l, t, r, b).expect("a rectangle"),
        radii: Radii(radii),
    }
}

/// The plane of the test: the texture turned, scaled, tinted, with asymmetric corners.
fn plane() -> PlaneEffect {
    PlaneEffect {
        area: rounded(9.5, 6.0, 33.5, 22.0, [5.0, 1.5, 0.0, 3.0]),
        transform: Affine2::rotation(0.4)
            .then(&Affine2::scaling(0.9, 1.1))
            .about(Point::new(21.5, 14.0))
            .homography(),
        tint: [0.8, 0.6, 0.9, 0.9],
        color: koke_render::ops::TextureColor::BLEND_SPACE,
    }
}

/// The shapes of the test: a clipped shadow, a border and a segment.
fn shapes() -> [SdfShape; 3] {
    [
        SdfShape::Shadow {
            area: rounded(4.0, 3.0, 20.0, 13.0, [4.0, 0.0, 2.0, 1.0]),
            sigma: 2.0,
            color: Color32F::new(0.0, 0.0, 0.0, 0.44),
            cutout: Some(rounded(4.0, 3.0, 20.0, 13.0, [4.0, 0.0, 2.0, 1.0])),
        },
        SdfShape::Border {
            area: rounded(26.0, 18.0, 45.0, 30.0, [6.0, 2.0, 0.0, 4.0]),
            width: 1.5,
            color: Color32F::new(0.2, 0.3, 0.1, 0.6),
        },
        SdfShape::Segment {
            from: Point::new(2.0, 28.0),
            to: Point::new(20.5, 25.0),
            width: 2.0,
            color: Color32F::new(0.9, 0.0, 0.0, 0.9),
        },
    ]
}

/// G2 and G3 through the adapter: on a 48x32 output turned by each of three transforms,
/// one frame draws a background, the plane and the shapes by `EffectOps`; the screen shows
/// what the reference draws of `frame_ops`' conversion of the same calls.
#[test]
fn planes_and_shapes_through_the_adapter_match_the_reference() {
    let env = GpuTestEnv::new("planes_and_shapes_through_the_adapter_match_the_reference");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let physical: Size<i32, Physical> = (48, 32).into();
    let image = texture_image();
    let mut failures = Vec::new();
    let mut back = plane();
    back.transform = koke_geom::Projective::translation(-21.5, -14.0, 0.0)
        .then(&koke_geom::Projective::rotation_y(2.5))
        .then(&koke_geom::Projective::perspective(48.0))
        .then(&koke_geom::Projective::translation(21.5, 14.0, 0.0))
        .plane();
    for (render, effect) in [
        (Transform::Normal, plane()),
        (Transform::_90, plane()),
        (Transform::Flipped180, plane()),
        (Transform::Normal, back),
    ] {
        let mode = render.transform_size(physical);
        let mut output = scene_of(&mut vk, mode.w, mode.h);
        let target_bo = buffer(&env, mode.w as u32, mode.h as u32, DrmFourcc::Argb8888);
        let mut target = linear_dmabuf(&target_bo, mode.w, mode.h, DrmFourcc::Argb8888);
        let whole = Rectangle::from_size(physical);
        {
            let mut view = vk.view(&mut output);
            let texture = view
                .import_memory(&image.bytes, DrmFourcc::Argb8888, (6, 4).into(), false)
                .expect("a memory texture");
            let mut fb = view.bind(&mut target).expect("bind the target");
            let mut frame = view.render(&mut fb, mode, render).expect("a frame");
            frame.clear(BACKGROUND, &[whole]).expect("clear");
            {
                let mut ops = &mut frame;
                let reach = effect.reach().expect("the plane draws");
                let source = PlaneTexture {
                    texture: &texture,
                    src: Rectangle::from_size((6.0, 4.0).into()),
                    transform: Transform::_90,
                };
                ops.draw_plane(source, &effect, reach, &[Rectangle::from_size(reach.size)])
                    .expect("a plane");
                for shape in shapes() {
                    let reach = shape.reach().expect("the shape draws");
                    ops.draw_sdf(
                        &shape,
                        &ShapePlace::identity(),
                        reach,
                        &[Rectangle::from_size(reach.size)],
                    )
                    .expect("a shape");
                }
            }
            frame.finish().expect("the frame").wait().expect("done");
        }
        let actual = read_image(&second, &target);

        let space = FrameSpace {
            output_size: mode,
            render_transform: render,
        };
        let mut reference = RefFrame::new(mode.w as u32, mode.h as u32, image.format);
        let mut ops = clear(&space, BACKGROUND, &[whole]);
        let reach = effect.reach().expect("the plane draws");
        let source = PlaneSource {
            tex: RefTexture {
                image: image.clone(),
            },
            info: TextureInfo::new((6, 4).into(), Some(DrmFourcc::Argb8888), false),
            src: Rectangle::from_size((6.0, 4.0).into()),
            src_transform: Transform::_90,
        };
        ops.extend(space.plane(
            source,
            &effect,
            reach,
            &[Rectangle::from_size(reach.size)],
            TextureFilters::default(),
        ));
        for shape in shapes() {
            let reach = shape.reach().expect("the shape draws");
            ops.extend(space.sdf(
                &shape,
                &ShapePlace::identity(),
                reach,
                &[Rectangle::from_size(reach.size)],
            ));
        }
        for op in ops {
            reference.record(op);
        }
        let expected = reference.finish(&EncodeDamage::Full, None);
        if let Err(diff) = compare(&expected, &actual, Tolerance::EDGED) {
            let dir = env.artifact_dir();
            for (name, img) in [("expected", &expected), ("actual", &actual)] {
                let path = dir.join(format!("planes-{render:?}-{name}.ppm"));
                if let Err(e) = write_ppm(&path, img) {
                    eprintln!("cannot write {}: {e}", path.display());
                }
            }
            failures.push(format!("{render:?}: {diff:?}"));
        }
        drop((output, target));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop(vk);
    env.finish();
}
