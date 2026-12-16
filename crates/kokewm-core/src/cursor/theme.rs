// SPDX-License-Identifier: GPL-3.0-or-later
//! xcursor themes: the xcursor crate finds a cursor's file in a theme (or in the themes it
//! inherits), and its parser reads the file's images. As libXcursor does, a cursor that the
//! theme does not have is looked for in the `default` theme.

use koke_geom::{Point, Size};
use xcursor::CursorTheme;
use xcursor::parser::{Image, parse_xcursor};

use super::{CursorImage, CursorImages};

/// The `default` theme, where a cursor that a theme lacks is looked for.
const DEFAULT_THEME: &str = "default";

/// An installed xcursor theme, then the `default` theme.
#[derive(Debug)]
pub(crate) struct XcursorTheme {
    /// The theme, then the `default` theme (unless it is that one).
    themes: Vec<CursorTheme>,
}

impl XcursorTheme {
    /// The theme named `name`, searched where libXcursor searches (`$XCURSOR_PATH`, else the
    /// XDG icon directories). A theme that is not installed has only the cursors of the
    /// `default` theme.
    pub(crate) fn load(name: &str) -> Self {
        let mut themes = vec![CursorTheme::load(name)];
        if name != DEFAULT_THEME {
            themes.push(CursorTheme::load(DEFAULT_THEME));
        }
        Self { themes }
    }
}

impl CursorImages for XcursorTheme {
    fn load(&self, name: &str, px: u32) -> Option<CursorImage> {
        let path = self.themes.iter().find_map(|theme| theme.load_icon(name))?;
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) => {
                tracing::warn!(path = %path.display(), %e, "cannot read a cursor");
                return None;
            }
        };
        let Some(images) = parse_xcursor(&bytes) else {
            tracing::warn!(path = %path.display(), "a cursor is not an xcursor file");
            return None;
        };
        nearest(&images, px)
    }
}

/// Of the images of an xcursor file, the first (the first frame) of the nominal size nearest
/// `px`; of two sizes as near, the larger.
fn nearest(images: &[Image], px: u32) -> Option<CursorImage> {
    let size = images
        .iter()
        .map(|image| image.size)
        .min_by_key(|&size| (size.abs_diff(px), std::cmp::Reverse(size)))?;
    let image = images.iter().find(|image| image.size == size)?;
    // The parser keeps width, height and the hotspot within 0x7fff.
    let edge = |v: u32| i32::try_from(v).ok();
    Some(CursorImage {
        // The file's pixels are little-endian premultiplied ARGB: B, G, R, A bytes.
        pixels: image.pixels_rgba.as_slice().into(),
        size: Size::new(edge(image.width)?, edge(image.height)?).ok()?,
        hotspot: Point::new(edge(image.xhot)?, edge(image.yhot)?),
    })
}

/// The images of the xcursor file `bytes`, nearest `px` (see [`nearest`]).
#[cfg(test)]
pub(super) fn from_file(bytes: &[u8], px: u32) -> Option<CursorImage> {
    nearest(&parse_xcursor(bytes)?, px)
}
