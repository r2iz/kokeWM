// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows' decorated layers (m6-plan U9's composition; judgment-log 142): a window's
//! surfaces (its popups and its surface tree) and its UI decoration's pieces drawn whole into
//! one offscreen image at a scale, the surfaces in front of the pieces, in the physical space
//! of the window's surface tree. The pieces are moved there by whole px from where they lie on
//! an output ([`bent_elements`]: a glass left out, its tint drawn), so that the decoration lies
//! in the layer as it lay on the output, pixel for pixel (a blend mixed in the layer: a Screen
//! or a Multiply piece where the layer is transparent under it, over the desktop on the
//! output, looks otherwise than on the output, judgment-log 145). The layer covers what the
//! window's raw layer covers grown by what the pieces draw (the insets, a shadow, a glow).
//!
//! Four users: a window fx bends on a mesh (`bent`: the mesh bends the one image), an
//! overview's thumbnail of a decorated window (`app::thumbnails`: its card shows the frame),
//! a share of a window's frame (`app::capture::offscreen`, with pieces of the share's own:
//! `app::ui::paint::captures`; judgment-log 144.3), and a window's screenshot (with pieces of
//! the shot's own: `app::ui::paint::shots`; judgment-log 149.5). A window bent and carded
//! shares the image (the same pieces, the same tree's origin, the same revision); its shares
//! have a key of their own ([`WindowLayers::share_layer`]: their pieces differ), and each
//! screenshot one of its own, dressed or raw ([`WindowLayers::shot_layer`]: no stream reads or
//! counts it; it is forgotten when the shot's draw ends). A rounded client whose tree is not
//! one element is drawn through the window's shared client layer (`LayerRoot::Client`) at the
//! scale whoever asks: a screenshot's layer too.
//!
//! Kept by the raw layers' rules ([`WindowLayers`]): drawn again only when what it shows
//! changed (its surfaces' and its pieces' elements where they lie in the tree's space, the
//! surfaces' colors), with what changed counted element by element as a raw layer's,
//! cleared by a device rebuild, forgotten when not asked for during a maintenance period or
//! when its window goes. Only for a window whose surfaces need no
//! adaptation (the callers' rule: one image cannot be adapted for its surfaces and not for its
//! decoration).

use std::sync::Arc;

use koke_geom::{Homography, Scale120};
use koke_render::ops::TextureColor;
use smithay::backend::renderer::ImportAll;
use smithay::backend::renderer::element::utils::{
    CropRenderElement, Relocate, RelocateRenderElement,
};
use smithay::backend::renderer::element::{Element, render_elements};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::desktop::Window;
use smithay::utils::{Physical, Point, Rectangle};

use super::{
    Keeping, KeptLayer, LayerChange, LayerKey, LayerRoot, Stored, WindowLayer, WindowLayers,
};
use crate::app::capture::names_shown;
use crate::app::color::planned_colors;
use crate::app::color::revision::WindowColors;
use crate::capture::Names;
use crate::elements::commit::{DrawnBits, commit_of};
use crate::elements::effect::{EffectRenderer, PlaneEffect, Radii, RoundedArea};
use crate::elements::layer::{
    LayerSurfaceElement, bounding_rect, client_geometry, client_layer_elements, layer_geometry,
    popup_layer_elements, sample_client, window_layer_elements,
};
use crate::elements::plane::PlaneElement;
use crate::elements::ui::{UiElement, UiPiece, bent_elements, text_names};
use crate::geom_bridge::{rect_from_smithay, render_scale_to_smithay};
use crate::vk_smithay::layer_store::LayerRevision;
use crate::vk_smithay::renderer::layers::{LayerRenderer, LayerTarget};
use crate::vk_smithay::texture::VkTexture;
use crate::vk_smithay::{VkRenderer, VkSmithayError};

render_elements! {
    /// An element of a decorated layer: one of the window's surfaces (where it is counted, at
    /// the tree's origin, or moved from there into the image by whole px), or a piece of its
    /// UI decoration.
    pub(crate) DecoratedElement<R> where R: EffectRenderer + ImportAll;
    Surface = LayerSurfaceElement<R>,
    Moved = RelocateRenderElement<LayerSurfaceElement<R>>,
    Client = PlaneElement<R>,
    Clipped = CropRenderElement<RelocateRenderElement<LayerSurfaceElement<R>>>,
    Ui = UiElement<R>,
}

/// Decoration pieces (of textures `T`) and the client clip in the output's physical space.
pub(crate) struct LayerDecoration<'a, T = VkTexture> {
    pub(crate) pieces: &'a [UiPiece<T>],
    pub(crate) tree: Point<i32, Physical>,
    pub(crate) client_radii: Radii,
    /// What a frame share that cannot lease a masked layer captures, in the window's surface
    /// tree's physical space: the layer shows the rectangular client and its popups cut to it
    /// (`None`: not cut).
    pub(crate) capture: Option<Rectangle<i32, Physical>>,
}

impl<T> Clone for LayerDecoration<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for LayerDecoration<'_, T> {}

impl<T> LayerDecoration<'_, T> {
    /// The rounded client and its popups for cases that cannot draw the decoration.
    pub(crate) fn client_only(client_radii: Radii) -> Self {
        Self {
            pieces: &[],
            tree: (0, 0).into(),
            client_radii,
            capture: None,
        }
    }

    /// The rectangular client and its popups of a frame share that cannot lease a masked
    /// layer, cut to its `capture` (UB4-8).
    pub(crate) fn clipped_share(capture: Rectangle<i32, Physical>) -> Self {
        Self {
            capture: Some(capture),
            ..Self::client_only(Radii::SQUARE)
        }
    }

    /// The whole boxes of its pieces' glasses, where they lie: what a layer that a mesh bends
    /// covers besides what its pieces draw (a clear glass draws nothing there).
    fn glasses(&self) -> impl Iterator<Item = Rectangle<i32, Physical>> {
        self.pieces.iter().filter_map(|piece| match piece {
            UiPiece::Glass(glass) => glass.whole(),
            _ => None,
        })
    }

    /// The names that count for the layer of `window` it draws: those of the window's contents,
    /// and those of the decoration's texts, which follow them later.
    pub(crate) fn names(self, window: &Window) -> Vec<Arc<Names>> {
        let mut names = names_shown(window);
        names.extend(text_names(self.pieces));
        names
    }

    /// The layer of `window` it draws: one key for a window's cut shares whatever their
    /// captures (UB4-8), its rounded client, or its decorated layer.
    fn root(self, window: &Window) -> LayerRoot {
        if self.capture.is_some() {
            LayerRoot::ClippedShare(window.clone())
        } else if self.pieces.is_empty() && self.client_radii != Radii::SQUARE {
            LayerRoot::RoundedClient(window.clone())
        } else {
            LayerRoot::Decorated(window.clone())
        }
    }
}

/// What a screenshot's own layer of a window shows (judgment-log 149.5).
pub(crate) enum ShotLayer<'a, T = VkTexture> {
    /// The window's surfaces and the shot's pieces.
    Dressed(LayerDecoration<'a, T>),
    /// The window's surfaces and popups alone (no decoration).
    Raw,
}

/// Why a decorated layer was not drawn.
#[derive(Debug)]
pub(crate) enum LayerFailed {
    /// The renderer refused the layer an image ([`refused_an_image`]): a share of the window's
    /// frame then shows it undressed, from its raw layer (judgment-log 144.3, 144.7).
    Refused(VkSmithayError),
    /// Anything else: its draw could not be queued, the device was lost.
    Failed(VkSmithayError),
}

impl LayerFailed {
    /// The renderer's error.
    pub(crate) fn into_error(self) -> VkSmithayError {
        match self {
            Self::Refused(e) | Self::Failed(e) => e,
        }
    }

    /// A failure to lease the layer's image `e`.
    fn of_lease(e: VkSmithayError) -> Self {
        if refused_an_image(&e) {
            Self::Refused(e)
        } else {
            Self::Failed(e)
        }
    }
}

/// Whether the lease of a layer's image failed with `e` because the renderer refuses the image
/// (Codex's review of the capdeco step, 4): past the pool's budget, or past what the device draws
/// (an edge past its largest image, a size past the coordinates), where a smaller layer would
/// still be drawn.
fn refused_an_image(e: &VkSmithayError) -> bool {
    use koke_gpu::{ContractError, GpuError};
    use koke_render::RenderError;
    matches!(
        e,
        VkSmithayError::Render(
            RenderError::OverBudget { .. }
                | RenderError::Gpu(GpuError::Contract(ContractError::OutOfBounds { .. }))
        ) | VkSmithayError::InvalidSize
    )
}

/// What a window's decorated layer is to show now: what it covers in the window's surface
/// tree's physical space, where the tree's origin lies in the layer's own pixels and how far
/// the pieces move from the output into them, the window's geometry there, and its revision.
struct DecoratedSeen {
    key: LayerKey,
    rect: Rectangle<i32, Physical>,
    tree_at: Point<i32, Physical>,
    by: (i32, i32),
    geometry: Rectangle<i32, Physical>,
    revision: LayerRevision,
    change: LayerChange,
}

impl WindowLayers {
    /// What the decorated layer of `window` at `scale` with its decoration's `pieces` (where
    /// they lie on an output on which the window's surface tree's origin is at `tree`) is to
    /// show now, without drawing it, and the window's geometry in its surface tree's physical
    /// space now (as [`Self::revision`] has a raw layer's): `None` if it would show nothing, or
    /// does not fit the coordinates. A thumbnail that copies the layer of this revision still
    /// shows the window as it is.
    pub(crate) fn decorated_revision(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        frame: LayerDecoration<'_>,
        scale: Scale120,
    ) -> Option<(LayerRevision, Rectangle<i32, Physical>)> {
        let mut lr = vk.layer_view();
        let device = lr.renderer().gpu().epoch().get();
        let root = frame.root(window);
        self.decorated_seen(&mut lr, device, &root, window, frame, scale)
            .map(|seen| (seen.revision, seen.geometry))
    }

    /// The decorated layer of `window` at `scale` with `pieces` lying around `tree` (as
    /// [`Self::decorated_revision`]): the one kept if it still shows the same, else drawn
    /// again (into the image it had, if that is of the size class needed, or a new one of the
    /// pool), its draw queued for the next submission with the client buffers it reads.
    /// `None` if it would show nothing.
    pub(crate) fn decorated_layer(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        frame: LayerDecoration<'_>,
        scale: Scale120,
    ) -> Result<Option<WindowLayer>, VkSmithayError> {
        let root = frame.root(window);
        self.root_decorated_layer(vk, &root, window, frame, scale)
            .map_err(LayerFailed::into_error)
    }

    pub(super) fn bent_layer(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        frame: LayerDecoration<'_>,
        scale: Scale120,
    ) -> Result<Option<WindowLayer>, VkSmithayError> {
        let root = bent_root::<LayerRenderer<'_>>(window, frame);
        self.root_decorated_layer(vk, &root, window, frame, scale)
            .map_err(LayerFailed::into_error)
    }

    /// `window`'s client at `scale` through its corners rounded by `client_radii`, without its
    /// popups ([`LayerRoot::ShadedClient`]: what a user's shader samples of a rounded window;
    /// UB4-2), as [`Self::decorated_layer`] has a layer.
    pub(crate) fn shaded_client_layer(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        client_radii: Radii,
        scale: Scale120,
    ) -> Result<Option<WindowLayer>, VkSmithayError> {
        let root = LayerRoot::ShadedClient(window.clone());
        self.client_composite(vk, &root, window, client_radii, scale)
    }

    pub(super) fn client_composite(
        &mut self,
        vk: &mut VkRenderer,
        root: &LayerRoot,
        window: &Window,
        client_radii: Radii,
        scale: Scale120,
    ) -> Result<Option<WindowLayer>, VkSmithayError> {
        let frame = LayerDecoration::client_only(client_radii);
        self.root_decorated_layer(vk, root, window, frame, scale)
            .map_err(LayerFailed::into_error)
    }

    /// The decorated layer of a share of `window` at `scale` with the share's `pieces` lying
    /// around `tree` (judgment-log 144.3), as [`Self::decorated_layer`] has one, under a key of
    /// its own: every share of the window at that scale draws it, and no card or bent window
    /// does (their pieces are other ones: Codex's F6 of the plan). `None`: it would show
    /// nothing, or its box or the moves into it do not fit the coordinates.
    pub(crate) fn share_layer(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        frame: LayerDecoration<'_>,
        scale: Scale120,
    ) -> Result<Option<WindowLayer>, LayerFailed> {
        let root = LayerRoot::Shared(window.clone());
        self.root_decorated_layer(vk, &root, window, frame, scale)
    }

    pub(crate) fn share_client_layer(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        client_radii: Radii,
        scale: Scale120,
    ) -> Result<Option<WindowLayer>, LayerFailed> {
        let frame = LayerDecoration::client_only(client_radii);
        let root = frame.root(window);
        self.root_decorated_layer(vk, &root, window, frame, scale)
    }

    pub(crate) fn clipped_share_layer(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        scale: Scale120,
        capture: Rectangle<i32, Physical>,
    ) -> Result<Option<WindowLayer>, LayerFailed> {
        vk.sweep_caches();
        vk.maintain_offscreen(koke_time::Clock::now(&crate::app::clock::MonotonicClock))
            .map_err(|e| LayerFailed::Failed(koke_render::RenderError::Gpu(e).into()))?;
        let frame = LayerDecoration::clipped_share(capture);
        let root = frame.root(window);
        self.root_decorated_layer(vk, &root, window, frame, scale)
    }

    /// The size of screenshot `shot`'s layer of `window` at `scale` showing `kind` now,
    /// without drawing it (what its image is to cover: the window's surfaces and popups, its
    /// geometry, and what its pieces draw); `None` if it would show nothing, or does not fit
    /// the coordinates. Counts what the layer shows under the shot's own key.
    pub(crate) fn shot_extent(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        kind: ShotLayer<'_>,
        scale: Scale120,
        shot: u64,
    ) -> Option<smithay::utils::Size<i32, Physical>> {
        let mut lr = vk.layer_view();
        let device = lr.renderer().gpu().epoch().get();
        self.shot_seen(&mut lr, device, window, kind, scale, shot)
    }

    /// Screenshot `shot`'s layer of `window` at `scale` showing `kind`: drawn into an image
    /// of the pool (its draw queued for the next submission), as [`Self::share_layer`] has
    /// a share's, under the shot's own key ([`LayerRoot::Shot`]). `None` if it would show
    /// nothing.
    pub(crate) fn shot_layer(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        kind: ShotLayer<'_>,
        scale: Scale120,
        shot: u64,
    ) -> Result<Option<WindowLayer>, LayerFailed> {
        let root = LayerRoot::Shot(window.clone(), shot);
        match kind {
            ShotLayer::Dressed(frame) => self.root_decorated_layer(vk, &root, window, frame, scale),
            ShotLayer::Raw => self
                .root_layer(vk, &root, scale)
                .map_err(LayerFailed::of_lease),
        }
    }

    /// What [`Self::shot_extent`] finds, with `r`'s elements on the renderer's generation
    /// `device`.
    fn shot_seen<R>(
        &mut self,
        r: &mut R,
        device: u64,
        window: &Window,
        kind: ShotLayer<'_, R::TextureId>,
        scale: Scale120,
        shot: u64,
    ) -> Option<smithay::utils::Size<i32, Physical>>
    where
        R: EffectRenderer + ImportAll,
        R::TextureId: Clone + 'static,
    {
        let root = LayerRoot::Shot(window.clone(), shot);
        match kind {
            ShotLayer::Dressed(frame) => self
                .decorated_seen(r, device, &root, window, frame, scale)
                .map(|seen| seen.rect.size),
            ShotLayer::Raw => self
                .observe(r, device, &root, scale)
                .map(|seen| seen.rect.size),
        }
    }

    /// The decorated layer of `root` (`window`'s, of either use), as
    /// [`Self::decorated_layer`] has one.
    fn root_decorated_layer(
        &mut self,
        vk: &mut VkRenderer,
        root: &LayerRoot,
        window: &Window,
        frame: LayerDecoration<'_>,
        scale: Scale120,
    ) -> Result<Option<WindowLayer>, LayerFailed> {
        let smithay_scale = render_scale_to_smithay(scale);
        let mut lr = vk.layer_view();
        let device = lr.renderer().gpu().epoch().get();
        let Some(DecoratedSeen {
            key,
            rect,
            tree_at,
            by,
            geometry,
            revision,
            change,
        }) = self.decorated_seen(&mut lr, device, root, window, frame, scale)
        else {
            return Ok(None);
        };
        let decodes: Vec<_> = planned_colors().window(window).decodes().copied().collect();
        let names = frame.names(window);
        let layer = |stored: Stored| WindowLayer {
            image: stored.image,
            rect,
            geometry,
            revision,
            change,
            decodes: stored.decodes,
            names: stored.names,
        };
        let shown = |image| Stored {
            image,
            decodes,
            names,
        };
        if let Some(stored) = self.store.current(&key, &revision) {
            return Ok(Some(layer(shown(stored.image))));
        }
        let rounded = frame.client_radii != Radii::SQUARE;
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
                .create_offscreen(koke_render::OffscreenKind::Layer, size)
                .map_err(LayerFailed::of_lease)?,
        };
        let color = planned_colors();
        let mut inputs = Vec::new();
        let client = if rounded {
            let Ok(place) = client_geometry(window, tree_at, scale) else {
                return Ok(None);
            };
            let direct = {
                let elements =
                    client_layer_elements(&mut lr, window, tree_at, smithay_scale, &color);
                match elements.as_slice() {
                    [element] => element
                        .sample_exact_client(smithay_scale, place)
                        .inspect(|_| {
                            inputs.push(element.buffer().clone());
                        }),
                    _ => None,
                }
            };
            let (sample, color, alpha) = if let Some(direct) = direct {
                direct
            } else {
                let Some(client) = self
                    .client_layer(vk, window, scale)
                    .map_err(LayerFailed::of_lease)?
                else {
                    return Ok(None);
                };
                let Some(sample) =
                    sample_client(client.image.texture().clone(), client.rect, tree_at, place)
                else {
                    return Ok(None);
                };
                (sample, TextureColor::BLEND_SPACE, 1.0)
            };
            Some((place, sample, color, alpha))
        } else {
            None
        };
        let mut lr = vk.layer_view();
        let rectangular = frame.capture.is_some();
        // The surfaces as they are counted (`decorated_seen`: made at the tree's origin), moved
        // into the image by whole px: a surface at a negative half pixel lies in the image
        // where it was counted, and where a bent window's glass mask leaves it out (J-11567,
        // F2b-b-3: made at `tree_at`, it would round to the next pixel).
        let origin = Point::<i32, Physical>::from((0, 0));
        let moved =
            |surface| RelocateRenderElement::from_element(surface, tree_at, Relocate::Relative);
        let surfaces = if !rounded && !rectangular {
            window_layer_elements(&mut lr, window, origin, smithay_scale, &color)
        } else if !draws_popups(root) {
            Vec::new()
        } else {
            popup_layer_elements(&mut lr, window, origin, smithay_scale, &color)
        };
        inputs.extend(surfaces.iter().map(|s| s.buffer().clone()));
        let mut elements: Vec<DecoratedElement<LayerRenderer<'_>>> = surfaces
            .into_iter()
            .map(|s| DecoratedElement::Moved(moved(s)))
            .collect();
        if rectangular {
            let Ok(clip) = client_geometry(window, tree_at, scale) else {
                return Ok(None);
            };
            for surface in client_layer_elements(&mut lr, window, origin, smithay_scale, &color) {
                let buffer = surface.buffer().clone();
                let surface = moved(surface);
                if rect_from_smithay(surface.geometry(smithay_scale)).is_ok()
                    && let Some(cropped) =
                        CropRenderElement::from_element(surface, smithay_scale, clip)
                {
                    inputs.push(buffer);
                    elements.push(DecoratedElement::Clipped(cropped));
                }
            }
        }
        if let Some((place, sample, color, alpha)) = client {
            let plane = rect_from_smithay(place).ok().and_then(|place| {
                PlaneElement::new(
                    smithay::backend::renderer::element::Id::new(),
                    CommitCounter::default(),
                    sample.texture,
                    sample.src,
                    sample.transform,
                    PlaneEffect {
                        area: RoundedArea {
                            rect: place.to_f64(),
                            radii: frame.client_radii,
                        },
                        transform: Homography::identity(),
                        tint: [alpha; 4],
                        color,
                    },
                )
            });
            let Some(plane) = plane else {
                return Ok(None);
            };
            elements.push(DecoratedElement::Client(plane));
        }
        elements.extend(
            bent_elements(frame.pieces, by)
                .into_iter()
                .map(DecoratedElement::Ui),
        );
        let draw = lr
            .draw_whole(
                LayerTarget::new(image.clone(), inputs),
                Point::from((0, 0)),
                smithay_scale,
                &elements,
            )
            .map_err(LayerFailed::Failed)?;
        let stored = shown(image);
        self.store.drawing(key, stored.clone(), revision, draw);
        Ok(Some(layer(stored)))
    }

    /// The decorated layer of `window` at `scale` with `pieces` lying around `tree` (as
    /// [`Self::decorated_revision`]) as it is kept, without drawing it (as [`Self::kept`] has
    /// a raw layer, kept as `keeping` says).
    pub(crate) fn kept_decorated(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        frame: LayerDecoration<'_>,
        scale: Scale120,
        keeping: Keeping,
    ) -> Option<KeptLayer> {
        let mut lr = vk.layer_view();
        let device = lr.renderer().gpu().epoch().get();
        let root = frame.root(window);
        let DecoratedSeen {
            key,
            rect,
            geometry,
            revision,
            change,
            ..
        } = self.decorated_seen(&mut lr, device, &root, window, frame, scale)?;
        let decodes = planned_colors().window(window).decodes().copied().collect();
        self.kept_as(
            &key,
            &revision,
            (decodes, frame.names(window)),
            keeping,
            |stored, revision| WindowLayer {
                image: stored.image,
                rect,
                geometry,
                revision,
                change,
                decodes: stored.decodes,
                names: stored.names,
            },
        )
    }

    /// What the decorated layer of `root` (`window`'s) at `scale` with `pieces` lying around
    /// `tree` shows now (`r`'s elements of its surfaces and of its pieces in the surface
    /// tree's space, made once: judgment-log 142, D11), on the renderer's generation `device`,
    /// and the count of that, which goes on when it changed, with what changed (each element's
    /// change, as a raw layer's: judgment-log 144.3); `None` if it shows nothing, or if its box
    /// or the moves into it do not fit the coordinates (judgment-log 145: a client places its
    /// subsurfaces, and its window's geometry in its surface, anywhere). The pieces' elements
    /// are where they lie in the tree's space whatever the window's place on the output (they
    /// move by whole px), so the layer's box and contents follow from them. A layer cut to a
    /// share's capture holds the capture in its revision (UB4-8: one key whatever the capture).
    fn decorated_seen<R>(
        &mut self,
        r: &mut R,
        device: u64,
        root: &LayerRoot,
        window: &Window,
        frame: LayerDecoration<'_, R::TextureId>,
        scale: Scale120,
    ) -> Option<DecoratedSeen>
    where
        R: EffectRenderer + ImportAll,
        R::TextureId: Clone + 'static,
    {
        let smithay_scale = render_scale_to_smithay(scale);
        let color = planned_colors();
        let origin = Point::<i32, Physical>::from((0, 0));
        let clipped = frame.client_radii != Radii::SQUARE || frame.capture.is_some();
        let surfaces = if clipped {
            client_layer_elements(r, window, origin, smithay_scale, &color)
        } else {
            window_layer_elements(r, window, origin, smithay_scale, &color)
        };
        let popups = if clipped && draws_popups(root) {
            popup_layer_elements(r, window, origin, smithay_scale, &color)
        } else {
            Vec::new()
        };
        let to_tree = (frame.tree.x.checked_neg()?, frame.tree.y.checked_neg()?);
        let decoration: Vec<UiElement<R>> = bent_elements(frame.pieces, to_tree);
        let geometry = layer_geometry(window.geometry(), scale);
        let clip = if clipped {
            client_geometry(window, origin, scale).ok()?
        } else {
            geometry
        };
        // The raw layer's box (its surfaces and the window's geometry) and the pieces' reach.
        let rect = if let Some(capture) = frame.capture {
            let capture_rect = rect_from_smithay(capture).ok()?;
            bounding_rect(
                popups
                    .iter()
                    .map(|e| e.geometry(smithay_scale))
                    .chain(std::iter::once(clip))
                    .filter_map(|r| {
                        let part = rect_from_smithay(r).ok()?.intersection(&capture_rect)?;
                        Some(crate::geom_bridge::rect_to_smithay(part))
                    }),
            )?
        } else {
            let glasses = if matches!(root, LayerRoot::Bent(_)) {
                (frame.glasses())
                    .map(|r| {
                        let (x, y) = (r.loc.x, r.loc.y);
                        let at = (x.checked_add(to_tree.0)?, y.checked_add(to_tree.1)?);
                        Some(Rectangle::new(at.into(), r.size))
                    })
                    .collect::<Option<Vec<_>>>()?
            } else {
                Vec::new()
            };
            bounding_rect(
                surfaces
                    .iter()
                    .filter(|_| !clipped)
                    .chain(&popups)
                    .map(|e| e.geometry(smithay_scale))
                    .chain(std::iter::once(geometry))
                    .chain(clipped.then_some(clip))
                    .chain(decoration.iter().map(|e| e.geometry(smithay_scale)))
                    .chain(glasses),
            )?
        };
        // Drawn in the layer's own pixels: the tree's origin at minus the layer's corner, the
        // pieces moved from the output by that and minus the tree's origin there.
        let tree_at =
            Point::<i32, Physical>::from((rect.loc.x.checked_neg()?, rect.loc.y.checked_neg()?));
        let by = (
            rect.loc.x.checked_add(frame.tree.x)?.checked_neg()?,
            rect.loc.y.checked_add(frame.tree.y)?.checked_neg()?,
        );
        let key = LayerKey {
            root: root.clone(),
            scale,
        };
        // Surfaces first, as they are counted (and drawn: moved from here by whole px,
        // J-11567).
        let elements: Vec<DecoratedElement<R>> = popups
            .into_iter()
            .chain(surfaces)
            .map(DecoratedElement::Surface)
            .chain(decoration.into_iter().map(DecoratedElement::Ui))
            .collect();
        let (content, change) =
            self.count_shown(&key, &elements, smithay_scale, WindowColors::of(window));
        Some(DecoratedSeen {
            key,
            rect,
            tree_at,
            by,
            geometry,
            revision: LayerRevision {
                content,
                geometry: ((rect.size.w, rect.size.h), scale.wire().get()),
                // A bent layer's box follows its glasses too, which are no elements it counts:
                // where it starts is told here.
                composition: match root {
                    LayerRoot::Bent(_) => revision_of(&(frame.client_radii.0, clip, rect)),
                    _ if clipped => revision_of(&(frame.client_radii.0, clip, frame.capture)),
                    _ => 0,
                },
                device,
            },
            change,
        })
    }
}

fn draws_popups(root: &LayerRoot) -> bool {
    !matches!(root, LayerRoot::Bent(_) | LayerRoot::ShadedClient(_))
}

/// The layer of `window` a mesh bends with `frame`'s pieces: the one a card shows too, but for
/// a rounded window, whose popups lie above the mesh, and for a decoration with a glass past
/// what its pieces draw (a clear one), which the card's layer does not cover.
fn bent_root<R>(window: &Window, frame: LayerDecoration<'_, R::TextureId>) -> LayerRoot
where
    R: EffectRenderer,
    R::TextureId: Clone,
{
    let scale = smithay::utils::Scale::from(1.0);
    let drawn: Vec<UiElement<R>> = bent_elements(frame.pieces, (0, 0));
    let drawn = bounding_rect(drawn.iter().map(|e| e.geometry(scale))).unwrap_or_default();
    let shared = frame.client_radii == Radii::SQUARE
        && frame.glasses().all(|glass| drawn.contains_rect(glass));
    if shared {
        LayerRoot::Decorated(window.clone())
    } else {
        LayerRoot::Bent(window.clone())
    }
}

/// `drawn`'s [`commit_of`] as a part of a layer's revision.
fn revision_of(drawn: &impl DrawnBits) -> u64 {
    commit_of(drawn)
        .distance(Some(CommitCounter::default()))
        .expect("distance from the first commit") as u64
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use koke_geom::Scale120;
    use smithay::backend::renderer::Color32F;
    use smithay::backend::renderer::element::solid::SolidColorRenderElement;
    use smithay::backend::renderer::element::{Element, Id, Kind};
    use smithay::backend::renderer::utils::{CommitCounter, DamageSet};
    use smithay::desktop::Window;
    use smithay::utils::{Buffer, Physical, Rectangle, Scale};

    use super::super::{LayerChange, LayerKey, LayerRoot, WindowLayers};
    use super::{LayerDecoration, bent_root, refused_an_image};
    use crate::app::color::revision::WindowColors;
    use crate::app::effects::glass_tests::tinted_glass_decoration;
    use crate::app::window_layers::bent::testing::{aero_pieces, ssd};
    use crate::elements::effect::Radii;
    use crate::elements::ui::UiPiece;
    use crate::elements::ui::aero::GlassDrawn;
    use crate::testkit::fixture::Fixture;
    use crate::testkit::recording::{RecordingRenderer, RecordingTexture};
    use crate::vk_smithay::VkSmithayError;

    /// A solid element that counts how often its damage is asked for.
    struct Counted {
        solid: SolidColorRenderElement,
        asked: Rc<Cell<usize>>,
    }

    impl Element for Counted {
        fn id(&self) -> &Id {
            self.solid.id()
        }

        fn current_commit(&self) -> CommitCounter {
            self.solid.current_commit()
        }

        fn src(&self) -> Rectangle<f64, Buffer> {
            self.solid.src()
        }

        fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
            self.solid.geometry(scale)
        }

        fn damage_since(
            &self,
            scale: Scale<f64>,
            commit: Option<CommitCounter>,
        ) -> DamageSet<i32, Physical> {
            self.asked.set(self.asked.get() + 1);
            self.solid.damage_since(scale, commit)
        }
    }

    /// A kokeWM-decorated window of 64 × 48 of `fixture`'s client `client`.
    fn decorated_window(
        fixture: &mut Fixture,
        client: &mut crate::testkit::client::TestClient,
    ) -> Window {
        let (_, id) = ssd(fixture, client, (64, 48));
        (fixture.state().windows().get(id))
            .expect("the window")
            .window()
            .clone()
    }

    /// The pieces of a decoration of the glass tests around a client of 64 × 48, its glass
    /// tinted by `tint`: the whole decorated box at `at`, 24 px above the client and 6 px on
    /// the other sides.
    fn glass_pieces(tint: koke_ui::Color, at: (f64, f64)) -> Vec<UiPiece<RecordingTexture>> {
        let revision = tinted_glass_decoration((64, 48), 6.0, tint, None, None);
        aero_pieces(&revision, at, GlassDrawn::Lying)
    }

    /// The open item of 2026-12-26: a clear glass draws nothing of its own in a layer (its blur
    /// goes on the mesh, under it), so what the pieces draw does not reach where it blurs. A
    /// bent window's layer covers it all the same, whole: the mask of the layer's size then
    /// has the glass's frame and bar, and not the client alone. Such a layer is the bent
    /// window's own: a card's covers what it draws, as before.
    #[test]
    fn a_bent_windows_layer_covers_its_clear_glass_and_a_cards_does_not() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let window = decorated_window(&mut fixture, &mut client);
        let mut renderer = RecordingRenderer::new();
        let mut layers = WindowLayers::default();
        let client_rect: Rectangle<i32, Physical> = Rectangle::from_size((64, 48).into());
        let whole = Rectangle::new((-6, -24).into(), (76, 78).into());
        let clear = glass_pieces(koke_ui::Color(0), (34.0, 6.0));
        let tinted = glass_pieces(koke_ui::Color(0xFFFF_FF40), (34.0, 6.0));
        for (pieces, root, covers) in [
            (&clear, LayerRoot::Bent(window.clone()), whole),
            (&tinted, LayerRoot::Decorated(window.clone()), whole),
        ] {
            let frame = LayerDecoration {
                pieces,
                tree: (40, 30).into(),
                client_radii: Radii::SQUARE,
                capture: None,
            };
            assert_eq!(
                bent_root::<RecordingRenderer>(&window, frame),
                root,
                "whose layer"
            );
            let seen = layers
                .decorated_seen(&mut renderer, 1, &root, &window, frame, Scale120::ONE)
                .expect("what the bent layer shows");
            assert_eq!(seen.rect, covers, "{root:?}");
        }
        let card = LayerDecoration {
            pieces: &clear,
            tree: (40, 30).into(),
            client_radii: Radii::SQUARE,
            capture: None,
        };
        for root in [
            card.root(&window),
            LayerRoot::Shared(window.clone()),
            LayerRoot::Shot(window.clone(), 1),
        ] {
            let seen = layers
                .decorated_seen(&mut renderer, 1, &root, &window, card, Scale120::ONE)
                .expect("what the layer shows");
            assert_eq!(seen.rect, client_rect, "as before: {root:?}");
        }
    }

    /// A bent layer's clear glass is no element it counts, so where the layer starts is in its
    /// revision: a glass that goes 8 px to the left, its size kept, does not find the image
    /// drawn before, whose client lies 8 px off.
    #[test]
    fn a_bent_layer_whose_clear_glass_moves_is_another_one() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let window = decorated_window(&mut fixture, &mut client);
        let mut renderer = RecordingRenderer::new();
        let mut layers = WindowLayers::default();
        let root = LayerRoot::Bent(window.clone());
        let mut seen = |glass_at: (f64, f64)| {
            let pieces = glass_pieces(koke_ui::Color(0), glass_at);
            let frame = LayerDecoration {
                pieces: &pieces,
                tree: (40, 30).into(),
                client_radii: Radii::SQUARE,
                capture: None,
            };
            layers
                .decorated_seen(&mut renderer, 1, &root, &window, frame, Scale120::ONE)
                .expect("what the bent layer shows")
        };
        let first = seen((30.0, 6.0));
        let same = seen((30.0, 6.0));
        assert_eq!(same.revision, first.revision, "nothing moved");
        let moved = seen((38.0, 6.0));
        assert_eq!(moved.rect.size, first.rect.size, "as large");
        assert_ne!(moved.rect.loc, first.rect.loc, "it starts elsewhere");
        assert_ne!(moved.revision, first.revision, "drawn again");
    }

    /// Codex's review of the step (4): the lease of a decorated layer's image is refused, not
    /// failed, when the renderer refuses the image (past the pool's budget, past the device's
    /// largest image, a size past the coordinates): a share then shows its window undressed,
    /// where a smaller layer would still be drawn. Another failure (a lost device) is not.
    #[test]
    fn a_layers_image_past_the_budget_or_the_devices_extent_is_refused() {
        use koke_gpu::{ContractError, GpuError};
        use koke_render::RenderError;

        let refused = [
            VkSmithayError::Render(RenderError::OverBudget {
                needed: 1,
                budget: 0,
                in_use: 0,
            }),
            VkSmithayError::Render(RenderError::Gpu(GpuError::Contract(
                ContractError::OutOfBounds { what: "image size" },
            ))),
            VkSmithayError::InvalidSize,
        ];
        for e in &refused {
            assert!(refused_an_image(e), "{e}");
        }
        let lost = VkSmithayError::Render(RenderError::Gpu(GpuError::DeviceLost));
        assert!(!refused_an_image(&lost));
    }

    /// Claude's review of the step (4) and Codex's (5): what changed in a decorated layer is
    /// found (each element's damage asked for) only when what it shows changed: a layer asked
    /// for again as it is asks no element (cards and bent windows ask at every frame), and a
    /// commit is still told as the element's damage.
    #[test]
    fn a_decorated_layer_asks_its_elements_damage_only_when_it_changed() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let window = decorated_window(&mut fixture, &mut client);
        let key = LayerKey {
            root: LayerRoot::Shared(window.clone()),
            scale: Scale120::ONE,
        };
        let asked = Rc::new(Cell::new(0));
        let (a, b) = (Id::new(), Id::new());
        let at = |id: &Id, x: i32, commit: usize| Counted {
            solid: SolidColorRenderElement::new(
                id.clone(),
                Rectangle::new((x, 0).into(), (10, 10).into()),
                CommitCounter::from(commit),
                Color32F::new(1.0, 1.0, 1.0, 1.0),
                Kind::Unspecified,
            ),
            asked: asked.clone(),
        };
        let scale = Scale::from(1.0);
        let colors = WindowColors::of(&window);
        let mut layers = WindowLayers::default();
        let first = [at(&a, 0, 1), at(&b, 20, 1)];
        let (content, _) = layers.count_shown(&key, &first, scale, colors.clone());
        let before = asked.get();

        let again = [at(&a, 0, 1), at(&b, 20, 1)];
        let (same, _) = layers.count_shown(&key, &again, scale, colors.clone());
        assert_eq!(same, content, "nothing changed");
        assert_eq!(asked.get(), before, "no element's damage asked for");

        let committed = [at(&a, 0, 2), at(&b, 20, 1)];
        let (next, change) = layers.count_shown(&key, &committed, scale, colors.clone());
        assert_eq!(next, content + 1);
        assert!(asked.get() > before, "the damage of what changed");
        assert_eq!(
            change,
            LayerChange {
                from: content,
                area: Some(vec![Rectangle::new((0, 0).into(), (10, 10).into())]),
            }
        );

        // A card's or a bent window's layer has no reader of what changed (only a share's
        // frames are told it): it asks no element, all of it changed.
        let card = LayerKey {
            root: LayerRoot::Decorated(window),
            ..key
        };
        layers.count_shown(&card, &first, scale, colors.clone());
        let before = asked.get();
        let (_, change) = layers.count_shown(&card, &committed, scale, colors);
        assert_eq!(asked.get(), before, "a card asks no element");
        assert_eq!(change.area, None);
    }

    /// F2b-b-4 of the m8 R2 review: a raw layer's count (a window's, whose captures are told
    /// what changed) compares its elements, and asks them for their damage, only when what it
    /// shows changed: counted again as it is, it asks none (its thumbnail, its large card and
    /// its effects ask at every frame, and the comparison is quadratic in the elements); a
    /// commit is still told as the element's damage, and a reorder as all of it.
    #[test]
    fn a_raw_layer_asks_its_elements_damage_only_when_it_changed() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let window = decorated_window(&mut fixture, &mut client);
        let key = LayerKey {
            root: LayerRoot::Window(window.clone()),
            scale: Scale120::ONE,
        };
        let asked = Rc::new(Cell::new(0));
        let (a, b) = (Id::new(), Id::new());
        let at = |id: &Id, x: i32, commit: usize| Counted {
            solid: SolidColorRenderElement::new(
                id.clone(),
                Rectangle::new((x, 0).into(), (10, 10).into()),
                CommitCounter::from(commit),
                Color32F::new(1.0, 1.0, 1.0, 1.0),
                Kind::Unspecified,
            ),
            asked: asked.clone(),
        };
        let scale = Scale::from(1.0);
        let colors = WindowColors::of(&window);
        let mut layers = WindowLayers::default();
        let first = [at(&a, 0, 1), at(&b, 20, 1)];
        let (content, _) = layers.count_shown(&key, &first, scale, colors.clone());
        let before = asked.get();

        let again = [at(&a, 0, 1), at(&b, 20, 1)];
        let (same, _) = layers.count_shown(&key, &again, scale, colors.clone());
        assert_eq!(same, content, "nothing changed");
        assert_eq!(asked.get(), before, "no element's damage asked for");

        let committed = [at(&a, 0, 2), at(&b, 20, 1)];
        let (next, change) = layers.count_shown(&key, &committed, scale, colors.clone());
        assert_eq!(next, content + 1);
        assert_eq!(
            change,
            LayerChange {
                from: content,
                area: Some(vec![Rectangle::new((0, 0).into(), (10, 10).into())]),
            },
            "the commit's damage"
        );

        let reordered = [at(&b, 20, 1), at(&a, 0, 2)];
        let (last, change) = layers.count_shown(&key, &reordered, scale, colors);
        assert_eq!(last, content + 2);
        assert_eq!(
            change,
            LayerChange {
                from: content + 1,
                area: None,
            },
            "a reorder changes all of it"
        );
    }

    /// J-11567 (Codex's review of S4, 1): a decorated layer draws its surfaces where it counts
    /// them, moved by whole px, so a share of a window of several surfaces (one at a negative
    /// half pixel at 1.5) is told what a commit changed, not all of it.
    #[test]
    fn a_share_of_a_window_of_several_surfaces_is_told_only_what_changed() {
        use super::super::LayerRoot;
        use crate::testkit::client::ShmContents;

        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let (top, id) = ssd(&mut fixture, &mut client, (64, 48));
        let child = client
            .create_subsurface(top, (-3, 5))
            .expect("a subsurface");
        client
            .attach_subsurface_shm(
                child,
                ShmContents::White {
                    width: 8,
                    height: 8,
                },
            )
            .expect("its buffer");
        client.commit(top).expect("a commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let window = (fixture.state().windows().get(id))
            .expect("the window")
            .window()
            .clone();
        let root = LayerRoot::Shared(window.clone());
        let frame = LayerDecoration::<RecordingTexture> {
            pieces: &[],
            tree: (0, 0).into(),
            client_radii: Radii::SQUARE,
            capture: None,
        };
        let scale = Scale120::from_wire(180).expect("1.5");
        let mut renderer = RecordingRenderer::new();
        let mut layers = WindowLayers::default();
        let first = layers
            .decorated_seen(&mut renderer, 1, &root, &window, frame, scale)
            .expect("what the layer shows");
        client.redraw(top, [8, 10, 2, 2]).expect("a commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let next = layers
            .decorated_seen(&mut renderer, 1, &root, &window, frame, scale)
            .expect("what the layer shows");
        assert_eq!(next.change.from, first.revision.content);
        let area = next
            .change
            .area
            .expect("what the commit changed, not all of the layer");
        assert!(
            !area.is_empty() && area.iter().all(|r| r.size.w <= 6 && r.size.h <= 6),
            "{area:?}"
        );
    }

    /// Judgment-log 149.5 (the plan's D6, R9): a screenshot's layer, raw or dressed, counts
    /// what it shows under the shot's own key (never the window's raw key or its shares': a
    /// stream's next change is not made whole by a shot), and forgetting the shot forgets it
    /// alone, another shot's and the share's staying.
    #[test]
    fn a_shots_layer_is_counted_under_its_own_key_and_forgotten_with_it() {
        use super::ShotLayer;

        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let window = decorated_window(&mut fixture, &mut client);
        let frame = LayerDecoration::<RecordingTexture> {
            pieces: &[],
            tree: (0, 0).into(),
            client_radii: crate::elements::effect::Radii::SQUARE,
            capture: None,
        };
        let mut renderer = RecordingRenderer::new();
        let mut layers = WindowLayers::default();
        let shared = LayerRoot::Shared(window.clone());
        layers
            .decorated_seen(&mut renderer, 1, &shared, &window, frame, Scale120::ONE)
            .expect("what the share's layer shows");
        let raw = layers.observe(
            &mut renderer,
            1,
            &LayerRoot::Window(window.clone()),
            Scale120::ONE,
        );
        assert!(raw.is_some(), "what the raw layer shows");
        assert_eq!(layers.shown_len(), 2);

        let undressed =
            layers.shot_seen(&mut renderer, 1, &window, ShotLayer::Raw, Scale120::ONE, 7);
        let dressed = layers.shot_seen(
            &mut renderer,
            1,
            &window,
            ShotLayer::Dressed(frame),
            Scale120::ONE,
            8,
        );
        assert_eq!(
            undressed.map(|s| (s.w, s.h)),
            Some((64, 48)),
            "its surfaces"
        );
        assert_eq!(
            dressed.map(|s| (s.w, s.h)),
            Some((64, 48)),
            "no piece reaches past them"
        );
        assert_eq!(layers.shown_len(), 4, "each shot under its own key");

        layers.forget_shot(&window, 7);
        assert_eq!(layers.shown_len(), 3, "the first shot's goes");
        layers.forget_shot(&window, 8);
        assert_eq!(
            layers.shown_len(),
            2,
            "the share's and the raw layer's stay"
        );
    }

    /// UB4-8: a frame share that cannot lease a masked layer draws its window's rectangular
    /// client cut to its capture. What that layer shows is counted once for the window at a
    /// scale whatever the capture (a hundred captures, one count, which lives as long as the
    /// window), and its revision holds the capture (each capture its own revision).
    #[test]
    fn a_cut_shares_layer_is_counted_once_whatever_its_capture() {
        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let window = decorated_window(&mut fixture, &mut client);
        let mut renderer = RecordingRenderer::new();
        let mut layers = WindowLayers::default();
        let mut revisions = std::collections::HashSet::new();
        for n in 0..100 {
            let capture = Rectangle::new((n % 10, n / 10).into(), (32, 24).into());
            let frame = LayerDecoration::<RecordingTexture>::clipped_share(capture);
            let root = frame.root(&window);
            let seen = layers
                .decorated_seen(&mut renderer, 1, &root, &window, frame, Scale120::ONE)
                .expect("what the layer shows");
            revisions.insert(seen.revision);
        }
        assert_eq!(
            layers.shown.len(),
            1,
            "one count of what the window's cut shares show"
        );
        assert_eq!(revisions.len(), 100, "each capture its own revision");
    }
}
