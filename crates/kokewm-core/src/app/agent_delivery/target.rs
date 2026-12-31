// SPDX-License-Identifier: GPL-3.0-or-later
//! Resolve an action against the current scene, including the original target
//! of a grab even when the pointer has left its input region.

use koke_geom::Point;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::get_parent;

use super::{Devices, Position, Scope, State, WindowId};
use crate::app::client::{ClientCaps, ClientProcess, ClientState};
use crate::app::focus::{FocusTarget, Hit};
use crate::app::windows::{has_buffer, root_surface};

pub(super) struct Target {
    pub(super) id: WindowId,
    pub(super) at: Position,
    pub(super) surface: WlSurface,
    pub(super) origin: Position,
}

impl State {
    pub(crate) fn agent_eligible(&self, id: WindowId) -> bool {
        self.agent_root(id).is_some()
    }

    pub(super) fn agent_root(&self, id: WindowId) -> Option<WlSurface> {
        let record = self.windows.get(id)?;
        let top = record.window().toplevel()?;
        let surface = top.wl_surface();
        if !self.windows.is_mapped(id)
            || !surface.is_alive()
            || !has_buffer(record)
            || top.parent().is_some()
        {
            return None;
        }
        let client = surface.client()?;
        let data = client.get_data::<ClientState>()?;
        if data.is_gone()
            || !(data.caps() == ClientCaps::ORDINARY
                || data.caps() == ClientCaps::SANDBOXED
                    && (data.sandbox().is_some() || self.agent_dedicated()))
        {
            return None;
        }

        // A client-supplied name can only veto delivery. ServiceChannel, IME
        // and Xwayland are excluded by the connection checks above.
        let exe = ClientProcess::of(Some(&client), &self.display).exe?;
        let facts = self.client_facts(top);
        if [exe.file_name()?.to_str()?, &facts.app_id, &facts.title]
            .iter()
            .any(|name| protected(name))
        {
            return None;
        }
        Some(surface.clone())
    }

    pub(super) fn agent_at(&self, scope: Scope, position: Position) -> Option<Position> {
        match scope {
            Scope::Desktop => Some(position),
            Scope::Window(id) => {
                let window = self.windows.get(id)?.window();
                let corner = self.geometry_corner(window, self.windows.shown_at(id)?);
                Some(Point::new(
                    corner.x() + position.x(),
                    corner.y() + position.y(),
                ))
            }
        }
    }

    pub(super) fn agent_surface(
        &self,
        expected: WindowId,
        surface: &WlSurface,
    ) -> Option<Position> {
        if !surface.is_alive() {
            return None;
        }
        let root = root_surface(surface);
        let id = self
            .window_of(&root)
            .or_else(|| self.popup_window_of(&root))?;
        if expected != id {
            return None;
        }
        let top = self.agent_root(id)?;
        if top.client() != surface.client() {
            return None;
        }
        let mut origin = self.surface_origin(&root)?;
        let mut current = surface.clone();
        loop {
            let view = with_renderer_surface_state(&current, |s| s.view())??;
            origin = Point::new(
                origin.x() + f64::from(view.offset.x),
                origin.y() + f64::from(view.offset.y),
            );
            if current == root {
                return Some(origin);
            }
            current = get_parent(&current)?;
        }
    }
}

/// Whether an app of this name asks for secrets or consent. The window of a nested kokeWM
/// does: through it an agent could see that desktop and press its Allow.
pub(in crate::app) fn protected(name: &str) -> bool {
    // An executable replaced by an update has this mark in /proc. Whole names only: many
    // titles mention kokeWM.
    let program = name.strip_suffix(" (deleted)").unwrap_or(name);
    if program == "kokewm" || program == crate::app::nested::WINDOW_APP_ID {
        return true;
    }
    let name = name.to_ascii_lowercase();
    [
        "polkit",
        "policykit",
        "pkexec",
        "portal",
        "authentication",
        "authenticate",
        "permission request",
        "askpass",
        "pinentry",
        "gcr-prompter",
        "keyring-prompter",
        "swaylock",
        "gtklock",
        "hyprlock",
    ]
    .iter()
    .any(|marker| name.contains(marker))
}

impl Devices {
    pub(super) fn holds_valid(&self, state: &State) -> bool {
        let valid = |window: Option<WindowId>, focus: Option<WlSurface>| {
            window
                .zip(focus)
                .is_some_and(|(id, surface)| state.agent_surface(id, &surface).is_some())
        };
        (self.buttons.is_empty() || valid(self.pointer_window, self.pointer.current_focus()))
            && (self.keyboard.pressed_keys().is_empty()
                || valid(self.keyboard_window, self.keyboard.current_focus()))
    }

    pub(super) fn pointer_target(
        &self,
        state: &State,
        position: Option<Position>,
    ) -> Result<Target, &'static str> {
        let held = if !self.buttons.is_empty() {
            let id = self.pointer_window.ok_or("lost pointer window")?;
            let (surface, _) = self
                .pointer
                .grab_start_data()
                .and_then(|grab| grab.focus)
                .ok_or("lost pointer grab")?;
            Some((id, surface))
        } else {
            None
        };
        state.agent_pointer_target(self.scope, position, held)
    }
}

impl State {
    pub(super) fn agent_pointer_target(
        &self,
        scope: Scope,
        position: Option<Position>,
        held: Option<(WindowId, WlSurface)>,
    ) -> Result<Target, &'static str> {
        let at = self
            .agent_at(scope, position.ok_or("move required")?)
            .ok_or("window not shown")?;
        if let Some((id, surface)) = held {
            let origin = self
                .agent_surface(id, &surface)
                .ok_or("lost pointer target")?;
            return self.agent_aim(scope, id, at, surface, origin);
        }
        let (id, surface, origin) = match scope {
            Scope::Window(id) => {
                let (surface, origin) = self.surface_at_rest(id, at).ok_or("outside window")?;
                (id, surface, origin)
            }
            Scope::Desktop => {
                if !self
                    .outputs
                    .iter()
                    .any(|(_, output)| output.frame.logical_rect().to_f64().contains_point(at))
                    || self.agent_panel_at(at)
                {
                    return Err("outside application");
                }
                let Some(Hit::Surface {
                    target: FocusTarget::Window(id),
                    surface,
                    origin,
                }) = self.scene_hit(self.outputs.desk_at(at), at)
                else {
                    return Err("outside application");
                };
                (id, surface, origin)
            }
        };
        self.agent_surface(id, &surface)
            .ok_or("ineligible target")?;
        self.agent_aim(scope, id, at, surface, origin)
    }

    /// `surface` with the origin that gives the client the point of its window shown at `at`:
    /// a point of the desktop goes back through the window's turn. Popups have none, and a
    /// point of the window itself is on its unturned plane already.
    fn agent_aim(
        &self,
        scope: Scope,
        id: WindowId,
        at: Position,
        surface: WlSurface,
        origin: Position,
    ) -> Result<Target, &'static str> {
        let turned = matches!(scope, Scope::Desktop)
            && self.window_projection(id).is_some()
            && self.agent_root(id).as_ref() == Some(&root_surface(&surface));
        let origin = if turned {
            // Near the vanishing line a point can be past what wl_fixed holds.
            let fits = |p: &Position| {
                (p.x() - origin.x()).abs() < 8_388_608.0 && (p.y() - origin.y()).abs() < 8_388_608.0
            };
            let point = (self.window_input_point(id, at).filter(fits)).ok_or("outside window")?;
            Point::new(
                origin.x() + (at.x() - point.x()),
                origin.y() + (at.y() - point.y()),
            )
        } else {
            origin
        };
        Ok(Target {
            id,
            at,
            surface,
            origin,
        })
    }
}
