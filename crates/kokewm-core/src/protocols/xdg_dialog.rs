// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-dialog-v1: a client says which of its toplevels are dialogs, and which of them are
//! modal. It is kept where Smithay keeps what is said of a toplevel
//! (`XdgToplevelSurfaceRoleAttributes::dialog_hint`), and the handler is told of a change.
//!
//! Smithay's own module makes a cycle of a toplevel and its dialog object, which only the
//! object's `destroy` breaks: a client that ends without it leaves its surface behind for good,
//! and GTK 4 makes the object for each of its windows. Here the object names its toplevel
//! weakly.

use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, Weak,
    backend::GlobalId,
};
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::dialog::ToplevelDialogHint;
use smithay::wayland::shell::xdg::{ToplevelSurface, XdgShellHandler, XdgToplevelSurfaceData};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use wayland_protocols::xdg::dialog::v1::server::xdg_dialog_v1::{self, XdgDialogV1};
use wayland_protocols::xdg::dialog::v1::server::xdg_wm_dialog_v1::{self, XdgWmDialogV1};
use wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;

pub(crate) trait XdgDialogHandler: XdgShellHandler {
    /// What `toplevel`'s client says of it as a dialog changed.
    fn dialog_hint_changed(&mut self, toplevel: ToplevelSurface);
}

pub(crate) struct DialogManager;

/// The dialog object of a toplevel. It does nothing once the toplevel is gone.
pub(crate) struct Dialog(Weak<XdgToplevel>);

pub(crate) fn create_global<D: GlobalDispatch<XdgWmDialogV1, DialogManager> + 'static>(
    display: &DisplayHandle,
) -> GlobalId {
    display.create_global::<D, XdgWmDialogV1, _>(1, DialogManager)
}

impl<D: Dispatch<XdgWmDialogV1, DialogManager> + 'static> GlobalDispatch2<XdgWmDialogV1, D>
    for DialogManager
{
    fn bind(
        &self,
        _: &mut D,
        _: &DisplayHandle,
        _: &Client,
        resource: New<XdgWmDialogV1>,
        init: &mut DataInit<'_, D>,
    ) {
        init.init(resource, DialogManager);
    }
}

impl<D> Dispatch2<XdgWmDialogV1, D> for DialogManager
where
    D: Dispatch<XdgDialogV1, Dialog> + XdgDialogHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _: &Client,
        manager: &XdgWmDialogV1,
        request: xdg_wm_dialog_v1::Request,
        _: &DisplayHandle,
        init: &mut DataInit<'_, D>,
    ) {
        match request {
            xdg_wm_dialog_v1::Request::GetXdgDialog { id, toplevel } => {
                init.init(id, Dialog(toplevel.downgrade()));
                // A toplevel says something of itself as a dialog for as long as it has the
                // object.
                if !say(state, &toplevel, ToplevelDialogHint::Dialog, |hint| {
                    hint == ToplevelDialogHint::Unknown
                }) {
                    manager.post_error(
                        xdg_wm_dialog_v1::Error::AlreadyUsed,
                        "the toplevel has a dialog object already",
                    );
                }
            }
            xdg_wm_dialog_v1::Request::Destroy => {}
            _ => unreachable!(),
        }
    }
}

impl<D: XdgDialogHandler + 'static> Dispatch2<XdgDialogV1, D> for Dialog {
    fn request(
        &self,
        state: &mut D,
        _: &Client,
        _: &XdgDialogV1,
        request: xdg_dialog_v1::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, D>,
    ) {
        let hint = match request {
            xdg_dialog_v1::Request::SetModal => ToplevelDialogHint::Modal,
            xdg_dialog_v1::Request::UnsetModal => ToplevelDialogHint::Dialog,
            xdg_dialog_v1::Request::Destroy => ToplevelDialogHint::Unknown,
            _ => unreachable!(),
        };
        if let Ok(toplevel) = self.0.upgrade() {
            say(state, &toplevel, hint, |_| true);
        }
    }
}

/// Keeps `hint` for `toplevel` if `may` allows it in place of the one before, and tells the
/// handler if it is another; false if `may` does not.
fn say<D: XdgDialogHandler>(
    state: &mut D,
    toplevel: &XdgToplevel,
    hint: ToplevelDialogHint,
    may: impl FnOnce(ToplevelDialogHint) -> bool,
) -> bool {
    let Some(toplevel) = state.xdg_shell_state().get_toplevel(toplevel) else {
        return true;
    };
    let before = with_states(toplevel.wl_surface(), |states| {
        let mut said = states
            .data_map
            .get::<XdgToplevelSurfaceData>()?
            .lock()
            .ok()?;
        let before = said.dialog_hint;
        may(before).then(|| {
            said.dialog_hint = hint;
            before
        })
    });
    let Some(before) = before else {
        return false;
    };
    if before != hint {
        state.dialog_hint_changed(toplevel);
    }
    true
}
