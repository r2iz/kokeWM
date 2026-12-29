// SPDX-License-Identifier: GPL-3.0-or-later
//! A backdrop's glass and tint (m6-plan 4.3a's "ガラスと中身" and "ぼかしの読み", 4.11, 4.12):
//! the glass as a framebuffer effect over what its pieces read, which blurs its pieces at one
//! point when Smithay asks it to capture, and draws each piece's blur within the box; past the
//! output's blur area it draws the blurs its output kept of it instead (judgment-log 134).
//! While fx draws its window mapped (scaled and moved, at its alpha) it is made where fx draws
//! it, at that alpha, and blurs anew in each frame its map or alpha changes, its place and
//! filter being in its commit (judgment-log 136). While a mesh or a user's shader draws the
//! window's picture it is made for the px that may cover, and drawn there through its mask
//! ([`super::BentGlassElement`]). A frame makes it from where it lies ([`GlassLie`]), which a
//! closing window's ghost keeps of its decoration's glasses to make them anew as it is drawn
//! (judgment-log 139).
//!
//! The blur a client asks for behind a surface is a glass too ([`GlassLie::of_client`];
//! ADR-040): it has a region ([`GlassRegion`]) in place of the pieces a decoration's box is
//! cut into, is computed for a few boxes that hold the region, and is drawn on it alone.

use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use koke_geom::{Affine2, OutputPhysical, Point, Rect, Scale120};
use koke_ui::{Backdrop, Item, Part, UiScene};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::{Buffer, Physical, Rectangle, Scale, user_data::UserDataMap};

use super::pieces::{self, ClientHole, reach, read_region};
use super::region::{GlassRegion, MAX_BOXES, MAX_HOLES, Shown, cut_into, largest};
use super::{AeroFrame, Cut, FillElement, GlassDrawn, GlassMap, LyingImage};
use crate::elements::commit::{DrawnBits, commit_of};
use crate::elements::effect::{
    EffectOps, EffectRenderer, GlassBlur, Radii, RoundedArea, SdfShape, ShapePlace, SnapshotKey,
};
use crate::elements::ui::{UiDraw, UiElementIds, UiElementKey, UiPiece, UiPlace};
use crate::geom_bridge::rect_from_smithay;
use crate::wm::WindowId;

/// The largest radius of a backdrop's blur, logical px (m6-plan 4.11; the declarations clamp
/// it too).
pub(crate) const MAX_RADIUS: f32 = 64.0;

/// One piece of a glass: its blur, and where it is drawn (`None`: anywhere in the box).
#[derive(Clone, Debug, PartialEq)]
struct Piece {
    blur: GlassBlur,
    clip: Option<Rect<f64, koke_geom::OutputPhysical>>,
    /// The rectangles it is drawn on, of a client's region or around the client of a turned window;
    /// `None`: all of the box.
    shows: Option<Shown>,
}

impl DrawnBits for Piece {
    fn feed<H: Hasher>(&self, h: &mut H) {
        let Self { blur, clip, shows } = self;
        blur.feed(h);
        clip.feed(h);
        shows.feed(h);
    }
}

/// What a glass may do in its frame (its frame's [`super::Admission`]; judgment-log 134). It
/// is not in the glass's commit: a glass that turns from one to the other asks no capture.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum GlassRights {
    /// It blurs its pieces anew when Smithay asks it to capture (within the output's blur
    /// area).
    Blurs,
    /// Past the output's blur area: it never blurs anew. It draws the blur its output kept of
    /// each piece, whatever changed under it since, if every piece has one and `draws_stale`
    /// (else nothing: its tints show), and holds none after its frame.
    KeptOnly {
        /// Whether it draws a kept blur that may be stale (false: it draws nothing, a blur
        /// kept too long past a change under it).
        draws_stale: bool,
    },
}

/// A backdrop's glass (see [`super`]): a framebuffer effect whose geometry is what its pieces
/// read, and whose commit carries what it draws and the backdrops table of its frame
/// ([`super::BackdropTable`]), and its refresh generation and expiry
/// ([`GlassElement::kept_commit`]). When Smithay asks it to capture (also on a new table or
/// generation: the commit changed), or its frame's backdrops no longer hold its blurs (the
/// last guard), its next draw blurs its pieces (in one batch) with the damage it draws as what
/// changed below (all of its geometry on such a frame); it then draws each piece's blur within
/// its box. A glass past the output's blur area draws its kept blurs instead
/// ([`GlassRights`]).
#[derive(Debug, Clone)]
pub(crate) struct GlassElement {
    id: Id,
    commit: CommitCounter,
    /// Its commit as made, of what it draws and its frame's table alone.
    base: CommitCounter,
    geometry: Rectangle<i32, Physical>,
    area: RoundedArea,
    /// What it was made for: it is drawn so alone (J-10227).
    drawn: GlassDrawn,
    /// Its map on the output: its item's, then fx's if it is mapped.
    place: ShapePlace,
    /// Where its box is cut where it lies, on the output or off it.
    clips: Rc<[Option<Rectangle<i32, Physical>>]>,
    /// Shared by the elements made of one piece.
    pieces: Rc<[Piece]>,
    /// What its pieces read, px: the blur area it takes (m6-plan 4.11).
    read_area: u64,
    /// What its pieces blur, as one value ([`GlassElement::look`]).
    look: CommitCounter,
    rights: GlassRights,
    /// Whether the mask it is drawn through is there already
    /// ([`GlassElement::through_a_drawn_mask`]).
    mask_drawn: bool,
    /// Where it lies, before its frame made it ([`GlassElement::lie`]).
    lie: Rc<GlassLie>,
}

/// The effect cache entry of a glass: its pieces' blurs, and whether Smithay asked for new
/// ones.
#[derive(Default)]
pub(super) struct GlassSlot<B> {
    pub(super) blurs: RefCell<Vec<B>>,
    pub(super) capture: RefCell<bool>,
}

impl<B: 'static> GlassSlot<B> {
    pub(super) fn in_cache(cache: &UserDataMap) -> &Self {
        cache.get_or_insert(|| Self {
            blurs: RefCell::new(Vec::new()),
            capture: RefCell::new(true),
        })
    }
}

impl GlassElement {
    /// The blurs of its pieces, lower first.
    #[cfg(test)]
    pub(crate) fn blurs(&self) -> Vec<GlassBlur> {
        self.pieces.iter().map(|p| p.blur).collect()
    }

    /// Where it draws its blur: its shape's map on the output.
    #[cfg(test)]
    pub(crate) fn place(&self) -> ShapePlace {
        self.place
    }

    /// The shape it draws its blur in, before its map.
    #[cfg(test)]
    pub(crate) fn area(&self) -> RoundedArea {
        self.area
    }

    /// What it was made for: it is drawn so alone (judgment-log 136, J-10227).
    pub(crate) fn drawn(&self) -> &GlassDrawn {
        &self.drawn
    }

    /// The glass where it lies, before its frame made it: a closing window's ghost keeps it
    /// (judgment-log 139).
    pub(crate) fn lie(&self) -> &GlassLie {
        &self.lie
    }

    /// The same glass under element id `id` (its name in an output's effect namespace).
    pub(crate) fn named(&self, id: Id) -> Self {
        Self { id, ..self.clone() }
    }

    /// The output's px its pieces read: the blur area it takes (m6-plan 4.11).
    pub(crate) fn read_area(&self) -> u64 {
        self.read_area
    }

    /// What its pieces blur (their regions and clips, filters and blur epoch) as one value:
    /// another look has no kept blur of this one (judgment-log 134, J-10097).
    pub(crate) fn look(&self) -> CommitCounter {
        self.look
    }

    /// What it may do in its frame (made as [`GlassRights::Blurs`]).
    pub(crate) fn rights(&self) -> GlassRights {
        self.rights
    }

    /// From now on it draws only the blur its output kept of it ([`GlassRights::KeptOnly`]).
    pub(crate) fn keep_only(&mut self, draws_stale: bool) {
        self.rights = GlassRights::KeptOnly { draws_stale };
    }

    /// Whether it may blur anew ([`GlassRights::Blurs`]).
    pub(crate) fn blurs_anew(&self) -> bool {
        self.rights == GlassRights::Blurs
    }

    /// Its commit carries its refresh generation and whether the blur its output kept of it
    /// is too old to draw (judgment-log 134, J-10040, J-10048, J-10049): a new generation (a
    /// stale glass that blurs again) or a blur grown too old changes its commit, so Smithay
    /// damages it and asks it to capture, once; its rights do not. At generation 0, not
    /// expired, its commit is the one it was made with.
    pub(crate) fn kept_commit(&mut self, generation: u64, expired: bool) {
        self.commit = if generation == 0 && !expired {
            self.base
        } else {
            commit_of(&(self.base, generation, expired))
        };
    }

    /// Whether a client asked for it ([`GlassLie::of_client`]), else it is a decoration's.
    pub(crate) fn is_clients(&self) -> bool {
        self.lie.is_clients()
    }

    /// Where it hides what lies behind it while its window rests, under a blur of it (absolute
    /// physical px, out to whole ones): its pieces, or the box of one made mapped but the client
    /// it leaves out ([`Self::hides_drawn_whole`]). Nowhere while its own item is translucent, as
    /// one that fades in.
    pub(crate) fn hides(&self) -> Vec<Rectangle<i32, Physical>> {
        match self.drawn {
            _ if self.lie.multiply[3] < 1.0 => Vec::new(),
            GlassDrawn::Lying => self.regions().collect(),
            GlassDrawn::Mapped(_) => self.lie.but_its_client(),
            GlassDrawn::Masked(_) => {
                let whole = self.whole();
                self.clips
                    .iter()
                    .filter_map(|clip| clip.or(whole))
                    .collect()
            }
        }
    }

    /// Where it hides it besides for as long as it is drawn whole ([`GlassLie::is_whole`]),
    /// however it is drawn now: the client that it leaves out.
    pub(crate) fn hides_drawn_whole(&self) -> Vec<Rectangle<i32, Physical>> {
        match (&self.lie.hole, self.whole()) {
            (Some(hole), Some(whole)) if self.lie.multiply[3] >= 1.0 => {
                let hole = hole.as_slice().iter();
                hole.filter_map(|r| r.intersection(whole)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Its whole box where it lies (absolute physical px, out to whole ones), wherever its
    /// pieces are cut and whatever part of it is on the output; `None` if it covers nothing.
    pub(crate) fn whole(&self) -> Option<Rectangle<i32, Physical>> {
        self.lie.whole()
    }

    /// The rectangles of a client's region it draws on, absolute physical px; none for a
    /// decoration's.
    pub(crate) fn shown(&self) -> impl Iterator<Item = Rectangle<i32, Physical>> + '_ {
        let shows = self.pieces.iter().filter_map(|p| p.shows.as_ref());
        shows.flat_map(|s| s.rects().iter().copied())
    }

    /// The same glass drawn through a mask that an earlier frame drew (a ghost's, once for all):
    /// its frame draws nothing of its region.
    pub(crate) fn through_a_drawn_mask(self) -> Self {
        Self {
            mask_drawn: true,
            ..self
        }
    }

    /// How many rectangles of a client's region its frame draws: on the output, or in its mask,
    /// which a bent window's may draw anew in each frame, a ghost's in the first that needs it.
    pub(crate) fn rects_drawn(&self) -> usize {
        match (&self.drawn, &self.lie.region) {
            (GlassDrawn::Masked(_), _) if self.mask_drawn => 0,
            (GlassDrawn::Masked(_), Some(region)) => region.rects().len(),
            _ => self.shown().count(),
        }
    }

    /// Where its pieces blur, absolute physical px.
    pub(crate) fn regions(&self) -> impl Iterator<Item = Rectangle<i32, Physical>> + '_ {
        self.pieces.iter().map(|p| p.blur.region)
    }

    /// Its pieces' glass ids (koke-render's `GlassId`s, under which the output keeps their
    /// blurs).
    pub(crate) fn glass_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.pieces.iter().map(|p| p.blur.id)
    }

    /// The glass ids a client's glass that is drawn elsewhere has where it rests: the blurs the
    /// output kept of it there are drawn again once its window rests. None for another glass.
    pub(crate) fn resting_ids(&self) -> impl Iterator<Item = u64> + '_ {
        let elsewhere = self.is_clients() && self.drawn != GlassDrawn::Lying;
        (0..MAX_BOXES)
            .filter(move |_| elsewhere)
            .map(|n| glass_id(&self.lie.key, GlassPiece::Rest, n))
    }

    /// Its blur as one glass (a bent window's: [`super::BentGlassElement`]): its first
    /// piece's, under whose id the output keeps it (the glass is drawn whole or bent, never
    /// both in one frame); `None` without a piece.
    pub(crate) fn blur(&self) -> Option<GlassBlur> {
        self.pieces.first().map(|p| p.blur)
    }

    /// Where it draws, as shapes of opaque white (a bent window's glass mask: the user's
    /// request of 2026-11-16): its box on each piece, but `holes` (absolute: what the
    /// window's content surely covers, m6-plan 4.3a's rule) cut out of the pieces of a glass
    /// that lies where its item does (a glass moved by its item's map draws its whole box, as
    /// its pieces do). A client's glass covers its region but `holes`, in no more rectangles than
    /// were counted of it ([`Self::rects_drawn`]): a hole that would make more is left in, under
    /// what covers it.
    pub(crate) fn coverage<T>(&self, holes: &[Rectangle<i32, Physical>]) -> Vec<UiPiece<T>> {
        let white = Color32F::new(1.0, 1.0, 1.0, 1.0);
        self.covered(holes)
            .into_iter()
            .map(|clip| {
                let cut = clip.map(Cut::from);
                filled(Id::new(), self.area, self.lie.item_map, cut, white)
            })
            .collect()
    }

    /// Its [`Self::coverage`] in the colors of `layer` (its window's bent layer where the
    /// window rests) in place of white, opaque as it is over black: the mask a user's shader draws as it
    /// draws the layer. The shader finds the layer's own colors in it, so that one that keeps
    /// or clears the window by them decides the same for the blur.
    pub(crate) fn coverage_showing<T: Clone>(
        &self,
        holes: &[Rectangle<i32, Physical>],
        layer: &LyingImage<T>,
    ) -> Vec<UiPiece<T>> {
        showing(self.area, self.lie.item_map, self.covered(holes), layer)
    }

    /// The parts of its box it draws, `holes` cut out ([`Self::coverage`]); `None`: all of it.
    fn covered(
        &self,
        holes: &[Rectangle<i32, Physical>],
    ) -> Vec<Option<Rect<f64, OutputPhysical>>> {
        let clips: Vec<Option<Rectangle<i32, Physical>>> = match &self.lie.region {
            // All of it, off the output too: the mesh may bring that onto it.
            Some(region) => {
                let holes = largest(holes.iter().copied(), MAX_HOLES);
                let left = cut_into(region.rects().len(), region.rects().to_vec(), holes);
                left.into_iter().map(Some).collect()
            }
            None => self
                .clips
                .iter()
                .flat_map(|clip| match clip {
                    None => vec![None],
                    Some(clip) => pieces::pieces(*clip, holes).into_iter().map(Some).collect(),
                })
                .collect(),
        };
        clips
            .into_iter()
            .map(|clip| {
                clip.and_then(|c| rect_from_smithay(c).ok())
                    .map(|c| c.to_f64())
            })
            .collect()
    }

    /// Draws each piece's blur of `blurs` (in its pieces' order) within its box, limited to
    /// `damage` (relative to `dst`, its geometry).
    fn draw_blurs<O: EffectOps>(
        &self,
        ops: &mut O,
        blurs: &[O::Backdrop],
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), O::Error> {
        for (piece, blur) in self.pieces.iter().zip(blurs) {
            let place = ShapePlace {
                clip: piece.clip,
                ..self.place
            };
            let Some(shows) = &piece.shows else {
                ops.draw_glass(blur, &self.area, &place, dst, damage)?;
                continue;
            };
            if let Some(pieces) = shows.pieces() {
                ops.begin_pieces(pieces);
                let drawn = ops.draw_glass(blur, &self.area, &place, dst, damage);
                ops.end_pieces();
                drawn?;
                continue;
            }
            // Whole pixels, as damage is: edges the shape's coverage blended would show where
            // two of the region's rectangles meet.
            let shown = shows.cut(dst, damage);
            if !shown.is_empty() {
                ops.draw_glass(blur, &self.area, &place, dst, &shown)?;
            }
        }
        Ok(())
    }
}

impl Element for GlassElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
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

    fn is_framebuffer_effect(&self) -> bool {
        true
    }
}

impl<R: EffectRenderer> RenderElement<R> for GlassElement {
    fn capture_framebuffer(
        &self,
        _frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        _dst: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), R::Error> {
        *GlassSlot::<R::Backdrop>::in_cache(cache)
            .capture
            .borrow_mut() = true;
        Ok(())
    }

    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        let Some(cache) = cache else {
            return Ok(());
        };
        let slot = GlassSlot::<R::Backdrop>::in_cache(cache);
        let mut ops = R::effects(frame);
        let mut blurs = slot.blurs.borrow_mut();
        let captured = std::mem::take(&mut *slot.capture.borrow_mut());
        if let GlassRights::KeptOnly { draws_stale } = self.rights {
            // Past the output's blur area (judgment-log 134, J-10041): never a new blur, and
            // none held after the frame. Every piece is asked, so that the renderer marks each
            // one stale that a capture (a change below) or a missing blur makes stale; all of
            // them are drawn or none.
            blurs.clear();
            let mut kept = Vec::with_capacity(self.pieces.len());
            for piece in &*self.pieces {
                kept.push(ops.glass_kept(&piece.blur, captured)?);
            }
            if draws_stale && let Some(kept) = kept.into_iter().collect::<Option<Vec<_>>>() {
                self.draw_blurs(&mut ops, &kept, dst, damage)?;
            }
            return Ok(());
        }
        // Asked no capture, but its slot does not hold its blurs (it drew the blur it kept
        // past the area in an earlier frame, or its frame's table is new): its kept blurs,
        // if every piece has one, then held as its own (J-10042). A new blur here would read
        // last frame's composite wherever the damage is not, its own tint in it (J-4358): with
        // its slot empty (it drew past the area) and a piece without one (the renderer let it
        // go, and marked it stale), it draws nothing in this frame, and blurs anew in turn,
        // asked to capture all of it (J-10096).
        let held = blurs.len() == self.pieces.len() && blurs.iter().all(|b| ops.holds(b));
        if !captured && !held {
            let mut kept = Vec::with_capacity(self.pieces.len());
            for piece in &*self.pieces {
                kept.push(ops.glass_kept(&piece.blur, false)?);
            }
            match kept.into_iter().collect::<Option<Vec<_>>>() {
                Some(kept) => *blurs = kept,
                None if blurs.is_empty() => return Ok(()),
                None => {}
            }
        }
        // Blurs the frame's backdrops do not hold draw nothing: they blur anew. The commit
        // carries the table, so Smithay asks for the capture on a new one (R3-1); this is the
        // last guard (J-4861's (c)), should a frame ever draw with a table it was not made
        // for.
        if captured || blurs.len() != self.pieces.len() || !blurs.iter().all(|b| ops.holds(b)) {
            let below: Vec<_> = damage
                .iter()
                .map(|d| Rectangle::new(d.loc + dst.loc, d.size))
                .collect();
            blurs.clear();
            for piece in &*self.pieces {
                blurs.push(ops.glass(&piece.blur, &below)?);
            }
        }
        self.draw_blurs(&mut ops, &blurs, dst, damage)
    }
}

/// The part `clip` (`None`: all) of `area` under `map` filled with `color`, as element `id`.
fn filled<T>(
    id: Id,
    area: RoundedArea,
    map: Affine2<OutputPhysical>,
    clip: Option<Cut>,
    color: Color32F,
) -> UiPiece<T> {
    UiPiece::Shape {
        id,
        shape: SdfShape::Fill { area, color },
        map,
        clip: clip.map(Box::new),
        opaque: false,
    }
}

/// The parts `clips` (`None`: all) of `area` under `map`, each showing `image` over opaque
/// black.
fn showing<T: Clone>(
    area: RoundedArea,
    map: Affine2<OutputPhysical>,
    clips: Vec<Option<Rect<f64, OutputPhysical>>>,
    image: &LyingImage<T>,
) -> Vec<UiPiece<T>> {
    let map = map.homography();
    clips
        .into_iter()
        .filter_map(|clip| FillElement::showing(area, ShapePlace { map, clip }, image.clone()))
        .map(|fill| UiPiece::Fill(Box::new(fill)))
        .collect()
}

/// A backdrop's glass where it lies, before a frame makes it (judgment-log 139): its glass's
/// key, its shape where its item lies and its item's map on the output, its blur's radius (the
/// output's physical px) and saturation, and its color's multiply before any alpha of fx's. A
/// frame makes its glass of it ([`GlassLie::glass`]) as it draws the window ([`GlassDrawn`]);
/// a closing window's ghost keeps the lies of its decoration's glasses, moved into its image
/// ([`GlassLie::moved`]), and the outputs' frames make them as they draw the ghost
/// (`elements::ghost::GhostGlass`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GlassLie {
    /// Its glass's key: the renderer keeps its blurs under ids of it ([`glass_id`]).
    key: GlassKey,
    /// Its shape where its item lies, before its item's map.
    area: RoundedArea,
    /// Its item's map on the output.
    item_map: Affine2<OutputPhysical>,
    /// Its blur's radius, the output's physical px.
    radius: f64,
    saturation: f32,
    /// What its color multiplies, each premultiplied channel, before any alpha of fx's.
    multiply: [f32; 4],
    /// The ghost that holds it ([`GlassLie::for_ghost`]); `None`: its window does.
    ghost: Option<SnapshotKey>,
    /// Where in its shape a client's region lets it draw; `None`: a decoration's.
    region: Option<GlassRegion>,
    /// The client that a decoration's leaves out (`under_client: false`).
    hole: Option<ClientHole>,
}

/// The least radius, physical px, of the blur of a client's glass that blurs at all: below it the
/// renderer keeps the glass's image at half the output's resolution, and a few windows as large as
/// the output fill its memory for them, which stops every blur of the output for a while.
const MIN_CLIENT_RADIUS: f64 = 3.0;

/// What a glass is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum GlassKey {
    /// A decoration's backdrop.
    Backdrop(UiElementKey),
    /// The blur a client asked for behind a surface.
    Surface {
        /// The surface's own number ([`ClientGlass::surface`]).
        surface: u64,
        /// Which part of the surface's region ([`GlassLie::parts`]).
        part: usize,
        window: Option<WindowId>,
    },
}

/// The blur a client asked for behind one of its surfaces, where it lies on an output, in its
/// physical px ([`GlassLie::of_client`]).
#[derive(Clone, Debug)]
pub(crate) struct ClientGlass {
    /// The surface's own number, for as long as the process runs.
    pub(crate) surface: u64,
    /// The window it is the lowest glass of, if kokeWM decorates that window.
    pub(crate) window: Option<WindowId>,
    /// The shape the surface shows in (its window's client's corners).
    pub(crate) shape: RoundedArea,
    /// Where in that shape.
    pub(crate) region: GlassRegion,
    pub(crate) radius: f64,
    pub(crate) saturation: f32,
    /// How opaque it is where it lies, in `[0, 1]`.
    pub(crate) alpha: f32,
}

impl GlassLie {
    /// The glass of the blur a client asked for.
    pub(crate) fn of_client(glass: ClientGlass) -> Self {
        Self {
            key: GlassKey::Surface {
                surface: glass.surface,
                part: 0,
                window: glass.window,
            },
            area: glass.shape,
            item_map: Affine2::identity(),
            radius: glass.radius,
            saturation: glass.saturation,
            multiply: [glass.alpha; 4],
            ghost: None,
            region: Some(glass.region),
            hole: None,
        }
    }

    /// A decoration's glass of `area`, blurred by `radius` (tests only).
    #[cfg(all(test, feature = "testkit"))]
    pub(crate) fn of_decoration(key: UiElementKey, area: RoundedArea, radius: f64) -> Self {
        Self {
            key: GlassKey::Backdrop(key),
            area,
            item_map: Affine2::identity(),
            radius,
            saturation: 1.0,
            multiply: [1.0; 4],
            ghost: None,
            region: None,
            hole: None,
        }
    }

    /// The same glass as at most `most`, each of a part of its client's region
    /// ([`GlassRegion::parts`]).
    pub(crate) fn parts(self, most: usize) -> Vec<Self> {
        let (
            Some(region),
            GlassKey::Surface {
                surface, window, ..
            },
        ) = (&self.region, self.key)
        else {
            return vec![self];
        };
        let parts = region.parts(self.blurs_by(), most).into_iter().enumerate();
        parts
            .map(|(part, region)| Self {
                key: GlassKey::Surface {
                    surface,
                    part,
                    window,
                },
                region: Some(region),
                ..self.clone()
            })
            .collect()
    }

    /// The radius of its blur on the output, physical px (none at 0).
    fn blurs_by(&self) -> f64 {
        match self.region {
            Some(_) if self.radius > 0.0 => self.radius.max(MIN_CLIENT_RADIUS),
            _ => self.radius,
        }
    }

    /// Its window; `None` for a client's that is not its decorated window's lowest.
    pub(crate) fn window(&self) -> Option<WindowId> {
        match self.key {
            GlassKey::Backdrop(key) => Some(key.window),
            GlassKey::Surface { window, .. } => window,
        }
    }

    /// Whether a client asked for it ([`Self::of_client`]), else it is a decoration's.
    pub(crate) fn is_clients(&self) -> bool {
        self.region.is_some()
    }

    /// The same glass moved by `by` whole physical px (into a closing window's ghost's image,
    /// as the bent layer moves the pieces: its shape, and its item's map taken along); `None`
    /// if it does not fit the coordinates.
    pub(crate) fn moved(&self, by: (i32, i32)) -> Option<Self> {
        let (x, y) = (f64::from(by.0), f64::from(by.1));
        let rect = self.area.rect;
        let rect = Rect::new(Point::new(rect.left() + x, rect.top() + y), rect.size()).ok()?;
        let region = match &self.region {
            Some(region) => Some(region.moved(by)?),
            None => None,
        };
        let hole = match &self.hole {
            Some(hole) => Some(hole.moved(by)?),
            None => None,
        };
        Some(Self {
            region,
            hole,
            area: RoundedArea { rect, ..self.area },
            item_map: Affine2::translation(-x, -y)
                .then(&self.item_map)
                .then(&Affine2::translation(x, y)),
            ..self.clone()
        })
    }

    /// Its shape where it lies, showing `image` over opaque black
    /// ([`GlassElement::coverage_showing`]): all of it but the client it leaves out; a client's
    /// on its region.
    pub(crate) fn coverage_showing<T: Clone>(&self, image: &LyingImage<T>) -> Vec<UiPiece<T>> {
        let parts = match (&self.region, &self.hole) {
            (Some(region), _) => Some(region.rects().to_vec()),
            (None, Some(hole)) => {
                (self.whole()).map(|whole| pieces::pieces_around(whole, Some(hole), &[]))
            }
            (None, None) => None,
        };
        let clips = match parts {
            None => vec![None],
            Some(parts) => (parts.into_iter())
                .filter_map(|r| Some(Some(rect_from_smithay(r).ok()?.to_f64())))
                .collect(),
        };
        showing(self.area, self.item_map, clips, image)
    }

    /// The same glass as the ghost whose image is `ghost` holds it (judgment-log 139.5, 145): its
    /// blur is kept under a piece of that ghost's own, apart from those its window's glass keeps,
    /// as the window may show again while its ghost lasts, and from another ghost's of the same
    /// window (closed again while the first one lasts).
    pub(crate) fn for_ghost(self, ghost: SnapshotKey) -> Self {
        Self {
            ghost: Some(ghost),
            ..self
        }
    }

    /// The piece its blur is kept as where it is drawn as `drawn`. (Through a mask as where it
    /// rests: it is one or the other in a frame.)
    fn kept_as(&self, drawn: &GlassDrawn) -> GlassPiece {
        match (self.ghost, drawn) {
            (Some(ghost), _) => GlassPiece::Ghost(ghost),
            (None, GlassDrawn::Mapped(_)) => GlassPiece::Mapped,
            (None, GlassDrawn::Lying | GlassDrawn::Masked(_)) => GlassPiece::Rest,
        }
    }

    /// The same glass as an output of scale `to` blurs it, made where it lay on one of `from`:
    /// its blur's radius at `to` (where it lies, and under which map, is the caller's).
    pub(crate) fn rescaled(&self, from: Scale120, to: Scale120) -> Self {
        Self {
            radius: self.radius * to.as_f64() / from.as_f64(),
            ..self.clone()
        }
    }

    /// Whether `drawn` draws a decoration's glass whole, over the client that it leaves out too:
    /// scaled and moved with its window, for as long as that lasts (judgment-log 136).
    fn is_whole(drawn: &GlassDrawn) -> bool {
        let upright = |under: &GlassMap| pieces::keeps_upright(&under.map);
        drawn.mapped().is_some_and(upright)
    }

    /// What of its box is drawn, as `drawn` says, around the client it leaves out where its window
    /// is turned or tilted, and may stay so; `None`: all of it ([`Self::is_whole`]), but what its
    /// clips cut.
    fn around(&self, drawn: &GlassDrawn) -> Option<Vec<Rectangle<i32, Physical>>> {
        let turned = drawn.mapped().is_some() && !Self::is_whole(drawn);
        (turned && self.hole.is_some()).then(|| self.but_its_client())
    }

    /// Its box, but the client it leaves out.
    fn but_its_client(&self) -> Vec<Rectangle<i32, Physical>> {
        let around = |whole| pieces::pieces_around(whole, self.hole.as_ref(), &[]);
        self.whole().map_or_else(Vec::new, around)
    }

    /// What of `region`, a client's, is blurred as `drawn` says: all but where the glass of its
    /// window's decoration, drawn whole, takes its place; `None` if nothing is.
    fn left_of(region: &GlassRegion, drawn: &GlassDrawn) -> Option<GlassRegion> {
        match Self::is_whole(drawn) {
            true => region.given_way(),
            false => Some(region.clone()),
        }
    }

    /// Whether it is a client's that has no glass as `drawn` says only because its window's
    /// decoration takes its place there: drawn otherwise it has one.
    pub(crate) fn gives_way(&self, drawn: &GlassDrawn) -> bool {
        let region = self.region.as_ref();
        region.is_some_and(|region| Self::left_of(region, drawn).is_none())
    }

    /// Its glass in `frame` (an output's: whether its glasses blur, the output, its backdrops
    /// table), drawn as `drawn` says, its element's id `id`'s. Where it lies it has a piece on each
    /// of `clips` (`None`: its whole box) that lies on the output; mapped with its window
    /// (judgment-log 136: its item's map then fx's, its multiply times fx's alpha) and through its
    /// mask it is one whole piece. A client's draws on its region instead, one that is turned around
    /// its client ([`Self::around`]). None if the output's
    /// glasses do not blur, it has no radius, it is drawn at an alpha of 0 or folded to nothing by
    /// the map, or it reads nothing on the output. The frame admits it later
    /// ([`super::admit_frame`]).
    pub(crate) fn glass(
        &self,
        drawn: &GlassDrawn,
        clips: &[Option<Rectangle<i32, Physical>>],
        frame: &AeroFrame,
        id: impl FnOnce() -> Id,
    ) -> Option<GlassElement> {
        let Placed { place, bounds, .. } = self.placed(drawn)?;
        let area = self.area;
        let radius = self.blurs_by();
        // Mapped, the glass is drawn at the window's alpha, as its tints are (J-10232): at 0
        // none. A mask is drawn at it.
        let alpha = drawn.mapped().map_or(1.0, |under| under.alpha);
        let multiply = self.multiply.map(|channel| channel * alpha);
        // fx's map that folds the box to nothing (a frame it draws 0 wide) leaves nothing to
        // blur.
        let shown = drawn.mapped().is_none() || place.map.inverse().is_some();
        if !(frame.blurs() && radius > 0.0 && multiply[3] > 0.0 && shown) {
            return None;
        }
        let reach = reach(radius);
        let output = frame.output();
        let kept_as = self.kept_as(drawn);
        let piece = |i, region, clip: Option<Rectangle<i32, Physical>>, shows| Piece {
            blur: GlassBlur {
                id: glass_id(&self.key, kept_as, i),
                region,
                radius,
                saturation: self.saturation,
                multiply,
                epoch: frame.backdrops().blur_epoch(),
            },
            clip: clip
                .and_then(|c| rect_from_smithay(c).ok())
                .map(|c| c.to_f64()),
            shows,
        };
        // The pieces on the output blur; one off it draws nothing (its tint is clipped too).
        let region = match (self.around(drawn), &self.region) {
            // All that is beside them is under the client.
            (Some(parts), _) => Some(GlassRegion::new(parts)?.beside(self.whole())),
            (None, Some(region)) => Some(Self::left_of(region, drawn)?),
            (None, None) => None,
        };
        let pieces: Rc<[Piece]> = match (region, drawn) {
            (region, GlassDrawn::Masked(mask)) => {
                let lies = region.as_ref().map_or(bounds, GlassRegion::bounds);
                [piece(0, mask.of(lies)?, None, None)].into()
            }
            (Some(region), _) => {
                let under = drawn.mapped().map(|under| &under.map);
                region
                    .boxes_on(&area.rect, under, reach, output)
                    .into_iter()
                    .enumerate()
                    .map(|(i, b)| piece(i, b.bounds, None, Some(b.shows)))
                    .collect()
            }
            (None, _) => clips
                .iter()
                .map(|clip| (clip.unwrap_or(bounds), *clip))
                .filter(|(region, _)| region.overlaps(output))
                .enumerate()
                .map(|(i, (region, clip))| piece(i, region, clip, None))
                .collect(),
        };
        let reads: Vec<_> = pieces
            .iter()
            .filter_map(|piece| read_region(piece.blur.region, reach, output))
            .collect();
        let read_area = reads.iter().copied().map(pieces::area).sum();
        let geometry = reads.into_iter().reduce(|a, b| a.merge(b))?;
        let look = commit_of(&&*pieces);
        // The table too: on another one the same glass blurs anew, which Smithay then asks of
        // it (and draws what lies under the opaque elements above it first).
        let commit = commit_of(&(&area, &place, look, geometry, frame.backdrops()));
        Some(GlassElement {
            id: id(),
            commit,
            base: commit,
            geometry,
            area,
            drawn: drawn.clone(),
            place,
            clips: clips.into(),
            look,
            pieces,
            read_area,
            rights: GlassRights::Blurs,
            mask_drawn: false,
            lie: Rc::new(self.clone()),
        })
    }

    /// Its whole box where it lies, out to whole px; `None` if it covers nothing.
    pub(crate) fn whole(&self) -> Option<Rectangle<i32, Physical>> {
        self.placed(&GlassDrawn::Lying).map(|placed| placed.bounds)
    }

    /// Where it is drawn in a frame that draws it as `drawn` (through its mask: where it lies in
    /// the mask); `None` if it covers nothing.
    fn placed(&self, drawn: &GlassDrawn) -> Option<Placed> {
        let item = self.item_map.homography();
        let mapped = drawn.mapped();
        let map = mapped.map_or(item, |under| item.then(&under.map));
        let whole = mapped.is_some() || !self.item_map.is_identity();
        let place = ShapePlace { map, clip: None };
        // Its box in whole px (a fractional edge is covered within it), or, moved by its map,
        // what the moved shape may cover (as its tint's element covers it).
        let bounds = if !whole {
            self.area
                .rect
                .round_out()
                .ok()
                .map(crate::geom_bridge::rect_to_smithay)
        } else {
            (SdfShape::Fill {
                area: self.area,
                color: smithay::backend::renderer::Color32F::TRANSPARENT,
            })
            .reach_on(&place)
        };
        let bounds = bounds.filter(|b| !b.is_empty())?;
        Some(Placed {
            whole,
            place,
            bounds,
        })
    }
}

/// Where a glass is drawn in a frame ([`GlassLie::placed`]): whether it is drawn whole (moved by
/// a map: not cut), its shape's place on the output (its item's map, then fx's if it is mapped),
/// and what it may cover (whole px).
struct Placed {
    whole: bool,
    place: ShapePlace,
    bounds: Rectangle<i32, Physical>,
}

/// Which of a glass's blurs a piece keeps: the renderer's cache keeps each under an id of its
/// own ([`glass_id`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum GlassPiece {
    /// The glass where it rests, or drawn through its mask (one whole piece then).
    Rest,
    /// The glass made under fx's map (a decoration's is one whole piece then): apart from the
    /// pieces of the glass where it rests, so that a blur it makes while fx draws its window
    /// mapped (faded, moving) never takes the place of the blur its resting glass kept, nor
    /// marks that one stale (judgment-log 136, J-10264).
    Mapped,
    /// A closed window's ghost's glass (one whole piece likewise), the ghost named by its image's
    /// key: apart from its window's (which may show again while the ghost lasts: judgment-log
    /// 139.5) and from another ghost's of the same window (judgment-log 145).
    Ghost(SnapshotKey),
}

/// A stable value of the `n`th piece of `key`'s glass kept as `piece` (the renderer's cache
/// keeps its blur under it, for as long as the process runs).
fn glass_id(key: &GlassKey, piece: GlassPiece, n: usize) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (key, piece, n).hash(&mut h);
    h.finish()
}

/// Appends the pieces of `item`, a backdrop of `scene`, back to front: its glass if the
/// output's glasses blur (the frame admits it later: [`super::admit_frame`]), then its tint on
/// each piece. The glass is made as the frame draws the window's ([`super::AeroFrame::drawn`]):
/// while fx draws the window mapped (judgment-log 136), where fx draws it, its item's map then
/// fx's (as its tints are drawn under the effect), one whole piece as its tints are then (turned
/// or tilted, around the client that it leaves out: [`GlassLie::around`]), at the window's
/// alpha (its color's multiply times it); none for a map that folds it or at an alpha of
/// 0. It is made from where it lies ([`GlassLie::glass`]), which it keeps.
pub(super) fn item_pieces<T>(
    scene: &UiScene,
    item: &Item,
    backdrop: &Backdrop,
    place: &UiPlace,
    draw: &mut dyn UiDraw<T>,
    ids: &mut UiElementIds,
    out: &mut Vec<UiPiece<T>>,
) {
    let s = place.scale.as_f64();
    let backdrop_key = UiElementKey {
        window: place.window,
        node: item.node,
        part: Part::Backdrop,
        piece: 0,
    };
    let item_map = place.map(&item.transform());
    // The client lies where the window does: a node with a map of its own is not cut around it.
    let hole = (backdrop.under_client == Some(false) && item_map.is_identity())
        .then(|| pieces::hole_for(scene, place, draw));
    let lie = GlassLie {
        key: GlassKey::Backdrop(backdrop_key),
        area: RoundedArea {
            rect: place.rect(item.frame),
            radii: Radii([f64::from(item.corner_radius) * s; 4]),
        },
        item_map,
        radius: f64::from(backdrop.blur_radius.clamp(0.0, MAX_RADIUS)) * s,
        saturation: backdrop.saturation.unwrap_or(1.0),
        multiply: draw.texture_tint(item.opacity, item.tint),
        ghost: None,
        region: None,
        hole,
    };
    let drawn = (draw.aero()).map_or(GlassDrawn::Lying, |frame| frame.drawn(place.window).clone());
    let Some(Placed { whole, bounds, .. }) = lie.placed(&drawn) else {
        return;
    };
    let key = |piece: u16| UiElementKey {
        piece,
        ..backdrop_key
    };
    let tint = draw.shape_color(backdrop.tint, item.opacity, item.tint);
    let frame = draw.aero();
    let clips: Vec<Option<Rectangle<i32, Physical>>> = if let Some(around) = lie.around(&drawn) {
        around.into_iter().map(Some).collect()
    } else if whole {
        vec![None]
    } else {
        let covered = frame
            .as_ref()
            .map_or(&[][..], |frame| frame.cover(place.window).rects());
        pieces::pieces_around(bounds, lie.hole.as_ref(), covered)
            .into_iter()
            .map(Some)
            .collect()
    };
    if clips.is_empty() {
        return;
    }
    if let Some(frame) = frame
        && let Some(glass) = lie.glass(&drawn, &clips, frame, || ids.id(key(0)))
    {
        out.push(UiPiece::Glass(Box::new(glass)));
    }
    if tint.components() == [0.0; 4] {
        return;
    }
    // The tints keep their item's map: under an effect the scene maps them with the window.
    let cuts: Vec<Option<Cut>> = if clips == [None] {
        vec![None]
    } else {
        let parts = clips.iter().flatten();
        let parts = parts.filter_map(|clip| Some(rect_from_smithay(*clip).ok()?.to_f64()));
        Cut::each(parts.collect::<Vec<_>>()).map(Some).collect()
    };
    for (i, cut) in cuts.into_iter().enumerate() {
        let piece = u16::try_from(i + 1).expect("at most MAX_PIECES pieces");
        let id = ids.id(key(piece));
        out.push(filled(id, lie.area, lie.item_map, cut, tint));
    }
}

#[cfg(test)]
mod tests;
