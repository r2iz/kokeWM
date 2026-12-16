// SPDX-License-Identifier: GPL-3.0-or-later
//! The built-in arrow: drawn in code (M1b 3), white with a black outline and antialiased
//! edges, as premultiplied ARGB8888 at an output's scale. The pointer shows it when the
//! cursor theme has no default cursor.

use std::rc::Rc;

/// An arrow cursor image.
#[derive(Clone, Debug)]
pub(crate) struct ArrowCursor {
    /// `edge` x `edge` premultiplied ARGB8888 pixels (B, G, R, A bytes), rows top-down.
    pub(crate) pixels: Rc<[u8]>,
    /// The image's edge in physical pixels.
    pub(crate) edge: i32,
    /// Where the arrow's tip lies in the image, in physical pixels from its top-left corner.
    pub(crate) hotspot: (f64, f64),
}

/// The arrow's outline in a 24-pixel square, clockwise from its tip (the hotspot).
const ARROW: [(f64, f64); 7] = [
    (1.0, 1.0),
    (14.5, 14.5),
    (8.6, 14.5),
    (12.0, 21.0),
    (9.0, 22.5),
    (5.5, 15.8),
    (1.0, 20.0),
];
/// The black outline's width in the 24-pixel square.
const OUTLINE: f64 = 1.25;
/// Samples per pixel along each axis for the antialiasing.
const SAMPLES: u32 = 4;

/// The arrow at `edge` physical pixels (at least 1).
pub(crate) fn arrow_cursor(edge: i32) -> ArrowCursor {
    let edge = edge.max(1);
    let scale = f64::from(edge) / 24.0;
    let polygon = ARROW.map(|(x, y)| (x * scale, y * scale));
    let outline = (OUTLINE * scale).max(1.0);
    let side = edge.unsigned_abs();
    let mut pixels = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let (mut fill, mut cover) = (0u32, 0u32);
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let at = (
                        f64::from(x) + (f64::from(sx) + 0.5) / f64::from(SAMPLES),
                        f64::from(y) + (f64::from(sy) + 0.5) / f64::from(SAMPLES),
                    );
                    if inside(&polygon, at) {
                        cover += 1;
                        if distance_to_edges(&polygon, at) > outline {
                            fill += 1;
                        }
                    }
                }
            }
            let byte = |n: u32| (f64::from(n) * 255.0 / f64::from(SAMPLES * SAMPLES)).round() as u8;
            let (white, alpha) = (byte(fill), byte(cover));
            pixels.extend_from_slice(&[white, white, white, alpha]);
        }
    }
    ArrowCursor {
        pixels: pixels.into(),
        edge,
        hotspot: polygon[0],
    }
}

/// Whether `p` lies inside `polygon` (even-odd rule).
fn inside(polygon: &[(f64, f64)], (px, py): (f64, f64)) -> bool {
    let mut inside = false;
    for (i, &(ax, ay)) in polygon.iter().enumerate() {
        let (bx, by) = polygon[(i + 1) % polygon.len()];
        if (ay > py) != (by > py) && px < ax + (py - ay) * (bx - ax) / (by - ay) {
            inside = !inside;
        }
    }
    inside
}

/// The distance from `p` to the nearest edge of `polygon`.
fn distance_to_edges(polygon: &[(f64, f64)], (px, py): (f64, f64)) -> f64 {
    (0..polygon.len())
        .map(|i| {
            let (ax, ay) = polygon[i];
            let (bx, by) = polygon[(i + 1) % polygon.len()];
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            (px - (ax + t * dx)).hypot(py - (ay + t * dy))
        })
        .fold(f64::INFINITY, f64::min)
}

#[cfg(test)]
mod tests {
    use super::arrow_cursor;

    /// The (B, G, R, A) bytes of each pixel.
    fn pixels(edge: i32) -> Vec<[u8; 4]> {
        let cursor = arrow_cursor(edge);
        assert_eq!(cursor.edge, edge);
        assert_eq!(cursor.pixels.len(), (edge * edge * 4) as usize);
        cursor.pixels.as_chunks::<4>().0.to_vec()
    }

    /// The arrow is premultiplied gray (white fill, black outline) with an antialiased edge:
    /// no color exceeds its alpha, and it has opaque white, opaque black, partly covered
    /// and empty pixels.
    #[test]
    fn the_arrow_is_a_premultiplied_white_arrow_with_a_black_outline() {
        for edge in [24, 36, 48] {
            let pixels = pixels(edge);
            assert!(
                pixels
                    .iter()
                    .all(|&[b, g, r, a]| b == g && g == r && r <= a),
                "edge {edge}: premultiplied gray"
            );
            assert!(
                pixels.contains(&[255, 255, 255, 255]),
                "edge {edge}: white fill"
            );
            assert!(
                pixels.contains(&[0, 0, 0, 255]),
                "edge {edge}: black outline"
            );
            assert!(
                pixels.iter().any(|&[_, _, _, a]| a > 0 && a < 255),
                "edge {edge}: antialiased"
            );
            assert_eq!(
                pixels[(edge * edge - 1) as usize],
                [0; 4],
                "edge {edge}: corner"
            );
        }
    }

    /// The arrow keeps its shape at every scale: its covered area grows with the square of
    /// the edge, and its tip stays at the top-left.
    #[test]
    fn the_arrow_scales_with_its_edge() {
        let covered = |edge: i32| -> f64 {
            pixels(edge)
                .iter()
                .map(|&[_, _, _, a]| f64::from(a) / 255.0)
                .sum()
        };
        let ratio = covered(48) / covered(24);
        assert!((ratio - 4.0).abs() < 0.2, "{ratio}");
        for edge in [24, 48] {
            let (x, y) = arrow_cursor(edge).hotspot;
            let scale = f64::from(edge) / 24.0;
            assert!(
                (x - scale).abs() < 1e-9 && (y - scale).abs() < 1e-9,
                "{x}, {y}"
            );
        }
    }

    /// The image is a pure function of the edge.
    #[test]
    fn the_arrow_is_the_same_each_time() {
        assert_eq!(arrow_cursor(30).pixels, arrow_cursor(30).pixels);
    }
}
