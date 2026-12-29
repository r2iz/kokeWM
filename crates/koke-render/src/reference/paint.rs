// SPDX-License-Identifier: GPL-3.0-or-later
//! The CPU model of the Aero fills and blend modes, in f64: m6-plan 4.3a's blend formula
//! ([`mixed`]) and what `gradient.frag` and `image_fill.frag` compute of a gradient (its stops' colors and offsets
//! as the GPU gets them, in half precision) and of an image ([`paint_color`]).

use koke_geom::{Framebuffer, Point};

use super::frame::RefTexture;
use super::shapes::{Distance, coverage, rounded_rect};
use crate::ops::{BlendMode, CornerRadii, Gradient, GradientStop, Paint, Straight};
use crate::plan::{f16_bits, f16_value};

/// The premultiplied `src` mixed over `dst` by `mode` (m6-plan 4.3a's blend formula).
pub(crate) fn mixed(mode: BlendMode, src: [f64; 4], dst: [f64; 4]) -> [f64; 4] {
    let (sa, da) = (src[3], dst[3]);
    let over = sa + da * (1.0 - sa);
    match mode {
        BlendMode::Normal => std::array::from_fn(|c| src[c] + dst[c] * (1.0 - sa)),
        BlendMode::Add => [src[0] + dst[0], src[1] + dst[1], src[2] + dst[2], da],
        BlendMode::Screen => {
            let c = |i: usize| src[i] + dst[i] * (1.0 - src[i]);
            [c(0), c(1), c(2), over]
        }
        BlendMode::Multiply => {
            let c = |i: usize| src[i] * dst[i] + dst[i] * (1.0 - sa) + src[i] * (1.0 - da);
            [c(0), c(1), c(2), over]
        }
    }
}

/// `v` as the GPU reads it of a half.
fn half(v: f32) -> f32 {
    f16_value(f16_bits(v))
}

/// `gradient` with its stops' colors and offsets in half precision (`plan::aero::PaintPush`).
fn as_pushed(gradient: &Gradient) -> Gradient {
    let stops: Vec<GradientStop> = gradient
        .stops()
        .iter()
        .map(|s| GradientStop {
            offset: half(s.offset),
            color: Straight(s.color.0.map(half)),
        })
        .collect();
    Gradient::new(gradient.shape(), &stops).expect("a pushed gradient")
}

/// The premultiplied color of `paint` at `local` (the units its geometry lies in: the
/// shape's, or the target's for an image fixed to it), where a scene pixel moves the point
/// by `dx` and `dy`, before the shape's coverage: a gradient's color at the
/// point's offset; an image's sample of its copy there (repeated when it tiles, else
/// covered at the copy's edge), times its tint, over black if it lies on it.
pub(crate) fn paint_color(
    paint: &Paint<RefTexture>,
    local: Point<f64, Framebuffer>,
    dx: [f64; 2],
    dy: [f64; 2],
) -> [f64; 4] {
    match paint {
        Paint::Gradient(g) => {
            let g = as_pushed(g);
            g.color_at(g.offset_at(local))
        }
        Paint::Image { tex, image } => {
            let copy = image.copy;
            let mut s = (local.x() - copy.left()) / copy.width();
            let mut t = (local.y() - copy.top()) / copy.height();
            let mut edge = 1.0;
            if image.tile {
                s -= s.floor();
                t -= t.floor();
            } else {
                let d: Distance = rounded_rect([local.x(), local.y()], &copy, CornerRadii::SQUARE);
                edge = coverage(d, dx, dy);
            }
            let c = tex.sample_plane(&image.sampling, (s, t), image.filter);
            let tint = image.tint.0.map(f64::from);
            let [r, g, b, a] = std::array::from_fn(|i| c[i] * tint[i] * edge);
            [r, g, b, if image.over_black { 1.0 } else { a }]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: [f64; 4] = [0.3, 0.2, 0.1, 0.5];
    const D: [f64; 4] = [0.4, 0.6, 0.2, 0.8];

    fn close(a: [f64; 4], b: [f64; 4]) {
        for i in 0..4 {
            assert!((a[i] - b[i]).abs() < 1e-12, "{a:?} {b:?}");
        }
    }

    /// m6-plan 4.3a: each mode by hand on translucent premultiplied colors.
    #[test]
    fn each_mode_mixes_by_its_formula() {
        close(mixed(BlendMode::Normal, S, D), [0.5, 0.5, 0.2, 0.9]);
        close(mixed(BlendMode::Add, S, D), [0.7, 0.8, 0.3, 0.8]);
        close(
            mixed(BlendMode::Screen, S, D),
            [0.3 + 0.4 * 0.7, 0.2 + 0.6 * 0.8, 0.1 + 0.2 * 0.9, 0.9],
        );
        let m = |s: f64, d: f64| s * d + d * 0.5 + s * 0.2;
        close(
            mixed(BlendMode::Multiply, S, D),
            [m(0.3, 0.4), m(0.2, 0.6), m(0.1, 0.2), 0.9],
        );
    }

    /// α = 0 on either side: an additive light shows through a transparent layer and adds
    /// to the scene alike; over nothing, every mode leaves the source (screen and multiply
    /// as source-over); a transparent source leaves the destination but for add's colors.
    #[test]
    fn transparent_sources_and_destinations() {
        let light = [0.25, 0.25, 0.0, 0.0];
        let nothing = [0.0; 4];
        close(
            mixed(BlendMode::Add, light, nothing),
            [0.25, 0.25, 0.0, 0.0],
        );
        close(mixed(BlendMode::Add, light, D), [0.65, 0.85, 0.2, 0.8]);
        for mode in [BlendMode::Normal, BlendMode::Screen, BlendMode::Multiply] {
            close(mixed(mode, S, nothing), S);
            close(mixed(mode, nothing, D), D);
        }
    }

    /// Over an opaque destination the multiply's second term is 0 (the GPU's scene draws
    /// only the first).
    #[test]
    fn a_multiply_over_an_opaque_destination_is_its_product() {
        let d = [0.4, 0.6, 0.2, 1.0];
        let product = |s: f64, d: f64| s * d + d * (1.0 - S[3]);
        close(
            mixed(BlendMode::Multiply, S, d),
            [product(0.3, 0.4), product(0.2, 0.6), product(0.1, 0.2), 1.0],
        );
    }
}
