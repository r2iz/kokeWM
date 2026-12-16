// SPDX-License-Identifier: GPL-3.0-or-later
//! The images of a cursor theme by (shape, pixel size), and their fallbacks.

use std::collections::HashMap;

use koke_geom::{Point, Size};
use koke_resource::census::{Census, CensusKey, Tracked};
use smithay::input::pointer::CursorIcon;

use super::arrow::arrow_cursor;
use super::{CursorImage, CursorImages};

/// The cursor images a [`CursorCache`] keeps, and their pixels' bytes (an image shown for
/// several shapes counts once for each).
pub(crate) const CURSOR_IMAGES: CensusKey = CensusKey::new("cursor.images");

/// The images of one theme at the sizes in use, by (shape, pixel size).
pub(crate) struct CursorCache {
    images: Box<dyn CursorImages>,
    entries: HashMap<(CursorIcon, u32), Entry>,
    census: Census,
}

/// One kept image, counted in the census while kept.
struct Entry {
    image: CursorImage,
    _counted: Tracked,
}

impl CursorCache {
    /// An empty cache of the images of `images`, counted in `census`.
    pub(crate) fn new(images: Box<dyn CursorImages>, census: &Census) -> Self {
        Self {
            images,
            entries: HashMap::new(),
            census: census.clone(),
        }
    }

    /// The image of `shape` at `px` pixels: the theme's image of its CSS name, else of one
    /// of its legacy X names, else the default shape's, else the built-in arrow. Loaded
    /// once per (shape, size) while the size stays in use.
    pub(crate) fn get(&mut self, shape: CursorIcon, px: u32) -> CursorImage {
        if let Some(entry) = self.entries.get(&(shape, px)) {
            return entry.image.clone();
        }
        let image = match self.load(shape, px) {
            Some(image) => image,
            None if shape != CursorIcon::Default => self.get(CursorIcon::Default, px),
            None => {
                tracing::warn!(
                    px,
                    "the cursor theme has no default cursor; using the built-in arrow"
                );
                builtin_arrow(px)
            }
        };
        let bytes = u64::try_from(image.pixels.len()).unwrap_or(u64::MAX);
        let entry = Entry {
            image: image.clone(),
            _counted: self.census.track_bytes(CURSOR_IMAGES, bytes),
        };
        self.entries.insert((shape, px), entry);
        image
    }

    /// Forgets the images of every size but `sizes` (the sizes the outputs draw at now).
    pub(crate) fn retain_sizes(&mut self, sizes: &[u32]) {
        self.entries.retain(|(_, px), _| sizes.contains(px));
    }

    /// The theme's image of `shape` at `px`: by its CSS name, then by its legacy X names.
    fn load(&self, shape: CursorIcon, px: u32) -> Option<CursorImage> {
        std::iter::once(shape.name())
            .chain(shape.alt_names().iter().copied())
            .find_map(|name| self.images.load(name, px))
    }

    /// The (shape, size) of every kept image, sorted by size, then by the shape's name.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> Vec<(&'static str, u32)> {
        let mut kept: Vec<(&'static str, u32)> = self
            .entries
            .keys()
            .map(|&(shape, px)| (shape.name(), px))
            .collect();
        kept.sort_by_key(|&(name, px)| (px, name));
        kept
    }
}

/// The built-in arrow at `px` pixels, its hotspot on the arrow's tip.
fn builtin_arrow(px: u32) -> CursorImage {
    let edge = i32::try_from(px).unwrap_or(i32::MAX);
    let arrow = arrow_cursor(edge);
    // The tip is a pixel corner within the image: rounding keeps it there.
    let tip = arrow.hotspot.0.round() as i32;
    CursorImage {
        size: Size::new(arrow.edge, arrow.edge).expect("the arrow's edge is positive"),
        hotspot: Point::new(tip, tip),
        pixels: arrow.pixels,
    }
}

impl std::fmt::Debug for CursorCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CursorCache")
            .field("kept", &self.entries.len())
            .finish_non_exhaustive()
    }
}
