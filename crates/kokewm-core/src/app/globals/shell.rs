// SPDX-License-Identifier: GPL-3.0-or-later
//! Surfaces and their roles: wl_compositor (version 6, whose surfaces are told their
//! preferred buffer scale and transform by `app::preferred_scale`; with wl_subcompositor)
//! and xdg_wm_base, and who decorates the windows (xdg-decoration and KDE's server
//! decorations). Their handlers are `app::compositor`, `app::xdg_shell` and
//! `app::decoration`. With xdg-foreign (v1 and v2, kokeWM's own `protocols::xdg_foreign`,
//! one table), a client exports its toplevel's handle and another client (a portal) imports
//! it and makes it the parent of a dialog of its own: the dialog is then a dialog of that
//! window (`app::xdg_foreign`). What a client says beside about its toplevels: that a dialog
//! is modal (xdg-dialog, `app::xdg_shell`) and what the toplevel is, for policies
//! (xdg-toplevel-tag, `app::toplevel_tag`); and the bell it rings for them (xdg-system-bell,
//! kokeWM's own `protocols::system_bell`; `app::bell`). With xdg-toplevel-drag, a client's
//! drag carries a window (`app::toplevel_drag`). The panels, wallpapers and launchers of
//! wlr-layer-shell are `app::layers`.

#[cfg(all(test, feature = "testkit"))]
mod tests;

use smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration_manager::Mode as KdeDefaultMode;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::wayland::compositor::CompositorState;
use smithay::wayland::shell::kde::decoration::KdeDecorationState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shell::wlr_layer::WlrLayerShellState;
use smithay::wayland::shell::xdg::decoration::XdgDecorationState;
use smithay::wayland::shell::xdg::dialog::XdgDialogState;
use smithay::wayland::xdg_toplevel_icon::XdgToplevelIconManager;
use smithay::wayland::xdg_toplevel_tag::XdgToplevelTagManager;

use crate::app::State;
use crate::protocols::system_bell;
use crate::protocols::xdg_foreign::{self, XdgForeign};
use crate::protocols::xdg_toplevel_drag;

pub(crate) struct ShellGlobals {
    pub(crate) compositor: CompositorState,
    pub(crate) xdg_shell: XdgShellState,
    _toplevel_icon: XdgToplevelIconManager,
    _dialog: XdgDialogState,
    _toplevel_tag: XdgToplevelTagManager,
    #[expect(dead_code, reason = "held for its global")]
    pub(crate) xdg_decoration: XdgDecorationState,
    pub(crate) kde_decoration: KdeDecorationState,
    pub(crate) xdg_foreign: XdgForeign,
    pub(crate) layer_shell: WlrLayerShellState,
}

impl ShellGlobals {
    /// KDE's decoration manager advertises client-side decorations until the configuration
    /// says otherwise (`State::config_applied`).
    pub(super) fn new(display: &DisplayHandle) -> Self {
        xdg_foreign::create_globals::<State>(display);
        system_bell::create_global::<State>(display);
        xdg_toplevel_drag::create_global::<State>(display);
        let mut toplevel_icon = XdgToplevelIconManager::new::<State>(display);
        toplevel_icon.replace_icon_sizes([16, 24, 32, 48, 64]);
        Self {
            compositor: CompositorState::new_v6::<State>(display),
            xdg_shell: XdgShellState::new::<State>(display),
            _toplevel_icon: toplevel_icon,
            _dialog: XdgDialogState::new::<State>(display),
            _toplevel_tag: XdgToplevelTagManager::new::<State>(display),
            xdg_decoration: XdgDecorationState::new::<State>(display),
            kde_decoration: KdeDecorationState::new::<State>(display, KdeDefaultMode::Client),
            xdg_foreign: XdgForeign::default(),
            layer_shell: WlrLayerShellState::new::<State>(display),
        }
    }
}
