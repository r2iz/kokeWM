// SPDX-License-Identifier: GPL-3.0-or-later
//! The cursor as one element (ADR-010 decision 7): to Smithay's damage tracker it is a
//! rectangle that is damaged when the cursor moves or changes, so that the scene under it
//! is drawn again there; its pieces (a theme's image, or a client's cursor surface tree)
//! are drawn into the output's cursor tile, over that part of the scene, and never into the
//! scene.
//!
//! In a frame that offers it to the cursor plane (m5a-plan 4.4, P1, ADR-028 decision 8) it
//! is a `Kind::Cursor` element whose underlying storage is its one piece's pixels, as
//! Smithay's cursor plane copies them without a renderer of its own (no `renderer_pixman`:
//! `copy_element_to_cursor_bo` takes an ARGB8888 image in memory or an shm buffer, shown
//! upright and unscaled, and copies its rows as they are laid out: kokeWM offers only packed
//! ones); a cursor of another kind of pieces offers no storage, and the
//! plane does not take it. Smithay assigns the planes before it renders the primary plane:
//! a cursor no plane took is drawn into the cursor tile by the same frame, as a cursor that
//! is not offered is.

use std::rc::Rc;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryBuffer;
use smithay::backend::renderer::element::{
    Element, Id, Kind, RenderElement, UnderlyingStorage, render_elements,
};
use smithay::backend::renderer::utils::{Buffer, CommitCounter};
use smithay::backend::renderer::{ImportAll, Renderer, RendererSuper, Texture, buffer_dimensions};
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer as BufferCoords, Physical, Point, Rectangle, Scale, Transform};
use smithay::wayland::shm;

use super::color::ColorSurfaceElement;
use super::effect::EffectRenderer;
use super::image::ImageElement;
use super::pixels::PixelsElement;
use super::plane::PlaneElement;
use super::scene::{SceneImage, SurfaceElement};

/// Cursor operations recorded into an in-progress frame.
///
/// Rectangles are in the frame's output Physical space, the same space as
/// `Frame::draw_solid`'s `dst`, before `Frame::transformation` is applied.
pub(crate) trait CursorOps {
    type Error;

    /// The frame's draws from now until [`end_cursor`](Self::end_cursor) are the cursor's,
    /// over `region` (which may extend past the output): they are composited over the
    /// scene in the output's cursor tile, which the frame shows in `region` instead of the
    /// scene, and they leave the scene as it is. A frame draws one cursor.
    fn begin_cursor(&mut self, region: Rectangle<i32, Physical>) -> Result<(), Self::Error>;

    /// Ends the cursor's draws: the next draws are the scene's again.
    fn end_cursor(&mut self) -> Result<(), Self::Error>;

    /// Draws `pixels` (premultiplied ARGB8888, packed rows) upright, one a physical pixel, the
    /// top-left corner at `at`, with a texture made of them for this frame alone: what a
    /// cursor plane that did not take them would have shown.
    fn draw_pixels(
        &mut self,
        pixels: &MemoryBuffer,
        at: Point<i32, Physical>,
    ) -> Result<(), Self::Error>;
}

render_elements! {
    /// A piece of the cursor: a theme's image, a surface of a client's cursor surface tree,
    /// or the picture of a cursor of the policy's (m6-plan 4.8), stretched and tinted, or as
    /// it is in memory while it is offered to the cursor plane.
    #[derive(Debug)]
    pub(crate) CursorPiece<R> where R: EffectRenderer + ImportAll;
    Surface = SurfaceElement<R>,
    ColorSurface = ColorSurfaceElement<R>,
    Image = ImageElement<<R as RendererSuper>::TextureId>,
    Picture = PlaneElement<R>,
    Pixels = PixelsElement,
}

impl<R: EffectRenderer + ImportAll> CursorPiece<R> {
    /// The client buffer the piece samples: a cursor surface's, none for an image.
    fn client_buffer(&self) -> Option<&Buffer> {
        match self {
            Self::Surface(e) => Some(e.buffer()),
            Self::ColorSurface(e) => Some(e.buffer()),
            _ => None,
        }
    }
}

/// The cursor of one output: its pieces, front to back, at the output scale. Its geometry
/// is their bounding box; it has no opaque region, so the damage tracker draws what lies
/// under it wherever it is damaged, and it draws itself only into the cursor tile
/// ([`CursorOps`]). Offered to the cursor plane, it is a `Kind::Cursor` element.
#[derive(Debug)]
pub(crate) struct CursorElement<R: Renderer> {
    id: Id,
    commit: CommitCounter,
    scale: Scale<f64>,
    geometry: Rectangle<i32, Physical>,
    pieces: Vec<CursorPiece<R>>,
    /// Offered to the cursor plane.
    plane: bool,
    /// The pixels the cursor plane shows instead of the cursor's own ([`Self::encoded_pixels`]).
    encoded: Option<MemoryBuffer>,
}

impl<R: EffectRenderer + ImportAll> CursorElement<R> {
    /// The client buffers that the pieces sample (a cursor surface tree's).
    pub(crate) fn client_buffers(&self) -> impl Iterator<Item = &Buffer> {
        self.pieces.iter().filter_map(CursorPiece::client_buffer)
    }

    /// The region it covers on the output: its pieces' bounding box.
    pub(crate) fn region(&self) -> Rectangle<i32, Physical> {
        self.geometry
    }

    /// Whether it is offered to the cursor plane (P1: then it shows in the tile only where
    /// the frame draws it).
    pub(crate) fn offered(&self) -> bool {
        self.plane
    }

    /// The pieces, front to back.
    #[cfg(test)]
    pub(crate) fn pieces(&self) -> &[CursorPiece<R>] {
        &self.pieces
    }
}

impl<R: Renderer> Element for CursorElement<R> {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        Rectangle::from_size(
            (
                f64::from(self.geometry.size.w),
                f64::from(self.geometry.size.h),
            )
                .into(),
        )
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    /// `Kind::Cursor` while offered to the cursor plane, unspecified otherwise: Smithay tries
    /// a `Kind::Cursor` element on the overlay planes too (P1), so a cursor that does not
    /// want the plane is not one.
    fn kind(&self) -> Kind {
        if self.plane {
            Kind::Cursor
        } else {
            Kind::Unspecified
        }
    }
}

impl<R> RenderElement<R> for CursorElement<R>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Texture + 'static,
{
    /// Draws every piece whole into the cursor tile, back to front, whatever the damage:
    /// the tile is composited anew in each frame that shows it.
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, BufferCoords>,
        _dst: Rectangle<i32, Physical>,
        _damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        R::effects(frame).begin_cursor(self.geometry)?;
        for piece in self.pieces.iter().rev() {
            let geometry = piece.geometry(self.scale);
            let whole = [Rectangle::from_size(geometry.size)];
            piece.draw(frame, piece.src(), geometry, &whole, &[], None)?;
        }
        R::effects(frame).end_cursor()
    }

    /// While offered to the cursor plane, the pixels of its one piece as Smithay's cursor
    /// plane copies them: a theme image's or a policy's picture's in memory, or a cursor
    /// surface's ARGB8888 shm buffer of packed rows that it shows whole, upright and one buffer
    /// pixel per physical pixel. `None` otherwise (a surface tree, a scaled, cropped or
    /// transformed buffer, one of padded rows or another kind): the plane does not take it.
    fn underlying_storage(&self, renderer: &mut R) -> Option<UnderlyingStorage<'_>> {
        if !self.plane {
            return None;
        }
        let [piece] = &self.pieces[..] else {
            return None;
        };
        if let Some(memory) = &self.encoded {
            if self.geometry.size != (memory.size().w, memory.size().h).into()
                || piece.alpha() != 1.0
                || !match piece {
                    CursorPiece::Surface(s) => shows_its_buffer_as_is(s, self.scale),
                    CursorPiece::Image(_) | CursorPiece::Pixels(_) => true,
                    _ => false,
                }
            {
                return None;
            }
            return Some(UnderlyingStorage::Memory(memory));
        }
        match piece {
            CursorPiece::Surface(surface)
                if !shows_its_buffer_as_is(surface, self.scale)
                    || !has_rows_packed_as_the_plane_copies_them(surface.buffer()) =>
            {
                None
            }
            piece => piece.underlying_storage(renderer),
        }
    }
}

/// Whether `buffer` is an ARGB8888 shm buffer whose rows are packed, `width * 4` bytes each:
/// what Smithay's copy into a cursor plane's buffer reads, `stride` bytes a row, unchecked
/// (`copy_element_to_cursor_bo`). Padded rows would show their padding as pixels, and a row
/// longer than the plane buffer's would index past it.
fn has_rows_packed_as_the_plane_copies_them(buffer: &Buffer) -> bool {
    shm::with_buffer_contents(buffer, |_, _, data| {
        data.format == wl_shm::Format::Argb8888 && data.width.checked_mul(4) == Some(data.stride)
    })
    .unwrap_or(false)
}

/// Whether `surface` shows its whole buffer upright, one buffer pixel per physical pixel at
/// `scale`: what a copy of the buffer into a cursor plane's buffer shows.
fn shows_its_buffer_as_is<R>(surface: &SurfaceElement<R>, scale: Scale<f64>) -> bool
where
    R: Renderer + ImportAll,
{
    let Some(size) = buffer_dimensions(surface.buffer()) else {
        return false;
    };
    surface.transform() == Transform::Normal
        && surface.src() == Rectangle::from_size(size.to_f64())
        && surface.geometry(scale).size == (size.w, size.h).into()
}

/// What the cursor of one output keeps across frames: its element's id and commit, what
/// its pieces were, whether it was offered to the cursor plane, and the theme image's pixels
/// in memory. The commit changes when a piece changes (another id or commit, or another part
/// of its buffer, transform or alpha: what Smithay compares of an element of its own) or
/// moves within the cursor, and when the offer changes (P1: a cursor the plane did not take
/// and that did not move since is drawn again by the first frame that does not offer it); a
/// move of the whole cursor keeps it, and the damage tracker draws the old and the new place
/// (the cursor plane moves).
#[derive(Debug)]
pub(crate) struct CursorIdentity {
    id: Id,
    commit: CommitCounter,
    pieces: Vec<PieceState>,
    /// The last element was offered to the cursor plane.
    plane: bool,
    /// The next element is offered to the cursor plane.
    offer: bool,
    /// The pixels the cursor plane shows instead of the cursor's own ([`Self::encoded_pixels`]).
    encoded: Option<MemoryBuffer>,
    /// The pixels of the image last asked for, in memory.
    memory: Option<ImageMemory>,
}

/// An image's pixels as a cursor plane copies them.
#[derive(Debug)]
struct ImageMemory {
    /// The image's pixels it was made of.
    of: Rc<[u8]>,
    /// Names them ([`PixelsElement::new`]).
    id: Id,
    memory: MemoryBuffer,
}

impl ImageMemory {
    fn of(pixels: &Rc<[u8]>, (w, h): (i32, i32)) -> Option<Self> {
        let len = usize::try_from(w)
            .ok()?
            .checked_mul(usize::try_from(h).ok()?)?
            .checked_mul(4)?;
        let memory = MemoryBuffer::from_slice(pixels.get(..len)?, Fourcc::Argb8888, (w, h));
        Some(Self {
            of: Rc::clone(pixels),
            id: Id::new(),
            memory,
        })
    }
}

/// A piece as the identity saw it: its id, its commit, its place relative to the cursor's
/// top-left corner, and how it samples its buffer.
#[derive(Debug, PartialEq)]
struct PieceState {
    id: Id,
    commit: CommitCounter,
    place: Rectangle<i32, Physical>,
    src: Rectangle<f64, BufferCoords>,
    transform: Transform,
    alpha: f32,
}

impl Default for CursorIdentity {
    fn default() -> Self {
        Self {
            id: Id::new(),
            commit: CommitCounter::default(),
            pieces: Vec::new(),
            plane: false,
            offer: false,
            encoded: None,
            memory: None,
        }
    }
}

impl CursorIdentity {
    /// The id of its elements.
    #[cfg(test)]
    pub(crate) fn id(&self) -> &Id {
        &self.id
    }

    /// Offers the elements made from now on to the cursor plane, or stops.
    pub(crate) fn offer_plane(&mut self, offer: bool) {
        self.offer = offer;
    }

    /// The cursor plane shows `memory` instead of the cursor's own pixels, while it is offered.
    pub(crate) fn encoded_pixels(&mut self, memory: Option<&MemoryBuffer>) {
        let next = memory.filter(|_| self.offer);
        if next.map(|m| m.as_ptr()) != self.encoded.as_ref().map(|m| m.as_ptr()) {
            self.commit.increment();
            self.encoded = next.cloned();
        }
    }

    /// Whether the elements made from now on are offered to the cursor plane.
    pub(crate) fn offers(&self) -> bool {
        self.offer
    }

    /// The commit of its last element.
    pub(crate) fn commit(&self) -> CommitCounter {
        self.commit
    }

    /// `element`, its last, is drawn again as if a piece changed: another cursor that shares
    /// its tile changed (the tile is composited anew from every cursor it shows; m6-plan 4.8).
    pub(crate) fn redraw<R: Renderer>(&mut self, element: &mut CursorElement<R>) {
        self.commit.increment();
        element.commit = self.commit;
    }

    /// The pixels of the theme image `image` in memory (ARGB8888, premultiplied: what the
    /// texture was imported from), as a cursor plane copies them; made once per image. `None`
    /// for pixels fewer than its size holds.
    pub(crate) fn memory(&mut self, image: &SceneImage) -> Option<MemoryBuffer> {
        let size = (image.size.w(), image.size.h());
        Some(self.image_memory(&image.pixels, size)?.memory.clone())
    }

    /// The piece of the picture `pixels` of `size` for the cursor plane: its pixels in memory,
    /// its corner at `at`. `None` for pixels fewer than its size holds.
    pub(crate) fn pixels(
        &mut self,
        pixels: &Rc<[u8]>,
        size: (i32, i32),
        at: Point<i32, Physical>,
    ) -> Option<PixelsElement> {
        let ImageMemory { id, memory, .. } = self.image_memory(pixels, size)?;
        Some(PixelsElement::new(id.clone(), memory.clone(), at))
    }

    fn image_memory(&mut self, pixels: &Rc<[u8]>, size: (i32, i32)) -> Option<&ImageMemory> {
        let kept = (self.memory.take()).filter(|kept| Rc::ptr_eq(&kept.of, pixels));
        self.memory = kept.or_else(|| ImageMemory::of(pixels, size));
        self.memory.as_ref()
    }

    /// The cursor element of `pieces` (front to back) at `scale`; `None` without pieces.
    pub(crate) fn element<R>(
        &mut self,
        pieces: Vec<CursorPiece<R>>,
        scale: Scale<f64>,
    ) -> Option<CursorElement<R>>
    where
        R: EffectRenderer + ImportAll,
        R::TextureId: Texture + 'static,
    {
        let geometry = pieces
            .iter()
            .map(|p| p.geometry(scale))
            .reduce(|a, b| a.merge(b))?;
        let origin: Point<i32, Physical> = geometry.loc;
        let states: Vec<PieceState> = pieces
            .iter()
            .map(|p| {
                let mut place = p.geometry(scale);
                place.loc -= origin;
                PieceState {
                    id: p.id().clone(),
                    commit: p.current_commit(),
                    place,
                    src: p.src(),
                    transform: p.transform(),
                    alpha: p.alpha(),
                }
            })
            .collect();
        let plane = self.offer;
        if states != self.pieces || plane != self.plane {
            self.pieces = states;
            self.plane = plane;
            self.commit.increment();
        }
        Some(CursorElement {
            id: self.id.clone(),
            commit: self.commit,
            scale,
            geometry,
            pieces,
            plane,
            encoded: self.encoded.clone(),
        })
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
