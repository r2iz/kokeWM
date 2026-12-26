// SPDX-License-Identifier: GPL-3.0-or-later
//! The overlays as an output's frame draws them (ADR-047): each drawn whole into an offscreen
//! image of the renderer's generation when what it shows changed, and that image put on the
//! output's scanout with the overlay's opacity ([`ScanoutShapeElement::picture`]): one that
//! only comes or goes is not drawn again.

use koke_geom::Scale120;
use koke_render::{OffscreenDraw, OffscreenKind};
use koke_time::MonoTime;
use smithay::backend::renderer::element::{Element, Id};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::{Buffer, Physical, Rectangle, Size};

use super::{Made, OverlayOn};
use crate::app::State;
use crate::elements::layer::{ElementState, bounding_rect, element_states};
use crate::elements::scanout::ScanoutShapeElement;
use crate::elements::scene::SceneSnapshot;
use crate::elements::ui::{UiElement, bent_elements};
use crate::geom_bridge::render_scale_to_smithay;
use crate::input::OutputId;
use crate::vk_smithay::layer_store::{ChangeCounter, LayerRevision, LayerStore};
use crate::vk_smithay::renderer::generation::OffscreenImage;
use crate::vk_smithay::renderer::layers::{LayerRenderer, LayerTarget};
use crate::vk_smithay::{VkRenderer, VkSmithayError};
use crate::wm::WindowId;

/// How far past its box an overlay draws (its shadow, a node that comes in from outside), in
/// logical pixels.
const OVERHANG: f64 = 64.0;

/// An overlay's image, and what it covers, in physical pixels from the overlay's corner.
#[derive(Clone, Debug)]
struct Picture {
    image: OffscreenImage,
    covers: Rectangle<i32, Physical>,
}

/// What an overlay's picture shows: its elements, and what it covers.
type Content = (Vec<ElementState>, Rectangle<i32, Physical>);

/// The element that shows an overlay, as it was last shown.
#[derive(Debug)]
struct Shown {
    key: WindowId,
    id: Id,
    commit: CommitCounter,
    opacity: f32,
    content: ChangeCounter<Content>,
}

/// The overlays' pictures, of the renderer's generation.
#[derive(Debug, Default)]
pub(in crate::app) struct OverlayLayers {
    pictures: LayerStore<WindowId, Picture, OffscreenDraw>,
    shown: Vec<Shown>,
    failing: bool,
}

impl OverlayLayers {
    /// Adds the overlays that output `id`'s frame for `target` shows to `scene`, behind its
    /// panels, their pictures drawn for the frame's submission where they changed.
    pub(in crate::app) fn attach(
        &mut self,
        state: &mut State,
        vk: &mut VkRenderer,
        id: OutputId,
        scene: &mut SceneSnapshot,
        target: MonoTime,
    ) {
        self.sweep(state);
        let Some(scale) = state.output_frame(id).map(|out| out.scale()) else {
            return;
        };
        let mut failed = false;
        let overlays = state.overlays_on(id, target);
        if overlays.is_empty() {
            return;
        }
        for overlay in overlays {
            let made = state.overlay_pieces(overlay.key, id, scale, target, vk);
            let Some(made) = made else {
                continue;
            };
            match self.element(vk, &overlay, &made, scale) {
                Ok(element) => scene.scanout_panels.extend(element),
                Err(e) => {
                    if !std::mem::replace(&mut failed, true) && !self.failing {
                        tracing::warn!(%e, "an overlay cannot be drawn: it is not shown");
                    }
                }
            }
        }
        self.failing = failed;
    }

    /// The element that shows `overlay`, of what `made` has at `scale`; `None` if it draws
    /// nothing.
    fn element(
        &mut self,
        vk: &mut VkRenderer,
        overlay: &OverlayOn,
        made: &Made,
        scale: Scale120,
    ) -> Result<Option<ScanoutShapeElement>, VkSmithayError> {
        let place =
            (self.shown.iter().position(|shown| shown.key == overlay.key)).unwrap_or_else(|| {
                self.shown.push(Shown {
                    key: overlay.key,
                    id: Id::new(),
                    commit: CommitCounter::default(),
                    opacity: 0.0,
                    content: ChangeCounter::default(),
                });
                self.shown.len() - 1
            });
        let shown = &mut self.shown[place];
        let kept = (self.pictures.shown(&overlay.key)).filter(|(picture, revision)| {
            made.waits && revision.geometry.1 == scale.wire().get() && vk.holds(&picture.image)
        });
        let picture = match kept {
            Some((picture, _)) => picture,
            None => {
                let mut lr = vk.layer_view();
                let lying: Vec<UiElement<LayerRenderer<'_>>> =
                    bent_elements(&made.pieces.pieces, (0, 0));
                let Some(covers) = covers(&lying, overlay.size, scale) else {
                    return Ok(None);
                };
                let states = element_states(&lying, render_scale_to_smithay(scale));
                let revision = LayerRevision {
                    content: shown.content.count((states, covers)),
                    geometry: ((covers.size.w, covers.size.h), scale.wire().get()),
                    composition: 0,
                    device: lr.renderer().gpu().epoch().get(),
                };
                match self.pictures.current(&overlay.key, &revision) {
                    Some(picture) => picture,
                    None => {
                        let size = Size::<i32, Buffer>::from((covers.size.w, covers.size.h));
                        let fits = (self.pictures)
                            .image(&overlay.key, |p| lr.renderer().holds(&p.image))
                            .and_then(|p| p.image.resized(size));
                        let image = match fits {
                            Some(image) => image,
                            None => lr.renderer().create_offscreen(OffscreenKind::Layer, size)?,
                        };
                        // A piece draws where it lies, whatever its destination: the pieces are
                        // moved onto the image, not the image under them.
                        let onto = (-covers.loc.x, -covers.loc.y);
                        let elements: Vec<UiElement<LayerRenderer<'_>>> =
                            bent_elements(&made.pieces.pieces, onto);
                        let draw = lr.draw_whole(
                            LayerTarget::new(image.clone(), Vec::new()),
                            (0, 0).into(),
                            render_scale_to_smithay(scale),
                            &elements,
                        )?;
                        let picture = Picture { image, covers };
                        (self.pictures).drawing(overlay.key, picture.clone(), revision, draw);
                        shown.commit.increment();
                        picture
                    }
                }
            }
        };
        if std::mem::replace(&mut shown.opacity, overlay.opacity) != overlay.opacity {
            shown.commit.increment();
        }
        let size = picture.image.size();
        Ok(Some(ScanoutShapeElement::picture(
            shown.id.clone(),
            shown.commit,
            picture.image.texture().clone(),
            Rectangle::new(overlay.at + picture.covers.loc, (size.w, size.h).into()),
            overlay.opacity,
        )))
    }

    /// Lets go of the pictures of the overlays that are gone.
    pub(in crate::app) fn sweep(&mut self, state: &State) {
        self.pictures.retain(|key| state.overlay_lives(*key));
        self.shown.retain(|shown| state.overlay_lives(shown.key));
    }

    /// The renderer dropped `draws`: the pictures they were of are drawn again.
    pub(in crate::app) fn dropped(&mut self, draws: &[OffscreenDraw]) {
        self.pictures.dropped(draws);
    }

    /// Lets go of every picture (the renderer's generation ended, or the session does).
    pub(in crate::app) fn clear(&mut self) {
        self.pictures.clear();
    }

    /// How many pictures it keeps.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(in crate::app) fn len(&self) -> usize {
        self.pictures.len()
    }
}

/// What the picture of an overlay of `size` that draws `elements` at `scale` covers, in
/// physical pixels from the overlay's corner; `None` if it draws nothing.
fn covers<E: Element>(
    elements: &[E],
    size: (u32, u32),
    scale: Scale120,
) -> Option<Rectangle<i32, Physical>> {
    let s = scale.as_f64();
    let from = (-OVERHANG * s).floor() as i32;
    let to = |side: u32| ((f64::from(side) + OVERHANG) * s).ceil() as i32;
    let within = Rectangle::from_extremities((from, from), (to(size.0), to(size.1)));
    let scale = render_scale_to_smithay(scale);
    bounding_rect((elements.iter()).filter_map(|e| e.geometry(scale).intersection(within)))
}
