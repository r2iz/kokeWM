// SPDX-License-Identifier: GPL-3.0-or-later
//! Ending a client that would make the compositor hold more than it does for one:
//! `wl_display.error(no_memory)` on the client's display object, with a message that says
//! why. The color budgets (ADR-029 decision 15), the commits whose fence wait cannot be made
//! and the queues of synchronized subsurfaces (`app::implicit_sync`, G1c-sync-3), the dmabuf
//! caps and the fd shed (judgment-log 135, F8), the fd budget of a client's objects
//! (`app::fd_pressure`, judgment-log 145.3), the depth of subsurface trees (`app::compositor`,
//! judgment-log 145.6) and the length of popup chains (`app::popups`, J-11347) end clients so.

use std::ffi::CString;

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::protocol::{Interface, ProtocolError};
use smithay::reexports::wayland_server::backend::{ClientId, DisconnectReason};

/// wl_display as the backend names it (wayland-server makes no server code for it): what
/// finds a client's display object, whose protocol id is 1.
static WL_DISPLAY: Interface = Interface {
    name: "wl_display",
    version: 1,
    requests: &[],
    events: &[],
    c_ptr: None,
};

/// `wl_display.error.no_memory`.
const NO_MEMORY: u32 = 2;

/// Ends `client` with `wl_display.error(no_memory)` and `message`: the client is told the
/// error, then disconnected. One already gone is only disconnected. The callers log why.
pub(crate) fn end_client(handle: &DisplayHandle, client: &ClientId, message: String) {
    let backend = handle.backend_handle();
    match backend.object_for_protocol_id(client.clone(), &WL_DISPLAY, 1) {
        Ok(display) => backend.post_error(
            display,
            NO_MEMORY,
            CString::new(message.replace('\0', " ")).expect("no NUL left in the message"),
        ),
        Err(_) => backend.kill_client(
            client.clone(),
            DisconnectReason::ProtocolError(ProtocolError {
                code: NO_MEMORY,
                object_id: 1,
                object_interface: WL_DISPLAY.name.into(),
                message,
            }),
        ),
    }
}
