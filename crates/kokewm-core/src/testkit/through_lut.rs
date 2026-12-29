// SPDX-License-Identifier: GPL-3.0-or-later
//! What an output shows through a 3D LUT (ADR-048) against what it shows without one.

use std::sync::Arc;

use koke_color::Lut3;
use koke_render::reference::Image8;

/// A LUT that moves every color far, black and white among them, and a color that went through
/// it once as far again.
pub(crate) fn strong() -> Arc<Lut3> {
    let lut = Lut3::bake(17, |[r, g, b]| [1.0 - b * b, r.powf(0.7), 0.2 + 0.6 * g]);
    Arc::new(lut.expect("a LUT"))
}

/// Asserts that `shown` is `plain` through `lut`, each channel at most `within` codes off: 1 for
/// colors that are whole codes, 2 for blended ones, which `plain` has rounded.
pub(crate) fn assert_through(lut: &Lut3, plain: &Image8, shown: &Image8, within: u8, what: &str) {
    assert_eq!((plain.width, plain.height), (shown.width, shown.height));
    for (x, y) in (0..plain.height).flat_map(|y| (0..plain.width).map(move |x| (x, y))) {
        let [r, g, b, _] = plain.rgba(x, y);
        let want = lut
            .apply([r, g, b].map(|v| f64::from(v) / 255.0))
            .map(|v| (v * 255.0).round() as u8);
        let got = shown.rgba(x, y);
        assert!(
            got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= within),
            "{what}: ({x}, {y}) of {:?} shows {got:?}, not {want:?}",
            [r, g, b]
        );
    }
}
