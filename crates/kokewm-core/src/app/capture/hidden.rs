// SPDX-License-Identifier: GPL-3.0-or-later
//! What the rules of `[[capture.hide]]` hide of the windows, the panels and an output's scene
//! (ADR-045 decisions 1, 3 and 5).
//!
//! | What a scene shows | Hidden with |
//! |---|---|
//! | a window (in place, small or on a face in an overview mode), its popups and subsurfaces | the window, and the names its decoration's texts go by |
//! | a layer-shell surface and its popups | its namespace |
//! | the old contents of a crossfade, with their window | what it was called as they were taken |
//! | the ghost of a closed window or panel | what it was called as it closed |
//! | a drag's icon | the window or the panel the drag started from, as it was then and is now |
//! | an input method's popup | the window or the panel its text is in |
//!
//! A window is hidden while a rule matches what its client calls it now, or called it as its
//! contents were drawn (`drawn_names`): a title that no longer matches uncovers the contents
//! that come after it, not those it came before. The title its decoration draws goes by its
//! own names ([`text_names`]): it follows a layout, a policy's answer and a raster. Contents a
//! rule hid stay hidden while a picture may still show them: an overview's cards are drawn anew
//! in turns, and a crossfade starts from its window's old contents.
//!
//! A rule may be saved after a picture was taken: each picture (a ghost's, a drag's icon, a
//! crossfade's old contents, a card's) carries the names it goes by ([`Subject`]), which are
//! read against the rules of the frame that captures. A rule taken back uncovers a window
//! (unless an overview may still show what it hid), not the ghosts, the icons and the old
//! contents it hid as they were taken ([`PictureOf`]).

use std::collections::HashSet;

use smithay::desktop::{LayerSurface, Window};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;

use super::{drawn_names, names_shown};
use crate::app::State;
use crate::app::windows::root_surface;
use crate::capture::{AllNames, Audience, HideFrom, PictureOf, Subject};
use crate::elements::declared::NodeContent;
use crate::elements::scene::{SceneSnapshot, SceneWindow};
use crate::elements::ui::{UiPiece, text_names};
use crate::elements::withheld::Withheld;
use crate::vk_smithay::texture::VkTexture;
use crate::wm::WindowId;

impl State {
    /// From whom the rules hide window `id`.
    pub(in crate::app) fn window_hidden(&self, id: WindowId) -> Option<HideFrom> {
        let rules = &self.config().capture;
        if rules.hide.is_empty() {
            return None;
        }
        let shown = names_shown(self.windows.get(id)?.window());
        let former = (self.capture.pictured.iter())
            .find(|&&(window, _)| window == id && self.may_show_former_contents(id))
            .map(|&(_, from)| from);
        rules.hides_contents(shown.iter()).max(former)
    }

    /// From whom the rules hide `picture`.
    pub(in crate::app) fn picture_hidden(&self, picture: &PictureOf) -> Option<HideFrom> {
        let rules = &self.config().capture;
        rules.hides(&picture.subject).max(picture.hidden)
    }

    /// Whether the rules hide a text of `pieces`, a window's decoration drawn for `audience`.
    pub(in crate::app) fn texts_hidden_from<T>(
        &self,
        pieces: &[UiPiece<T>],
        audience: Audience,
    ) -> bool {
        let rules = &self.config().capture;
        !rules.hide.is_empty()
            && (rules.hides_contents(text_names(pieces).iter()))
                .is_some_and(|from| from.includes(audience))
    }

    /// What a picture taken now of what `surface` is a part of is of: its window, or its panel.
    pub(in crate::app) fn picture_of(&self, surface: &WlSurface) -> Option<PictureOf> {
        let root = root_surface(surface);
        match (self.window_of(&root)).or_else(|| self.popup_window_of(&root)) {
            Some(window) => self.picture_of_window(window),
            None => {
                let panel = self.panel_of(&root)?;
                Some(PictureOf {
                    subject: Subject::Panel(panel.namespace().to_owned()),
                    hidden: self.panel_hidden(&panel),
                })
            }
        }
    }

    /// What a picture taken now of window `id` is of.
    fn picture_of_window(&self, id: WindowId) -> Option<PictureOf> {
        Some(PictureOf {
            subject: Subject::Window(names_shown(self.windows.get(id)?.window())),
            hidden: self.window_hidden(id),
        })
    }

    /// What a snapshot's seed taken now of window `id`, with a decoration whose texts go by
    /// `texts`, is of: it draws nothing, and may show contents from before the latest commit.
    pub(in crate::app) fn picture_of_seed(
        &self,
        id: WindowId,
        texts: AllNames,
    ) -> Option<PictureOf> {
        let mut picture = self.picture_of_window(id)?;
        let toplevel = self.windows.get(id)?.window().toplevel()?;
        if let Subject::Window(names) = &mut picture.subject {
            let left = AllNames::from(drawn_names::left_behind(toplevel.wl_surface()));
            names.extend(left.lists());
            names.extend(texts.lists());
        }
        picture.hidden = self.picture_hidden(&picture);
        Some(picture)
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
        let Some(former) = drawn_names::drawn_anew(surface, &root) else {
            return;
        };
        let hid = (self.config().capture).hides_window(&former.app_id, &former.title);
        if let Some(from) = hid
            && let Some(id) = self.window_of(&root)
            && self.may_show_former_contents(id)
        {
            let pictured = &mut self.capture.pictured;
            match pictured.iter_mut().find(|(window, _)| *window == id) {
                Some((_, widest)) => *widest = from.max(*widest),
                None => pictured.push((id, from)),
            }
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
        self.shares_wait_for_a_frame();
        self.decorations_follow_hide_rules();
        self.capture.redacted_waits.clear();
        self.redraw_scene();
    }

    /// From whom the rules hide the old contents that toplevel `root`'s window fades from.
    fn old_contents_hidden(&self, root: &WlSurface) -> Option<HideFrom> {
        let image = self.fx.crossfade_image(self.window_of(root)?)?;
        self.picture_hidden(image.of.as_ref()?)
    }

    fn panel_hidden(&self, panel: &LayerSurface) -> Option<HideFrom> {
        self.config().capture.hides_layer(panel.namespace())
    }

    /// What of `scene` the captures for `audience` are not shown.
    pub(in crate::app) fn withheld_from(
        &self,
        audience: Audience,
        scene: &SceneSnapshot,
    ) -> Withheld {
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
        let mut live: Vec<&SceneWindow> = (windows.iter())
            .chain(on_faces.flat_map(|face| &face.windows))
            .collect();
        let mut shown: Vec<&Window> = Vec::new();
        let mut pictures: Vec<(&Window, &AllNames)> = Vec::new();
        for card in overview.iter().flat_map(|overview| &overview.windows) {
            shown.push(&card.window);
            pictures.extend(card.thumbnail.iter().map(|t| (&card.window, &t.names)));
        }
        for node in declared.iter().flat_map(|declared| &declared.nodes) {
            match &node.content {
                NodeContent::Thumbnails { windows, .. } => {
                    for card in windows {
                        shown.push(&card.window);
                        pictures.extend(card.picture.iter().map(|p| (&card.window, p.names())));
                    }
                }
                NodeContent::Face { windows, .. } => live.extend(windows),
            }
        }
        shown.extend(live.iter().map(|w| &w.window));
        // A window may show in several places at once: its names are matched once.
        let roots: HashSet<&WlSurface> = (shown.into_iter())
            .filter_map(|window| Some(window.toplevel()?.wl_surface()))
            .collect();
        for root in roots {
            if hides(self.surface_hidden(root)) {
                withheld.root(root.clone());
            }
        }
        // A card may wait to be drawn anew: its picture goes by the names it was drawn under.
        for (window, names) in pictures {
            if let Some(toplevel) = window.toplevel()
                && hides(self.config().capture.hides_contents(names.iter()))
            {
                withheld.root(toplevel.wl_surface().clone());
            }
        }
        // A decoration's title follows the client's later than its contents do: a layout and a
        // raster come first.
        for window in &live {
            let ui = window.decoration.as_ref().map(|d| &d.ui);
            let texts = ui.map_or_else(AllNames::default, |ui| ui.text_names::<VkTexture>());
            if let Some(toplevel) = window.window.toplevel()
                && hides(self.config().capture.hides_contents(texts.iter()))
            {
                withheld.root(toplevel.wl_surface().clone());
            }
        }
        for window in live.iter().filter(|w| w.crossfade.is_some()) {
            if let Some(toplevel) = window.window.toplevel()
                && hides(self.old_contents_hidden(toplevel.wl_surface()))
            {
                withheld.root(toplevel.wl_surface().clone());
            }
        }
        for panel in layers {
            if hides(self.panel_hidden(&panel.surface)) {
                withheld.root(panel.surface.wl_surface().clone());
            }
        }
        for ghost in ghosts.iter().chain(overlay_ghosts) {
            let mut images = self.fx.ghost_images();
            let image = images.find(|image| image.snapshot.key() == ghost.key);
            let of = image.and_then(|image| image.of.as_ref());
            if hides(of.and_then(|of| self.picture_hidden(of))) {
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
