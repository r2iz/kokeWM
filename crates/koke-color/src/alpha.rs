// SPDX-License-Identifier: GPL-3.0-or-later
//! Premultiplied alpha across conversions that are not linear in the color.
//!
//! A transfer function or a clamp must see the straight color: a premultiplied color is
//! unpremultiplied in its own transfer function's domain (α = 0 gives transparent black),
//! converted, and premultiplied again (design §6.6). The GPU follows these rules from M5,
//! when surfaces are converted into the blend space; M1b's encode only sees opaque output.

/// The straight color of a premultiplied `[r, g, b, α]`. A color with no coverage (α not
/// positive, or NaN) is transparent black.
pub fn unpremultiply(rgba: [f64; 4]) -> [f64; 4] {
    let [r, g, b, a] = rgba;
    if a > 0.0 {
        [r / a, g / a, b / a, a]
    } else {
        [0.0; 4]
    }
}

/// The premultiplied color of a straight `[r, g, b, α]`.
pub fn premultiply(rgba: [f64; 4]) -> [f64; 4] {
    let [r, g, b, a] = rgba;
    [r * a, g * a, b * a, a]
}

/// Converts a premultiplied color with `convert`, a conversion of straight RGB: unpremultiply,
/// convert, premultiply. A color with no coverage stays transparent black.
pub fn convert(premultiplied: [f64; 4], convert: impl FnOnce([f64; 3]) -> [f64; 3]) -> [f64; 4] {
    let [r, g, b, a] = unpremultiply(premultiplied);
    if a > 0.0 {
        let [r, g, b] = convert([r, g, b]);
        premultiply([r, g, b, a])
    } else {
        [0.0; 4]
    }
}
