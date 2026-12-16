// SPDX-License-Identifier: GPL-3.0-or-later
//! The parents xdg-foreign gives (`protocols::xdg_foreign`, v1 and v2): a toplevel of one
//! client as the parent of another client's toplevel, as `xdg_toplevel.set_parent` makes
//! one within a client. The window then becomes a dialog of that window
//! (`app::xdg_shell::parent_changed`). An exported toplevel that goes takes the parents
//! given through its handles with it.

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor;
use smithay::wayland::shell::is_valid_parent;
use smithay::wayland::shell::xdg::{XDG_TOPLEVEL_ROLE, XdgShellHandler, XdgToplevelSurfaceData};

use super::State;
use crate::protocols::xdg_foreign::{XdgForeign, XdgForeignHandler};

impl XdgForeignHandler for State {
    fn xdg_foreign(&mut self) -> &mut XdgForeign {
        &mut self.globals.shell.xdg_foreign
    }

    fn is_toplevel(&self, surface: &WlSurface) -> bool {
        compositor::get_role(surface) == Some(XDG_TOPLEVEL_ROLE)
    }

    fn set_foreign_parent(&mut self, child: &WlSurface, parent: &WlSurface) -> bool {
        if !self.is_toplevel(child) || !is_valid_parent(child, parent) {
            return false;
        }
        if replace_parent(child, |current| {
            (current.as_ref() != Some(parent)).then(|| Some(parent.clone()))
        }) {
            self.foreign_parent_changed(child);
        }
        true
    }

    fn unset_foreign_parent(&mut self, child: &WlSurface, parent: &WlSurface) {
        if replace_parent(child, |current| {
            (current.as_ref() == Some(parent)).then_some(None)
        }) {
            self.foreign_parent_changed(child);
        }
    }
}

impl State {
    /// Toplevel `surface` is gone: the parents given through its exports end.
    pub(super) fn foreign_toplevel_gone(&mut self, surface: &WlSurface) {
        for (child, parent) in self.globals.shell.xdg_foreign.toplevel_gone(surface) {
            self.unset_foreign_parent(&child, &parent);
        }
    }

    /// Tells the shell that `child`'s parent changed.
    fn foreign_parent_changed(&mut self, child: &WlSurface) {
        let toplevel = self
            .globals
            .shell
            .xdg_shell
            .toplevel_surfaces()
            .iter()
            .find(|toplevel| toplevel.wl_surface() == child)
            .cloned();
        if let Some(toplevel) = toplevel {
            XdgShellHandler::parent_changed(self, toplevel);
        }
    }
}

/// Sets the parent of toplevel `child` to what `change` makes of the current one (`None`:
/// leave it). Returns whether it changed.
fn replace_parent(
    child: &WlSurface,
    change: impl FnOnce(&Option<WlSurface>) -> Option<Option<WlSurface>>,
) -> bool {
    compositor::with_states(child, |states| {
        let Some(data) = states.data_map.get::<XdgToplevelSurfaceData>() else {
            return false;
        };
        let Ok(mut role) = data.lock() else {
            return false;
        };
        match change(&role.parent) {
            Some(parent) => {
                role.parent = parent;
                true
            }
            None => false,
        }
    })
}
