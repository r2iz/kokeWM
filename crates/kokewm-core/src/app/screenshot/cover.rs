// SPDX-License-Identifier: GPL-3.0-or-later
//! What the cover of one output shows while the user picks (m6-plan 4.6, X2 and X3): the
//! dim over the output, around the area selected or the window that would be taken; the
//! area's frame, its corners' handles and its size's label; the window's frame. Shapes on
//! the output's scanout alone (`elements::scanout`), so that no capture shows the cover
//! (CP-M6-4's J-4586): a cast, a capture session or another screenshot taken while the user
//! picks show the desktop as it is, as does the pick's own picture.

use koke_geom::{GlobalLogical, Point, Rect};
use smithay::backend::renderer::Color32F;

use super::label;
use super::select::corners;
use crate::elements::scene::ScanoutShape;

/// The dim's alpha (m6-plan 4.6; inferred).
const DIM_ALPHA: f32 = 0.4;
/// The area's frame: its width outside the area, in logical pixels (inferred).
const FRAME: f64 = 2.0;
/// The radius of a corner's handle (inferred).
const HANDLE: f64 = 5.0;
/// The width of the ring around a handle (inferred).
const HANDLE_RING: f64 = 1.5;
/// The window's frame: its width outside the window (inferred).
const CANDIDATE: f64 = 3.0;
/// The label's text height, its padding, its corners' radius, its distance below the area
/// and its strokes' width (inferred).
const LABEL_TEXT: f64 = 12.0;
const LABEL_PAD: f64 = 5.0;
const LABEL_RADIUS: f64 = 4.0;
const LABEL_GAP: f64 = 8.0;
const LABEL_STROKE: f64 = 1.6;

/// What the cover shows on each output.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Cover {
    /// The area selected (dragged or held), undimmed, framed, with handles.
    pub(crate) area: Option<Rect<i32, GlobalLogical>>,
    /// The size in pixels of the picture the area makes, labelled under it.
    pub(crate) label: Option<(u32, u32)>,
    /// The window that a click would take, undimmed and framed (with no area selected).
    pub(crate) candidate: Option<Rect<i32, GlobalLogical>>,
    /// The outputs' rectangles: the label lies on one of them (CP-M6-4 I1-4).
    pub(crate) desktop: Vec<Rect<f64, GlobalLogical>>,
}

impl Cover {
    /// The cover's shapes over `output` (the output's rectangle on the desktop), front to
    /// back: the label, the handles, the frames, then the dim over all of the output but
    /// the area (or the window), in up to four pieces. A shape off the output is left out.
    pub(crate) fn shapes(&self, output: Rect<f64, GlobalLogical>) -> Vec<ScanoutShape> {
        let white = Color32F::new(1.0, 1.0, 1.0, 1.0);
        let mut shapes = Vec::new();
        if let Some(area) = self.area {
            let area_f = area.to_f64();
            if let Some(size) = self.label {
                shapes.extend(self.label_shapes(area_f, size));
            }
            for around in corners(area).into_iter().filter_map(|c| square(c, HANDLE)) {
                shapes.push(ScanoutShape::Border {
                    rect: around,
                    radius: HANDLE,
                    width: HANDLE_RING,
                    color: Color32F::new(0.0, 0.0, 0.0, 0.6),
                });
                shapes.push(ScanoutShape::Fill {
                    rect: around,
                    radius: HANDLE,
                    color: white,
                });
            }
            shapes.push(ScanoutShape::Border {
                rect: grown(area_f, FRAME),
                radius: 0.0,
                width: FRAME,
                color: white,
            });
        } else if let Some(window) = self.candidate {
            shapes.push(ScanoutShape::Border {
                rect: grown(window.to_f64(), CANDIDATE),
                radius: 0.0,
                width: CANDIDATE,
                color: Color32F::new(0.1, 0.4, 0.95, 1.0),
            });
        }
        let hole = self.area.or(self.candidate).map(|r| r.to_f64());
        shapes.extend(dim(output, hole));
        shapes.retain(|shape| {
            shape
                .bounds()
                .is_some_and(|b| b.intersection(&output).is_some())
        });
        shapes
    }

    /// The label of `size` under `area` on the output that carries it ([`label_output`]):
    /// centred under the area, inside its bottom if it would go past that output's, and
    /// within that output's left, right, bottom and top edges (CP-M6-4 I1-4, CP-M6-R R1-4: an
    /// output shorter than another would otherwise show it nowhere). Its strokes, then its
    /// background; none without an output under the area.
    fn label_shapes(&self, area: Rect<f64, GlobalLogical>, size: (u32, u32)) -> Vec<ScanoutShape> {
        let Some(on) = label_output(area, &self.desktop) else {
            return Vec::new();
        };
        let text = label::size_text(size.0, size.1);
        let w = label::width(&text, LABEL_TEXT) + 2.0 * LABEL_PAD;
        let h = LABEL_TEXT + 2.0 * LABEL_PAD;
        let left = (area.left() + (area.width() - w) / 2.0)
            .min(on.right() - w)
            .max(on.left());
        let below = area.bottom() + LABEL_GAP;
        let top = if below + h <= on.bottom() {
            below
        } else {
            // An area past the output's bottom (on another output) has it at that bottom; a
            // label taller than the output keeps its top on it.
            (area.bottom() - LABEL_GAP - h)
                .min(on.bottom() - h)
                .max(on.top())
        };
        let Ok(back) = Rect::from_edges(left, top, left + w, top + h) else {
            return Vec::new();
        };
        let ink = Color32F::new(1.0, 1.0, 1.0, 1.0);
        let origin = Point::new(left + LABEL_PAD, top + LABEL_PAD);
        let mut shapes: Vec<ScanoutShape> = label::strokes(&text, origin, LABEL_TEXT)
            .into_iter()
            .map(|(from, to)| ScanoutShape::Segment {
                from,
                to,
                width: LABEL_STROKE,
                color: ink,
            })
            .collect();
        shapes.push(ScanoutShape::Fill {
            rect: back,
            radius: LABEL_RADIUS,
            color: Color32F::new(0.0, 0.0, 0.0, 0.75),
        });
        shapes
    }
}

/// The output of `desktop` that carries the label of `area`: the one under the middle of the
/// area's bottom edge, else the one most of the area lies on; none if no output shows any of
/// it.
fn label_output(
    area: Rect<f64, GlobalLogical>,
    desktop: &[Rect<f64, GlobalLogical>],
) -> Option<Rect<f64, GlobalLogical>> {
    let anchor = Point::new(
        area.left() + area.width() / 2.0,
        (area.bottom() - 0.5).max(area.top()),
    );
    let shown = |o: &Rect<f64, GlobalLogical>| {
        o.intersection(&area)
            .map_or(0.0, |part| part.width() * part.height())
    };
    desktop
        .iter()
        .find(|o| o.contains_point(anchor))
        .or_else(|| {
            desktop
                .iter()
                .filter(|o| shown(o) > 0.0)
                .max_by(|a, b| shown(a).total_cmp(&shown(b)))
        })
        .copied()
}

/// The dim over `output` but `hole`: up to four pieces (above it, under it, left and right
/// of it), the whole output without a hole on it.
fn dim(
    output: Rect<f64, GlobalLogical>,
    hole: Option<Rect<f64, GlobalLogical>>,
) -> Vec<ScanoutShape> {
    let fill = |rect| ScanoutShape::Fill {
        rect,
        radius: 0.0,
        color: Color32F::new(0.0, 0.0, 0.0, DIM_ALPHA),
    };
    let Some(hole) = hole.and_then(|h| h.intersection(&output)) else {
        return vec![fill(output)];
    };
    [
        Rect::from_edges(output.left(), output.top(), output.right(), hole.top()),
        Rect::from_edges(
            output.left(),
            hole.bottom(),
            output.right(),
            output.bottom(),
        ),
        Rect::from_edges(output.left(), hole.top(), hole.left(), hole.bottom()),
        Rect::from_edges(hole.right(), hole.top(), output.right(), hole.bottom()),
    ]
    .into_iter()
    .filter_map(|piece| piece.ok().filter(|r| r.width() > 0.0 && r.height() > 0.0))
    .map(fill)
    .collect()
}

/// `rect` grown by `by` on each side.
fn grown(rect: Rect<f64, GlobalLogical>, by: f64) -> Rect<f64, GlobalLogical> {
    rect.grown(by).unwrap_or(rect)
}

/// The square around `centre` reaching `r` from it.
fn square(centre: Point<f64, GlobalLogical>, r: f64) -> Option<Rect<f64, GlobalLogical>> {
    Rect::from_edges(
        centre.x() - r,
        centre.y() - r,
        centre.x() + r,
        centre.y() + r,
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use koke_geom::Size;

    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).unwrap()).unwrap()
    }

    fn irect(x: i32, y: i32, w: i32, h: i32) -> Rect<i32, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).unwrap()).unwrap()
    }

    const DIM: [f32; 4] = [0.0, 0.0, 0.0, DIM_ALPHA];

    /// The dim pieces of `shapes`: the fills of the dim's color.
    fn dims(shapes: &[ScanoutShape]) -> Vec<Rect<f64, GlobalLogical>> {
        shapes
            .iter()
            .filter_map(|s| match *s {
                ScanoutShape::Fill { rect, color, .. }
                    if [color.r(), color.g(), color.b(), color.a()] == DIM =>
                {
                    Some(rect)
                }
                _ => None,
            })
            .collect()
    }

    fn count(shapes: &[ScanoutShape], kind: fn(&ScanoutShape) -> bool) -> usize {
        shapes.iter().filter(|s| kind(s)).count()
    }

    fn cover(area: Option<Rect<i32, GlobalLogical>>) -> Cover {
        Cover {
            area,
            desktop: vec![rect(0.0, 0.0, 1920.0, 1080.0)],
            ..Cover::default()
        }
    }

    /// The label's background among `shapes`.
    fn label_back(shapes: &[ScanoutShape]) -> Option<Rect<f64, GlobalLogical>> {
        shapes.iter().find_map(|s| match *s {
            ScanoutShape::Fill { rect, radius, .. } if radius == LABEL_RADIUS => Some(rect),
            _ => None,
        })
    }

    /// m6-plan 4.6: without an area or a window, the whole output is dimmed (black at 0.4,
    /// premultiplied), and nothing else shows.
    #[test]
    fn without_a_selection_the_whole_output_is_dimmed() {
        let output = rect(1280.0, 0.0, 1920.0, 1080.0);
        let shapes = cover(None).shapes(output);
        assert_eq!(shapes.len(), 1);
        assert_eq!(dims(&shapes), [output]);
    }

    /// The area stays undimmed: four pieces around it, none where it reaches the output's
    /// edge, and only its part on the output counts.
    #[test]
    fn the_area_is_left_out_of_the_dim() {
        let output = rect(0.0, 0.0, 100.0, 50.0);
        let inside = cover(Some(irect(10, 20, 30, 10))).shapes(output);
        assert_eq!(
            dims(&inside),
            [
                rect(0.0, 0.0, 100.0, 20.0),
                rect(0.0, 30.0, 100.0, 20.0),
                rect(0.0, 20.0, 10.0, 10.0),
                rect(40.0, 20.0, 60.0, 10.0),
            ]
        );
        let across = cover(Some(irect(-20, -5, 70, 100))).shapes(output);
        assert_eq!(
            dims(&across),
            [rect(50.0, 0.0, 50.0, 50.0)],
            "an area over the left edge and past the top and bottom"
        );
        let elsewhere = cover(Some(irect(200, 0, 10, 10))).shapes(output);
        assert_eq!(dims(&elsewhere), [output], "an area on another output");
        assert_eq!(
            elsewhere.len(),
            1,
            "its frame and handles are not on this output"
        );
    }

    /// m6-plan 4.6: the area has a frame just outside it and a handle at each corner, and
    /// its label under it, all in front of the dim.
    #[test]
    fn the_area_is_framed_with_handles_and_its_label() {
        let output = rect(0.0, 0.0, 1920.0, 1080.0);
        let mut c = cover(Some(irect(100, 100, 300, 200)));
        c.label = Some((450, 300));
        let shapes = c.shapes(output);
        let frames: Vec<_> = shapes
            .iter()
            .filter_map(|s| match *s {
                ScanoutShape::Border {
                    rect,
                    radius: 0.0,
                    width,
                    ..
                } => Some((rect, width)),
                _ => None,
            })
            .collect();
        assert_eq!(frames, [(rect(98.0, 98.0, 304.0, 204.0), FRAME)]);
        let handles: Vec<_> = shapes
            .iter()
            .filter_map(|s| match *s {
                ScanoutShape::Fill { rect, radius, .. } if radius == HANDLE => Some(rect),
                _ => None,
            })
            .collect();
        assert_eq!(
            handles,
            [
                rect(95.0, 95.0, 10.0, 10.0),
                rect(395.0, 95.0, 10.0, 10.0),
                rect(395.0, 295.0, 10.0, 10.0),
                rect(95.0, 295.0, 10.0, 10.0),
            ]
        );
        let strokes = count(&shapes, |s| matches!(s, ScanoutShape::Segment { .. }));
        assert_eq!(strokes, 4 + 5 + 6 + 2 + 5 + 6 + 6, "450 × 300");
        let back = shapes
            .iter()
            .find_map(|s| match *s {
                ScanoutShape::Fill { rect, radius, .. } if radius == LABEL_RADIUS => Some(rect),
                _ => None,
            })
            .expect("the label's background");
        assert_eq!(back.top(), 308.0, "under the area");
        assert!(
            (back.left() + back.width() / 2.0 - 250.0).abs() < 1e-9,
            "centred"
        );
        let first_dim = shapes
            .iter()
            .position(|s| dims(std::slice::from_ref(s)).len() == 1)
            .expect("a dim");
        assert_eq!(first_dim, shapes.len() - 4, "the dim is at the back");

        let mut low = cover(Some(irect(100, 1000, 300, 70)));
        low.label = Some((450, 105));
        let shapes = low.shapes(output);
        let back = shapes
            .iter()
            .find_map(|s| match *s {
                ScanoutShape::Fill { rect, radius, .. } if radius == LABEL_RADIUS => Some(rect),
                _ => None,
            })
            .expect("the label's background");
        assert!(
            back.bottom() <= 1070.0,
            "inside the area, above its bottom: {back:?}"
        );
    }

    /// With no area, the window a click would take is undimmed and framed.
    #[test]
    fn the_window_under_the_pointer_is_undimmed_and_framed() {
        let output = rect(0.0, 0.0, 1280.0, 800.0);
        let c = Cover {
            candidate: Some(irect(10, 20, 200, 100)),
            desktop: vec![output],
            ..Cover::default()
        };
        let shapes = c.shapes(output);
        assert_eq!(dims(&shapes).len(), 4);
        assert_eq!(
            shapes[0],
            ScanoutShape::Border {
                rect: rect(7.0, 17.0, 206.0, 106.0),
                radius: 0.0,
                width: CANDIDATE,
                color: Color32F::new(0.1, 0.4, 0.95, 1.0),
            }
        );
        let with_area = Cover {
            area: Some(irect(500, 500, 10, 10)),
            ..c
        };
        let shapes = with_area.shapes(output);
        assert!(
            !shapes
                .iter()
                .any(|s| matches!(s, ScanoutShape::Border { width, .. } if *width == CANDIDATE)),
            "an area selected takes the window's place"
        );
    }

    /// CP-M6-4 I1-4: on a desktop of a 1920x1080 output left of a 2560x1440 one, the label of
    /// an area at the bottom of the left one goes inside the area on it (not under it, past
    /// its bottom, where no output shows it), and the label of an area by its right edge
    /// stays within it; the right one shows neither. An area on the taller one still has its
    /// label under it.
    #[test]
    fn the_label_lies_on_the_output_under_the_area() {
        let left = rect(0.0, 0.0, 1920.0, 1080.0);
        let right = rect(1920.0, 0.0, 2560.0, 1440.0);
        let labelled = |area| Cover {
            area: Some(area),
            label: Some((400, 70)),
            desktop: vec![left, right],
            ..Cover::default()
        };
        let low = labelled(irect(100, 1000, 400, 70));
        let back = label_back(&low.shapes(left)).expect("on the left output");
        assert!(
            back.bottom() <= 1070.0 && back.top() >= 0.0,
            "inside the area: {back:?}"
        );
        assert!(label_back(&low.shapes(right)).is_none());

        let edge = labelled(irect(1900, 1000, 20, 70));
        let back = label_back(&edge.shapes(left)).expect("on the left output");
        assert!(
            back.right() <= 1920.0 && back.bottom() <= 1080.0,
            "within the left output: {back:?}"
        );
        assert!(label_back(&edge.shapes(right)).is_none(), "not across");

        let tall = labelled(irect(2000, 1000, 400, 70));
        let back = label_back(&tall.shapes(right)).expect("on the right output");
        assert_eq!(back.top(), 1078.0, "under the area");
    }

    /// CP-M6-R R1-4 (J-5075: the label lies on the output that carries it): an area from the
    /// left one of a 1920x1080 output left of a 2560x1440 one, reaching past the left one's
    /// bottom on the right one ((100, 1000) to (2100, 1400): the middle of its bottom edge is
    /// on neither, most of it is on the left one) has its label on the left one, above that
    /// output's bottom, not where only the right one would show it; the right one shows none.
    #[test]
    fn the_label_of_an_area_past_its_outputs_bottom_lies_on_that_output() {
        let left = rect(0.0, 0.0, 1920.0, 1080.0);
        let right = rect(1920.0, 0.0, 2560.0, 1440.0);
        let c = Cover {
            area: Some(irect(100, 1000, 2000, 400)),
            label: Some((3000, 600)),
            desktop: vec![left, right],
            ..Cover::default()
        };
        let back = label_back(&c.shapes(left)).expect("on the left output");
        assert!(
            back.top() >= left.top() && back.bottom() <= left.bottom(),
            "within the left output's height: {back:?}"
        );
        assert!(
            back.left() >= left.left() && back.right() <= left.right(),
            "within its width: {back:?}"
        );
        assert!(
            label_back(&c.shapes(right)).is_none(),
            "not on the right one"
        );
    }
}
