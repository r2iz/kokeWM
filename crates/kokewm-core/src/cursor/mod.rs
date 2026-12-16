// SPDX-License-Identifier: GPL-3.0-or-later
//! Cursor images (m2-plan 3.29, 4.6): a cursor theme's shapes at the pixel sizes the outputs
//! draw them at, kept while an output uses that size.
//!
//! - [`CursorImages`] loads one named image of a theme at the size nearest a pixel size;
//!   [`XcursorTheme`] reads the xcursor themes (`$XCURSOR_PATH`, the XDG icon directories,
//!   `Inherits`).
//! - [`CursorCache`] keeps images by (shape, pixel size). It finds a shape by its CSS name,
//!   then by its legacy X names (`left_ptr`, `xterm`, ...: older themes have only those),
//!   then shows the default shape, and the built-in [`arrow`] when the theme has not even
//!   that. It forgets the sizes no output uses any more ([`CursorCache::retain_sizes`]).
//!
//! Images are drawn one pixel per physical pixel: a cursor of `size` logical pixels is an
//! image of [`pixel_size`] pixels, never a scaled one.

pub(crate) mod arrow;
mod cache;
mod theme;

#[cfg(test)]
mod tests;

use std::rc::Rc;

use koke_geom::{Buffer, Point, Scale120, Size};

pub(crate) use cache::CursorCache;
pub(crate) use theme::XcursorTheme;

/// One cursor image.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CursorImage {
    /// 8-bit premultiplied ARGB8888 (`Fourcc::Argb8888`: B, G, R, A bytes), rows top-down,
    /// `4 * size.w()` bytes each.
    pub(crate) pixels: Rc<[u8]>,
    pub(crate) size: Size<i32, Buffer>,
    /// Where the pointer's position is in the image, in pixels from its top-left corner.
    pub(crate) hotspot: Point<i32, Buffer>,
}

/// The images of a cursor theme.
pub(crate) trait CursorImages {
    /// The image named `name` whose nominal size is nearest `px` pixels (of an animated
    /// cursor, its first frame); none if the theme has no such name or it cannot be read.
    fn load(&self, name: &str, px: u32) -> Option<CursorImage>;
}

/// The cursor theme and size kokeWM draws with and tells its clients (`XCURSOR_THEME`,
/// `XCURSOR_SIZE`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CursorSettings {
    /// The xcursor theme's name.
    pub(crate) theme: String,
    /// The cursor's size in logical pixels.
    pub(crate) size: u32,
}

/// The pixel size of a cursor of `size` logical pixels on an output of `scale`, rounded half
/// away from zero (24 at 1.5 is 36).
pub(crate) fn pixel_size(size: u32, scale: Scale120) -> u32 {
    i32::try_from(size)
        .ok()
        .and_then(|size| scale.logical_edge_to_physical(size).ok())
        .and_then(|px| u32::try_from(px).ok())
        .unwrap_or(u32::MAX)
}
