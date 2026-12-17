// SPDX-License-Identifier: GPL-3.0-or-later
//! Virtual pointer requests on the fixture's seat.

use super::{ClientError, Events, TestClient};
use wayland_client::delegate_noop;
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

pub(super) type Manager = ZwlrVirtualPointerManagerV1;

impl TestClient {
    /// Create a pointer targeting a named output or the entire desktop.
    pub fn virtual_pointer(
        &self,
        output: Option<&str>,
    ) -> Result<ZwlrVirtualPointerV1, ClientError> {
        let manager = self
            .events
            .virtual_pointer
            .as_ref()
            .ok_or(ClientError::MissingGlobal(
                "zwlr_virtual_pointer_manager_v1",
            ))?;
        let seat = self.events.seat.as_ref();
        let qh = self.queue.handle();
        Ok(match output {
            Some(name) => manager.create_virtual_pointer_with_output(
                seat,
                Some(&self.events.output_named(name)?),
                &qh,
                (),
            ),
            None => manager.create_virtual_pointer(seat, &qh, ()),
        })
    }
}

delegate_noop!(Events: ignore ZwlrVirtualPointerManagerV1);
delegate_noop!(Events: ignore ZwlrVirtualPointerV1);
