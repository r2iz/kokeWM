// SPDX-License-Identifier: GPL-3.0-or-later
//! A backdrop's glass and tint (m6-plan 4.3a's "ガラスと中身" and "ぼかしの読み", 4.11, 4.12):
//! the glass as a framebuffer effect over what its pieces read, which blurs its pieces at one
//! point when Smithay asks it to capture, and draws each piece's blur within the box; past the
//! output's blur area it draws the blurs its output kept of it instead (judgment-log 134).
//! While fx draws its window mapped (scaled and moved, at its alpha) it is made where fx draws
//! it, at that alpha, and blurs anew in each frame its map or alpha changes, its place and
//! filter being in its commit (judgment-log 136). A frame makes it from where it lies
//! ([`GlassLie`]), which a closing window's ghost keeps of its decoration's glasses to make
//! them anew under its own map (judgment-log 139).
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

use super::pieces::{self, reach, read_region};
use super::region::{GlassRegion, MAX_BOXES, MAX_HOLES, Shown, boxes, cut, largest};
use super::{AeroFrame, FillElement, GlassMap, LyingImage};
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
    /// The rectangles of a client's region it is drawn on; `None`: not a client's.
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
    /// Its map on the output (`place` is its homography): its item's, then fx's if it was
    /// made `under` fx's map.
    map: Affine2<OutputPhysical>,
    /// The map of fx's its window is drawn under that it was made for (judgment-log 136): it
    /// is drawn under that map alone; `None`: where it lies alone.
    under: Option<Affine2<OutputPhysical>>,
    place: ShapePlace,
    /// Shared by the elements made of one piece.
    pieces: Rc<[Piece]>,
    /// What its pieces read, px: the blur area it takes (m6-plan 4.11).
    read_area: u64,
    /// What its pieces blur, as one value ([`GlassElement::look`]).
    look: CommitCounter,
    rights: GlassRights,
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

    /// The map of fx's it was made for, if it was made mapped with its window (judgment-log
    /// 136): drawn under that map alone, else where it lies alone (J-10227).
    pub(crate) fn made_under(&self) -> Option<&Affine2<OutputPhysical>> {
        self.under.as_ref()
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
        self.lie.region.is_some()
    }

    /// Where it hides what lies behind it while its window rests, under a blur of it (absolute
    /// physical px, out to whole ones): its pieces, or the whole box of one made under fx's map,
    /// which is not cut. Nowhere while its own item is translucent, as one that fades in.
    pub(crate) fn hides(&self) -> Vec<Rectangle<i32, Physical>> {
        match self.under {
            _ if self.lie.multiply[3] < 1.0 => Vec::new(),
            None => self.regions().collect(),
            Some(_) => self.whole().into_iter().collect(),
        }
    }

    /// Its whole box where it lies (absolute physical px, out to whole ones), wherever its
    /// pieces are cut and whatever part of it is on the output; `None` if it covers nothing.
    pub(crate) fn whole(&self) -> Option<Rectangle<i32, Physical>> {
        self.lie.placed(None).map(|p| p.bounds)
    }

    /// The rectangles of a client's region it draws on, absolute physical px; none for a
    /// decoration's.
    pub(crate) fn shown(&self) -> impl Iterator<Item = Rectangle<i32, Physical>> + '_ {
        let shows = self.pieces.iter().filter_map(|p| p.shows.as_ref());
        shows.flat_map(|s| s.rects().iter().copied())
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

    /// The glass ids a client's glass made under fx's map has where it rests: the blurs the
    /// output kept of it there are drawn again once its window rests. None for another glass.
    pub(crate) fn resting_ids(&self) -> impl Iterator<Item = u64> + '_ {
        let made_mapped = self.is_clients() && self.under.is_some();
        (0..MAX_BOXES)
            .filter(move |_| made_mapped)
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
    /// its pieces do). A client's glass covers its region but `holes`.
    pub(crate) fn coverage<T>(&self, holes: &[Rectangle<i32, Physical>]) -> Vec<UiPiece<T>> {
        let white = Color32F::new(1.0, 1.0, 1.0, 1.0);
        self.covered(holes)
            .into_iter()
            .map(|clip| filled(self.area, self.map, clip, white))
            .collect()
    }

    /// Its [`Self::coverage`] in the colors of `layer` (its window's bent layer where the
    /// window rests) in place of white, over opaque black: the mask a user's shader draws as it
    /// draws the layer. The shader finds the layer's own colors in it, so that one that keeps
    /// or clears the window by them decides the same for the blur.
    pub(crate) fn coverage_showing<T: Clone>(
        &self,
        holes: &[Rectangle<i32, Physical>],
        layer: &LyingImage<T>,
    ) -> Vec<UiPiece<T>> {
        showing(self.area, self.map, self.covered(holes), layer)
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
                let left = cut(region.rects().to_vec(), holes);
                left.into_iter().map(Some).collect()
            }
            None => self
                .pieces
                .iter()
                .flat_map(|piece| match piece.clip {
                    None => vec![None],
                    Some(_) => pieces::pieces(piece.blur.region, holes)
                        .into_iter()
                        .map(Some)
                        .collect(),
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

/// The parts `clips` (`None`: all) of `area` under `map` filled with `color`.
fn filled<T>(
    area: RoundedArea,
    map: Affine2<OutputPhysical>,
    clip: Option<Rect<f64, OutputPhysical>>,
    color: Color32F,
) -> UiPiece<T> {
    UiPiece::Shape {
        id: Id::new(),
        shape: SdfShape::Fill { area, color },
        map,
        clip: clip.map(Box::new),
        opaque: false,
    }
}

/// The parts `clips` (`None`: all) of `area` under `map`, each showing `image` over opaque
/// black, front to back.
fn showing<T: Clone>(
    area: RoundedArea,
    map: Affine2<OutputPhysical>,
    clips: Vec<Option<Rect<f64, OutputPhysical>>>,
    image: &LyingImage<T>,
) -> Vec<UiPiece<T>> {
    let black = Color32F::new(0.0, 0.0, 0.0, 1.0);
    clips
        .into_iter()
        .flat_map(|clip| {
            let place = ShapePlace {
                map: map.homography(),
                clip,
            };
            let shown = FillElement::showing(area, place, image.clone());
            let shown = shown.map(|fill| UiPiece::Fill(Box::new(fill)));
            (shown.into_iter()).chain([filled(area, map, clip, black)])
        })
        .collect()
}

/// A backdrop's glass where it lies, before a frame makes it (judgment-log 139): its glass's
/// key, its shape where its item lies and its item's map on the output, its blur's radius (the
/// output's physical px) and saturation, and its color's multiply before any alpha of fx's. A
/// frame makes its glass of it ([`GlassLie::glass`]): where it lies, or under fx's map
/// (judgment-log 136); a closing window's ghost keeps the lies of its decoration's glasses,
/// moved into its image ([`GlassLie::moved`]), and the outputs' frames make them under the
/// ghost's map (`elements::ghost::GhostGlass`).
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
    /// The piece its blur is kept as when it is made under fx's map ([`GlassPiece::Mapped`],
    /// or a ghost's own: [`GlassLie::for_ghost`]).
    mapped_piece: GlassPiece,
    /// Where in its shape a client's region lets it draw; `None`: a decoration's.
    region: Option<GlassRegion>,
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
            mapped_piece: GlassPiece::Mapped,
            region: Some(glass.region),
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
        Some(Self {
            region,
            area: RoundedArea { rect, ..self.area },
            item_map: Affine2::translation(-x, -y)
                .then(&self.item_map)
                .then(&Affine2::translation(x, y)),
            ..self.clone()
        })
    }

    /// Its whole shape where it lies, showing `image` over opaque black
    /// ([`GlassElement::coverage_showing`]); a client's on its region.
    pub(crate) fn coverage_showing<T: Clone>(&self, image: &LyingImage<T>) -> Vec<UiPiece<T>> {
        let clips = match &self.region {
            None => vec![None],
            Some(region) => (region.rects().iter())
                .filter_map(|r| Some(Some(rect_from_smithay(*r).ok()?.to_f64())))
                .collect(),
        };
        showing(self.area, self.item_map, clips, image)
    }

    /// The same glass as the ghost whose image is `ghost` holds it (judgment-log 139.5, 145):
    /// made under fx's map, its blur is kept under a piece of that ghost's own, apart from the
    /// one its window's glass keeps while fx draws the window mapped ([`GlassPiece::Mapped`]),
    /// as the window may show again, mapped, while its ghost lasts, and from another ghost's of
    /// the same window (closed again while the first one lasts).
    pub(crate) fn for_ghost(self, ghost: SnapshotKey) -> Self {
        Self {
            mapped_piece: GlassPiece::Ghost(ghost),
            ..self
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

    /// Its glass in `frame` (an output's: whether its glasses blur, the output, its backdrops
    /// table), where it lies or `under` fx's map (judgment-log 136: its item's map then fx's,
    /// one whole piece, its multiply times fx's alpha), on each of `clips` (its pieces; `None`:
    /// its whole box; a client's draws on its region instead) that lies on the output, its
    /// element's id `id`'s: none if the output's
    /// glasses do not blur, it has no radius, it is drawn at an alpha of 0 or folded to nothing
    /// by the map, or it reads nothing on the output. The frame admits it later
    /// ([`super::admit_frame`]).
    pub(crate) fn glass(
        &self,
        under: Option<GlassMap>,
        clips: &[Option<Rectangle<i32, Physical>>],
        frame: &AeroFrame,
        id: impl FnOnce() -> Id,
    ) -> Option<GlassElement> {
        let Placed {
            map,
            shape_place,
            bounds,
            ..
        } = self.placed(under)?;
        let area = self.area;
        let radius = self.blurs_by();
        // Mapped, the glass is drawn at the window's alpha, as its tints are (J-10232): at 0
        // none.
        let alpha = under.map_or(1.0, |u| u.alpha);
        let multiply = self.multiply.map(|channel| channel * alpha);
        // fx's map that folds the box to nothing (a frame it draws 0 wide) leaves nothing to
        // blur.
        let shown = under.is_none() || map.inverse().is_some();
        if !(frame.blurs() && radius > 0.0 && multiply[3] > 0.0 && shown) {
            return None;
        }
        let reach = reach(radius);
        let output = frame.output();
        let kept_as = if under.is_some() {
            self.mapped_piece
        } else {
            GlassPiece::Rest
        };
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
        let pieces: Rc<[Piece]> = match &self.region {
            Some(region) => {
                let on_output = region.on_output(&area.rect, under.map(|u| u.map).as_ref(), output);
                boxes(on_output, reach, output)
                    .into_iter()
                    .enumerate()
                    .map(|(i, b)| piece(i, b.bounds, None, Some(b.shows)))
                    .collect()
            }
            None => clips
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
        if reads.is_empty() {
            return None;
        }
        let geometry = reads
            .into_iter()
            .reduce(|a, b| a.merge(b))
            .expect("a read region");
        let look = commit_of(&&*pieces);
        // The table too: on another one the same glass blurs anew, which Smithay then asks of
        // it (and draws what lies under the opaque elements above it first).
        let commit = commit_of(&(&area, &shape_place, look, geometry, frame.backdrops()));
        Some(GlassElement {
            id: id(),
            commit,
            base: commit,
            geometry,
            area,
            map,
            under: under.map(|u| u.map),
            place: shape_place,
            look,
            pieces,
            read_area,
            rights: GlassRights::Blurs,
            lie: Rc::new(self.clone()),
        })
    }

    /// Where it is drawn in a frame, where it lies or `under` fx's map; `None` if it covers
    /// nothing.
    fn placed(&self, under: Option<GlassMap>) -> Option<Placed> {
        let map = match under {
            Some(under) => self.item_map.then(&under.map),
            None => self.item_map,
        };
        let whole = under.is_some() || !self.item_map.is_identity();
        let shape_place = if map.is_identity() {
            ShapePlace::identity()
        } else {
            ShapePlace::affine(&map)
        };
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
            .reach_on(&shape_place)
        };
        let bounds = bounds.filter(|b| !b.is_empty())?;
        Some(Placed {
            map,
            whole,
            shape_place,
            bounds,
        })
    }
}

/// Where a glass is drawn in a frame ([`GlassLie::placed`]): its map on the output (its
/// item's, then fx's if it is made under fx's map), whether it is drawn whole (moved by a
/// map: not cut), its shape's place, and what it may cover (whole px).
struct Placed {
    map: Affine2<OutputPhysical>,
    whole: bool,
    shape_place: ShapePlace,
    bounds: Rectangle<i32, Physical>,
}

/// Which of a glass's blurs a piece keeps: the renderer's cache keeps each under an id of its
/// own ([`glass_id`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum GlassPiece {
    /// The glass where it rests.
    Rest,
    /// The glass made under fx's map (a decoration's is one whole piece then): apart from the
    /// pieces of the glass where it rests, so that a blur it makes while fx draws its window
    /// mapped (faded, moving) never takes the place of the blur its resting glass kept, nor
    /// marks that one stale (judgment-log 136, J-10264).
    Mapped,
    /// A closed window's ghost's glass (one whole piece likewise), the ghost named by its image's
    /// key: apart from its window's (which may show again, mapped, while the ghost lasts:
    /// judgment-log 139.5) and from another ghost's of the same window (judgment-log 145).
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
/// each piece. While fx draws the window mapped ([`super::AeroFrame::glass_map`]; judgment-log
/// 136) the glass is made where fx draws it, its item's map then fx's (as its tints are drawn
/// under the effect), one whole piece as its tints are then, at the window's alpha (its
/// color's multiply times it); none for a map that folds it or at an alpha of 0. The glass is
/// made from where it lies ([`GlassLie::glass`]), which it keeps.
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
    let lie = GlassLie {
        key: GlassKey::Backdrop(backdrop_key),
        area: RoundedArea {
            rect: place.rect(item.frame),
            radii: Radii([f64::from(item.corner_radius) * s; 4]),
        },
        item_map: place.map(&item.transform()),
        radius: f64::from(backdrop.blur_radius.clamp(0.0, MAX_RADIUS)) * s,
        saturation: backdrop.saturation.unwrap_or(1.0),
        multiply: draw.texture_tint(item.opacity, item.tint),
        mapped_piece: GlassPiece::Mapped,
        region: None,
    };
    let under = draw.aero().and_then(|f| f.glass_map(place.window));
    let Some(Placed { whole, bounds, .. }) = lie.placed(under) else {
        return;
    };
    let key = |piece: u16| UiElementKey {
        piece,
        ..backdrop_key
    };
    let tint = draw.shape_color(backdrop.tint, item.opacity, item.tint);
    let explicit_hole = (backdrop.under_client == Some(false) && !whole)
        .then(|| pieces::hole_for(scene, place, draw));
    let frame = draw.aero();
    let clips: Vec<Option<Rectangle<i32, Physical>>> = if whole {
        vec![None]
    } else {
        let covered = frame
            .as_ref()
            .map_or(&[][..], |frame| frame.cover(place.window).rects());
        pieces::pieces_around(bounds, explicit_hole.as_ref(), covered)
            .into_iter()
            .map(Some)
            .collect()
    };
    if clips.is_empty() {
        return;
    }
    if let Some(frame) = frame
        && let Some(glass) = lie.glass(under, &clips, frame, || ids.id(key(0)))
    {
        out.push(UiPiece::Glass(Box::new(glass)));
    }
    if tint.components() == [0.0; 4] {
        return;
    }
    // The tints keep their item's map: under an effect the scene maps them with the window.
    for (i, clip) in clips.iter().copied().enumerate() {
        let piece = u16::try_from(i + 1).expect("at most MAX_PIECES pieces");
        out.push(UiPiece::Shape {
            id: ids.id(key(piece)),
            shape: SdfShape::Fill {
                area: lie.area,
                color: tint,
            },
            map: lie.item_map,
            clip: clip
                .and_then(|c| rect_from_smithay(c).ok())
                .map(|c| Box::new(c.to_f64())),
            opaque: false,
        });
    }
}

#[cfg(test)]
mod tests;
