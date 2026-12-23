// SPDX-License-Identifier: GPL-3.0-or-later
//! A screenshot's picture made of the outputs' (m3-plan P6a; m6-plan 3 の 56): an area of the
//! desktop at one scale (the largest of the outputs under it that the limits allow), in
//! RGBA. Each pixel is the output's under its centre, through that output's scale and
//! transform: the output's own pixel where its scale is the picture's, else its pixels
//! resampled linearly (an output of another scale scaled up or down); transparent where no
//! output is. An output is read back only where the picture shows it ([`region_shown`]), and
//! a picture that is one upright output's own pixels is made in their memory. Pure.

use koke_geom::{
    Framebuffer, GlobalLogical, OutputFrame, OutputPhysical, Point, Rect, Size, Transform,
};

use super::limits::PictureSize;
use crate::output::capture::HostImage;

/// What one output showed: where it is on the desktop and its framebuffer's pixels.
#[derive(Clone, Debug)]
pub(crate) struct OutputPicture {
    pub(crate) frame: OutputFrame,
    /// The part of its framebuffer read back: at least the picture's ([`region_shown`]).
    pub(crate) region: Rect<i32, Framebuffer>,
    /// The region's pixels.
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
    outputs: Vec<OutputPicture>,
) -> Picture {
    let rgba = match in_place(area, scale, size, outputs) {
        Ok(rgba) => rgba,
        Err(outputs) => sampled(area, scale, size, &outputs),
    };
    Picture {
        width: size.width,
        height: size.height,
        rgba,
    }
}

/// The part of output `frame`'s framebuffer that a picture ([`compose`]) of `area` at `scale`
/// of `size` shows: the pixels under the picture's pixels' centres, with their neighbours
/// where they are resampled; at least one pixel.
pub(crate) fn region_shown(
    frame: &OutputFrame,
    area: Rect<i32, GlobalLogical>,
    scale: f64,
    size: PictureSize,
) -> Rect<i32, Framebuffer> {
    let own = frame.scale().as_f64();
    let physical = frame.physical_size();
    let beside = if own == scale { 0.0 } else { 1.0 };
    let span = |edge: i32, pixels: u32, origin: i32, extent: i32| {
        let on_output = |v: f64| (f64::from(edge) + v / scale - f64::from(origin)) * own;
        let index = |v: f64| v.floor().clamp(0.0, f64::from(extent - 1)) as i32;
        let last = f64::from(pixels) - 0.5;
        (
            index(on_output(0.5) - beside),
            index(on_output(last) + beside) + 1,
        )
    };
    let (left, right) = span(area.left(), size.width, frame.origin().x(), physical.w());
    let (top, bottom) = span(area.top(), size.height, frame.origin().y(), physical.h());
    Rect::<i32, OutputPhysical>::from_edges(left, top, right, bottom)
        .ok()
        .and_then(|shown| {
            (frame.transform())
                .inverse_transform_rect_in(shown, physical)
                .ok()
        })
        .unwrap_or_else(|| Rect::from_size(frame.mode_size()))
}

/// The picture's pixels in the memory its one output's were read back into, if that output is
/// upright and what was read back of it is the picture, pixel for pixel; else the outputs.
fn in_place(
    area: Rect<i32, GlobalLogical>,
    scale: f64,
    size: PictureSize,
    mut outputs: Vec<OutputPicture>,
) -> Result<Vec<u8>, Vec<OutputPicture>> {
    let is_the_picture = |OutputPicture { frame, region, .. }: &OutputPicture| {
        let on_output = |edge: i32, origin: i32| (f64::from(edge) - f64::from(origin)) * scale;
        frame.transform() == Transform::Normal
            && frame.scale().as_f64() == scale
            // Under 1, an area smaller than a pixel is one whose centre may be off the output.
            && scale >= 1.0
            && frame.logical_rect().intersection(&area) == Some(area)
            && on_output(area.left(), frame.origin().x()) == f64::from(region.left())
            && on_output(area.top(), frame.origin().y()) == f64::from(region.top())
            && i64::from(region.width()) == i64::from(size.width)
            && i64::from(region.height()) == i64::from(size.height)
    };
    match &outputs[..] {
        [only] if is_the_picture(only) && only.image.size == only.region.size() => {}
        _ => return Err(outputs),
    }
    let only = outputs.pop().expect("one output");
    // Fewer bytes than their size show nothing, as they do sampled.
    let mut rgba = only.image.into_packed().ok_or(outputs)?;
    for [_, _, _, alpha] in rgba.as_chunks_mut::<4>().0 {
        *alpha = u8::MAX;
    }
    Ok(rgba)
}

/// The picture's pixels, each sampled from the output under its centre.
fn sampled(
    area: Rect<i32, GlobalLogical>,
    scale: f64,
    size: PictureSize,
    outputs: &[OutputPicture],
) -> Vec<u8> {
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
    rgba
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
/// framebuffer; none outside what was read back.
fn texel(picture: &OutputPicture, x: i32, y: i32) -> Option<[u8; 3]> {
    let frame = &picture.frame;
    let pixel = Rect::new(Point::new(x, y), Size::new(1, 1).ok()?).ok()?;
    let in_fb = frame
        .transform()
        .inverse_transform_rect_in(pixel, frame.physical_size())
        .ok()?;
    let (image, region) = (&picture.image, &picture.region);
    if !region.contains_point(in_fb.origin()) {
        return None;
    }
    let column = (in_fb.left() - region.left()) as usize;
    let row = (in_fb.top() - region.top()) as usize;
    let start = row * image.stride + column * 4;
    image.bytes.get(start..start + 3)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use koke_geom::Scale120;

    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect<i32, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).unwrap()).unwrap()
    }

    /// The picture of `area` at `scale` from `outputs`, at the area's size: the same whether
    /// they were read back whole or only where the picture shows them.
    fn picture(area: Rect<i32, GlobalLogical>, scale: f64, outputs: &[OutputPicture]) -> Picture {
        let size = PictureSize::of(area, scale).expect("within the limits");
        let whole = sampled(area, scale, size, outputs);
        let cropped = (outputs.iter())
            .map(|output| cropped(output, region_shown(&output.frame, area, scale, size)))
            .collect();
        let picture = compose(area, scale, size, cropped);
        assert_eq!(picture.rgba, whole, "the crops show what the outputs do");
        assert_eq!(compose(area, scale, size, outputs.to_vec()), picture);
        picture
    }

    /// `output` read back within `region` alone.
    fn cropped(output: &OutputPicture, region: Rect<i32, Framebuffer>) -> OutputPicture {
        let (row, stride) = (region.width() as usize * 4, output.image.stride);
        let left = region.left() as usize * 4;
        let bytes = (region.top()..region.bottom())
            .flat_map(|y| {
                let start = y as usize * stride + left;
                &output.image.bytes[start..start + row]
            })
            .copied()
            .collect();
        OutputPicture {
            frame: output.frame,
            region,
            image: HostImage {
                size: region.size(),
                stride: row,
                bytes,
            },
        }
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
            region: Rect::from_size(size),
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

    /// An upright output's own pixels are made the picture where they were read back, without a
    /// second buffer: the whole output, or an area of it (at a scale that keeps the area on
    /// whole pixels).
    #[test]
    fn an_upright_output_at_its_own_scale_is_made_in_place() {
        for (scale, area) in [
            (120, rect(0, 0, 8, 6)),
            (120, rect(3, 1, 4, 4)),
            (240, rect(1, 2, 3, 1)),
            (180, rect(2, 0, 2, 4)),
        ] {
            let out = output((0, 0), (8, 6), scale, Transform::Normal, 7);
            let at = f64::from(scale) / 120.0;
            let area = area.intersection(&out.frame.logical_rect()).unwrap();
            let expected = picture(area, at, std::slice::from_ref(&out));
            let size = PictureSize::of(area, at).unwrap();
            let read = cropped(&out, region_shown(&out.frame, area, at, size));
            let memory = read.image.bytes.as_ptr();
            let made = compose(area, at, size, vec![read]);
            assert_eq!(made, expected, "{scale}: {area:?}");
            assert_eq!(made.rgba.as_ptr(), memory, "{scale}: {area:?}");
        }
    }

    /// Only what the picture shows of an output is read back: an area's own pixels, turned with
    /// the output, one more on each side where they are resampled, and never past its edge.
    #[test]
    fn an_output_is_read_back_where_the_picture_shows_it() {
        let region = |scale, transform, at: f64, area| {
            let out = output((10, 0), (40, 20), scale, transform, 0);
            let size = PictureSize::of(area, at).unwrap();
            let r = region_shown(&out.frame, area, at, size);
            (r.left(), r.top(), r.width(), r.height())
        };
        let upright = Transform::Normal;
        assert_eq!(region(120, upright, 1.0, rect(12, 3, 5, 4)), (2, 3, 5, 4));
        assert_eq!(region(240, upright, 2.0, rect(12, 3, 5, 4)), (4, 6, 10, 8));
        assert_eq!(
            region(120, upright, 1.0, rect(0, 0, 100, 100)),
            (0, 0, 40, 20),
            "no more than the output"
        );
        assert_eq!(
            region(120, upright, 2.0, rect(12, 3, 5, 4)),
            (1, 2, 7, 6),
            "resampled: a neighbour on each side"
        );
        // Turned 90°, the framebuffer's last row is the screen's left column.
        assert_eq!(
            region(120, Transform::_90, 1.0, rect(12, 3, 5, 4)),
            (3, 13, 4, 5)
        );
    }

    /// A picture sampled from crops is the one of the whole outputs, whatever their scales,
    /// turns and places and the picture's area.
    #[test]
    fn crops_show_what_whole_outputs_do() {
        for transform in [
            Transform::Normal,
            Transform::_90,
            Transform::_180,
            Transform::_270,
            Transform::Flipped,
            Transform::Flipped90,
        ] {
            for (first, second) in [(120, 120), (150, 120), (180, 240), (200, 160)] {
                let left = output((-5, 2), (24, 18), first, transform, 1);
                let edge = left.frame.logical_rect().right();
                let right = output((edge, 0), (20, 16), second, Transform::Normal, 2);
                let both = [left, right];
                for area in [
                    rect(-5, 2, 6, 5),
                    rect(-3, 3, 1, 1),
                    rect(edge - 3, 1, 6, 7),
                    rect(-8, -1, 40, 30),
                ] {
                    for at in [first, second] {
                        picture(area, f64::from(at) / 120.0, &both);
                    }
                    picture(area, f64::from(first) / 120.0, &both[..1]);
                }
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
