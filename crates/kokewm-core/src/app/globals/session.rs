// SPDX-License-Identifier: GPL-3.0-or-later
//! The session's state as clients take part in it: ext-session-lock-v1, for the clients
//! that hold the session_lock cap (the lock itself is `app::lock`'s), and idle-inhibit
//! (whose inhibitors `app::idle` counts). kokeWM's own ext-idle-notify-v1 is `app::idle`'s.

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::wayland::idle_inhibit::IdleInhibitManagerState;
use smithay::wayland::session_lock::SessionLockManagerState;

use crate::app::State;
use crate::app::client::ClientCaps;

pub(crate) struct SessionGlobals {
    pub(crate) lock: SessionLockManagerState,
    #[expect(
        dead_code,
        reason = "held for its global: its handler needs none of its state"
    )]
    pub(crate) idle_inhibit: IdleInhibitManagerState,
}

impl SessionGlobals {
    pub(super) fn new(display: &DisplayHandle) -> Self {
        Self {
            lock: SessionLockManagerState::new::<State, _>(
                display,
                ClientCaps::filter(ClientCaps::SESSION_LOCK),
            ),
            idle_inhibit: IdleInhibitManagerState::new::<State>(display),
        }
    }
}
