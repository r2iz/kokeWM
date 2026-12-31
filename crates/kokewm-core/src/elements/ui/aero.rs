// SPDX-License-Identifier: GPL-3.0-or-later
//! Aero's elements of a decoration (m6-plan U8, 4.3a, 4.11, 4.12; ADR-031 decisions 38-40):
//! the backdrop's glass, the gradient and image fills, and the blends other than normal, in
//! the scene's order. They are made as pieces with the other pieces, where the app looks
//! textures up ([`super::scene_pieces`]), and become elements where the output's frame is made
//! ([`super::ui_elements`]); under an effect their tints, fills and blended pieces are drawn,
//! mapped with the window and faded, and a glass made mapped for that effect (any other glass
//! is left out: one drawn through its mask is an element of its own, [`BentGlassElement`]).
//!
//! | Item | Elements, back to front |
//! |---|---|
//! | a backdrop that blurs | its glass ([`GlassElement`], a framebuffer effect over what its pieces read), then its tint on each piece |
//! | a backdrop that blurs, of a window fx draws mapped (scaled, moved, turned or tilted, at its alpha: faded, in grid's crossfade, or opaque: `SceneWindow::glass_map`; judgment-log 136) | its glass made where fx draws it ([`GlassDrawn::Mapped`]: its item's map then fx's, one whole piece (turned or tilted, around the client it leaves out), its color's multiply times the window's alpha), drawn under that map, then its tint, whole, mapped likewise; none at an alpha of 0 |
//! | a backdrop that blurs, of a closed window's ghost (judgment-log 139) | its glass where it lay at the close ([`GlassLie`], moved into the ghost's image), made where the ghost is drawn: under the ghost's map, one whole piece, its color's multiply times the ghost's alpha, its radius at the output's scale (`elements::ghost::GhostGlass`), drawn right behind the ghost, whose image holds its tint; through its mask where the ghost is bent or drawn by a user's shader; asked after every window's glasses; none when the ghost's image fell back to its surfaces |
//! | a backdrop that blurs, of a window fx bends with its decoration | its glass on the mesh where its mask covers it ([`BentGlassElement`]), under the bent layer that holds its tint, for the px its part of the mesh may cover ([`MaskReach`]) |
//! | a backdrop that blurs, past the output's blur area | its glass, which draws only the blur the output kept of each piece (all of them, or none while a piece has none: a new or moved glass, another blur epoch or table; or once it has been stale for too long), never a new one, then its tint on each piece; a stale one blurs again in turn (judgment-log 134) |
//! | a backdrop that does not blur (a radius of 0, the output's blur fallen back, past the window's glasses) | its tint on each piece |
//! | a gradient or an image fill | the fill ([`FillElement`]) |
//! | the fill of a node whose backdrop says `under_client: false` (the root's) | the fill's elements, each on a piece of its box around the client area |
//! | any paint of a blend other than normal | its elements, each mixed by the blend ([`BlendedElement`]) |
//!
//! **Pieces** ([`pieces`]): a glass draws its box (rounded) except where the window's content
//! surely covers it ([`ClientCover`]: the opaque regions of its surfaces' elements this frame)
//! and, for `under_client: false`, its client area; what is left is cut into rectangles. A
//! glass moved by its transform, or made mapped with its window, draws its whole box (it is
//! not cut: whatever is not sure is drawn), and so do its tints. What was cut where it lies
//! and is drawn under an effect (a fill around the client, the tints of a glass not made
//! mapped) keeps its cuts there, which meet each other and the client ([`Cuts`]).
//!
//! **What a glass reads**: its element's geometry is its pieces' read regions (each piece
//! grown by the blur's reach), so that Smithay's damage tracker does what m6-plan 4.12 wants
//! of a blur's reads: damage below the glass anywhere it reads asks the glass to blur again
//! (and damages it), the opaque regions above it there are dropped so the elements below are
//! drawn before it reads them, a lower glass that blurs again damages what an upper one
//! reads (the tracker takes its effects from the bottom up), and an element below it there is
//! overlapped by an element on the primary plane, which keeps it off the overlay planes. Its
//! pieces are blurred at one point, in one batch, and kept while Smithay asks for no capture
//! (nothing below the geometry changed). A capture blurs every piece again: Smithay then
//! damages the whole geometry, so the damage the glass passes as `below` holds every piece's
//! reads (judgment-log J-4358).
//!
//! **A new backdrops table** (the output's scene replaced, its device rebuilt): the frame's
//! [`BackdropTable`] is in each glass's commit, so the first frame on it (at buffer age 0)
//! asks every glass to capture as a change below would, and what lies under the opaque
//! elements above it is drawn before it reads (CP-M6-R R3-1; J-4861's (b)). The glass's
//! check that its frame's backdrops hold its blurs stays as the last guard. Each glass's blurs
//! are kept under its frame's blur epoch too (`GlassBlur::epoch`, in the renderer's key): no
//! blur is drawn again across an invalidation of the render state but a new plane path's
//! (judgment-log 134, J-10098: no glass reads where a plane showed a client buffer).
//!
//! **Per frame** ([`AeroFrame`]): whether the output's glasses blur (its `BlurGuard`), what
//! each window's content surely covers and how its glasses are drawn ([`GlassDrawn`]; both told
//! before its pieces are made; judgment-log 136), what is left of its blur
//! area (4.11: twice the output's pixels, the frontmost windows' first: judgment-log 131), the
//! window's glasses (4.11: [`MAX_BACKDROP_NODES`]) and the output's kept blurs that are stale
//! ([`KeptView`]). The pieces are made front to back (the draw operations go to the front
//! first: `super::UiOps`); the glasses are admitted apart, in one pass over the frame's windows
//! ([`admit_frame`]): the frontmost window's, then the glasses made mapped whose look changed
//! since the output's latest frame (moving or fading: judgment-log 136, J-10265), then the
//! stale glasses whose wait is over, the oldest first, then the rest from the front (those the
//! scene draws before those it does not), each window's from its lowest node; the closed
//! windows' ghosts' glasses are asked as windows after every window (judgment-log 139). Those past the
//! window's glasses are left out (their tints stay), and those past the area stay and draw only
//! the blur the output kept of them (`GlassRights::KeptOnly`; told: [`PastArea`]); those made
//! mapped that blur are counted ([`AeroFrame::mapped_blurs`]; judgment-log 136). Such a glass
//! never blurs anew, so a frame blurs no more than its area, and a capture it is asked for (a
//! change below) makes its kept blur stale, which koke-render tells
//! (`Backdrops::stale_glasses`; judgment-log 134): the effects' `KeptGlasses` lets it blur
//! again in turn, its refresh generation in its commit asking the capture, and asks the output
//! to draw again while one can. A glass's rights are not in its commit: one that turns from one
//! to the other asks no capture, and one that blurs again without a capture draws its kept
//! blurs first (J-10042), or nothing in that frame while a piece has none (it is then stale,
//! and blurs anew in turn: J-10096).
//!
//! **The clients' glasses** (ADR-040): what a client asks to be blurred behind its surfaces is
//! a glass like a decoration's ([`GlassLie::of_client`]), drawn on the client's region alone,
//! made by `elements::client_glass` and admitted here with the decorations' from the same area:
//! those of the surfaces over the frontmost window (a panel's, a popup's) with that window's,
//! the others in their place.

mod bent;
mod blend;
mod cuts;
mod drawn;
mod fill;
mod frame;
mod glass;
mod over;
mod pieces;
mod region;

use koke_render::ops::BlendMode;
use koke_ui::{Blend, Fill, Item, NodeId, Paint, UiScene};
use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::utils::{CommitCounter, OpaqueRegions};
use smithay::utils::{Buffer, Physical, Rectangle, Scale, user_data::UserDataMap};

pub(crate) use self::bent::{BentGlassElement, MaskDraw};
pub(crate) use self::blend::BlendedElement;
pub(crate) use self::cuts::{Cut, Cuts};
pub(crate) use self::drawn::{BentPicture, GlassDrawn, GlassMap, MaskReach};
pub(crate) use self::fill::{FillElement, LyingImage};
pub(crate) use self::frame::{
    Admission, AeroFrame, BackdropTable, ClientBlur, ClientCover, GlassArea, GlassHolder,
    KeptReport, KeptView, MAX_CLIENT_GLASSES, MadeGlass, PastArea, Wait,
};
#[cfg(test)]
pub(crate) use self::glass::GlassRights;
pub(crate) use self::glass::{ClientGlass, GlassElement, GlassLie};
pub(crate) use self::pieces::mapped_client_hole;
#[cfg(test)]
pub(crate) use self::pieces::{area, reach, read_region};
pub(crate) use self::region::{GlassRegion, MAX_HOLES, cut, cut_all, largest};
use super::{UiDraw, UiElement, UiElementIds, UiPiece, UiPlace};
use smithay::backend::renderer::Renderer;

use crate::elements::effect::EffectRenderer;

/// The most glasses one window's decoration blurs (koke-ui's `limits::MAX_BACKDROP_NODES`,
/// which the declarations are refused past): any after them draw their tint alone.
pub(crate) const MAX_BACKDROP_NODES: usize = koke_ui::limits::MAX_BACKDROP_NODES;

/// The nodes of a scene whose backdrop leaves the client area out (`under_client: false`:
/// the root's, m6-plan 4.3a): their fills go around it too.
#[derive(Clone, Debug, Default)]
pub(crate) struct ClientLeftOut {
    first: Option<NodeId>,
    rest: Vec<NodeId>,
}

impl ClientLeftOut {
    /// Those of `scene`.
    pub(crate) fn of(scene: &UiScene) -> Self {
        let mut out = Self::default();
        for item in scene.items() {
            if matches!(&item.paint, Paint::Backdrop(b) if b.under_client == Some(false)) {
                if out.first.is_none() {
                    out.first = Some(item.node);
                } else {
                    out.rest.push(item.node);
                }
            }
        }
        out
    }

    fn fills_around(&self, item: &Item) -> bool {
        matches!(item.paint, Paint::Fill(_))
            && (self.first == Some(item.node) || self.rest.contains(&item.node))
    }
}

/// Whether `scene` has a backdrop: its glass and tints are all that is cut around what the
/// window's content surely covers ([`AeroFrame::window`]).
pub(crate) fn has_backdrop(scene: &UiScene) -> bool {
    scene
        .items()
        .iter()
        .any(|item| matches!(item.paint, Paint::Backdrop(_)))
}

/// Whether `item` (of a scene whose nodes `left_out` leave the client area out) is drawn by
/// Aero's elements.
pub(crate) fn draws(item: &Item, left_out: &ClientLeftOut) -> bool {
    item.blend != Blend::Normal
        || matches!(
            item.paint,
            Paint::Backdrop(_) | Paint::Fill(Fill::Gradient(_) | Fill::Image(_) | Fill::Shader(_))
        )
        || left_out.fills_around(item)
}

/// Appends the pieces of `item`, an Aero item of `scene` (whose nodes `left_out` leave the
/// client area out), back to front, to `out`.
pub(crate) fn pieces<T>(
    scene: &UiScene,
    left_out: &ClientLeftOut,
    item: &Item,
    place: &UiPlace,
    draw: &mut dyn UiDraw<T>,
    ids: &mut UiElementIds,
    out: &mut Vec<UiPiece<T>>,
) {
    let start = out.len();
    match &item.paint {
        Paint::Backdrop(backdrop) => {
            glass::item_pieces(scene, item, backdrop, place, draw, ids, out)
        }
        Paint::Fill(fill @ (Fill::Gradient(_) | Fill::Image(_) | Fill::Shader(_))) => {
            fill::item_pieces(scene, item, fill, place, draw, ids, out)
        }
        _ => super::item_pieces_of(item, place, draw, ids, out),
    }
    if left_out.fills_around(item) {
        let taken: Vec<_> = out.drain(start..).collect();
        out.extend(fill::around_client(
            &pieces::hole_for(scene, place, draw),
            item,
            place,
            ids,
            taken,
        ));
    }
    let blend = blend_mode(item.blend);
    if blend != BlendMode::Normal {
        let taken: Vec<_> = out.drain(start..).collect();
        out.extend(taken.into_iter().map(|inner| UiPiece::Blended {
            blend,
            inner: Box::new(inner),
        }));
    }
}

/// One window's decoration's pieces, or the glasses clients asked for behind some surfaces, as
/// a frame admits its glasses ([`admit_frame`]).
pub(crate) struct FrameWindow<'a, T> {
    pub(crate) holder: GlassHolder,
    /// Whether the scene draws the window's glasses: where they lie, bent, or mapped with the
    /// window (`SceneWindow::glass_is_drawn`; judgment-log 136); not while fx draws the window
    /// at an alpha of 0.
    pub(crate) drawn: bool,
    /// Its pieces, front to back.
    pub(crate) pieces: &'a mut Vec<UiPiece<T>>,
}

/// A glass of [`admit_frame`]'s windows: where it lies, what it reads and waits, and what the
/// frame let it do.
struct Asked {
    /// Its window's place among the windows (front to back), its piece's among its pieces.
    window: usize,
    piece: usize,
    /// Its place among its window's glasses, the lowest node's first.
    rank: usize,
    read: u64,
    /// How many rectangles of a client's region it draws.
    rects: usize,
    wait: Option<Wait>,
    /// Whether it is one of the frontmost window's glasses, or of the surfaces' over it.
    front: bool,
    /// Whether a client asked for it.
    client: bool,
    /// Whether it was made mapped and its look changed since the output's latest frame (no
    /// blur is kept of its look).
    moving: bool,
    admission: Option<Admission>,
}

/// Admits the glasses of `windows` (their decorations' pieces, the windows front to back) to
/// `frame` in one pass (judgment-log 134, J-10046): (i) the glasses of the frontmost window
/// the scene draws that has one (the glass seen first keeps its blur: judgment-log 131) and,
/// from the front, before them those of the surfaces over it (panels, popups; ADR-040); (ii)
/// the stale glasses whose wait is over and that may go ahead ([`Wait`]), of the windows the
/// scene draws, the oldest first (among those as old, the lowest window's, its lowest node's,
/// first: a lower glass's refresh makes the glasses over it stale); (iii) the rest, the
/// windows the scene draws from the front, then those it does not (J-9087). A window fx draws
/// mapped with its glasses is one the scene draws, in its place (judgment-log 136, J-10228);
/// its glasses whose look changed since the output's latest frame (it moves or fades: no blur
/// is kept of the new look, so past the area it shows its tints alone, where a stale glass
/// draws the blur it kept) go ahead of (ii), from the front, after (i) (J-10265). A window's
/// glasses go from its lowest node (the glass under the others, the root's, before those
/// drawn over it), then that of its client's lowest surface, though it lies under all of them:
/// short of area the decoration is blurred first (ADR-040; but in (ii), where the lower goes
/// first); those of surfaces that lie apart (popups, subsurfaces) go from the front.
///
/// A glass past the output's blur area stays and draws only the blur its output kept of it
/// (nothing once that is too old: judgment-log 134); one past the window's glasses, or of an
/// output whose glasses do not blur, is left out (its tints stay). The output keeps the blurs
/// of both that stay, for the window's going to let go of. A stale glass that blurs moves on
/// to its next refresh generation, and every glass's commit carries its generation and
/// whether its kept blur is too old to draw ([`GlassElement::kept_commit`]), before Smithay
/// sees it; the frame keeps what it made ([`AeroFrame::kept_report`]).
pub(crate) fn admit_frame<T>(frame: &mut AeroFrame, windows: &mut [FrameWindow<'_, T>]) {
    let mut asked: Vec<Asked> = Vec::new();
    for (at, window) in windows.iter().enumerate() {
        let glasses = window
            .pieces
            .iter()
            .enumerate()
            .filter_map(|(piece, p)| match p {
                UiPiece::Glass(glass) => Some((piece, glass)),
                _ => None,
            });
        let mut glasses: Vec<_> = glasses.rev().enumerate().collect();
        match window.holder {
            // The decoration's, then its client's, which lie under them.
            GlassHolder::Window(_) => glasses.sort_by_key(|(_, (_, glass))| glass.is_clients()),
            // Surfaces' own (a menu over a panel, subsurfaces): what the user sees in front
            // first.
            _ => glasses.reverse(),
        }
        for (rank, (piece, glass)) in glasses {
            let key = glass.glass_ids().next().unwrap_or_default();
            asked.push(Asked {
                window: at,
                piece,
                rank,
                read: glass.read_area(),
                rects: glass.rects_drawn(),
                wait: frame.kept().wait(glass.glass_ids()),
                front: false,
                client: glass.is_clients(),
                moving: glass.drawn().mapped().is_some()
                    && frame.kept().look_changed(key, glass.look()),
                admission: None,
            });
        }
    }
    let has_glass = |at: &usize| windows[*at].drawn && asked.iter().any(|a| a.window == *at);
    let front = (0..windows.len())
        .find(|at| windows[*at].holder.is_window() && has_glass(at))
        .or_else(|| (0..windows.len()).find(has_glass));
    let ask = |frame: &mut AeroFrame, a: &mut Asked| {
        a.admission = Some(match windows[a.window].holder {
            GlassHolder::Window(window) if !a.client => frame.admit(window, a.read, a.wait),
            holder => frame.admit_client(holder, a.read, a.rects, a.wait),
        });
    };
    let in_front = |at: usize| front.is_some_and(|front| at <= front) && windows[at].drawn;
    for a in asked.iter_mut().filter(|a| in_front(a.window)) {
        a.front = true;
        ask(frame, a);
    }
    frame.front_admitted();
    for a in asked.iter_mut() {
        if a.admission.is_none() && a.moving && windows[a.window].drawn {
            ask(frame, a);
        }
    }
    let mut waiting: Vec<usize> = (0..asked.len())
        .filter(|&i| {
            let a = &asked[i];
            a.admission.is_none()
                && windows[a.window].drawn
                && a.wait.is_some_and(|w| w.due && w.eligible)
        })
        .collect();
    waiting.sort_by_key(|&i| {
        let a = &asked[i];
        (a.wait.map(|w| w.since), std::cmp::Reverse(a.window), a.rank)
    });
    for i in waiting {
        ask(frame, &mut asked[i]);
    }
    for drawn in [true, false] {
        for a in asked.iter_mut() {
            if a.admission.is_none() && windows[a.window].drawn == drawn {
                ask(frame, a);
            }
        }
    }
    let left = frame.area_after_front();
    let mut refused: Vec<Vec<usize>> = vec![Vec::new(); windows.len()];
    for a in &asked {
        let FrameWindow {
            holder,
            drawn,
            pieces,
        } = &mut windows[a.window];
        let decorated = match holder {
            GlassHolder::Window(window) if !a.client => Some(*window),
            _ => None,
        };
        let UiPiece::Glass(glass) = &mut pieces[a.piece] else {
            continue;
        };
        let admission = a.admission.unwrap_or(Admission::Refused);
        let expired = a.wait.is_some_and(|w| w.expired);
        let ids: Vec<u64> = glass.glass_ids().collect();
        match admission {
            Admission::Refused => {
                refused[a.window].push(a.piece);
                continue;
            }
            Admission::KeptOnly => glass.keep_only(!expired),
            Admission::Blurs => {
                if let Some(window) = decorated {
                    frame.blurs_regions(window, glass.regions());
                }
                if glass.drawn().mapped().is_some() {
                    frame.blurs_mapped();
                }
            }
        }
        match decorated {
            Some(window) => frame.blurred(window, ids.iter().copied()),
            None => frame.client_blurred(ids.iter().copied().chain(glass.resting_ids())),
        }
        let key = ids.first().copied().unwrap_or_default();
        let refreshed = admission == Admission::Blurs && a.wait.is_some();
        let generation = frame.kept().generation(key) + u64::from(refreshed);
        glass.kept_commit(generation, admission == Admission::KeptOnly && expired);
        frame.made(MadeGlass {
            key,
            ids,
            drawn: *drawn,
            admissible: if a.front {
                admission == Admission::Blurs
            } else {
                a.read <= left
            },
            generation,
            refreshed,
            look: glass.look(),
        });
    }
    for (window, refused) in windows.iter_mut().zip(refused) {
        let mut at = 0;
        window.pieces.retain(|_| {
            let keep = !refused.contains(&at);
            at += 1;
            keep
        });
    }
}

/// koke-render's blend of a decoration's.
pub(crate) fn blend_mode(blend: Blend) -> BlendMode {
    match blend {
        Blend::Normal => BlendMode::Normal,
        Blend::Add => BlendMode::Add,
        Blend::Screen => BlendMode::Screen,
        Blend::Multiply => BlendMode::Multiply,
    }
}

/// An Aero element of a decoration.
pub(crate) enum AeroElement<R: Renderer> {
    /// A backdrop's glass.
    Glass(GlassElement),
    /// A bent window's glass, on its mesh.
    BentGlass(Box<BentGlassElement<R::TextureId>>),
    /// A gradient or an image fill.
    Fill(FillElement<R::TextureId>),
    /// Another element, mixed by a blend.
    Blended(BlendedElement<R>),
}

impl<R: Renderer> AeroElement<R> {
    /// Whether it captures the scene under it as it is drawn. A blended element counts whatever
    /// it mixes: it does not tell its inner element.
    pub(crate) fn reads_scene(&self) -> bool {
        match self {
            Self::Glass(_) | Self::BentGlass(_) | Self::Blended(_) => true,
            Self::Fill(e) => e.reads_scene(),
        }
    }

    /// Whether its draw writes a texture that lives past the frame, from what the scene holds
    /// under it: a live shader fill's, one for all the scenes it is drawn in.
    pub(crate) fn writes_shared(&self) -> bool {
        match self {
            Self::Glass(_) | Self::BentGlass(_) => false,
            Self::Fill(e) => e.reads_scene(),
            Self::Blended(e) => e.writes_shared(),
        }
    }

    /// Whether it is a backdrop's glass, bent or not: the blur alone, its tint being a shape
    /// of its own.
    pub(crate) fn is_glass(&self) -> bool {
        matches!(self, Self::Glass(_) | Self::BentGlass(_))
    }
}

impl<R: Renderer> From<AeroElement<R>> for UiElement<R> {
    fn from(e: AeroElement<R>) -> Self {
        UiElement::Aero(Box::new(e))
    }
}

impl<R: Renderer> std::fmt::Debug for AeroElement<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Glass(e) => f.debug_tuple("Glass").field(e).finish(),
            Self::BentGlass(e) => f.debug_tuple("BentGlass").field(e.id()).finish(),
            Self::Fill(e) => f.debug_tuple("Fill").field(e).finish(),
            Self::Blended(e) => f.debug_tuple("Blended").field(e).finish(),
        }
    }
}

impl<R: Renderer> Element for AeroElement<R> {
    fn id(&self) -> &Id {
        match self {
            Self::Glass(e) => e.id(),
            Self::BentGlass(e) => e.id(),
            Self::Fill(e) => e.id(),
            Self::Blended(e) => e.id(),
        }
    }

    fn current_commit(&self) -> CommitCounter {
        match self {
            Self::Glass(e) => e.current_commit(),
            Self::BentGlass(e) => e.current_commit(),
            Self::Fill(e) => e.current_commit(),
            Self::Blended(e) => e.current_commit(),
        }
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        match self {
            Self::Glass(e) => e.src(),
            Self::BentGlass(e) => e.src(),
            Self::Fill(e) => e.src(),
            Self::Blended(e) => e.src(),
        }
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        match self {
            Self::Glass(e) => e.geometry(scale),
            Self::BentGlass(e) => e.geometry(scale),
            Self::Fill(e) => e.geometry(scale),
            Self::Blended(e) => e.geometry(scale),
        }
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::default()
    }

    fn alpha(&self) -> f32 {
        match self {
            Self::Glass(_) | Self::BentGlass(_) | Self::Fill(_) => 1.0,
            Self::Blended(e) => e.alpha(),
        }
    }

    fn is_framebuffer_effect(&self) -> bool {
        matches!(self, Self::Glass(_) | Self::BentGlass(_))
    }
}

impl<R: EffectRenderer> RenderElement<R> for AeroElement<R> {
    fn capture_framebuffer(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), R::Error> {
        match self {
            Self::Glass(e) => RenderElement::<R>::capture_framebuffer(e, frame, src, dst, cache),
            Self::BentGlass(e) => {
                RenderElement::<R>::capture_framebuffer(&**e, frame, src, dst, cache)
            }
            Self::Fill(_) | Self::Blended(_) => Ok(()),
        }
    }

    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        match self {
            Self::Glass(e) => {
                RenderElement::<R>::draw(e, frame, src, dst, damage, opaque_regions, cache)
            }
            Self::BentGlass(e) => {
                RenderElement::<R>::draw(&**e, frame, src, dst, damage, opaque_regions, cache)
            }
            Self::Fill(e) => e.draw::<R>(frame, dst, damage),
            Self::Blended(e) => e.draw(frame, src, dst, damage, opaque_regions, cache),
        }
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
