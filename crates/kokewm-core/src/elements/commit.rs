// SPDX-License-Identifier: GPL-3.0-or-later
//! An element's commit, made from the exact bits of what it draws (ADR-027 decision 11).
//!
//! Smithay's damage tracker draws an element of a kept id again only when its geometry, its
//! place in the order or its commit changed (it compares commits by equality alone). An
//! element whose drawing can change within the same pixels (a color, a radius, a map) takes
//! [`commit_of`] what it draws: a hash of the bits of those values, as [`DrawnBits`] feeds
//! them. The commits replaced a hash of the values' Debug text (judgment-log 146.1) and are
//! equal exactly when that text was, but for NaN payloads, which they tell apart.

use std::fmt::{self, Debug, Write as _};
use std::hash::{DefaultHasher, Hash, Hasher};

use koke_geom::{Affine2, Coord, Homography, Point, Rect, Size};
use koke_render::UserDrawKey;
use koke_render::ops::{BlendMode, ImageAnchor};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::utils::CommitCounter;

#[cfg(test)]
pub(crate) mod oracle;
#[cfg(test)]
mod tests;

/// A value an element draws from, fed to a hasher as the exact bits that change the drawing:
/// two values of one type feed the same bits only if they draw the same.
pub(crate) trait DrawnBits {
    /// Feeds the value's bits to `h`: floats by their bits, an enum's variant by a tag, an
    /// `Option`'s presence by a tag and a sequence's length before its items, so that the
    /// bits of no two values of the type are equal or one a prefix of the other's.
    fn feed<H: Hasher>(&self, h: &mut H);
}

/// A commit that changes whenever `drawn` does (CP-M4-4 R4-3): what an element of a kept id
/// draws other than by its geometry, so that the damage tracker draws it again when it changed
/// within the same pixels (the contract of `plane::ShapeElement`'s commit).
///
/// Values of one type never share a commit (but for a 64-bit collision). Where one element id
/// carries commits of values of different types (a node's solid fill as a shape, its gradient
/// and its image; a face's surface as a shape and as a plane), each value starts with a tag of
/// its kind. A value that wraps the commit of the element whose id it keeps (a blend, a shade,
/// a fill cut around the client or moved into a layer) needs no tag: its bits start with that
/// commit, so they equal another kind's only by a 64-bit collision.
struct BufferedDefaultHasher {
    buf: [u8; 256],
    len: usize,
    inner: DefaultHasher,
}

impl BufferedDefaultHasher {
    #[inline]
    fn new() -> Self {
        Self {
            buf: [0u8; 256],
            len: 0,
            inner: DefaultHasher::new(),
        }
    }

    #[inline]
    fn flush(&mut self) {
        if self.len > 0 {
            self.inner.write(&self.buf[..self.len]);
            self.len = 0;
        }
    }
}

impl Hasher for BufferedDefaultHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        if self.len + bytes.len() <= self.buf.len() {
            self.buf[self.len..self.len + bytes.len()].copy_from_slice(bytes);
            self.len += bytes.len();
            return;
        }
        self.flush();
        if bytes.len() <= self.buf.len() {
            self.buf[..bytes.len()].copy_from_slice(bytes);
            self.len = bytes.len();
        } else {
            self.inner.write(bytes);
        }
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.write(&[i]);
    }

    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.write(&i.to_ne_bytes());
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.write(&i.to_ne_bytes());
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.write(&i.to_ne_bytes());
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.write(&i.to_ne_bytes());
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.write(&i.to_ne_bytes());
    }

    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.write(&i.to_ne_bytes());
    }

    #[inline]
    fn finish(&self) -> u64 {
        let mut inner = self.inner.clone();
        if self.len > 0 {
            inner.write(&self.buf[..self.len]);
        }
        inner.finish()
    }
}

pub(crate) fn commit_of(drawn: &impl DrawnBits) -> CommitCounter {
    let mut hasher = BufferedDefaultHasher::new();
    drawn.feed(&mut hasher);
    CommitCounter::from(hasher.finish() as usize)
}

/// A value fed by its Debug text, then `0xff` (which no UTF-8 text holds, as `str`'s `Hash`
/// ends): for the values whose bits have no accessor and whose text holds no float (a
/// Smithay [`Id`]'s number).
pub(crate) struct DebugText<'a, T>(pub(crate) &'a T);

impl<T: Debug> DrawnBits for DebugText<'_, T> {
    fn feed<H: Hasher>(&self, h: &mut H) {
        struct Text<'h, H>(&'h mut H);
        impl<H: Hasher> fmt::Write for Text<'_, H> {
            fn write_str(&mut self, s: &str) -> fmt::Result {
                self.0.write(s.as_bytes());
                Ok(())
            }
        }
        write!(Text(h), "{:?}", self.0).expect("a Debug impl writes");
        h.write_u8(0xff);
    }
}

macro_rules! fed_as {
    ($($ty:ty => $write:ident),+ $(,)?) => {
        $(impl DrawnBits for $ty {
            fn feed<H: Hasher>(&self, h: &mut H) {
                h.$write(*self);
            }
        })+
    };
}

fed_as!(
    u8 => write_u8,
    u16 => write_u16,
    u32 => write_u32,
    u64 => write_u64,
    usize => write_usize,
    i32 => write_i32,
    i64 => write_i64,
);

impl DrawnBits for bool {
    fn feed<H: Hasher>(&self, h: &mut H) {
        h.write_u8(u8::from(*self));
    }
}

impl DrawnBits for f32 {
    fn feed<H: Hasher>(&self, h: &mut H) {
        h.write_u32(self.to_bits());
    }
}

impl DrawnBits for f64 {
    fn feed<H: Hasher>(&self, h: &mut H) {
        h.write_u64(self.to_bits());
    }
}

impl<T: DrawnBits + ?Sized> DrawnBits for &T {
    fn feed<H: Hasher>(&self, h: &mut H) {
        (**self).feed(h);
    }
}

impl<T: DrawnBits, const N: usize> DrawnBits for [T; N] {
    fn feed<H: Hasher>(&self, h: &mut H) {
        for item in self {
            item.feed(h);
        }
    }
}

impl<T: DrawnBits> DrawnBits for [T] {
    fn feed<H: Hasher>(&self, h: &mut H) {
        h.write_usize(self.len());
        for item in self {
            item.feed(h);
        }
    }
}

impl<T: DrawnBits> DrawnBits for Vec<T> {
    fn feed<H: Hasher>(&self, h: &mut H) {
        self.as_slice().feed(h);
    }
}

impl<T: DrawnBits> DrawnBits for Option<T> {
    fn feed<H: Hasher>(&self, h: &mut H) {
        match self {
            None => h.write_u8(0),
            Some(value) => {
                h.write_u8(1);
                value.feed(h);
            }
        }
    }
}

macro_rules! fed_in_order {
    ($(($($i:tt $t:ident),+)),+ $(,)?) => {
        $(impl<$($t: DrawnBits),+> DrawnBits for ($($t,)+) {
            fn feed<H: Hasher>(&self, h: &mut H) {
                $(self.$i.feed(h);)+
            }
        })+
    };
}

fed_in_order!(
    (0 A, 1 B),
    (0 A, 1 B, 2 C),
    (0 A, 1 B, 2 C, 3 D),
    (0 A, 1 B, 2 C, 3 D, 4 E),
    (0 A, 1 B, 2 C, 3 D, 4 E, 5 F),
    (0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G),
    (0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 I),
    (0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 I, 8 J),
);

impl<N: Copy + DrawnBits, S> DrawnBits for Point<N, S> {
    fn feed<H: Hasher>(&self, h: &mut H) {
        self.x().feed(h);
        self.y().feed(h);
    }
}

impl<N: Coord + DrawnBits, S> DrawnBits for Size<N, S> {
    fn feed<H: Hasher>(&self, h: &mut H) {
        self.w().feed(h);
        self.h().feed(h);
    }
}

/// Its four edges, as its Debug prints them (its size follows from them).
impl<N: Coord + DrawnBits, S> DrawnBits for Rect<N, S> {
    fn feed<H: Hasher>(&self, h: &mut H) {
        self.left().feed(h);
        self.right().feed(h);
        self.top().feed(h);
        self.bottom().feed(h);
    }
}

impl<From, To> DrawnBits for Homography<From, To> {
    fn feed<H: Hasher>(&self, h: &mut H) {
        self.rows().feed(h);
    }
}

impl<S> DrawnBits for Affine2<S> {
    fn feed<H: Hasher>(&self, h: &mut H) {
        self.rows().feed(h);
    }
}

impl DrawnBits for Color32F {
    fn feed<H: Hasher>(&self, h: &mut H) {
        self.components().feed(h);
    }
}

impl<N: DrawnBits, K> DrawnBits for smithay::utils::Rectangle<N, K> {
    fn feed<H: Hasher>(&self, h: &mut H) {
        self.loc.x.feed(h);
        self.loc.y.feed(h);
        self.size.w.feed(h);
        self.size.h.feed(h);
    }
}

impl DrawnBits for CommitCounter {
    fn feed<H: Hasher>(&self, h: &mut H) {
        // Its count: the distance from the first counter, which is always known.
        let count = self
            .distance(Some(CommitCounter::default()))
            .expect("every counter is at or past the first");
        h.write_usize(count);
    }
}

/// By its Debug text, whose number Smithay never gives another id until it wraps: its `Hash`
/// is its allocation's address, which the next id may take once it is dropped.
impl DrawnBits for Id {
    fn feed<H: Hasher>(&self, h: &mut H) {
        DebugText(self).feed(h);
    }
}

macro_rules! fed_by_hash {
    ($($ty:ty),+ $(,)?) => {
        $(impl DrawnBits for $ty {
            fn feed<H: Hasher>(&self, h: &mut H) {
                self.hash(h);
            }
        })+
    };
}

fed_by_hash!(BlendMode, ImageAnchor, UserDrawKey);
