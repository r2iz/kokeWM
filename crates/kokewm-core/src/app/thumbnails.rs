// SPDX-License-Identifier: GPL-3.0-or-later
//! The thumbnails of the windows an overview mode shows (m4-plan E9, E13; ADR-027 decision
//! 2's fifth exception): each window's raw layer (`app::window_layers`) copied at half its
//! size into an image with a mip chain (`vk_smithay::renderer::thumbnails`), which the mode
//! draws small. Only while a mode shows, and drawn again only when the window's layer
//! changed (its revision): the frame's preparation resolves the thumbnails of its scene
//! ([`Thumbnails::resolve`]) and lets go of them all once no mode shows.
//!
//! A window kokeWM decorates is copied from its decorated layer instead
//! (`app::window_layers::decorated`: its surfaces and the pieces of its card,
//! `app::ui::paint::cards`; judgment-log 142), so that the card shows its frame, title and
//! tints, the glass as its tint: when it has pieces that draw something in an image and
//! surfaces that need no adaptation ([`dressing`]); else from its raw layer, as before (one
//! DEBUG line per window and open). The image rests with its band on the window's frame
//! rectangle. Which of the two a thumbnail copies is part of its key, so that one is never
//! taken for the other.
//!
//! A frame draws at most [`NEW_THUMBNAILS_PER_FRAME`] thumbnails (each with its window's raw
//! or decorated layer and mips): first the cards whose windows a declared mode hides or dims in
//! place once they have their pictures and that have none yet (K6's picture gate,
//! judgment-log 142.7 and 142.10), then those of the windows it shows (J-1163: an expo of many
//! windows opens within its budget), and among them those that waited at the last frame, first
//! those that waited first (CP-M4-R1 S2-1), so that of n windows shown that change at every
//! frame each is drawn at least once every ceil(n / 6) frames. A window whose turn has not come
//! shows the thumbnail it had (as it was; or, while its dressing flipped, the one of its other
//! dressing), or nothing; the output asks for frames until every one is drawn. A thumbnail the
//! renderer cannot draw (the pool's budget) shows the one it had, as one that waits does
//! (judgment-log 142.6, D2 (b)), and the pool's refusal ends the frame's turns; such a frame asks
//! for no frame, and the pool's maintenance that next gives back images other than those its
//! own turns let go asks the overview's outputs for one ([`Thumbnails::take_pool_wait`]; F2b-a-1
//! of the m8 R2 review, W7C-R3-1). A thumbnail's
//! image is leased before the layer it copies is asked for, so that a refused lease keeps no
//! layer from going back to the pool.
//!
//! A declared mode's nodes (O2; `app::overview_draw`) ask for theirs the same way
//! ([`Thumbnails::resolve_declared`]), within the same budget, each resting where its window's
//! surface tree is drawn in place, on the output's pixel grid (D5). A WINDOW node's card drawn
//! large shows its window's own layer instead of the thumbnail copied from it (K4',
//! judgment-log 142.6): from the smallest local scale of the node's map over the window's rest
//! (a decorated card's over its clip, its frame's band drawn from the layer too: [`CardScales`])
//! [`LAYER_FROM`] on, back below [`THUMBNAIL_BELOW`] (each card's choice kept by its node's
//! window's id). The layer is asked each frame the card is large, and drawn again within the
//! same turns; a card switches only once the picture it goes to is current, showing the other
//! meanwhile (also while the pool refuses it). A pool refusal of any image while modes show
//! sends every card back to its thumbnail until no mode shows (one INFO line), so that the
//! unasked layers go back to the pool: a card that showed its layer shows it as it is
//! meanwhile without asking for it (the layer goes back within a maintenance period or two,
//! and the card is then blank until its thumbnail's turn; judgment-log 142.10).
//!
//! The thumbnails live in the renderer's generation, as the layers do: a device rebuild
//! forgets them, and the next frame of a mode draws new ones.

use std::rc::Rc;
use std::sync::Arc;

use koke_color::SurfaceDecode;
use koke_geom::{
    GeomError, GlobalLogical, Homography, OutputFrame, OutputPhysical, Point, Rect, Scale120, Size,
};
use koke_render::RenderError;
use smithay::backend::renderer::element::Id;
use smithay::desktop::Window;
use smithay::utils::{IsAlive as _, Physical, Rectangle};

use super::color::planned_colors;
use super::ui::paint::cards::{CardDecorations, CardPieces};
use super::window_layers::decorated::LayerDecoration;
use super::window_layers::{Keeping, KeptLayer, WindowLayer, WindowLayers};
use crate::app::capture::names_shown;
use crate::capture::Names;
use crate::elements::declared::{NodeContent, NodePicture, SceneCardLayer, SceneDeclared};
use crate::elements::effect::Radii;
use crate::elements::layer::layer_geometry;
use crate::elements::scene::{
    SceneDecoration, SceneMiniature, SceneOverview, SceneThumbnail, tree_origin_at,
};
use crate::vk_smithay::layer_store::{LayerRevision, LayerStore};
use crate::vk_smithay::renderer::thumbnails::Thumbnail;
use crate::vk_smithay::texture::VkTexture;
use crate::vk_smithay::{VkRenderer, VkSmithayError};
use crate::wm::WindowId;

/// The most thumbnails a frame draws (each with its window's raw layer and mips). Six: an
/// expo of 20 windows measured about 0.1 ms a window without validation, scene apart, on
/// the user's A770 at 4K and 1.5 (J-1163), so that a frame stays well within the 2.5 ms of
/// ADR-027 decision 12's table while its windows show within a few frames. A large card's
/// layer drawn again takes a turn too (K4').
pub(crate) const NEW_THUMBNAILS_PER_FRAME: usize = 6;

/// The smallest local scale (screen px per layer texel) from which a card draws its window's
/// own layer (K4', J-10662): the layer minified 1.67:1 at most, where the half-size thumbnail
/// would be magnified 1.2 times.
pub(crate) const LAYER_FROM: f64 = 0.6;

/// The smallest local scale below which a card drawing its window's layer goes back to the
/// thumbnail (K4''s hysteresis): the layer minified 2:1, the thumbnail sampled 1:1.
pub(crate) const THUMBNAIL_BELOW: f64 = 0.5;

/// What a thumbnail copies of its window (judgment-log 142).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Dressing {
    /// Its raw layer: its surfaces alone.
    Raw,
    /// Its rounded client and popups.
    RoundedClient,
    /// Its decorated layer: its surfaces and its card's pieces.
    Decorated,
}

/// A window's (`W`'s) thumbnail at an output scale, of its raw or its decorated layer.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ThumbnailOf<W = Window> {
    window: W,
    scale: Scale120,
    dressing: Dressing,
}

/// The key of `window`'s thumbnail at `scale` that copies what `dressing` says (review
/// finding 6 of judgment-log 142: a raw and a decorated thumbnail of the same revision are
/// never taken for each other).
fn thumbnail_of<W>(window: W, scale: Scale120, dressing: Dressing) -> ThumbnailOf<W> {
    ThumbnailOf {
        window,
        scale,
        dressing,
    }
}

/// What a thumbnail of a window with `card` (its card's pieces, if the frame made any) whose
/// surfaces are `plain` (need no adaptation) copies: its decorated layer when its pieces draw
/// something in an image and it is plain (the bent layer's rule), else its raw layer. A large
/// card's layer is the same one (D10 (e)).
fn dressing<T>(card: Option<&CardPieces<T>>, plain: bool) -> Dressing {
    if plain && card.is_some_and(CardPieces::draw_in_an_image) {
        Dressing::Decorated
    } else if card.is_some_and(|card| card.client_radii() != Radii::SQUARE) {
        Dressing::RoundedClient
    } else {
        Dressing::Raw
    }
}

fn layer_dressing(frame: Option<LayerDecoration<'_>>) -> Dressing {
    match frame {
        Some(frame) if frame.pieces.is_empty() => Dressing::RoundedClient,
        Some(_) => Dressing::Decorated,
        None => Dressing::Raw,
    }
}

/// A thumbnail kept, with where the layer it copied lay in its window's surface tree's
/// physical space (what its window was, its geometry there) and the decodes of the surfaces
/// the layer showed (K1-2: what it is adapted from while its window shows others).
#[derive(Clone, Debug)]
struct Kept {
    thumbnail: Thumbnail,
    rect: Rectangle<i32, Physical>,
    geometry: Rectangle<i32, Physical>,
    decodes: Vec<SurfaceDecode>,
    /// The names of the contents it shows (ADR-045).
    names: Vec<Arc<Names>>,
}

/// What a frame's preparation did with an overview's thumbnails.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Resolved {
    /// It drew some (the next submission runs their layers' and mips' passes).
    pub(crate) drew: bool,
    /// It drew some large cards' layers alone (the next submission runs their layers' passes,
    /// without mips: D10 (c)).
    pub(crate) drew_layers: bool,
    /// Some are still to draw at later frames.
    pub(crate) pending: bool,
    /// The cards (a declared mode's WINDOW nodes' windows, by their element ids) that have a
    /// picture in the frame: the picture gate's (K6 of judgment-log 142).
    pub(crate) pictured: Vec<Id>,
}

/// One window's picture `P` for a frame (none if it cannot be placed).
#[derive(Clone, Debug, PartialEq)]
enum Turn<P> {
    /// Its picture shows it as it is.
    Kept(Option<P>),
    /// Its thumbnail drawn (again) for the frame, with its layer and mips.
    Drawn(Option<P>),
    /// A large card's layer drawn (again) for the frame, alone.
    LayerDrawn(Option<P>),
    /// To draw at a later frame: meanwhile the picture it had, if it had one.
    Later(Option<P>),
    /// The renderer could not draw it (`by_the_pool`: the pool's budget refused an image):
    /// meanwhile the picture it had, if it had one (D2 (b)).
    Failed {
        meanwhile: Option<P>,
        by_the_pool: bool,
    },
}

impl<P> Turn<P> {
    /// The picture the frame draws.
    fn picture(self) -> Option<P> {
        match self {
            Self::Kept(p) | Self::Drawn(p) | Self::LayerDrawn(p) | Self::Later(p) => p,
            Self::Failed { meanwhile, .. } => meanwhile,
        }
    }
}

/// What a card draws (K4', judgment-log 142.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Picture {
    /// The thumbnail copied from its window's layer, at half size with mips.
    #[default]
    Thumbnail,
    /// Its window's own layer.
    Layer,
}

/// What a card that shows `now` wants when its node draws its window at the smallest local
/// scale `scale` (screen px per layer texel; [`smallest_scale`]): its window's layer from
/// [`LAYER_FROM`] on, the thumbnail below [`THUMBNAIL_BELOW`], and between the two what it
/// shows (K4''s hysteresis).
fn wanted(now: Picture, scale: f64) -> Picture {
    match now {
        Picture::Thumbnail if scale >= LAYER_FROM => Picture::Layer,
        Picture::Layer if scale < THUMBNAIL_BELOW => Picture::Thumbnail,
        now => now,
    }
}

/// The smallest local scale at which `map` draws `rest` (a window's rest rectangle on the
/// output, in physical px, where its layer's texels lie 1:1): the smaller singular value of
/// the map's Jacobian, the least of the rectangle's four corners (D1: a turned card is
/// minified most on its far side). 0 where a corner is not mapped (at or behind the eye).
fn smallest_scale(
    map: &Homography<OutputPhysical, OutputPhysical>,
    rest: Rect<f64, OutputPhysical>,
) -> f64 {
    let corners = [
        Point::new(rest.left(), rest.top()),
        Point::new(rest.right(), rest.top()),
        Point::new(rest.left(), rest.bottom()),
        Point::new(rest.right(), rest.bottom()),
    ];
    let smaller_singular_value = |[[p, q], [r, s]]: [[f64; 2]; 2]| {
        // Of a 2x2 matrix: (√((p+s)² + (q−r)²) − √((p−s)² + (q+r)²)) / 2, in magnitude.
        ((p + s).hypot(q - r) - (p - s).hypot(q + r)).abs() / 2.0
    };
    (corners.into_iter())
        .map(|corner| map.jacobian(corner).map_or(0.0, smaller_singular_value))
        .fold(f64::INFINITY, f64::min)
}

/// The smallest local scales a WINDOW node's card is drawn at (K4'; [`smallest_scale`]): over
/// its window's rest, which a picture of the window's surfaces covers, and over the node's
/// clip, which a decorated picture fills: its frame where the picture shows it (F3-3), the band
/// and borders drawn from the layer too, on a card turned back its farthest part (F2b-a-4 of
/// the m8 R2 review).
#[derive(Clone, Copy, Debug, PartialEq)]
struct CardScales {
    rest: f64,
    framed: f64,
}

impl CardScales {
    /// Of a card that `map` draws, its window resting at `rest` (none: it cannot be placed, 0)
    /// and the card cut at `clip`.
    fn of(
        map: &Homography<OutputPhysical, OutputPhysical>,
        rest: Option<Rect<f64, OutputPhysical>>,
        clip: Rect<f64, OutputPhysical>,
    ) -> Self {
        Self {
            rest: rest.map_or(0.0, |rest| smallest_scale(map, rest)),
            framed: smallest_scale(map, clip),
        }
    }

    /// The scale a card whose picture copies what `dressing` says is measured at.
    fn at(self, dressing: Dressing) -> f64 {
        match dressing {
            Dressing::Decorated => self.framed,
            Dressing::Raw | Dressing::RoundedClient => self.rest,
        }
    }
}

/// The cards' choices (K4'): the picture each card shows, by its key `K` (its node's window's
/// element id, of one output's open: D10 (d)), kept while modes show (an output's frame tells
/// only its own cards'), and whether the modes showing stood K4' down (D2 (a)).
#[derive(Debug)]
struct Cards<K> {
    shows: Vec<(K, Picture)>,
    stood_down: bool,
}

impl<K> Default for Cards<K> {
    fn default() -> Self {
        Self {
            shows: Vec::new(),
            stood_down: false,
        }
    }
}

impl<K: PartialEq> Cards<K> {
    /// The picture card `key` showed at its last frame (a new card: the thumbnail).
    fn showing(&self, key: &K) -> Picture {
        (self.shows.iter())
            .find(|(k, _)| k == key)
            .map_or(Picture::Thumbnail, |&(_, p)| p)
    }

    /// What card `key` wants at the smallest local scale `scale`: its thumbnail once K4'
    /// stood down, else by [`wanted`].
    fn want(&self, key: &K, scale: f64) -> Picture {
        if self.stood_down {
            Picture::Thumbnail
        } else {
            wanted(self.showing(key), scale)
        }
    }

    /// Card `key` showed `picture` at a frame.
    fn shown(&mut self, key: K, picture: Picture) {
        match self.shows.iter_mut().find(|(k, _)| *k == key) {
            Some((_, p)) => *p = picture,
            None => self.shows.push((key, picture)),
        }
    }

    /// The pool refused an image while modes show: every card goes back to its thumbnail
    /// until [`Self::clear`]. True the first time.
    fn refused(&mut self) -> bool {
        !std::mem::replace(&mut self.stood_down, true)
    }

    /// No mode shows: every choice goes, and K4' stands up again.
    fn clear(&mut self) {
        self.shows.clear();
        self.stood_down = false;
    }
}

/// An overview's wait for the offscreen pool (F2b-a-1 of the m8 R2 review): a frame whose
/// turns the pool refused asks for no frame (D2 (b), J-10798), so that a still overview would
/// keep its cards without pictures until something else drew it. The refusal marks the wait;
/// the pool's maintenance that next takes back images other than those the overview's own
/// turns let go takes it, once, and the overview's outputs then draw again (a refusal that goes
/// on marks it again, and the images its turn leased and let go wake nothing: nothing spins,
/// W7C-R3-1; its thumbnail's image and the layers it leased on the way, W8-R3#5).
#[derive(Debug, Default)]
struct PoolWait {
    refused: bool,
    /// The images the turns leased and let go since the last maintenance, which takes them
    /// back.
    own: usize,
}

impl PoolWait {
    /// A frame's turns met the pool's refusal of an image.
    fn refused(&mut self) {
        self.refused = true;
    }

    /// A frame's turn let go of `images` it leased from the pool (its thumbnail's image and
    /// the layers it leased on the way: W8-R3#5).
    fn let_go_of(&mut self, images: usize) {
        self.own = self.own.saturating_add(images);
    }

    /// Whether the wait ends at the pool's maintenance that took `returned` images back since
    /// the last one (returns whose last use completed, made idle or let go: the room the pool's
    /// budget refused grew; counted whatever new returns came with them, W7C-R3-2), read after
    /// the caches' sweep gave back every image whose handles are gone: a refusal marked it, and
    /// more came back than the turns let go since the last one. True once a refusal.
    fn take(&mut self, returned: usize) -> bool {
        let own = std::mem::take(&mut self.own);
        returned > own && std::mem::take(&mut self.refused)
    }

    /// No mode shows: nothing waits.
    fn clear(&mut self) {
        *self = Self::default();
    }
}

/// How a card's turn asks for one of its pictures (K4').
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asking {
    /// Its turn: drawn (again) if it is not current, while the frame has room (`true`); else
    /// as it is.
    Turn(bool),
    /// As it is, without keeping it from the maintenance's forgetting: the layer a stood-down
    /// card leaves (D2 (a): it goes back to the pool), shown until its thumbnail comes.
    Peek,
}

/// One card's turn (K4', D10 (f)): showing `now` and wanting `want`, while the frame has room
/// for new pictures if `may_draw`, K4' `stood_down` or not; `turn(picture, asking)` gives that
/// picture's turn. A card switches only once the picture it goes to is current (kept, or drawn
/// for the frame); meanwhile, while it waits or the pool refuses it, it shows the one it had,
/// as it is (nothing drawn; a stood-down card's layer peeked at). Gives the turn and what the
/// card shows after it.
fn card_turn<P, E>(
    now: Picture,
    want: Picture,
    may_draw: bool,
    stood_down: bool,
    mut turn: impl FnMut(Picture, Asking) -> Result<Option<Turn<P>>, E>,
) -> (Result<Option<Turn<P>>, E>, Picture) {
    if want == now {
        return (turn(now, Asking::Turn(may_draw)), now);
    }
    let leaving = if stood_down {
        Asking::Peek
    } else {
        Asking::Turn(false)
    };
    match turn(want, Asking::Turn(may_draw)) {
        Ok(Some(Turn::Later(_))) => {
            let meanwhile = (turn(now, leaving).ok().flatten()).and_then(Turn::picture);
            (Ok(Some(Turn::Later(meanwhile))), now)
        }
        Ok(Some(Turn::Failed { by_the_pool, .. })) => {
            let meanwhile = (turn(now, leaving).ok().flatten()).and_then(Turn::picture);
            let failed = Turn::Failed {
                meanwhile,
                by_the_pool,
            };
            (Ok(Some(failed)), now)
        }
        Ok(Some(current)) => (Ok(Some(current)), want),
        other => (other, now),
    }
}

/// A picture the renderer could not draw for `e` (told at DEBUG), showing `meanwhile`.
fn failed(e: VkSmithayError, meanwhile: Option<NodePicture>) -> Turn<NodePicture> {
    tracing::debug!(%e, "a window of an overview mode has no new picture");
    Turn::Failed {
        meanwhile,
        by_the_pool: refused_by_the_pool(&e),
    }
}

/// The image a thumbnail `key` shows while it waits or cannot be drawn, with the revision it
/// shows and what it copies: its own, as it was, else its window's thumbnail of the other
/// dressing (F7 of judgment-log 142.10: a card whose dressing flipped keeps a picture), never
/// as the current one; and never the raw one of a `rounded` window, whose corners it does not
/// cut (UB4-9).
fn shown_meanwhile<W: Clone + PartialEq, I: Clone, D: PartialEq>(
    store: &mut LayerStore<ThumbnailOf<W>, I, D>,
    key: &ThumbnailOf<W>,
    rounded: bool,
) -> Option<(I, LayerRevision, Dressing)> {
    if let Some((image, shows)) = store.shown(key) {
        return Some((image, shows, key.dressing));
    }
    [Dressing::Decorated, Dressing::RoundedClient, Dressing::Raw]
        .into_iter()
        .filter(|&dressing| dressing != key.dressing)
        .filter(|&dressing| dressing != Dressing::Raw || !rounded)
        .find_map(|dressing| {
            let other = ThumbnailOf {
                dressing,
                ..key.clone()
            };
            let (image, shows) = store.shown(&other)?;
            Some((image, shows, dressing))
        })
}

/// Whether `e` is the pool's refusal of an image past its budget.
fn refused_by_the_pool(e: &VkSmithayError) -> bool {
    matches!(e, VkSmithayError::Render(RenderError::OverBudget { .. }))
}

/// The windows' thumbnails, kept by the revisions of the layers they copy, and the declared
/// modes' cards' choices of picture.
#[derive(Debug, Default)]
pub(crate) struct Thumbnails {
    store: LayerStore<ThumbnailOf, Kept, koke_render::OffscreenDraw>,
    /// The windows whose thumbnails waited for their turn at the last frame.
    waited: Vec<Window>,
    /// The decorated windows whose thumbnail copied their raw layer, told once each while
    /// modes show.
    undressed: Vec<WindowId>,
    cards: Cards<Id>,
    /// Whether pictures the pool refused wait for its maintenance to give images back.
    pool_wait: PoolWait,
}

impl Thumbnails {
    /// Resolves the thumbnails of `overview`'s windows on an output of `scale` whose logical
    /// area is `area`: each window's kept thumbnail if its layer did not change, else, while
    /// the frame has room ([`NEW_THUMBNAILS_PER_FRAME`]; the windows the frame shows first,
    /// those that waited at the last call first among them, in the order they came to wait),
    /// one drawn again for the next submission. A window without a layer (nothing to show)
    /// goes without one; one whose thumbnail cannot be drawn (the pool's budget) shows the one
    /// it had, if any. Thumbnails not asked for since the last call are let go. The windows
    /// whose turn did not come wait in the order of this call's turns: those that waited before
    /// stay ahead. A decorated window's thumbnail copies its decorated layer with its card's
    /// pieces in `cards` ([`dressing`]).
    pub(crate) fn resolve(
        &mut self,
        vk: &mut VkRenderer,
        layers: &mut WindowLayers,
        overview: &mut SceneOverview,
        cards: &CardDecorations<VkTexture>,
        scale: Scale120,
        area: &Rect<f64, GlobalLogical>,
    ) -> Resolved {
        let asks: Vec<Ask> = (overview.windows.iter())
            .map(|m| Ask {
                window: m.window.clone(),
                decorated: decorated(m.decoration.as_ref()),
                loc: m.loc,
                shown: shows_in(m, area),
                first: false,
                card: None,
            })
            .collect();
        let (pictures, resolved) = self.resolve_asks(vk, layers, &asks, cards, scale);
        for (miniature, picture) in overview.windows.iter_mut().zip(pictures) {
            miniature.thumbnail = picture.and_then(|p| p.thumbnail().cloned());
        }
        resolved
    }

    /// As [`Self::resolve`], the pictures of the windows of `declared`'s nodes (O2) on `out`,
    /// nearest node first, each node's windows front to back: those whose part within their
    /// node's clip the node maps into the output are the ones the frame shows. Each rests where
    /// its window's surface tree is drawn in place (D5); a WINDOW node's card drawn large shows
    /// its window's own layer (K4': the module documentation). The same budget of
    /// [`NEW_THUMBNAILS_PER_FRAME`] holds for all of them. The cards that have a picture are
    /// told in [`Resolved::pictured`] (K6's picture gate).
    pub(crate) fn resolve_declared(
        &mut self,
        vk: &mut VkRenderer,
        layers: &mut WindowLayers,
        declared: &mut SceneDeclared,
        cards: &CardDecorations<VkTexture>,
        out: &OutputFrame,
    ) -> Resolved {
        let asks = declared_asks(declared, out);
        let (pictures, mut resolved) = self.resolve_asks(vk, layers, &asks, cards, out.scale());
        let mut pictures = pictures.into_iter();
        for node in &mut declared.nodes {
            if let NodeContent::Thumbnails { windows, card, .. } = &mut node.content {
                for (w, picture) in windows.iter_mut().zip(&mut pictures) {
                    w.picture = picture;
                    if *card && w.picture.is_some() {
                        resolved.pictured.push(w.id.clone());
                    }
                }
            }
        }
        resolved
    }

    /// The pictures of `asks` at `scale`, in their order, by [`take_turns`], the decorated
    /// windows' with their pieces in `cards`, the cards' by [`card_turn`]; the windows whose
    /// turn did not come wait for the next call.
    fn resolve_asks(
        &mut self,
        vk: &mut VkRenderer,
        layers: &mut WindowLayers,
        asks: &[Ask],
        cards: &CardDecorations<VkTexture>,
        scale: Scale120,
    ) -> (Vec<Option<NodePicture>>, Resolved) {
        let order = turns((asks.iter()).map(|a| Waits {
            first: a.first,
            shown: a.shown,
            waited: self.waited.iter().position(|w| *w == a.window),
        }));
        let colors = planned_colors();
        let mut shows = Vec::new();
        let taken = take_turns(order, asks.len(), |at, may_draw| {
            let ask = &asks[at];
            let card = ask.decorated.and_then(|id| cards.of(id));
            let plain = colors.window(&ask.window).is_plain();
            let look = dressing(card, plain);
            if look != Dressing::Decorated
                && let Some(id) = ask.decorated
            {
                self.tell_undressed(id, card.is_some(), plain);
            }
            let dressed = match look {
                Dressing::Decorated => card.map(CardPieces::layer_decoration),
                Dressing::RoundedClient => {
                    card.map(|card| LayerDecoration::client_only(card.client_radii()))
                }
                Dressing::Raw => None,
            };
            let Some((key, scales)) = &ask.card else {
                return self.thumbnail(vk, layers, &ask.window, dressed, ask.loc, scale, may_draw);
            };
            let now = self.cards.showing(key);
            let want = self.cards.want(key, scales.at(look));
            let stood_down = self.cards.stood_down;
            let (turn, picture) =
                card_turn(
                    now,
                    want,
                    may_draw,
                    stood_down,
                    |picture, asking| match picture {
                        Picture::Thumbnail => {
                            let may_draw = asking == Asking::Turn(true);
                            self.thumbnail(
                                vk,
                                layers,
                                &ask.window,
                                dressed,
                                ask.loc,
                                scale,
                                may_draw,
                            )
                        }
                        Picture::Layer => {
                            card_layer(vk, layers, &ask.window, dressed, ask.loc, scale, asking)
                        }
                    },
                );
            shows.push((key.clone(), picture));
            turn
        });
        self.waited = (taken.waiting.iter())
            .map(|&at| asks[at].window.clone())
            .collect();
        for (key, picture) in shows {
            self.cards.shown(key, picture);
        }
        if taken.refused {
            self.pool_wait.refused();
        }
        let has_cards = asks.iter().any(|a| a.card.is_some());
        if has_cards && taken.refused && self.cards.refused() {
            tracing::info!(
                "the pool refused an overview's image: its large cards show their thumbnails until no mode shows"
            );
        }
        self.store.retain(|key| key.window.alive());
        self.store.forget_unused();
        (taken.pictures, taken.resolved)
    }

    /// Decorated window `id`'s thumbnail copies its raw layer: told once (DEBUG) while modes
    /// show, with why (no pieces that draw in an image, or surfaces that need adaptation).
    fn tell_undressed(&mut self, id: WindowId, pieces: bool, plain: bool) {
        if self.undressed.contains(&id) {
            return;
        }
        self.undressed.push(id);
        let why = if !plain {
            "its surfaces need color adaptation"
        } else if pieces {
            "its decoration draws nothing in an image"
        } else {
            "the frame made no pieces of its decoration"
        };
        tracing::debug!(window = %id, why, "a decorated window's card shows it without its decoration");
    }

    /// The thumbnail of `window`, whose geometry's corner rests at `loc`, at `scale`, copied
    /// from its decorated layer with `card`'s pieces if it has some, else from its raw layer:
    /// drawn (again) only if it `may_draw`. One the renderer cannot draw shows the one it had.
    #[allow(clippy::too_many_arguments)]
    fn thumbnail(
        &mut self,
        vk: &mut VkRenderer,
        layers: &mut WindowLayers,
        window: &Window,
        frame: Option<LayerDecoration<'_>>,
        loc: Point<f64, GlobalLogical>,
        scale: Scale120,
        may_draw: bool,
    ) -> Result<Option<Turn<NodePicture>>, VkSmithayError> {
        let dressing = layer_dressing(frame);
        let key = thumbnail_of(window.clone(), scale, dressing);
        let rounded = frame.is_some_and(|frame| frame.client_radii != Radii::SQUARE);
        let revision = match frame {
            Some(frame) => layers.decorated_revision(vk, window, frame, scale),
            None => layers.revision(vk, window, scale),
        };
        let Some((revision, geometry)) = revision else {
            return Ok(None);
        };
        let resolves = |kept: &Kept| vk.thumbnail_texture(kept.thumbnail.key()).is_some();
        if let Some(kept) = self.store.current(&key, &revision).filter(resolves) {
            // The same pixels, resting by the window's geometry now: its origin may have moved
            // alone, which no revision holds (F2b-a-2); nor does it hold what counts for them.
            let names = frame.map_or_else(|| names_shown(window), |frame| frame.names(window));
            let kept = Kept {
                geometry,
                names,
                ..kept
            };
            return Ok(Some(Turn::Kept(thumbnail_picture(
                &kept, &revision, dressing, loc, scale,
            ))));
        }
        if !may_draw {
            let meanwhile = self.meanwhile(vk, &key, rounded, loc);
            return Ok(Some(Turn::Later(meanwhile)));
        }
        // Its image before its layer: a refused lease asks for no layer, which then goes back
        // to the pool once nothing else asks for it (judgment-log 142.10).
        let leases = vk.offscreen_leases();
        let into = self.store.image(&key, |_| true);
        let (w, h) = revision.geometry.0;
        let target = vk.thumbnail_target(
            smithay::utils::Size::from((w, h)),
            into.as_ref().map(|kept| &kept.thumbnail),
        );
        let target = match target {
            Ok(target) => target,
            Err(e) => return Ok(Some(failed(e, self.meanwhile(vk, &key, rounded, loc)))),
        };
        // A turn that fails lets go of every image it leased: its new image (not `into`'s
        // drawn again) and the layers leased on the way (W8-R3#5), the pool's again at its next
        // maintenance.
        let leased = |vk: &VkRenderer| vk.offscreen_leases().wrapping_sub(leases);
        let its_image = leased(vk);
        let layer = match frame {
            Some(frame) => layers.decorated_layer(vk, window, frame, scale),
            None => layers.layer(vk, window, scale),
        };
        let layer = match layer {
            Ok(Some(layer)) => layer,
            Ok(None) => {
                self.pool_wait.let_go_of(leased(vk));
                return Ok(None);
            }
            Err(e) => {
                self.pool_wait.let_go_of(leased(vk));
                return Ok(Some(failed(e, self.meanwhile(vk, &key, rounded, loc))));
            }
        };
        let content = smithay::utils::Size::from((layer.rect.size.w, layer.rect.size.h));
        let queued = vk.queue_thumbnail(&layer.image, content, target);
        let (thumbnail, draw) = match queued {
            Ok(queued) => queued,
            Err(e) => {
                self.pool_wait.let_go_of(its_image);
                return Ok(Some(failed(e, self.meanwhile(vk, &key, rounded, loc))));
            }
        };
        let kept = Kept {
            thumbnail,
            rect: layer.rect,
            geometry: layer.geometry,
            decodes: layer.decodes,
            names: layer.names,
        };
        self.store.drawing(key, kept.clone(), layer.revision, draw);
        Ok(Some(Turn::Drawn(thumbnail_picture(
            &kept,
            &layer.revision,
            dressing,
            loc,
            scale,
        ))))
    }

    /// What thumbnail `key` shows while it waits for its turn or cannot be drawn: the one it
    /// had, as it was (or its window's of the other dressing, a `rounded` window's never raw:
    /// [`shown_meanwhile`]), its geometry's corner resting at `loc`, if the renderer still has
    /// it.
    fn meanwhile(
        &mut self,
        vk: &VkRenderer,
        key: &ThumbnailOf,
        rounded: bool,
        loc: Point<f64, GlobalLogical>,
    ) -> Option<NodePicture> {
        let (kept, shows, dressing) = shown_meanwhile(&mut self.store, key, rounded)
            .filter(|(kept, ..)| vk.thumbnail_texture(kept.thumbnail.key()).is_some())?;
        thumbnail_picture(&kept, &shows, dressing, loc, key.scale)
    }

    /// The renderer dropped `draws`: the thumbnails they drew are drawn again when next
    /// asked for.
    pub(crate) fn dropped(&mut self, draws: &[koke_render::OffscreenDraw]) {
        self.store.dropped(draws);
    }

    /// Lets go of every thumbnail and every card's choice: no overview mode shows, the
    /// renderer's generation ended, or the session does.
    pub(crate) fn clear(&mut self) {
        self.store.clear();
        self.waited.clear();
        self.undressed.clear();
        self.cards.clear();
        self.pool_wait.clear();
    }

    /// The idle maintenance, before the renderer's caches are swept: while no overview mode
    /// `shows`, it lets go of everything ([`Self::clear`]), so that the thumbnails' images go
    /// back to the pool at the sweep. A frame lets go of them too, but none may come: the last
    /// output went with its mode (F2b-a-6 of the m8 R2 review).
    pub(crate) fn maintain(&mut self, shows: bool) {
        if !shows {
            self.clear();
        }
    }

    /// Whether an overview's pictures that the pool refused wait no more after the pool's
    /// maintenance, which took `returned` images back since the last one ([`PoolWait`]): true
    /// once, at the first maintenance since the refusal that took back more images than the
    /// overview's turns let go.
    pub(crate) fn take_pool_wait(&mut self, returned: usize) -> bool {
        self.pool_wait.take(returned)
    }

    /// How many thumbnails it keeps.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn len(&self) -> usize {
        self.store.len()
    }

    /// What of `window`'s surfaces (the content count of its decorated layer) the thumbnail
    /// it keeps of that layer at `scale` shows, if it keeps one.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn decorated_content(&self, window: &Window, scale: Scale120) -> Option<u64> {
        let key = thumbnail_of(window.clone(), scale, Dressing::Decorated);
        self.store.peek(&key).map(|(_, revision)| revision.content)
    }
}

/// The layer of `window` (decorated with `card`'s pieces if it has some, else raw) as a large
/// card draws it at `scale`, its geometry's corner resting at `loc` (K4'), as `asking` asks
/// for it: the one kept if it shows the window as it is; else, at a turn with room, drawn
/// again for the frame, and if not, what the layer kept of an earlier revision meanwhile. A
/// peek keeps it from nothing (a stood-down card's: the layer goes back to the pool).
fn card_layer(
    vk: &mut VkRenderer,
    layers: &mut WindowLayers,
    window: &Window,
    frame: Option<LayerDecoration<'_>>,
    loc: Point<f64, GlobalLogical>,
    scale: Scale120,
    asking: Asking,
) -> Result<Option<Turn<NodePicture>>, VkSmithayError> {
    let dressing = layer_dressing(frame);
    let keeping = match asking {
        Asking::Turn(_) => Keeping::Keep,
        Asking::Peek => Keeping::Peek,
    };
    let kept = match frame {
        Some(frame) => layers.kept_decorated(vk, window, frame, scale, keeping),
        None => layers.kept(vk, window, scale, keeping),
    };
    let picture = |layer: &WindowLayer| layer_picture(layer, dressing, loc, scale);
    let stale = match kept {
        Some(KeptLayer {
            layer,
            current: true,
        }) => return Ok(Some(Turn::Kept(picture(&layer)))),
        Some(KeptLayer { layer, .. }) => picture(&layer),
        None => None,
    };
    if asking != Asking::Turn(true) {
        return Ok(Some(Turn::Later(stale)));
    }
    let drawn = match frame {
        Some(frame) => layers.decorated_layer(vk, window, frame, scale),
        None => layers.layer(vk, window, scale),
    };
    Ok(match drawn {
        Ok(layer) => layer.map(|layer| Turn::LayerDrawn(picture(&layer))),
        Err(e) => Some(failed(e, stale)),
    })
}

/// A window whose picture a frame asks for: its id if kokeWM decorates it, where its
/// geometry's corner rests, whether the frame shows it, whether it goes first (a card whose
/// window waits in place for it: K6), and, for a WINDOW node's card, the card's key (its
/// node's window's element id) and the smallest local scales its node draws it at
/// ([`CardScales`]).
struct Ask {
    window: Window,
    decorated: Option<WindowId>,
    loc: Point<f64, GlobalLogical>,
    shown: bool,
    first: bool,
    card: Option<(Id, CardScales)>,
}

/// The id of the window `decoration` is of, if kokeWM decorates it.
fn decorated(decoration: Option<&SceneDecoration>) -> Option<WindowId> {
    decoration.map(|d| d.ui.window)
}

/// What a frame's turns gave: each ask's picture (in the asks' order), what was done, the asks
/// whose turn did not come, in the order of the turns, and whether the pool refused an image.
struct Taken<P> {
    pictures: Vec<Option<P>>,
    resolved: Resolved,
    waiting: Vec<usize>,
    refused: bool,
}

/// Takes the turns of `len` asks in `order` ([`turns`]): `turn(at, may_draw)` gives ask
/// `at`'s picture, drawn (again) only while the frame has room for
/// [`NEW_THUMBNAILS_PER_FRAME`] new ones (a thumbnail with its layer and mips, or a large
/// card's layer alone). A turn that fails takes room as one drawn does (it may have drawn a
/// layer first), and the pool's refusal ends the room: the asks after it wait for a later
/// frame instead of asking (and keeping) their layers again, and, as the refusal itself, ask
/// for no frame (D2 (b): a refusal that goes on does not spin the output).
fn take_turns<P: Clone, E: std::fmt::Display>(
    order: Vec<usize>,
    len: usize,
    mut turn: impl FnMut(usize, bool) -> Result<Option<Turn<P>>, E>,
) -> Taken<P> {
    let mut taken = Taken {
        pictures: vec![None; len],
        resolved: Resolved::default(),
        waiting: Vec::new(),
        refused: false,
    };
    let mut room = NEW_THUMBNAILS_PER_FRAME;
    let mut refused_room = false;
    for at in order {
        taken.pictures[at] = match turn(at, room > 0) {
            Ok(Some(Turn::Kept(picture))) => picture,
            Ok(Some(Turn::Drawn(picture))) => {
                room = room.saturating_sub(1);
                taken.resolved.drew = true;
                picture
            }
            Ok(Some(Turn::LayerDrawn(picture))) => {
                room = room.saturating_sub(1);
                taken.resolved.drew_layers = true;
                picture
            }
            Ok(Some(Turn::Later(meanwhile))) => {
                taken.resolved.pending |= !refused_room;
                taken.waiting.push(at);
                meanwhile
            }
            Ok(Some(Turn::Failed {
                meanwhile,
                by_the_pool,
            })) => {
                taken.refused |= by_the_pool;
                refused_room |= by_the_pool;
                room = if by_the_pool {
                    0
                } else {
                    room.saturating_sub(1)
                };
                meanwhile
            }
            Ok(None) => None,
            Err(e) => {
                tracing::debug!(%e, "a window of an overview mode has no thumbnail");
                None
            }
        };
    }
    taken
}

/// The asks of `declared`'s windows drawn from pictures, nearest node first, each node's
/// windows front to back (the order [`Thumbnails::resolve_declared`] gives them back in), on
/// `out`: a window is shown when the part of its geometry within its node's clip maps into the
/// output; it rests where its surface tree is drawn in place ([`snapped_corner`]); a WINDOW
/// node's card is measured over that rest and over its clip ([`CardScales`]).
fn declared_asks(declared: &SceneDeclared, out: &OutputFrame) -> Vec<Ask> {
    let k = out.scale().as_f64();
    let area = out.logical_rect().to_f64();
    let output = Size::new(area.width() * k, area.height() * k)
        .ok()
        .map(Rect::<f64, OutputPhysical>::from_size);
    let mut asks = Vec::new();
    for node in &declared.nodes {
        let NodeContent::Thumbnails { windows, card, .. } = &node.content else {
            continue;
        };
        for w in windows {
            let size = w.window.geometry().size;
            let loc = snapped_corner(&w.window, w.loc, out);
            let rest = Rect::<f64, OutputPhysical>::from_edges(
                (loc.x() - area.left()) * k,
                (loc.y() - area.top()) * k,
                (loc.x() - area.left() + f64::from(size.w)) * k,
                (loc.y() - area.top() + f64::from(size.h)) * k,
            )
            .ok();
            let shown = rest
                .and_then(|rest| rest.intersection(&node.clip))
                .and_then(|part| node.map.project(part).ok())
                .zip(output)
                .is_some_and(|(drawn, output)| drawn.bounds().intersects(&output));
            let card = (*card).then(|| (w.id.clone(), CardScales::of(&node.map, rest, node.clip)));
            asks.push(Ask {
                window: w.window.clone(),
                decorated: decorated(w.decoration.as_ref()),
                loc,
                shown,
                first: w.hides_in_place,
                card,
            });
        }
    }
    asks
}

/// Where the corner of `window`'s geometry is drawn on `out` when it rests at `loc`
/// ([`geometry_corner_on`]), so that a picture resting there samples its window where the
/// window itself is drawn. `loc` itself if it cannot be snapped.
fn snapped_corner(
    window: &Window,
    loc: Point<f64, GlobalLogical>,
    out: &OutputFrame,
) -> Point<f64, GlobalLogical> {
    geometry_corner_on(window, loc, out).map_or(loc, |corner| out.physical_to_global(corner))
}

/// The pixel of `out` (its physical px) at whose corner the corner of `window`'s geometry is
/// drawn when it rests at `loc`: on the output's pixel grid, as its surface tree is drawn in
/// place (its origin snapped: `elements::scene::tree_origin_at`; D5), the geometry where the
/// window's layers place it in the tree (`layer_geometry`). A picture of the window resting at
/// `loc` shows its geometry from there, as large as its layer's (a WINDOW card's clip: F3-3).
pub(crate) fn geometry_corner_on(
    window: &Window,
    loc: Point<f64, GlobalLogical>,
    out: &OutputFrame,
) -> Result<Point<i32, OutputPhysical>, GeomError> {
    let tree = tree_origin_at(window, loc, out)?;
    let geometry = layer_geometry(window.geometry(), out.scale());
    let at = |tree: i32, corner: i32| tree.checked_add(corner).ok_or(GeomError::Overflow);
    Ok(Point::new(
        at(tree.x, geometry.loc.x)?,
        at(tree.y, geometry.loc.y)?,
    ))
}

/// How a thumbnail waits for its turn: whether it goes `first` (a card whose window the mode
/// hides or dims in place once it has its picture: K6's picture gate), whether the frame shows
/// it, and where it was in the line of those that waited at the last frame (`None`: it did not
/// wait).
#[derive(Copy, Clone, Debug)]
struct Waits {
    first: bool,
    shown: bool,
    waited: Option<usize>,
}

/// The turns of thumbnails, each told as it [`Waits`]: the indices of those that go first,
/// then those shown, then the others; in each, those that waited first, in the line's order
/// (first in, first out); else in their order.
fn turns(thumbnails: impl Iterator<Item = Waits>) -> Vec<usize> {
    let mut order: Vec<(usize, Waits)> = thumbnails.enumerate().collect();
    order.sort_by_key(|&(at, w)| (!w.first, !w.shown, w.waited.unwrap_or(usize::MAX), at));
    order.into_iter().map(|(at, _)| at).collect()
}

/// Whether `miniature`'s geometry, mapped as the mode draws it, reaches into `area`.
fn shows_in(miniature: &SceneMiniature, area: &Rect<f64, GlobalLogical>) -> bool {
    let size = miniature.window.geometry().size;
    let k = miniature.scale;
    let corner = Point::new(
        miniature.loc.x() * k + miniature.offset.x(),
        miniature.loc.y() * k + miniature.offset.y(),
    );
    Size::new(f64::from(size.w) * k, f64::from(size.h) * k)
        .ok()
        .and_then(|size| Rect::new(corner, size).ok())
        .is_some_and(|drawn| drawn.intersects(area))
}

/// `kept` as a frame draws it: it shows the window's surfaces (and its decoration, if it is
/// `dressing`'s decorated layer) as of `revision`, their geometry's corner resting at `loc` on
/// an output of `scale`.
fn thumbnail_picture(
    kept: &Kept,
    revision: &LayerRevision,
    dressing: Dressing,
    loc: Point<f64, GlobalLogical>,
    scale: Scale120,
) -> Option<NodePicture> {
    Some(NodePicture::Thumbnail(SceneThumbnail {
        key: kept.thumbnail.key(),
        rest: rest_of(kept.rect, kept.geometry, loc, scale)?,
        revision: revision_count(revision, dressing),
        decodes: kept.decodes.clone(),
        names: kept.names.clone(),
    }))
}

/// `layer` as a large card draws it (K4'): it shows the window's surfaces (and its decoration,
/// if it is `dressing`'s decorated layer) as of its revision, resting as a thumbnail of it
/// would ([`rest_of`]), its contents filling the top-left `rect.size` of its image (D10 (a)).
fn layer_picture(
    layer: &WindowLayer,
    dressing: Dressing,
    loc: Point<f64, GlobalLogical>,
    scale: Scale120,
) -> Option<NodePicture> {
    Some(NodePicture::Layer(SceneCardLayer {
        texture: Rc::new(layer.image.texture().clone()),
        contents: (layer.rect.size.w, layer.rect.size.h),
        rest: rest_of(layer.rect, layer.geometry, loc, scale)?,
        revision: revision_count(&layer.revision, dressing),
        decodes: layer.decodes.clone(),
        names: layer.names.clone(),
    }))
}

/// Where a thumbnail of a layer covering `rect` rests on the desktop, `rect` and the window's
/// `geometry` lying in its surface tree's physical space at `scale`, the geometry's corner
/// resting at `loc`: a decorated layer's band rests on the window's frame rectangle around it.
fn rest_of(
    rect: Rectangle<i32, Physical>,
    geometry: Rectangle<i32, Physical>,
    loc: Point<f64, GlobalLogical>,
    scale: Scale120,
) -> Option<Rect<f64, GlobalLogical>> {
    let k = scale.as_f64();
    let at = |physical: i32, rest: f64, corner: i32| rest + f64::from(physical - corner) / k;
    let size = Size::new(f64::from(rect.size.w) / k, f64::from(rect.size.h) / k).ok()?;
    let origin = Point::new(
        at(rect.loc.x, loc.x(), geometry.loc.x),
        at(rect.loc.y, loc.y(), geometry.loc.y),
    );
    Rect::new(origin, size).ok()
}

/// A count that changes with `revision` and with what the thumbnail copies (`dressing`), for
/// the commits of the planes that draw it.
fn revision_count(revision: &LayerRevision, dressing: Dressing) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (
        revision.content,
        revision.geometry,
        revision.composition,
        revision.device,
        dressing,
    )
        .hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use koke_geom::{Affine2, Homography, OutputPhysical, Point, Rect, Scale120, Size};
    use koke_render::RenderError;
    use smithay::utils::Rectangle;

    use super::{
        Asking, CardScales, Cards, Dressing, LAYER_FROM, NEW_THUMBNAILS_PER_FRAME, Picture,
        PoolWait, THUMBNAIL_BELOW, ThumbnailOf, Thumbnails, Turn, Waits, card_turn,
        refused_by_the_pool, rest_of, revision_count, shown_meanwhile, smallest_scale, take_turns,
        thumbnail_of, turns, wanted,
    };
    use crate::vk_smithay::VkSmithayError;
    use crate::vk_smithay::layer_store::{LayerRevision, LayerStore};

    /// T3.1 (judgment-log 142): a card is copied from its window's decorated layer only when
    /// its pieces draw something in an image and its surfaces need no adaptation: not without
    /// pieces, not for a window whose colors need adaptation (an HDR or PQ client), not for
    /// pieces of glass alone (a layer has no backdrop to blur).
    #[cfg(feature = "testkit")]
    #[test]
    fn a_card_is_copied_from_its_decorated_layer_only_when_its_window_can_be_dressed() {
        use std::rc::Rc;

        use super::dressing;
        use crate::app::ui::paint::cards::CardPieces;
        use crate::app::ui::paint::testing::glassy_pieces;
        use crate::elements::ui::UiPiece;

        let pieces = glassy_pieces(
            crate::wm::WindowId::from_parts(1, 0),
            (64, 48),
            Scale120::ONE,
        );
        assert!(pieces.iter().any(|p| matches!(p, UiPiece::Glass(_))));
        assert!(pieces.iter().any(|p| matches!(p, UiPiece::Shape { .. })));
        let glass_alone: Vec<_> = (pieces.iter())
            .filter(|p| matches!(p, UiPiece::Glass(_)))
            .cloned()
            .collect();
        let card = |pieces: Vec<UiPiece<_>>| CardPieces::new(Rc::new(pieces), (0, 0).into());
        assert_eq!(
            dressing(Some(&card(pieces.clone())), true),
            Dressing::Decorated
        );
        assert_eq!(dressing::<()>(None, true), Dressing::Raw, "no pieces");
        assert_eq!(
            dressing(Some(&card(Vec::new())), true),
            Dressing::Raw,
            "none made"
        );
        assert_eq!(
            dressing(Some(&card(pieces.clone())), false),
            Dressing::Raw,
            "colors that need adaptation"
        );
        let rounded =
            card(pieces).with_client_radii(crate::elements::effect::Radii([0.0, 0.0, 7.0, 7.0]));
        assert_eq!(dressing(Some(&rounded), false), Dressing::RoundedClient);
        assert_eq!(
            dressing(Some(&card(glass_alone)), true),
            Dressing::Raw,
            "glass alone"
        );
    }

    /// T3.1's switch (review finding 6 of judgment-log 142): a window's raw and decorated
    /// thumbnails of the same revision (equal counts and sizes) are never taken for each
    /// other: a decorated ask after a raw one finds no current image (the store gives none of
    /// its key: what shows meanwhile is [`shown_meanwhile`]'s, F7 of judgment-log 142.10),
    /// and the planes that draw them draw again.
    #[test]
    fn a_raw_and_a_decorated_thumbnail_are_never_taken_for_each_other() {
        let revision = LayerRevision {
            content: 3,
            geometry: ((64, 48), 120),
            composition: 0,
            device: 1,
        };
        let mut store: LayerStore<ThumbnailOf<u32>, u32, u32> = LayerStore::default();
        let raw = thumbnail_of(7, Scale120::ONE, Dressing::Raw);
        let decorated = thumbnail_of(7, Scale120::ONE, Dressing::Decorated);
        store.drawing(raw.clone(), 1, revision, 10);
        assert_eq!(store.current(&raw, &revision), Some(1));
        assert_eq!(
            store.current(&decorated, &revision),
            None,
            "a decorated ask draws its own"
        );
        assert_eq!(store.shown(&decorated), None, "nor gives it for its key");
        assert_ne!(
            revision_count(&revision, Dressing::Raw),
            revision_count(&revision, Dressing::Decorated),
        );
    }

    /// T3.2 (judgment-log 142): a decorated layer's thumbnail (its box the window's geometry
    /// grown by its insets, at 2: 3, 28, 3 and 3 logical px) rests on the window's frame
    /// rectangle, its band above and beside the geometry's corner.
    #[test]
    fn a_decorated_thumbnail_rests_with_its_band_on_the_frame() {
        let scale = Scale120::from_wire(240).expect("a scale");
        let geometry = Rectangle::new((10, 20).into(), (128, 96).into());
        let rect = Rectangle::new((10 - 6, 20 - 56).into(), (128 + 12, 96 + 62).into());
        let rest = rest_of(rect, geometry, Point::new(100.0, 200.0), scale);
        let frame = Rect::new(
            Point::new(100.0 - 3.0, 200.0 - 28.0),
            Size::new(64.0 + 6.0, 48.0 + 31.0).expect("a size"),
        )
        .expect("a rectangle");
        assert_eq!(rest, Some(frame));
        assert_eq!(
            rest_of(geometry, geometry, Point::new(100.0, 200.0), scale),
            Some(
                Rect::new(
                    Point::new(100.0, 200.0),
                    Size::new(64.0, 48.0).expect("a size")
                )
                .expect("a rectangle")
            ),
            "a raw layer of the geometry alone rests on it"
        );
    }

    /// The turns of `n` thumbnails, all shown, when `waited` (indices, in the order they
    /// came to wait) waited at the last frame.
    fn shown_turns(n: usize, waited: &[usize]) -> Vec<usize> {
        turns((0..n).map(|i| waits(false, true, waited.iter().position(|&w| w == i))))
    }

    fn waits(first: bool, shown: bool, waited: Option<usize>) -> Waits {
        Waits {
            first,
            shown,
            waited,
        }
    }

    /// The most frames a window of `n` waits for its turn (counting the frame that draws
    /// it) over `frames` frames, every window shown and changing at every frame: a frame
    /// draws [`NEW_THUMBNAILS_PER_FRAME`] in its turns' order, and the others wait.
    fn longest_wait(n: usize, frames: usize) -> usize {
        let mut waited: Vec<usize> = Vec::new();
        let mut since = vec![0; n];
        let mut longest = 0;
        for _ in 0..frames {
            let order = shown_turns(n, &waited);
            let (drawn, waiting) = order.split_at(NEW_THUMBNAILS_PER_FRAME.min(n));
            for waiting in &mut since {
                *waiting += 1;
                longest = longest.max(*waiting);
            }
            for &at in drawn {
                since[at] = 0;
            }
            waited = waiting.to_vec();
        }
        longest
    }

    /// CP-M4-R1 S2-1 (= S1-2): the windows that waited take their turns in the order they
    /// came to wait (first in, first out), so that with every window shown and changing at
    /// every frame, each is drawn at least once every ceil(n / 6) frames, however many there
    /// are (by the order alone, the 13th waited for ever behind the first six).
    #[test]
    fn every_window_takes_its_turn_within_ceil_n_over_the_frames_budget() {
        for n in [1usize, 6, 7, 12, 13, 20, 31] {
            let bound = n.div_ceil(NEW_THUMBNAILS_PER_FRAME);
            assert_eq!(longest_wait(n, 12 * bound + 6), bound, "{n} windows");
        }
    }

    /// J-1163's cut starves no thumbnail: those shown come first, and among them, as among
    /// the others, those that waited at the last frame, in the order they came to wait; else
    /// the order they came in.
    #[test]
    fn the_thumbnails_that_waited_take_their_turn_first() {
        let order = turns(
            [
                (true, None),
                (false, Some(1)),
                (true, Some(3)),
                (false, None),
                (true, None),
                (true, Some(2)),
                (false, Some(0)),
            ]
            .into_iter()
            .map(|(shown, waited)| waits(false, shown, waited)),
        );
        assert_eq!(order, [5, 2, 0, 4, 6, 1, 3]);
    }

    /// T-K6.5 (judgment-log 142.7): the cards whose windows wait in place for their pictures
    /// (K6's picture gate) take the frame's first turns, before every other thumbnail shown;
    /// among them, and among the others, the turns go as before (those that waited first).
    #[test]
    fn windows_drawn_in_place_take_the_first_turns() {
        let order = turns(
            [
                waits(false, true, Some(0)),
                waits(true, true, None),
                waits(false, true, None),
                waits(true, true, Some(1)),
                waits(true, false, None),
                waits(false, false, None),
            ]
            .into_iter(),
        );
        assert_eq!(order, [3, 1, 4, 0, 2, 5]);
    }

    /// O2 (and today's modes): a frame draws at most [`NEW_THUMBNAILS_PER_FRAME`] new
    /// thumbnails whoever asks (a declared mode's nodes all share it): of eight to draw after
    /// one kept, six are drawn in the turns' order, the two others wait in it, and the frame
    /// has some pending; a kept one takes no room.
    #[test]
    fn a_frame_draws_at_most_six_new_thumbnails() {
        let mut drawn = Vec::new();
        let order = vec![8, 0, 1, 2, 3, 4, 5, 6, 7];
        let taken = take_turns::<(), String>(order, 9, |at, may_draw| {
            Ok(Some(if at == 8 {
                Turn::Kept(None)
            } else if may_draw {
                drawn.push(at);
                Turn::Drawn(None)
            } else {
                Turn::Later(None)
            }))
        });
        assert_eq!(drawn, [0, 1, 2, 3, 4, 5]);
        assert_eq!(taken.waiting, [6, 7]);
        assert!(taken.resolved.drew && taken.resolved.pending);
        assert_eq!(taken.pictures.len(), 9);
    }

    /// T-K4.1 (judgment-log 142.6, K4'): a card drawn large takes its window's own layer: from
    /// a smallest local scale of 0.6 on, and it keeps it down to 0.5 (hysteresis: below it the
    /// thumbnail again, which it keeps up to 0.6); each card by its own key (a new card starts
    /// on its thumbnail), until no mode shows.
    #[test]
    fn a_card_drawn_large_takes_its_windows_layer() {
        use Picture::{Layer, Thumbnail};
        assert_eq!((LAYER_FROM, THUMBNAIL_BELOW), (0.6, 0.5));
        let mut now = Thumbnail;
        for (scale, then) in [
            (0.3, Thumbnail),
            (0.59, Thumbnail),
            (0.6, Layer),
            (1.0, Layer),
            (0.55, Layer),
            (0.5, Layer),
            (0.499, Thumbnail),
            (0.59, Thumbnail),
            (0.65, Layer),
        ] {
            now = wanted(now, scale);
            assert_eq!(now, then, "at {scale}");
        }
        let mut cards: Cards<u32> = Cards::default();
        cards.shown(1, Layer);
        cards.shown(2, Thumbnail);
        assert_eq!(
            cards.want(&1, 0.55),
            Layer,
            "a large card stays on its layer"
        );
        assert_eq!(
            cards.want(&2, 0.55),
            Thumbnail,
            "a small one on its thumbnail"
        );
        assert_eq!(
            cards.want(&3, 0.55),
            Thumbnail,
            "a new one starts on its thumbnail"
        );
        cards.shown(1, Thumbnail);
        cards.shown(2, Layer);
        assert_eq!(cards.want(&1, 0.55), Thumbnail);
        assert_eq!(cards.want(&2, 0.55), Layer, "each by its own key");
        cards.clear();
        assert_eq!(cards.want(&2, 0.55), Thumbnail, "none once no mode shows");
    }

    /// A rectangle of the output's physical space.
    fn physical(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, OutputPhysical> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
    }

    /// T-K4.1's turned card (D1 of judgment-log 142.1, J-10713): a card's scale is the smallest
    /// local scale of its node's map over its window's rest (the smaller singular value of the
    /// map's Jacobian, the least of the four corners), not its quad's size: a uniform scale of
    /// 0.65 is 0.65 everywhere (moved or turned in the plane alike), a squeeze its smaller
    /// axis, and a card turned in depth whose near edge is at 0.65 and far edge at 0.43 tall
    /// (its far side also foreshortened across) is below 0.5 on its far side: the thumbnail,
    /// not the layer sampled past 2:1 without mips there.
    #[test]
    fn a_turned_card_is_measured_on_its_far_side() {
        let rest = physical(100.0, 50.0, 800.0, 600.0);
        let uniform = Affine2::scaling(0.65, 0.65)
            .then(&Affine2::translation(40.0, 30.0))
            .homography();
        assert!((smallest_scale(&uniform, rest) - 0.65).abs() < 1e-9);
        let turned_in_plane = Affine2::scaling(0.8, 0.8)
            .then(&Affine2::rotation(30f64.to_radians()))
            .homography();
        assert!((smallest_scale(&turned_in_plane, rest) - 0.8).abs() < 1e-9);
        let squeezed = Affine2::scaling(0.9, 0.55).homography();
        assert!((smallest_scale(&squeezed, rest) - 0.55).abs() < 1e-9);
        assert_eq!(smallest_scale(&Homography::identity(), rest), 1.0);

        // x' = a·x / w, y' = a·y / w with w = 1 + g·(x - 100): 0.65 at the rest's left edge,
        // 0.43 tall at its right (w = 0.65 / 0.43 there).
        let a = 0.65;
        let g = (a / 0.43 - 1.0) / 800.0;
        let turned = Homography::<OutputPhysical, OutputPhysical>::from_rows([
            [a, 0.0, 0.0],
            [0.0, a, 0.0],
            [g, 0.0, 1.0 - 100.0 * g],
        ]);
        let near = turned
            .map(Point::new(100.0, 350.0))
            .and_then(|p| Ok((p, turned.map(Point::new(100.0, 351.0))?)))
            .map(|(p, q)| q.y() - p.y())
            .expect("maps");
        assert!(
            (near - 0.65).abs() < 1e-3,
            "the near edge is 0.65 tall: {near}"
        );
        let scale = smallest_scale(&turned, rest);
        assert!(
            scale < THUMBNAIL_BELOW && scale > 0.2,
            "the far side's scale: {scale}"
        );
        assert_eq!(wanted(Picture::Thumbnail, scale), Picture::Thumbnail);
        assert_eq!(wanted(Picture::Layer, scale), Picture::Thumbnail);
    }

    /// F2b-a-4 of the m8 R2 review: a decorated card draws its frame's band and borders from
    /// its layer too, so K4' measures it over its clip (its frame where its picture shows it),
    /// a plain or rounded one over its window's rest. A card turned back (its top farther) so
    /// that its geometry is drawn at 0.6 and more but the band above it, farther still, below
    /// 0.5 takes its layer when its picture is plain and keeps its thumbnail when decorated.
    #[test]
    fn a_decorated_card_is_measured_over_its_band() {
        let rest = physical(-32.0, 130.0, 64.0, 40.0);
        let clip = physical(-35.0, 100.0, 70.0, 73.0);
        // x' = a·x / w, y' = a·y / w with w = 9.5 − 0.05·y: 1 at the rest's bottom, 3 at its
        // top and 4.5 at the band's.
        let map = Homography::<OutputPhysical, OutputPhysical>::from_rows([
            [1.9, 0.0, 0.0],
            [0.0, 1.9, 0.0],
            [0.0, -0.05, 9.5],
        ]);
        let geometry = smallest_scale(&map, rest);
        let band = smallest_scale(&map, clip);
        assert!(
            geometry >= LAYER_FROM && band < THUMBNAIL_BELOW,
            "the geometry at {geometry}, the band at {band}"
        );
        let scales = CardScales::of(&map, Some(rest), clip);
        for plain in [Dressing::Raw, Dressing::RoundedClient] {
            assert_eq!(
                wanted(Picture::Thumbnail, scales.at(plain)),
                Picture::Layer,
                "{plain:?}: its layer"
            );
        }
        assert_eq!(
            wanted(Picture::Thumbnail, scales.at(Dressing::Decorated)),
            Picture::Thumbnail,
            "decorated: its thumbnail"
        );
        assert_eq!(
            CardScales::of(&map, None, clip).at(Dressing::Raw),
            0.0,
            "not placed"
        );
    }

    /// T-K4.4 (D10 (f) of judgment-log 142.1, J-10722): a card crossing the line never goes
    /// without a picture: it switches only once the picture it goes to is current (kept, or
    /// drawn for the frame when the frame has room); meanwhile it shows the one it had, as it
    /// is (asked without a draw). Its layer at the crossing up, its thumbnail at the crossing
    /// down; a card that does not switch takes its own turn; a switch the pool refuses keeps
    /// what it showed, shows it meanwhile (judgment-log 142.10: the part-2 reader's M1) and
    /// tells the refusal.
    #[test]
    fn a_card_crossing_the_line_never_goes_without_a_picture() {
        use Picture::{Layer, Thumbnail};
        // The layer not drawn yet, the thumbnail kept; no room.
        let turn = |picture: Picture, asking: Asking| -> Result<Option<Turn<&str>>, String> {
            Ok(Some(match (picture, asking) {
                (Layer, Asking::Turn(true)) => Turn::LayerDrawn(Some("layer")),
                (Layer, _) => Turn::Later(None),
                (Thumbnail, _) => Turn::Kept(Some("thumbnail")),
            }))
        };
        let (up, shows) = card_turn(Thumbnail, Layer, false, false, turn);
        assert_eq!(
            up,
            Ok(Some(Turn::Later(Some("thumbnail")))),
            "no room: the thumbnail meanwhile, and the layer later"
        );
        assert_eq!(shows, Thumbnail);
        let (up, shows) = card_turn(Thumbnail, Layer, true, false, turn);
        assert_eq!(up, Ok(Some(Turn::LayerDrawn(Some("layer")))));
        assert_eq!(shows, Layer, "switched once its layer is drawn");

        // Down: the thumbnail forgotten while the layer showed, the layer kept; no room.
        let turn = |picture: Picture, asking: Asking| -> Result<Option<Turn<&str>>, String> {
            Ok(Some(match (picture, asking) {
                (Thumbnail, Asking::Turn(true)) => Turn::Drawn(Some("thumbnail")),
                (Thumbnail, _) => Turn::Later(None),
                (Layer, _) => Turn::Kept(Some("layer")),
            }))
        };
        let (down, shows) = card_turn(Layer, Thumbnail, false, false, turn);
        assert_eq!(down, Ok(Some(Turn::Later(Some("layer")))));
        assert_eq!(shows, Layer);
        let (down, shows) = card_turn(Layer, Thumbnail, true, false, turn);
        assert_eq!(down, Ok(Some(Turn::Drawn(Some("thumbnail")))));
        assert_eq!(shows, Thumbnail);

        // No switch: its own turn, whatever it gives.
        let (same, shows) = card_turn(Layer, Layer, false, false, turn);
        assert_eq!(same, Ok(Some(Turn::Kept(Some("layer")))));
        assert_eq!(shows, Layer);

        // A switch the pool refuses: the picture it had meanwhile, the refusal told, and the
        // card stays where it was.
        let refused = |picture: Picture, _: Asking| -> Result<Option<Turn<&str>>, String> {
            Ok(Some(match picture {
                Layer => Turn::Failed {
                    meanwhile: None,
                    by_the_pool: true,
                },
                Thumbnail => Turn::Kept(Some("thumbnail")),
            }))
        };
        let (up, shows) = card_turn(Thumbnail, Layer, true, false, refused);
        assert_eq!(
            up,
            Ok(Some(Turn::Failed {
                meanwhile: Some("thumbnail"),
                by_the_pool: true
            }))
        );
        assert_eq!(shows, Thumbnail);
    }

    /// T-K4.6 (judgment-log 142.10; the part-2 reader's M1): a stood-down card that showed its
    /// layer peeks at it while its thumbnail waits or the pool refuses it: it keeps showing it,
    /// and nothing keeps it from going back to the pool; outside the stand-down the layer it
    /// leaves is asked as it is (kept).
    #[test]
    fn a_stood_down_card_peeks_at_the_layer_it_leaves() {
        use Picture::{Layer, Thumbnail};
        for (thumbnail, what) in [
            (
                Turn::Failed {
                    meanwhile: None,
                    by_the_pool: true,
                },
                "refused",
            ),
            (Turn::Later(None), "waits"),
        ] {
            let mut asked = Vec::new();
            let (turn, shows) = card_turn(Layer, Thumbnail, true, true, |picture, asking| {
                asked.push((picture, asking));
                Ok::<_, String>(Some(match picture {
                    Thumbnail => thumbnail.clone(),
                    Layer => Turn::Kept(Some("its layer")),
                }))
            });
            assert_eq!(
                asked,
                [(Thumbnail, Asking::Turn(true)), (Layer, Asking::Peek)],
                "{what}: its layer peeked at"
            );
            assert_eq!(
                turn.ok().flatten().and_then(Turn::picture),
                Some("its layer"),
                "{what}: it shows its layer meanwhile"
            );
            assert_eq!(shows, Layer, "{what}");
        }
        let mut asked = Vec::new();
        let _ = card_turn(Layer, Thumbnail, false, false, |picture, asking| {
            asked.push((picture, asking));
            Ok::<_, String>(Some(Turn::<&str>::Later(None)))
        });
        assert_eq!(
            asked,
            [
                (Thumbnail, Asking::Turn(false)),
                (Layer, Asking::Turn(false))
            ],
            "outside the stand-down the layer is kept"
        );
    }

    /// T-K4.7 (judgment-log 142.10; the part-2 reader's M1 and i1): the pool's refusal ends the
    /// frame's turns (the asks after it wait, as at a full frame: none asks its layer again
    /// within the frame, and none asks for a frame, as the refusal does not), and a turn that
    /// fails takes a turn as one drawn does (it may have drawn its layer before its image was
    /// refused).
    #[test]
    fn a_pool_refusal_ends_the_frames_turns() {
        let mut asked = Vec::new();
        let taken = take_turns::<&str, String>(vec![2, 0, 1], 3, |at, may_draw| {
            asked.push((at, may_draw));
            Ok(Some(match (at, may_draw) {
                (2, _) => Turn::Failed {
                    meanwhile: Some("as it was"),
                    by_the_pool: true,
                },
                (_, true) => Turn::Drawn(Some("drawn")),
                (_, false) => Turn::Later(Some("meanwhile")),
            }))
        });
        assert_eq!(asked, [(2, true), (0, false), (1, false)]);
        assert!(
            taken.refused && !taken.resolved.pending,
            "the refusal and the asks it stopped ask for no frame"
        );
        assert_eq!(
            taken.pictures,
            [Some("meanwhile"), Some("meanwhile"), Some("as it was")]
        );
        assert_eq!(taken.waiting, [0, 1]);

        let mut tried = 0;
        let _ = take_turns::<(), String>((0..8).collect(), 8, |_, may_draw| {
            Ok(Some(if may_draw {
                tried += 1;
                Turn::Failed {
                    meanwhile: None,
                    by_the_pool: false,
                }
            } else {
                Turn::Later(None)
            }))
        });
        assert_eq!(tried, NEW_THUMBNAILS_PER_FRAME, "a failure takes a turn");
    }

    /// F7 of the part-1 reader (judgment-log 142.10): while a window's thumbnail of one
    /// dressing has no image (its dressing flipped: an HDR video started, it went fullscreen),
    /// the one of its other dressing shows meanwhile, as it was (its own dressing's rest and
    /// count), never as the current one.
    #[test]
    fn the_other_dressing_shows_meanwhile() {
        let revision = LayerRevision {
            content: 3,
            geometry: ((64, 48), 120),
            composition: 0,
            device: 1,
        };
        let mut store: LayerStore<ThumbnailOf<u32>, u32, u32> = LayerStore::default();
        let raw = thumbnail_of(7, Scale120::ONE, Dressing::Raw);
        let decorated = thumbnail_of(7, Scale120::ONE, Dressing::Decorated);
        assert_eq!(
            shown_meanwhile(&mut store, &decorated, false),
            None,
            "none yet"
        );
        store.drawing(raw.clone(), 1, revision, 10);
        assert_eq!(
            shown_meanwhile(&mut store, &decorated, false),
            Some((1, revision, Dressing::Raw)),
            "the raw one meanwhile"
        );
        assert_eq!(
            store.current(&decorated, &revision),
            None,
            "never as current"
        );
        store.drawing(decorated.clone(), 2, revision, 11);
        assert_eq!(
            shown_meanwhile(&mut store, &decorated, false),
            Some((2, revision, Dressing::Decorated)),
            "its own once it has one"
        );
        let other = thumbnail_of(8, Scale120::ONE, Dressing::Decorated);
        assert_eq!(
            shown_meanwhile(&mut store, &other, false),
            None,
            "another window's never"
        );
    }

    /// UB4-9: while a rounded window's thumbnail waits for its turn (its own dressing has no
    /// image yet: its corners just rounded, or the pool refuses it), its raw thumbnail, whose
    /// corners nothing cuts, never shows meanwhile, whichever dressing it waits for; its other
    /// cut dressing does, and so does its own old image once it has one (J-10877). A square
    /// window's raw one still does (F7).
    #[test]
    fn a_rounded_windows_raw_thumbnail_never_shows_meanwhile() {
        let revision = LayerRevision {
            content: 3,
            geometry: ((64, 48), 120),
            composition: 0,
            device: 1,
        };
        let mut store: LayerStore<ThumbnailOf<u32>, u32, u32> = LayerStore::default();
        let raw = thumbnail_of(7, Scale120::ONE, Dressing::Raw);
        let rounded = thumbnail_of(7, Scale120::ONE, Dressing::RoundedClient);
        let decorated = thumbnail_of(7, Scale120::ONE, Dressing::Decorated);
        store.drawing(raw, 1, revision, 10);
        assert_eq!(
            shown_meanwhile(&mut store, &rounded, true),
            None,
            "its rounded client waits: not the raw one"
        );
        assert_eq!(
            shown_meanwhile(&mut store, &decorated, true),
            None,
            "its rounded decorated layer waits: not the raw one"
        );
        assert_eq!(
            shown_meanwhile(&mut store, &decorated, false),
            Some((1, revision, Dressing::Raw)),
            "a square window's raw one meanwhile (F7)"
        );
        store.drawing(decorated, 2, revision, 11);
        assert_eq!(
            shown_meanwhile(&mut store, &rounded, true),
            Some((2, revision, Dressing::Decorated)),
            "its other cut dressing meanwhile"
        );
        let older = LayerRevision {
            content: 2,
            ..revision
        };
        store.drawing(rounded.clone(), 3, older, 12);
        assert_eq!(
            shown_meanwhile(&mut store, &rounded, true),
            Some((3, older, Dressing::RoundedClient)),
            "its own old image (J-10877)"
        );
    }

    /// T-K4.5 (D2 (a) and (b) of judgment-log 142.1, J-10714): a refused layer sends the open's
    /// cards back to thumbnails: a frame whose turns met the pool's refusal of an image says
    /// so and keeps the refused ask's last picture (as one that waits); the cards' choices then
    /// stand down (told once), every card wanting its thumbnail at any scale, until no mode
    /// shows. Only the pool's budget is a refusal.
    #[test]
    fn a_refused_layer_sends_the_opens_cards_back_to_thumbnails() {
        use Picture::{Layer, Thumbnail};
        let taken = take_turns::<&str, String>(vec![0, 1], 2, |at, _| {
            Ok(Some(match at {
                0 => Turn::Failed {
                    meanwhile: Some("its layer as it was"),
                    by_the_pool: true,
                },
                _ => Turn::Kept(Some("a thumbnail")),
            }))
        });
        assert!(taken.refused, "the frame tells the refusal");
        assert_eq!(
            taken.pictures,
            [Some("its layer as it was"), Some("a thumbnail")]
        );
        assert!(!taken.resolved.pending, "a refusal asks for no frames");
        let failed = take_turns::<&str, String>(vec![0], 1, |_, _| {
            Ok(Some(Turn::Failed {
                meanwhile: Some("kept"),
                by_the_pool: false,
            }))
        });
        assert!(!failed.refused, "another failure is no refusal");

        let mut cards: Cards<u32> = Cards::default();
        cards.shown(1, Layer);
        cards.shown(2, Layer);
        assert!(cards.refused(), "told the first time");
        assert!(!cards.refused(), "and only then");
        for key in [1, 2, 3] {
            assert_eq!(cards.want(&key, 1.0), Thumbnail, "card {key} goes back");
        }
        cards.clear();
        assert!(cards.refused(), "once more after no mode showed");
        cards.clear();
        cards.shown(1, Layer);
        assert_eq!(
            cards.want(&1, 1.0),
            Layer,
            "it stands up again once no mode shows"
        );

        let over = VkSmithayError::Render(RenderError::OverBudget {
            needed: 70_778_880,
            budget: 1 << 30,
            in_use: 1_044_643_840,
        });
        assert!(refused_by_the_pool(&over));
        assert!(!refused_by_the_pool(&VkSmithayError::InvalidSize));
    }

    /// F2b-a-1 of the m8 R2 review (J-10881): a refusal marks the overview's wait for the pool;
    /// the pool's maintenance that next takes images back (returns made idle, or let go) takes
    /// it, once; one that takes none back (new returns alone, an idle image let go: the pool
    /// counts neither) keeps it; no mode showing drops it; without a refusal nothing waits.
    /// W7C-R3-2: a maintenance that took one image back while another came back to it (the
    /// returning count unchanged) counts one, and ends the wait.
    #[test]
    fn a_refused_overview_waits_once_for_the_pool_to_give_images_back() {
        let mut wait = PoolWait::default();
        assert!(!wait.take(1), "no refusal, no wait");
        wait.refused();
        assert!(!wait.take(0), "nothing taken back: it still waits");
        assert!(wait.take(1), "an image back: it ends");
        assert!(!wait.take(1), "once");
        wait.refused();
        assert!(wait.take(2), "returns let go are back too");
        wait.refused();
        wait.clear();
        assert!(!wait.take(1), "no mode shows");
    }

    /// W7C-R3-1: an image that the overview's own turn leased and let go (a thumbnail's image,
    /// then its layer refused) comes back at the next maintenance, and is no room the refusal
    /// waits for: the wait ends only when more images come back than the turns let go since
    /// the last maintenance.
    #[test]
    fn the_images_a_refused_overview_let_go_do_not_end_its_wait() {
        let mut wait = PoolWait::default();
        wait.refused();
        wait.let_go_of(1);
        assert!(!wait.take(1), "its own image back: it still waits");
        wait.let_go_of(1);
        assert!(wait.take(2), "another image back with its own: it ends");
        wait.refused();
        wait.let_go_of(1);
        assert!(!wait.take(1), "its own image back");
        assert!(
            wait.take(1),
            "an image back at a later maintenance: the own ones counted no more"
        );
    }

    /// W8-R3#5: a failed turn of a rounded card of several surfaces leases its thumbnail's
    /// image and its decorated layer's, and its client layer is refused: it lets go of both, and
    /// both come back at the next maintenance. They are no room the refusal waits for: the wait
    /// ends only when a third image comes back with them.
    #[test]
    fn a_failed_turn_counts_every_image_it_lets_go() {
        let mut wait = PoolWait::default();
        wait.refused();
        wait.let_go_of(2);
        assert!(!wait.take(2), "its own two images back: it still waits");
        wait.let_go_of(2);
        assert!(wait.take(3), "another image back with its own two: it ends");
    }

    /// F2b-a-6 of the m8 R2 review: a maintenance while no overview mode shows lets go of what
    /// the overviews kept (the cards' choices, the pool's wait, the windows told undressed, and
    /// the thumbnails, whose images the GPU test counts): the last output can go with its mode,
    /// and no frame then lets go of them. One while a mode shows keeps it all.
    #[test]
    fn a_maintenance_while_no_mode_shows_lets_go_of_the_overviews_pictures() {
        let mut thumbnails = Thumbnails::default();
        let card = smithay::backend::renderer::element::Id::new();
        thumbnails.cards.shown(card.clone(), Picture::Layer);
        thumbnails
            .undressed
            .push(crate::wm::WindowId::from_parts(1, 0));
        thumbnails.pool_wait.refused();
        thumbnails.maintain(true);
        assert_eq!(
            thumbnails.cards.showing(&card),
            Picture::Layer,
            "a mode shows: its card's choice kept"
        );
        assert!(thumbnails.pool_wait.refused && !thumbnails.undressed.is_empty());
        thumbnails.maintain(false);
        assert_eq!(
            thumbnails.cards.showing(&card),
            Picture::Thumbnail,
            "no mode shows: its card's choice gone"
        );
        assert!(!thumbnails.pool_wait.refused && thumbnails.undressed.is_empty());
    }

    /// D10 (c) of judgment-log 142.1 (J-10722): a large card's layer drawn again takes one of
    /// the frame's turns and counts as a layer pass alone (no mips), so that the budget's
    /// attribution sees it.
    #[test]
    fn a_cards_layer_drawn_again_takes_a_turn_and_counts_a_layer_pass() {
        let mut drew = Vec::new();
        let order: Vec<usize> = (0..8).collect();
        let taken = take_turns::<(), String>(order, 8, |at, may_draw| {
            Ok(Some(if !may_draw {
                Turn::Later(None)
            } else if at % 2 == 0 {
                drew.push(at);
                Turn::LayerDrawn(None)
            } else {
                drew.push(at);
                Turn::Drawn(None)
            }))
        });
        assert_eq!(
            drew,
            [0, 1, 2, 3, 4, 5],
            "six turns, layers and thumbnails alike"
        );
        assert_eq!(taken.waiting, [6, 7]);
        assert!(taken.resolved.drew && taken.resolved.drew_layers && taken.resolved.pending);
        let layers = take_turns::<(), String>(vec![0], 1, |_, _| Ok(Some(Turn::LayerDrawn(None))));
        assert!(layers.resolved.drew_layers && !layers.resolved.drew);
    }
}
