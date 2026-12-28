// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a client's blur region lets a glass draw (ADR-040): whole pixels where the glass
//! lies, put on the output under its window's map, and the few boxes the blur is computed for.
//!
//! A region may be hundreds of rectangles (a rounded shape is one a row), and a blur of each
//! would read the same surroundings again and again. The blur is computed for at most
//! [`MAX_BOXES`] boxes that hold the rectangles and drawn on the rectangles alone, so that
//! boxes cost only what they read and never show outside the region.
//!
//! Under a map that turns or tilts the window the rectangles are no longer whole pixels: the glass
//! is drawn in them as [`Piece`]s, whose edges meet as they lie.

use std::cmp::Reverse;
use std::rc::Rc;

use koke_geom::{Homography, OutputPhysical, Point, Rect};
use smithay::utils::{Physical, Rectangle};

use super::cuts::Cuts;
use super::over::Over;
use super::pieces::{area, keeps_upright, reach, read_region};
use crate::elements::commit::DrawnBits;
use crate::elements::fold::{self, Piece};
use crate::geom_bridge::rect_from_smithay;

/// The most boxes one glass's blur is computed for.
pub(crate) const MAX_BOXES: usize = 8;

/// The most rectangles cut out of one client's region for each reason, the [`largest`] (a client
/// declares any number of opaque ones): what the others hide is blurred and not seen.
pub(crate) const MAX_HOLES: usize = 64;

/// The most rectangles of one region: past them nothing of it is blurred, and [`cut`] makes no
/// more of one. Twice what a client's region may have, so that what covers it can be cut out.
const MAX_RECTS: usize = 1024;

/// The most pieces a region is cut into where it is turned, so that they meet corner to corner: a
/// rectangle with corners of up to 21 px, a row of them a rectangle, is less. One of more is a
/// piece for each rectangle: a pixel along an edge may be drawn twice, or not.
const MAX_MEETING: usize = 2048;

type Map = Homography<OutputPhysical, OutputPhysical>;

/// Past any output, and within what a rectangle's size can tell.
const FAR: i32 = 1 << 29;

/// A region: disjoint rectangles in whole physical px where its glass lies, none of them empty.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GlassRegion {
    rects: Rc<[Rectangle<i32, Physical>]>,
    /// What lies over it beside the rectangles ([`Self::beside`]).
    over: Rc<[Rectangle<i32, Physical>]>,
    /// Where another glass takes its place now and then ([`Self::giving_way`]).
    gives_way: Rc<[Rectangle<i32, Physical>]>,
}

/// A box a glass's blur is computed for, and what of the region it draws there.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RegionBox {
    pub(super) bounds: Rectangle<i32, Physical>,
    pub(super) shows: Shown,
}

/// What a piece of a glass draws in, absolute.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shown {
    /// The rectangles it draws in, or those that hold its `pieces`.
    rects: Rc<[Rectangle<i32, Physical>]>,
    /// What it draws in where the window is turned or tilted.
    pieces: Option<Rc<[Piece]>>,
}

impl DrawnBits for Shown {
    fn feed<H: std::hash::Hasher>(&self, h: &mut H) {
        let Self { rects, pieces } = self;
        rects.feed(h);
        pieces.as_deref().feed(h);
    }
}

/// The `most` largest of `rects`, the largest first.
pub(crate) fn largest(
    rects: impl IntoIterator<Item = Rectangle<i32, Physical>>,
    most: usize,
) -> Vec<Rectangle<i32, Physical>> {
    let mut rects: Vec<_> = rects.into_iter().filter(|r| !r.is_empty()).collect();
    rects.sort_by_key(|r| Reverse(i64::from(r.size.w) * i64::from(r.size.h)));
    rects.truncate(most);
    rects
}

/// What `holes` leave of `rects`, each of them cut by each hole (Smithay's
/// `subtract_rects_many` may pass over a rectangle once it cut another one). A hole that would
/// make more than [`MAX_RECTS`] of them is left out, so that a client's rectangles never cost
/// more than so many times its holes.
pub(crate) fn cut(
    rects: Vec<Rectangle<i32, Physical>>,
    holes: impl IntoIterator<Item = Rectangle<i32, Physical>>,
) -> Vec<Rectangle<i32, Physical>> {
    cut_into(MAX_RECTS, rects, holes)
}

/// As [`cut`], `None` where a hole was left out: better no blur than two.
pub(crate) fn cut_all(
    rects: Vec<Rectangle<i32, Physical>>,
    holes: &[Rectangle<i32, Physical>],
) -> Option<Vec<Rectangle<i32, Physical>>> {
    let left = cut(rects, holes.iter().copied());
    let overlap = left.iter().any(|r| holes.iter().any(|h| h.overlaps(*r)));
    (!overlap).then_some(left)
}

/// As [`cut`], a hole that would make more than `most` rectangles left out.
pub(super) fn cut_into(
    most: usize,
    mut rects: Vec<Rectangle<i32, Physical>>,
    holes: impl IntoIterator<Item = Rectangle<i32, Physical>>,
) -> Vec<Rectangle<i32, Physical>> {
    rects.retain(|r| !r.is_empty());
    for hole in holes {
        if !rects.iter().any(|r| r.overlaps(hole)) {
            continue;
        }
        let mut left = Vec::with_capacity(rects.len());
        for rect in &rects {
            if rect.overlaps(hole) {
                left.extend(rect.subtract_rect(hole));
            } else {
                left.push(*rect);
            }
        }
        if left.len() <= most {
            rects = left;
        }
    }
    rects
}

impl GlassRegion {
    /// The region of `rects` (disjoint); `None` if they cover nothing, or are too many.
    pub(crate) fn new(rects: Vec<Rectangle<i32, Physical>>) -> Option<Self> {
        let rects: Rc<[_]> = rects.into_iter().filter(|r| !r.is_empty()).collect();
        (1..=MAX_RECTS).contains(&rects.len()).then(|| Self {
            rects,
            over: Rc::from([]),
            gives_way: Rc::from([]),
        })
    }

    /// The same region, `over` lying over the glass beside its rectangles (what they were cut out
    /// of: opaque contents, a client, another glass). Turned or tilted they go a little under it,
    /// no further than it reaches, so that nothing shows through between the two; beside anything
    /// else, which the region leaves out, they end where they do.
    pub(crate) fn beside(self, over: impl IntoIterator<Item = Rectangle<i32, Physical>>) -> Self {
        Self {
            over: over.into_iter().collect(),
            ..self
        }
    }

    /// The same region, `to` the part of it (or past it) where its window's decoration has a glass
    /// too for as long as that is drawn whole, and only then.
    pub(crate) fn giving_way(self, to: impl IntoIterator<Item = Rectangle<i32, Physical>>) -> Self {
        Self {
            gives_way: to.into_iter().collect(),
            ..self
        }
    }

    /// What is left of it while the decoration's glass is drawn whole ([`Self::giving_way`]);
    /// `None`: nothing, or what cannot be told in [`MAX_RECTS`] rectangles.
    pub(super) fn given_way(&self) -> Option<Self> {
        if self.gives_way.is_empty() {
            return Some(self.clone());
        }
        let left = cut_all(self.rects.to_vec(), &self.gives_way)?;
        let over = self.over.iter().chain(&*self.gives_way).copied();
        Some(Self::new(left)?.beside(over))
    }

    pub(crate) fn rects(&self) -> &[Rectangle<i32, Physical>] {
        &self.rects
    }

    /// The region in parts, each for a glass of its own that blurs by `radius` px: one glass
    /// blurs all of its region again when anything in the bounds of what it reads changes. It
    /// stays whole unless its parts lie so far apart that those bounds are more than twice what
    /// the parts read, or if they are more than `most`. Where the output ends does not matter:
    /// a glass that moves keeps its parts.
    pub(crate) fn parts(&self, radius: f64, most: usize) -> Vec<Self> {
        let reach = reach(radius);
        let bounds = |rects: &[Rectangle<i32, Physical>]| {
            let merged = rects.iter().copied().reduce(|a, b| a.merge(b));
            merged.expect("a part has rectangles")
        };
        let around = |r: Rectangle<i32, Physical>| {
            read_region(
                r,
                reach,
                Rectangle::from_extremities((-FAR, -FAR), (FAR, FAR)),
            )
            .unwrap_or_default()
        };
        let everywhere = around(self.bounds());
        let boxes = boxes(self.rects.to_vec(), reach, everywhere);
        let mut parts: Vec<_> = boxes.iter().map(|b| b.shows.rects().to_vec()).collect();
        // None of them reads what another draws.
        while let Some((a, b)) = (0..parts.len())
            .flat_map(|a| (a + 1..parts.len()).map(move |b| (a, b)))
            .find(|&(a, b)| around(bounds(&parts[a])).overlaps(bounds(&parts[b])))
        {
            let with = parts.remove(b);
            parts[a].extend(with);
        }
        let apart: u64 = parts.iter().map(|p| area(around(bounds(p)))).sum();
        if parts.len() > most || area(everywhere) <= 2 * apart {
            return vec![self.clone()];
        }
        let part = |rects: Vec<_>| Self {
            rects: rects.into(),
            over: self.over.clone(),
            gives_way: self.gives_way.clone(),
        };
        parts.into_iter().map(part).collect()
    }

    /// The same region moved by `by`; `None` if it does not fit the coordinates.
    pub(super) fn moved(&self, by: (i32, i32)) -> Option<Self> {
        let moved = |r: &Rectangle<i32, Physical>| {
            let at = (r.loc.x.checked_add(by.0)?, r.loc.y.checked_add(by.1)?);
            Some(Rectangle::new(at.into(), r.size))
        };
        Some(Self {
            rects: self.rects.iter().map(moved).collect::<Option<_>>()?,
            over: self.over.iter().filter_map(moved).collect(),
            gives_way: self.gives_way.iter().map(moved).collect::<Option<_>>()?,
        })
    }

    /// The boxes a blur that reaches `reach` px is computed for where the region is drawn on
    /// `output`, its glass's shape filling `shape`, under fx's `map` if any.
    pub(super) fn boxes_on(
        &self,
        shape: &Rect<f64, OutputPhysical>,
        map: Option<&Map>,
        reach: i32,
        output: Rectangle<i32, Physical>,
    ) -> Vec<RegionBox> {
        match map {
            Some(map) if !keeps_upright(map) => {
                self.turned(shape, map, output).into_iter().collect()
            }
            _ => boxes(self.on_output(shape, map, output), reach, output),
        }
    }

    /// The one box that holds the region where `map` turns or tilts it; `None` if nothing of it
    /// is on `output`.
    fn turned(
        &self,
        shape: &Rect<f64, OutputPhysical>,
        map: &Map,
        output: Rectangle<i32, Physical>,
    ) -> Option<RegionBox> {
        let rects = self.rects.iter();
        let rects = rects.filter_map(|r| Some(rect_from_smithay(*r).ok()?.to_f64()));
        let rects: Vec<_> = rects.collect();
        let lines = |ends: fn(&Rect<f64, OutputPhysical>) -> [f64; 2]| {
            let mut at: Vec<f64> = rects.iter().flat_map(ends).collect();
            at.sort_unstable_by(f64::total_cmp);
            at.dedup();
            at.len()
        };
        let cells = lines(|r| [r.left(), r.right()]) * lines(|r| [r.top(), r.bottom()]);
        let meeting = (cells <= MAX_MEETING)
            .then(|| Cuts::beside(&rects, &self.lies_over(), shape, map))
            .flatten();
        let pieces: Rc<[Piece]> = match meeting {
            Some(Cuts::Pieces(pieces)) => pieces,
            _ => rects.iter().map(|r| Piece::of(r, map)).collect(),
        };
        let held = |piece: &Piece| fold::reach(std::slice::from_ref(piece));
        let rects: Rc<[_]> = pieces.iter().filter_map(held).collect();
        let bounds = rects.iter().copied().reduce(|a, b| a.merge(b))?;
        bounds.overlaps(output).then_some(RegionBox {
            bounds,
            shows: Shown {
                rects,
                pieces: Some(pieces),
            },
        })
    }

    /// What is over the region beside its rectangles ([`Self::beside`]).
    fn lies_over(&self) -> Over {
        let over = self.over.iter();
        Over::of(over.filter_map(|r| Some(rect_from_smithay(*r).ok()?.to_f64())))
    }

    /// What holds all of the region where it lies.
    pub(super) fn bounds(&self) -> Rectangle<i32, Physical> {
        let merged = self.rects.iter().copied().reduce(|a, b| a.merge(b));
        merged.expect("a region has rectangles")
    }

    /// Where the region is drawn on `output`, its glass's shape filling `shape`, under `map`
    /// (scaled and moved: judgment-log 136), if any. An edge within the shape goes to the
    /// nearest pixel, the same for the two rectangles it parts; one on the shape's own edge
    /// goes out to the whole pixel, where the shape's coverage ends it.
    fn on_output(
        &self,
        shape: &Rect<f64, OutputPhysical>,
        map: Option<&Map>,
        output: Rectangle<i32, Physical>,
    ) -> Vec<Rectangle<i32, Physical>> {
        let Some(map) = map else {
            return self
                .rects
                .iter()
                .filter_map(|r| r.intersection(output))
                .filter(|r| !r.is_empty())
                .collect();
        };
        let out = |from: f64, to: f64, first: bool, last: bool| {
            let (near, far) = if from <= to { (from, to) } else { (to, from) };
            let (first, last) = if from <= to {
                (first, last)
            } else {
                (last, first)
            };
            let near = if first { near.floor() } else { near.round() };
            let far = if last { far.ceil() } else { far.round() };
            // Saturating, as `as` is: the output cuts what lies past the coordinates.
            (near as i32, far as i32)
        };
        self.rects
            .iter()
            .filter_map(|r| {
                let (l, t) = (f64::from(r.loc.x), f64::from(r.loc.y));
                let (right, b) = (l + f64::from(r.size.w), t + f64::from(r.size.h));
                let (p, q) = (
                    map.map(Point::new(l, t)).ok()?,
                    map.map(Point::new(right, b)).ok()?,
                );
                let (x0, x1) = out(p.x(), q.x(), l <= shape.left(), right >= shape.right());
                let (y0, y1) = out(p.y(), q.y(), t <= shape.top(), b >= shape.bottom());
                let (ox, oy) = (output.loc.x + output.size.w, output.loc.y + output.size.h);
                let (x0, x1) = (x0.max(output.loc.x), x1.min(ox));
                let (y0, y1) = (y0.max(output.loc.y), y1.min(oy));
                (x0 < x1 && y0 < y1)
                    .then(|| Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into()))
            })
            .collect()
    }
}

impl Shown {
    fn whole(rects: Vec<Rectangle<i32, Physical>>) -> Self {
        Self {
            rects: rects.into(),
            pieces: None,
        }
    }

    pub(super) fn rects(&self) -> &[Rectangle<i32, Physical>] {
        &self.rects
    }

    /// What it draws in instead of the whole pixels of its rectangles.
    pub(super) fn pieces(&self) -> Option<&[Piece]> {
        self.pieces.as_deref()
    }

    /// The parts of `damage` (relative to `dst`'s corner) within the rectangles.
    pub(super) fn cut(
        &self,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Vec<Rectangle<i32, Physical>> {
        self.rects
            .iter()
            .map(|r| Rectangle::new(r.loc - dst.loc, r.size))
            .flat_map(|r| damage.iter().filter_map(move |d| d.intersection(r)))
            .filter(|r| !r.is_empty())
            .collect()
    }
}

/// The boxes of a blur that reaches `reach` px for `rects` on `output`: each rectangle is in
/// one of them, and they read little more than they have to (each rectangle goes, the largest
/// first, to the box it makes read the least more, or to one of its own if that reads less).
pub(super) fn boxes(
    mut rects: Vec<Rectangle<i32, Physical>>,
    reach: i32,
    output: Rectangle<i32, Physical>,
) -> Vec<RegionBox> {
    type Open = (Rectangle<i32, Physical>, Vec<Rectangle<i32, Physical>>);
    let reads = |r: Rectangle<i32, Physical>| read_region(r, reach, output).map_or(0, area);
    let more = |a: Rectangle<i32, Physical>, b: Rectangle<i32, Physical>| {
        reads(a.merge(b)).saturating_sub(reads(a))
    };
    rects.sort_by_key(|r| (std::cmp::Reverse(area(*r)), r.loc.y, r.loc.x));
    let mut open: Vec<Open> = Vec::new();
    for rect in rects {
        let least = open
            .iter()
            .enumerate()
            .map(|(at, (bounds, _))| (more(*bounds, rect), at))
            .min();
        match least {
            Some((more, at)) if open.len() == MAX_BOXES || more <= reads(rect) => {
                let (bounds, held) = &mut open[at];
                *bounds = bounds.merge(rect);
                held.push(rect);
            }
            _ => open.push((rect, vec![rect])),
        }
    }
    // A box that grew may have come to read what another does.
    while let Some((a, b)) = (0..open.len())
        .flat_map(|a| (a + 1..open.len()).map(move |b| (a, b)))
        .find(|&(a, b)| more(open[a].0, open[b].0) <= reads(open[b].0))
    {
        let (bounds, held) = open.remove(b);
        open[a].0 = open[a].0.merge(bounds);
        open[a].1.extend(held);
    }
    open.into_iter()
        .map(|(bounds, held)| RegionBox {
            bounds,
            shows: Shown::whole(held),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use koke_geom::Affine2;

    use super::*;
    use crate::elements::commit::oracle::Moved;

    impl Moved for Shown {
        fn sample() -> Self {
            Self {
                rects: vec![Rectangle::sample()].into(),
                pieces: Some(vec![Piece::sample()].into()),
            }
        }

        fn moved(&self) -> Vec<Self> {
            let rects = self.rects.to_vec().moved().into_iter().map(|rects| Self {
                rects: rects.into(),
                ..self.clone()
            });
            let pieces = self.pieces.as_deref().unwrap_or_default().to_vec();
            let pieces = pieces.moved().into_iter().map(|pieces| Self {
                pieces: Some(pieces.into()),
                ..self.clone()
            });
            let none = Self {
                pieces: None,
                ..self.clone()
            };
            rects.chain(pieces).chain([none]).collect()
        }
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    fn output() -> Rectangle<i32, Physical> {
        rect(0, 0, 1000, 800)
    }

    fn shape(r: Rectangle<i32, Physical>) -> Rect<f64, OutputPhysical> {
        crate::geom_bridge::rect_from_smithay(r).unwrap().to_f64()
    }

    fn total(rects: &[Rectangle<i32, Physical>]) -> u64 {
        rects.iter().copied().map(area).sum()
    }

    /// The rows of a box whose corners are rounded by `r` px: one rectangle a row there, as
    /// toolkits send a rounded region.
    fn rounded(b: Rectangle<i32, Physical>, r: i32) -> Vec<Rectangle<i32, Physical>> {
        let row = |y: i32| {
            let from_edge = (r - y).max(y - (b.size.h - r - 1)).max(0);
            let inset = r - f64::from(r * r - from_edge * from_edge).sqrt() as i32;
            rect(b.loc.x + inset, b.loc.y + y, b.size.w - 2 * inset, 1)
        };
        (0..r)
            .chain(b.size.h - r..b.size.h)
            .map(row)
            .chain([rect(b.loc.x, b.loc.y + r, b.size.w, b.size.h - 2 * r)])
            .collect()
    }

    #[test]
    fn a_cut_leaves_nothing_of_what_a_hole_covers() {
        // Three rows: one hole cuts the first and the last into pieces, and the middle one.
        let rows = vec![
            rect(0, 0, 100, 10),
            rect(0, 10, 100, 10),
            rect(0, 20, 100, 10),
        ];
        let left = cut(rows, [rect(20, 0, 60, 30)]);
        assert_eq!(total(&left), 2 * 20 * 30);
        assert!(
            left.iter().all(|r| !r.overlaps(rect(20, 0, 60, 30))),
            "{left:?}"
        );

        // A rounded region under an opaque half, and a glass under the other: nothing is left.
        let whole = rect(0, 0, 400, 300);
        let halves = [rect(200, 0, 200, 300), rect(0, 0, 200, 300)];
        assert_eq!(cut(rounded(whole, 12), halves), []);
    }

    #[test]
    fn a_cut_makes_no_more_than_the_most_rectangles() {
        let columns: Vec<_> = (0..500).map(|x| rect(2 * x, 0, 1, 600)).collect();
        let strips = (0..60).map(|y| rect(0, 10 * y, 2000, 2));
        let left = cut(columns, strips);
        assert!((501..=MAX_RECTS).contains(&left.len()), "{}", left.len());
    }

    #[test]
    fn a_region_of_nothing_or_of_too_much_is_none() {
        assert_eq!(GlassRegion::new(Vec::new()), None);
        assert_eq!(GlassRegion::new(vec![rect(3, 3, 0, 5)]), None);
        let many = |n| (0..n).map(|i| rect(i, 0, 1, 1)).collect();
        assert!(GlassRegion::new(many(MAX_RECTS as i32)).is_some());
        assert_eq!(GlassRegion::new(many(MAX_RECTS as i32 + 1)), None);
    }

    #[test]
    fn a_rounded_region_is_one_box_that_draws_its_rows_alone() {
        let whole = rect(100, 100, 400, 300);
        let rows = rounded(whole, 12);
        let made = boxes(rows.clone(), 60, output());
        assert_eq!(made.len(), 1);
        assert_eq!(made[0].bounds, whole);
        let shown = made[0]
            .shows
            .cut(rect(40, 40, 520, 420), &[rect(0, 0, 520, 420)]);
        assert_eq!(total(&shown), total(&rows), "each row once, nothing else");
        assert!(total(&shown) < area(whole), "not the corners");
    }

    #[test]
    fn parts_far_apart_are_boxes_of_their_own_and_many_share_the_most() {
        let islands = vec![
            rect(10, 5, 100, 30),
            rect(450, 5, 100, 30),
            rect(890, 5, 100, 30),
        ];
        let made = boxes(islands.clone(), 60, output());
        assert_eq!(made.len(), 3);
        let dots: Vec<_> = (0..10)
            .flat_map(|x| (0..8).map(move |y| rect(x * 100, y * 100, 4, 4)))
            .collect();
        let made = boxes(dots.clone(), 6, output());
        assert!(made.len() <= MAX_BOXES);
        let shown: Vec<_> = made
            .iter()
            .flat_map(|b| b.shows.cut(output(), &[output()]))
            .collect();
        assert_eq!(total(&shown), total(&dots));
        for dot in &dots {
            assert_eq!(shown.iter().filter(|s| s.overlaps(*dot)).count(), 1);
        }
    }

    /// Parts far apart are glasses of their own, whatever lies between them; those that read
    /// one another's pixels, or not much less than one glass of all, stay one.
    #[test]
    fn a_region_far_apart_is_several_parts() {
        let radius = 20.0;
        let parts = |rects: &[Rectangle<i32, Physical>], most| {
            let region = GlassRegion::new(rects.to_vec()).unwrap();
            let parts = region.parts(radius, most);
            let mut rects: Vec<_> = parts.iter().map(|p| p.rects().to_vec()).collect();
            rects.iter_mut().for_each(|r| r.sort_by_key(|r| r.loc.y));
            rects
        };
        let (top, bottom) = (rect(0, 0, 1900, 30), rect(0, 1050, 1900, 30));
        assert_eq!(parts(&[top, bottom], 8), [[top], [bottom]]);
        assert_eq!(parts(&[top, bottom], 1), [[top, bottom]], "past the most");
        // Half of it off the output, as a window that moves there.
        let off = [top, bottom].map(|r| rect(r.loc.x - 900, r.loc.y - 700, r.size.w, r.size.h));
        assert_eq!(parts(&off, 8).len(), 2);

        let near = [rect(0, 0, 400, 30), rect(0, 40, 400, 30)];
        assert_eq!(parts(&near, 8), [near], "each reads the other");
        let bar = [rect(0, 0, 600, 30), rect(800, 0, 600, 30)];
        assert_eq!(parts(&bar, 8).len(), 1, "one blur costs little more");
        let whole = rect(0, 0, 400, 300);
        assert_eq!(parts(&rounded(whole, 12), 8).len(), 1);
        // As far as a surface may reach.
        let far = [rect(-FAR, 0, 5, 5), rect(FAR - 5, 0, 5, 5)];
        assert_eq!(parts(&far, 8).len(), 2);
    }

    #[test]
    fn what_a_box_draws_is_cut_to_the_damage() {
        let made = boxes(vec![rect(100, 100, 50, 50)], 10, output());
        let dst = rect(90, 90, 70, 70);
        // Relative to `dst`: one part in the rectangle, one in the margin the blur reads.
        let damage = [rect(0, 0, 20, 20), rect(65, 0, 5, 70)];
        assert_eq!(made[0].shows.cut(dst, &damage), [rect(10, 10, 10, 10)]);
    }

    #[test]
    fn a_region_under_a_map_has_no_seams_and_ends_where_the_shape_does() {
        let whole = rect(10, 20, 100, 80);
        let region = GlassRegion::new(rounded(whole, 8)).unwrap();
        let map = Affine2::scaling(0.7331, 0.7331).then(&Affine2::translation(33.3, 11.7));
        let map = map.homography();
        let drawn = region.on_output(&shape(whole), Some(&map), output());
        for (i, a) in drawn.iter().enumerate() {
            assert!(drawn[i + 1..].iter().all(|b| !a.overlaps(*b)), "{a:?}");
        }
        let bounds = drawn.iter().copied().reduce(|a, b| a.merge(b)).unwrap();
        // 10 * 0.7331 + 33.3 = 40.631, 110 * 0.7331 + 33.3 = 113.941;
        // 20 * 0.7331 + 11.7 = 26.362, 100 * 0.7331 + 11.7 = 85.01.
        assert_eq!(bounds, rect(40, 26, 74, 60), "out to whole pixels");
        // Every row of pixels between its ends is drawn: no gap between two of its rows.
        let rows: i32 = {
            let mut covered = [false; 60];
            for r in &drawn {
                for y in r.loc.y..r.loc.y + r.size.h {
                    covered[(y - bounds.loc.y) as usize] = true;
                }
            }
            covered.iter().filter(|c| **c).count() as i32
        };
        assert_eq!(rows, 60);
    }

    /// Turned or tilted, the region is one box whose pieces share their corners: each point of it
    /// is in one of them, and none lies in two. One of too many rectangles is a piece for each.
    #[test]
    fn a_turned_region_is_drawn_in_pieces_that_meet() {
        let whole = rect(200, 200, 300, 200);
        let turned = Affine2::translation(-350.0, -300.0)
            .then(&Affine2::rotation(0.4))
            .then(&Affine2::translation(500.0, 400.0));
        let map = turned.homography();
        // Its sides, and what is between them at the bottom.
        let region = vec![
            rect(200, 200, 40, 200),
            rect(460, 200, 40, 200),
            rect(240, 350, 220, 50),
        ];
        let boxes_of = |rects: Vec<_>| {
            let region = GlassRegion::new(rects).unwrap();
            region.boxes_on(&shape(whole), Some(&map), 20, output())
        };
        let made = boxes_of(region.clone());
        let [one] = &made[..] else {
            panic!("one box: {made:?}");
        };
        let pieces = one.shows.pieces().expect("cut along the turned edges");
        assert_eq!(one.shows.rects().len(), pieces.len());
        assert_eq!(fold::reach(pieces), Some(one.bounds));
        let holds = |piece: &Piece, x: f64, y: f64| {
            let [from, .., to] = piece.part;
            (from.x()..to.x()).contains(&x) && (from.y()..to.y()).contains(&y)
        };
        for r in &region {
            for (dx, dy) in [(0.5, 0.5), (0.25, 0.75), (0.99, 0.01)] {
                let x = f64::from(r.loc.x) + dx * f64::from(r.size.w);
                let y = f64::from(r.loc.y) + dy * f64::from(r.size.h);
                let held = pieces.iter().filter(|piece| holds(piece, x, y)).count();
                assert_eq!(held, 1, "({x}, {y})");
            }
        }
        // The middle of the hole.
        assert!(pieces.iter().all(|piece| !holds(piece, 350.0, 280.0)));

        // Corners as round as a window's, a row of them a rectangle.
        let corners = rounded(whole, 20);
        let made = boxes_of(corners.clone());
        let pieces = made[0].shows.pieces().expect("pieces");
        for r in &corners {
            let y = f64::from(r.loc.y) + 0.5;
            for x in [0.5, f64::from(r.size.w) - 0.5].map(|x| f64::from(r.loc.x) + x) {
                let held = pieces.iter().filter(|piece| holds(piece, x, y)).count();
                assert_eq!(held, 1, "({x}, {y})");
            }
        }
        for corner in pieces.iter().flat_map(|piece| piece.part) {
            for piece in pieces {
                let [from, .., to] = piece.part;
                let on_side = (corner.x() == from.x() || corner.x() == to.x())
                    && corner.y() > from.y()
                    && corner.y() < to.y();
                assert!(!on_side, "{corner:?} within a side of {piece:?}");
            }
        }

        let stairs: Vec<_> = (0..60).map(|i| rect(200 + i, 200 + i, 1, 1)).collect();
        let made = boxes_of(stairs.clone());
        let pieces = made[0].shows.pieces().expect("pieces still");
        assert_eq!(pieces.len(), stairs.len());

        let off = rect(1000, -900, 20, 20);
        assert_eq!(boxes_of(vec![off]), [], "off the output");
    }

    /// How many times `region`, of a glass of the shape `whole`, is drawn at `(x, y)` of where it
    /// lies, turned by `turn`.
    fn turned_at(
        region: &GlassRegion,
        whole: Rectangle<i32, Physical>,
        turn: f64,
    ) -> impl Fn(f64, f64) -> usize {
        let map = Affine2::translation(-50.0, -50.0)
            .then(&Affine2::rotation(turn))
            .then(&Affine2::translation(300.0, 300.0))
            .homography();
        drawn_at(region, whole, &map)
    }

    /// The same under `map`, which does not keep the window upright.
    fn drawn_at(
        region: &GlassRegion,
        whole: Rectangle<i32, Physical>,
        map: &Map,
    ) -> impl Fn(f64, f64) -> usize + use<> {
        let made = region.boxes_on(&shape(whole), Some(map), 20, output());
        let pieces = made[0].shows.pieces().expect("pieces").to_vec();
        move |x, y| {
            let holds = |piece: &&Piece| {
                let [from, .., to] = piece.part;
                (from.x()..to.x()).contains(&x) && (from.y()..to.y()).contains(&y)
            };
            pieces.iter().filter(holds).count()
        }
    }

    /// ADR-040: a region is not widened. What a client leaves out of its region stays so however
    /// the window is turned: the pixel between two bars of it, and what lies around them.
    #[test]
    fn a_turned_region_keeps_what_its_client_leaves_out() {
        let region = GlassRegion::new(vec![rect(20, 10, 20, 80), rect(41, 10, 19, 80)]).unwrap();
        for turn in [std::f64::consts::FRAC_PI_2, 0.4] {
            let times = turned_at(&region, rect(0, 0, 100, 100), turn);
            for y in [10.01, 50.0, 89.99] {
                for x in [20.01, 39.99, 41.01, 59.99] {
                    assert_eq!(times(x, y), 1, "({x}, {y}) turned by {turn}");
                }
                for x in [19.99, 40.01, 40.5, 40.99, 60.01] {
                    assert_eq!(times(x, y), 0, "({x}, {y}) turned by {turn}");
                }
            }
            for (x, y) in [(30.0, 9.99), (50.0, 90.01)] {
                assert_eq!(times(x, y), 0, "({x}, {y}) turned by {turn}");
            }
        }
    }

    /// Beside what lies over the glass a turned region goes half a px of the output under
    /// it, unless a gap is beside the same line; also moved, and in its parts.
    #[test]
    fn a_turned_region_goes_under_what_lies_over_it() {
        let header = rect(0, 0, 100, 30);
        let halves = [rect(0, 0, 50, 30), rect(50, 0, 50, 30)];
        // What is asked for, what lies over it, where it is drawn, and where it is not.
        let cases = [
            (
                "below a header, its left half",
                vec![rect(0, 30, 50, 70)],
                vec![header],
                vec![(25.0, 29.51), (49.99, 60.0)],
                vec![(25.0, 29.49), (50.01, 60.0), (75.0, 29.9)],
            ),
            (
                "around what is hidden in part",
                vec![rect(10, 30, 80, 60)],
                vec![rect(0, 10, 100, 20)],
                vec![(50.0, 29.51)],
                vec![(50.0, 29.49), (9.99, 60.0), (90.01, 60.0), (50.0, 90.01)],
            ),
            (
                "a gap across what goes under two",
                vec![rect(0, 30, 60, 70), rect(61, 30, 39, 70)],
                halves.to_vec(),
                vec![(30.0, 29.51), (80.0, 29.51)],
                vec![(60.01, 60.0), (60.5, 29.9), (60.99, 60.0), (30.0, 29.49)],
            ),
            (
                "hidden along a part of its edge",
                vec![rect(0, 30, 100, 70)],
                vec![rect(0, 0, 40, 30)],
                vec![(20.0, 30.01), (80.0, 30.01)],
                vec![(20.0, 29.99), (80.0, 29.99)],
            ),
            (
                "a gap along the line of what is hidden",
                vec![rect(0, 30, 40, 70), rect(60, 30, 40, 70)],
                vec![rect(0, 0, 40, 30)],
                vec![(20.0, 30.01), (80.0, 30.01)],
                vec![(20.0, 29.99), (80.0, 29.99)],
            ),
        ];
        for (what, rects, over, drawn, left) in cases {
            let region = GlassRegion::new(rects).unwrap().beside(over);
            let moved = region.moved((7, 7)).expect("it fits");
            for (region, by) in [(&region, 0), (&region.parts(4.0, 1)[0], 0), (&moved, 7)] {
                let times = turned_at(region, rect(by, by, 100, 100), 0.4);
                let times = |(x, y): (f64, f64)| times(x + f64::from(by), y + f64::from(by));
                for at in &drawn {
                    assert_eq!(times(*at), 1, "{what}: {at:?}, moved by {by}");
                }
                for at in &left {
                    assert_eq!(times(*at), 0, "{what}: {at:?}, moved by {by}");
                }
            }
        }
        let apart = vec![rect(0, 0, 10, 10), rect(900, 700, 10, 10)];
        let region = GlassRegion::new(apart).unwrap().beside([header]);
        let parts = region.parts(4.0, 4);
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|part| part.over == region.over));
    }

    /// Where the decoration's glass takes its place while that is drawn whole, a region is as it is
    /// but then, moved and in parts as it does.
    #[test]
    fn a_region_gives_way_to_a_glass_drawn_whole() {
        let bar = rect(10, 5, 100, 30);
        let bars = vec![bar, rect(10, 905, 100, 30)];
        let region = GlassRegion::new(bars.clone()).unwrap();
        assert_eq!(region.given_way(), Some(region.clone()), "to none");

        let half = rect(10, 0, 50, 40);
        let region = region.giving_way([half]);
        assert_eq!(region.rects(), bars, "as it is but then");
        let left = |region: &GlassRegion| {
            let mut left = region
                .given_way()
                .map_or(Vec::new(), |r| r.rects().to_vec());
            left.sort_by_key(|r| r.loc.y);
            left
        };
        assert_eq!(left(&region), [rect(60, 5, 50, 30), bars[1]]);
        let moved = region.moved((7, -3)).expect("it fits");
        assert_eq!(left(&moved), [rect(67, 2, 50, 30), rect(17, 902, 100, 30)]);
        let parts = region.parts(4.0, 4);
        let parts: Vec<_> = parts.iter().map(left).collect();
        assert_eq!(parts, [[rect(60, 5, 50, 30)], [bars[1]]]);

        let whole = GlassRegion::new(vec![bar]).unwrap().giving_way([bar]);
        assert_eq!(whole.given_way(), None, "nothing is left");
        let columns: Vec<_> = (0..500).map(|x| rect(2 * x, 0, 1, 600)).collect();
        let strips = (0..60).map(|y| rect(0, 10 * y, 2000, 2));
        let many = GlassRegion::new(columns).unwrap().giving_way(strips);
        assert_eq!(many.given_way(), None, "better no blur than two");
    }

    /// A shrunk window's half px of the output is several of the region's: it goes under what lies
    /// over it only as far as that reaches without a break, also past a corner, and fills nothing
    /// the client left out beyond.
    #[test]
    fn a_shrunk_turned_region_goes_no_further_than_what_lies_over_it() {
        use std::f64::consts::FRAC_PI_2;
        let bars = vec![rect(20, 10, 20, 80), rect(43, 10, 17, 80)];
        let cases = [
            (
                "a gap between two covers",
                bars.clone(),
                vec![rect(40, 10, 1, 80), rect(42, 10, 1, 80)],
                vec![(40.5, 50.0), (42.5, 50.0)],
                vec![(41.25, 50.0), (41.75, 50.0)],
            ),
            (
                "covers that meet, one shorter",
                bars.clone(),
                vec![rect(40, 10, 1, 80), rect(41, 10, 2, 40)],
                vec![(40.5, 30.0), (40.5, 70.0)],
                vec![(41.25, 70.0), (42.5, 70.0)],
            ),
            (
                "covers that meet all along",
                bars,
                vec![
                    rect(40, 10, 1, 80),
                    rect(41, 10, 2, 40),
                    rect(41, 50, 2, 40),
                ],
                vec![(40.5, 30.0), (41.25, 30.0), (41.75, 70.0), (42.5, 70.0)],
                vec![],
            ),
            (
                "covers beside a corner but not past it",
                vec![rect(20, 30, 40, 40)],
                vec![rect(60, 30, 10, 40), rect(20, 70, 40, 10)],
                vec![(60.5, 50.0)],
                vec![(60.5, 70.5), (61.5, 71.5)],
            ),
            (
                "a cover past the corner too",
                vec![rect(20, 30, 40, 40)],
                vec![rect(60, 30, 10, 50), rect(20, 70, 40, 10)],
                vec![(60.5, 50.0), (40.0, 70.5), (60.5, 70.5)],
                vec![(40.0, 72.5), (62.5, 50.0)],
            ),
        ];
        for (what, rects, over, drawn, left) in cases {
            let region = GlassRegion::new(rects).unwrap().beside(over);
            for turn in [FRAC_PI_2, -FRAC_PI_2, 2.0 * FRAC_PI_2 - 1e-3] {
                let map = Affine2::translation(-50.0, -50.0)
                    .then(&Affine2::rotation(turn))
                    .then(&Affine2::scaling(0.25, 0.25))
                    .then(&Affine2::translation(300.0, 300.0))
                    .homography();
                let times = drawn_at(&region, rect(0, 0, 100, 100), &map);
                for &(x, y) in &drawn {
                    assert_eq!(times(x, y), 1, "{what}: ({x}, {y}) turned by {turn}");
                }
                for &(x, y) in &left {
                    assert_eq!(times(x, y), 0, "{what}: ({x}, {y}) turned by {turn}");
                }
            }
        }
    }

    #[test]
    fn a_region_is_cut_to_the_output() {
        let whole = rect(-50, 700, 200, 200);
        let region = GlassRegion::new(vec![whole]).unwrap();
        assert_eq!(
            region.on_output(&shape(whole), None, output()),
            [rect(0, 700, 150, 100)]
        );
        let far = Affine2::translation(1.0e12, 0.0).homography();
        assert_eq!(region.on_output(&shape(whole), Some(&far), output()), []);
        let moved = region.moved((i32::MAX, 0));
        assert_eq!(
            moved,
            GlassRegion::new(vec![rect(i32::MAX - 50, 700, 200, 200)])
        );
        assert_eq!(moved.unwrap().moved((51, 0)), None);
    }
}
