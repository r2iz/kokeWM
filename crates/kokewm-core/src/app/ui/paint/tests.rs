// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m6-plan U4, 3 の 35): the color and alpha table of the one path.

use koke_ui::Color;
use smithay::backend::renderer::Color32F;

use super::{premultiplied, raster_color, text_alpha, texture_tint};

fn channels(c: Color32F) -> [f32; 4] {
    [c.r(), c.g(), c.b(), c.a()]
}

fn close(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
}

/// The rows: a translucent chromatic color at an opacity, α = 0, an opacity past its range,
/// and a tint after the premultiply.
#[test]
fn shapes_are_premultiplied_in_the_blend_space_then_tinted() {
    let violet = Color(0x8040_C080);
    let a = 128.0 / 255.0;
    let h = a;
    let rows: [(Color, f32, Color, [f32; 4]); 6] = [
        (
            violet,
            1.0,
            Color::WHITE,
            [128.0 / 255.0 * a, 64.0 / 255.0 * a, 192.0 / 255.0 * a, a],
        ),
        (
            violet,
            0.5,
            Color::WHITE,
            [
                128.0 / 255.0 * a * 0.5,
                64.0 / 255.0 * a * 0.5,
                192.0 / 255.0 * a * 0.5,
                a * 0.5,
            ],
        ),
        (Color(0xFF00_FF00), 1.0, Color::WHITE, [0.0; 4]),
        (
            violet,
            1.5,
            Color::WHITE,
            channels(premultiplied(violet, 1.0, Color::WHITE)),
        ),
        (violet, f32::NAN, Color::WHITE, [0.0; 4]),
        (
            Color(0xFFFF_FFFF),
            1.0,
            Color(0x8000_FF80),
            [h * h, 0.0, h, h],
        ),
    ];
    for (color, opacity, tint, expected) in rows {
        let got = channels(premultiplied(color, opacity, tint));
        assert!(
            close(got, expected),
            "{color:?} at {opacity} under {tint:?}: {got:?}, not {expected:?}"
        );
    }
}

/// CP-M6-3 G3-1: a translucent tint is premultiplied too (its α multiplies every channel),
/// so a shape stays premultiplied (`rgb ≤ α`) under any tint. The expected values are
/// worked by hand.
#[test]
fn a_translucent_tint_keeps_a_shape_premultiplied() {
    let h = 128.0 / 255.0;
    let violet = Color(0x8040_C080);
    let [vr, vb, va] = [h * h, 192.0 / 255.0 * h, h];
    let rows: [(Color, f32, Color, [f32; 4]); 6] = [
        (Color::WHITE, 1.0, Color(0xFFFF_FF80), [h; 4]),
        (Color::WHITE, 0.5, Color(0xFFFF_FF80), [h * 0.5; 4]),
        (violet, 1.0, Color(0x8000_FF00), [0.0; 4]),
        (
            violet,
            1.0,
            Color(0x8000_FF80),
            [vr * h * h, 0.0, vb * h, va * h],
        ),
        (violet, 1.0, Color(0x8000_FFFF), [vr * h, 0.0, vb, va]),
        (Color(0x20E0_40FF), 0.25, Color(0xFF80_40C0), {
            let t = 192.0 / 255.0;
            [
                32.0 / 255.0 * 0.25 * t,
                224.0 / 255.0 * 0.25 * h * t,
                64.0 / 255.0 * 0.25 * 64.0 / 255.0 * t,
                0.25 * t,
            ]
        }),
    ];
    for (color, opacity, tint, expected) in rows {
        let got = channels(premultiplied(color, opacity, tint));
        assert!(
            close(got, expected),
            "{color:?} at {opacity} under {tint:?}: {got:?}, not {expected:?}"
        );
        assert!(
            got[..3].iter().all(|&c| c <= got[3] + 1e-6),
            "{color:?} under {tint:?} is not premultiplied: {got:?}"
        );
    }
}

/// CP-M6-3 G3-1: what a texture is multiplied by is the tint premultiplied at the opacity,
/// so a premultiplied texel stays premultiplied; worked by hand.
#[test]
fn a_texture_tint_is_the_tint_premultiplied_at_the_opacity() {
    let h = 128.0 / 255.0;
    let rows: [(f32, Color, [f32; 4]); 5] = [
        (1.0, Color::WHITE, [1.0; 4]),
        (0.5, Color::WHITE, [0.5; 4]),
        (1.0, Color(0xFFFF_FF80), [h; 4]),
        (
            0.5,
            Color(0x8000_FF80),
            [h * h * 0.5, 0.0, h * 0.5, h * 0.5],
        ),
        (1.0, Color(0x8000_FF00), [0.0; 4]),
    ];
    for (opacity, tint, expected) in rows {
        let got = texture_tint(opacity, tint);
        assert!(
            close(got, expected),
            "{opacity} under {tint:?}: {got:?}, not {expected:?}"
        );
        let white = [1.0_f32; 4];
        let drawn = [0, 1, 2, 3].map(|i| white[i] * got[i]);
        assert!(
            drawn[..3].iter().all(|&c| c <= drawn[3] + 1e-6),
            "{drawn:?}"
        );
    }
}

/// No transfer function: the contract's value is the blend space's encoded value, so a
/// mid gray stays mid gray (not decoded from sRGB) and the text's raster color is the
/// contract's bytes, opaque (its α multiplies the raster when it is drawn).
#[test]
fn the_contract_color_is_the_blend_space_value_as_it_is() {
    let gray = Color(0x8080_80FF);
    let [r, g, b, a] = channels(premultiplied(gray, 1.0, Color::WHITE));
    assert!(close(
        [r, g, b, a],
        [128.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0, 1.0]
    ));
    assert_eq!(raster_color(Color(0x1234_5678)), [0x12, 0x34, 0x56, 0xFF]);
    assert_eq!(text_alpha(Color(0x1234_5678)), f32::from(0x78_u8) / 255.0);
}

/// The one path: a shape of a color and a texel of the same color premultiplied, drawn with
/// the texture's tint, come out the same.
#[test]
fn a_texture_tint_draws_a_texel_as_a_shape_of_its_color() {
    for (color, opacity, tint) in [
        (Color(0x8040_C080), 0.7, Color::WHITE),
        (Color(0x20E0_40FF), 0.25, Color(0xFF80_40C0)),
        (Color(0x0000_0000), 1.0, Color::WHITE),
    ] {
        let [r, g, b, a] = color.rgba().map(|c| f32::from(c) / 255.0);
        let texel = [r * a, g * a, b * a, a];
        let t = texture_tint(opacity, tint);
        let drawn = [0, 1, 2, 3].map(|i| texel[i] * t[i]);
        assert!(close(drawn, channels(premultiplied(color, opacity, tint))));
    }
}

/// A color glyph's texel (premultiplied, of its own colors) drawn at an opacity is what the
/// straight-then-premultiply rule (`koke_color::alpha`) gives at that alpha.
#[test]
fn a_color_glyph_texel_keeps_its_colors_at_the_opacity() {
    let texel = [0.3_f64, 0.15, 0.05, 0.6];
    let opacity = 0.4_f32;
    let t = texture_tint(opacity, Color::WHITE);
    let drawn: Vec<f64> = (0..4).map(|i| texel[i] * f64::from(t[i])).collect();
    let mut straight = koke_color::alpha::unpremultiply(texel);
    straight[3] *= f64::from(opacity);
    let expected = koke_color::alpha::premultiply(straight);
    for i in 0..4 {
        assert!(
            (drawn[i] - expected[i]).abs() < 1e-6,
            "{drawn:?} {expected:?}"
        );
    }
}
