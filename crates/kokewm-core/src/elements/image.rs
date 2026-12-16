// SPDX-License-Identifier: GPL-3.0-or-later
//! An element that draws a texture one texel per physical pixel, whatever the output scale.

use smithay::backend::renderer::element::memory::MemoryBuffer;
use smithay::backend::renderer::element::{Element, Id, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{Renderer, Texture};
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer, Physical, Point, Rectangle, Scale, Transform};

/// A texture drawn upright and unscaled at a physical position: its geometry is the
/// texture's size at every output scale (unlike Smithay's texture elements, which scale a
/// logical size). Its pixels are premultiplied and it has no opaque region. Its kind is
/// unspecified: a DRM compositor draws it into the frame. The cursor's image is offered to
/// the cursor plane by the cursor's element (`elements::cursor`), which reads the image's
/// pixels in memory ([`ImageElement::with_memory`]).
#[derive(Debug)]
pub(crate) struct ImageElement<T> {
    id: Id,
    commit: CommitCounter,
    texture: T,
    geometry: Rectangle<i32, Physical>,
    /// The texture's pixels in memory, as its underlying storage.
    memory: Option<MemoryBuffer>,
}

impl<T: Texture> ImageElement<T> {
    /// `texture` with its top-left corner at `loc`. `id` stays the same across frames while
    /// the element shows the same texture, so that it is drawn again only where it moved.
    pub(crate) fn new(
        id: Id,
        commit: CommitCounter,
        texture: T,
        loc: Point<i32, Physical>,
    ) -> Self {
        let size = texture.size();
        Self {
            id,
            commit,
            texture,
            geometry: Rectangle::new(loc, (size.w, size.h).into()),
            memory: None,
        }
    }

    /// The element whose underlying storage is `memory`, the texture's own pixels (of the
    /// texture's size): what a cursor plane copies (Smithay's `copy_element_to_cursor_bo`).
    /// `None` keeps it without one.
    pub(crate) fn with_memory(self, memory: Option<MemoryBuffer>) -> Self {
        debug_assert!(
            memory.as_ref().is_none_or(|m| {
                let size = self.texture.size();
                (m.size().w, m.size().h) == (size.w, size.h)
            }),
            "the memory holds the texture's pixels"
        );
        Self { memory, ..self }
    }
}

impl<T: Texture> Element for ImageElement<T> {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        Rectangle::from_size(self.texture.size().to_f64())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }
}

impl<R, T> RenderElement<R> for ImageElement<T>
where
    R: Renderer<TextureId = T>,
    T: Texture,
{
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        smithay::backend::renderer::Frame::render_texture_from_to(
            frame,
            &self.texture,
            src,
            dst,
            damage,
            opaque_regions,
            Transform::Normal,
            1.0,
        )
    }

    fn underlying_storage(&self, _renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        self.memory.as_ref().map(UnderlyingStorage::Memory)
    }
}
