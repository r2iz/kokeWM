// SPDX-License-Identifier: GPL-3.0-or-later
//! A call's caller: whom the faces that show the screen and the windows answer (m3-plan 3
//! の 46; ADR-024), and when a caller leaves the bus.
//!
//! Those faces answer only the portal backend, the unique name that owns [`PORTAL_BACKEND`]
//! on the bus when the call comes. Anyone else is refused with
//! `org.freedesktop.DBus.Error.AccessDenied`: the Wayland globals' trust boundary
//! (security-context) does not reach the bus, where any process could otherwise read the
//! windows' titles or the screen without a dialog. The owner is asked of the bus at each
//! call, so that a backend that went and came back (another unique name) is answered, and
//! its predecessor's name is not.
//!
//! What a caller holds past its call (an idle hold, a pick under way) ends when the caller
//! leaves the bus: a [`NameWatch`] placed on the bus waits for that, and [`name_gone`]
//! places one and waits.

use std::future::poll_fn;
use std::pin::Pin;

use zbus::Connection;
use zbus::export::futures_core::Stream;
use zbus::fdo;
use zbus::message::Header;

/// The well-known name of the portal backend the faces answer: xdg-desktop-portal-gnome.
pub(crate) const PORTAL_BACKEND: &str = "org.freedesktop.impl.portal.desktop.gnome";

/// The bus's own name, path and interface.
const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";
/// The error the bus answers `GetNameOwner` with for a name nobody owns.
const NAME_HAS_NO_OWNER: &str = "org.freedesktop.DBus.Error.NameHasNoOwner";

/// Refuses the call of `header` unless its sender is the portal backend on `conn`'s bus.
pub(crate) async fn require_portal_backend(
    conn: &Connection,
    header: &Header<'_>,
) -> fdo::Result<()> {
    let owner = match portal_backend_owner(conn).await {
        Ok(owner) => owner,
        Err(e) => {
            tracing::debug!(%e, "cannot ask the bus who the portal backend is");
            None
        }
    };
    let sender = header.sender().map(|name| name.as_str());
    if is_portal_backend(sender, owner.as_deref()) {
        Ok(())
    } else {
        tracing::debug!(
            sender,
            "a call from another process than the portal backend is refused"
        );
        Err(fdo::Error::AccessDenied(format!(
            "only the owner of {PORTAL_BACKEND} is answered"
        )))
    }
}

/// Whether `sender` (a call's sender, none on a connection without a bus) is `owner` (the
/// unique name that owns [`PORTAL_BACKEND`], none when nobody does).
fn is_portal_backend(sender: Option<&str>, owner: Option<&str>) -> bool {
    matches!((sender, owner), (Some(sender), Some(owner)) if sender == owner)
}

/// The unique name that owns [`PORTAL_BACKEND`] on `conn`'s bus, or `None`.
async fn portal_backend_owner(conn: &Connection) -> zbus::Result<Option<String>> {
    let reply = conn
        .call_method(
            Some(BUS),
            BUS_PATH,
            Some(BUS),
            "GetNameOwner",
            &(PORTAL_BACKEND,),
        )
        .await;
    match reply {
        Ok(reply) => Ok(Some(reply.body().deserialize::<String>()?)),
        Err(zbus::Error::MethodError(name, _, _)) if name.as_str() == NAME_HAS_NO_OWNER => Ok(None),
        Err(e) => Err(e),
    }
}

/// The unique name of a call's sender: `AccessDenied` on a connection without a bus (no
/// sender).
pub(crate) fn sender_of(header: &Header<'_>) -> fdo::Result<String> {
    header
        .sender()
        .map(|name| name.to_string())
        .ok_or_else(|| fdo::Error::AccessDenied("a call without a sender".into()))
}

/// A watch of a caller's unique name, placed on the bus: it ends once the name leaves the
/// bus ([`NameWatch::departure`]).
pub(crate) struct NameWatch {
    changes: fdo::NameOwnerChangedStream,
}

/// How a [`NameWatch`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Departure {
    /// The name left the bus.
    Left,
    /// The connection to the bus closed (its signals ended): no going can be told any more.
    Closed,
}

impl NameWatch {
    /// Watches `name` (a caller's unique name) on `conn`'s bus: `None` if it has already
    /// left. The bus is asked to tell of the name's going before it is asked whether the
    /// name is there, so that no going is missed.
    ///
    /// # Errors
    /// The bus refused either: the name cannot be watched.
    pub(crate) async fn place(conn: &Connection, name: &str) -> zbus::Result<Option<Self>> {
        let bus = fdo::DBusProxy::new(conn).await?;
        let changes = bus
            .receive_name_owner_changed_with_args(&[(0, name)])
            .await?;
        let owned = bus
            .name_has_owner(zbus::names::BusName::try_from(name)?)
            .await?;
        Ok(owned.then_some(Self { changes }))
    }

    /// Returns once the name has left the bus, or once the connection to the bus closed.
    pub(crate) async fn departure(mut self) -> Departure {
        while let Some(change) = poll_fn(|cx| Pin::new(&mut self.changes).poll_next(cx)).await {
            if change.args().is_ok_and(|args| args.new_owner().is_none()) {
                return Departure::Left;
            }
        }
        Departure::Closed
    }
}

/// Returns once `name` (a caller's unique name) has no owner on `conn`'s bus: at once if it
/// has none now.
///
/// # Errors
/// The name cannot be watched ([`NameWatch::place`]), or the connection to the bus closed
/// first.
pub(crate) async fn name_gone(conn: &Connection, name: &str) -> zbus::Result<()> {
    let Some(watch) = NameWatch::place(conn, name).await? else {
        return Ok(());
    };
    match watch.departure().await {
        Departure::Left => Ok(()),
        Departure::Closed => Err(zbus::Error::Failure(
            "the bus's NameOwnerChanged signals ended".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// m3-plan 3 の 46: only the owner's unique name, never a caller when nobody owns the
    /// name, never a call without a sender.
    #[test]
    fn only_the_unique_name_that_owns_the_portal_backends_name_is_it() {
        assert!(is_portal_backend(Some(":1.7"), Some(":1.7")));
        assert!(!is_portal_backend(Some(":1.8"), Some(":1.7")));
        assert!(!is_portal_backend(Some(":1.7"), None));
        assert!(!is_portal_backend(None, Some(":1.7")));
        assert!(!is_portal_backend(None, None));
        assert!(
            !is_portal_backend(Some(PORTAL_BACKEND), Some(":1.7")),
            "a well-known name is no sender"
        );
    }
}
