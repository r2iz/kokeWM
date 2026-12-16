// SPDX-License-Identifier: GPL-3.0-or-later
//! The selection's size as strokes (m6-plan 4.6's size label; X3): the digits of seven
//! segments, a space and the sign `×`, each stroke a line segment, so that the cover draws the
//! label as shapes on the scanout like the rest of it (no text raster). Pure.

use koke_geom::{GlobalLogical, Point};

/// A character's width, in heights.
const WIDTH: f64 = 0.55;
/// The room between two characters, in heights.
const GAP: f64 = 0.3;

/// The segments of a digit's cell (x, y from its top left, in its width and its height),
/// in the usual order a–g: top, top right, bottom right, bottom, bottom left, top left,
/// middle.
const SEGMENTS: [((f64, f64), (f64, f64)); 7] = [
    ((0.0, 0.0), (1.0, 0.0)),
    ((1.0, 0.0), (1.0, 0.5)),
    ((1.0, 0.5), (1.0, 1.0)),
    ((0.0, 1.0), (1.0, 1.0)),
    ((0.0, 0.5), (0.0, 1.0)),
    ((0.0, 0.0), (0.0, 0.5)),
    ((0.0, 0.5), (1.0, 0.5)),
];

/// Each digit's lit segments, as bits of a–g (a the lowest).
const DIGITS: [u8; 10] = [
    0b011_1111, // 0
    0b000_0110, // 1
    0b101_1011, // 2
    0b100_1111, // 3
    0b110_0110, // 4
    0b110_1101, // 5
    0b111_1101, // 6
    0b000_0111, // 7
    0b111_1111, // 8
    0b110_1111, // 9
];

/// A stroke: a line segment from one point to another.
pub(crate) type Stroke = (Point<f64, GlobalLogical>, Point<f64, GlobalLogical>);

/// The size label's text for a picture of `width` by `height` pixels.
pub(crate) fn size_text(width: u32, height: u32) -> String {
    format!("{width} × {height}")
}

/// The width of `text` drawn `height` high (a character this draws nothing of, as a space).
pub(crate) fn width(text: &str, height: f64) -> f64 {
    let n = text.chars().count();
    if n == 0 {
        return 0.0;
    }
    (n as f64 * WIDTH + (n - 1) as f64 * GAP) * height
}

/// The strokes of `text` drawn `height` high from `origin` (its top left): digits, `×`;
/// anything else is a space.
pub(crate) fn strokes(text: &str, origin: Point<f64, GlobalLogical>, height: f64) -> Vec<Stroke> {
    let cell = WIDTH * height;
    let mut out = Vec::new();
    for (n, c) in text.chars().enumerate() {
        let left = origin.x() + n as f64 * (WIDTH + GAP) * height;
        let point = |(x, y): (f64, f64)| Point::new(left + x * cell, origin.y() + y * height);
        if let Some(lit) = c.to_digit(10).map(|d| DIGITS[d as usize]) {
            out.extend(
                SEGMENTS
                    .iter()
                    .enumerate()
                    .filter(|(bit, _)| lit & (1 << bit) != 0)
                    .map(|(_, &(a, b))| (point(a), point(b))),
            );
        } else if c == '×' {
            out.push((point((0.1, 0.35)), point((0.9, 0.95))));
            out.push((point((0.9, 0.35)), point((0.1, 0.95))));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64, y: f64) -> Point<f64, GlobalLogical> {
        Point::new(x, y)
    }

    #[test]
    fn the_size_text_is_the_width_by_the_height() {
        assert_eq!(size_text(1920, 1080), "1920 × 1080");
    }

    /// Each digit lights its seven segments' share: 8 all seven, 1 two, the sign two
    /// diagonals, a space nothing.
    #[test]
    fn each_digit_lights_its_segments() {
        let count = |text: &str| strokes(text, at(0.0, 0.0), 10.0).len();
        let lit = [6, 2, 5, 5, 4, 5, 6, 3, 7, 6];
        for (d, n) in lit.into_iter().enumerate() {
            assert_eq!(count(&d.to_string()), n, "{d}");
        }
        assert_eq!(count("×"), 2);
        assert_eq!(count(" "), 0);
        assert_eq!(count("10 × 8"), 2 + 6 + 2 + 7);
    }

    /// The characters stand side by side within the text's width, `height` high from the
    /// origin.
    #[test]
    fn the_strokes_lie_within_the_text() {
        let text = "1920 × 1080";
        let origin = at(-50.0, 30.0);
        let w = width(text, 12.0);
        assert!((w - (11.0 * 0.55 + 10.0 * 0.3) * 12.0).abs() < 1e-9);
        for (a, b) in strokes(text, origin, 12.0) {
            for p in [a, b] {
                assert!(p.x() >= -50.0 && p.x() <= -50.0 + w + 1e-9, "{p:?}");
                assert!(p.y() >= 30.0 && p.y() <= 42.0, "{p:?}");
            }
        }
        let right = -50.0 + 0.55 * 12.0;
        assert_eq!(
            strokes("1", origin, 12.0),
            [
                (at(right, 30.0), at(right, 36.0)),
                (at(right, 36.0), at(right, 42.0)),
            ]
        );
        assert_eq!(width("", 12.0), 0.0);
    }
}
