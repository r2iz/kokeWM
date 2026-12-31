// SPDX-License-Identifier: GPL-3.0-or-later
//! The decorations in the outputs' frames (m6-plan 4.2 step 4, 4.11; the U4 → U5 hand-off in
//! the render paths): before an output's frame is drawn, the scene's windows whose UI
//! decoration the draw path draws get its pieces where they lie on the output, front to
//! back within one frame's draw operations; once a loop before the frames, the draw path's
//! run (the text worker's exchange and the uploads), which asks for frames when something
//! new can be drawn.
//!
//! The draw-only motion's values are the playback's ([`UiMotions`]), sampled for the
//! frame's target presentation time (`app::ui::drive::MotionsAt`).
//!
//! What each frame made of each window is kept until the output's next frame
//! ([`UiPaint::keep_latest`]): a window that closes is dressed in it (judgment-log 139). Then
//! the frame makes the pieces of its overview's cards (`app::ui::paint::cards`: the
//! windows an overview shows from their thumbnails, decorated; judgment-log 142), which the
//! frame's preparation gives the thumbnails (`app::thumbnails`).
//!
//! The blur the clients asked for behind their surfaces is made and admitted here too, with the
//! decorations' glasses (`elements::client_glass`; ADR-040).

use std::any::Any;
use std::rc::Rc;

use koke_geom::{OutputFrame, OutputPhysical, Rect};
use koke_ui::{Animator, Insets, UiScene};
use smithay::backend::renderer::element::{Element as _, Id};
use smithay::utils::{Physical, Rectangle};

use super::cards::{CardDecorations, card_pieces};
use super::decorations::{LatestPieces, UiPaint, UiPaintRan};
use super::fills::{FillShader, FillStore, FillsFrame};
use super::images::ImageCopy;
use crate::app::State;
use crate::app::policy::images::ImageStore;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::text_cache::{TextViewer, UiTextureStore};
use crate::elements::client_glass::{
    DecorationDrawn, LowestGlass, SceneClientGlasses, client_glasses,
};
use crate::elements::declared::NodeContent;
use crate::elements::scene::{SceneSnapshot, SceneUi, SceneWindow, UnsettledMask, ui_origin};
use crate::elements::ui::aero::{
    AeroFrame, ClientCover, FrameWindow, GlassDrawn, GlassHolder, GlassLie, admit_frame,
    has_backdrop, mapped_client_hole,
};
use crate::elements::ui::{UiOps, UiPiece, UiPlace};
use crate::geom_bridge::{rect_from_smithay, render_scale_to_smithay};
use crate::input::OutputId;
use crate::vk_smithay::texture::VkTexture;
use crate::wm::WindowId;

/// The draw-only motion of the windows' decorations in one frame: the values of the springs,
/// tracks, bindings and FLIP boxes of a window at the frame's target time (U5's playback).
pub(crate) trait UiMotions {
    /// `window`'s motion, if any of it moves.
    fn motion(&self, window: WindowId) -> Option<Box<dyn Animator + '_>>;
    /// `window`'s scene with motion applied, or `None` to draw `revision` at rest.
    fn scene(
        &self,
        window: WindowId,
        revision: &UiSceneRevision,
    ) -> Option<std::sync::Arc<UiScene>> {
        self.motion(window)
            .map(|motion| std::sync::Arc::new(revision.scene_with(motion.as_ref())))
    }
    /// The revisions `window`'s fading nodes left, each with what draws those nodes alone as
    /// they fade, drawn over what it shows (the oldest first).
    fn fading(&self, _window: WindowId) -> Vec<(&UiSceneRevision, Box<dyn Animator + '_>)> {
        Vec::new()
    }
}

/// No motion: every revision at rest (the tests').
#[cfg(test)]
pub(crate) struct AtRest;

#[cfg(test)]
impl UiMotions for AtRest {
    fn motion(&self, _window: WindowId) -> Option<Box<dyn Animator + '_>> {
        None
    }
}

/// Gives the windows of `scene` (output `output`'s frame, on `out`) whose UI decoration the
/// draw path draws their pieces, from `store`'s generation and `images`, with `motions`'
/// values, front to back within one frame's draw operations, their glasses as the frame's
/// `aero` lets them (m6-plan 4.3a "ガラスと中身", 4.11): each window's pieces are made with
/// what its own surfaces surely cover
/// ([`crate::elements::scene::SceneWindow::surely_covered`]: the glass is left out
/// under opaque content; not asked for a decoration without a backdrop) and as the scene draws
/// its glasses ([`crate::elements::scene::SceneWindow::glass_drawn`]: they are made for where fx
/// draws them, and the window's client area is counted there too; judgment-log 136), then the
/// frame's glasses are admitted to the output's blur area in one pass (`aero::admit_frame`):
/// the frontmost window's first (judgment-log 131: the glass seen first keeps its blur), then
/// the glasses made mapped that move or fade (judgment-log 136: none has a kept blur), then
/// the stale glasses whose wait is over, the oldest first (judgment-log 134: they blur again
/// in turn), then the rest from the front, those the scene does not draw after the others
/// ([`crate::elements::scene::SceneWindow::glass_is_drawn`]). A window whose place does not fit the
/// output's coordinates is drawn without it. What the frame made of each window is the
/// output's latest ([`UiPaint::keep_latest`]: the scene's own pieces, where they lie and may
/// draw; judgment-log 139). The closed windows' ghosts' glasses
/// ([`crate::elements::scene::SceneGhost::glass`]) are made as each ghost is drawn (their radius
/// at the output's scale) and admitted after every
/// window's, the moving ones among the glasses made mapped (judgment-log 139: the windows that
/// stay keep their blur first); of those drawn through masks that no frame has drawn yet, it is
/// told whether this one may ([`UnsettledMask`]; `State::draw_ghost_masks`). What the clients asked
/// to be blurred behind their surfaces is admitted in the same pass, in the place of its windows and
/// panels ([`client_glasses`]; ADR-040): that of the lowest surface of a decorated window lies
/// behind the pieces of its decoration, the others are the scene's
/// ([`SceneSnapshot::client_glasses`]). Then the pieces of the scene's overview's cards
/// ([`card_pieces`], within a share of draw operations of their own: judgment-log 142), which
/// it returns.
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(crate) fn attach<T, S>(
    paint: &mut UiPaint<T>,
    images: &mut ImageStore<ImageCopy<T>>,
    store: &S,
    output: OutputId,
    out: &OutputFrame,
    scene: &mut SceneSnapshot,
    motions: &dyn UiMotions,
    aero: Option<&mut AeroFrame>,
) -> CardDecorations<T>
where
    T: Clone + 'static,
    S: UiTextureStore<Texture = T>,
{
    attach_with_fills(
        paint, images, store, output, out, scene, motions, aero, None,
    )
}

/// [`attach`], the shader fills drawn from their caches as `fills` paints them (G6).
#[allow(clippy::too_many_arguments)]
pub(crate) fn attach_with_fills<T, S>(
    paint: &mut UiPaint<T>,
    images: &mut ImageStore<ImageCopy<T>>,
    store: &S,
    output: OutputId,
    out: &OutputFrame,
    scene: &mut SceneSnapshot,
    motions: &dyn UiMotions,
    aero: Option<&mut AeroFrame>,
    fills: Option<&FillsFrame<'_, T>>,
) -> CardDecorations<T>
where
    T: Clone + 'static,
    S: UiTextureStore<Texture = T>,
{
    attach_within(
        paint,
        images,
        store,
        output,
        out,
        scene,
        motions,
        aero,
        fills,
        UiOps::per_frame(),
    )
}

/// [`attach_with_fills`], the scene's windows' pieces within `ops` (the frame's draw
/// operations; the cards take a share of their own).
#[allow(clippy::too_many_arguments)]
pub(in crate::app::ui::paint) fn attach_within<T, S>(
    paint: &mut UiPaint<T>,
    images: &mut ImageStore<ImageCopy<T>>,
    store: &S,
    output: OutputId,
    out: &OutputFrame,
    scene: &mut SceneSnapshot,
    motions: &dyn UiMotions,
    mut aero: Option<&mut AeroFrame>,
    fills: Option<&FillsFrame<'_, T>>,
    mut ops: UiOps,
) -> CardDecorations<T>
where
    T: Clone + 'static,
    S: UiTextureStore<Texture = T>,
{
    paint.icons.begin_output(output);
    enum MadeWin<T> {
        Fresh(Vec<UiPiece<T>>),
        Cached(Rc<Vec<UiPiece<T>>>),
    }
    struct MadeMeta {
        insets: koke_ui::Insets,
        reach: f64,
        tree: Option<smithay::utils::Point<i32, Physical>>,
        clip: Option<crate::elements::layer::ClientClip>,
    }
    let mut made: Vec<Option<(WindowId, MadeWin<T>)>> = Vec::with_capacity(scene.windows.len());
    let mut metas: Vec<Option<MadeMeta>> = Vec::with_capacity(scene.windows.len());
    let mut glasses_drawn = vec![GlassDrawn::Lying; scene.windows.len()];
    for (w, glasses) in scene.windows.iter_mut().zip(&mut glasses_drawn) {
        let Some(window) = w.decoration.as_ref().map(|d| d.ui.window) else {
            made.push(None);
            metas.push(None);
            continue;
        };
        let Some(revision) = paint.shown_revision(window) else {
            made.push(None);
            metas.push(None);
            continue;
        };
        let insets = revision.insets();
        let reach = revision.reach();
        let rev_id = revision.id();
        let is_cacheable_static = revision.is_cacheable_static();
        let rev_has_backdrop = revision.has_backdrop();
        let origin = ui_origin(w, out, insets).ok();
        let (sampled, fading, client_radii, glass_backdrop) = match origin {
            Some(_) => {
                let sampled = motions.scene(window, revision);
                let fading = motions.fading(window);
                let (radii, backdrop) = match sampled.as_deref() {
                    Some(shown) => (shown.client_radii(), has_backdrop(shown)),
                    None => (revision.scene().client_radii(), rev_has_backdrop),
                };
                (sampled, fading, radii, backdrop)
            }
            None => (None, Vec::new(), [0.0; 4], false),
        };
        let mut cached_tree: Option<smithay::utils::Point<i32, Physical>> = None;
        let mut cached_clip: Option<Option<crate::elements::layer::ClientClip>> = None;
        let shown = sampled.as_deref().unwrap_or_else(|| revision.scene());
        let picture = (origin.is_some() && aero.is_some() && w.is_bent())
            .then(|| bent_picture(w, insets, shown, out))
            .flatten();
        let pieces = origin.and_then(|origin| {
            let place = UiPlace {
                window,
                origin,
                scale: out.scale(),
            };
            // Fast path: pure static decoration pieces cached across frames for this (output, window).
            if sampled.is_none() && fading.is_empty() && is_cacheable_static {
                let emergency = paint.is_emergency(window);
                let radii = crate::elements::effect::Radii::from_logical(client_radii, place.scale);
                let tree = w.tree_origin(out).ok();
                let clip = tree.and_then(|tree| w.client_clip(tree, out.scale()));
                cached_tree = tree;
                cached_clip = Some(clip);
                let key = super::decorations::StaticPiecesKey::new(
                    rev_id,
                    origin,
                    place.scale,
                    clip,
                    emergency,
                );
                if let Some((cached, ops_used, cached_radii)) =
                    paint.take_cached_static(output, window, key)
                    && ops.can_take(ops_used, emergency)
                {
                    ops.take_many(ops_used, emergency);
                    w.decoration.as_mut().expect("a decoration").ui.client_radii = cached_radii;
                    if let Some(frame) = aero.as_deref_mut()
                        && let Some(clip) = clip
                    {
                        frame.window(window, ClientCover::none());
                        *glasses = w.glass_drawn(out, picture);
                        frame.draws(window, glasses.clone());
                        let client = match &glasses {
                            GlassDrawn::Lying => clip.rect,
                            GlassDrawn::Mapped(mapped) => {
                                mapped_client_hole(clip.rect, &mapped.map)
                            }
                            GlassDrawn::Masked(reach) => reach.of(clip.rect).unwrap_or_default(),
                        };
                        frame.client_area(window, client);
                    }
                    return Some(MadeWin::Cached(cached));
                }
                let cut_before = ops.cut();
                let fresh = paint.pieces_over_scene(
                    window,
                    &place,
                    TextViewer::Output(output),
                    store,
                    images,
                    &mut ops,
                    None,
                    &[],
                    aero.as_deref_mut(),
                    fills,
                    |radii, frame| {
                        w.decoration.as_mut().expect("a decoration").ui.client_radii = radii;
                        let clip = clip?;
                        if let Some(frame) = frame {
                            frame.window(window, ClientCover::none());
                            *glasses = w.glass_drawn(out, picture);
                            frame.draws(window, glasses.clone());
                            let client = match &*glasses {
                                GlassDrawn::Mapped(mapped) => {
                                    mapped_client_hole(clip.rect, &mapped.map)
                                }
                                GlassDrawn::Masked(reach) => {
                                    reach.of(clip.rect).unwrap_or_default()
                                }
                                GlassDrawn::Lying => clip.rect,
                            };
                            frame.client_area(window, client);
                        }
                        Some(clip)
                    },
                )?;
                let ops_used = fresh.pieces.len();
                let rc = Rc::new(fresh.pieces);
                if ops.cut() == cut_before {
                    paint.store_cached_static(
                        output,
                        window,
                        super::decorations::CachedStaticPieces {
                            key,
                            pieces: Rc::clone(&rc),
                            ops_used,
                            radii,
                        },
                    );
                }
                return Some(MadeWin::Cached(rc));
            }
            // What fades out is drawn as its motion makes it: not looked through for one.
            let glass = aero.is_some() && (!fading.is_empty() || glass_backdrop);
            paint
                .pieces_over_scene(
                    window,
                    &place,
                    TextViewer::Output(output),
                    store,
                    images,
                    &mut ops,
                    sampled,
                    &fading,
                    aero.as_deref_mut(),
                    fills,
                    |radii, frame| {
                        w.decoration.as_mut().expect("a decoration").ui.client_radii = radii;
                        let tree = w.tree_origin(out).ok()?;
                        let clip = w.client_clip(tree, out.scale())?;
                        cached_tree = Some(tree);
                        cached_clip = Some(Some(clip));
                        if let Some(frame) = frame {
                            let cover = if glass {
                                ClientCover::of_rects(w.surely_covered(out))
                            } else {
                                ClientCover::none()
                            };
                            frame.window(window, cover);
                            *glasses = w.glass_drawn(out, picture);
                            frame.draws(window, glasses.clone());
                            let client = match &*glasses {
                                GlassDrawn::Mapped(mapped) => {
                                    mapped_client_hole(clip.rect, &mapped.map)
                                }
                                GlassDrawn::Masked(reach) => {
                                    reach.of(clip.rect).unwrap_or_default()
                                }
                                GlassDrawn::Lying => clip.rect,
                            };
                            frame.client_area(window, client);
                        }
                        Some(clip)
                    },
                )
                .map(|made| MadeWin::Fresh(made.pieces))
        });
        let meta = pieces.is_some().then(|| {
            let tree = cached_tree.or_else(|| w.tree_origin(out).ok());
            let clip = match cached_clip {
                Some(clip) => clip,
                None => tree.and_then(|tree| w.client_clip(tree, out.scale())),
            };
            MadeMeta {
                insets,
                reach,
                tree,
                clip,
            }
        });
        made.push(pieces.map(|made| (window, made)));
        metas.push(meta);
    }
    for w in face_windows(scene) {
        if let Some(ui) = w.decoration.as_mut().map(|d| &mut d.ui) {
            let sampled = paint
                .shown_revision(ui.window)
                .and_then(|revision| motions.scene(ui.window, revision));
            ui.client_radii = paint.client_radii_of(ui.window, out.scale(), sampled.as_deref());
        }
    }
    let clients = aero.as_deref().map(|frame| {
        client_glasses(scene, out, frame, |at| {
            let (_, pieces) = made[at].as_ref()?;
            let alpha = scene.windows[at].visual.as_ref().map_or(1.0, |v| v.alpha);
            let pieces = match pieces {
                MadeWin::Fresh(pieces) => pieces.as_slice(),
                MadeWin::Cached(pieces) => pieces.as_slice(),
            };
            Some(DecorationDrawn {
                hides: pieces.iter().flat_map(|p| p.hides(alpha)).collect(),
                hides_drawn_whole: (pieces.iter())
                    .flat_map(UiPiece::hides_drawn_whole)
                    .collect(),
                glasses: glasses_drawn[at].clone(),
            })
        })
    });
    let clients = clients.unwrap_or_default();
    let mut gave_way: Vec<Option<GlassLie>> = vec![None; made.len()];
    for (at, glass) in clients.lowest {
        match (glass, &mut made[at]) {
            // Under all of the decoration: in front of its fills it would blur them.
            (LowestGlass::Made(glass), Some((_, made_win))) => {
                let pieces = match made_win {
                    MadeWin::Fresh(pieces) => pieces,
                    MadeWin::Cached(rc) => {
                        let owned = Rc::unwrap_or_clone(Rc::clone(rc));
                        *made_win = MadeWin::Fresh(owned);
                        match made_win {
                            MadeWin::Fresh(pieces) => pieces,
                            MadeWin::Cached(_) => unreachable!(),
                        }
                    }
                };
                pieces.push(UiPiece::Glass(Box::new(glass)));
            }
            (LowestGlass::GivesWay(lie), _) => gave_way[at] = Some(lie),
            (LowestGlass::Made(_), None) => {}
        }
    }
    let mut held: Vec<_> = clients
        .held
        .into_iter()
        .map(|held| {
            let pieces = held.pieces::<T>();
            (held, pieces)
        })
        .collect();
    // The closed windows' ghosts' glasses, made as each ghost is drawn (judgment-log 139); those
    // whose masks are not drawn yet draw them in this frame, if it has room for them.
    let mut ghosts: Vec<Option<(WindowId, Vec<UiPiece<T>>)>> = scene
        .ghosts
        .iter()
        .map(|ghost| {
            let frame = aero.as_deref()?;
            let drawn = ghost.glass.drawn.as_ref()?;
            let window = ghost
                .glass
                .glasses
                .iter()
                .find_map(|glass| glass.window())?;
            let pieces: Vec<UiPiece<T>> = ghost
                .glass
                .glasses
                .iter()
                .filter_map(|glass| {
                    let made = glass.glass(ghost.key, drawn, out.scale(), frame)?;
                    Some(match ghost.glass.has_mask(glass) {
                        true => made.through_a_drawn_mask(),
                        false => made,
                    })
                })
                .map(|glass| UiPiece::Glass(Box::new(glass)))
                .collect();
            (!pieces.is_empty()).then_some((window, pieces))
        })
        .collect();
    let unsettled: Vec<Vec<Id>> = scene
        .ghosts
        .iter()
        .zip(&ghosts)
        .map(|(ghost, made)| {
            let glass = &ghost.glass;
            if !matches!(glass.drawn, Some(GlassDrawn::Masked(_))) {
                return Vec::new();
            }
            let settled = |id: &Id| glass.masks.iter().any(|mask| mask.glass == *id);
            let made = made.iter().flat_map(|(_, pieces)| glass_ids(pieces));
            made.filter(|id| !settled(id)).cloned().collect()
        })
        .collect();
    if let Some(frame) = aero {
        let mut windows: Vec<FrameWindow<'_, T>> = Vec::with_capacity(made.len());
        let mut held = held.iter_mut().peekable();
        let shown = scene.windows.iter().zip(made.iter_mut()).map(Some);
        // One place more than the windows: what lies behind them all.
        for (at, shown) in shown.chain([None]).enumerate() {
            while let Some((of, pieces)) = held.next_if(|(of, _)| of.before <= at) {
                windows.push(FrameWindow {
                    holder: of.holder,
                    drawn: true,
                    pieces,
                });
            }
            if let Some((w, Some((window, MadeWin::Fresh(pieces))))) = shown {
                windows.push(FrameWindow {
                    holder: GlassHolder::Window(*window),
                    drawn: w.glass_is_drawn(),
                    pieces,
                });
            }
        }
        let ghosts = ghosts.iter_mut().filter_map(|made| {
            made.as_mut().map(|(window, pieces)| FrameWindow {
                holder: GlassHolder::Window(*window),
                drawn: true,
                pieces,
            })
        });
        // After every window's: the windows that stay keep their blur first.
        windows.extend(ghosts);
        admit_frame(frame, &mut windows);
    }
    scene.client_glasses = SceneClientGlasses::admitted(held);
    for ((ghost, made), unsettled) in scene.ghosts.iter_mut().zip(ghosts).zip(unsettled) {
        let admitted = |id: &Id| {
            let mut left = made.iter().flat_map(|(_, pieces)| glass_ids(pieces));
            left.any(|left| left == id)
        };
        let unsettled = unsettled.into_iter().map(|glass| UnsettledMask {
            admitted: admitted(&glass),
            glass,
        });
        ghost.glass.unsettled = unsettled.collect();
        ghost.glass.pieces = made
            .filter(|(_, pieces)| !pieces.is_empty())
            .map(|(_, pieces)| Rc::new(pieces) as Rc<dyn Any>);
    }
    let mut latest = Vec::with_capacity(scene.windows.len());
    for (((w, made), meta), gave_way) in scene.windows.iter_mut().zip(made).zip(metas).zip(gave_way)
    {
        let Some((window, pieces)) = made else {
            if let Some(ui) = w.decoration.as_mut().map(|d| &mut d.ui) {
                ui.pieces = None;
            }
            continue;
        };
        let pieces = match pieces {
            MadeWin::Fresh(pieces) => Rc::new(pieces),
            MadeWin::Cached(pieces) => pieces,
        };
        if let Some(MadeMeta {
            insets,
            reach,
            tree: Some(tree),
            clip,
        }) = meta
        {
            let geometry = w.window.geometry();
            if let Some(covers) = decoration_covers(geometry, insets, reach, out) {
                let kept = LatestPieces::new(pieces.clone(), tree, out.scale(), covers, geometry)
                    .with_client_clip(clip)
                    .with_blur_given_way(gave_way);
                latest.push((window, kept));
            }
        }
        if let Some(ui) = w.decoration.as_mut().map(|d| &mut d.ui) {
            ui.pieces = Some(pieces as Rc<dyn Any>);
        }
    }
    paint.keep_latest(output, latest);
    let cards = card_pieces(
        paint,
        images,
        store,
        output,
        out,
        scene,
        motions,
        fills,
        &mut UiOps::per_frame(),
    );
    for ui in face_windows(scene).filter_map(|w| Some(&mut w.decoration.as_mut()?.ui)) {
        let card = cards.of(ui.window);
        ui.on_face = card.map(|card| card.pieces().clone() as Rc<dyn Any>);
    }
    paint.icons.finish_output();
    cards
}

/// The windows of `scene` on the faces of the cube and of a declared mode.
fn face_windows(scene: &mut SceneSnapshot) -> impl Iterator<Item = &mut SceneWindow> {
    let cube = scene.cube.iter_mut().flat_map(|cube| &mut cube.faces);
    let nodes = scene.declared.iter_mut().flat_map(|d| &mut d.nodes);
    let declared = nodes.filter_map(|node| match &mut node.content {
        NodeContent::Face { windows, .. } => Some(windows),
        NodeContent::Thumbnails { .. } => None,
    });
    cube.flat_map(|face| &mut face.windows)
        .chain(declared.flatten())
}

/// The elements' ids of the glasses among `pieces`.
fn glass_ids<T>(pieces: &[UiPiece<T>]) -> impl Iterator<Item = &Id> {
    pieces.iter().filter_map(|piece| match piece {
        UiPiece::Glass(glass) => Some(glass.id()),
        _ => None,
    })
}

/// The most that the bent layer of window `w`, whose decoration (`insets` around the window's
/// geometry) is drawn as `shown`, may cover where it rests on `out`: its surfaces, its popups and
/// its decoration.
fn bent_picture(
    w: &SceneWindow,
    insets: Insets,
    shown: &UiScene,
    out: &OutputFrame,
) -> Option<Rect<f64, OutputPhysical>> {
    let decoration = decoration_covers(
        w.window.geometry(),
        insets,
        crate::app::decoration::decoration_reach(shown),
        out,
    )?;
    let scale = render_scale_to_smithay(out.scale());
    let surfaces = w.window.bbox_with_popups().to_f64().to_physical(scale);
    let covers = decoration.merge(surfaces.to_i32_up());
    let tree = w.tree_origin(out).ok()?;
    let covers = rect_from_smithay(covers).ok()?.to_f64();
    let at = |x: f64, y: f64| (x + f64::from(tree.x), y + f64::from(tree.y));
    let ((left, top), (right, bottom)) = (
        at(covers.left(), covers.top()),
        at(covers.right(), covers.bottom()),
    );
    Rect::from_edges(left, top, right, bottom).ok()
}

/// Where window `w`'s decoration (`scene`, `insets` around the window's geometry) may draw on
/// `out`, from its surface tree's origin there: its decorated box grown by its reach
/// ([`decoration_reach`], as the scene puts a window on its outputs), out to whole physical
/// px and one more (a shape's element reaches a pixel past its shape). `None` if it does not
/// fit the coordinates.
fn decoration_covers(
    geometry: smithay::utils::Rectangle<i32, smithay::utils::Logical>,
    insets: Insets,
    reach: f64,
    out: &OutputFrame,
) -> Option<Rectangle<i32, Physical>> {
    let s = out.scale().as_f64();
    let edge = |logical: f64, round: fn(f64) -> f64, by: f64| {
        let px = round(logical * s) + by;
        (px.is_finite() && px.abs() < f64::from(i32::MAX / 2)).then_some(px as i32)
    };
    let left = f64::from(geometry.loc.x) - f64::from(insets.left) - reach;
    let top = f64::from(geometry.loc.y) - f64::from(insets.top) - reach;
    let right =
        f64::from(geometry.loc.x) + f64::from(geometry.size.w) + f64::from(insets.right) + reach;
    let bottom =
        f64::from(geometry.loc.y) + f64::from(geometry.size.h) + f64::from(insets.bottom) + reach;
    let (x0, y0) = (edge(left, f64::floor, -1.0)?, edge(top, f64::floor, -1.0)?);
    let (x1, y1) = (edge(right, f64::ceil, 1.0)?, edge(bottom, f64::ceil, 1.0)?);
    Some(Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into()))
}

impl<T: Clone> UiPaint<T> {
    /// The UI decoration of `window` in a scene, if the draw path draws one for it.
    pub(crate) fn scene_ui(&self, window: WindowId) -> Option<SceneUi> {
        self.insets(window).map(|_| SceneUi::of(window))
    }
}

impl State {
    /// Gives the UI decorations of output `id`'s `scene` their pieces from `store`'s
    /// generation (the runtime's, as it makes the frame's scene), with the playback's motion
    /// at `target` (the frame's target presentation time; `None`: now), their glasses as the
    /// output's frame lets them (`State::glass_frame`, drawn with the table `glasses` tells:
    /// the render state that draws the frame; J-5350); the glasses that blur are the effects'
    /// to forget when their windows go, a ghost's when the output draws it no more
    /// (judgment-log 145). Returns the pieces of the scene's overview's cards
    /// (`app::ui::paint::cards`; judgment-log 142), made after the windows' and before the
    /// frame's shader fills are queued (`State::queue_ui_fills`).
    pub(crate) fn paint_ui_decorations<S>(
        &mut self,
        id: OutputId,
        store: &S,
        scene: &mut SceneSnapshot,
        target: Option<koke_time::MonoTime>,
        glasses: &(impl crate::app::effects::OutputGlasses + ?Sized),
    ) -> CardDecorations<VkTexture>
    where
        S: UiTextureStore<Texture = VkTexture> + FillStore<Texture = VkTexture>,
    {
        let backdrops = glasses.backdrop_table();
        let Some(out) = self.output_frame(id) else {
            return CardDecorations::default();
        };
        // An emergency frame drawn in this frame shows what changed since the loop.
        self.follow_emergency_frames();
        let target = target.unwrap_or_else(|| koke_time::Clock::now(&self.clock));
        let size = out.physical_size();
        let mut frame = self.glass_frame(id, (size.w(), size.h()).into(), backdrops);
        let (images, shaders) = self.policy.images_and_shaders();
        let effects = &self.effects;
        // A shader whose trial would refuse it (quarantined) draws the fallback.
        let resolve = |key: &[u8; 32]| {
            fill_shader(shaders, key).filter(|_| effects.may_draw_fill_shader(*key))
        };
        let fills = FillsFrame {
            store,
            shaders: &resolve,
            now: target,
            output: id,
        };
        let cards = attach_with_fills(
            &mut self.ui_paint,
            images,
            store,
            id,
            &out,
            scene,
            &self.ui.motions_at(target),
            Some(&mut frame),
            Some(&fills),
        );
        self.effects.glasses_made(id, frame);
        let ghosts = scene
            .ghosts
            .iter()
            .map(|ghost| (ghost.key, ghost.glass.admitted_ids::<VkTexture>()))
            .collect();
        self.effects.ghosts_drawn(id, ghosts);
        cards
    }

    /// After output `id`'s frame's pieces were made (`State::paint_ui_decorations`): the
    /// shader fills' textures and redraws it asked for go to `store`, before the frame's
    /// submission (which draws them first); the output draws again while a fill is animated,
    /// a texture was made, or a redraw waits for its frame (G6).
    pub(crate) fn queue_ui_fills(
        &mut self,
        id: OutputId,
        store: &mut dyn FillStore<Texture = VkTexture>,
    ) {
        // The user shaders the frame's fills drew are admitted as the effects' are (by the
        // original key: the trial, whose first use writes the marker, and the user watch; the
        // frame's submission uses them, its settled times feed the watch); one refused lets go
        // of its fills.
        let now = koke_time::Clock::now(&self.clock);
        for (key, pipeline) in self.ui_paint.painted_fill_shaders() {
            if !self.admit_shader_drawn(id, key, pipeline, now) {
                self.ui_paint.forget_fill_shader(key);
            }
        }
        if self.ui_paint.queue_fills(id, store).redraw {
            self.redraw_animating(id);
        }
    }

    /// The pipelines the decorations' shader fills want: the ready UI fill shaders their
    /// caches draw (G6; the declared effects' are `State::shader_needs`).
    pub(in crate::app) fn fill_shader_needs(&self) -> Vec<crate::app::shaders::pipelines::Need> {
        use crate::app::shaders::source::{ShaderKey, ShaderKind};
        self.ui_paint
            .fill_shaders()
            .into_iter()
            .filter_map(|key| self.policy.shaders.drawn(&ShaderKey(key), None))
            .filter(|drawn| drawn.kind == ShaderKind::UiFill)
            .map(|drawn| crate::app::shaders::pipelines::Need {
                key: drawn.key,
                kind: drawn.kind,
                shader: drawn.shader,
            })
            .collect()
    }

    /// The exit, once the outputs are gone: the decorations' textures (the texts' rasters and
    /// the declared images' GPU copies) go, as the outputs' own textures do, before the
    /// outputs' census is checked.
    pub(crate) fn let_go_of_ui_textures(&mut self) {
        self.ui_paint.let_go_of_textures();
        self.policy.images_mut().let_go_of_textures();
        self.let_go_of_sky();
    }

    /// Once a loop before the frames: the draw path's run into `store`'s generation
    /// ([`UiPaint::run`]), after letting go of what the outputs and the windows that went
    /// held (a closing window's glasses' blurs once its ghost ended: judgment-log 139); every
    /// output draws again when something new can be drawn.
    pub(crate) fn run_ui_paint<S>(&mut self, store: &mut S) -> UiPaintRan
    where
        S: UiTextureStore<Texture = VkTexture>,
    {
        let outputs_gen = self.outputs.generation();
        if self.ui_paint.needs_follow_outputs(outputs_gen) {
            self.ui_paint.follow_outputs(
                self.outputs
                    .iter()
                    .map(|(id, output)| (id, output.powered && output.lit)),
            );
            self.ui_paint.note_outputs_followed(outputs_gen);
        }
        let windows_gen = self.windows.generation();
        let has_closing = self.closing_windows().next().is_some();
        if self.ui_paint.needs_follow_windows(windows_gen, has_closing) {
            let windows: Vec<WindowId> = self.windows.iter().map(|(id, _)| id).collect();
            // A closing window's glasses stay its own while its ghost blurs them (judgment-log 139).
            let glassed: Vec<WindowId> = if has_closing {
                windows
                    .iter()
                    .copied()
                    .chain(self.closing_windows())
                    .collect()
            } else {
                windows.clone()
            };
            self.effects.follow_windows(&glassed);
            let drawn: Vec<WindowId> = windows.into_iter().chain(self.overlay_keys()).collect();
            self.ui_paint.follow_windows(drawn);
            self.ui_paint
                .note_windows_followed(windows_gen, has_closing);
        }
        // The texts' holders of the shares of windows' frames that ended go (judgment-log 144.7),
        // and those of the window screenshots that ended (judgment-log 149.5, 149.8).
        let shares = self.frame_shares();
        let shots = self.window_shot_viewers();
        if !shares.is_empty() || !shots.is_empty() || self.ui_paint.had_share_or_shot_viewers() {
            self.ui_paint.follow_frame_shares(&shares, &shots);
            self.ui_paint
                .note_share_or_shot_viewers(!shares.is_empty() || !shots.is_empty());
        }
        let resolved = self.poll_window_icons();
        let mut ran = self.ui_paint.run(store, self.policy.images_mut());
        ran.drawn |= resolved;
        if ran.drawn {
            self.redraw_moved();
        }
        ran
    }

    /// After the captures' frames: the text worker is sent what their pieces asked since
    /// [`Self::run_ui_paint`] (`UiPaint::send_text_requests`), so that it answers (and wakes
    /// the loop) though no later loop may come for a hidden window's share (judgment-log 144.7).
    pub(crate) fn send_ui_text_requests(&mut self) {
        self.ui_paint.send_text_requests();
    }
}

/// How a frame draws the shader of `key` for a UI fill: its pipeline once the shader is
/// ready and of the UI fill kind (the declared one, or the copy's of its key), and whether it
/// reads the backdrop; `None` draws the fallback (m7-plan 4.7).
fn fill_shader(
    shaders: &crate::app::shaders::declared::DeclaredShaders,
    key: &[u8; 32],
) -> Option<FillShader> {
    use crate::app::shaders::source::{ShaderKey, ShaderKind};
    let drawn = shaders.drawn(&ShaderKey(*key), None)?;
    (drawn.kind == ShaderKind::UiFill).then(|| FillShader {
        pipeline: koke_render::UserDrawKey {
            shader: drawn.shader.output_sha256,
            vertex: drawn.kind.vertex(),
        },
        backdrop: drawn.shader.shader.checked().samples_bindings[1],
    })
}

#[cfg(all(test, feature = "testkit"))]
mod client_tests;
#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;
#[cfg(all(test, feature = "testkit"))]
mod tests;
#[cfg(all(test, feature = "gpu-tests"))]
mod turned_gpu_tests;
