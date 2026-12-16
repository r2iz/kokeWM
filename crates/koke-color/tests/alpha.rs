// SPDX-License-Identifier: GPL-3.0-or-later
use koke_color::TransferFunction;
use koke_color::alpha::{convert, premultiply, unpremultiply};
use proptest::prelude::*;

#[test]
fn no_coverage_is_transparent_black() {
    for alpha in [0.0, -0.0, -1.0, f64::NAN] {
        assert_eq!(unpremultiply([0.3, 0.2, 0.1, alpha]), [0.0; 4], "{alpha}");
        // The conversion never sees it: one that is infinite at black leaves no NaN.
        assert_eq!(
            convert([0.3, 0.2, 0.1, alpha], |rgb| rgb.map(|v| 1.0 / v)),
            [0.0; 4],
            "{alpha}"
        );
    }
}

#[test]
fn unpremultiply_and_premultiply() {
    assert_eq!(unpremultiply([0.25, 0.5, 0.0, 0.5]), [0.5, 1.0, 0.0, 0.5]);
    assert_eq!(premultiply([0.5, 1.0, 0.0, 0.5]), [0.25, 0.5, 0.0, 0.5]);
}

/// A transfer function sees the straight color: a half-covered mid gray decodes as mid
/// gray, not as the darker quarter gray its premultiplied values would give.
#[test]
fn conversions_see_the_straight_color() {
    let g = TransferFunction::Gamma22;
    let out = convert([0.25, 0.25, 0.25, 0.5], |rgb| rgb.map(|v| g.decode(v)));
    let expected = g.decode(0.5) * 0.5;
    for v in &out[..3] {
        assert!((v - expected).abs() < 1e-15, "{v} vs {expected}");
    }
    assert_eq!(out[3], 0.5);
}

proptest! {
    #[test]
    fn premultiply_inverts_unpremultiply(
        rgb in [-2.0f64..2.0, -2.0f64..2.0, -2.0f64..2.0],
        alpha in 0.001f64..=1.0,
    ) {
        let straight = [rgb[0], rgb[1], rgb[2], alpha];
        let back = unpremultiply(premultiply(straight));
        for c in 0..4 {
            prop_assert!((back[c] - straight[c]).abs() <= 1e-12, "{straight:?} → {back:?}");
        }
    }
}
