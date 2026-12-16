// SPDX-License-Identifier: GPL-3.0-or-later
//! koke-dbus's errors. zbus's own stay inside the crate (ADR-007, M3-0 addendum 1): a bus
//! that cannot be reached or a name that cannot be taken is a WARN and a face not
//! published, never an error of the app.

/// Why koke-dbus could not start.
#[derive(Debug, thiserror::Error)]
pub enum DbusError {
    /// The D-Bus thread could not be started.
    #[error("cannot start the D-Bus thread")]
    Thread(#[source] std::io::Error),
}
