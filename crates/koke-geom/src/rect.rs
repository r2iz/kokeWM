// SPDX-License-Identifier: GPL-3.0-or-later
use std::fmt;
use std::hash::{Hash, Hasher};

use crate::coord::{Coord, GeomError};
use crate::point::Point;
use crate::size::Size;

/// A half-open rectangle `[left, right) × [top, bottom)` in coordinate space `S`.
///
/// The width and height are non-negative and representable in `N`; empty
/// rectangles (zero width or height) are allowed. The four edges define the
/// rectangle; its size is always derived from them.
pub struct Rect<N, S> {
    left: N,
    top: N,
    right: N,
    bottom: N,
    size: Size<N, S>,
}

impl<N: Coord, S> Rect<N, S> {
    /// Creates a rectangle from its four edges.
    pub fn from_edges(left: N, top: N, right: N, bottom: N) -> Result<Self, GeomError> {
        if ![left, top, right, bottom].iter().all(|v| v.is_finite()) {
            return Err(GeomError::NotFinite);
        }
        if right < left || bottom < top {
            return Err(GeomError::NegativeSize);
        }
        let w = right.checked_sub(left).ok_or(GeomError::Overflow)?;
        let h = bottom.checked_sub(top).ok_or(GeomError::Overflow)?;
        Ok(Self {
            left,
            top,
            right,
            bottom,
            size: Size::new_unchecked(w, h),
        })
    }

    /// Creates a rectangle from its top-left corner and size.
    ///
    /// The edges are authoritative: for `f64`, the resulting size is
    /// `right - left` after rounding, which may differ from `size`.
    pub fn new(origin: Point<N, S>, size: Size<N, S>) -> Result<Self, GeomError> {
        let (x, y) = (origin.x(), origin.y());
        if !x.is_finite() || !y.is_finite() {
            return Err(GeomError::NotFinite);
        }
        let right = x.checked_add(size.w()).ok_or(GeomError::Overflow)?;
        let bottom = y.checked_add(size.h()).ok_or(GeomError::Overflow)?;
        Self::from_edges(x, y, right, bottom)
    }

    /// A rectangle of `size` whose top-left corner is the origin.
    pub fn from_size(size: Size<N, S>) -> Self {
        Self {
            left: N::ZERO,
            top: N::ZERO,
            right: size.w(),
            bottom: size.h(),
            size,
        }
    }

    /// The left edge (inclusive).
    pub fn left(&self) -> N {
        self.left
    }

    /// The top edge (inclusive).
    pub fn top(&self) -> N {
        self.top
    }

    /// The right edge (exclusive).
    pub fn right(&self) -> N {
        self.right
    }

    /// The bottom edge (exclusive).
    pub fn bottom(&self) -> N {
        self.bottom
    }

    /// `right - left`.
    pub fn width(&self) -> N {
        self.size.w()
    }

    /// `bottom - top`.
    pub fn height(&self) -> N {
        self.size.h()
    }

    /// The top-left corner.
    pub fn origin(&self) -> Point<N, S> {
        Point::new(self.left, self.top)
    }

    /// The width and height.
    pub fn size(&self) -> Size<N, S> {
        self.size
    }

    /// Whether the rectangle has zero area.
    pub fn is_empty(&self) -> bool {
        self.size.is_empty()
    }

    /// Whether `p` lies inside the half-open rectangle.
    pub fn contains_point(&self, p: Point<N, S>) -> bool {
        self.left <= p.x() && p.x() < self.right && self.top <= p.y() && p.y() < self.bottom
    }

    /// The overlap of two rectangles, or `None` if it has zero area.
    pub fn intersection(&self, other: &Self) -> Option<Self> {
        let later = |a: N, b: N| if b > a { b } else { a };
        let earlier = |a: N, b: N| if b < a { b } else { a };
        let left = later(self.left, other.left);
        let top = later(self.top, other.top);
        let right = earlier(self.right, other.right);
        let bottom = earlier(self.bottom, other.bottom);
        if left < right && top < bottom {
            Self::from_edges(left, top, right, bottom).ok()
        } else {
            None
        }
    }

    /// Whether the two rectangles overlap with positive area.
    pub fn intersects(&self, other: &Self) -> bool {
        self.intersection(other).is_some()
    }
}

impl<S> Rect<f64, S> {
    /// The rectangle grown by `by` on every side (shrunk by a negative `by`). An error if
    /// `by` or an edge is not finite, or a shrunk rectangle would turn inside out.
    pub fn grown(&self, by: f64) -> Result<Self, GeomError> {
        Self::from_edges(
            self.left - by,
            self.top - by,
            self.right + by,
            self.bottom + by,
        )
    }

    /// The rectangle moved by the shortest way to lie inside `within`, at the same size;
    /// along a side where it is larger than `within`, it starts where `within` starts.
    pub fn kept_inside(&self, within: &Self) -> Self {
        let start = |at: f64, length: f64, from: f64, to: f64| at.min(to - length).max(from);
        let left = start(self.left, self.width(), within.left, within.right);
        let top = start(self.top, self.height(), within.top, within.bottom);
        Self::new(Point::new(left, top), self.size).unwrap_or(*self)
    }

    /// The smallest rectangle of whole pixels that contains it: its edges rounded outward.
    /// [`GeomError::Overflow`] past `i32`.
    pub fn round_out(&self) -> Result<Rect<i32, S>, GeomError> {
        let edge = |v: f64| {
            if (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&v) {
                Ok(v as i32)
            } else {
                Err(GeomError::Overflow)
            }
        };
        Rect::from_edges(
            edge(self.left.floor())?,
            edge(self.top.floor())?,
            edge(self.right.ceil())?,
            edge(self.bottom.ceil())?,
        )
    }
}

impl<S> Rect<f64, S> {
    /// The largest rectangle of whole pixels inside it: its edges rounded inward. `None` if
    /// it covers no whole pixel, or lies past `i32`.
    pub fn round_in(&self) -> Option<Rect<i32, S>> {
        let edge = |v: f64| {
            (f64::from(i32::MIN)..=f64::from(i32::MAX))
                .contains(&v)
                .then_some(v as i32)
        };
        let r = Rect::from_edges(
            edge(self.left.ceil())?,
            edge(self.top.ceil())?,
            edge(self.right.floor())?,
            edge(self.bottom.floor())?,
        )
        .ok()?;
        (!r.is_empty()).then_some(r)
    }
}

impl<S> Rect<i32, S> {
    /// The parts of the rectangle outside `hole`: at most four disjoint rectangles (the band
    /// above the hole, the band below, then the parts left and right of it), none empty.
    pub fn subtract(&self, hole: &Self) -> Vec<Self> {
        let Some(h) = self.intersection(hole).filter(|h| !h.is_empty()) else {
            return vec![*self];
        };
        [
            (self.left, self.top, self.right, h.top),
            (self.left, h.bottom, self.right, self.bottom),
            (self.left, h.top, h.left, h.bottom),
            (h.right, h.top, self.right, h.bottom),
        ]
        .into_iter()
        .filter_map(|(l, t, r, b)| Rect::from_edges(l, t, r, b).ok())
        .filter(|r| !r.is_empty())
        .collect()
    }

    /// The same rectangle with `f64` edges (exact).
    pub fn to_f64(&self) -> Rect<f64, S> {
        Rect {
            left: f64::from(self.left),
            top: f64::from(self.top),
            right: f64::from(self.right),
            bottom: f64::from(self.bottom),
            size: Size::new_unchecked(f64::from(self.size.w()), f64::from(self.size.h())),
        }
    }
}

impl<N: fmt::Debug, S> fmt::Debug for Rect<N, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Rect([{:?}, {:?}) x [{:?}, {:?}))",
            self.left, self.right, self.top, self.bottom
        )
    }
}

// Implemented by hand so that the space marker `S` needs no trait bounds.
impl<N: Clone, S> Clone for Rect<N, S> {
    fn clone(&self) -> Self {
        Self {
            left: self.left.clone(),
            top: self.top.clone(),
            right: self.right.clone(),
            bottom: self.bottom.clone(),
            size: self.size.clone(),
        }
    }
}

impl<N: Copy, S> Copy for Rect<N, S> {}

impl<N: PartialEq, S> PartialEq for Rect<N, S> {
    fn eq(&self, other: &Self) -> bool {
        self.left == other.left
            && self.top == other.top
            && self.right == other.right
            && self.bottom == other.bottom
    }
}

impl<N: Eq, S> Eq for Rect<N, S> {}

impl<N: Hash, S> Hash for Rect<N, S> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.left.hash(state);
        self.top.hash(state);
        self.right.hash(state);
        self.bottom.hash(state);
    }
}
