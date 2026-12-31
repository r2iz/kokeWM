// SPDX-License-Identifier: GPL-3.0-or-later
//! The elements of a window's decoration on one output (m6-plan 4.2 step 4, 4.11, 4.12;
//! ADR-031 decisions 4, 23, 25): a `koke_ui::UiScene` (a revision's, at rest or with its
//! draw-only motion) as Smithay elements in the output's physical pixels, front to back.
//!
//! | Item | Element |
//! |---|---|
//! | a solid fill, a border, a shadow | a shape by its signed distance ([`ShapeElement`]), mapped by the item's transform |
//! | an icon | its strokes, shapes too ([`icon`]) |
//! | a text | its raster's row bands, each a texture on a plane ([`PlaneElement`]), at whole physical px with the raster's subpixel offset ([`place`]), cut at the whole px of its box's left and right edges |
//! | a text shadow (m8-plan 3.1) | its mask's row bands, as its text's, tinted by its color: placed by the mask's own room around the text's raster and the shadow's offset (whole physical px), cut at the whole px of the box's edges widened as far; never in the emergency frame |
//! | an image | the declared image's texture on a plane, stretched over the box |
//! | a backdrop, a gradient or image fill, a blend other than normal | Aero's elements ([`aero`]: a glass, its tint, a fill, a blended element) |
//!
//! The app supplies the colors (its one color and alpha path, `app::ui::paint`), the texts'
//! rasters and the images' textures through [`UiDraw`]: this module shapes, places and
//! identifies, and never shapes text or uploads.
//!
//! A scene becomes [`UiPiece`]s first, where the app looks its textures up ([`scene_pieces`],
//! once per output frame), and the pieces become elements where the output's frame is made
//! ([`ui_elements`]): where they lie, or mapped with their window while an effect draws it
//! ([`UiUnder`]); or, while a mesh bends the window, moved into its bent layer with its
//! surfaces ([`bent_elements`]: m6-plan U9). One output frame's pieces are bounded
//! ([`UiOps`]: m6-plan 4.11's draw operations, the emergency frame's share kept apart).
//!
//! | Piece | Where it lies | Under an effect (fx's map, alpha) | In a bent layer (moved by whole px) |
//! |---|---|---|---|
//! | a shape, a plane | there | mapped with the window, faded | moved |
//! | a glass's tint | clipped to the glass's pieces | mapped with its clip ([`aero::Cuts`]); whole if its glass was made mapped for this map | moved, clipped (the plain tint) |
//! | a glass | blurs what is under it | blurs what is under it where fx draws it, if it was made mapped for this map (judgment-log 136); else left out (made where it lies, it reads the unmapped output) | left out (a layer has no backdrop) |
//! | a gradient or image fill | there | mapped with the window, faded (an image fixed to the screen stays there under it) | moved |
//! | a blend | mixes with what is under it | its piece mapped, mixed | its piece moved, mixed with the layer |
//!
//! Element ids are `(window, node, part, piece)`, stable across revisions ([`UiElementIds`]);
//! an element's commit changes with what it draws, so Smithay's damage tracker damages a
//! changed element's old and new geometry (its shadow's reach included), a gone element's
//! old one, and nothing else: a new revision damages only what changed (m6-plan 4.12, into
//! ADR-011's history). Only an opaque fill with square corners drawn where it lies is opaque
//! (its whole pixels): the translucent SSD adds no opaque region. A glass is a framebuffer
//! effect ([`aero`]).

pub(crate) mod aero;
pub(crate) mod icon;
pub(crate) mod ids;
pub(crate) mod ops;
pub(crate) mod place;

use std::rc::Rc;

use koke_geom::{Affine2, Homography, OutputPhysical, Point, Rect, Scale120, Size};
use koke_render::ops::TextureColor;
use koke_ui::{Color, Fill, Item, NodeId, Paint, Part, TextPaint, TextShadow, UiScene};
use smithay::backend::renderer::element::{Element, Id, RenderElement};
use smithay::backend::renderer::utils::{CommitCounter, OpaqueRegions};
use smithay::backend::renderer::{Color32F, Renderer};
use smithay::utils::{Buffer, Physical, Rectangle, Scale, Transform, user_data::UserDataMap};

pub(crate) use self::ids::{UiElementIds, UiElementKey};
pub(crate) use self::ops::UiOps;
pub(crate) use self::place::UiPlace;
use super::commit::commit_of;
use super::effect::{EffectRenderer, PlaneEffect, Radii, RoundedArea, SdfShape, ShapePlace};
use super::plane::{PlaneElement, ShapeElement};
use super::scene::EffectNamespace;
use crate::capture::{AllNames, TextUnder};
use crate::geom_bridge::rect_to_smithay;
use crate::wm::WindowId;

/// What the app draws a decoration's paints with (m6-plan U4; the hand-off of the U5
/// wiring, which implements it over the text cache, the renderer's generation and the image
/// store).
pub(crate) trait UiDraw<T> {
    /// The client shape used by the output's renderer, when one is placed.
    fn client_clip(&self) -> Option<super::layer::ClientClip> {
        None
    }
    /// A shape's premultiplied blend-space color of `color` at `opacity` under `tint`.
    fn shape_color(&self, color: Color, opacity: f32, tint: Color) -> Color32F;
    /// What a premultiplied texture (a raster, an image) is multiplied by at `opacity`
    /// under `tint`, channel by channel.
    fn texture_tint(&self, opacity: f32, tint: Color) -> [f32; 4];
    /// The raster of `run` if it is up (else the run is asked for, and drawn later).
    fn text(&mut self, run: &UiTextRun<'_>) -> Option<UiTextBands<T>>;
    /// The mask of `run`'s text shadow `index` (of `shadow`'s radius and spread) if it is up
    /// and of the raster `run`'s text draws now (m8-plan 3.1, J-8428); else none (it is asked
    /// for, and drawn later). `None`, the default, draws no text shadow.
    fn text_shadow(
        &mut self,
        run: &UiTextRun<'_>,
        index: u8,
        shadow: &TextShadow,
    ) -> Option<UiShadowMask<T>> {
        let _ = (run, index, shadow);
        None
    }
    /// The texture of the declared image of `key` if it is up.
    fn image(&mut self, key: &[u8]) -> Option<UiImage<T>>;
    /// The window icon's texture and content identity for a logical size and output scale.
    fn window_app_icon(
        &mut self,
        window: WindowId,
        logical: f64,
        scale: Scale120,
    ) -> Option<(UiImage<T>, u64)> {
        let _ = (window, logical, scale);
        None
    }
    /// The cache of the shader fill `run` names, if one is up (G6; m7-plan 4.7): `None`, the
    /// default, draws nothing (the fallback).
    fn shader_fill(&mut self, run: &UiShaderFillRun<'_>) -> Option<UiShaderCache<T>> {
        let _ = run;
        None
    }
    /// What the glasses may do on this output in this frame (Aero; m6-plan U8): `None`, the
    /// default, draws every glass's tint alone and leaves nothing out under the client.
    fn aero(&mut self) -> Option<&mut aero::AeroFrame> {
        None
    }
    /// Whether the shapes of shadows ([`UiPiece::is_shadow`]) are drawn: `true`, the default;
    /// a share of a window's frame cuts them (judgment-log 144.3), before they take a draw
    /// operation (144.7). A text's shadow is planes of its mask and is drawn either way.
    fn draws_shadows(&self) -> bool {
        true
    }
}

/// A text run to draw: a window's text node at an output's scale.
#[derive(Clone, Copy, Debug)]
pub(crate) struct UiTextRun<'a> {
    /// The window.
    pub(crate) window: WindowId,
    /// The node.
    pub(crate) node: NodeId,
    /// What it paints.
    pub(crate) paint: &'a TextPaint,
    /// Its room (its box's width), logical px.
    pub(crate) room: f32,
    /// The output's scale.
    pub(crate) scale: koke_geom::Scale120,
    /// Its box's left edge right of the physical pixel grid, in quarters of a px (0..=3).
    pub(crate) subpixel_x: u8,
}

/// A run's raster to draw, by row band.
#[derive(Clone, Debug)]
pub(crate) struct UiTextBands<T> {
    /// What the raster is of (its key's hash): its elements' commits follow it.
    pub(crate) identity: u64,
    /// Its size, physical px.
    pub(crate) size: (u32, u32),
    /// Each band's texture, first row and rows, top to bottom.
    pub(crate) bands: Vec<(T, u32, u32)>,
    /// What multiplies the raster with the item's opacity: the α of the run's color, whose
    /// raster is of the color opaque (J-4798).
    pub(crate) alpha: f32,
    /// The names that count for it, if it is of a window's decoration.
    pub(crate) under: Option<TextUnder>,
}

/// A text shadow's mask to draw (m8-plan 3.1), by row band: white, premultiplied, the run's
/// box with `pad` around it.
#[derive(Clone, Debug)]
pub(crate) struct UiShadowMask<T> {
    /// What the mask is of (its key's hash): its elements' commits follow it.
    pub(crate) identity: u64,
    /// Its size, physical px.
    pub(crate) size: (u32, u32),
    /// The room around the run's box on each side, physical px: the mask's own (one of an
    /// earlier radius, drawn until the new one is up, has its own).
    pub(crate) pad: u32,
    /// Each band's texture, first row and rows, top to bottom.
    pub(crate) bands: Vec<(T, u32, u32)>,
    /// The names that count for it, if it is of a window's decoration.
    pub(crate) under: Option<TextUnder>,
}

/// A node's shader fill as a frame paints it (G6): what the app looks its cache up by.
#[derive(Clone, Copy, Debug)]
pub(crate) struct UiShaderFillRun<'a> {
    /// The window.
    pub(crate) window: WindowId,
    /// The node.
    pub(crate) node: NodeId,
    /// The fill.
    pub(crate) fill: &'a koke_ui::ShaderFill,
    /// The node's box: whole physical px (at least 1 each), and logical px.
    pub(crate) physical: (u32, u32),
    pub(crate) logical: (f32, f32),
    /// The output's scale.
    pub(crate) scale: f32,
}

/// A shader fill's cache to draw (G6): its texture, the physical px of it the fill covers
/// (its top-left), the commit of what it shows, and the fill's draw when the frame draws it
/// now (one that reads the backdrop: drawn into the texture before the texture is drawn).
#[derive(Clone, Debug)]
pub(crate) struct UiShaderCache<T> {
    pub(crate) texture: T,
    pub(crate) size: (u32, u32),
    pub(crate) commit: u64,
    pub(crate) live: Option<koke_render::UserFillDraw>,
}

/// A declared image's texture.
#[derive(Clone, Debug)]
pub(crate) struct UiImage<T> {
    /// The texture (premultiplied).
    pub(crate) texture: T,
    /// Its size, px.
    pub(crate) size: (u32, u32),
}

type LyingShape = (Rc<ShapeElement>, Option<Rectangle<i32, Physical>>);

/// One element of a decoration before a renderer draws it (`T`: the renderer's texture):
/// what it draws, where on the output, and under which id.
#[derive(Clone, Debug)]
pub(crate) enum UiPiece<T> {
    /// A shape: a fill, a border, a shadow, an icon's stroke.
    Shape {
        /// Its element's id.
        id: Id,
        /// The shape where its item lies.
        shape: SdfShape,
        /// Its item's map on the output.
        map: Affine2<OutputPhysical>,
        /// Where on the output it is drawn, if not all of it (a glass's tint, or a fill around
        /// the client, on one of its pieces; an effect maps it with the shape).
        clip: Option<Box<aero::Cut>>,
        /// It covers all of its area with an opaque color, where it lies (an opaque fill
        /// with square corners).
        opaque: bool,
        /// Precomputed `Drawn::Lying` element and its opaque region, avoiding per-frame
        /// `commit_of`, `reach_on`, and heap allocation.
        lying: Option<LyingShape>,
    },
    /// A texture on a plane: a text's band, an image.
    Plane {
        /// Its element's id.
        id: Id,
        /// What its texture shows (a raster's identity and band, an image's key): its
        /// element's commit follows it.
        content: u64,
        /// The texture.
        texture: T,
        /// The sampled part of the texture.
        src: Rectangle<f64, Buffer>,
        /// Its plane, map, tint and color.
        effect: Box<PlaneEffect>,
        /// The names that count for the text it shows (ADR-045: whom the captures hide it
        /// from); `None`: it shows no text of a window's decoration.
        under: Option<TextUnder>,
    },
    /// Aero's: a backdrop's glass (where it lies, or under the map of fx's it was made mapped
    /// for: judgment-log 136; under another effect it is left out).
    Glass(Box<aero::GlassElement>),
    /// Aero's: a gradient or an image fill.
    Fill(Box<aero::FillElement<T>>),
    /// Aero's: another piece mixed by a blend other than normal.
    Blended {
        /// The blend.
        blend: koke_render::ops::BlendMode,
        /// The piece it mixes.
        inner: Box<UiPiece<T>>,
    },
}

impl<T> UiPiece<T> {
    /// Builds a [`UiPiece::Shape`] and precomputes its `Drawn::Lying` element once.
    pub(crate) fn shape(
        id: Id,
        shape: SdfShape,
        map: Affine2<OutputPhysical>,
        clip: Option<Box<aero::Cut>>,
        opaque: bool,
    ) -> Self {
        let place = ShapePlace {
            map: map.homography(),
            clip: clip.as_deref().map(aero::Cut::rect),
        };
        let lying = ShapeElement::projected(id.clone(), commit_of(&(&shape, &place)), shape, place)
            .map(|element| {
                let covered = opaque.then(|| opaque_part(&shape, &element)).flatten();
                (Rc::new(element), covered)
            });
        Self::Shape {
            id,
            shape,
            map,
            clip,
            opaque,
            lying,
        }
    }

    /// Whether it draws something in an image (moved there as [`bent_elements`] moves it):
    /// anything but a glass (a layer has no backdrop to blur), mixed or not.
    pub(crate) fn draws_in_an_image(&self) -> bool {
        match self {
            Self::Glass(_) => false,
            Self::Blended { inner, .. } => inner.draws_in_an_image(),
            Self::Shape { .. } | Self::Plane { .. } | Self::Fill(_) => true,
        }
    }

    /// Where nothing of what lies behind it shows as it is, in whole physical px of the output
    /// where its window rests, the window drawn at `alpha`: a glass ([`GlassElement::hides`]), or
    /// an opaque fill (with square corners) unless it fades with the window.
    ///
    /// [`GlassElement::hides`]: aero::GlassElement::hides
    pub(crate) fn hides(&self, alpha: f64) -> Vec<Rectangle<i32, Physical>> {
        match self {
            Self::Glass(glass) => glass.hides(),
            Self::Shape {
                shape: SdfShape::Fill { area, .. },
                clip,
                opaque: true,
                ..
            } if alpha >= 1.0 => {
                let drawn = match clip {
                    Some(clip) => area.rect.intersection(&clip.rect()),
                    None => Some(area.rect),
                };
                let covered = drawn.and_then(|r| r.round_in());
                covered.map(rect_to_smithay).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// The names that count for the text it shows, if it shows one, mixed or not.
    fn under(&self) -> Option<&TextUnder> {
        match self {
            Self::Plane { under, .. } => under.as_ref(),
            Self::Blended { inner, .. } => inner.under(),
            Self::Shape { .. } | Self::Glass(_) | Self::Fill(_) => None,
        }
    }

    /// Where it hides it besides for as long as its window is drawn scaled and moved, however it is
    /// drawn now ([`GlassElement::hides_drawn_whole`]).
    ///
    /// [`GlassElement::hides_drawn_whole`]: aero::GlassElement::hides_drawn_whole
    pub(crate) fn hides_drawn_whole(&self) -> Vec<Rectangle<i32, Physical>> {
        match self {
            Self::Glass(glass) => glass.hides_drawn_whole(),
            _ => Vec::new(),
        }
    }

    /// Whether it is a shadow's shape ([`SdfShape::Shadow`]), mixed or not.
    pub(crate) fn is_shadow(&self) -> bool {
        match self {
            Self::Shape { shape, .. } => matches!(shape, SdfShape::Shadow { .. }),
            Self::Blended { inner, .. } => inner.is_shadow(),
            Self::Plane { .. } | Self::Glass(_) | Self::Fill(_) => false,
        }
    }
}

/// The names that count for the texts of `pieces`.
pub(crate) fn text_names<T>(pieces: &[UiPiece<T>]) -> AllNames {
    (pieces.iter().filter_map(UiPiece::under))
        .flat_map(TextUnder::lists)
        .collect()
}

/// How an effect draws a decoration's window (m4-plan E6, E7; as `elements::decoration`'s
/// mapped pieces): its pieces mapped by `map` after their own maps, at `alpha`, their
/// elements named in the output's effect namespace `effects`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct UiUnder<'a> {
    /// Where the window's frame is drawn, from where it rests.
    pub(crate) map: &'a Homography<OutputPhysical, OutputPhysical>,
    /// The window's alpha, in `[0, 1]`.
    pub(crate) alpha: f32,
    /// The output's effect namespace.
    pub(crate) effects: EffectNamespace,
}

/// An element of a decoration.
pub(crate) enum UiElement<R: Renderer> {
    /// A shape: a fill, a border, a shadow, an icon's stroke.
    Shape(Rc<ShapeElement>),
    /// A shape that covers its whole pixels in `.1` (relative to its geometry) opaquely.
    Opaque(Rc<ShapeElement>, Rectangle<i32, Physical>),
    /// A texture on a plane: a text's band, an image.
    Plane(Box<PlaneElement<R>>),
    /// Aero's: a glass, a gradient or image fill, a blended element ([`aero`]).
    Aero(Box<aero::AeroElement<R>>),
}

impl<R: Renderer> std::fmt::Debug for UiElement<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Shape(e) => f.debug_tuple("Shape").field(e).finish(),
            Self::Opaque(e, r) => f.debug_tuple("Opaque").field(e).field(r).finish(),
            Self::Plane(e) => f.debug_tuple("Plane").field(e).finish(),
            Self::Aero(e) => f.debug_tuple("Aero").field(e).finish(),
        }
    }
}

impl<R: Renderer> UiElement<R> {
    /// Whether it captures the scene under it as it is drawn.
    pub(crate) fn reads_scene(&self) -> bool {
        match self {
            Self::Shape(_) | Self::Opaque(..) => false,
            Self::Plane(e) => e.reads_scene(),
            Self::Aero(e) => e.reads_scene(),
        }
    }
}

/// The elements of `scene` (a window's current revision's, at rest or moving: the caller
/// reads only the current revision) placed by `place` on one output, front to back, the
/// colors, texts and images from `draw`, the ids from `ids`, within one output frame's
/// budget, its glasses admitted to `draw`'s frame as its only window (`aero::admit_frame`).
pub(crate) fn scene_elements<R: EffectRenderer>(
    scene: &UiScene,
    place: &UiPlace,
    draw: &mut dyn UiDraw<R::TextureId>,
    ids: &mut UiElementIds,
) -> Vec<UiElement<R>>
where
    R::TextureId: Clone,
{
    let mut pieces = scene_pieces(scene, place, draw, ids, &mut UiOps::per_frame(), false);
    if let Some(frame) = draw.aero() {
        aero::admit_frame(
            frame,
            &mut [aero::FrameWindow {
                holder: place.window.into(),
                drawn: true,
                pieces: &mut pieces,
            }],
        );
    }
    ui_elements(&pieces, None)
}

/// The pieces of `scene` placed by `place` on one output, front to back, the colors, texts
/// and images from `draw`, the ids from `ids`, the shapes' shadows left out if `draw` draws
/// none ([`UiDraw::draws_shadows`]: a share of a window's frame); each takes one of `ops` (of
/// the emergency frame's share if `emergency`), and those past it are left out, the front
/// ones first drawn.
pub(crate) fn scene_pieces<T>(
    scene: &UiScene,
    place: &UiPlace,
    draw: &mut dyn UiDraw<T>,
    ids: &mut UiElementIds,
    ops: &mut UiOps,
    emergency: bool,
) -> Vec<UiPiece<T>> {
    // Made back to front, then counted against `ops` front to back (a window's glasses take
    // the output's blur area apart, from its lowest node: `aero::admit_frame`).
    let left_out = aero::ClientLeftOut::of(scene);
    let shadows = draw.draws_shadows();
    let mut pieces = Vec::with_capacity(scene.items().len());
    for item in scene.items() {
        // The emergency frame is Rust's least path: it draws no text shadow (m8-plan 3.1).
        if emergency && matches!(item.paint, Paint::TextShadow { .. }) {
            continue;
        }
        if aero::draws(item, &left_out) {
            aero::pieces(scene, &left_out, item, place, draw, ids, &mut pieces);
        } else {
            item_pieces_of(item, place, draw, ids, &mut pieces);
        }
    }
    pieces.reverse();
    pieces.retain(|piece| {
        // A shadow left out takes no draw operation (judgment-log 144.7).
        if !shadows && piece.is_shadow() {
            return false;
        }
        ops.take(emergency)
    });
    pieces
}

/// The elements of `pieces` (front to back), where they lie or, `under` an effect, mapped
/// with their window.
pub(crate) fn ui_elements<R: EffectRenderer>(
    pieces: &[UiPiece<R::TextureId>],
    under: Option<UiUnder<'_>>,
) -> Vec<UiElement<R>>
where
    R::TextureId: Clone,
{
    let drawn = match under {
        None => Drawn::Lying,
        // A tilted plane seen edge-on can still have a nonempty bounding box for its SDF.
        Some(under) if !under.map.is_affine() && under.map.inverse().is_none() => {
            return Vec::new();
        }
        Some(under) => Drawn::Under(under),
    };
    pieces
        .iter()
        .filter_map(|piece| piece_element(piece, drawn))
        .collect()
}

/// The elements of `pieces` (front to back) in a window's bent layer (m6-plan U9; ADR-031
/// decision 45): moved by `by` whole physical px from where they lie on the output into the
/// layer's pixels, as they lie relative to each other; a glass is left out (a layer has no
/// backdrop to blur: its tint alone is drawn, the plain tint), a fill and a blend are drawn
/// as where they lie. A blend mixes with what the layer holds under it (an isolated group:
/// J-3547), not with what lies under the layer on the output: Add is the same either way,
/// Screen and Multiply where the layer is transparent under them (over the desktop on the
/// output) are not (the bent layer, a closing window's ghost, an overview's card and a share
/// of a window's frame alike: judgment-log 145, 144.3).
pub(crate) fn bent_elements<R: EffectRenderer>(
    pieces: &[UiPiece<R::TextureId>],
    by: (i32, i32),
) -> Vec<UiElement<R>>
where
    R::TextureId: Clone,
{
    pieces
        .iter()
        .filter_map(|piece| piece_element(piece, Drawn::Moved(by)))
        .collect()
}

/// How a piece is drawn.
#[derive(Clone, Copy, Debug)]
enum Drawn<'a> {
    /// Where it lies on the output.
    Lying,
    /// Mapped with its window while an effect draws it.
    Under(UiUnder<'a>),
    /// Moved by whole physical px into its window's bent layer.
    Moved((i32, i32)),
}

fn piece_element<R: EffectRenderer>(
    piece: &UiPiece<R::TextureId>,
    drawn: Drawn<'_>,
) -> Option<UiElement<R>>
where
    R::TextureId: Clone,
{
    let moved = |by: (i32, i32)| Affine2::translation(f64::from(by.0), f64::from(by.1));
    match piece {
        UiPiece::Shape {
            id,
            shape,
            map,
            clip,
            opaque,
            lying,
        } => {
            if matches!(drawn, Drawn::Lying) {
                let (element, covered) = lying.as_ref()?;
                return Some(match covered {
                    Some(region) => UiElement::Opaque(Rc::clone(element), *region),
                    None => UiElement::Shape(Rc::clone(element)),
                });
            }
            let clip = clip.as_deref();
            let mut pieces = None;
            let (id, map, shape, clip) = match drawn {
                Drawn::Lying => (
                    id.clone(),
                    map.homography(),
                    *shape,
                    clip.map(aero::Cut::rect),
                ),
                Drawn::Under(under) => {
                    let map = map.homography().then(under.map);
                    let clip = match (clip, shape) {
                        (Some(cut), SdfShape::Fill { area, .. }) => {
                            match cut.under(&area.rect, &map)? {
                                aero::Cuts::Boxes(boxes) => boxes.first().copied(),
                                aero::Cuts::Pieces(cut) => {
                                    pieces = Some(cut);
                                    None
                                }
                            }
                        }
                        (clip, _) => clip.map(aero::Cut::rect),
                    };
                    (under.effects.id(id), map, faded(*shape, under.alpha), clip)
                }
                // The shape and its clip moved, its own map taken along (a clip is where the
                // shape is drawn on the output: it moves as the shape does).
                Drawn::Moved(by) => (
                    id.clone(),
                    Affine2::translation(-f64::from(by.0), -f64::from(by.1))
                        .then(map)
                        .then(&moved(by))
                        .homography(),
                    moved_shape(*shape, by)?,
                    match clip {
                        Some(cut) => Some(moved_rect(&cut.rect(), by)?),
                        None => None,
                    },
                ),
            };
            let place = ShapePlace { map, clip };
            let commit = commit_of(&(&shape, &place));
            let element = ShapeElement::projected(id, commit, shape, place)?;
            let element = match pieces {
                Some(pieces) => element.in_pieces(pieces)?,
                None => element,
            };
            let _ = opaque;
            Some(UiElement::Shape(Rc::new(element)))
        }
        UiPiece::Plane {
            id,
            content,
            texture,
            src,
            effect,
            under: _,
        } => {
            let (id, effect) = match drawn {
                Drawn::Lying => (id.clone(), **effect),
                Drawn::Under(under) => (
                    under.effects.id(id),
                    PlaneEffect {
                        transform: effect.transform.then(under.map),
                        tint: effect.tint.map(|c| c * under.alpha),
                        ..**effect
                    },
                ),
                Drawn::Moved(by) => (
                    id.clone(),
                    PlaneEffect {
                        transform: effect.transform.then(&moved(by).homography()),
                        ..**effect
                    },
                ),
            };
            let commit = commit_of(&(content, &effect));
            PlaneElement::new(id, commit, texture.clone(), *src, Transform::Normal, effect)
                .map(|e| UiElement::Plane(Box::new(e)))
        }
        // A glass is drawn as it was made alone (judgment-log 136, J-10227): where it lies, or
        // under the map of fx's it was made mapped for, named in the effect's namespace. (One
        // made for its mask is drawn through it: `aero::BentGlassElement`.)
        UiPiece::Glass(glass) => {
            let glass = match drawn {
                Drawn::Lying => {
                    (*glass.drawn() == aero::GlassDrawn::Lying).then(|| (**glass).clone())
                }
                Drawn::Under(under) => (glass.drawn().mapped())
                    .is_some_and(|mapped| mapped.map == *under.map)
                    .then(|| glass.named(under.effects.id(glass.id()))),
                Drawn::Moved(_) => None,
            };
            glass.map(|glass| aero::AeroElement::Glass(glass).into())
        }
        UiPiece::Fill(fill) => match drawn {
            Drawn::Lying => Some(aero::AeroElement::Fill((**fill).clone()).into()),
            Drawn::Under(under) => fill
                .under(&under)
                .map(|fill| aero::AeroElement::Fill(fill).into()),
            Drawn::Moved(by) => Some(aero::AeroElement::Fill(fill.moved(by)).into()),
        },
        UiPiece::Blended { blend, inner } => {
            piece_element(inner, drawn).map(|inner| aero::BlendedElement::new(*blend, inner).into())
        }
    }
}

/// `rect` moved by `by` whole px.
fn moved_rect(
    rect: &Rect<f64, OutputPhysical>,
    by: (i32, i32),
) -> Option<Rect<f64, OutputPhysical>> {
    Rect::new(moved_point(rect.origin(), by), rect.size()).ok()
}

fn moved_point(
    p: koke_geom::Point<f64, OutputPhysical>,
    by: (i32, i32),
) -> koke_geom::Point<f64, OutputPhysical> {
    koke_geom::Point::new(p.x() + f64::from(by.0), p.y() + f64::from(by.1))
}

/// `shape` moved by `by` whole px.
fn moved_shape(shape: SdfShape, by: (i32, i32)) -> Option<SdfShape> {
    let area = |a: RoundedArea| -> Option<RoundedArea> {
        Some(RoundedArea {
            rect: moved_rect(&a.rect, by)?,
            ..a
        })
    };
    Some(match shape {
        SdfShape::Fill { area: a, color } => SdfShape::Fill {
            area: area(a)?,
            color,
        },
        SdfShape::Border {
            area: a,
            width,
            color,
        } => SdfShape::Border {
            area: area(a)?,
            width,
            color,
        },
        SdfShape::Shadow {
            area: a,
            sigma,
            color,
            cutout,
        } => SdfShape::Shadow {
            area: area(a)?,
            sigma,
            color,
            cutout: match cutout {
                Some(c) => Some(area(c)?),
                None => None,
            },
        },
        SdfShape::Segment {
            from,
            to,
            width,
            color,
        } => SdfShape::Segment {
            from: moved_point(from, by),
            to: moved_point(to, by),
            width,
            color,
        },
    })
}

/// `shape`'s premultiplied color multiplied by `alpha`.
fn faded(shape: SdfShape, alpha: f32) -> SdfShape {
    let fade =
        |c: Color32F| Color32F::new(c.r() * alpha, c.g() * alpha, c.b() * alpha, c.a() * alpha);
    match shape {
        SdfShape::Fill { area, color } => SdfShape::Fill {
            area,
            color: fade(color),
        },
        SdfShape::Border { area, width, color } => SdfShape::Border {
            area,
            width,
            color: fade(color),
        },
        SdfShape::Shadow {
            area,
            sigma,
            color,
            cutout,
        } => SdfShape::Shadow {
            area,
            sigma,
            color: fade(color),
            cutout,
        },
        SdfShape::Segment {
            from,
            to,
            width,
            color,
        } => SdfShape::Segment {
            from,
            to,
            width,
            color: fade(color),
        },
    }
}

/// The whole pixels an opaque fill covers, relative to its element's geometry.
fn opaque_part(shape: &SdfShape, element: &ShapeElement) -> Option<Rectangle<i32, Physical>> {
    let SdfShape::Fill { area, .. } = shape else {
        return None;
    };
    let mut covered = rect_to_smithay(area.rect.round_in()?);
    covered.loc -= element.geometry(Scale::from(1.0)).loc;
    Some(covered)
}

/// Whether a fill of `color` (premultiplied) over `area` covers it all, opaquely.
fn covers_opaquely(area: &RoundedArea, color: Color32F) -> bool {
    color.a() >= 1.0 && area.radii.0.iter().all(|&r| r <= 0.0)
}

/// Appends the pieces of `item`, back to front.
pub(super) fn item_pieces_of<T>(
    item: &Item,
    place: &UiPlace,
    draw: &mut dyn UiDraw<T>,
    ids: &mut UiElementIds,
    out: &mut Vec<UiPiece<T>>,
) {
    let map = place.map(&item.transform());
    let key = |piece: u16| UiElementKey {
        window: place.window,
        node: item.node,
        part: item.part,
        piece,
    };
    let s = place.scale.as_f64();
    let area = RoundedArea {
        rect: place.rect(item.frame),
        radii: Radii([f64::from(item.corner_radius) * s; 4]),
    };
    let mut shape = |shape: SdfShape, piece: u16, opaque: bool, ids: &mut UiElementIds| {
        out.push(UiPiece::shape(
            ids.id(key(piece)),
            shape,
            map,
            None,
            opaque && map.is_identity(),
        ));
    };
    match &item.paint {
        Paint::Fill(Fill::Solid(color)) => {
            let color = draw.shape_color(*color, item.opacity, item.tint);
            let opaque = covers_opaquely(&area, color);
            shape(SdfShape::Fill { area, color }, 0, opaque, ids);
        }
        Paint::Border { width, color } => {
            let color = draw.shape_color(*color, item.opacity, item.tint);
            let width = f64::from(*width) * s;
            shape(SdfShape::Border { area, width, color }, 0, false, ids);
        }
        Paint::Shadow(shadow) => {
            let spread = f64::from(shadow.spread) * s;
            let cast = place.rect(item.frame).grown(spread).ok().and_then(|r| {
                Rect::new(
                    koke_geom::Point::new(
                        r.left() + f64::from(shadow.offset_x) * s,
                        r.top() + f64::from(shadow.offset_y) * s,
                    ),
                    r.size(),
                )
                .ok()
            });
            if let Some(cast) = cast {
                let sigma = (f64::from(shadow.radius) * s / SdfShape::SHADOW_REACH)
                    .max(SdfShape::MIN_SIGMA);
                let color = draw.shape_color(shadow.color, item.opacity, item.tint);
                let radii = Radii([f64::from(item.corner_radius) * s + spread; 4]);
                shape(
                    SdfShape::Shadow {
                        area: RoundedArea { rect: cast, radii },
                        sigma,
                        color,
                        cutout: Some(area),
                    },
                    0,
                    false,
                    ids,
                );
            }
        }
        Paint::Icon { icon, color } => {
            let color = draw.shape_color(*color, item.opacity, item.tint);
            for (stroke, piece) in icon::strokes(*icon, area.rect, s, color)
                .into_iter()
                .zip(0..)
            {
                shape(stroke, piece, false, ids);
            }
        }
        Paint::Text(paint) => text_pieces(item, paint, place, &map, draw, ids, out),
        Paint::Image(_) | Paint::WindowAppIcon => {
            let (image, content, area) = match &item.paint {
                Paint::Image(image_key) => {
                    let Some(image) = draw.image(image_key) else {
                        return;
                    };
                    (image, content_of(image_key), area)
                }
                Paint::WindowAppIcon => {
                    let edge = item.frame.width().max(item.frame.height());
                    if item.frame.width() <= 0.0 || item.frame.height() <= 0.0 {
                        return;
                    }
                    let Some((image, content)) =
                        draw.window_app_icon(place.window, edge, place.scale)
                    else {
                        return;
                    };
                    let Some(rect) = contain_icon(area.rect, image.size) else {
                        return;
                    };
                    (image, content, RoundedArea { rect, ..area })
                }
                _ => unreachable!(),
            };
            let tint = draw.texture_tint(item.opacity, item.tint);
            let (w, h) = image.size;
            out.push(UiPiece::Plane {
                id: ids.id(key(0)),
                content,
                texture: image.texture,
                src: Rectangle::from_size((f64::from(w), f64::from(h)).into()),
                effect: Box::new(PlaneEffect {
                    area,
                    transform: map.homography(),
                    tint,
                    color: TextureColor::BLEND_SPACE,
                }),
                under: None,
            });
        }
        // Aero's (aero::draws).
        Paint::Fill(Fill::Gradient(_) | Fill::Image(_) | Fill::Shader(_)) | Paint::Backdrop(_) => {}
        Paint::TextShadow { shadow, text } => {
            if let Part::TextShadow(index) = item.part {
                text_shadow_pieces(item, index, shadow, text, place, &map, draw, ids, out);
            }
        }
    }
}

fn contain_icon(
    frame: Rect<f64, OutputPhysical>,
    bitmap: (u32, u32),
) -> Option<Rect<f64, OutputPhysical>> {
    let (w, h) = (f64::from(bitmap.0), f64::from(bitmap.1));
    if w == 0.0 || h == 0.0 || frame.width() <= 0.0 || frame.height() <= 0.0 {
        return None;
    }
    let factor = (frame.width() / w).min(frame.height() / h);
    let size = Size::new(w * factor, h * factor).ok()?;
    let origin = Point::new(
        frame.left() + (frame.width() - size.w()) * 0.5,
        frame.top() + (frame.height() - size.h()) * 0.5,
    );
    Rect::new(origin, size).ok()
}

/// Appends the pieces of a text shadow item (its text's `text`, of its shadow `index`): its
/// mask's bands where its text's raster goes less the mask's room, moved by the shadow's
/// offset to whole physical px, tinted by its color at the item's opacity and tint, cut at the
/// whole px of the box's left and right edges widened by the room and moved as far (a mask of
/// a wider box, drawn until the new one is up, reaches no farther than the new one would).
#[expect(
    clippy::too_many_arguments,
    reason = "a text's pieces' inputs and its shadow's"
)]
fn text_shadow_pieces<T>(
    item: &Item,
    index: u8,
    shadow: &TextShadow,
    text: &TextPaint,
    place: &UiPlace,
    map: &Affine2<OutputPhysical>,
    draw: &mut dyn UiDraw<T>,
    ids: &mut UiElementIds,
    out: &mut Vec<UiPiece<T>>,
) {
    let at = place.text_origin(item.frame, text);
    let run = UiTextRun {
        window: place.window,
        node: item.node,
        paint: text,
        room: item.frame.width() as f32,
        scale: place.scale,
        subpixel_x: at.subpixel_x,
    };
    let Some(mask) = draw.text_shadow(&run, index, shadow) else {
        return;
    };
    let color = draw.shape_color(shadow.color, item.opacity, item.tint);
    let tint = [color.r(), color.g(), color.b(), color.a()];
    let s = place.scale.as_f64();
    let pad = f64::from(mask.pad);
    let (dx, dy) = (
        (f64::from(shadow.offset_x) * s).round(),
        (f64::from(shadow.offset_y) * s).round(),
    );
    let x = f64::from(at.x) - pad + dx;
    let boxed = place.rect(item.frame);
    let left = x.max(boxed.left().floor() - pad + dx);
    let right = (x + f64::from(mask.size.0)).min(boxed.right().ceil() + pad + dx);
    if right <= left {
        return;
    }
    for ((texture, y, rows), piece) in mask.bands.into_iter().zip(0..) {
        let top = f64::from(at.y) - pad + dy + f64::from(y);
        let Ok(rect) = Rect::from_edges(left, top, right, top + f64::from(rows)) else {
            continue;
        };
        let id = ids.id(UiElementKey {
            window: place.window,
            node: item.node,
            part: item.part,
            piece,
        });
        out.push(UiPiece::Plane {
            id,
            content: content_of(&(mask.identity, piece)),
            texture,
            src: Rectangle::new(
                (left - x, 0.0).into(),
                (right - left, f64::from(rows)).into(),
            ),
            effect: Box::new(PlaneEffect {
                area: RoundedArea {
                    rect,
                    radii: Radii::SQUARE,
                },
                transform: map.homography(),
                tint,
                color: TextureColor::BLEND_SPACE,
            }),
            under: mask.under.clone(),
        });
    }
}

/// Appends the pieces of a text item: its raster's bands where its box puts them, cut at
/// the whole physical px that hold the box's left and right edges (a raster of a wider box,
/// drawn until the new one is up, does not reach past it: CP-M6-3 G3-3; the raster's own
/// texels stay whole).
fn text_pieces<T>(
    item: &Item,
    paint: &TextPaint,
    place: &UiPlace,
    map: &Affine2<OutputPhysical>,
    draw: &mut dyn UiDraw<T>,
    ids: &mut UiElementIds,
    out: &mut Vec<UiPiece<T>>,
) {
    let at = place.text_origin(item.frame, paint);
    let run = UiTextRun {
        window: place.window,
        node: item.node,
        paint,
        room: item.frame.width() as f32,
        scale: place.scale,
        subpixel_x: at.subpixel_x,
    };
    let Some(raster) = draw.text(&run) else {
        return;
    };
    let tint = draw.texture_tint(item.opacity * raster.alpha, item.tint);
    let boxed = place.rect(item.frame);
    let left = f64::from(at.x).max(boxed.left().floor());
    let right = (f64::from(at.x) + f64::from(raster.size.0)).min(boxed.right().ceil());
    if right <= left {
        return;
    }
    for ((texture, y, rows), piece) in raster.bands.into_iter().zip(0..) {
        let top = f64::from(at.y) + f64::from(y);
        let Ok(rect) = Rect::from_edges(left, top, right, top + f64::from(rows)) else {
            continue;
        };
        let id = ids.id(UiElementKey {
            window: place.window,
            node: item.node,
            part: Part::Content,
            piece,
        });
        out.push(UiPiece::Plane {
            id,
            content: content_of(&(raster.identity, piece)),
            texture,
            src: Rectangle::new(
                (left - f64::from(at.x), 0.0).into(),
                (right - left, f64::from(rows)).into(),
            ),
            effect: Box::new(PlaneEffect {
                area: RoundedArea {
                    rect,
                    radii: Radii::SQUARE,
                },
                transform: map.homography(),
                tint,
                color: TextureColor::BLEND_SPACE,
            }),
            under: raster.under.clone(),
        });
    }
}

/// A hash of what a plane's texture shows.
fn content_of(shown: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    shown.hash(&mut hasher);
    hasher.finish()
}

impl<R: Renderer> Element for UiElement<R> {
    fn id(&self) -> &Id {
        match self {
            Self::Shape(e) | Self::Opaque(e, _) => e.id(),
            Self::Plane(e) => e.id(),
            Self::Aero(e) => e.id(),
        }
    }

    fn current_commit(&self) -> CommitCounter {
        match self {
            Self::Shape(e) | Self::Opaque(e, _) => e.current_commit(),
            Self::Plane(e) => e.current_commit(),
            Self::Aero(e) => e.current_commit(),
        }
    }

    fn src(&self) -> Rectangle<f64, Buffer> {
        match self {
            Self::Shape(e) | Self::Opaque(e, _) => e.src(),
            Self::Plane(e) => e.src(),
            Self::Aero(e) => e.src(),
        }
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        match self {
            Self::Shape(e) | Self::Opaque(e, _) => e.geometry(scale),
            Self::Plane(e) => e.geometry(scale),
            Self::Aero(e) => e.geometry(scale),
        }
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        match self {
            Self::Opaque(_, region) => OpaqueRegions::from_slice(&[*region]),
            Self::Shape(_) | Self::Plane(_) | Self::Aero(_) => OpaqueRegions::default(),
        }
    }

    fn alpha(&self) -> f32 {
        match self {
            Self::Shape(e) | Self::Opaque(e, _) => e.alpha(),
            Self::Plane(e) => e.alpha(),
            Self::Aero(e) => e.alpha(),
        }
    }

    fn is_framebuffer_effect(&self) -> bool {
        matches!(self, Self::Aero(e) if e.is_framebuffer_effect())
    }
}

impl<R: EffectRenderer> RenderElement<R> for UiElement<R> {
    fn capture_framebuffer(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), R::Error> {
        match self {
            Self::Aero(e) => e.capture_framebuffer(frame, src, dst, cache),
            Self::Shape(_) | Self::Opaque(..) | Self::Plane(_) => Ok(()),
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
            Self::Shape(e) | Self::Opaque(e, _) => {
                RenderElement::<R>::draw(&**e, frame, src, dst, damage, opaque_regions, cache)
            }
            Self::Plane(e) => e.draw(frame, src, dst, damage, opaque_regions, cache),
            Self::Aero(e) => e.draw(frame, src, dst, damage, opaque_regions, cache),
        }
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
