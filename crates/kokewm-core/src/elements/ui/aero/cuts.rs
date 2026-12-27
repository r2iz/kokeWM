// SPDX-License-Identifier: GPL-3.0-or-later
//! What is left of a box around the client's hole, as rectangles that meet each other, and where
//! they are drawn when an effect maps the box ([`Cuts::under`]).
//!
//! The mapped client covers its edge's pixels in part, so that a line between the box and the
//! hole goes a little into the hole: what lies behind the window does not show through. The
//! rectangles that meet on a line go with it together: no pixel is left out between two of them,
//! or drawn twice.
//!
//! | The map | A line beside the hole | A line within what is left | The box's own edge |
//! |---|---|---|---|
//! | scales and moves | to the next whole px toward the hole | to the nearest whole px | past it, so that the box's shape covers it once |
//! | turns or tilts | half a px toward the hole | as it is | past it, as far as the shape's coverage reaches |
//!
//! What a client leaves out of its blur region is a hole only where something lies over the glass
//! there ([`Cuts::beside`]). A line is beside the hole if every part that ends on it does so beside
//! what lies over it: one that is beside a gap anywhere stays as it is, so that no gap is filled
//! (a thin line may then show along what lies over the glass beside the same line).
//!
//! Upright, the parts stay rectangles that the shape's clip cuts ([`ShapePlace::clip`]); else
//! each is drawn as [`Piece`]s, cut along every line so that two of them share their corners.
//!
//! [`ShapePlace::clip`]: crate::elements::effect::ShapePlace

use std::hash::Hasher;
use std::rc::Rc;

use koke_geom::{Homography, OutputPhysical, Point, Rect};

use super::pieces::keeps_upright;
use crate::elements::commit::DrawnBits;
use crate::elements::fold::{Piece, pixel};

type Map = Homography<OutputPhysical, OutputPhysical>;
type Part = Rect<f64, OutputPhysical>;

/// How near a whole px a line is taken to lie on it (what a map's rounding leaves).
const ON_PX: f64 = 1e-3;
/// How far a line beside the hole goes into it where the parts are not upright, in the output's
/// px: every pixel whose middle lies there is covered whole by the client or drawn.
const UNDER_PX: f64 = 0.5;
/// How far past the box its own edges go there: the pixels its shape covers in part, and what a
/// turned pixel's corner reaches.
const PAST_PX: f64 = 1.5;

/// What is drawn of a box: parts that meet and do not overlap.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Cuts {
    /// Upright, in the units the box lies in.
    Boxes(Rc<[Part]>),
    /// Each drawn through its own map onto the output.
    Pieces(Rc<[Piece]>),
}

impl DrawnBits for Cuts {
    fn feed<H: Hasher>(&self, h: &mut H) {
        match self {
            Self::Boxes(parts) => (0u8, &parts[..]).feed(h),
            Self::Pieces(pieces) => (1u8, &pieces[..]).feed(h),
        }
    }
}

/// One of the parts of a box ([`Cuts::Boxes`]), beside the others.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cut {
    all: Rc<[Part]>,
    at: usize,
}

impl Cut {
    /// Each of `parts`.
    pub(crate) fn each(parts: impl Into<Rc<[Part]>>) -> impl Iterator<Item = Self> {
        let all: Rc<[Part]> = parts.into();
        (0..all.len()).map(move |at| Self {
            all: all.clone(),
            at,
        })
    }

    /// The part, as it lies.
    pub(crate) fn rect(&self) -> Part {
        self.all[self.at]
    }

    /// Where the part is drawn on the output when `map` draws the box `whole`; `None` if nothing
    /// is left of it there.
    pub(crate) fn under(&self, whole: &Part, map: &Map) -> Option<Cuts> {
        let lines = Lines::of(&self.all, |_| true, whole, map)?;
        lines.drawn(&self.all[self.at..=self.at], map)
    }
}

/// A part alone: what is beside it is not drawn.
impl From<Part> for Cut {
    fn from(part: Part) -> Self {
        Self {
            all: [part].into(),
            at: 0,
        }
    }
}

impl Cuts {
    /// Where `parts` are drawn on the output when `map` draws the box `whole`, as
    /// [`Self::under`], but with a hole beside them only where `is_hole` says so of the px along
    /// their edges that they leave out.
    pub(crate) fn beside(
        parts: &[Part],
        is_hole: impl Fn(&Part) -> bool,
        whole: &Part,
        map: &Map,
    ) -> Option<Self> {
        Lines::of(parts, is_hole, whole, map)?.drawn(parts, map)
    }

    /// Where the parts are drawn on the output when `map` draws the box `whole`; `None` if
    /// nothing is left of them there. (Those drawn as pieces already keep their maps, `map`
    /// after them.)
    pub(crate) fn under(&self, whole: &Part, map: &Map) -> Option<Self> {
        match self {
            Self::Boxes(parts) => Self::beside(parts, |_| true, whole, map),
            Self::Pieces(pieces) => {
                let mapped = pieces.iter().map(|piece| Piece {
                    map: piece.map.then(map),
                    ..*piece
                });
                Some(Self::Pieces(mapped.collect()))
            }
        }
    }
}

/// The lines that cut a box, and where each goes when a map draws the box.
struct Lines {
    upright: bool,
    across: Vec<Line>,
    down: Vec<Line>,
}

#[derive(Copy, Clone, Debug)]
struct Line {
    /// Where it lies.
    at: f64,
    /// Where it is drawn, in the same units.
    drawn: f64,
}

/// What lies beside a line within the box.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Beside {
    /// The hole, after the line (to its right, below it).
    HoleAfter,
    HoleBefore,
    /// What is left on both sides wherever the line parts anything, the hole on either, or a gap.
    Neither,
}

impl Lines {
    /// The lines of `parts` of the box `whole` as `map` draws it, with holes beside them where
    /// `is_hole` says so ([`Cuts::beside`]); `None` if the map does not draw the box.
    fn of(
        parts: &[Part],
        is_hole: impl Fn(&Part) -> bool,
        whole: &Part,
        map: &Map,
    ) -> Option<Self> {
        let edges = |ends: fn(&Part) -> [f64; 2]| {
            let mut at: Vec<f64> = parts.iter().chain([whole]).flat_map(ends).collect();
            at.sort_unstable_by(f64::total_cmp);
            at.dedup();
            at
        };
        let (xs, ys) = (
            edges(|r| [r.left(), r.right()]),
            edges(|r| [r.top(), r.bottom()]),
        );
        // Which of the cells between the lines are left, a row of them after another.
        let columns = xs.len() - 1;
        let mut left = vec![false; columns * (ys.len() - 1)];
        let line = |lines: &[f64], at: f64| lines.partition_point(|&line| line < at);
        for part in parts {
            let across = line(&xs, part.left())..line(&xs, part.right());
            for y in line(&ys, part.top())..line(&ys, part.bottom()) {
                left[y * columns..][across.clone()].fill(true);
            }
        }
        let left = |x: usize, y: usize| left[y * columns + x];
        let hole = |[l, r]: [f64; 2], [t, b]: [f64; 2]| {
            Rect::from_edges(l, t, r, b).is_ok_and(|strip| is_hole(&strip))
        };
        let across = beside(&xs, &ys, left, hole);
        let down = beside(&ys, &xs, |y, x| left(x, y), |y, x| hole(x, y));
        let upright = keeps_upright(map);
        if upright {
            let [[sx, _, tx], [_, sy, ty], _] = map.rows();
            return Some(Self {
                upright,
                across: on_whole_px(&xs, &across, sx, tx),
                down: on_whole_px(&ys, &down, sy, ty),
            });
        }
        map.project(*whole).ok()?;
        let ends = |lines: &[f64]| [lines[0], lines[lines.len() - 1]];
        let (left_right, top_bottom) = (ends(&xs), ends(&ys));
        // The most that a px reaches along a line, at its ends.
        let reach = |points: [Point<f64, OutputPhysical>; 2], axis: usize| {
            let reach = points.map(|p| pixel(map, p)[axis]);
            reach[0].max(reach[1])
        };
        let lines = |past: f64| Self {
            upright,
            across: into_the_hole(&xs, &across, past, |x| {
                reach(top_bottom.map(|y| Point::new(x, y)), 0)
            }),
            down: into_the_hole(&ys, &down, past, |y| {
                reach(left_right.map(|x| Point::new(x, y)), 1)
            }),
        };
        let drawn = lines(PAST_PX);
        // Past an edge near the viewer there may be nothing in front of it.
        if drawn
            .whole()
            .is_some_and(|there| map.project(there).is_ok())
        {
            return Some(drawn);
        }
        Some(lines(0.0))
    }

    /// Where the whole box is drawn.
    fn whole(&self) -> Option<Part> {
        let ends = |lines: &[Line]| Some((lines.first()?.drawn, lines.last()?.drawn));
        let ((left, right), (top, bottom)) = (ends(&self.across)?, ends(&self.down)?);
        Rect::from_edges(left, top, right, bottom).ok()
    }

    /// `parts` (of those the lines were made of) as the lines have them on the output.
    fn drawn(&self, parts: &[Part], map: &Map) -> Option<Cuts> {
        let at = |lines: &[Line], v: f64| {
            let line = lines.iter().find(|line| line.at == v);
            line.expect("an edge of a part is a line").drawn
        };
        if self.upright {
            let boxes = parts.iter().filter_map(|part| {
                let left = at(&self.across, part.left());
                let right = at(&self.across, part.right());
                let (top, bottom) = (at(&self.down, part.top()), at(&self.down, part.bottom()));
                let drawn = Rect::from_edges(left, top, right, bottom).ok()?;
                (!drawn.is_empty()).then_some(drawn)
            });
            let boxes: Rc<[Part]> = boxes.collect();
            return (!boxes.is_empty()).then_some(Cuts::Boxes(boxes));
        }
        let cells = |lines: &[Line], from: f64, to: f64| -> Vec<[f64; 2]> {
            (lines.array_windows())
                .filter(|[a, b]| from <= a.at && b.at <= to && a.drawn < b.drawn)
                .map(|[a, b]| [a.drawn, b.drawn])
                .collect()
        };
        let pieces = parts.iter().flat_map(|part| {
            let across = cells(&self.across, part.left(), part.right());
            let down = cells(&self.down, part.top(), part.bottom());
            let cells = down
                .into_iter()
                .flat_map(move |y| across.clone().into_iter().map(move |x| (x, y)));
            cells.filter_map(|([l, r], [t, b])| {
                let cell = Rect::from_edges(l, t, r, b).ok()?;
                Some(Piece::of(&cell, map))
            })
        });
        let pieces: Rc<[Piece]> = pieces.collect();
        (!pieces.is_empty()).then_some(Cuts::Pieces(pieces))
    }
}

/// What lies beside each of `lines` within the box, across `others`: `left` tells whether the cell
/// after the `i`th line and the `j`th of the others is left, `is_hole` whether what is not left
/// between two places, and between two of the others, is the hole.
fn beside(
    lines: &[f64],
    others: &[f64],
    left: impl Fn(usize, usize) -> bool,
    is_hole: impl Fn([f64; 2], [f64; 2]) -> bool,
) -> Vec<Beside> {
    let of = |at: usize| {
        let line = lines[at];
        let (mut after, mut before) = (false, false);
        for (other, along) in others.array_windows().enumerate() {
            let (side, px) = match [left(at - 1, other), left(at, other)] {
                [true, false] => (&mut after, [line, line + 1.0]),
                [false, true] => (&mut before, [line - 1.0, line]),
                _ => continue,
            };
            if !is_hole(px, *along) {
                return Beside::Neither;
            }
            *side = true;
        }
        match (after, before) {
            (true, false) => Beside::HoleAfter,
            (false, true) => Beside::HoleBefore,
            _ => Beside::Neither,
        }
    };
    (1..lines.len() - 1).map(of).collect()
}

/// `lines` (the box's own edges the first and the last) drawn at whole px of the output, which
/// has the point `v` at `v * scale + by`: those within the box as `beside` says.
fn on_whole_px(lines: &[f64], beside: &[Beside], scale: f64, by: f64) -> Vec<Line> {
    let (start, end) = (lines[0], lines[lines.len() - 1]);
    let past = end - start;
    let mut least = f64::NEG_INFINITY;
    let mut drawn = Vec::with_capacity(lines.len());
    drawn.push(Line {
        at: start,
        drawn: start - past,
    });
    for (&at, beside) in lines[1..].iter().zip(beside) {
        let there = at * scale + by;
        let px = match beside {
            Beside::HoleAfter => (there - ON_PX).ceil(),
            Beside::HoleBefore => (there + ON_PX).floor(),
            Beside::Neither => there.round(),
        };
        // Two lines within a px of each other do not pass each other.
        least = px.max(least);
        drawn.push(Line {
            at,
            drawn: (least - by) / scale,
        });
    }
    if lines.len() > 1 {
        drawn.push(Line {
            at: end,
            drawn: end + past,
        });
    }
    drawn
}

/// `lines` (the box's own edges the first and the last) drawn a little into the hole, as `beside`
/// says, and `past` px past the box, where a px of the output reaches `pixel` at a line.
fn into_the_hole(
    lines: &[f64],
    beside: &[Beside],
    past: f64,
    pixel: impl Fn(f64) -> f64,
) -> Vec<Line> {
    let last = lines.len() - 1;
    (lines.iter().enumerate())
        .map(|(i, &at)| {
            // At most halfway to the next line, which may come the other way.
            let toward = |next: f64| (UNDER_PX * pixel(at)).min((next - at).abs() / 2.0);
            let by = match i {
                0 => -past * pixel(at),
                _ if i == last => past * pixel(at),
                _ => match beside[i - 1] {
                    Beside::HoleAfter => toward(lines[i + 1]),
                    Beside::HoleBefore => -toward(lines[i - 1]),
                    Beside::Neither => 0.0,
                },
            };
            let drawn = if by.is_finite() { at + by } else { at };
            Line { at, drawn }
        })
        .collect()
}

#[cfg(test)]
mod tests;
