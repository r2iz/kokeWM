// SPDX-License-Identifier: GPL-3.0-or-later
//! wlr-layer-shell (m2-plan 3.28, D1): the panels, docks, wallpapers, notifications and
//! launchers of each output, held in Smithay's `LayerMap` of that output.
//!
//! - A layer surface goes on the output its client named, else on the one the pointer is
//!   on, else on the first; with no output to go on, it is closed at once. Its output's map
//!   arranges it whenever it commits and whenever the outputs change: the map configures it
//!   (the initial configure answers its initial commit, once it is told the scale of its
//!   output) and enters its surfaces into the output.
//! - What the exclusive zones leave of an output is the output's usable area: new windows,
//!   maximized windows and the windows' popups keep to it, and the policy is told when it
//!   changes.
//! - Each output draws and hits its layer surfaces by layer in the scene's one order
//!   (m2-plan 3.16): overlay, top, the windows, bottom, background, each surface's popups
//!   in front of it. A panel's popup stays on the panel's output (all of it: the panel is in
//!   the area it reserves).
//! - The keyboard (`app::focus::effective`): the frontmost mapped surface of the overlay or
//!   top layer that takes the keyboard exclusively holds it. A surface that takes it on
//!   demand (or exclusively on the bottom or background layer, where the protocol leaves
//!   the focus to the compositor) gets it when it maps on the overlay or top layer and when
//!   it is clicked, and keeps it until a window is clicked or the policy focuses another
//!   one.
//! - Its output's frames answer its frame callbacks (`app::frame_callbacks`), and an idle
//!   inhibitor on it counts while it is mapped on a lit output (`app::idle`).
//! - When its output goes, a surface whose client named that output is closed (the
//!   protocol's `closed`); one kokeWM placed moves to an output that is left.

#[cfg(all(test, feature = "testkit"))]
mod size_tests;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect};
use koke_resource::census::Tracked;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::{
    LayerMap, LayerSurface, PopupKind, PopupManager, WindowSurfaceType, find_popup_root_surface,
    layer_map_for_output,
};
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Logical, Rectangle};
use smithay::wayland::shell::wlr_layer::{
    KeyboardInteractivity, Layer, LayerSurface as WlrLayerSurface, LayerSurfaceData,
    WlrLayerShellHandler, WlrLayerShellState,
};
use smithay::wayland::shell::xdg::PopupSurface;

use super::State;
use super::census_keys::LAYERS;
use super::focus::{FocusTarget, Hit};
use super::outputs::OutputEntry;
use super::policy::bridge::Change;
use super::preferred_scale::tell_tree;
use crate::elements::scene::{SceneLayer, SceneLayerSurface};
use crate::fx::SurfaceKey;
use crate::geom_bridge::output_rect_from_smithay;
use crate::input::OutputId;
use crate::wm::{Desk, WindowId};
use koke_time::{Clock as _, MonoTime};

/// The layers of the protocol, front to back.
const FRONT_TO_BACK: [Layer; 4] = [Layer::Overlay, Layer::Top, Layer::Bottom, Layer::Background];

/// What kokeWM keeps of the layer surfaces, beside the outputs' maps.
#[derive(Default)]
pub(super) struct Layers {
    records: Vec<LayerRecord>,
    /// The surface the user gave the keyboard to (one that takes it on demand), and the
    /// window the policy focused then: it keeps the keyboard while that stays the policy's
    /// focus.
    on_demand: Option<(WlSurface, Option<WindowId>)>,
    /// The key of the next surface's fade (`fx::SurfaceKey`).
    next_key: u64,
}

impl Layers {
    pub(super) fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

/// One layer surface, from its creation until its client destroys it.
struct LayerRecord {
    surface: WlrLayerSurface,
    /// Its client named its output: when that output goes, the surface is closed.
    named_output: bool,
    /// It had a buffer after its latest commit.
    mapped: bool,
    /// Names its fade (m4-plan E4).
    key: SurfaceKey,
    /// It is on the overlay layer, as its latest commit that mapped it said (the commit that
    /// unmaps it resets its state).
    on_overlay: bool,
    _tracked: Tracked,
}

impl Layers {
    fn record_mut(&mut self, surface: &WlSurface) -> Option<&mut LayerRecord> {
        self.records
            .iter_mut()
            .find(|record| record.surface.wl_surface() == surface)
    }

    fn key_of(&self, surface: &WlSurface) -> Option<SurfaceKey> {
        self.records
            .iter()
            .find(|record| record.surface.wl_surface() == surface)
            .map(|record| record.key)
    }

    fn named_output(&self, surface: &WlSurface) -> bool {
        self.records
            .iter()
            .any(|record| record.named_output && record.surface.wl_surface() == surface)
    }
}

impl State {
    /// What output `id` shows of the layer surfaces (`SceneSnapshot::layers`) on its frame
    /// for `target`: each one in its scene layer, front to back within it, where its (0, 0)
    /// is, at its alpha as it fades in (m4-plan E4).
    pub(super) fn scene_layers(
        &mut self,
        id: OutputId,
        target: MonoTime,
    ) -> Vec<SceneLayerSurface> {
        let Some(entry) = self.outputs.get(id) else {
            return Vec::new();
        };
        let origin = entry.frame.origin().to_f64();
        let map = layer_map_for_output(&entry.output);
        let shown: Vec<(SceneLayer, LayerSurface, Point<f64, GlobalLogical>)> = FRONT_TO_BACK
            .into_iter()
            .flat_map(|layer| {
                let map = &map;
                live_on(map, layer).filter_map(move |surface| {
                    let at = map.layer_geometry(surface)?.loc;
                    let loc =
                        Point::new(origin.x() + f64::from(at.x), origin.y() + f64::from(at.y));
                    Some((scene_layer(layer), surface.clone(), loc))
                })
            })
            .collect();
        drop(map);
        shown
            .into_iter()
            .map(|(layer, surface, loc)| {
                let alpha = self
                    .layers
                    .key_of(surface.wl_surface())
                    .map_or(1.0, |key| self.fx.surface_alpha(id, key, target));
                SceneLayerSurface {
                    layer,
                    surface,
                    loc,
                    alpha,
                    raw_layer: None,
                }
            })
            .collect()
    }

    /// The live layer surfaces of output `id`, front to back as [`Self::scene_layers`] draws
    /// them, each with its geometry on the output (`app::frame_loop`'s digest).
    #[cfg(all(test, feature = "testkit"))]
    pub(in crate::app) fn live_layers_on(
        &self,
        id: OutputId,
    ) -> Vec<(LayerSurface, (i32, i32, i32, i32))> {
        let Some(entry) = self.outputs.get(id) else {
            return Vec::new();
        };
        let map = layer_map_for_output(&entry.output);
        FRONT_TO_BACK
            .into_iter()
            .flat_map(|layer| {
                let map = &map;
                live_on(map, layer).map(move |surface| {
                    let g = map.layer_geometry(surface).unwrap_or_default();
                    (surface.clone(), (g.loc.x, g.loc.y, g.size.w, g.size.h))
                })
            })
            .collect()
    }

    /// What `at` is on among the layer surfaces drawn in `layer` (a scene layer of the layer
    /// shell) on `desk`: the frontmost surface there (a popup before its surface), by its input
    /// region.
    pub(super) fn layer_hit(
        &self,
        layer: SceneLayer,
        desk: Desk,
        at: Point<f64, GlobalLogical>,
    ) -> Option<Hit<WlSurface>> {
        if self.layers.is_empty() {
            return None;
        }
        let layer = FRONT_TO_BACK
            .into_iter()
            .find(|&l| scene_layer(l) == layer)?;
        self.outputs.on_desk(desk).find_map(|(_, entry)| {
            let origin = entry.frame.origin().to_f64();
            let map = layer_map_for_output(&entry.output);
            live_on(&map, layer).find_map(|surface| {
                let loc = map.layer_geometry(surface)?.loc;
                let corner: Point<f64, GlobalLogical> =
                    Point::new(origin.x() + f64::from(loc.x), origin.y() + f64::from(loc.y));
                let (under, offset) = surface.surface_under(
                    (at.x() - corner.x(), at.y() - corner.y()),
                    WindowSurfaceType::ALL,
                )?;
                Some(Hit::Surface {
                    target: FocusTarget::Layer(surface.wl_surface().clone()),
                    surface: under,
                    origin: Point::new(
                        corner.x() + f64::from(offset.x),
                        corner.y() + f64::from(offset.y),
                    ),
                })
            })
        })
    }

    /// The mapped surfaces of the overlay and top layers that take the keyboard
    /// exclusively, front to back (overlay first; within a layer, by output, the latest
    /// mapped first).
    pub(super) fn exclusive_layers(&self) -> Vec<WlSurface> {
        let mut found = Vec::new();
        for layer in [Layer::Overlay, Layer::Top] {
            for (_, entry) in self.outputs.iter() {
                let map = layer_map_for_output(&entry.output);
                found.extend(
                    live_on(&map, layer)
                        .filter(|surface| {
                            is_mapped(surface.wl_surface())
                                && surface.cached_state().keyboard_interactivity
                                    == KeyboardInteractivity::Exclusive
                        })
                        .map(|surface| surface.wl_surface().clone()),
                );
            }
        }
        found
    }

    /// The surface the user gave the keyboard to, while it holds it: it is mapped and takes
    /// the keyboard, and the policy still focuses the window it focused then.
    pub(super) fn layer_focus(&self) -> Option<WlSurface> {
        let (surface, since) = self.layers.on_demand.as_ref()?;
        (*since == self.windows.focus() && self.takes_keys_when_clicked(surface))
            .then(|| surface.clone())
    }

    /// The user activated a window: a layer surface they gave the keyboard to gives it back.
    pub(super) fn layers_give_keys_back(&mut self) {
        if self.layers.on_demand.take().is_some() {
            self.follow_focus();
        }
    }

    /// A first button went down on `hit`: a layer surface that takes the keyboard gets it,
    /// and a window (or its decoration) takes it back from the layer surfaces (the caller
    /// focuses that window).
    pub(super) fn layers_pressed(&mut self, hit: Option<&Hit<WlSurface>>) {
        match hit {
            Some(Hit::Surface {
                target: FocusTarget::Layer(root),
                ..
            }) if self.takes_keys_when_clicked(root) => {
                self.layers.on_demand = Some((root.clone(), self.windows.focus()));
                self.follow_focus();
            }
            Some(
                Hit::Surface {
                    target: FocusTarget::Window(_),
                    ..
                }
                | Hit::Decoration(..),
            ) => self.layers.on_demand = None,
            _ => {}
        }
    }

    /// Follows the applied commit of `surface`, if it is a layer surface's or one of its
    /// subsurfaces': the map of its output arranges it; the initial commit is answered with
    /// the initial configure, once the surface is told its output's scale (not the commit
    /// that unmaps it: the client commits again for that); a surface that maps on the
    /// overlay or top layer and takes the keyboard on demand gets it; one that unmaps
    /// dismisses its popups. The usable area, the keyboard and the pointer follow.
    pub(super) fn layer_committed(&mut self, surface: &WlSurface) {
        let Some((id, layer)) = self.layer_of(&super::windows::root_surface(surface)) else {
            return;
        };
        let Some(entry) = self.outputs.get(id) else {
            return;
        };
        let frame = entry.frame;
        layer_map_for_output(&entry.output).arrange();
        if layer.wl_surface() != surface {
            // A subsurface's own commit: the arrangement entered it into the output.
            return;
        }
        let mapped = is_mapped(surface);
        let on_overlay = layer.layer() == Layer::Overlay;
        let was_mapped = self
            .layers
            .record_mut(surface)
            .map(|record| {
                if mapped {
                    record.on_overlay = on_overlay;
                }
                std::mem::replace(&mut record.mapped, mapped)
            })
            .unwrap_or_default();
        if !was_mapped && !initial_configure_sent(surface) {
            tell_tree(surface, &frame);
            layer.layer_surface().send_configure();
        }
        if mapped && !was_mapped && takes_keys_when_mapped(&layer) {
            self.layers.on_demand = Some((surface.clone(), self.windows.focus()));
        }
        if mapped != was_mapped {
            self.layer_fade(surface, &layer, mapped);
        }
        if was_mapped && !mapped {
            self.dismiss_popups(surface);
        }
        self.layers_changed();
    }

    /// Layer surface `surface` (of `layer`) mapped or unmapped (`mapped`): a panel of the
    /// overlay layer fades in as it maps, as configured (Wayfire's `fade_enabled_for = type
    /// equals "overlay"`); the others show at once. Its fade ends as it unmaps.
    fn layer_fade(&mut self, surface: &WlSurface, layer: &LayerSurface, mapped: bool) {
        let Some(key) = self.layers.key_of(surface) else {
            return;
        };
        if mapped && layer.layer() == Layer::Overlay {
            let fade = self.layer_fade.clone();
            self.fx.fade_in(key, &fade, self.clock.now());
            self.redraw_moved();
        } else {
            self.fx.forget_surface(key);
        }
    }

    /// The root surfaces of the overlay panels that show (tests only).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn overlay_panels(&self) -> Vec<WlSurface> {
        self.layers
            .records
            .iter()
            .filter(|record| record.mapped && record.on_overlay)
            .map(|record| record.surface.wl_surface().clone())
            .collect()
    }

    /// If `surface` is an overlay panel that shows (the root of a mapped layer surface of the
    /// overlay layer): its fade's key, its output, and where its (0, 0) is.
    pub(super) fn overlay_closing(
        &self,
        surface: &WlSurface,
    ) -> Option<(SurfaceKey, OutputId, Point<f64, GlobalLogical>)> {
        let record = self.layers.records.iter().find(|record| {
            record.surface.wl_surface() == surface && record.mapped && record.on_overlay
        })?;
        let (id, layer) = self.layer_of(surface)?;
        let entry = self.outputs.get(id)?;
        let origin = entry.frame.origin().to_f64();
        let at = layer_map_for_output(&entry.output)
            .layer_geometry(&layer)?
            .loc;
        let loc = Point::new(origin.x() + f64::from(at.x), origin.y() + f64::from(at.y));
        Some((record.key, id, loc))
    }

    /// Follows a change of the outputs (one added, one with a new frame, one gone): each map
    /// arranges its surfaces for the output's frame, which tells them its scale again, and
    /// the usable areas follow (the caller makes the windows follow them).
    pub(super) fn layers_follow_outputs(&mut self) {
        for (_, entry) in self.outputs.iter() {
            let mut map = layer_map_for_output(&entry.output);
            map.cleanup();
            map.arrange();
            for surface in map.layers() {
                tell_layer(surface, &entry.frame);
            }
        }
        self.follow_usable();
    }

    /// Output `gone` was removed from the table: the layer surfaces on it whose clients
    /// named it are closed, the others go to the output the pointer is on, else to the first
    /// left (closed too if none is).
    pub(super) fn layers_output_gone(&mut self, gone: &OutputEntry) {
        let surfaces: Vec<LayerSurface> = {
            let mut map = layer_map_for_output(&gone.output);
            let surfaces: Vec<LayerSurface> = map.layers().cloned().collect();
            for surface in &surfaces {
                map.unmap_layer(surface);
            }
            surfaces.into_iter().filter(IsAlive::alive).collect()
        };
        let to = self
            .pointer_monitor()
            .or_else(|| self.outputs.monitors().next().map(|(id, _)| id));
        for surface in surfaces {
            let root = surface.wl_surface().clone();
            match to {
                Some(to) if !self.layers.named_output(&root) => self.place_layer(to, &surface),
                _ => {
                    self.dismiss_popups(&root);
                    surface.layer_surface().send_close();
                }
            }
        }
        self.follow_focus();
    }

    /// The output and the place on the desktop of the layer surface `root` is, or whose
    /// popup's root `root` is (its (0, 0)).
    pub(super) fn layer_place(
        &self,
        root: &WlSurface,
    ) -> Option<(OutputId, Point<f64, GlobalLogical>)> {
        let layer_root = self.layer_root(root)?;
        self.outputs.iter().find_map(|(id, entry)| {
            let map = layer_map_for_output(&entry.output);
            let surface = map.layer_for_surface(&layer_root, WindowSurfaceType::TOPLEVEL)?;
            let loc = map.layer_geometry(surface)?.loc;
            let origin = entry.frame.origin().to_f64();
            Some((
                id,
                Point::new(origin.x() + f64::from(loc.x), origin.y() + f64::from(loc.y)),
            ))
        })
    }

    /// Where `surface`'s (0, 0) is on the desktop, if it is a layer surface or the surface of
    /// one of its popups (each placed as Smithay draws it: at its offset from the layer
    /// surface, less its own geometry's corner).
    pub(super) fn layer_surface_origin(
        &self,
        surface: &WlSurface,
    ) -> Option<Point<f64, GlobalLogical>> {
        let root = self.layer_root(surface)?;
        let (_, origin) = self.layer_place(&root)?;
        if root == *surface {
            return Some(origin);
        }
        PopupManager::popups_for_surface(&root).find_map(|(popup, location)| {
            let offset = location - popup.geometry().loc;
            (popup.wl_surface() == surface).then(|| {
                Point::new(
                    origin.x() + f64::from(offset.x),
                    origin.y() + f64::from(offset.y),
                )
            })
        })
    }

    /// The frame of the output whose layer surface `surface` is, or one of whose popups (or
    /// their subsurfaces) it is.
    pub(super) fn layer_frame(&self, surface: &WlSurface) -> Option<OutputFrame> {
        let root = super::windows::root_surface(surface);
        let (id, _) = self.layer_place(&root)?;
        Some(self.outputs.get(id)?.frame)
    }

    /// Whether `surface` (a surface tree's root) is a mapped layer surface or a popup of
    /// one: it shows on its output.
    pub(super) fn layer_shown(&self, surface: &WlSurface) -> Option<OutputId> {
        let root = self.layer_root(surface)?;
        let (id, _) = self.layer_place(&root)?;
        is_mapped(&root).then_some(id)
    }

    /// The layer surfaces and their popups, each with the output whose frames pace it.
    pub(super) fn layer_roots(&self) -> Vec<(OutputId, WlSurface)> {
        let mut roots = Vec::new();
        for (id, entry) in self.outputs.iter() {
            let map = layer_map_for_output(&entry.output);
            for surface in map.layers().filter(|surface| surface.alive()) {
                let root = surface.wl_surface();
                roots.extend(
                    PopupManager::popups_for_surface(root)
                        .map(|(popup, _)| (id, popup.wl_surface().clone())),
                );
                roots.push((id, root.clone()));
            }
        }
        roots
    }

    /// Popup `popup` committed: if it is a layer surface's, it is told the scale of that
    /// surface's output, and its surfaces enter that output.
    pub(super) fn layer_popup_committed(&self, popup: &PopupSurface) {
        let Ok(root) = find_popup_root_surface(&PopupKind::Xdg(popup.clone())) else {
            return;
        };
        let Some(entry) = self
            .layer_place(&root)
            .and_then(|(id, _)| self.outputs.get(id))
        else {
            return;
        };
        tell_tree(popup.wl_surface(), &entry.frame);
        layer_map_for_output(&entry.output).arrange();
    }

    /// The layer surfaces changed: the usable areas follow (and what keeps to them), the
    /// keyboard and the pointer go where they go now, and the outputs draw again.
    fn layers_changed(&mut self) {
        if self.follow_usable() {
            self.refit_maximized();
            let ids: Vec<WindowId> = self.windows.iter().map(|(id, _)| id).collect();
            for id in ids {
                self.reconstrain_popups(id);
            }
            self.tell_policy(Change::Outputs);
            self.poll_policy();
        }
        self.follow_focus();
        self.refresh_pointer();
        self.redraw_scene();
    }

    /// Sets each output's usable area to what its map leaves. True if one changed.
    fn follow_usable(&mut self) -> bool {
        let usable: Vec<(OutputId, Rect<i32, GlobalLogical>)> = self
            .outputs
            .iter()
            .map(|(id, entry)| {
                let zone = layer_map_for_output(&entry.output).non_exclusive_zone();
                (id, usable_area(&entry.frame, zone))
            })
            .collect();
        let mut changed = false;
        for (id, area) in usable {
            changed |= self.outputs.set_usable(id, area);
        }
        changed
    }

    /// Puts `surface` on output `id`: told the output's scale, in the output's map.
    fn place_layer(&mut self, id: OutputId, surface: &LayerSurface) {
        let Some(entry) = self.outputs.get(id) else {
            surface.layer_surface().send_close();
            return;
        };
        tell_layer(surface, &entry.frame);
        if let Err(e) = layer_map_for_output(&entry.output).map_layer(surface) {
            tracing::debug!(%e, "a layer surface already on an output");
        }
    }

    /// The output whose layer surface `root` is, or whose layer surface's popup it is
    /// (`app::damage_route`).
    pub(super) fn layer_output_of(&self, root: &WlSurface) -> Option<OutputId> {
        let layer = self.layer_root(root)?;
        self.layer_of(&layer).map(|(id, _)| id)
    }

    /// The layer surface (in an output's map) whose surface is `root`, and that output.
    fn layer_of(&self, root: &WlSurface) -> Option<(OutputId, LayerSurface)> {
        self.outputs.iter().find_map(|(id, entry)| {
            layer_map_for_output(&entry.output)
                .layer_for_surface(root, WindowSurfaceType::TOPLEVEL)
                .map(|surface| (id, surface.clone()))
        })
    }

    /// The layer surface `surface` (a tree's root) is, or is a popup of.
    pub(super) fn panel_of(&self, surface: &WlSurface) -> Option<LayerSurface> {
        Some(self.layer_of(&self.layer_root(surface)?)?.1)
    }

    /// The layer surface's surface `surface` is, or that of the layer surface whose popup
    /// it is.
    fn layer_root(&self, surface: &WlSurface) -> Option<WlSurface> {
        if self.layer_of(surface).is_some() {
            return Some(surface.clone());
        }
        let popup = self.popup_of(surface)?;
        let root = find_popup_root_surface(&popup).ok()?;
        self.layer_of(&root).map(|_| root)
    }

    /// Whether the layer surface of `root` takes the keyboard when it is clicked: it is
    /// mapped and takes it at all.
    fn takes_keys_when_clicked(&self, root: &WlSurface) -> bool {
        self.layer_of(root).is_some_and(|(_, surface)| {
            is_mapped(root)
                && surface.cached_state().keyboard_interactivity != KeyboardInteractivity::None
        })
    }

    /// The output of `output`, a client's wl_output, in the outputs table.
    fn output_named(&self, output: &WlOutput) -> Option<OutputId> {
        let output = Output::from_resource(output)?;
        self.outputs
            .iter()
            .find_map(|(id, entry)| (entry.output == output).then_some(id))
    }
}

impl WlrLayerShellHandler for State {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.globals.shell.layer_shell
    }

    fn new_layer_surface(
        &mut self,
        surface: WlrLayerSurface,
        output: Option<WlOutput>,
        layer: Layer,
        namespace: String,
    ) {
        let named_output = output.is_some();
        let on = match &output {
            Some(output) => self.output_named(output),
            None => self
                .pointer_monitor()
                .or_else(|| self.outputs.monitors().next().map(|(id, _)| id)),
        };
        tracing::debug!(?layer, ?on, named_output, "a new layer surface");
        let key = SurfaceKey(self.layers.next_key);
        self.layers.next_key = self.layers.next_key.wrapping_add(1);
        self.layers.records.push(LayerRecord {
            surface: surface.clone(),
            named_output,
            mapped: false,
            key,
            on_overlay: false,
            _tracked: self.census.track(LAYERS),
        });
        match on {
            Some(id) => self.place_layer(id, &LayerSurface::new(surface, namespace)),
            None => {
                tracing::debug!("closing a layer surface: no output to show it on");
                surface.send_close();
            }
        }
    }

    fn new_popup(&mut self, _parent: WlrLayerSurface, popup: PopupSurface) {
        self.place_popup_again(&popup);
    }

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        let root = surface.wl_surface().clone();
        // An overlay panel that goes while it shows fades out as one that unmaps (m4-plan E4).
        self.fade_out_layer(&root);
        if let Some(key) = self.layers.key_of(&root) {
            self.fx.forget_surface(key);
        }
        self.layers
            .records
            .retain(|record| record.surface != surface);
        if self
            .layers
            .on_demand
            .as_ref()
            .is_some_and(|(focused, _)| *focused == root)
        {
            self.layers.on_demand = None;
        }
        self.dismiss_popups(&root);
        for (_, entry) in self.outputs.iter() {
            let mut map = layer_map_for_output(&entry.output);
            let layer = map
                .layers()
                .find(|layer| *layer.layer_surface() == surface)
                .cloned();
            if let Some(layer) = layer {
                map.unmap_layer(&layer);
            }
            // The surfaces already destroyed with their client.
            map.cleanup();
        }
        self.layers_changed();
    }
}

/// The live surfaces of `map` on the protocol's `layer`, front to back (the latest mapped
/// first). A surface destroyed with its client stays in the map until its layer surface's
/// destruction reaches the state.
fn live_on(map: &LayerMap, layer: Layer) -> impl Iterator<Item = &LayerSurface> {
    map.layers_on(layer).rev().filter(|surface| surface.alive())
}

/// The scene layer the surfaces of the protocol's `layer` are drawn in.
fn scene_layer(layer: Layer) -> SceneLayer {
    match layer {
        Layer::Overlay => SceneLayer::Overlay,
        Layer::Top => SceneLayer::Top,
        Layer::Bottom => SceneLayer::Bottom,
        Layer::Background => SceneLayer::Background,
    }
}

/// Tells `surface`, its subsurfaces and its popups the scale and transform of the output
/// of `frame`.
fn tell_layer(surface: &LayerSurface, frame: &OutputFrame) {
    tell_tree(surface.wl_surface(), frame);
    for (popup, _) in PopupManager::popups_for_surface(surface.wl_surface()) {
        tell_tree(popup.wl_surface(), frame);
    }
}

/// Whether `surface` has a buffer.
fn is_mapped(surface: &WlSurface) -> bool {
    with_renderer_surface_state(surface, |state| state.buffer().is_some()).unwrap_or(false)
}

/// Whether the initial configure of layer surface `surface` was sent (since it was created
/// or last unmapped).
fn initial_configure_sent(surface: &WlSurface) -> bool {
    smithay::wayland::compositor::with_states(surface, |states| {
        states
            .data_map
            .get::<LayerSurfaceData>()
            .and_then(|data| data.lock().ok().map(|data| data.initial_configure_sent))
            .unwrap_or(false)
    })
}

/// Whether `surface` gets the keyboard as it maps: it is on the overlay or top layer and
/// takes the keyboard on demand (the exclusive ones hold it while mapped anyway).
fn takes_keys_when_mapped(surface: &LayerSurface) -> bool {
    let state = surface.cached_state();
    matches!(state.layer, Layer::Overlay | Layer::Top)
        && state.keyboard_interactivity == KeyboardInteractivity::OnDemand
}

/// The part of the output shown in `frame` that its layer map leaves to windows: the map's
/// `zone` (in the output's logical coordinates) on the desktop, within the output's
/// logical rectangle. The map takes the output's logical size from Smithay's output state,
/// whose scale is a float: at a few scales (368/120 between 1 and 4) a size of exactly half
/// a pixel more than a whole number is rounded down there and up in kokeWM (ADR-012), and
/// the zone ends a logical pixel short of the output; it never reaches past it. A zone
/// koke-geom cannot hold (the map keeps its size at 0 or more, and its far edge within the
/// output's) leaves the whole output, as a clamp that makes no rectangle does.
fn usable_area(frame: &OutputFrame, zone: Rectangle<i32, Logical>) -> Rect<i32, GlobalLogical> {
    let output = frame.logical_rect();
    let Ok(zone) = output_rect_from_smithay(zone) else {
        return output;
    };
    let clamp = |v: i64, low: i32, high: i32| {
        i32::try_from(v.clamp(i64::from(low), i64::from(high))).unwrap_or(low)
    };
    let x = |v: i32| i64::from(output.left()) + i64::from(v);
    let y = |v: i32| i64::from(output.top()) + i64::from(v);
    let left = clamp(x(zone.left()), output.left(), output.right());
    let top = clamp(y(zone.top()), output.top(), output.bottom());
    let right = clamp(x(zone.right()), left, output.right());
    let bottom = clamp(y(zone.bottom()), top, output.bottom());
    Rect::from_edges(left, top, right, bottom).unwrap_or(output)
}
