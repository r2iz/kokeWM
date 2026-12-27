// SPDX-License-Identifier: GPL-3.0-or-later
//! What the rules of `[[capture.hide]]` hide of the windows, the panels and an output's scene
//! (ADR-045 decisions 1, 3 and 5).
//!
//! | What a scene shows | Hidden with |
//! |---|---|
//! | a window (in place, in a crossfade, small or on a face in an overview mode), its popups and subsurfaces | the window |
//! | a layer-shell surface and its popups | its namespace |
//! | the ghost of a closed window or panel | what hid it as it closed |
//! | a drag's icon | the window or the panel the drag started from |
//! | an input method's popup | the window or the panel its text is in |
//!
//! A window is hidden while a rule matches what its client calls it now, or called it as its
//! contents were drawn (`drawn_names`): a title that no longer matches uncovers the contents
//! that come after it, not those it came before. Contents a rule hid stay hidden while a
//! picture may still show them: an overview's cards are drawn anew in turns, and a crossfade
//! starts from its window's old contents.

use std::collections::HashSet;

use smithay::desktop::{LayerSurface, Window};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use super::drawn_names;
use crate::app::State;
use crate::app::windows::root_surface;
use crate::capture::{Audience, HideFrom};
use crate::elements::declared::NodeContent;
use crate::elements::scene::SceneSnapshot;
use crate::elements::withheld::Withheld;
use crate::wm::WindowId;

impl State {
    /// From whom the rules hide window `id`.
    pub(in crate::app) fn window_hidden(&self, id: WindowId) -> Option<HideFrom> {
        let rules = &self.config().capture;
        if rules.hide.is_empty() {
            return None;
        }
        let toplevel = self.windows.get(id)?.window().toplevel()?;
        let pictured = (self.capture.pictured.iter())
            .filter(|&&(window, _)| window == id && self.may_show_former_contents(id))
            .map(|&(_, from)| from);
        drawn_names::counting(toplevel.wl_surface())
            .iter()
            .filter_map(|names| rules.hides_window(&names.app_id, &names.title))
            .chain(pictured)
            .max()
    }

    /// Whether some output may draw window `id` from a picture of its former contents.
    fn may_show_former_contents(&self, id: WindowId) -> bool {
        self.overview_modes_show() || self.fx.crossfades(id)
    }

    /// A commit of `surface` applied, its buffer not taken yet: a new one is drawn under what
    /// the client calls its window now.
    pub(in crate::app) fn capture_contents_committed(&mut self, surface: &WlSurface) {
        if !drawn_names::has_new_buffer(surface) {
            return;
        }
        let root = root_surface(surface);
        let Some(former) = drawn_names::drawn_anew(&root) else {
            return;
        };
        let hid = (self.config().capture).hides_window(&former.app_id, &former.title);
        if let Some(from) = hid
            && let Some(id) = self.window_of(&root)
            && self.may_show_former_contents(id)
        {
            self.capture.pictured.push((id, from));
        }
        self.capture_names_changed();
    }

    /// Forgets the former contents of windows that no picture shows any more.
    pub(super) fn forget_former_contents(&mut self) {
        if self.capture.pictured.is_empty() {
            return;
        }
        let mut pictured = std::mem::take(&mut self.capture.pictured);
        pictured.retain(|&(id, _)| self.may_show_former_contents(id));
        self.capture.pictured = pictured;
    }

    /// Whether window `id` is hidden from the captures for `audience`.
    pub(in crate::app) fn window_hidden_from(&self, id: WindowId, audience: Audience) -> bool {
        self.window_hidden(id)
            .is_some_and(|from| from.includes(audience))
    }

    /// From whom the rules hide what `surface` is a part of: its window, or its panel.
    pub(in crate::app) fn surface_hidden(&self, surface: &WlSurface) -> Option<HideFrom> {
        let root = root_surface(surface);
        match (self.window_of(&root)).or_else(|| self.popup_window_of(&root)) {
            Some(window) => self.window_hidden(window),
            None => self.panel_hidden(&self.panel_of(&root)?),
        }
    }

    /// A window says another title or app ID, or was drawn anew under it: what the captures
    /// hide may have changed. Their next frames follow, if anything captures.
    pub(in crate::app) fn capture_names_changed(&mut self) {
        if !self.config().capture.hide.is_empty() && self.captures_running() > 0 {
            self.redraw_scene();
        }
    }

    /// The rules changed: no frame drawn or asked for under the former ones reaches a share any
    /// more. All of them are drawn again, the windows' own too.
    pub(in crate::app) fn capture_rules_changed(&mut self) {
        self.withdraw_shares();
        self.redraw_scene();
    }

    fn panel_hidden(&self, panel: &LayerSurface) -> Option<HideFrom> {
        self.config().capture.hides_layer(panel.namespace())
    }

    /// What of `scene` the captures for `audience` are not shown.
    pub(super) fn withheld_from(&self, audience: Audience, scene: &SceneSnapshot) -> Withheld {
        let mut withheld = Withheld::default();
        if self.config().capture.hide.is_empty() {
            return withheld;
        }
        // Each field by name: a new one is hidden here, or is told to show nothing of a client.
        let SceneSnapshot {
            windows,
            ghosts,
            overlay_ghosts,
            layers,
            lock,
            drag_icon,
            ime_popups,
            overview,
            cube,
            declared,
            fullscreen: _,
            overlays: _,
            cursor: _,
            indicator: _,
            scanout_panels: _,
            scanout_overlays: _,
            scanout_shapes: _,
            sky: _,
            cursor_decoration: _,
            snap_preview: _,
            captures: _,
            redacted: _,
            effects: _,
            fade: _,
            annotations: _,
            post: _,
            scanout: _,
            encoded_cursor: _,
            joined_cursor: _,
            mirrored: _,
            surface_colors: _,
            client_glasses: _,
        } = scene;
        let hides = |from: Option<HideFrom>| from.is_some_and(|from| from.includes(audience));
        if let Some(icon) = drag_icon
            && hides(self.drag_hidden())
        {
            withheld.root(icon.surface.clone());
        }
        if lock.is_some() {
            return withheld;
        }
        let on_faces = cube.iter().flat_map(|cube| &cube.faces);
        let small = overview.iter().flat_map(|overview| &overview.windows);
        let mut shown: Vec<&Window> = (windows.iter())
            .chain(on_faces.flat_map(|face| &face.windows))
            .map(|w| &w.window)
            .chain(small.map(|w| &w.window))
            .collect();
        for node in declared.iter().flat_map(|declared| &declared.nodes) {
            match &node.content {
                NodeContent::Thumbnails { windows, .. } => {
                    shown.extend(windows.iter().map(|w| &w.window));
                }
                NodeContent::Face { windows, .. } => {
                    shown.extend(windows.iter().map(|w| &w.window));
                }
            }
        }
        // A window may show in several places at once: its names are matched once.
        let roots: HashSet<&WlSurface> = (shown.into_iter())
            .filter_map(|window| Some(window.toplevel()?.wl_surface()))
            .collect();
        for root in roots {
            if hides(self.surface_hidden(root)) {
                withheld.root(root.clone());
            }
        }
        for panel in layers {
            if hides(self.panel_hidden(&panel.surface)) {
                withheld.root(panel.surface.wl_surface().clone());
            }
        }
        for ghost in ghosts.iter().chain(overlay_ghosts) {
            if hides(ghost.hidden) {
                withheld.ghost(ghost.key);
            }
        }
        let writes_in = self.input_method_popup().map(|anchor| &anchor.surface);
        if hides(writes_in.and_then(|surface| self.surface_hidden(surface))) {
            for popup in ime_popups {
                withheld.root(popup.surface.clone());
            }
        }
        withheld
    }
}
