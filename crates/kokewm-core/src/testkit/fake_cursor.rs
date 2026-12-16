// SPDX-License-Identifier: GPL-3.0-or-later
//! A cursor theme in memory: the names it has, the image it makes of each at any size, and
//! the loads it was asked for.

use std::cell::RefCell;
use std::rc::Rc;

use koke_geom::{Point, Size};

use crate::cursor::{CursorImage, CursorImages};

/// The loads a [`FakeCursorTheme`] was asked for, as (name, pixel size), in order; shared,
/// so that a test still sees them once the theme is boxed away.
pub(crate) type FakeCursorLoads = Rc<RefCell<Vec<(String, u32)>>>;

/// A theme with an image of each of its names at every size.
#[derive(Debug)]
pub(crate) struct FakeCursorTheme {
    names: Vec<String>,
    loads: FakeCursorLoads,
}

impl FakeCursorTheme {
    /// A theme with the cursors `names`.
    pub(crate) fn with(names: &[&str]) -> Self {
        Self {
            names: names.iter().map(|&n| n.to_owned()).collect(),
            loads: FakeCursorLoads::default(),
        }
    }

    /// The loads asked of the theme so far.
    pub(crate) fn loads(&self) -> FakeCursorLoads {
        Rc::clone(&self.loads)
    }

    /// The image the theme has of `name` at `px` pixels: `px` x `px`, its hotspot at
    /// (`px` / 4, `px` / 3), opaque colors that differ from pixel to pixel and from name to
    /// name, except the bottom-right quarter, which is transparent.
    pub(crate) fn image(name: &str, px: u32) -> CursorImage {
        let seed = name
            .bytes()
            .fold(0u8, |a, b| a.wrapping_mul(31).wrapping_add(b));
        let mut pixels = Vec::with_capacity((px * px * 4) as usize);
        for y in 0..px {
            for x in 0..px {
                let bgra = if x >= px / 2 && y >= px / 2 {
                    [0; 4]
                } else {
                    // Truncated on purpose: patterns that wrap.
                    let (x, y) = (x as u8, y as u8);
                    [
                        x.wrapping_mul(7).wrapping_add(seed),
                        y.wrapping_mul(11).wrapping_add(seed.wrapping_mul(3)),
                        x.wrapping_add(y).wrapping_mul(5).wrapping_add(64),
                        255,
                    ]
                };
                pixels.extend_from_slice(&bgra);
            }
        }
        let edge = i32::try_from(px).expect("a test-sized cursor");
        CursorImage {
            pixels: pixels.into(),
            size: Size::new(edge, edge).expect("a valid size"),
            hotspot: Point::new(edge / 4, edge / 3),
        }
    }
}

impl CursorImages for FakeCursorTheme {
    fn load(&self, name: &str, px: u32) -> Option<CursorImage> {
        self.loads.borrow_mut().push((name.to_owned(), px));
        self.names
            .iter()
            .any(|n| n == name)
            .then(|| Self::image(name, px))
    }
}
