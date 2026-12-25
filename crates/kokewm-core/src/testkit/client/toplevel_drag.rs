// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-toplevel-drag-v1 as a [`TestClient`] uses it: the source of its next drag is made
//! ahead, with a toplevel drag of it that windows are attached to before or during the drag.

use wayland_client::backend::protocol::ProtocolError;
use wayland_client::{Connection, Proxy, delegate_noop};
pub(super) use wayland_protocols::xdg::toplevel_drag::v1::client::xdg_toplevel_drag_manager_v1::XdgToplevelDragManagerV1 as Manager;
pub(crate) use wayland_protocols::xdg::toplevel_drag::v1::client::xdg_toplevel_drag_v1::XdgToplevelDragV1 as ClientToplevelDrag;

use super::{ClientError, ClientToplevel, Events, TestClient};

delegate_noop!(Events: ignore Manager);
delegate_noop!(Events: ignore ClientToplevelDrag);

impl TestClient {
    /// Makes the source of the client's next drag ([`Self::start_drag`]), offering
    /// `mime_type`, and a toplevel drag of it.
    pub(crate) fn prepare_toplevel_drag(
        &mut self,
        mime_type: &str,
    ) -> Result<ClientToplevelDrag, ClientError> {
        self.prepare_drag_source(mime_type)?;
        self.toplevel_drag_of_source()
    }

    /// A toplevel drag of the source of the client's next drag, or of the one going on.
    pub(crate) fn toplevel_drag_of_source(&mut self) -> Result<ClientToplevelDrag, ClientError> {
        let source = self
            .drag_source()
            .ok_or(ClientError::MissingGlobal("a drag source"))?;
        let manager = self
            .events
            .toplevel_drag
            .as_ref()
            .ok_or(ClientError::MissingGlobal("xdg_toplevel_drag_manager_v1"))?;
        Ok(manager.get_xdg_toplevel_drag(&source, &self.queue.handle(), ()))
    }

    /// Attaches `toplevel` to `drag`, held `offset` into its geometry.
    pub(crate) fn attach_to_drag(
        &self,
        drag: &ClientToplevelDrag,
        toplevel: ClientToplevel,
        (x, y): (i32, i32),
    ) -> Result<(), ClientError> {
        let role = self
            .events
            .toplevel(toplevel)
            .and_then(|t| t.role.as_ref())
            .ok_or(ClientError::UnknownToplevel)?;
        drag.attach(&role.xdg_toplevel, x, y);
        Ok(())
    }

    /// The protocol error that ended the connection, if one did.
    pub(crate) fn protocol_error(&self) -> Option<ProtocolError> {
        let backend = self.display.backend().upgrade()?;
        Connection::from_backend(backend).protocol_error()
    }
}
