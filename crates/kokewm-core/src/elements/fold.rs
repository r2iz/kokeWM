// SPDX-License-Identifier: GPL-3.0-or-later
//! A face of the cube bent about its vertical lines (ADR-027 decision 4): flat strips side by
//! side, each a plane that the eye sees through a map of its own ([`Fold`]), so that what lies
//! on the face is still drawn as planes are, without a mesh of its own, a depth buffer or
//! multisampling. What an element draws is cut along the lines into [`Piece`]s; two pieces that
//! meet on a line share its two ends, so no pixel along it is left out or drawn twice.
//!
//! | An edge of what is drawn | |
//! |---|---|
//! | between two strips | cut on the line, hard: the other side continues it |
//! | the last line before the face turns its back, and the face's own edges | covered by the distance to them, as a plane's edges are |
//! | where a window with a turn of its own crosses one of those | cut on it, hard, as on a flat face's edge |
//!
//! Pure.

use std::hash::Hasher;
use std::ops::Range;

use koke_geom::{Homography, OutputPhysical, Point, Rect};
use koke_render::ops::Gradient;
use smithay::utils::{Physical, Rectangle};

use super::commit::DrawnBits;
use super::effect::{GradientFill, GradientLine};
use crate::geom_bridge::rect_to_smithay;

/// How far a drawn quad reaches past what it draws, in the output's pixels: every pixel that an
/// edge covers has its middle within.
const MARGIN_PX: f64 = 1.0;
/// The fewest pixels across that a strip is seen: a thinner one, all but edge-on, tells no
/// distances to its edges, and is left out as if it showed its back.
const THIN_PX: f64 = 0.5;
/// How many times the margin that a turned window needs on the strip seen most squarely it has
/// at most: on one seen at a grazing angle its edges are less smooth.
const GRAZING: f64 = 4.0;
/// The least `w` of a point in front of the eye.
const NEAR: f64 = 1e-3;
/// The faintest shade drawn: less changes no 10-bit color.
const FAINT: f32 = 1.0 / 2048.0;

/// A vertical line of a face, from its top to its bottom.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct FoldLine {
    /// Where it lies on the flat face, in the output's physical pixels.
    pub(crate) x: f64,
    /// The homogeneous point of the output where the eye sees its top.
    pub(crate) top: [f64; 3],
    /// Its brightness.
    pub(crate) light: f64,
}

/// A part of what an element draws, seen through a map of its own.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Piece {
    /// Its corners in the element's own units, before `map`, in a triangle strip's order.
    pub part: [Point<f64, OutputPhysical>; 4],
    /// The map of the element's units onto the output.
    pub map: Homography<OutputPhysical, OutputPhysical>,
}

impl Piece {
    /// All of `rect`, seen through `map`.
    pub(crate) fn of(
        rect: &Rect<f64, OutputPhysical>,
        map: &Homography<OutputPhysical, OutputPhysical>,
    ) -> Self {
        let (left, top, right, bottom) = (rect.left(), rect.top(), rect.right(), rect.bottom());
        let corners = [(left, top), (right, top), (left, bottom), (right, bottom)];
        Self {
            part: corners.map(|(x, y)| Point::new(x, y)),
            map: *map,
        }
    }
}

/// The pixels that `pieces` may change; `None` if none.
pub(in crate::elements) fn reach(pieces: &[Piece]) -> Option<Rectangle<i32, Physical>> {
    let mut least = [f64::INFINITY; 2];
    let mut most = [f64::NEG_INFINITY; 2];
    for piece in pieces {
        for corner in piece.part {
            let seen = piece.map.map(corner).ok()?;
            for (i, at) in [seen.x(), seen.y()].into_iter().enumerate() {
                least[i] = least[i].min(at);
                most[i] = most[i].max(at);
            }
        }
    }
    let bounds = Rect::<_, OutputPhysical>::from_edges(least[0], least[1], most[0], most[1]);
    Some(rect_to_smithay(bounds.ok()?.round_out().ok()?))
}

/// The shade that a stretch of a bent face lies in: a gradient of black across it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shade {
    pub(crate) gradient: GradientFill,
    pub(crate) pieces: Vec<Piece>,
}

/// A bent face as the eye sees it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fold {
    /// By `x`, two or more.
    lines: Vec<FoldLine>,
    height: f64,
    /// The strips between the lines; `None` for one that shows its back, or hardly its front.
    strips: Vec<Option<Strip>>,
    /// The strips from the first that is seen to the last; empty if none is.
    seen: Range<usize>,
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct Strip {
    map: Homography<OutputPhysical, OutputPhysical>,
    back: Homography<OutputPhysical, OutputPhysical>,
}

/// How far `map` has a pixel reach across and down at its point `at`, square to the lines down
/// and across there, in its units; not finite if it is seen edge-on.
pub(in crate::elements) fn pixel(
    map: &Homography<OutputPhysical, OutputPhysical>,
    at: Point<f64, OutputPhysical>,
) -> [f64; 2] {
    let Ok([[a, b], [c, d]]) = map.jacobian(at) else {
        return [f64::INFINITY; 2];
    };
    // Two parallels a unit apart are seen `area` over their length apart.
    let area = (a * d - b * c).abs();
    [b.hypot(d) / area, a.hypot(c) / area]
}

impl Fold {
    /// The face of `height` between `lines`, on each of which a pixel down is the homogeneous
    /// step `down`. `None` if a part of it is not in front of the eye.
    pub(crate) fn new(lines: Vec<FoldLine>, down: [f64; 3], height: f64) -> Option<Self> {
        let past = Self::past(height);
        let near = |line: &FoldLine| {
            [-past, height + past]
                .map(|y| line.top[2] + down[2] * y)
                .into_iter()
                .any(|w| w.is_nan() || w < NEAR)
        };
        if lines.iter().any(near) {
            return None;
        }
        let strips: Vec<Option<Strip>> = (lines.windows(2))
            .map(|ends| Self::strip(&ends[0], &ends[1], down, height))
            .collect();
        let first = strips.iter().position(Option::is_some);
        let last = strips.iter().rposition(Option::is_some);
        let seen = first
            .zip(last)
            .map_or(0..0, |(first, last)| first..last + 1);
        Some(Self {
            lines,
            height,
            strips,
            seen,
        })
    }

    /// How far above and below a face of `height` what is drawn on it reaches at most.
    fn past(height: f64) -> f64 {
        height / 8.0
    }

    /// The strip between `a` and `b`, if its front is seen.
    fn strip(a: &FoldLine, b: &FoldLine, down: [f64; 3], height: f64) -> Option<Strip> {
        let across: [f64; 3] = std::array::from_fn(|i| (b.top[i] - a.top[i]) / (b.x - a.x));
        let map = Homography::from_rows(std::array::from_fn(|i| {
            [across[i], down[i], a.top[i] - across[i] * a.x]
        }));
        let strip = Rect::from_edges(a.x, 0.0, b.x, height).ok()?;
        let front = map.project(strip).is_ok_and(|quad| quad.faces_front());
        let seen = [(a.x, 0.0), (b.x, 0.0), (a.x, height), (b.x, height)]
            .into_iter()
            .all(|(x, y)| pixel(&map, Point::new(x, y))[0] * THIN_PX <= strip.width());
        let back = map.inverse().filter(|_| front && seen)?;
        Some(Strip { map, back })
    }

    /// Whether a strip of it is seen.
    pub(crate) fn is_seen(&self) -> bool {
        !self.seen.is_empty()
    }

    /// The point of the flat face that is seen at the output's point `p`.
    pub(crate) fn at(&self, p: Point<f64, OutputPhysical>) -> Option<Point<f64, OutputPhysical>> {
        (self.strips.iter().zip(self.lines.windows(2))).find_map(|(strip, ends)| {
            let q = strip.as_ref()?.back.map(p).ok()?;
            let within = (ends[0].x..=ends[1].x).contains(&q.x());
            (within && (0.0..=self.height).contains(&q.y())).then_some(q)
        })
    }

    /// The part of `rect`, which lies on it as it is, that the face shows.
    pub(crate) fn part(
        &self,
        rect: Rect<f64, OutputPhysical>,
    ) -> Option<Rect<f64, OutputPhysical>> {
        let (left, right) = (self.lines[self.seen.start].x, self.lines[self.seen.end].x);
        let shown = Rect::from_edges(left, 0.0, right, self.height).ok()?;
        rect.intersection(&shown).filter(|part| !part.is_empty())
    }

    /// The [`part`](Self::part) that is the whole face.
    pub(crate) fn whole(&self) -> Option<Rect<f64, OutputPhysical>> {
        let right = self.lines[self.strips.len()].x;
        self.part(Rect::from_edges(self.lines[0].x, 0.0, right, self.height).ok()?)
    }

    /// The pieces that draw `rect`, a [`part`](Self::part) of the face, or anything that `turn`
    /// takes onto it.
    pub(crate) fn pieces(
        &self,
        rect: Rect<f64, OutputPhysical>,
        turn: &Homography<OutputPhysical, OutputPhysical>,
    ) -> Vec<Piece> {
        if turn.is_identity() {
            self.upright(rect, self.seen.clone())
        } else {
            self.turned(rect, turn).unwrap_or_default()
        }
    }

    /// How far the margins of `rect` reach across and down on each strip that it lies on, and
    /// on those beside them, in the face's units; 0 on the others.
    fn margins(&self, rect: Rect<f64, OutputPhysical>) -> Vec<[f64; 2]> {
        let holds = |ends: &[FoldLine]| ends[0].x < rect.right() && ends[1].x > rect.left();
        let lies: Vec<bool> = self.lines.windows(2).map(holds).collect();
        (self.strips.iter().zip(self.lines.windows(2)).enumerate())
            .map(|(i, (strip, ends))| {
                let near = lies[i.saturating_sub(1)..(i + 2).min(lies.len())].contains(&true);
                let Some(strip) = strip.as_ref().filter(|_| near) else {
                    return [0.0; 2];
                };
                let xs = [rect.left(), rect.right()].map(|x| x.clamp(ends[0].x, ends[1].x));
                let corners = xs.map(|x| [(x, rect.top()), (x, rect.bottom())]);
                let margins = corners.into_iter().flatten();
                margins.fold([0.0_f64; 2], |[across, down], (x, y)| {
                    let [a, d] = pixel(&strip.map, Point::new(x, y));
                    [across.max(a * MARGIN_PX), down.max(d * MARGIN_PX)]
                })
            })
            .collect()
    }

    /// [`Self::pieces`] of `rect` as it lies, on `strips` alone.
    fn upright(&self, rect: Rect<f64, OutputPhysical>, strips: Range<usize>) -> Vec<Piece> {
        let margins = self.margins(rect);
        // The strips on both sides of a line reach as far past `rect` there.
        let past = |at: usize| {
            let beside = &margins[at.saturating_sub(1)..(at + 1).min(margins.len())];
            let most = |side: usize| beside.iter().map(|m| m[side]).fold(0.0, f64::max);
            [most(0), most(1).min(Self::past(self.height))]
        };
        let holding = |x: f64| self.lines.partition_point(|line| line.x <= x).max(1) - 1;
        let left = rect.left() - past(holding(rect.left()))[0];
        let right = rect.right() + past(self.lines.partition_point(|l| l.x < rect.right()))[0];
        strips
            .filter_map(|i| {
                let map = self.strips[i]?.map;
                let (from, to) = (self.lines[i].x, self.lines[i + 1].x);
                let own = margins[i][1].min(Self::past(self.height));
                let (l, l_past) = if i == self.seen.start || left > from {
                    (left, own)
                } else {
                    (from, past(i)[1])
                };
                let (r, r_past) = if i + 1 == self.seen.end || right < to {
                    (right, own)
                } else {
                    (to, past(i + 1)[1])
                };
                (l < r && left < to && right > from).then(|| Piece {
                    part: [
                        Point::new(l, rect.top() - l_past),
                        Point::new(r, rect.top() - r_past),
                        Point::new(l, rect.bottom() + l_past),
                        Point::new(r, rect.bottom() + r_past),
                    ],
                    map,
                })
            })
            .collect()
    }

    /// [`Self::pieces`] of a `rect` that `turn` takes onto the face.
    fn turned(
        &self,
        rect: Rect<f64, OutputPhysical>,
        turn: &Homography<OutputPhysical, OutputPhysical>,
    ) -> Option<Vec<Piece>> {
        let back = turn.inverse()?;
        let on_face = turn.project(rect).ok()?;
        let margins = self.margins(on_face.bounds());
        let margins = margins.iter().map(|[across, down]| across.max(*down));
        let needed = margins.filter(|margin| *margin > 0.0);
        let (least, most) = needed.fold((f64::INFINITY, 0.0_f64), |(least, most), margin| {
            (least.min(margin), most.max(margin))
        });
        let margin = most.min(least * GRAZING) / least_stretch(turn, rect)?;
        let outline = (rect.grown(margin).ok())
            .and_then(|grown| turn.project(grown).ok())
            .unwrap_or(on_face);
        let outline = cut(&outline.corners(), |p| p.y());
        let outline = cut(&outline, |p| self.height - p.y());
        let mut pieces = Vec::new();
        for i in self.seen.clone() {
            let Some(strip) = &self.strips[i] else {
                continue;
            };
            let (from, to) = (self.lines[i].x, self.lines[i + 1].x);
            let part = cut(&outline, |p| p.x() - from);
            let part = cut(&part, |p| to - p.x());
            let part: Option<Vec<_>> = part.iter().map(|&p| back.map(p).ok()).collect();
            let map = turn.then(&strip.map);
            pieces.extend(quads(&part?).map(|part| Piece { part, map }));
        }
        Some(pieces)
    }

    /// The brightest that a line at the ends of its seen strips is.
    pub(crate) fn brightest(&self) -> f64 {
        (self.lines[self.seen.start..=self.seen.end].iter())
            .map(|line| line.light)
            .fold(0.0, f64::max)
    }

    /// The shades that take the whole face from its [`brightest`](Self::brightest) line's light
    /// to each line's, smoothly between the lines: exactly on an opaque face, about so on one of
    /// a lower `opacity`. None on a face that is as bright all over.
    pub(crate) fn shades(&self, opacity: f32) -> Vec<Shade> {
        let brightest = self.brightest();
        let shade = |line: &FoldLine| (1.0 - line.light / brightest) as f32 * opacity;
        let lines = &self.lines[self.seen.start..=self.seen.end];
        if !lines.iter().any(|line| shade(line) >= FAINT) {
            return Vec::new();
        }
        let Some(rect) = self.whole() else {
            return Vec::new();
        };
        let stretch = Gradient::MAX_STOPS - 1;
        (self.seen.clone().step_by(stretch))
            .map(|start| {
                let end = (start + stretch).min(self.seen.end);
                let lines = &self.lines[start..=end];
                let (from, to) = (lines[0].x, lines[lines.len() - 1].x);
                let stops = (lines.iter())
                    .map(|line| {
                        let offset = (line.x - from) / (to - from);
                        (offset as f32, [0.0, 0.0, 0.0, shade(line)])
                    })
                    .collect();
                Shade {
                    gradient: GradientFill {
                        line: GradientLine::Linear {
                            from: Point::new(from, 0.0),
                            to: Point::new(to, 0.0),
                        },
                        stops,
                    },
                    pieces: self.upright(rect, start..end),
                }
            })
            .collect()
    }
}

/// The least that `turn` stretches a unit at a corner of `rect`.
fn least_stretch(
    turn: &Homography<OutputPhysical, OutputPhysical>,
    rect: Rect<f64, OutputPhysical>,
) -> Option<f64> {
    let corners = [
        (rect.left(), rect.top()),
        (rect.right(), rect.top()),
        (rect.left(), rect.bottom()),
        (rect.right(), rect.bottom()),
    ];
    let least = corners
        .into_iter()
        .try_fold(f64::INFINITY, |least, (x, y)| {
            let [[a, b], [c, d]] = turn.jacobian(Point::new(x, y)).ok()?;
            let (sum, area) = (a * a + b * b + c * c + d * d, a * d - b * c);
            let smallest = ((sum - (sum * sum - 4.0 * area * area).max(0.0).sqrt()) / 2.0).sqrt();
            Some(least.min(smallest))
        })?;
    (least > 0.0).then_some(least)
}

/// The part of the convex `outline` where `side` is not negative; `side` is linear.
fn cut(
    outline: &[Point<f64, OutputPhysical>],
    side: impl Fn(Point<f64, OutputPhysical>) -> f64,
) -> Vec<Point<f64, OutputPhysical>> {
    let mut kept = Vec::with_capacity(outline.len() + 1);
    for (i, &p) in outline.iter().enumerate() {
        let q = outline[(i + 1) % outline.len()];
        let (at_p, at_q) = (side(p), side(q));
        if at_p >= 0.0 {
            kept.push(p);
        }
        if (at_p > 0.0 && at_q < 0.0) || (at_p < 0.0 && at_q > 0.0) {
            let t = at_p / (at_p - at_q);
            kept.push(Point::new(
                p.x() + (q.x() - p.x()) * t,
                p.y() + (q.y() - p.y()) * t,
            ));
        }
    }
    kept
}

/// The quadrilaterals, each in a triangle strip's order, that a convex `outline` consists of.
fn quads(
    outline: &[Point<f64, OutputPhysical>],
) -> impl Iterator<Item = [Point<f64, OutputPhysical>; 4]> {
    (1..outline.len().saturating_sub(1)).step_by(2).map(|i| {
        let last = outline[(i + 2).min(outline.len() - 1)];
        [outline[0], outline[i], last, outline[i + 1]]
    })
}

impl DrawnBits for Shade {
    fn feed<H: Hasher>(&self, h: &mut H) {
        let Self { gradient, pieces } = self;
        gradient.feed(h);
        pieces.feed(h);
    }
}

impl DrawnBits for Piece {
    fn feed<H: Hasher>(&self, h: &mut H) {
        let Self { part, map } = self;
        part.feed(h);
        map.feed(h);
    }
}

#[cfg(test)]
mod tests;
