// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows' raw layers (m4-plan 3 の 10 and 39; ADR-003's M4 addendum, 4): a window's
//! surfaces (its popups and its surface tree, no decoration) drawn whole, at a scale, into an
//! offscreen image of the renderer's generation, in the physical space of its surface tree,
//! whatever any output shows of the window (hidden, off every output, covered); drawn again
//! only when what it shows changed ([`LayerRevision`]: its surfaces' elements and colors,
//! `app::color::revision`). A window's capture encodes its layer
//! (ADR-010's M4 addendum); the effects that need a window as one image sample it; an
//! overview's large card draws it as it is kept ([`WindowLayers::kept`]: nothing drawn; K4',
//! judgment-log 142.6). A window's decorated layers ([`decorated`]: its surfaces and a
//! decoration's pieces) are kept by the same rules: a bent window's and its cards' (one
//! key), and its shares' (another: judgment-log 144.3). A window's screenshot draws a layer
//! of its own, dressed or raw (one key per shot, [`LayerRoot::Shot`]: judgment-log 149.5),
//! forgotten when its draw ends. A layer-shell surface that a cube's
//! face shows and no plane draws as it is (a YCbCr panel) has a raw layer of the same kind,
//! kept by the same rules (J-3062).
//!
//! The layers live in the renderer's generation: a device rebuild clears them (their images
//! resolve in no later renderer), and so does the end of the session. A layer not asked for
//! during a whole maintenance period, or whose window is gone, is forgotten: its image goes
//! back to the pool.

pub(crate) mod bent;
pub(crate) mod decorated;

use std::rc::Rc;
use std::sync::{Arc, Once};

use koke_color::{AdaptKind, AdaptStage, SurfaceDecode};
use koke_geom::Scale120;
use koke_render::{OffscreenDraw, OffscreenKind};
use smithay::backend::renderer::ImportAll;
use smithay::backend::renderer::element::utils::CropRenderElement;
use smithay::backend::renderer::element::{Element, Id};
use smithay::backend::renderer::utils::Buffer as ClientBuffer;
use smithay::desktop::{LayerSurface, PopupManager, Window};
use smithay::utils::{IsAlive as _, Physical, Rectangle};
use smithay::wayland::compositor::{TraversalAction, with_surface_tree_downward};

use crate::app::capture::names_shown;
use crate::app::color::planned_colors;
use crate::app::color::revision::WindowColors;
use crate::app::ui::paint::cards::CardDecorations;
use crate::capture::Names;
use crate::elements::color::{ColorRenderer, RootColor, SceneColor};
use crate::elements::commit::commit_of;
use crate::elements::declared::NodeContent;
use crate::elements::effect::Radii;
use crate::elements::layer::{
    ElementState, LayerSurfaceElement, changed_area, client_geometry, client_layer_elements,
    element_states, layer_geometry, layer_rect, layer_surface_layer_elements,
    window_layer_elements,
};
use crate::elements::scene::{
    SceneLayer, SceneSnapshot, SceneWindow, SceneWindowLayer, shows_single_pixel,
};
use crate::geom_bridge::{rect_from_smithay, render_scale_to_smithay};
use crate::vk_smithay::layer_store::{ChangeCounter, LayerRevision, LayerStore};
use crate::vk_smithay::renderer::generation::{OffscreenImage, layer_class_bytes};
use crate::vk_smithay::renderer::layers::LayerTarget;
use crate::vk_smithay::texture::VkTexture;
use crate::vk_smithay::{VkRenderer, VkSmithayError};

/// What a raw layer shows: a window's surfaces (its popups and its surface tree), or a
/// layer-shell surface's (its tree and its popups: a panel a cube's face shows whose surfaces
/// no plane draws as they are, J-3062).
#[derive(Clone, Debug, PartialEq, Eq)]
enum LayerRoot {
    Window(Window),
    Client(Window),
    /// A client's rounded image that can then be cropped at the cube face's edges.
    FaceClient(Window),
    Panel(LayerSurface),
    /// A window's surfaces and its UI decoration in one image ([`decorated`]): as a mesh
    /// bends them ([`bent`]), or as an overview's card shows them (`app::thumbnails`).
    Decorated(Window),
    /// A decorated layer only a mesh bends ([`bent`]), which no card shares: a rounded window's
    /// (its popups are drawn above the mesh), or one that covers more than its pieces draw (a
    /// clear glass's blur goes on the mesh).
    Bent(Window),
    /// A window's surfaces and its shares' decoration in one image ([`decorated`]): what every
    /// share of the window's frame at a scale draws (judgment-log 144.3).
    Shared(Window),
    /// The client's rounded image for a card or share whose decoration cannot be drawn.
    RoundedClient(Window),
    /// A rounded client a user's shader draws: its surfaces through its corners, without its
    /// popups (drawn in front, as they are), so that a fragment which does not read the radii
    /// shows nothing outside the arcs (UB4-2).
    ShadedClient(Window),
    /// The rectangular client and its popups when a frame share cannot lease a masked layer,
    /// cut to the share's capture (`decorated::LayerDecoration::capture`): one key whatever the
    /// capture, which its revision holds (UB4-8).
    ClippedShare(Window),
    /// Where the window's decoration's glass (the `usize`th, front to back) lies in its bent
    /// layer: the glass's mask ([`bent`]).
    BentGlass(Window, usize),
    /// A screenshot's own layer of the window (judgment-log 149.5), the `u64` its number:
    /// dressed (its surfaces and the shot's pieces, [`decorated`]) or raw (its surfaces and
    /// popups, as [`LayerRoot::Window`]'s), under a key no stream, card, bent window or other
    /// shot reads or counts; forgotten when the shot's draw ends ([`WindowLayers::forget_shot`]).
    Shot(Window, u64),
}

impl LayerRoot {
    fn alive(&self) -> bool {
        match self {
            Self::Panel(layer) => layer.alive(),
            _ => self.window().is_some_and(|window| window.alive()),
        }
    }

    /// The window it shows; `None`: a panel.
    fn window(&self) -> Option<&Window> {
        match self {
            Self::Window(window)
            | Self::Client(window)
            | Self::FaceClient(window)
            | Self::Decorated(window)
            | Self::Bent(window)
            | Self::Shared(window)
            | Self::RoundedClient(window)
            | Self::ShadedClient(window)
            | Self::ClippedShare(window)
            | Self::BentGlass(window, _)
            | Self::Shot(window, _) => Some(window),
            Self::Panel(_) => None,
        }
    }

    /// Whether some reader is told where its layer changed (`LayerChange::area`): a share's
    /// frames copy a share's layer, and a window's captures, effects and cards its raw layer.
    /// The count of another layer finds no such area: all of it changed.
    fn tells_changes(&self) -> bool {
        matches!(
            self,
            Self::Shared(_) | Self::Window(_) | Self::Client(_) | Self::Panel(_)
        )
    }
}

/// A raw layer at a scale.
#[derive(Clone, Debug, PartialEq, Eq)]
struct LayerKey {
    root: LayerRoot,
    scale: Scale120,
}

/// A layer's image as the store keeps it (`I`: a handle), with the decodes of the surfaces it
/// was drawn from: what samples it adapts it from while it shows an earlier revision
/// (F2b-a-3). So are the names of its window's contents, which its captures go by (ADR-045).
#[derive(Clone, Debug)]
struct Stored<I = OffscreenImage> {
    image: I,
    decodes: Vec<SurfaceDecode>,
    names: Vec<Arc<Names>>,
}

/// The windows' raw layers, kept by what they show.
#[derive(Debug, Default)]
pub(crate) struct WindowLayers {
    store: LayerStore<LayerKey, Stored, OffscreenDraw>,
    shown: Vec<Shown>,
    /// The ids of the elements that draw the layers in scenes, while their windows (and
    /// panels) live.
    ids: Vec<(LayerRoot, Id)>,
    /// What the bent windows' glass masks showed when last asked for, and the count of that.
    masks: Vec<(LayerKey, ChangeCounter<bent::MaskSeen>)>,
}

/// What a layer's elements and its window's surfaces' colors were when last asked for, and
/// the count of that.
#[derive(Debug)]
struct Shown {
    key: LayerKey,
    counter: ChangeCounter<(Vec<ElementState>, WindowColors)>,
    change: LayerChange,
}

/// A window's raw layer as it is now.
#[derive(Clone, Debug)]
pub(crate) struct WindowLayer {
    /// The image; its pixel (0, 0) shows the point `rect.loc` of the window's surface
    /// tree's physical space.
    pub(crate) image: OffscreenImage,
    /// What the layer covers in that space: the window's surfaces and its geometry.
    pub(crate) rect: Rectangle<i32, Physical>,
    /// The window's geometry in that space, as a capture of the window snaps it.
    pub(crate) geometry: Rectangle<i32, Physical>,
    /// What the image shows.
    pub(crate) revision: LayerRevision,
    /// What changed at the layer's latest contents.
    pub(crate) change: LayerChange,
    /// The decodes of the surfaces it shows, as it shows them (what samples it adapts it
    /// from them).
    pub(crate) decodes: Vec<SurfaceDecode>,
    /// The names of its window's contents, as it shows them ([`names_shown`]).
    pub(crate) names: Vec<Arc<Names>>,
}

/// Whether asking for a layer as it is kept keeps it from the maintenance's forgetting
/// ([`WindowLayers::kept`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keeping {
    /// It is asked for: kept for another maintenance period.
    Keep,
    /// It is only looked at: forgotten at the end of a period in which nothing asked for it (a
    /// stood-down card's layer, which goes back to the pool: judgment-log 142.10).
    Peek,
}

/// A window's layer as it is kept, nothing drawn ([`WindowLayers::kept`]): an overview's large
/// card draws it (K4', judgment-log 142.6).
#[derive(Clone, Debug)]
pub(crate) struct KeptLayer {
    /// The layer, with the revision its image shows.
    pub(crate) layer: WindowLayer,
    /// It shows what the window shows now; else an earlier revision of the same size (what a
    /// card shows while its layer waits to be drawn again).
    pub(crate) current: bool,
}

/// Where a layer's contents changed at their latest count, in its window's surface tree's
/// physical space.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LayerChange {
    /// The count of the contents before.
    pub(crate) from: u64,
    /// What changed since; `None`: all of it.
    pub(crate) area: Option<Vec<Rectangle<i32, Physical>>>,
}

/// What a window's surfaces show now ([`WindowLayers::observe`]): their elements `E`.
struct Seen<E> {
    key: LayerKey,
    elements: Vec<E>,
    rect: Rectangle<i32, Physical>,
    geometry: Rectangle<i32, Physical>,
    revision: LayerRevision,
    change: LayerChange,
    decodes: Vec<SurfaceDecode>,
    names: Vec<Arc<Names>>,
}

impl WindowLayers {
    /// What the raw layer of `window` at `scale` is to show now, without drawing it, and the
    /// window's geometry in its surface tree's physical space now (what a picture of the layer
    /// rests by: an origin moved alone moves it and keeps the revision, F2b-a-2): `None` if the
    /// window has neither a surface to show nor a geometry. A thumbnail that copies the layer
    /// of this revision still shows the window as it is.
    pub(crate) fn revision(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        scale: Scale120,
    ) -> Option<(LayerRevision, Rectangle<i32, Physical>)> {
        let mut lr = vk.layer_view();
        let device = lr.renderer().gpu().epoch().get();
        self.observe(&mut lr, device, &LayerRoot::Window(window.clone()), scale)
            .map(|seen| (seen.revision, seen.geometry))
    }

    /// The raw layer of `window` at `scale`: the one kept if it still shows what the window
    /// shows now, else drawn again (into the image it had, if that is of the size class
    /// needed, or a new one of the pool), its draw queued for the next submission with the
    /// client buffers it reads. `None` if the window has neither a surface to show nor a
    /// geometry.
    pub(crate) fn layer(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        scale: Scale120,
    ) -> Result<Option<WindowLayer>, VkSmithayError> {
        self.root_layer(vk, &LayerRoot::Window(window.clone()), scale)
    }

    /// Composes just the client tree so its window geometry can be sampled as one shape.
    pub(crate) fn client_layer(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        scale: Scale120,
    ) -> Result<Option<WindowLayer>, VkSmithayError> {
        self.root_layer(vk, &LayerRoot::Client(window.clone()), scale)
    }

    /// The raw layer of `window` at `scale` as it is kept, without drawing it: the one that
    /// shows what the window shows now, else the one of an earlier revision of the same size;
    /// `None` if none is kept (or the window has neither a surface to show nor a geometry).
    /// Asking keeps it from the maintenance's forgetting, as `keeping` says.
    pub(crate) fn kept(
        &mut self,
        vk: &mut VkRenderer,
        window: &Window,
        scale: Scale120,
        keeping: Keeping,
    ) -> Option<KeptLayer> {
        let mut lr = vk.layer_view();
        let device = lr.renderer().gpu().epoch().get();
        let Seen {
            key,
            rect,
            geometry,
            revision,
            change,
            decodes,
            names,
            ..
        } = self.observe(&mut lr, device, &LayerRoot::Window(window.clone()), scale)?;
        self.kept_as(
            &key,
            &revision,
            (decodes, names),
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

    /// The layer of `key`, which is to show `revision` now from surfaces of the decodes and the
    /// names `now`, as the store keeps it ([`kept_image`]), made into a layer by `layer` from the
    /// image, with the decodes and the names it shows them in, and the revision it shows.
    fn kept_as(
        &mut self,
        key: &LayerKey,
        revision: &LayerRevision,
        now: (Vec<SurfaceDecode>, Vec<Arc<Names>>),
        keeping: Keeping,
        layer: impl FnOnce(Stored, LayerRevision) -> WindowLayer,
    ) -> Option<KeptLayer> {
        let (stored, shows) = kept_image(&mut self.store, key, revision, now, keeping)?;
        Some(KeptLayer {
            layer: layer(stored, shows),
            current: shows == *revision,
        })
    }

    /// The raw layer of `root` at `scale`, as [`Self::layer`] has a window's.
    fn root_layer(
        &mut self,
        vk: &mut VkRenderer,
        root: &LayerRoot,
        scale: Scale120,
    ) -> Result<Option<WindowLayer>, VkSmithayError> {
        let smithay_scale = render_scale_to_smithay(scale);
        let mut lr = vk.layer_view();
        let device = lr.renderer().gpu().epoch().get();
        let Some(Seen {
            key,
            elements,
            rect,
            geometry,
            revision,
            change,
            decodes,
            names,
        }) = self.observe(&mut lr, device, root, scale)
        else {
            return Ok(None);
        };
        let layer = |image| WindowLayer {
            image,
            rect,
            geometry,
            revision,
            change: change.clone(),
            decodes: decodes.clone(),
            names: names.clone(),
        };
        if let Some(stored) = self.store.current(&key, &revision) {
            return Ok(Some(layer(stored.image)));
        }
        let size =
            smithay::utils::Size::<i32, smithay::utils::Buffer>::from((rect.size.w, rect.size.h));
        let kept = self
            .store
            .image(&key, |stored| lr.renderer().holds(&stored.image))
            .and_then(|stored| stored.image.resized(size));
        let image = match kept {
            Some(image) => image,
            None => lr.renderer().create_offscreen(OffscreenKind::Layer, size)?,
        };
        let inputs: Vec<ClientBuffer> = elements.iter().map(|e| e.buffer().clone()).collect();
        let target = LayerTarget::new(image.clone(), inputs);
        let draw = if matches!(root, LayerRoot::Client(_)) {
            let clipped: Vec<_> = elements
                .iter()
                .filter_map(|e| CropRenderElement::from_element(e, smithay_scale, rect))
                .collect();
            lr.draw_whole(target, rect.loc, smithay_scale, &clipped)?
        } else {
            lr.draw_whole(target, rect.loc, smithay_scale, &elements)?
        };
        let stored = Stored {
            image: image.clone(),
            decodes: decodes.clone(),
            names: names.clone(),
        };
        self.store.drawing(key, stored, revision, draw);
        Ok(Some(layer(image)))
    }

    /// What `root`'s surfaces at `scale` show now (`r`'s elements of them, where, and the
    /// count of their contents, which goes on when they changed), on the renderer's generation
    /// `device`: what its layer is to show. A panel has no geometry: its layer covers its
    /// surfaces.
    fn observe<R>(
        &mut self,
        r: &mut R,
        device: u64,
        root: &LayerRoot,
        scale: Scale120,
    ) -> Option<Seen<LayerSurfaceElement<R>>>
    where
        R: ColorRenderer + ImportAll,
        R::TextureId: Clone + 'static,
    {
        let key = LayerKey {
            root: root.clone(),
            scale,
        };
        let smithay_scale = render_scale_to_smithay(scale);
        let color = planned_colors();
        let names = root.window().map_or_else(Vec::new, names_shown);
        let (mut elements, decodes, geometry, colors): (Vec<LayerSurfaceElement<_>>, _, _, _) =
            match root {
                LayerRoot::Client(window) => (
                    client_layer_elements(r, window, (0, 0).into(), smithay_scale, &color),
                    color.window(window).decodes().copied().collect(),
                    client_geometry(window, (0, 0).into(), scale).ok()?,
                    WindowColors::of(window),
                ),
                LayerRoot::Window(window)
                | LayerRoot::Decorated(window)
                | LayerRoot::Bent(window)
                | LayerRoot::FaceClient(window)
                | LayerRoot::Shared(window)
                | LayerRoot::RoundedClient(window)
                | LayerRoot::ShadedClient(window)
                | LayerRoot::ClippedShare(window)
                | LayerRoot::BentGlass(window, _)
                | LayerRoot::Shot(window, _) => (
                    window_layer_elements(r, window, (0, 0).into(), smithay_scale, &color),
                    color.window(window).decodes().copied().collect(),
                    layer_geometry(window.geometry(), scale),
                    WindowColors::of(window),
                ),
                LayerRoot::Panel(layer) => (
                    layer_surface_layer_elements(r, layer, smithay_scale, &color),
                    color.layer_surface(layer).decodes().copied().collect(),
                    Rectangle::default(),
                    WindowColors::of_layer_surface(layer),
                ),
            };
        let rect = if matches!(root, LayerRoot::Client(_)) {
            let client = rect_from_smithay(geometry).ok()?;
            if client.is_empty() {
                return None;
            }
            elements.retain(|e| {
                rect_from_smithay(e.geometry(smithay_scale))
                    .ok()
                    .is_some_and(|r| r.intersects(&client))
            });
            geometry
        } else {
            layer_rect(&elements, smithay_scale, geometry)?
        };
        // A raw layer is drawn with its elements where they are counted (the tree's origin
        // at its image's): what changed is placed alike.
        let (content, change) = self.count_shown(&key, &elements, smithay_scale, colors);
        let revision = LayerRevision {
            content,
            geometry: ((rect.size.w, rect.size.h), scale.wire().get()),
            composition: if matches!(root, LayerRoot::Client(_)) {
                commit_of(&geometry)
                    .distance(Some(Default::default()))
                    .expect("distance from the first commit") as u64
            } else {
                0
            },
            device,
        };
        Some(Seen {
            key,
            elements,
            rect,
            geometry,
            revision,
            change,
            decodes,
            names,
        })
    }

    /// The count of what the layer of `key` shows now (its `elements` at `scale`, its
    /// surfaces in `colors`; it goes on when that changed), and what changed at its latest
    /// count: where its elements changed (`changed_area`), or all of it when the surfaces'
    /// colors did (m5b-plan 4.2: whatever its buffers' damage). Where is found only for a layer
    /// whose root tells it ([`LayerRoot::tells_changes`]: judgment-log 144.3, verify-feasibility's
    /// A-2); else all of it changed. A layer draws the elements it counted where they are
    /// counted, moved by whole px (J-11567).
    fn count_shown<E: Element>(
        &mut self,
        key: &LayerKey,
        elements: &[E],
        scale: smithay::utils::Scale<f64>,
        colors: WindowColors,
    ) -> (u64, LayerChange) {
        let at = match self.shown.iter().position(|s| s.key == *key) {
            Some(at) => at,
            None => {
                self.shown.push(Shown {
                    key: key.clone(),
                    counter: ChangeCounter::default(),
                    change: LayerChange::default(),
                });
                self.shown.len() - 1
            }
        };
        let shown = &mut self.shown[at];
        let before = shown.counter.current();
        let seen = (element_states(elements, scale), colors);
        // What changed is found only when the count moves: a layer asked for again as it is
        // (cards, bent windows and thumbnails ask at every frame) asks no element for its damage,
        // and its elements are not compared (F2b-b-4: quadratic in their number).
        let told = key.root.tells_changes();
        if shown.counter.last() != Some(&seen) {
            let area = match shown.counter.last() {
                _ if !told => None,
                Some((_, shown_colors)) if *shown_colors != seen.1 => None,
                last => changed_area(
                    last.map_or(&[], |(shown_states, _)| shown_states.as_slice()),
                    elements,
                    scale,
                ),
            };
            shown.change = LayerChange { from: before, area };
        }
        let content = shown.counter.count(seen);
        (content, shown.change.clone())
    }

    /// Gives the windows of `scene` (an output's at `scale`) that need their raw layers at
    /// `scale` those layers, drawn again if they changed: a window fx draws on a mesh whose
    /// surface tree has several surfaces or which has popups (m4-plan E5: such a window is
    /// bent as one image), or which has a color-managed surface (a mesh does not decode);
    /// a window of several surfaces that the curve adapts (CP-M5b-0's D-2: adapted once
    /// after their composite, on every output whose limit is at least SDR's: the curve on SDR
    /// is the widest), counting its popups when it is drawn as it is, and only its surface
    /// tree without a popup when fx draws it on planes (J-3037: a popup keeps it from its
    /// layer there); and a window on a cube's face whose surfaces no plane draws as they are
    /// (`RootColor::needs_layer_on_planes`: a YCbCr surface, or the curve of several: J-2930,
    /// J-2972), and so a bottom or background panel the cube's faces show (J-3062: a video
    /// wallpaper). A rounded window a user's shader draws gets its client through its corners
    /// without its popups instead of its raw client ([`LayerRoot::ShadedClient`]: UB4-2). The
    /// windows of the curve go first (J-2353: the adaptation's layer is not left to the
    /// budget). Cube faces use their decorated layers when possible, falling back to the
    /// same client layers or individual surfaces they would draw without a decoration.
    pub(crate) fn attach(
        &mut self,
        vk: &mut VkRenderer,
        scene: &mut SceneSnapshot,
        scale: Scale120,
        cards: &CardDecorations<VkTexture>,
    ) {
        let colors = planned_colors();
        for (priority, slot, frame) in layer_requests(scene, &colors, scale, cards) {
            // A window bent with its decoration has its surfaces in its bent layer
            // (`WindowLayers::attach_bent`).
            if slot.is_bent_with_decoration(scene) {
                continue;
            }
            if let Some(frame) = frame
                && let Some(w) = slot.window(scene)
            {
                let window = &w.window;
                match self.decorated_layer(vk, window, frame, scale) {
                    Ok(Some(layer)) => {
                        let root = LayerRoot::Decorated(window.clone());
                        if let Some(attached) = slot.layer_mut(scene) {
                            *attached = Some(self.scene_layer(root, layer, scale));
                        }
                        continue;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        static TOLD: Once = Once::new();
                        TOLD.call_once(|| {
                            tracing::warn!(%e, "a cube face could not draw its window's decoration (told once)");
                        });
                    }
                }
                if priority == LayerPriority::DecorationOnly {
                    continue;
                }
            }
            let Some((root, radii)) = slot.root(scene) else {
                continue;
            };
            if let LayerRoot::Client(window) = &root
                && let Slot::Window(at) = slot
            {
                let w = &scene.windows[at];
                let color = colors.window(window);
                if wants_client_composite(w, &color) {
                    let group = LayerRoot::RoundedClient(window.clone());
                    if let Ok(Some(layer)) = self.client_composite(vk, &group, window, radii, scale)
                        && let Some(decoration) = scene.windows[at].decoration.as_mut()
                    {
                        decoration.ui.client_composite =
                            Some(self.scene_layer(group, layer, scale));
                    }
                }
                if !scene.windows[at].needs_client_layer(scale, &color)
                    && scene.windows[at].visual.is_none()
                {
                    continue;
                }
            }
            let layer = match &root {
                LayerRoot::FaceClient(window) | LayerRoot::ShadedClient(window) => {
                    self.client_composite(vk, &root, window, radii, scale)
                }
                _ => self.root_layer(vk, &root, scale),
            };
            let layer = match layer {
                Ok(layer) => layer,
                Err(e) => {
                    static TOLD: Once = Once::new();
                    TOLD.call_once(|| {
                        tracing::warn!(%e, "a window's layer for its mesh or its color failed (told once)");
                    });
                    None
                }
            };
            let Some(layer) = layer else {
                continue;
            };
            let Some(attached) = slot.layer_mut(scene) else {
                continue;
            };
            *attached = Some(self.scene_layer(root, layer, scale));
        }
    }

    fn scene_layer(
        &mut self,
        root: LayerRoot,
        layer: WindowLayer,
        scale: Scale120,
    ) -> SceneWindowLayer {
        SceneWindowLayer {
            id: self.element_id(root),
            texture: Rc::new(layer.image.texture().clone()),
            rect: layer.rect,
            scale,
            revision: revision_count(&layer.revision),
        }
    }

    /// The renderer dropped `draws`: the layers they drew are drawn again when next asked
    /// for.
    pub(crate) fn dropped(&mut self, draws: &[OffscreenDraw]) {
        self.store.dropped(draws);
    }

    /// Forgets the layers of the windows that are gone.
    pub(crate) fn sweep(&mut self) {
        self.store.retain(|k| k.root.alive());
        self.shown.retain(|s| s.key.root.alive());
        self.ids.retain(|(root, _)| root.alive());
        self.masks.retain(|(key, _)| key.root.alive());
    }

    /// Forgets everything of screenshot `shot`'s layer of `window` (judgment-log 149.5): its
    /// image at any scale (back to the pool once no other handle holds it), what it showed and
    /// the count of that, its elements' ids. A shot's layer is never asked for again.
    pub(crate) fn forget_shot(&mut self, window: &Window, shot: u64) {
        let of_shot =
            |root: &LayerRoot| matches!(root, LayerRoot::Shot(w, n) if w == window && *n == shot);
        self.store.retain(|key| !of_shot(&key.root));
        self.shown.retain(|s| !of_shot(&s.key.root));
        self.ids.retain(|(root, _)| !of_shot(root));
        self.masks.retain(|(key, _)| !of_shot(&key.root));
    }

    /// The pool bytes the live window `streams` (each a window at its scale, with the size of
    /// its buffers) take once more while a window shot's layer is leased (judgment-log 149.8,
    /// plan D10): for each, the larger of the layers it keeps at that scale under a root a
    /// stream reads (its shares', its rounded or cut client's, its client's, its raw one) and
    /// its own size's class (what its next lease takes at least, also once its layers were
    /// forgotten).
    pub(crate) fn stream_bytes(
        &self,
        streams: &[(
            Window,
            Scale120,
            koke_geom::Size<i32, koke_geom::Framebuffer>,
        )],
    ) -> u64 {
        streams
            .iter()
            .map(|(window, scale, size)| {
                let read = |key: &LayerKey| {
                    key.scale == *scale
                        && matches!(
                            &key.root,
                            LayerRoot::Shared(w)
                                | LayerRoot::ClippedShare(w)
                                | LayerRoot::RoundedClient(w)
                                | LayerRoot::Client(w)
                                | LayerRoot::Window(w) if w == window
                        )
                };
                let kept = (self.store.images(read))
                    .fold(0, |sum: u64, s| sum.saturating_add(s.image.class_bytes()));
                kept.max(layer_class_bytes(size.w(), size.h()))
            })
            .fold(0, u64::saturating_add)
    }

    /// Ends a maintenance period: forgets the layers not asked for since the last one, so
    /// that their images go back to the pool. What their windows showed is kept (until the
    /// windows go): the counts of their contents go on, so that a layer drawn again later
    /// never shows a revision a capture saw before with other contents.
    pub(crate) fn forget_unused(&mut self) {
        self.store.forget_unused();
    }

    /// Forgets every layer's image: the renderer's generation ends (a device rebuild).
    /// The revisions of the next generation differ by their device.
    pub(crate) fn new_generation(&mut self) {
        self.store.clear();
    }

    /// Forgets every layer and what the windows showed: the session ends.
    pub(crate) fn clear(&mut self) {
        self.store.clear();
        self.shown.clear();
        self.ids.clear();
        self.masks.clear();
    }

    /// How many layers it keeps.
    #[cfg(feature = "gpu-tests")]
    pub(crate) fn len(&self) -> usize {
        self.store.len()
    }

    /// How many layers' contents it counts (what they showed, kept until their windows go,
    /// or their shots end).
    #[cfg(test)]
    pub(crate) fn shown_len(&self) -> usize {
        self.shown.len()
    }

    /// Whether it keeps `window`'s decorated layer at `scale`.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn holds_decorated(&self, window: &Window, scale: Scale120) -> bool {
        self.store.has(&LayerKey {
            root: LayerRoot::Decorated(window.clone()),
            scale,
        })
    }

    /// Whether it keeps the decorated layer of `window`'s shares at `scale`.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn holds_shared(&self, window: &Window, scale: Scale120) -> bool {
        self.store.has(&LayerKey {
            root: LayerRoot::Shared(window.clone()),
            scale,
        })
    }

    /// Whether it keeps a layer of any screenshot of `window` at `scale`.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn holds_shot(&self, window: &Window, scale: Scale120) -> bool {
        let of_shot = |key: &LayerKey| {
            key.scale == scale && matches!(&key.root, LayerRoot::Shot(w, _) if w == window)
        };
        self.store.images(of_shot).next().is_some()
    }
}

/// The layer of `key` as `store` keeps it, which is to show `revision` now from surfaces of
/// the decodes and the names `now` (looked up, or only peeked at, as `keeping` says): its current
/// image, with those; else one of an earlier revision of the same size (and generation), with
/// the decodes and the names it was drawn with (F2b-a-3: a card waiting for its turn adapts the
/// old pixels as they were drawn; ADR-045: the captures hide them by what they show). With the
/// revision the image shows.
fn kept_image<K: PartialEq, I: Clone, D: PartialEq>(
    store: &mut LayerStore<K, Stored<I>, D>,
    key: &K,
    revision: &LayerRevision,
    (decodes, names): (Vec<SurfaceDecode>, Vec<Arc<Names>>),
    keeping: Keeping,
) -> Option<(Stored<I>, LayerRevision)> {
    let (stored, shows) = match keeping {
        Keeping::Keep => match store.current(key, revision) {
            Some(stored) => (stored, *revision),
            None => store.shown(key)?,
        },
        Keeping::Peek => store.peek(key)?,
    };
    if shows == *revision {
        let image = stored.image;
        return Some((
            Stored {
                image,
                decodes,
                names,
            },
            shows,
        ));
    }
    (shows.geometry == revision.geometry && shows.device == revision.device)
        .then_some((stored, shows))
}

/// The layers needed without any decoration pieces, in allocation order.
#[cfg(test)]
pub(crate) fn wanted_layers(
    scene: &SceneSnapshot,
    colors: &SceneColor,
    scale: Scale120,
) -> Vec<Slot> {
    layer_requests(scene, colors, scale, &CardDecorations::default())
        .into_iter()
        .map(|(_, slot, _)| slot)
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LayerPriority {
    Curve,
    Required,
    DecorationOnly,
}

/// Optional decorations draw after the layers needed for color and clipping.
fn layer_requests<'a>(
    scene: &SceneSnapshot,
    colors: &SceneColor,
    scale: Scale120,
    cards: &'a CardDecorations<VkTexture>,
) -> Vec<(LayerPriority, Slot, Option<decorated::LayerDecoration<'a>>)> {
    use LayerPriority::{Curve, DecorationOnly, Required};

    let mut wanted = Vec::new();
    for (at, w) in scene.windows.iter().enumerate() {
        let root = colors.window(&w.window);
        let curved = root.adapt().is_some_and(|a| a.kind() == AdaptKind::Curve);
        let wants = if w.client_radii() != Radii::SQUARE {
            wants_client_composite(w, &root)
                || w.visual
                    .as_ref()
                    .is_some_and(|v| (v.mesh.is_some() || v.squeeze.is_some()) && !root.is_plain())
                || w.needs_client_layer(scale, &root)
                || w.shaded_on_a_plane()
        } else {
            match &w.visual {
                Some(v) if v.mesh.is_some() || v.squeeze.is_some() => {
                    has_several_surfaces(&w.window)
                        || !root.is_plain()
                        || is_single_pixel(&w.window)
                }
                Some(v) if !v.tilt.is_flat() => needs_tilted_client_layer(&w.window, &root),
                // On flat planes the layer stands for the surface tree only while there is no popup
                // (`elements::scene::effect_window_elements`, J-3037).
                Some(_) => curved && tree_surfaces(&w.window) > 1 && !has_popups(&w.window),
                None => curved && has_several_surfaces(&w.window),
            }
        };
        if wants {
            wanted.push((
                if curved { Curve } else { Required },
                Slot::Window(at),
                None,
            ));
        }
    }
    let mut face_window = |slot, w: &SceneWindow| {
        let root = colors.window(&w.window);
        let frame = w
            .decoration
            .as_ref()
            .filter(|_| root.is_plain())
            .and_then(|d| cards.of(d.ui.window))
            .filter(|card| card.draw_in_an_image())
            .map(|card| card.layer_decoration());
        let required = w.client_radii() != Radii::SQUARE
            || root.needs_layer_on_planes(tree_surfaces(&w.window));
        let priority = if !required {
            if frame.is_none() {
                return;
            }
            DecorationOnly
        } else if root.adapt().is_some_and(|a| a.kind() == AdaptKind::Curve) {
            Curve
        } else {
            Required
        };
        wanted.push((priority, slot, frame));
    };
    let faces = scene
        .cube
        .iter()
        .flat_map(|cube| cube.faces.iter().enumerate());
    for (face, f) in faces {
        for (at, w) in f.windows.iter().enumerate() {
            face_window(Slot::Face(face, at), w);
        }
    }
    // A declared mode's faces (O2: `elements::declared`), as the cube's.
    let declared_faces = (scene.declared.iter()).flat_map(|d| d.nodes.iter().enumerate());
    for (node, n) in declared_faces {
        let NodeContent::Face { windows, .. } = &n.content else {
            continue;
        };
        for (at, w) in windows.iter().enumerate() {
            face_window(Slot::DeclaredFace(node, at), w);
        }
    }
    // The faces show the bottom and background panels (`elements::cube`), and so do a
    // declared mode's nodes that show them.
    let declared_panels = (scene.declared.iter())
        .flat_map(|d| d.nodes.iter())
        .any(|n| match &n.content {
            NodeContent::Thumbnails { panels, .. } | NodeContent::Face { panels, .. } => *panels,
        });
    if scene.cube.is_some() || declared_panels {
        for (at, shown) in scene.layers.iter().enumerate() {
            if !matches!(shown.layer, SceneLayer::Bottom | SceneLayer::Background) {
                continue;
            }
            let root = colors.layer_surface(&shown.surface);
            let mut surfaces = 0usize;
            shown.surface.with_surfaces(|_, _| surfaces += 1);
            if root.needs_layer_on_planes(surfaces) {
                let curved = root.adapt().is_some_and(|a| a.kind() == AdaptKind::Curve);
                wanted.push((if curved { Curve } else { Required }, Slot::Panel(at), None));
            }
        }
    }
    wanted.sort_by_key(|&(priority, slot, _)| (priority, slot));
    wanted
}

fn wants_client_composite(w: &SceneWindow, root: &RootColor) -> bool {
    w.visual.is_none() && root.stage(2) == AdaptStage::AfterComposite && has_popups(&w.window)
}

/// Where a scene's window or panel that wants its layer is: among its windows, on a cube's
/// face, or among its layer surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Slot {
    Window(usize),
    /// The face's index, and the window's on it.
    Face(usize, usize),
    /// A declared mode's face: the node's index, and the window's on it.
    DeclaredFace(usize, usize),
    /// A panel among the scene's layer surfaces.
    Panel(usize),
}

impl Slot {
    /// Whether the slot is a window of the scene that has its bent layer.
    fn is_bent_with_decoration(self, scene: &SceneSnapshot) -> bool {
        let Self::Window(at) = self else {
            return false;
        };
        scene
            .windows
            .get(at)
            .and_then(|w| w.decoration.as_ref())
            .map(|d| &d.ui)
            .is_some_and(|ui| ui.bent.is_some())
    }

    /// What the layer of the slot's window or panel shows.
    fn root(self, scene: &SceneSnapshot) -> Option<(LayerRoot, Radii)> {
        if let Self::Panel(at) = self {
            return Some((
                LayerRoot::Panel(scene.layers.get(at)?.surface.clone()),
                Radii::SQUARE,
            ));
        }
        let w = self.window(scene)?;
        let window = w.window.clone();
        let radii = w.client_radii();
        let root = if matches!(self, Self::Window(_))
            && radii == Radii::SQUARE
            && w.visual.as_ref().is_some_and(|v| !v.tilt.is_flat())
        {
            LayerRoot::Client(window)
        } else if radii == Radii::SQUARE {
            LayerRoot::Window(window)
        } else if !matches!(self, Self::Window(_)) {
            LayerRoot::FaceClient(window)
        } else if w.shaded_on_a_plane() {
            LayerRoot::ShadedClient(window)
        } else {
            LayerRoot::Client(window)
        };
        Some((root, radii))
    }

    fn window(self, scene: &SceneSnapshot) -> Option<&SceneWindow> {
        match self {
            Self::Window(at) => scene.windows.get(at),
            Self::Face(face, at) => scene.cube.as_ref()?.faces.get(face)?.windows.get(at),
            Self::DeclaredFace(node, at) => {
                let NodeContent::Face { windows, .. } =
                    &scene.declared.as_ref()?.nodes.get(node)?.content
                else {
                    return None;
                };
                windows.get(at)
            }
            Self::Panel(_) => None,
        }
    }

    /// Where the scene carries the layer of the slot's window or panel.
    fn layer_mut(self, scene: &mut SceneSnapshot) -> Option<&mut Option<SceneWindowLayer>> {
        match self {
            Self::Window(at) => Some(&mut scene.windows.get_mut(at)?.layer),
            Self::Face(face, at) => Some(
                &mut scene
                    .cube
                    .as_mut()?
                    .faces
                    .get_mut(face)?
                    .windows
                    .get_mut(at)?
                    .layer,
            ),
            Self::DeclaredFace(node, at) => {
                let NodeContent::Face { windows, .. } =
                    &mut scene.declared.as_mut()?.nodes.get_mut(node)?.content
                else {
                    return None;
                };
                Some(&mut windows.get_mut(at)?.layer)
            }
            Self::Panel(at) => Some(&mut scene.layers.get_mut(at)?.raw_layer),
        }
    }
}

/// Whether `window`'s surface tree has more than one surface (subsurfaces), or it has popups:
/// it is drawn as one image when bent.
fn has_several_surfaces(window: &Window) -> bool {
    tree_surfaces(window) > 1 || has_popups(window)
}

/// Whether `window`'s own surface is a single pixel, which a mesh bends only in an image.
fn is_single_pixel(window: &Window) -> bool {
    window
        .toplevel()
        .is_some_and(|t| shows_single_pixel(t.wl_surface()))
}

/// Whether `window` has popups.
fn has_popups(window: &Window) -> bool {
    window.toplevel().is_some_and(|t| {
        PopupManager::popups_for_surface(t.wl_surface())
            .next()
            .is_some()
    })
}

pub(super) fn needs_tilted_client_layer(window: &Window, root: &RootColor) -> bool {
    root.needs_layer_on_planes(tree_surfaces(window))
}

/// How many surfaces `window`'s surface tree has (0 without a toplevel).
fn tree_surfaces(window: &Window) -> usize {
    let Some(toplevel) = window.toplevel() else {
        return 0;
    };
    let mut count = 0usize;
    with_surface_tree_downward(
        toplevel.wl_surface(),
        (),
        |_, _, ()| TraversalAction::DoChildren(()),
        |_, _, ()| count += 1,
        |_, _, ()| true,
    );
    count
}

/// A count that changes whenever `revision` does (its hash).
pub(crate) fn revision_count(revision: &LayerRevision) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    revision.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests;
