// SPDX-License-Identifier: GPL-3.0-or-later
//! The cursor a frame tells a consumer that draws the cursor itself (a stream offered with
//! [`StreamOffer::cursor`](crate::StreamOffer::cursor); xdg-desktop-portal's cursor mode
//! "metadata"): where its hotspot is in the frame, and its image when that changed. The
//! frames' pixels then show no cursor, but for those that tell it as the transparent image
//! (below).
//!
//! On the wire it is PipeWire's cursor metadata, as Mutter writes it: an invalid id (0)
//! while the cursor is off the frame; otherwise its position and the hotspot, followed by
//! the image (an RGBA bitmap, premultiplied) on the frames where it changed. An invisible
//! cursor is a bitmap without image data; a cursor the frames' pixels hold is told as
//! [`CursorBitmap::transparent`], one pixel that draws nothing. The metadata holds an image
//! of [`CURSOR_SIZE_MAX`] pixels a side at most.

use std::sync::Arc;

use pipewire::spa::sys as spa_sys;

/// The largest cursor image a frame carries, in pixels a side (Mutter's: consumers ask for
/// a cursor metadata of up to this size).
pub const CURSOR_SIZE_MAX: u32 = 384;

/// The cursor a frame tells its consumer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CursorMeta {
    /// The cursor is not on the frame: the consumer draws none.
    Off,
    /// The cursor is on the frame.
    On {
        /// Where its hotspot is, in the frame's pixels.
        position: (i32, i32),
        /// Where the hotspot is in the image the consumer has (the last one told).
        hotspot: (i32, i32),
        /// The image, on a frame where it changed (`None`: the last one told).
        bitmap: Option<CursorBitmap>,
    },
}

/// A cursor's image: rows of RGBA pixels, premultiplied, four bytes a pixel without
/// padding. An empty one (0 × 0) is an invisible cursor.
#[derive(Clone, PartialEq, Eq)]
pub struct CursorBitmap {
    /// Its width, in pixels.
    pub width: u32,
    /// Its height, in pixels.
    pub height: u32,
    /// Its pixels: `width * height * 4` bytes, shared by the image's clones (the frames that
    /// carry it).
    pub pixels: Arc<[u8]>,
}

impl CursorBitmap {
    /// An invisible cursor's image.
    pub fn invisible() -> Self {
        Self {
            width: 0,
            height: 0,
            pixels: Arc::default(),
        }
    }

    /// An image that draws nothing and that every consumer takes: one pixel, fully
    /// transparent (unlike the invisible one, which is empty: a consumer may pass over an
    /// empty image). Told while the frames' pixels hold the cursor, so that the consumer
    /// draws none over them.
    pub fn transparent() -> Self {
        Self {
            width: 1,
            height: 1,
            pixels: Arc::new([0; 4]),
        }
    }

    /// The bytes of one of its rows.
    pub fn stride(&self) -> u32 {
        self.width.saturating_mul(4)
    }

    /// Whether its pixels are its rows (`width * height * 4` bytes) and it is no larger
    /// than [`CURSOR_SIZE_MAX`] a side: a frame can carry it.
    pub fn is_carried(&self) -> bool {
        self.width <= CURSOR_SIZE_MAX
            && self.height <= CURSOR_SIZE_MAX
            && u64::try_from(self.pixels.len()).ok()
                == Some(u64::from(self.stride()) * u64::from(self.height))
    }
}

impl std::fmt::Debug for CursorBitmap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CursorBitmap")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.pixels.len())
            .finish()
    }
}

/// The bytes of the cursor metadata a stream asks for: its header, a bitmap's header and an
/// image of [`CURSOR_SIZE_MAX`] pixels a side.
pub(crate) fn meta_size() -> usize {
    let side = CURSOR_SIZE_MAX as usize;
    std::mem::size_of::<spa_sys::spa_meta_cursor>()
        + std::mem::size_of::<spa_sys::spa_meta_bitmap>()
        + side * side * 4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bitmap_is_carried_when_its_pixels_are_its_rows_and_it_is_not_too_large() {
        let square = |side: u32, bytes: usize| CursorBitmap {
            width: side,
            height: side,
            pixels: vec![0; bytes].into(),
        };
        assert!(square(24, 24 * 24 * 4).is_carried());
        assert!(square(384, 384 * 384 * 4).is_carried());
        assert!(!square(385, 385 * 385 * 4).is_carried(), "too large");
        assert!(!square(24, 24 * 24 * 4 - 1).is_carried(), "short");
        assert!(CursorBitmap::invisible().is_carried());
        assert_eq!(meta_size(), 28 + 20 + 384 * 384 * 4);
    }

    /// The transparent image is one pixel whose four bytes are zero: an image (unlike the
    /// invisible one's 0 × 0) that draws nothing, and that every frame can carry.
    #[test]
    fn the_transparent_image_is_one_pixel_that_draws_nothing() {
        let transparent = CursorBitmap::transparent();
        assert_eq!(
            (transparent.width, transparent.height, transparent.stride()),
            (1, 1, 4)
        );
        assert_eq!(*transparent.pixels, [0; 4]);
        assert!(transparent.is_carried());
        assert_ne!(transparent, CursorBitmap::invisible());
    }
}
