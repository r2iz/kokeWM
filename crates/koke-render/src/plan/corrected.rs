// SPDX-License-Identifier: GPL-3.0-or-later
//! What the plan corrects with a frame's 3D LUT (ADR-048): the frame's own SDR target, all of
//! it, and nothing else.

use std::sync::Arc;

use koke_color::{Lut3, OutputColor};
use koke_geom::Homography;

use super::*;

fn scene() -> Size<i32, Framebuffer> {
    Size::new(64, 64).unwrap()
}

fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
    Rect::from_edges(l, t, r, b).unwrap()
}

/// A LUT that no color but black and white goes through unchanged.
fn exchange() -> Arc<Lut3> {
    Arc::new(Lut3::bake(5, |[r, g, b]| [b, r * r, g]).unwrap())
}

fn corrected() -> DisplayList<u32> {
    DisplayList {
        correction: Some(Correction {
            lut: exchange(),
            tex: 9,
        }),
        ..DisplayList::default()
    }
}

fn planned(list: &DisplayList<u32>, encodes: &[EncodeSpec<'_>]) -> Vec<Pass> {
    let size = |_: &u32| Size::new(4, 4).unwrap();
    plan(list, scene(), encodes, |_| None, size).unwrap().passes
}

/// The encode of `color` into the frame's own target.
fn scanout(color: &EncodePlan, format: EncodeFormat) -> EncodeSpec<'_> {
    EncodeSpec {
        damage: &EncodeDamage::Full,
        color,
        format,
        opaque: true,
        cursor: TileRead::Held(Rect::from_edges(8, 8, 16, 16).unwrap()),
        warp: None,
        scanout: true,
    }
}

fn encode_draws(passes: &[Pass], of: usize) -> &[Draw] {
    let draws = passes.iter().find_map(|pass| match pass {
        Pass::Encode { target, pass } if *target == of => Some(&pass.draws[..]),
        _ => None,
    });
    draws.expect("an encode pass")
}

#[test]
fn the_frames_own_target_is_corrected_and_its_captures_are_not() {
    let sdr = OutputColor::Sdr.encode_plan();
    for format in EncodeFormat::ALL {
        let own = scanout(&sdr, format);
        let capture = EncodeSpec {
            scanout: false,
            ..own
        };
        let plain = planned(&DisplayList::default(), &[own, capture]);
        let passes = planned(&corrected(), &[own, capture]);
        let draws = encode_draws(&passes, 0);
        // The scene, and the cursor tile over it.
        assert_eq!(draws.len(), 2);
        for (draw, plain) in draws.iter().zip(encode_draws(&plain, 0)) {
            assert_eq!(draw.pipeline, PipelineKind::EncodeCorrected);
            assert_eq!(draw.second, Some(Source::Correction));
            let uncorrected = Draw {
                pipeline: PipelineKind::Encode,
                second: None,
                ..draw.clone()
            };
            assert_eq!(&uncorrected, plain, "all else is the plain encode's");
        }
        assert_eq!(encode_draws(&passes, 1), encode_draws(&plain, 1));
    }
}

#[test]
fn a_warped_encode_is_corrected() {
    let sdr = OutputColor::Sdr.encode_plan();
    let warp = Warp::Fisheye {
        center: Point::new(32.0, 32.0),
        radius: 10.0,
        zoom: 2.0,
    };
    let own = EncodeSpec {
        warp: Some(warp),
        ..scanout(&sdr, EncodeFormat::Bgra8)
    };
    let passes = planned(&corrected(), &[own]);
    let draw = &encode_draws(&passes, 0)[0];
    assert_eq!(draw.pipeline, PipelineKind::EncodeCorrected);
    assert_eq!(draw.second, Some(Source::Correction));
    assert!(matches!(draw.push, Push::EncodeWarped { .. }));
}

/// The LUT is of an SDR signal: an HDR target never goes through it (ADR-048 decision 7).
#[test]
fn an_hdr_target_is_not_corrected() {
    let nits = |v| koke_color::Nits::new(v).unwrap();
    let hdr = OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: koke_color::DisplayLuminance {
            min: nits(0.005),
            peak: nits(1000.0),
            max_frame_average: nits(400.0),
        },
    }
    .encode_plan();
    let own = scanout(&hdr, EncodeFormat::A2r10g10b10);
    assert_eq!(
        planned(&corrected(), &[own]),
        planned(&DisplayList::default(), &[own])
    );
}

/// What is drawn over the encode goes through the same LUT: a shape's one color here, a
/// texture's texels in its shader.
#[test]
fn the_scanouts_shapes_and_textures_are_corrected() {
    let sdr = OutputColor::Sdr.encode_plan();
    let own = scanout(&sdr, EncodeFormat::Bgra8);
    let mut list = corrected();
    list.draw_on_scanout(ScanoutOp::Shape {
        shape: SdfShape::Fill {
            shape: RoundedRect {
                rect: rect(0, 0, 8, 8).to_f64(),
                radii: CornerRadii::SQUARE,
            },
            // Straight 0.5, 0.25, 1 at half alpha.
            color: Premultiplied([0.25, 0.125, 0.5, 0.5]),
        },
        map: Homography::identity(),
        clip: None,
        damage: vec![rect(0, 0, 8, 8)],
    });
    list.draw_on_scanout(ScanoutOp::Texture {
        tex: 3,
        dst: rect(20, 20, 24, 24),
        uv_transform: koke_geom::Transform::Normal,
        tint: Premultiplied([1.0; 4]),
        damage: vec![rect(20, 20, 24, 24)],
    });
    let passes = planned(&list, &[own]);
    let draws = passes.iter().find_map(|pass| match pass {
        Pass::Scanout { pass, .. } => Some(&pass.draws),
        _ => None,
    });
    let [shape, texture] = &draws.expect("a scanout pass")[..] else {
        panic!("one draw an operation");
    };
    let Push::Sdf(push) = shape.push else {
        panic!("a shape: {shape:?}");
    };
    let expected = exchange().apply([0.5, 0.25, 1.0]);
    for (got, want) in push.color.iter().zip(expected) {
        assert!((f64::from(*got) - want * 0.5).abs() < 1e-6, "{push:?}");
    }
    assert_eq!(push.color[3], 0.5);
    assert_eq!(texture.pipeline, PipelineKind::ScanoutTextureCorrected);
    assert_eq!(texture.second, Some(Source::Correction));
}
