// SPDX-License-Identifier: GPL-3.0-or-later
//! A closing window's decorated ghost image (judgment-log 139): the ghost of a window kokeWM
//! decorates shows its decoration (its frame, title, tints and shadow) as the window's output's
//! latest frame drew it, in the one image fx maps, so that frame and content move, scale and
//! fade together. It draws the pieces the bent layer's way (m6-plan U9), the snapshot in place
//! of the surfaces, whose buffers the closing commit lets go.
//!
//! | Step | When | What |
//! |---|---|---|
//! | dress ([`dress`], [`dressed_area`]) | the closing commit, as the ghost starts ([`GhostDecoration::of`]) | the output's latest pieces of the window ([`LatestPieces`]); the seed grown to their box (what they draw, as the bent layer sizes its image, and at least the decorated box grown by the decoration's reach); its area on the output's pixel grid where the window's frame lay |
//! | compose ([`draw`], [`dressed_image`]) | after the loop's copies are queued ([`seeds_imaged`]), before any submission | a layer of the snapshot's size: the snapshot whole, the pieces behind it moved by whole px into the image ([`bent_elements`]: a glass left out, its tint drawn); the image carries the glasses the frame admitted, where they lay, moved into it ([`GhostGlass`]); none is composed for glasses alone (a client's blur, ADR-040; a decoration's without a tint), which the grown snapshot carries |
//! | blur | each output's frame while the ghost is drawn | the glasses made under the ghost's map at its alpha, behind it (`elements::scene::SceneGhostGlass`, `app::ui::paint::frames`; judgment-log 139's 139.3) |
//! | mask ([`seeds_imaged`]) | after every composition of the pass, of a ghost whose effect bends it, or draws it by a user's shader | a layer of the image's size for each glass: its shape but the client it leaves out, in its place, opaque. What the mesh or the shader draws as it does the image, so that the blur shows there ([`GhostMask`]); refused or lost: that glass's tint alone |
//! | fall back | either step | not dressed: the ghost as before (surfaces alone; one DEBUG line for a window decorated now); a composition refused: the grown snapshot (surfaces alone, the same area, no glass; one DEBUG line) |
//!
//! A ghost is dressed only when what its output's latest frame drew of the window is there, at
//! the seed's scale, around the window's geometry of now (judgment-log 141, 145: a commit no
//! frame drew, of a buffer or of the geometry alone, may have changed it), of a window whose
//! surfaces need no adaptation (`RootColor::is_plain`, the bent layer's rule: one image cannot
//! be adapted for its surfaces and not for its decoration), draws something in a layer or blurs
//! behind the window (its own glasses, or its client's: ADR-040), and fits the coordinates
//! ([`Undressed`]).
//!
//! The ghost holds one image, the composed layer (counted as a layer: only a layer's image is
//! drawn through the layer view), until fx lets it go at the ghost's end; the grown snapshot it
//! samples goes back to the pool once the submission that composes it completes. Where none is
//! composed, that image is the grown snapshot itself.
//!
//! A piece mixed by a blend is mixed in the image, with what the image holds under it (the
//! bent layer's isolated group: J-3547), and the image is mixed normally on the output: a
//! Screen or a Multiply piece where the image is transparent under it (a policy's shadow or
//! glow over the desktop) can look otherwise in the ghost's first frame than in the window's
//! last (judgment-log 145; the live mix is appendix A's).

use std::rc::Rc;
use std::sync::Arc;

use koke_geom::{GlobalLogical, Homography, OutputFrame, Rect, Scale120};
use koke_render::ops::TextureColor;
use smithay::backend::renderer::element::{Element, Id, render_elements};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{ImportAll, RendererSuper};
use smithay::desktop::Window;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Size, Transform};

use super::WaitingSeed;
use crate::app::ui::paint::decorations::LatestPieces;
use crate::capture::Names;
use crate::elements::effect::{EffectRenderer, PlaneEffect, Radii, RoundedArea};
use crate::elements::ghost::{GhostElement, GhostGlass, GhostMask};
use crate::elements::layer::{ClientClip, bounding_rect, client_geometry};
use crate::elements::plane::PlaneElement;
use crate::elements::ui::aero::LyingImage;
use crate::elements::ui::{UiElement, UiPiece, bent_elements, text_names};
use crate::geom_bridge::{rect_from_smithay, render_scale_to_smithay};
use crate::vk_smithay::renderer::layers::{LayerRenderer, LayerTarget};
use crate::vk_smithay::renderer::snapshots::{Snapshot, SnapshotSeed};
use crate::vk_smithay::texture::VkTexture;
use crate::vk_smithay::{VkRenderer, VkSmithayError};
use crate::wm::WindowId;

render_elements! {
    /// An element of a closing window's decorated ghost image: its snapshot (whole, or its
    /// client box through its rounded corners), or a piece of its decoration.
    #[derive(Debug)]
    DecoratedElement<R> where R: EffectRenderer + ImportAll;
    Snapshot = GhostElement<<R as RendererSuper>::TextureId>,
    Client = PlaneElement<R>,
    Ui = UiElement<R>,
}

/// What a closing window's ghost is dressed in: the pieces its output's latest frame drew of
/// its decoration, how far they move from the output into the ghost's image (whole physical
/// px), the image's box (physical px from the window's surface tree's origin: the seed's
/// surfaces and what the pieces draw) and the scale they were drawn at.
#[derive(Debug)]
pub(crate) struct GhostDecoration<T> {
    /// The window it is of.
    window: WindowId,
    pieces: Rc<Vec<UiPiece<T>>>,
    by: (i32, i32),
    rect: Rectangle<i32, Physical>,
    scale: Scale120,
    /// Its glasses where they lay, moved into the image: the frame admitted them to blur, or
    /// to draw the blur the output kept of them (judgment-log 139).
    glasses: Rc<[GhostGlass]>,
    /// The window's client box in the image (whose px are the snapshot's) and its rounded
    /// corners, as the frame clipped its surfaces (UB4-7); `None`: its corners are square.
    client: Option<ClientClip>,
}

/// Why a closing window's ghost is not dressed in its decoration: it keeps its surfaces alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Undressed {
    /// No frame of the window's output drew its decoration (since the output last drew it, or
    /// ever).
    NoFrame,
    /// The output's latest frame drew it at another scale than the seed's.
    OtherScale,
    /// Its geometry is no longer the one its output's latest frame drew its decoration around
    /// (judgment-log 141, 145: a commit no frame drew changed it, with a buffer or alone): the
    /// pieces would not fit.
    Resized,
    /// Its surfaces need adaptation (a managed decode).
    ManagedColor,
    /// Its pieces draw nothing, and none blurs.
    NothingDrawn,
    /// The image's box, or the pieces' move from the output into it, does not fit the
    /// coordinates (judgment-log 145: a client places its subsurfaces, and its window's
    /// geometry in its surface, anywhere).
    Unplaceable,
}

impl std::fmt::Display for Undressed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoFrame => "no frame of its output drew its decoration",
            Self::OtherScale => "its output's latest frame was of another scale",
            Self::Resized => "a commit no frame drew changed its geometry",
            Self::ManagedColor => "its surfaces need color adaptation",
            Self::NothingDrawn => "its decoration draws nothing in an image",
            Self::Unplaceable => "its image's box does not fit the coordinates",
        })
    }
}

/// Whether a ghost is dressed for `piece`: it draws something in the ghost's image, or blurs
/// behind it (a glass of the decoration, clear or not, or the one the window's client asked for:
/// ADR-040).
fn dresses_a_ghost<T>(piece: &UiPiece<T>) -> bool {
    piece.draws_in_an_image() || matches!(piece, UiPiece::Glass(_))
}

impl<T> GhostDecoration<T> {
    /// Whether it draws anything beside the snapshot in the ghost's image: glasses alone do not,
    /// and the snapshot is that image then.
    fn draws_in_the_image(&self) -> bool {
        self.pieces.iter().any(UiPiece::draws_in_an_image)
    }
}

impl<T: Clone> GhostDecoration<T> {
    /// What window `window`'s closing ghost is dressed in, its seed covering `surfaces`
    /// (physical px from the tree's origin) at `scale`: `latest`, what its output's latest
    /// frame drew of it, if that is at `scale`, the window's geometry (`geometry`, now) is the
    /// one `latest` was drawn around, its surfaces are `plain` (need no adaptation), one of its
    /// pieces dresses a ghost ([`dresses_a_ghost`]), and the image's box and the pieces' move
    /// into it fit the coordinates; else why not. The image's box holds the surfaces, the box
    /// the pieces were kept within (`LatestPieces::covers`), every piece's element as `R`
    /// draws it moved into the image, and every glass whole (its mask is an image of that size).
    pub(crate) fn of<R>(
        window: WindowId,
        latest: Option<&LatestPieces<T>>,
        scale: Scale120,
        surfaces: Rectangle<i32, Physical>,
        plain: bool,
        geometry: Rectangle<i32, Logical>,
    ) -> Result<Self, Undressed>
    where
        R: EffectRenderer<TextureId = T>,
    {
        let latest = latest.ok_or(Undressed::NoFrame)?;
        if latest.scale() != scale {
            return Err(Undressed::OtherScale);
        }
        if geometry != latest.geometry() {
            return Err(Undressed::Resized);
        }
        if !plain {
            return Err(Undressed::ManagedColor);
        }
        let covers = latest.covers();
        if covers.is_empty() || !latest.pieces().iter().any(dresses_a_ghost) {
            return Err(Undressed::NothingDrawn);
        }
        let tree = latest.tree();
        let to_tree = tree.x.checked_neg().zip(tree.y.checked_neg());
        let to_tree = to_tree.ok_or(Undressed::Unplaceable)?;
        // What the pieces draw, from the tree's origin, as the bent layer sizes its image: their
        // elements' own geometry, a shadow still springing from a larger one among them
        // (judgment-log 139.5); `covers`, the box the shown revision's reach gives, is the floor.
        let drawn = bent_elements::<R>(latest.pieces(), to_tree);
        let drawn = (drawn.iter()).map(|e| e.geometry(render_scale_to_smithay(scale)));
        let glasses: Option<Vec<_>> = (latest.pieces().iter())
            .filter_map(|piece| match piece {
                UiPiece::Glass(glass) => glass.whole(),
                _ => None,
            })
            .map(|whole| {
                let x = whole.loc.x.checked_add(to_tree.0)?;
                let y = whole.loc.y.checked_add(to_tree.1)?;
                Some(Rectangle::new((x, y).into(), whole.size))
            })
            .collect();
        let glasses = glasses.ok_or(Undressed::Unplaceable)?;
        let rect = bounding_rect([surfaces, covers].into_iter().chain(drawn).chain(glasses))
            .ok_or(Undressed::Unplaceable)?;
        // From the output into the image: minus the tree's origin and the box's corner.
        let into_image = |origin: i32, corner: i32| origin.checked_add(corner)?.checked_neg();
        let by = into_image(tree.x, rect.loc.x).zip(into_image(tree.y, rect.loc.y));
        let by = by.ok_or(Undressed::Unplaceable)?;
        // The glasses the frame admitted (it left the others out): blurred under the ghost.
        let glasses = latest
            .pieces()
            .iter()
            .filter_map(|piece| match piece {
                UiPiece::Glass(glass) => GhostGlass::of(glass, by, scale),
                _ => None,
            })
            .collect();
        // The client's clip as the frame drew it (square where it fell back to its rectangle),
        // moved from the output into the image as the pieces are.
        let client = latest
            .input_clip()
            .filter(|clip| clip.radii != Radii::SQUARE)
            .and_then(|clip| {
                let x = clip.rect.loc.x.checked_add(by.0)?;
                let y = clip.rect.loc.y.checked_add(by.1)?;
                Some(ClientClip {
                    rect: Rectangle::new((x, y).into(), clip.rect.size),
                    ..clip
                })
            });
        Ok(Self {
            window,
            pieces: latest.pieces().clone(),
            by,
            rect,
            scale,
            glasses,
            client,
        })
    }

    /// The names that count for the texts it draws.
    pub(crate) fn text_names(&self) -> Vec<Arc<Names>> {
        text_names(&self.pieces)
    }

    /// The image's box: physical px from the window's surface tree's origin, at its scale.
    pub(crate) fn rect(&self) -> Rectangle<i32, Physical> {
        self.rect
    }
}

/// `seed`, closing window `window`'s (of `geometry` now), dressed in what its output's latest
/// frame drew of its decoration ([`GhostDecoration::of`], drawn by `R`): grown to the
/// decoration's box, with the decoration; else as it was, and why not.
pub(crate) fn dress<R>(
    window: WindowId,
    seed: SnapshotSeed,
    latest: Option<&LatestPieces<R::TextureId>>,
    scale: Scale120,
    plain: bool,
    geometry: Rectangle<i32, Logical>,
) -> (
    SnapshotSeed,
    Result<GhostDecoration<R::TextureId>, Undressed>,
)
where
    R: EffectRenderer,
    R::TextureId: Clone,
{
    match GhostDecoration::of::<R>(window, latest, scale, seed.bounds(), plain, geometry) {
        Ok(decoration) => (seed.grown(decoration.rect()), Ok(decoration)),
        Err(why) => (seed, Err(why)),
    }
}

/// `window`'s client box (its geometry at `scale`) in the image of a seed covering `bounds`
/// (physical px from its surface tree's origin: the image's px start at its corner), its
/// corners rounded by `radii` (as the draw path rounds them now): what an image of the
/// window's surfaces as they are shows of them (UB4-7's rest: a ghost not dressed in its
/// decoration). `None` for square corners, or a box that does not fit the coordinates or lies
/// outside the image.
pub(crate) fn client_in_image(
    window: &Window,
    scale: Scale120,
    bounds: Rectangle<i32, Physical>,
    radii: Radii,
) -> Option<ClientClip> {
    if radii == Radii::SQUARE {
        return None;
    }
    let tree = Point::from((bounds.loc.x.checked_neg()?, bounds.loc.y.checked_neg()?));
    let rect = client_geometry(window, tree, scale).ok()?;
    let image = Rectangle::<i32, Physical>::from_size(bounds.size);
    (!rect.is_empty() && image.contains_rect(rect)).then_some(ClientClip { rect, radii })
}

/// What a dressed ghost's grown `seed` covers when the origin of its tree's root surface is at
/// `tree`, its window's output being `out`: its corners on `out`'s pixel grid, from where
/// `out`'s frames put the tree (`out.snap(tree)`), so that the ghost's first frame draws its
/// image on the pixels the window's last frame drew its surfaces and pieces on (judgment-log
/// 139.5: at a fractional scale the tree's origin may lie half way between two pixels, and its
/// corner moved by the box's in logical px rounds to another). `None` if it does not fit the
/// coordinates.
pub(crate) fn dressed_area(
    seed: &SnapshotSeed,
    tree: koke_geom::Point<f64, GlobalLogical>,
    out: &OutputFrame,
) -> Option<Rect<f64, GlobalLogical>> {
    let at = out.snap(tree).ok()?;
    let corner = seed.bounds().loc;
    let corner =
        koke_geom::Point::new(at.x().checked_add(corner.x)?, at.y().checked_add(corner.y)?);
    let size = seed.logical_size();
    let size = koke_geom::Size::new(size.w, size.h).ok()?;
    Rect::new(out.physical_to_global(corner), size).ok()
}

/// A seed's image as a loop made it ([`seeds_imaged`]): what it is for, the image (`None`:
/// none could be had), the glasses of the decoration it holds, and the client box with its
/// rounded corners it shows, if it is the window's surfaces as they are (UB4-7's rest).
#[derive(Debug)]
pub(crate) struct SeedImage<W, I> {
    pub(crate) what: W,
    pub(crate) image: Option<I>,
    pub(crate) glasses: Rc<[GhostGlass]>,
    /// The masks of those glasses, for a ghost that needs them ([`glass_masks`]).
    pub(crate) masks: Vec<GhostMask<I>>,
    pub(crate) clip: Option<ClientClip>,
}

/// The images of a loop's seeds ([`WaitingSeed`]s: each with what it is for, a closing window's
/// ghost's decoration if it is dressed, and the client box its image shows if not), as the
/// renderer `renderer` makes them: every seed's copy queued first (`copy`, told what it is for;
/// `None`: it cannot be, which ends what it is for), and only then each dressed ghost's image
/// composed of its copy where one is ([`dressed_image`], `compose`): a composition never takes
/// the room a later seed's copy needs (judgment-log 139.5), and a ghost whose composition is
/// refused keeps its copy (showing its client through its corners). In the seeds' order, each
/// with the glasses its image holds.
pub(crate) fn seeds_imaged<V, W, I, T, E: std::fmt::Display>(
    renderer: &mut V,
    seeds: Vec<WaitingSeed<W, T>>,
    copy: impl Fn(&mut V, &W, SnapshotSeed) -> Option<I>,
    compose: impl Fn(&mut V, &I, &GhostDecoration<T>) -> Result<I, E>,
    mask: impl Fn(&mut V, &I, &[GhostGlass]) -> Vec<GhostMask<I>>,
) -> Vec<SeedImage<W, I>> {
    let copied: Vec<_> = seeds
        .into_iter()
        .map(|waiting| {
            let copied = copy(renderer, &waiting.what, waiting.seed);
            let WaitingSeed {
                what,
                decoration,
                clip,
                masked,
                ..
            } = waiting;
            (what, copied, decoration, clip, masked)
        })
        .collect();
    let composed: Vec<_> = copied
        .into_iter()
        .map(|(what, copied, decoration, clip, masked)| {
            let image = match (copied, decoration) {
                (Some(snapshot), Some(decoration)) => {
                    let (image, glasses, clip) = dressed_image(
                        snapshot,
                        |snapshot| compose(renderer, snapshot, &decoration),
                        &decoration,
                    );
                    SeedImage {
                        what,
                        image: Some(image),
                        glasses,
                        masks: Vec::new(),
                        clip,
                    }
                }
                (image, _) => SeedImage {
                    what,
                    image,
                    glasses: Rc::from([]),
                    masks: Vec::new(),
                    clip,
                },
            };
            (image, masked)
        })
        .collect();
    let mut with_masks = |(seed, masked): (SeedImage<W, I>, bool)| match &seed.image {
        Some(image) if masked && !seed.glasses.is_empty() => SeedImage {
            masks: mask(renderer, image, &seed.glasses),
            ..seed
        },
        _ => seed,
    };
    composed.into_iter().map(&mut with_masks).collect()
}

/// What a ghost dressed in `decoration` is given, its grown `snapshot`'s copy queued: the image
/// `compose` draws of it with the decoration, and the decoration's glasses (blurred under the
/// image where it is drawn); if it draws nothing in the image, `snapshot` itself with the
/// glasses and the client box as below; if the image cannot be drawn, `snapshot` (the surfaces
/// alone, the same area: judgment-log 139's D5), no glass, and the client box the frame clipped
/// through its rounded corners (UB4-7's rest), with one DEBUG line.
pub(crate) fn dressed_image<I, T, E: std::fmt::Display>(
    snapshot: I,
    compose: impl FnOnce(&I) -> Result<I, E>,
    decoration: &GhostDecoration<T>,
) -> (I, Rc<[GhostGlass]>, Option<ClientClip>) {
    if !decoration.draws_in_the_image() {
        return (snapshot, decoration.glasses.clone(), decoration.client);
    }
    match compose(&snapshot) {
        Ok(image) => (image, decoration.glasses.clone(), None),
        Err(e) => {
            tracing::debug!(
                window = ?decoration.window,
                %e,
                "a closing window's ghost image cannot be drawn with its decoration: \
                 its surfaces alone"
            );
            (snapshot, Rc::from([]), decoration.client)
        }
    }
}

/// The elements of a decorated ghost image of `size` (the snapshot's), front to back: the
/// snapshot (`texture`, its surfaces) whole, or of a window whose frame clipped its client to
/// rounded corners only its client box through them ([`clipped_client`]: UB4-7), then
/// `decoration`'s pieces behind it, moved into the image as the bent layer moves them
/// ([`bent_elements`]).
fn decorated_elements<R>(
    texture: R::TextureId,
    size: Size<i32, Buffer>,
    decoration: &GhostDecoration<R::TextureId>,
) -> Vec<DecoratedElement<R>>
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Clone,
{
    let clipped = decoration
        .client
        .and_then(|clip| clipped_client::<R>(texture.clone(), size, clip));
    let snapshot = match clipped {
        Some(client) => DecoratedElement::Client(client),
        None => DecoratedElement::Snapshot(GhostElement::new(
            Id::new(),
            texture,
            Rectangle::from_size(size).to_f64(),
            Rectangle::new((0, 0).into(), (size.w, size.h).into()),
            1.0,
        )),
    };
    std::iter::once(snapshot)
        .chain(
            bent_elements(&decoration.pieces, decoration.by)
                .into_iter()
                .map(DecoratedElement::Ui),
        )
        .collect()
}

/// The client box `clip` of a snapshot of `size` (`texture`; `clip` in the image's px, which
/// are the snapshot's own) drawn through its rounded corners, as the window's latest frame drew
/// its surfaces: nothing of its surface tree outside the box, the corners cut off (UB4-7).
/// `None` if the box is empty or not inside the snapshot.
fn clipped_client<R>(
    texture: R::TextureId,
    size: Size<i32, Buffer>,
    clip: ClientClip,
) -> Option<PlaneElement<R>>
where
    R: EffectRenderer,
{
    let image = Rectangle::<i32, Physical>::from_size((size.w, size.h).into());
    if clip.rect.is_empty() || !image.contains_rect(clip.rect) {
        return None;
    }
    let src = Rectangle::<f64, Buffer>::new(
        (f64::from(clip.rect.loc.x), f64::from(clip.rect.loc.y)).into(),
        (f64::from(clip.rect.size.w), f64::from(clip.rect.size.h)).into(),
    );
    PlaneElement::new(
        Id::new(),
        CommitCounter::default(),
        texture,
        src,
        Transform::Normal,
        PlaneEffect {
            area: RoundedArea {
                rect: rect_from_smithay(clip.rect).ok()?.to_f64(),
                radii: clip.radii,
            },
            transform: Homography::identity(),
            tint: [1.0; 4],
            color: TextureColor::BLEND_SPACE,
        },
    )
}

/// The decorated ghost image of `snapshot` (a closing window's grown snapshot, its copy
/// queued) and `decoration`: a layer of the snapshot's size, its draw queued for the next
/// submission after the copy it samples, named as a snapshot that knows its draw (dropped with
/// the copy: [`VkRenderer::name_drawn`]). Fails if the pool refuses the layer or the draw
/// fails (a piece of a lost renderer's): the caller keeps `snapshot`.
pub(crate) fn draw(
    vk: &mut VkRenderer,
    snapshot: &Snapshot,
    decoration: &GhostDecoration<VkTexture>,
) -> Result<Snapshot, VkSmithayError> {
    let size = snapshot.content();
    let image = vk.create_offscreen(koke_render::OffscreenKind::Layer, size)?;
    let scale = render_scale_to_smithay(decoration.scale);
    let draw = {
        let mut lr = vk.layer_view();
        let elements: Vec<DecoratedElement<LayerRenderer<'_>>> =
            decorated_elements(snapshot.texture().clone(), size, decoration);
        lr.draw_whole(
            LayerTarget::new(image.clone(), Vec::new()),
            Point::from((0, 0)),
            scale,
            &elements,
        )?
    };
    Ok(vk.name_drawn(image, draw, snapshot.decodes().to_vec()))
}

/// The masks of `glasses`, a ghost's whose image is `image`, for one its close effect bends on
/// a mesh or draws by a user's shader ([`GhostMask`]): a glass whose mask cannot be drawn has none, and shows its tint
/// alone, which the image holds, with one DEBUG line.
pub(crate) fn glass_masks(
    vk: &mut VkRenderer,
    image: &Snapshot,
    glasses: &[GhostGlass],
) -> Vec<GhostMask<Snapshot>> {
    glasses
        .iter()
        .filter_map(|glass| match glass_mask(vk, image, glass) {
            Ok(mask) => Some(GhostMask::of(glass, mask?)),
            Err(e) => {
                tracing::debug!(
                    window = ?glass.window(),
                    %e,
                    "a glass of a closing window's ghost cannot be masked: its tint alone"
                );
                None
            }
        })
        .collect()
}

/// The mask of `glass` in the ghost image `image`: a layer of its size that shows it in the
/// glass's shape, opaque, and nothing elsewhere, as a live bent window's mask shows its layer
/// (`app::window_layers::bent`), so that a user's shader finds in it the colors it draws the
/// ghost by. Its draw is queued after the image's, which it samples, and it is dropped with it
/// ([`VkRenderer::name_drawn`]). `None` if the glass covers nothing; fails as [`draw`] does.
fn glass_mask(
    vk: &mut VkRenderer,
    image: &Snapshot,
    glass: &GhostGlass,
) -> Result<Option<Snapshot>, VkSmithayError> {
    let size = image.content();
    let extent = koke_geom::Size::new(f64::from(size.w), f64::from(size.h));
    let lying = LyingImage {
        texture: image.texture().clone(),
        size: (size.w.unsigned_abs(), size.h.unsigned_abs()),
        at: Rect::from_size(extent.map_err(|_| VkSmithayError::InvalidSize)?),
        identity: image.key().0,
    };
    let coverage = glass.coverage_showing(&lying);
    if coverage.is_empty() {
        return Ok(None);
    }
    let mask = vk.create_offscreen(koke_render::OffscreenKind::Layer, size)?;
    let draw = {
        let mut lr = vk.layer_view();
        let elements: Vec<UiElement<LayerRenderer<'_>>> = bent_elements(&coverage, (0, 0));
        lr.draw_whole(
            LayerTarget::new(mask.clone(), Vec::new()),
            Point::from((0, 0)),
            smithay::utils::Scale::from(1.0),
            &elements,
        )?
    };
    Ok(Some(vk.name_drawn(mask, draw, Vec::new())))
}

/// A crossfade's old contents as [`masked_old_contents`] gives them: the image, the part of
/// it the crossfade samples (its buffer coordinates), and the window's client box in it with
/// its rounded corners while the image is the window's surfaces as they are (`None`: drawn
/// through them).
#[derive(Debug, PartialEq)]
pub(crate) struct OldContents<I> {
    pub(crate) image: I,
    pub(crate) src: Rectangle<f64, Buffer>,
    pub(crate) clip: Option<ClientClip>,
}

/// The old contents of a crossfade a declared effect runs of a window whose corners are
/// rounded (`snapshot`, its window's geometry at `src` and its client box `clip` in it): the
/// snapshot through those corners, as `mask` draws it, so that a user's shader that does not
/// read the radii shows nothing outside the arcs (UB4-2's rest), sampled over the client box
/// (whole px: the geometry's fractional edge would take in half a pixel the mask cleared,
/// W8-R3#6); if that cannot be drawn, `snapshot` itself over the geometry, its clip kept (the
/// built-in crossfade rounds it as it draws, and no user's shader reads it: W8-R3#6), with one
/// DEBUG line.
pub(crate) fn masked_old_contents<I, E: std::fmt::Display>(
    snapshot: I,
    src: Rectangle<f64, Buffer>,
    clip: ClientClip,
    mask: impl FnOnce(&I, ClientClip) -> Result<I, E>,
) -> OldContents<I> {
    match mask(&snapshot, clip) {
        Ok(masked) => OldContents {
            image: masked,
            src: Rectangle::new(
                (f64::from(clip.rect.loc.x), f64::from(clip.rect.loc.y)).into(),
                (f64::from(clip.rect.size.w), f64::from(clip.rect.size.h)).into(),
            ),
            clip: None,
        },
        Err(e) => {
            tracing::debug!(
                %e,
                "a crossfade's old contents cannot be drawn through the window's corners: \
                 as they are"
            );
            OldContents {
                image: snapshot,
                src,
                clip: Some(clip),
            }
        }
    }
}

/// `snapshot` (of the window's surfaces, its copy queued) through its client box `clip` (its
/// px) and that box's rounded corners, nothing outside them: a layer of the snapshot's size,
/// its draw queued for the next submission after the copy it samples, named as a snapshot
/// that knows its draw ([`masked_old_contents`]). Fails as [`draw`] does.
pub(crate) fn masked(
    vk: &mut VkRenderer,
    snapshot: &Snapshot,
    clip: ClientClip,
) -> Result<Snapshot, VkSmithayError> {
    let size = snapshot.content();
    let image = vk.create_offscreen(koke_render::OffscreenKind::Layer, size)?;
    let draw = {
        let mut lr = vk.layer_view();
        let client = clipped_client::<LayerRenderer<'_>>(snapshot.texture().clone(), size, clip)
            .ok_or(VkSmithayError::InvalidSize)?;
        let elements: [DecoratedElement<LayerRenderer<'_>>; 1] = [DecoratedElement::Client(client)];
        lr.draw_whole(
            LayerTarget::new(image.clone(), Vec::new()),
            Point::from((0, 0)),
            smithay::utils::Scale::from(1.0),
            &elements,
        )?
    };
    Ok(vk.name_drawn(image, draw, snapshot.decodes().to_vec()))
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
