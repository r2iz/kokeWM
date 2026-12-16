// SPDX-License-Identifier: GPL-3.0-or-later
//! The cursors the policy declares (`DeclareCursor`, version 3; m6-plan 4.8, ADR-022
//! decision 14; the bonus, 12 の 21) and which of them shows where the pointer is.
//!
//! | Scope | Applies while the pointer is on | Rank |
//! |---|---|---|
//! | a node's hover (its slot and node) | that node of a decoration of that slot, or a node in it (the nodes from the topmost under the pointer to the root are hovered) | first; the node nearest the pointer first |
//! | windows (a window match) | a window that matches, its surfaces or its decoration | second |
//! | everywhere | anything | third |
//!
//! Among the cursors of one rank the first declared shows. A cursor declared again keeps
//! its place; one forgotten and declared again goes last. A declaration holds the pins of
//! its image in the policy's store (`app::policy::images`) for as long as it is declared:
//! its caller pins the image before it declares it (check, reserve, publish). At most
//! [`MAX_CURSORS`] ids are declared at once (policy-v2-proto-sketch 7): a new id past them is
//! refused (`INVALID`, a cap), an id declared already may be declared again. The ids, scopes
//! and forms are the contract's (`koke_policy::contract`, checked by `koke_policy::cursor`);
//! a declaration's look is [`super::look`]'s, and its pictures are made as the outputs first
//! draw it ([`DeclaredCursors::picture`]). A live cursor's (version 5) plays with it
//! ([`super::live`]: [`DeclaredCursors::live_cursors`]), its state going with its declaration
//! (one declared again unchanged keeps it), and so do its pictures ([`super::pictures`]: its
//! scene at each frame's time, rasterized off the loop: [`DeclaredCursors::live_picture`]). The
//! pictures kept are counted in the census (`cursor.policy_pictures`).

use koke_geom::Scale120;
use koke_policy::contract::ui::UiNodeId;
use koke_policy::contract::{CursorDecl, CursorLook, Point, UiSlotId, WindowRole};
pub(crate) use koke_policy::contract::{CursorForm, CursorId, CursorScope, UiNodeRef};
use koke_resource::census::{Census, Tracked};
use koke_time::MonoTime;

use super::live::{LiveButtons, LiveCursor};
use super::look::{Look, NoLook, Picture, TreeLook};
use super::pictures::{LivePictures, RasterCounts, Shown};
use super::raster::RasterRunner;
use crate::app::census_keys::CURSOR_POLICY_PICTURES;
use crate::app::policy::images::{ImageKey, ImagePins, ImageStore, UnknownImage};

/// The most cursors the policy declares at once (policy-v2-proto-sketch 7: 64 ids).
pub(crate) const MAX_CURSORS: usize = 64;

/// Why kokeWM refused a cursor's declaration.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum CursorRefused {
    /// It names an image the policy's store does not hold (`UNKNOWN_IMAGE`).
    #[error(transparent)]
    UnknownImage(#[from] UnknownImage),
    /// A new id past [`MAX_CURSORS`] (`INVALID`: past a cap).
    #[error("past the {MAX_CURSORS} cursors")]
    TooMany,
}

/// A cursor the policy declared.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CursorDeclaration {
    /// Its id.
    pub(crate) id: CursorId,
    /// What it looks like (an image of the policy's store, or a tree: [`super::look`]).
    pub(crate) look: Look,
    /// The point of the look on the pointer, in the look's logical px from its top-left
    /// corner (a decoration's from the plain cursor's hotspot, which is the pointer).
    pub(crate) hotspot: Point,
    /// Where it applies.
    pub(crate) scope: CursorScope,
    /// How it shows.
    pub(crate) form: CursorForm,
    /// The factor on the look's (SDR) colors on an HDR output, 1.0 as declared (the
    /// contract's 0 is 1.0).
    pub(crate) brightness: f64,
    /// A live cursor's buttons (version 5): its tree plays against the pointer and the
    /// presses of these; `None`: it is drawn at rest.
    pub(crate) live: Option<LiveButtons>,
}

impl CursorDeclaration {
    /// The cursor of `id` that the contract's `decl` declares, checked by koke-policy
    /// (`koke_policy::cursor`: its numbers finite and clamped, its keys 32 bytes): a tree is
    /// laid out now (an error if koke-ui refuses it, or if it replaces the plain cursor and
    /// its raster draws nothing of it: [`NoLook::DrawsNothing`]; a live one's at rest and
    /// pressed, either drawing something being enough).
    pub(crate) fn of(id: CursorId, decl: &CursorDecl) -> Result<Self, NoLook> {
        let look = match &decl.look {
            CursorLook::Image(key) => {
                Look::Image(ImageKey::from_wire(key).ok_or(NoLook::Key(key.len()))?)
            }
            CursorLook::Tree(root) => {
                let tree = if decl.live.is_some() {
                    TreeLook::live(root)?
                } else {
                    TreeLook::new(root)?
                };
                if decl.form == CursorForm::Replace && !tree.draws() {
                    return Err(NoLook::DrawsNothing);
                }
                Look::Tree(std::rc::Rc::new(tree))
            }
        };
        Ok(Self {
            id,
            look,
            hotspot: decl.hotspot,
            scope: decl.scope.clone(),
            form: decl.form,
            brightness: if decl.brightness == 0.0 {
                1.0
            } else {
                decl.brightness
            },
            live: decl.live.map(|live| LiveButtons::of(live.buttons)),
        })
    }
}

/// What the pointer is on, as the scopes read it.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct PointerOn<'a> {
    /// The policy's decoration the pointer is on: its slot, and the nodes hovered from the
    /// topmost under the pointer to the root (none over the client area).
    pub(crate) nodes: Option<(UiSlotId, &'a [UiNodeId])>,
    /// The window the pointer is on (its surfaces or its decoration): its app id and role.
    pub(crate) window: Option<(&'a str, WindowRole)>,
}

/// The cursors the policy declared, in their order, each with the pins of its images and
/// the pictures drawn of it (made when an output first draws it: [`Self::picture`]; a live
/// cursor's at each frame: [`Self::live_picture`]).
#[derive(Debug)]
pub(crate) struct DeclaredCursors {
    cursors: Vec<Declared>,
    census: Census,
    /// Where the live cursors' pictures are rasterized.
    runner: Box<dyn RasterRunner>,
    counts: RasterCounts,
}

impl Default for DeclaredCursors {
    fn default() -> Self {
        Self::new(&Census::default())
    }
}

#[derive(Debug)]
struct Declared {
    cursor: CursorDeclaration,
    _pins: ImagePins,
    /// An image's one picture (at its own scale), or a tree's at each scale drawn.
    pictures: Vec<(Option<Scale120>, Picture, Tracked)>,
    /// A live cursor's tree as it plays, and its pictures.
    live: Option<(LiveCursor, LivePictures)>,
}

/// A live cursor's picture for a frame, and whether its tree moves then.
#[derive(Clone, Debug)]
pub(crate) struct LiveFrame {
    pub(crate) shown: Shown,
    pub(crate) moves: bool,
}

impl DeclaredCursors {
    /// No cursor, the pictures to be counted in `census`, the live ones rasterized by the
    /// session's runner (`super::raster::runner`).
    pub(crate) fn new(census: &Census) -> Self {
        Self {
            cursors: Vec::new(),
            census: census.clone(),
            runner: super::raster::runner(),
            counts: RasterCounts::default(),
        }
    }

    /// Whether a cursor of `id` may be declared: one is declared already, or fewer than
    /// [`MAX_CURSORS`] are.
    pub(crate) fn admits(&self, id: CursorId) -> bool {
        self.cursors.len() < MAX_CURSORS || self.cursors.iter().any(|d| d.cursor.id == id)
    }

    /// Declares `cursor`, `pins` the pins of its images (in the place of the cursor of its
    /// id, if there is one, else after the others); whether the cursors changed. Refused
    /// ([`CursorRefused::TooMany`]) when it does not [admit](Self::admits) its id.
    pub(crate) fn declare(
        &mut self,
        cursor: CursorDeclaration,
        pins: ImagePins,
    ) -> Result<bool, CursorRefused> {
        if !self.admits(cursor.id) {
            return Err(CursorRefused::TooMany);
        }
        let live = match (&cursor.look, cursor.live) {
            (Look::Tree(tree), Some(buttons)) => tree.live_scenes().map(|scenes| {
                (
                    LiveCursor::new(scenes.clone(), buttons),
                    LivePictures::new(cursor.id, tree.size(), &self.census),
                )
            }),
            _ => None,
        };
        let declared = Declared {
            cursor,
            _pins: pins,
            pictures: Vec::new(),
            live,
        };
        Ok(
            match self
                .cursors
                .iter_mut()
                .find(|d| d.cursor.id == declared.cursor.id)
            {
                Some(same) if same.cursor == declared.cursor => false,
                Some(slot) => {
                    let old = std::mem::replace(slot, declared);
                    old.cancel(self.runner.as_mut());
                    true
                }
                None => {
                    self.cursors.push(declared);
                    true
                }
            },
        )
    }

    /// Forgets the trees' pictures at the scales not in `scales` (those the outputs draw
    /// at): a tree keeps one picture for each scale an output draws it at, however many (a
    /// live one its recent ones: [`LivePictures::retain_scales`]).
    pub(crate) fn retain_scales(&mut self, scales: &[Scale120]) {
        for declared in &mut self.cursors {
            declared
                .pictures
                .retain(|(at, ..)| at.is_none_or(|at| scales.contains(&at)));
            if let Some((_, pictures)) = &mut declared.live {
                pictures.retain_scales(scales, self.runner.as_mut());
            }
        }
    }

    /// Forgets the cursor of `id`; whether there was one.
    pub(crate) fn forget(&mut self, id: CursorId) -> bool {
        let Some(at) = self.cursors.iter().position(|d| d.cursor.id == id) else {
            return false;
        };
        self.cursors.remove(at).cancel(self.runner.as_mut());
        true
    }

    /// Forgets every cursor; whether there was one.
    #[cfg(test)]
    pub(crate) fn clear(&mut self) -> bool {
        let gone = std::mem::take(&mut self.cursors);
        for declared in &gone {
            declared.cancel(self.runner.as_mut());
        }
        !gone.is_empty()
    }

    /// Whether the policy declared no cursor.
    pub(crate) fn is_empty(&self) -> bool {
        self.cursors.is_empty()
    }

    /// Whether it declared a live cursor.
    pub(crate) fn has_live(&self) -> bool {
        self.cursors.iter().any(|d| d.live.is_some())
    }

    /// The live cursors, each with its id.
    pub(crate) fn live_cursors(&mut self) -> impl Iterator<Item = (CursorId, &mut LiveCursor)> {
        self.cursors
            .iter_mut()
            .filter_map(|d| Some((d.cursor.id, &mut d.live.as_mut()?.0)))
    }

    /// The live cursors that do not show keep their newest picture of each scale alone, and
    /// ask for none ([`LivePictures::hidden`]).
    pub(crate) fn follow_hidden(&mut self) {
        for declared in &mut self.cursors {
            if let Some((live, pictures)) = &mut declared.live
                && !live.shows()
            {
                pictures.hidden(self.runner.as_mut());
            }
        }
    }

    /// The size of the live cursor `id`'s tree (its pictures' logical size); `None`: not a
    /// live cursor.
    pub(crate) fn live_size(&self, id: CursorId) -> Option<(u32, u32)> {
        let declared = self.cursors.iter().find(|d| d.cursor.id == id)?;
        match &declared.cursor.look {
            Look::Tree(tree) if declared.live.is_some() => Some(tree.size()),
            _ => None,
        }
    }

    /// The picture of the live cursor `id` at `scale` for a frame of target time `t`, while it
    /// shows: its scene then ([`LiveCursor::drawn`], evaluated without changing it), as
    /// [`LivePictures::want`] has it, the rasters finished taken in first; and whether its tree
    /// moves at `t`. `None`: no live cursor of `id` shows.
    pub(crate) fn live_picture<T>(
        &mut self,
        id: CursorId,
        scale: Scale120,
        t: MonoTime,
        images: &ImageStore<T>,
    ) -> Option<LiveFrame> {
        self.take_rasters();
        let Self {
            cursors,
            runner,
            counts,
            ..
        } = self;
        let (live, pictures) = cursors
            .iter_mut()
            .find(|d| d.cursor.id == id)?
            .live
            .as_mut()?;
        let (revision, animated) = live.drawn(t)?;
        let moved;
        let items = match &animated {
            Some(animated) => {
                moved = revision.scene_with(animated);
                moved.items()
            }
            None => revision.scene().items(),
        };
        let shown = pictures.want(scale, items, images, runner.as_mut(), counts);
        Some(LiveFrame {
            shown,
            moves: live.moves(t),
        })
    }

    /// The rasters finished since the last poll, each taken in by its cursor's pictures.
    fn take_rasters(&mut self) {
        for done in self.runner.poll() {
            let pictures = self
                .cursors
                .iter_mut()
                .filter(|d| d.cursor.id == done.key.cursor)
                .find_map(|d| d.live.as_mut().map(|(_, p)| p));
            match pictures {
                Some(pictures) => pictures.take(done, &mut self.counts),
                None => self
                    .counts
                    .rastered(done.out.took, done.out.raster.walked()),
            }
        }
    }

    /// What the live cursors' rasters did.
    pub(crate) fn raster_counts(&self) -> RasterCounts {
        self.counts
    }

    /// The test's held raster runner.
    #[cfg(test)]
    pub(crate) fn held_rasters(&mut self) -> &mut super::raster::HeldRaster {
        self.runner.held().expect("a test's runner is held")
    }

    /// The live cursors are rasterized on a worker's thread, as in a session (a measurement's
    /// runner); before any cursor is declared.
    #[cfg(test)]
    pub(crate) fn rasterize_on_a_worker(&mut self) {
        assert!(self.cursors.is_empty(), "before any cursor is declared");
        self.runner = Box::new(super::raster::WorkerRaster::default());
    }

    /// The ids declared, in their order.
    pub(crate) fn ids(&self) -> impl Iterator<Item = CursorId> + '_ {
        self.cursors.iter().map(|d| d.cursor.id)
    }

    /// Puts the cursors in the order of `ids` (the contract's set's; an id it does not name
    /// goes last), which decides among one rank; whether the order changed.
    pub(crate) fn reorder(&mut self, ids: &[CursorId]) -> bool {
        let place = |d: &Declared| ids.iter().position(|id| *id == d.cursor.id);
        let sorted = self
            .cursors
            .windows(2)
            .all(|w| place(&w[0]).unwrap_or(usize::MAX) <= place(&w[1]).unwrap_or(usize::MAX));
        if !sorted {
            self.cursors.sort_by_key(|d| place(d).unwrap_or(usize::MAX));
        }
        !sorted
    }

    /// The picture of the cursor of `id` on an output of `scale`, its images read from
    /// `images`: an image's pixels (once), a tree's raster at the scale (once a scale, kept
    /// until [`Self::retain_scales`] forgets the scale); `None` without that cursor or its
    /// image.
    pub(crate) fn picture<T>(
        &mut self,
        id: CursorId,
        scale: Scale120,
        images: &ImageStore<T>,
    ) -> Option<Picture> {
        let declared = self.cursors.iter_mut().find(|d| d.cursor.id == id)?;
        let at = match &declared.cursor.look {
            Look::Image(_) => None,
            Look::Tree(_) => Some(scale),
        };
        if let Some((_, picture, _)) = declared.pictures.iter().find(|(s, ..)| *s == at) {
            return Some(picture.clone());
        }
        let picture = match &declared.cursor.look {
            Look::Image(key) => Picture::of_image(images.image(key.as_bytes())?),
            Look::Tree(tree) => tree.raster(scale, images),
        };
        let counted = self
            .census
            .track_bytes(CURSOR_POLICY_PICTURES, picture.bytes());
        declared.pictures.push((at, picture.clone(), counted));
        Some(picture)
    }

    /// The cursor that shows with the pointer `on` what it is on: the table of
    /// [`self`](crate::app::cursor::declared).
    pub(crate) fn shown(&self, on: &PointerOn<'_>) -> Option<&CursorDeclaration> {
        let declared = || self.cursors.iter().map(|d| &d.cursor);
        let hovered = on.nodes.and_then(|(slot, path)| {
            path.iter().find_map(|node| {
                declared().find(|c| c.scope == CursorScope::Hover(UiNodeRef { slot, node: *node }))
            })
        });
        let window = || {
            let (app_id, role) = on.window?;
            declared().find(|c| match &c.scope {
                CursorScope::Windows(m) => {
                    (m.app_id.is_empty() || m.app_id == app_id)
                        && (m.roles.is_empty() || m.roles.contains(&role))
                }
                _ => false,
            })
        };
        hovered
            .or_else(window)
            .or_else(|| declared().find(|c| c.scope == CursorScope::Everywhere))
    }
}

impl Declared {
    /// Its pictures' requests go (it is forgotten or replaced).
    fn cancel(&self, runner: &mut dyn RasterRunner) {
        if let Some((_, pictures)) = &self.live {
            pictures.cancel(runner);
        }
    }
}

#[cfg(test)]
mod tests;
