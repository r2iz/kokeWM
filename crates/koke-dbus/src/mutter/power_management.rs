// SPDX-License-Identifier: GPL-3.0-or-later
//! `org.freedesktop.PowerManagement`'s inhibit interface (judgment-log 138): the programs that
//! keep the session from its power saving over D-Bus while they hold a cookie, as the
//! freedesktop power-management interface has them do. Firefox calls it when its
//! ScreenSaver call failed once (its wake lock's second back-end); others call it too. In a
//! kokeWM session the only power saving is the idleness (the idle notifications, DPMS), so a
//! hold here holds that back as a ScreenSaver hold does: the cookies are the idle holds'
//! ([`IdleHolds`]), shared with the ScreenSaver face.
//!
//! - `Inhibit(application, reason) → cookie` and `UnInhibit(cookie)`, answered to anyone
//!   (holding the idleness back reads nothing of the session); a cookie is released by the
//!   connection that took it, through this face, only.
//! - `HasInhibit() → b`: whether any program holds the idleness back, through either face.
//!   `HasInhibitChanged(b)` follows it (the service signals it when it changes).
//! - The object is `/org/freedesktop/PowerManagement/Inhibit`, under the name
//!   `org.freedesktop.PowerManagement`. The power-management interface's other parts
//!   (suspend, hibernate, `GetPowerSaveStatus`, …) are not offered: kokeWM does not put the
//!   machine to sleep.

use std::sync::Arc;

use zbus::object_server::SignalEmitter;
use zbus::{Connection, fdo, message::Header};

use super::idle_holds::IdleHolds;
use crate::Face;

/// The `PowerManagement` face's object.
pub(crate) struct PowerManagementFace {
    holds: Arc<IdleHolds>,
}

impl PowerManagementFace {
    /// The face whose cookies are `holds`'.
    pub(crate) fn new(holds: Arc<IdleHolds>) -> Self {
        Self { holds }
    }
}

#[zbus::interface(name = "org.freedesktop.PowerManagement.Inhibit")]
impl PowerManagementFace {
    /// Holds the session's idleness back until `UnInhibit` of the cookie, or until the
    /// caller's connection (or the bus's) goes. Refused (`LimitsExceeded`) past the holds'
    /// bounds, and (`Failed`) when the caller's connection cannot be watched.
    async fn inhibit(
        &self,
        application: String,
        reason: String,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<u32> {
        self.holds
            .take_by_call(Face::PowerManagement, conn, &header, &application, &reason)
            .await
    }

    /// Releases `cookie`, which the caller holds through this face.
    async fn un_inhibit(&self, cookie: u32, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.holds
            .release_by_call(Face::PowerManagement, &header, cookie)
    }

    /// Whether any program holds the idleness back, through this face or ScreenSaver.
    async fn has_inhibit(&self) -> bool {
        self.holds.any()
    }

    /// Whether any program holds the idleness back changed.
    #[zbus(signal)]
    pub(crate) async fn has_inhibit_changed(
        emitter: &SignalEmitter<'_>,
        has_inhibit: bool,
    ) -> zbus::Result<()>;
}
