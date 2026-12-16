// SPDX-License-Identifier: GPL-3.0-or-later
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use crate::coord::{Coord, GeomError};

/// A non-negative, finite extent in coordinate space `S`. Zero is allowed.
pub struct Size<N, S> {
    w: N,
    h: N,
    space: PhantomData<fn() -> S>,
}

impl<N: Coord, S> Size<N, S> {
    /// Creates a size, rejecting negative or non-finite extents.
    pub fn new(w: N, h: N) -> Result<Self, GeomError> {
        if !w.is_finite() || !h.is_finite() {
            return Err(GeomError::NotFinite);
        }
        if w < N::ZERO || h < N::ZERO {
            return Err(GeomError::NegativeSize);
        }
        Ok(Self::new_unchecked(w, h))
    }

    /// Callers guarantee that `w` and `h` are finite and non-negative.
    pub(crate) fn new_unchecked(w: N, h: N) -> Self {
        Self {
            w,
            h,
            space: PhantomData,
        }
    }

    /// The width.
    pub fn w(&self) -> N {
        self.w
    }

    /// The height.
    pub fn h(&self) -> N {
        self.h
    }

    /// Whether the width or the height is zero.
    pub fn is_empty(&self) -> bool {
        self.w == N::ZERO || self.h == N::ZERO
    }
}

impl<N: fmt::Debug, S> fmt::Debug for Size<N, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Size({:?} x {:?})", self.w, self.h)
    }
}

// Implemented by hand so that the space marker `S` needs no trait bounds.
impl<N: Clone, S> Clone for Size<N, S> {
    fn clone(&self) -> Self {
        Self {
            w: self.w.clone(),
            h: self.h.clone(),
            space: PhantomData,
        }
    }
}

impl<N: Copy, S> Copy for Size<N, S> {}

impl<N: PartialEq, S> PartialEq for Size<N, S> {
    fn eq(&self, other: &Self) -> bool {
        self.w == other.w && self.h == other.h
    }
}

impl<N: Eq, S> Eq for Size<N, S> {}

impl<N: Hash, S> Hash for Size<N, S> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.w.hash(state);
        self.h.hash(state);
    }
}
