// SPDX-License-Identifier: GPL-3.0-or-later
//! The cursor tile of an output (ADR-010 decision 7): an FP16 image that a frame copies the
//! cursor's region of the scene into and composites the cursor over in the blend space,
//! and that the encode reads in that region instead of the scene. The scene never holds the
//! cursor. The cursor's cover, the cursor alone over transparent, which the scanout pass draws
//! where the cursor lies in front of what the frame draws there (ADR-047), is such an image too.

use koke_geom::{Framebuffer, Size};
use koke_gpu::{GpuError, Image};

/// The edges of the tile image are multiples of this many pixels, so that a cursor that
/// changes its size by a few pixels keeps its image.
const STEP: i32 = 64;

/// The tile image of one output's scene, made for the first frame that draws a cursor and
/// made again when a cursor needs a tile of another size ([`CursorTile::size_for`]).
#[derive(Debug, Default)]
pub(crate) struct CursorTile {
    image: Option<(Image, Size<i32, Framebuffer>)>,
}

impl CursorTile {
    /// The size of the tile image for a cursor of `size`: each edge rounded up to a
    /// multiple of [`STEP`] (at least one step; an edge past the largest multiple that `i32`
    /// holds is rounded down to it, larger than any scene).
    pub(crate) fn size_for(size: Size<i32, Framebuffer>) -> Size<i32, Framebuffer> {
        let round = |v: i32| v.max(1).saturating_add(STEP - 1) / STEP * STEP;
        Size::new(round(size.w()), round(size.h())).expect("rounded edges are positive")
    }

    /// The tile image of `size` (a [`CursorTile::size_for`]): the current one if it has
    /// that size, otherwise one made with `create`, which replaces it (the old image is
    /// retired as every dropped image is). On an error the tile keeps its image.
    pub(crate) fn prepare(
        &mut self,
        size: Size<i32, Framebuffer>,
        create: impl FnOnce(Size<i32, Framebuffer>) -> Result<Image, GpuError>,
    ) -> Result<(), GpuError> {
        if self.image.as_ref().is_none_or(|(_, s)| *s != size) {
            self.image = Some((create(size)?, size));
        }
        Ok(())
    }

    /// The tile image, once a frame prepared one.
    pub(crate) fn image(&self) -> Option<&Image> {
        self.image.as_ref().map(|(image, _)| image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(w: i32, h: i32) -> Size<i32, Framebuffer> {
        Size::new(w, h).unwrap()
    }

    #[test]
    fn the_tile_size_rounds_each_edge_up_to_a_step() {
        let cases = [
            ((24, 24), (64, 64)),
            ((64, 65), (64, 128)),
            ((1, 200), (64, 256)),
            ((0, 0), (64, 64)),
            ((i32::MAX, 3), (i32::MAX / STEP * STEP, 64)),
        ];
        for ((w, h), expected) in cases {
            let rounded = CursorTile::size_for(size(w, h));
            assert_eq!((rounded.w(), rounded.h()), expected, "{w}x{h}");
        }
    }
}
