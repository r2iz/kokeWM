// SPDX-License-Identifier: GPL-3.0-or-later
//! An image that a cursor plane shows from memory, with no texture of it: a picture that
//! changes from frame to frame (a live cursor of the policy's) is copied by the plane alone,
//! and the GPU gets nothing of it while the plane shows it.

use smithay::backend::renderer::ImportAll;
use smithay::backend::renderer::element::memory::MemoryBuffer;
use smithay::backend::renderer::element::{Element, Id, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Physical, Point, Rectangle, Scale};

use super::cursor::CursorOps;
use super::effect::EffectRenderer;

/// Premultiplied ARGB8888 pixels in memory, shown upright, one a physical pixel, at a
/// physical position: its underlying storage is the pixels, as a cursor plane copies them. A
/// frame that has to draw it (no plane took it) makes a texture of them for itself
/// ([`CursorOps::draw_pixels`]). It has no opaque region.
#[derive(Debug)]
pub(crate) struct PixelsElement {
    id: Id,
    memory: MemoryBuffer,
    loc: Point<i32, Physical>,
}

impl PixelsElement {
    /// `memory` with its top-left corner at `loc`. `id` names the pixels: it stays the same
    /// while they do, whatever the place.
    pub(crate) fn new(id: Id, memory: MemoryBuffer, loc: Point<i32, Physical>) -> Self {
        debug_assert_eq!(
            memory.format(),
            smithay::backend::allocator::Fourcc::Argb8888,
            "a cursor plane's format"
        );
        Self { id, memory, loc }
    }
}

impl Element for PixelsElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        CommitCounter::default()
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size(self.memory.size().to_f64())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        let size = self.memory.size();
        Rectangle::new(self.loc, (size.w, size.h).into())
    }
}

impl<R: EffectRenderer + ImportAll> RenderElement<R> for PixelsElement {
    /// Draws all of it, whatever the damage: the cursor's tile is composited anew in each
    /// frame that shows it.
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        _dst: Rectangle<i32, Physical>,
        _damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        R::effects(frame).draw_pixels(&self.memory, self.loc)
    }

    fn underlying_storage(&self, _renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        Some(UnderlyingStorage::Memory(&self.memory))
    }
}
