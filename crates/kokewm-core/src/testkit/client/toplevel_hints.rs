// SPDX-License-Identifier: GPL-3.0-or-later
//! What a [`TestClient`] says beside of its windows: which are dialogs (xdg-dialog), what each
//! is (xdg-toplevel-tag), and its bell (xdg-system-bell).

use wayland_client::delegate_noop;
use wayland_protocols::xdg::dialog::v1::client::xdg_dialog_v1::XdgDialogV1;
use wayland_protocols::xdg::dialog::v1::client::xdg_wm_dialog_v1::XdgWmDialogV1;
use wayland_protocols::xdg::system_bell::v1::client::xdg_system_bell_v1::XdgSystemBellV1;
use wayland_protocols::xdg::toplevel_tag::v1::client::xdg_toplevel_tag_manager_v1::XdgToplevelTagManagerV1;

use super::{ClientError, ClientSurface, ClientToplevel, Events, TestClient};

#[derive(Default)]
pub(super) struct ToplevelHints {
    pub(super) dialogs: Option<XdgWmDialogV1>,
    pub(super) tags: Option<XdgToplevelTagManagerV1>,
    pub(super) bell: Option<XdgSystemBellV1>,
}

impl TestClient {
    /// The dialog object of `toplevel`, a new one at each call.
    pub(crate) fn xdg_dialog(&self, toplevel: ClientToplevel) -> Result<XdgDialogV1, ClientError> {
        let dialogs = (self.events.hints.dialogs.as_ref())
            .ok_or(ClientError::MissingGlobal("xdg_wm_dialog_v1"))?;
        Ok(dialogs.get_xdg_dialog(self.xdg_toplevel(toplevel)?, &self.queue.handle(), ()))
    }

    fn tags(&self) -> Result<&XdgToplevelTagManagerV1, ClientError> {
        (self.events.hints.tags.as_ref())
            .ok_or(ClientError::MissingGlobal("xdg_toplevel_tag_manager_v1"))
    }

    pub(crate) fn set_toplevel_tag(
        &self,
        toplevel: ClientToplevel,
        tag: &str,
    ) -> Result<(), ClientError> {
        let toplevel = self.xdg_toplevel(toplevel)?;
        self.tags()?.set_toplevel_tag(toplevel, tag.into());
        Ok(())
    }

    pub(crate) fn set_toplevel_description(
        &self,
        toplevel: ClientToplevel,
        description: &str,
    ) -> Result<(), ClientError> {
        let toplevel = self.xdg_toplevel(toplevel)?;
        self.tags()?
            .set_toplevel_description(toplevel, description.into());
        Ok(())
    }

    /// Rings the bell, for `surface` if it names one.
    pub(crate) fn ring_bell(&self, surface: Option<ClientSurface>) -> Result<(), ClientError> {
        let bell = (self.events.hints.bell.as_ref())
            .ok_or(ClientError::MissingGlobal("xdg_system_bell_v1"))?;
        let surface = surface
            .map(|surface| self.events.wl_surface(surface))
            .transpose()?;
        bell.ring(surface);
        Ok(())
    }
}

delegate_noop!(Events: ignore XdgWmDialogV1);
delegate_noop!(Events: ignore XdgDialogV1);
delegate_noop!(Events: ignore XdgToplevelTagManagerV1);
delegate_noop!(Events: ignore XdgSystemBellV1);
