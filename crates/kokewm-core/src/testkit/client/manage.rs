// SPDX-License-Identifier: GPL-3.0-or-later
//! What a [`TestClient`] asks of the window management for its toplevels: the moves and
//! resizes it starts from a press of the pointer, its size limits and minimizing; and the
//! configures it received, to acknowledge one at a time (an older one, say).

pub use wayland_protocols::xdg::shell::client::xdg_toplevel::ResizeEdge;

use super::{ClientError, ClientToplevel, TestClient, ToplevelConfigure};

/// The most configures a toplevel records: a test past it has run away.
pub(super) const MAX_CONFIGURES: usize = 100_000;

impl TestClient {
    /// Every configure `toplevel` received, with its serial, in order.
    pub fn configures(&self, toplevel: ClientToplevel) -> Vec<(u32, ToplevelConfigure)> {
        self.events
            .toplevel(toplevel)
            .map(|t| t.configures.clone())
            .unwrap_or_default()
    }

    /// The tiled states (left, right, top, bottom) of the latest configure of `toplevel`.
    pub fn tiled(&self, toplevel: ClientToplevel) -> [bool; 4] {
        self.events
            .toplevel(toplevel)
            .map_or([false; 4], |t| t.tiled)
    }

    /// The tiled states of every configure `toplevel` received, in order.
    pub fn tiled_configures(&self, toplevel: ClientToplevel) -> Vec<[bool; 4]> {
        self.events
            .toplevel(toplevel)
            .map(|t| t.tiled_configures.clone())
            .unwrap_or_default()
    }

    /// Whether the latest configure of `toplevel` has the `resizing` state.
    pub fn is_resizing(&self, toplevel: ClientToplevel) -> bool {
        self.events.toplevel(toplevel).is_some_and(|t| t.resizing)
    }

    /// Acknowledges the configure of `serial` (not necessarily the latest); the next commit
    /// takes it.
    pub fn ack_configure(
        &mut self,
        toplevel: ClientToplevel,
        serial: u32,
    ) -> Result<(), ClientError> {
        let t = self
            .events
            .toplevel_mut(toplevel)
            .ok_or(ClientError::UnknownToplevel)?;
        let role = t.role.as_ref().ok_or(ClientError::UnknownToplevel)?;
        role.xdg_surface.ack_configure(serial);
        if t.configure == Some(serial) {
            t.configure = None;
        }
        Ok(())
    }

    /// Sets the minimum size of `toplevel` (0: none); it applies with the next commit.
    pub fn set_min_size(
        &mut self,
        toplevel: ClientToplevel,
        width: i32,
        height: i32,
    ) -> Result<(), ClientError> {
        self.xdg_toplevel(toplevel)?.set_min_size(width, height);
        Ok(())
    }

    /// Sets the maximum size of `toplevel` (0: none); it applies with the next commit.
    pub fn set_max_size(
        &mut self,
        toplevel: ClientToplevel,
        width: i32,
        height: i32,
    ) -> Result<(), ClientError> {
        self.xdg_toplevel(toplevel)?.set_max_size(width, height);
        Ok(())
    }

    /// Asks for `toplevel` to be minimized.
    pub fn set_minimized(&mut self, toplevel: ClientToplevel) -> Result<(), ClientError> {
        self.xdg_toplevel(toplevel)?.set_minimized();
        Ok(())
    }

    /// The serial of the latest button press the client received.
    pub fn press_serial(&self) -> Option<u32> {
        self.events.seat_devices.button_serial
    }

    /// Asks to move `toplevel` with the pointer, from the latest press the client received.
    pub fn request_move(&mut self, toplevel: ClientToplevel) -> Result<(), ClientError> {
        let serial = self
            .press_serial()
            .ok_or(ClientError::MissingGlobal("a button press"))?;
        self.request_move_with_serial(toplevel, serial)
    }

    /// Asks to move `toplevel` with the pointer, naming the press of `serial`.
    pub fn request_move_with_serial(
        &mut self,
        toplevel: ClientToplevel,
        serial: u32,
    ) -> Result<(), ClientError> {
        let seat = self
            .events
            .seat
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_seat"))?;
        self.xdg_toplevel(toplevel)?._move(&seat, serial);
        Ok(())
    }

    /// Asks to resize `toplevel` at `edge` with the pointer, from the latest press the
    /// client received.
    pub fn request_resize(
        &mut self,
        toplevel: ClientToplevel,
        edge: ResizeEdge,
    ) -> Result<(), ClientError> {
        let serial = self
            .press_serial()
            .ok_or(ClientError::MissingGlobal("a button press"))?;
        let seat = self
            .events
            .seat
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_seat"))?;
        self.xdg_toplevel(toplevel)?.resize(&seat, serial, edge);
        Ok(())
    }
}
