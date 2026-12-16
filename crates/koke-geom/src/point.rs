// SPDX-License-Identifier: GPL-3.0-or-later
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

/// A position in coordinate space `S`.
///
/// A point is an unchecked carrier: an `f64` point may hold NaN or infinite
/// coordinates. They are rejected with [`GeomError::NotFinite`] by the operations
/// that build rectangles from or convert the point, such as [`Rect::new`] and
/// [`OutputFrame::snap`].
///
/// [`GeomError::NotFinite`]: crate::GeomError::NotFinite
/// [`Rect::new`]: crate::Rect::new
/// [`OutputFrame::snap`]: crate::OutputFrame::snap
pub struct Point<N, S> {
    x: N,
    y: N,
    space: PhantomData<fn() -> S>,
}

impl<N, S> Point<N, S> {
    /// Creates a point.
    pub const fn new(x: N, y: N) -> Self {
        Self {
            x,
            y,
            space: PhantomData,
        }
    }
}

impl<N: Copy, S> Point<N, S> {
    /// The horizontal coordinate.
    pub fn x(&self) -> N {
        self.x
    }

    /// The vertical coordinate.
    pub fn y(&self) -> N {
        self.y
    }
}

impl<S> Point<i32, S> {
    /// The same point with `f64` coordinates (exact).
    pub fn to_f64(&self) -> Point<f64, S> {
        Point::new(f64::from(self.x), f64::from(self.y))
    }
}

impl<N: fmt::Debug, S> fmt::Debug for Point<N, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Point({:?}, {:?})", self.x, self.y)
    }
}

// Implemented by hand so that the space marker `S` needs no trait bounds.
impl<N: Clone, S> Clone for Point<N, S> {
    fn clone(&self) -> Self {
        Self {
            x: self.x.clone(),
            y: self.y.clone(),
            space: PhantomData,
        }
    }
}

impl<N: Copy, S> Copy for Point<N, S> {}

impl<N: PartialEq, S> PartialEq for Point<N, S> {
    fn eq(&self, other: &Self) -> bool {
        self.x == other.x && self.y == other.y
    }
}

impl<N: Eq, S> Eq for Point<N, S> {}

impl<N: Hash, S> Hash for Point<N, S> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.x.hash(state);
        self.y.hash(state);
    }
}
