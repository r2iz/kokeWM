// SPDX-License-Identifier: GPL-3.0-or-later
//! `org.freedesktop.ScreenSaver` (m3-plan P6b, 4.4; ADR-024): the programs that keep the
//! seat from idling over D-Bus (a video player, a browser showing a video) while they hold
//! a cookie, as a GNOME session's screensaver proxy answers them. The cookies are the idle
//! holds' ([`IdleHolds`]), shared with the PowerManagement face.
//!
//! - `Inhibit(application, reason) → cookie` and `UnInhibit(cookie)`, answered to anyone:
//!   holding the idleness back reads nothing of the session. A cookie is released by the
//!   connection that took it, through this face, only.
//! - The object is served at both paths programs call: `/org/freedesktop/ScreenSaver`
//!   (Chromium) and `/ScreenSaver` (Firefox), sharing the cookies.
//! - The screensaver's other methods (`GetActive`, `Lock`, `SimulateUserActivity`, …) are not
//!   offered: kokeWM's lock screen is a client's (ext-session-lock), not a D-Bus service's.

use std::sync::Arc;

use zbus::{Connection, fdo, message::Header};

use super::idle_holds::IdleHolds;
use crate::Face;

/// The second path the object is served at (Firefox's).
pub(crate) const LEGACY_PATH: &str = "/ScreenSaver";

/// The `ScreenSaver` face's object (one at each path, sharing the cookies).
pub(crate) struct ScreenSaverFace {
    holds: Arc<IdleHolds>,
}

impl ScreenSaverFace {
    /// The face whose cookies are `holds`'.
    pub(crate) fn new(holds: Arc<IdleHolds>) -> Self {
        Self { holds }
    }
}

#[zbus::interface(name = "org.freedesktop.ScreenSaver")]
impl ScreenSaverFace {
    /// Holds the seat back from idling until `UnInhibit` of the cookie, or until the
    /// caller's connection (or the bus's) goes. Refused (`LimitsExceeded`) past the holds'
    /// bounds, and (`Failed`) when the caller's connection cannot be watched.
    async fn inhibit(
        &self,
        application_name: String,
        reason_for_inhibit: String,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<u32> {
        self.holds
            .take_by_call(
                Face::ScreenSaver,
                conn,
                &header,
                &application_name,
                &reason_for_inhibit,
            )
            .await
    }

    /// Releases `cookie`, which the caller holds through this face.
    async fn un_inhibit(&self, cookie: u32, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.holds
            .release_by_call(Face::ScreenSaver, &header, cookie)
    }
}
