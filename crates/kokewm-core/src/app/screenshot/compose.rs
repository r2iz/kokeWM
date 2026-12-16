// SPDX-License-Identifier: GPL-3.0-or-later
//! A screenshot's picture made of the outputs' (m3-plan P6a; m6-plan 3 の 56): an area of the
//! desktop at one scale (the largest of the outputs under it that the limits allow), in
//! RGBA. Each pixel is the output's under its centre, through that output's scale and
//! transform: the output's own pixel where its scale is the picture's, else its pixels
//! resampled linearly (an output of another scale scaled up or down); transparent where no
//! output is. Pure.

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Size};

use super::limits::PictureSize;
use crate::output::capture::HostImage;

/// What one output showed: where it is on the desktop and its framebuffer's pixels.
#[derive(Clone, Debug)]
pub(crate) struct OutputPicture {
    pub(crate) frame: OutputFrame,
    pub(crate) image: HostImage,
}

/// A picture: RGBA rows of `width` by `height`, without padding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

/// `area` of the desktop at `scale` pixels per logical pixel in a picture of `size` (the
/// area's at that scale: [`PictureSize::of`]), from `outputs` (the first one wins where they
/// overlap).
pub(crate) fn compose(
    area: Rect<i32, GlobalLogical>,
    scale: f64,
    size: PictureSize,
    outputs: &[OutputPicture],
) -> Picture {
    let PictureSize { width, height } = size;
    let mut rgba = Vec::with_capacity(usize::try_from(size.bytes()).unwrap_or(0));
    for y in 0..height {
        let gy = f64::from(area.top()) + (f64::from(y) + 0.5) / scale;
        for x in 0..width {
            let gx = f64::from(area.left()) + (f64::from(x) + 0.5) / scale;
            let at = Point::new(gx, gy);
            let pixel = outputs
                .iter()
                .find_map(|output| sample(output, at, scale))
                .unwrap_or([0; 4]);
            rgba.extend_from_slice(&pixel);
        }
    }
    Picture {
        width,
        height,
        rgba,
    }
}

/// The opaque RGBA of `picture`'s output at the desktop's `at`, if it shows it, for a
/// picture at `scale`.
fn sample(picture: &OutputPicture, at: Point<f64, GlobalLogical>, scale: f64) -> Option<[u8; 4]> {
    let frame = &picture.frame;
    if !frame.logical_rect().to_f64().contains_point(at) {
        return None;
    }
    let own = frame.scale().as_f64();
    let x = (at.x() - f64::from(frame.origin().x())) * own;
    let y = (at.y() - f64::from(frame.origin().y())) * own;
    let rgb = if own == scale {
        let physical = frame.physical_size();
        let index = |v: f64, extent: i32| v.floor().clamp(0.0, f64::from(extent - 1)) as i32;
        texel(picture, index(x, physical.w()), index(y, physical.h()))?
    } else {
        linear(picture, x, y)?
    };
    Some([rgb[0], rgb[1], rgb[2], u8::MAX])
}

/// The output's pixels around the physical `(x, y)` (on the output, after its transform),
/// mixed by their distance to it; an edge's pixel stands for what lies past it.
fn linear(picture: &OutputPicture, x: f64, y: f64) -> Option<[u8; 3]> {
    let physical = picture.frame.physical_size();
    let around = |v: f64, extent: i32| {
        let centre = v - 0.5;
        let low = (centre.floor() as i64).clamp(0, i64::from(extent - 1)) as i32;
        let high = (low + 1).min(extent - 1);
        let t = (centre - f64::from(low)).clamp(0.0, 1.0);
        (low, high, t)
    };
    let (x0, x1, tx) = around(x, physical.w());
    let (y0, y1, ty) = around(y, physical.h());
    let [a, b, c, d] = [
        texel(picture, x0, y0)?,
        texel(picture, x1, y0)?,
        texel(picture, x0, y1)?,
        texel(picture, x1, y1)?,
    ];
    let mix = |i: usize| {
        let top = f64::from(a[i]) * (1.0 - tx) + f64::from(b[i]) * tx;
        let bottom = f64::from(c[i]) * (1.0 - tx) + f64::from(d[i]) * tx;
        (top * (1.0 - ty) + bottom * ty).round() as u8
    };
    Some([mix(0), mix(1), mix(2)])
}

/// The RGB of the output's physical pixel `(x, y)` (after its transform), from its
/// framebuffer.
fn texel(picture: &OutputPicture, x: i32, y: i32) -> Option<[u8; 3]> {
    let frame = &picture.frame;
    let pixel = Rect::new(Point::new(x, y), Size::new(1, 1).ok()?).ok()?;
    let in_fb = frame
        .transform()
        .inverse_transform_rect_in(pixel, frame.physical_size())
        .ok()?;
    let image = &picture.image;
    let start =
        usize::try_from(in_fb.top()).ok()? * image.stride + usize::try_from(in_fb.left()).ok()? * 4;
    image.bytes.get(start..start + 3)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use koke_geom::{Framebuffer, Scale120, Transform};

    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect<i32, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).unwrap()).unwrap()
    }

    /// The picture of `area` at `scale` from `outputs`, at the area's size.
    fn picture(area: Rect<i32, GlobalLogical>, scale: f64, outputs: &[OutputPicture]) -> Picture {
        let size = PictureSize::of(area, scale).expect("within the limits");
        compose(area, scale, size, outputs)
    }

    /// An output at `origin` of `mode` at `scale` (in 120ths) turned by `transform`, whose
    /// framebuffer pixel (x, y) is (x, y, n) in RGB.
    fn output(
        origin: (i32, i32),
        mode: (i32, i32),
        scale: u32,
        transform: Transform,
        n: u8,
    ) -> OutputPicture {
        filled(origin, mode, scale, transform, |x, y| [x as u8, y as u8, n])
    }

    /// An output as [`output`], whose framebuffer pixel (x, y) is `rgb(x, y)`.
    fn filled(
        origin: (i32, i32),
        mode: (i32, i32),
        scale: u32,
        transform: Transform,
        rgb: impl Fn(usize, usize) -> [u8; 3],
    ) -> OutputPicture {
        let size = Size::<i32, Framebuffer>::new(mode.0, mode.1).unwrap();
        let frame = OutputFrame::new(
            Point::new(origin.0, origin.1),
            size,
            Scale120::from_wire(scale).unwrap(),
            transform,
        )
        .unwrap();
        let stride = mode.0 as usize * 4 + 8;
        let mut bytes = vec![0xee; stride * mode.1 as usize];
        for y in 0..mode.1 as usize {
            for x in 0..mode.0 as usize {
                let at = y * stride + x * 4;
                bytes[at..at + 3].copy_from_slice(&rgb(x, y));
            }
        }
        OutputPicture {
            frame,
            image: HostImage {
                size,
                stride,
                bytes,
            },
        }
    }

    fn px(picture: &Picture, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * picture.width + x) * 4) as usize;
        picture.rgba[at..at + 4].try_into().unwrap()
    }

    const CLEAR: [u8; 4] = [0, 0, 0, 0];

    /// One output at scale 1, untransformed: the picture is its framebuffer, opaque, without
    /// the rows' padding and the unused byte.
    #[test]
    fn one_plain_output_is_its_framebuffer() {
        let out = output((0, 0), (4, 3), 120, Transform::Normal, 7);
        let picture = picture(rect(0, 0, 4, 3), 1.0, &[out]);
        assert_eq!((picture.width, picture.height), (4, 3));
        assert_eq!(picture.rgba.len(), 4 * 3 * 4);
        for y in 0..3 {
            for x in 0..4 {
                assert_eq!(px(&picture, x, y), [x as u8, y as u8, 7, 255], "({x}, {y})");
            }
        }
    }

    /// m6-plan 3 の 56: a whole output at 1.5 whose logical width was rounded up (4 pixels:
    /// 2.67, so 3 logical) is its framebuffer, every pixel opaque: no column past its edge.
    #[test]
    fn a_whole_output_rounded_up_is_its_framebuffer() {
        let out = output((0, 0), (4, 3), 180, Transform::Normal, 7);
        let area = out.frame.logical_rect();
        assert_eq!((area.width(), area.height()), (3, 2));
        let picture = picture(area, 1.5, &[out]);
        assert_eq!((picture.width, picture.height), (4, 3));
        for y in 0..3 {
            for x in 0..4 {
                assert_eq!(px(&picture, x, y), [x as u8, y as u8, 7, 255], "({x}, {y})");
            }
        }
    }

    /// m6-plan 3 の 56: two outputs side by side, the second at scale 2: the picture is at 2,
    /// the second output's pixels as they are, the first's scaled up linearly (each of its
    /// pixels' colors mixed with its neighbours' by their distance); the desktop where no
    /// output is, below the second, is transparent.
    #[test]
    fn outputs_of_two_scales_are_shown_at_the_larger_the_smaller_resampled() {
        let first = output((0, 0), (4, 4), 120, Transform::Normal, 1);
        let second = output((4, 0), (4, 4), 240, Transform::Normal, 2);
        let picture = picture(rect(0, 0, 6, 4), 2.0, &[first, second]);
        assert_eq!((picture.width, picture.height), (12, 8));
        // The first output's pixel (1, 1) is under the picture's (2..4, 2..4): the centre
        // of the picture's (2, 2) is at the output's 1.25, a quarter of the way to (0, 0).
        assert_eq!(
            px(&picture, 0, 0),
            [0, 0, 1, 255],
            "past the edge, the edge"
        );
        assert_eq!(
            px(&picture, 2, 2),
            [1, 1, 1, 255],
            "0.75 of 1 and 0.25 of 0"
        );
        assert_eq!(
            px(&picture, 3, 3),
            [1, 1, 1, 255],
            "1.25: 0.75 of 1, 0.25 of 2"
        );
        assert_eq!(
            px(&picture, 4, 4),
            [2, 2, 1, 255],
            "1.75: 0.75 of 2, 0.25 of 1"
        );
        assert_eq!(px(&picture, 7, 7), [3, 3, 1, 255]);
        assert_eq!(
            px(&picture, 8, 0),
            [0, 0, 2, 255],
            "the second's own pixels"
        );
        assert_eq!(px(&picture, 11, 3), [3, 3, 2, 255]);
        assert_eq!(px(&picture, 9, 4), CLEAR, "below the second output");
    }

    /// A smaller output's edge between two colors is resampled: the pixels across it take
    /// the colors in between, where nearest sampling would jump.
    #[test]
    fn a_resampled_edge_has_the_colors_in_between() {
        let edge = filled((0, 0), (4, 1), 120, Transform::Normal, |x, _| {
            if x < 2 { [0, 0, 0] } else { [200, 100, 40] }
        });
        let bigger = output((4, 0), (3, 3), 180, Transform::Normal, 0);
        let picture = picture(rect(0, 0, 4, 1), 1.5, &[edge, bigger]);
        assert_eq!(
            (picture.width, picture.height),
            (6, 1),
            "1.5 rows: one centre in the area"
        );
        let row: Vec<[u8; 4]> = (0..6).map(|x| px(&picture, x, 0)).collect();
        assert_eq!(row[0], [0, 0, 0, 255]);
        assert_eq!(row[5], [200, 100, 40, 255]);
        let between = row
            .iter()
            .filter(|p| p[0] > 0 && p[0] < 200)
            .collect::<Vec<_>>();
        assert!(!between.is_empty(), "the edge is mixed: {row:?}");
        for p in &between {
            let half = f64::from(p[0]) / 2.0;
            assert!((f64::from(p[1]) - half).abs() <= 1.0, "{p:?}: the same mix");
        }
    }

    /// An output turned 90 degrees: its logical area is its mode turned, and the picture
    /// shows its framebuffer turned back as the renderer drew it.
    #[test]
    fn a_turned_output_is_turned_back() {
        let out = output((0, 0), (4, 2), 120, Transform::_90, 0);
        let picture = picture(rect(0, 0, 2, 4), 1.0, std::slice::from_ref(&out));
        assert_eq!((picture.width, picture.height), (2, 4));
        for y in 0..4 {
            for x in 0..2 {
                let on_screen =
                    Rect::new(Point::new(x as i32, y as i32), Size::new(1, 1).unwrap()).unwrap();
                let in_fb = Transform::_90
                    .inverse_transform_rect_in(on_screen, Size::new(2, 4).unwrap())
                    .unwrap();
                assert_eq!(
                    px(&picture, x, y),
                    [in_fb.left() as u8, in_fb.top() as u8, 0, 255],
                    "({x}, {y})"
                );
            }
        }
    }

    /// A turned output scaled up next to a bigger one: its pixels are resampled after the
    /// turn (a uniform framebuffer stays uniform, its edges are its own).
    #[test]
    fn a_turned_output_is_resampled_after_its_turn() {
        let turned = filled((0, 0), (4, 2), 120, Transform::_270, |x, _| {
            [x as u8 * 50, 0, 0]
        });
        let bigger = output((2, 0), (2, 2), 240, Transform::Normal, 9);
        let picture = picture(rect(0, 0, 2, 4), 2.0, &[turned, bigger]);
        assert_eq!((picture.width, picture.height), (4, 8));
        // _270: the framebuffer's columns are the output's rows (from the top: x = 0 is the
        // top row of what the user sees, reading the transform's map).
        let column: Vec<u8> = (0..8).map(|y| px(&picture, 0, y)[0]).collect();
        let mut sorted = column.clone();
        sorted.sort_unstable();
        assert!(
            column == sorted || column.iter().rev().copied().eq(sorted.iter().copied()),
            "monotonic along the turned axis: {column:?}"
        );
        assert_eq!(column.first().min(column.last()), Some(&0));
        assert_eq!(column.first().max(column.last()), Some(&150));
        assert!(column.iter().any(|v| v % 50 != 0), "mixed: {column:?}");
    }

    /// An area across an output's edge, at a negative origin: what lies off every output is
    /// transparent, the rest the output's.
    #[test]
    fn an_area_off_the_outputs_is_transparent_there() {
        let out = output((-10, -10), (4, 4), 120, Transform::Normal, 5);
        let picture = picture(rect(-12, -12, 4, 4), 1.0, &[out]);
        assert_eq!(px(&picture, 0, 0), CLEAR);
        assert_eq!(px(&picture, 1, 3), CLEAR);
        assert_eq!(px(&picture, 2, 2), [0, 0, 5, 255]);
        assert_eq!(px(&picture, 3, 3), [1, 1, 5, 255]);
    }

    /// Two outputs apart: the desktop between them is transparent, each shows its own.
    #[test]
    fn the_gap_between_two_outputs_apart_is_transparent() {
        let left = output((0, 0), (2, 2), 120, Transform::Normal, 1);
        let right = output((6, 0), (2, 2), 120, Transform::Normal, 2);
        let picture = picture(rect(0, 0, 8, 2), 1.0, &[left, right]);
        assert_eq!(px(&picture, 1, 1), [1, 1, 1, 255]);
        for x in 2..6 {
            assert_eq!(px(&picture, x, 0), CLEAR, "x {x}");
        }
        assert_eq!(px(&picture, 6, 0), [0, 0, 2, 255]);
    }

    /// m6-plan 3 の 56: an output at scale 16 next to one at 1: the picture is at 16, the
    /// first's one pixel spread over 16 by 16 of the picture's, uniform since it has no
    /// neighbour.
    #[test]
    fn an_output_at_scale_16_sets_the_picture_s_scale() {
        let small = output((0, 0), (1, 1), 120, Transform::Normal, 3);
        let big = output((1, 0), (16, 16), 1920, Transform::Normal, 4);
        let picture = picture(rect(0, 0, 2, 1), 16.0, &[small, big]);
        assert_eq!((picture.width, picture.height), (32, 16));
        for y in 0..16 {
            for x in 0..16 {
                assert_eq!(px(&picture, x, y), [0, 0, 3, 255]);
            }
            assert_eq!(px(&picture, 16 + 5, y), [5, y as u8, 4, 255]);
        }
    }
}
