// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the input method's candidate popup goes (m2-plan 4.8): by the cursor rectangle of
//! the text input, on the output that has the cursor, inside that output, and off the
//! cursor whenever the output has room for that.

use koke_geom::{GlobalLogical, Point, Rect, Size};

/// The part of one output that the popup may cover.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PopupArea<K> {
    pub(crate) output: K,
    pub(crate) area: Rect<i32, GlobalLogical>,
}

/// Where the popup goes: its top-left corner, on `output` (whose scale it is to get).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PopupPlacement<K> {
    pub(crate) output: K,
    pub(crate) position: Point<i32, GlobalLogical>,
}

/// Places a popup of `popup`'s size for the text cursor at `cursor` (an empty rectangle is
/// a caret one pixel wide or high), on the area of `areas` that has the cursor's centre,
/// or else the nearest one. `None` without areas.
///
/// The first of these that lies inside the area and off the cursor wins: below the cursor,
/// above it, right of it, left of it, each slid along the cursor's edge to stay inside. If
/// none does, the popup slides inside from below the cursor (covering it); a popup larger
/// than the area starts at the area's top or left edge.
pub(crate) fn place_ime_popup<K: Copy>(
    cursor: Rect<i32, GlobalLogical>,
    popup: Size<i32, GlobalLogical>,
    areas: &[PopupArea<K>],
) -> Option<PopupPlacement<K>> {
    let caret = Span2::caret(cursor);
    let chosen = cursor_area(cursor, areas)?;
    let area = Span2::of(chosen.area);
    let (w, h) = (i64::from(popup.w()), i64::from(popup.h()));

    let below = (area.x.slide(caret.x.lo, w), caret.y.hi.max(area.y.lo));
    let above = (area.x.slide(caret.x.lo, w), caret.y.lo.min(area.y.hi) - h);
    let right = (caret.x.hi.max(area.x.lo), area.y.slide(caret.y.lo, h));
    let left = (caret.x.lo.min(area.x.hi) - w, area.y.slide(caret.y.lo, h));
    let fits = |(x, y): (i64, i64)| {
        let placed = Span2 {
            x: Span { lo: x, hi: x + w },
            y: Span { lo: y, hi: y + h },
        };
        area.encloses(&placed) && !placed.overlaps(&caret)
    };
    let (x, y) = [below, above, right, left]
        .into_iter()
        .find(|&at| fits(at))
        .unwrap_or((area.x.slide(caret.x.lo, w), area.y.slide(caret.y.hi, h)));
    // Every candidate that fits lies inside the area, and the fallback slides into it.
    let coordinate = |v: i64| i32::try_from(v).expect("a position inside an i32 area");
    Some(PopupPlacement {
        output: chosen.output,
        position: Point::new(coordinate(x), coordinate(y)),
    })
}

/// The area of `areas` a popup for the text cursor at `cursor` goes on (see
/// [`place_ime_popup`]): the one that has the cursor's centre, or else the nearest one.
/// `None` without areas.
pub(crate) fn cursor_area<K>(
    cursor: Rect<i32, GlobalLogical>,
    areas: &[PopupArea<K>],
) -> Option<&PopupArea<K>> {
    let caret = Span2::caret(cursor);
    let centre = (caret.x.mid(), caret.y.mid());
    areas
        .iter()
        .find(|a| Span2::of(a.area).contains(centre))
        .or_else(|| {
            areas
                .iter()
                .min_by_key(|a| Span2::of(a.area).distance2(centre))
        })
}

/// A half-open range `[lo, hi)` on one axis, in i64 so that no sum of i32 values overflows.
#[derive(Copy, Clone, Debug)]
struct Span {
    lo: i64,
    hi: i64,
}

impl Span {
    fn mid(&self) -> i64 {
        self.lo + (self.hi - self.lo) / 2
    }

    /// Where something `len` long that wants to start at `at` starts inside this span: at
    /// `at` if it fits there, moved in if not, and at the start if it is too long.
    fn slide(&self, at: i64, len: i64) -> i64 {
        if len > self.hi - self.lo {
            self.lo
        } else {
            at.clamp(self.lo, self.hi - len)
        }
    }

    /// How far `v` is outside the span (0 inside, and on the far edge).
    fn distance(&self, v: i64) -> i64 {
        (self.lo - v).max(v - self.hi).max(0)
    }
}

/// A rectangle as two spans.
#[derive(Copy, Clone, Debug)]
struct Span2 {
    x: Span,
    y: Span,
}

impl Span2 {
    fn of(r: Rect<i32, GlobalLogical>) -> Self {
        Self {
            x: Span {
                lo: r.left().into(),
                hi: r.right().into(),
            },
            y: Span {
                lo: r.top().into(),
                hi: r.bottom().into(),
            },
        }
    }

    /// The cursor as a caret: at least one pixel wide and high.
    fn caret(cursor: Rect<i32, GlobalLogical>) -> Self {
        let r = Self::of(cursor);
        Self {
            x: Span {
                hi: r.x.hi.max(r.x.lo + 1),
                ..r.x
            },
            y: Span {
                hi: r.y.hi.max(r.y.lo + 1),
                ..r.y
            },
        }
    }

    fn contains(&self, (x, y): (i64, i64)) -> bool {
        self.x.lo <= x && x < self.x.hi && self.y.lo <= y && y < self.y.hi
    }

    /// The squared distance from the point, in i128: an i64 square of i32 spans can
    /// overflow.
    fn distance2(&self, (x, y): (i64, i64)) -> i128 {
        let (dx, dy) = (
            i128::from(self.x.distance(x)),
            i128::from(self.y.distance(y)),
        );
        dx * dx + dy * dy
    }

    fn encloses(&self, other: &Self) -> bool {
        self.x.lo <= other.x.lo
            && other.x.hi <= self.x.hi
            && self.y.lo <= other.y.lo
            && other.y.hi <= self.y.hi
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.x.lo < other.x.hi
            && other.x.lo < self.x.hi
            && self.y.lo < other.y.hi
            && other.y.lo < self.y.hi
    }
}

#[cfg(test)]
mod tests;
