// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows' bent layers (m6-plan U9; ADR-031 decision 45): while fx bends a window on a
//! mesh (wobbly, squeezimize), its decorated layer (`decorated`: its surfaces, its popups and
//! its surface tree, and its UI decoration's pieces drawn whole into one offscreen image),
//! which the mesh bends, so that the decoration bends with the window (M4's known difference
//! closed for the UI decoration: it no longer only follows the mesh's corners). The layer
//! covers what the window's raw layer covers grown by the decoration's reach (its pieces'
//! geometry: the insets, a shadow, a glow), in the physical space of the window's surface
//! tree at the output's scale. A bent window that an overview's card shows too shares the
//! image (judgment-log 142).
//!
//! | Rule | Why |
//! |---|---|
//! | only while fx bends the window, its decoration's pieces made | otherwise the decoration is drawn on its own: once the effect ends the scene asks for no bent layer, and the decoration goes straight back to the direct draw path |
//! | only a window whose surfaces need no adaptation (`RootColor::is_plain`) | the mesh adapts the whole layer, and the decoration never goes through a window's adaptation; a color-managed window keeps M4's path (its decoration mapped onto the box of the mesh's corners) |
//! | the pieces moved by whole px ([`bent_elements`]) | the decoration lies in the layer as it lies on the output, pixel for pixel |
//! | a glass draws its tint in the layer, and its blur on the mesh under the layer where its mask covers it (the user's request of 2026-11-16) | a layer is drawn before any output's scene, with nothing under it to blur: each glass (that the output's frame admitted: its blur area, the output's glass rules) gets a mask of the layer's size in the same layer pass (its coverage in opaque white, moved as the pieces are; what the window's surfaces surely cover cut out while its opacity is 1, as the direct path cuts it), and the scene draws koke-render's mesh glass (`DrawOp::MeshGlass`: the blur of the backdrop under the glass's part of the mesh at each pixel, times the mask through the same mesh) under the layer; a glass refused, or a mask that cannot be had, leaves the tint alone (J-4417's cut candidate) |
//! | while a user's shader draws the mesh, it draws the glasses' masks on it too, with the same values (`DrawOp::ShadedGlass`; before 2026-12-27 no glass was drawn: Q29, J-8312), and a mask holds the layer's own colors, opaque, in the glass's whole shape ([`GlassElement::coverage_showing`]: nothing cut out, as the shader may show the desktop through an opaque client) | the blur stays where the shader keeps the window and goes where it makes the window clear (J-8077), whether it decides so by the place, by its values or by the window's colors; a mask koke-render cannot draw (past the frame's common budget) leaves the tint alone |
//! | the hit path stays on the rest rectangle | the layer is drawn only; the pointer hits the decoration where the window manager has it (ADR-027 decision 5) |
//!
//! The layers and their glass masks live in the renderer's generation and are kept by the
//! raw layers' rules ([`WindowLayers`]): drawn again only when what they show changed (the
//! surfaces' and the pieces' elements, the surfaces' colors; a mask's shapes where they lie in
//! it), cleared by a device rebuild (the next frame of the new device draws them again, the
//! pieces' textures taken up again by the draw path), forgotten when not asked for during a
//! maintenance period or when their windows go.

use std::rc::Rc;
use std::sync::Once;

use koke_geom::{OutputFrame, Scale120};
use smithay::backend::renderer::element::{Element as _, Id};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::desktop::Window;
use smithay::utils::{Physical, Point, Rectangle};

use super::decorated::LayerDecoration;
use super::{LayerKey, LayerRoot, Stored, WindowLayer, WindowLayers, revision_count};
use crate::app::color::planned_colors;
use crate::capture::AllNames;
use crate::elements::color::SceneColor;
use crate::elements::effect::Radii;
use crate::elements::layer::{client_geometry, client_layer_elements, window_layer_elements};
use crate::elements::plane::rounded_coverage;
use crate::elements::scene::{SceneBentGlass, SceneSnapshot, SceneWindowLayer};
use crate::elements::ui::aero::{ClientCover, GlassDrawn, GlassElement, LyingImage};
use crate::elements::ui::{UiElement, UiPiece, bent_elements};
use crate::geom_bridge::{rect_from_smithay, render_scale_to_smithay};
use crate::vk_smithay::layer_store::{ChangeCounter, LayerRevision};
use crate::vk_smithay::renderer::layers::{LayerRenderer, LayerTarget};
use crate::vk_smithay::texture::VkTexture;
use crate::vk_smithay::{VkRenderer, VkSmithayError};

/// What a glass mask shows: its shapes' commits and places in the mask's pixels (the glass's
/// coverage moved into the bent layer, which stays while the window moves by whole px).
#[derive(Debug, PartialEq)]
pub(crate) struct MaskSeen(Vec<(CommitCounter, Rectangle<i32, Physical>)>);

/// The windows of `scene` (by their index) whose UI decoration is drawn into their bent
/// layer, their surfaces in `colors`: fx bends them on a mesh (wobbling or squeezing) and
/// draws them (an alpha above 0), their decoration's pieces are made, and their surfaces need
/// no adaptation.
pub(crate) fn bent_windows(scene: &SceneSnapshot, colors: &SceneColor) -> Vec<usize> {
    scene
        .windows
        .iter()
        .enumerate()
        .filter(|(_, w)| {
            let bent = w.is_bent() && w.glass_is_drawn();
            let pieces = w
                .decoration
                .as_ref()
                .map(|d| &d.ui)
                .is_some_and(|ui| ui.pieces.is_some());
            bent && pieces && colors.window(&w.window).is_plain()
        })
        .map(|(at, _)| at)
        .collect()
}

/// The glasses of a bent window's decoration (`pieces`, front to back) drawn on its mesh under
/// its bent layer: those made for that ([`GlassDrawn::Masked`]) that may blur anew (the output's
/// frame admitted them within its blur area). A glass past the area keeps its blur only where it lies: the bent window draws its
/// tint alone (judgment-log 134, J-10053).
fn mesh_glasses<T>(pieces: &[UiPiece<T>]) -> impl Iterator<Item = &GlassElement> {
    pieces.iter().filter_map(|piece| match piece {
        UiPiece::Glass(glass)
            if glass.blurs_anew() && matches!(glass.drawn(), GlassDrawn::Masked(_)) =>
        {
            Some(&**glass)
        }
        _ => None,
    })
}

impl WindowLayers {
    /// Gives the windows of `scene` (output `out`'s frame) that [`bent_windows`] names their
    /// bent layers at the output's scale (`SceneUi::bent`), drawn again if they changed, the
    /// draws queued for the next submission with the client buffers they read. A window whose
    /// layer cannot be had is drawn as before (warned of once): its decoration mapped onto
    /// the box of its mesh's corners.
    pub(crate) fn attach_bent(
        &mut self,
        vk: &mut VkRenderer,
        scene: &mut SceneSnapshot,
        out: &OutputFrame,
    ) {
        let scale = out.scale();
        for at in bent_windows(scene, &planned_colors()) {
            let w = &scene.windows[at];
            let Ok(loc) = w.tree_origin(out) else {
                continue;
            };
            let Some(pieces) = w
                .decoration
                .as_ref()
                .map(|d| &d.ui)
                .and_then(|ui| ui.pieces.clone())
            else {
                continue;
            };
            let Some(pieces) = pieces.downcast_ref::<Vec<UiPiece<VkTexture>>>() else {
                continue;
            };
            let window = w.window.clone();
            let shaded = w.shaded_on_a_mesh();
            // m6-plan 4.3a's rule: the glass is left out only under what surely covers it,
            // its opacity 1 (fx's too); a user's shader may give the window any.
            let opaque = !shaded && w.visual.as_ref().is_some_and(|v| v.alpha >= 1.0);
            let radii = w.client_radii();
            let frame = LayerDecoration {
                pieces,
                tree: loc,
                client_radii: radii,
                capture: None,
            };
            let layer = match self.bent_layer(vk, &window, frame, scale) {
                Ok(layer) => layer,
                Err(e) => {
                    static TOLD: Once = Once::new();
                    TOLD.call_once(|| {
                        tracing::warn!(
                            %e,
                            "a window's bent layer with its decoration failed: the decoration \
                             is drawn on its own (told once)"
                        );
                    });
                    None
                }
            };
            let Some(layer) = layer else {
                continue;
            };
            let holes = if opaque && mesh_glasses(pieces).next().is_some() {
                surely_covered(vk, &window, loc, scale, radii)
            } else {
                Vec::new()
            };
            let colors = shaded.then(|| lying(&layer, loc)).flatten();
            let mut bent_glasses = Vec::new();
            for (n, glass) in mesh_glasses(pieces).enumerate() {
                let Some(blur) = glass.blur() else {
                    continue;
                };
                let coverage = match &colors {
                    Some(colors) => glass.coverage_showing(&holes, colors),
                    None => glass.coverage(&holes),
                };
                let mask = match self.bent_mask(vk, &window, n, &coverage, &layer, loc, scale) {
                    Ok(mask) => mask,
                    Err(e) => {
                        static TOLD: Once = Once::new();
                        TOLD.call_once(|| {
                            tracing::warn!(
                                %e,
                                "a bent window's glass mask failed: its tint is drawn alone \
                                 (told once)"
                            );
                        });
                        None
                    }
                };
                let Some((image, revision)) = mask else {
                    continue;
                };
                bent_glasses.push(SceneBentGlass {
                    mask: SceneWindowLayer {
                        id: self.element_id(LayerRoot::BentGlass(window.clone(), n)),
                        texture: Rc::new(image.texture().clone()),
                        rect: layer.rect,
                        scale,
                        revision: revision_count(&revision),
                    },
                    blur,
                    commit: glass.current_commit(),
                });
            }
            let id = self.element_id(LayerRoot::Decorated(window));
            if let Some(ui) = scene.windows[at].decoration.as_mut().map(|d| &mut d.ui) {
                ui.bent = Some(SceneWindowLayer {
                    id,
                    texture: Rc::new(layer.image.texture().clone()),
                    rect: layer.rect,
                    scale,
                    revision: revision_count(&layer.revision),
                });
                ui.bent_glasses = bent_glasses;
            }
        }
    }

    /// The id of the element that draws the layer of `root` in scenes, while its window lives.
    pub(super) fn element_id(&mut self, root: LayerRoot) -> Id {
        match self.ids.iter().find(|(r, _)| *r == root) {
            Some((_, id)) => id.clone(),
            None => {
                let id = Id::new();
                self.ids.push((root, id.clone()));
                id
            }
        }
    }

    /// The mask of `window`'s `n`th glass (front to back) in its bent layer `layer`, the
    /// window's surface tree's origin at `loc` on the output, at `scale`: the glass's
    /// `coverage` where it lies there, moved by whole px into the layer as its pieces are, in
    /// an image of the layer's size kept by the layers' rules (drawn again only when what it
    /// shows changed). `None` if the glass covers nothing, or its move into the layer does not
    /// fit the coordinates.
    #[allow(
        clippy::too_many_arguments,
        reason = "the window, its glass, its layer and where it lies"
    )]
    fn bent_mask(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        n: usize,
        coverage: &[UiPiece<VkTexture>],
        layer: &WindowLayer,
        loc: Point<i32, Physical>,
        scale: Scale120,
    ) -> Result<
        Option<(
            crate::vk_smithay::renderer::generation::OffscreenImage,
            LayerRevision,
        )>,
        VkSmithayError,
    > {
        let smithay_scale = render_scale_to_smithay(scale);
        let mut lr = vk.layer_view();
        let device = lr.renderer().gpu().epoch().get();
        let rect = layer.rect;
        // As the layer's pieces move (judgment-log 145: in `i32` whatever a client places).
        let into_layer = |corner: i32, origin: i32| corner.checked_add(origin)?.checked_neg();
        let (Some(x), Some(y)) = (into_layer(rect.loc.x, loc.x), into_layer(rect.loc.y, loc.y))
        else {
            return Ok(None);
        };
        let by = (x, y);
        let elements: Vec<UiElement<LayerRenderer<'_>>> = bent_elements(coverage, by);
        if elements.is_empty() {
            return Ok(None);
        }
        let key = LayerKey {
            root: LayerRoot::BentGlass(window.clone(), n),
            scale,
        };
        let seen = MaskSeen(
            elements
                .iter()
                .map(|e| (e.current_commit(), e.geometry(smithay_scale)))
                .collect(),
        );
        let at = match self.masks.iter().position(|(k, _)| *k == key) {
            Some(at) => at,
            None => {
                self.masks.push((key.clone(), ChangeCounter::default()));
                self.masks.len() - 1
            }
        };
        let revision = LayerRevision {
            content: self.masks[at].1.count(seen),
            geometry: layer.revision.geometry,
            composition: 0,
            device,
        };
        if let Some(stored) = self.store.current(&key, &revision) {
            return Ok(Some((stored.image, revision)));
        }
        let size =
            smithay::utils::Size::<i32, smithay::utils::Buffer>::from((rect.size.w, rect.size.h));
        let kept = self
            .store
            .image(&key, |stored| lr.renderer().holds(&stored.image))
            .and_then(|stored| stored.image.resized(size));
        let image = match kept {
            Some(image) => image,
            None => lr
                .renderer()
                .create_offscreen(koke_render::OffscreenKind::Layer, size)?,
        };
        let origin = Point::<i32, Physical>::from((0, 0));
        let target = LayerTarget::new(image.clone(), Vec::new());
        let draw = lr.draw_whole(target, origin, smithay_scale, &elements)?;
        let stored = Stored {
            image: image.clone(),
            decodes: Vec::new(),
            names: AllNames::default(),
        };
        self.store.drawing(key, stored, revision, draw);
        Ok(Some((image, revision)))
    }
}

/// What bent layer `layer` shows where its window rests on the output, the window's surface
/// tree's origin at `loc` there; `None` for an empty one.
fn lying(layer: &WindowLayer, loc: Point<i32, Physical>) -> Option<LyingImage<VkTexture>> {
    let Rectangle { loc: corner, size } = layer.rect;
    let (left, top) = (
        f64::from(loc.x) + f64::from(corner.x),
        f64::from(loc.y) + f64::from(corner.y),
    );
    let (right, bottom) = (left + f64::from(size.w), top + f64::from(size.h));
    Some(LyingImage {
        texture: layer.image.texture().clone(),
        size: (size.w.try_into().ok()?, size.h.try_into().ok()?),
        at: koke_geom::Rect::from_edges(left, top, right, bottom).ok()?,
        identity: revision_count(&layer.revision),
    })
}

/// What `window`'s surfaces at `scale` surely cover where its surface tree's origin lies at
/// `loc` on the output (absolute physical px: opaque, m6-plan 4.3a's rule), drawn by `vk`, as
/// its bent layer places them (made at the tree's origin and moved by whole px: F2b-b-3,
/// J-11567); a part that does not fit the coordinates there is left out (judgment-log 145: the
/// glass's mask then keeps it).
fn surely_covered(
    vk: &mut VkRenderer,
    window: &Window,
    loc: Point<i32, Physical>,
    scale: Scale120,
    radii: Radii,
) -> Vec<Rectangle<i32, Physical>> {
    let smithay_scale = render_scale_to_smithay(scale);
    let mut lr = vk.layer_view();
    let origin = Point::<i32, Physical>::from((0, 0));
    let color = planned_colors();
    let surfaces = if radii == Radii::SQUARE {
        window_layer_elements(&mut lr, window, origin, smithay_scale, &color)
    } else {
        client_layer_elements(&mut lr, window, origin, smithay_scale, &color)
    };
    let covered: Vec<_> = ClientCover::of_elements(&surfaces, smithay_scale)
        .rects()
        .iter()
        .filter_map(|r| {
            let at = Point::from((r.loc.x.checked_add(loc.x)?, r.loc.y.checked_add(loc.y)?));
            let moved = Rectangle::new(at, r.size);
            rect_from_smithay(moved).ok().map(|_| moved)
        })
        .collect();
    if radii == Radii::SQUARE {
        covered
    } else {
        client_geometry(window, loc, scale)
            .ok()
            .map_or_else(Vec::new, |client| rounded_coverage(&covered, client, radii))
    }
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "gpu-tests"))]
pub(crate) mod glass_gpu_tests;
#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;
