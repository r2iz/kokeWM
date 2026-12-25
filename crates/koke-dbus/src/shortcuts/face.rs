// SPDX-License-Identifier: GPL-3.0-or-later
//! `org.freedesktop.impl.portal.GlobalShortcuts`, version 2 (ADR-037): the sessions the
//! portal's frontend makes for applications, and the signals it is sent.
//!
//! Every call is refused unless its sender owns [`PORTAL_FRONTEND`], and every signal is
//! sent to the frontend that made the session alone. kokeWM asks the user nothing here, so
//! each call is answered at once and none has an `org.freedesktop.impl.portal.Request`
//! object to close it by: the frontend's `Close` of one finds nothing, which it allows.
//!
//! A session ends by its `Close` (the application closed it, or left the bus) or when the
//! frontend's name goes to another process or to none.

use std::collections::HashMap;
use std::future::poll_fn;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};
use std::time::Duration;

use zbus::export::futures_core::Stream;
use zbus::fdo::DBusProxy;
use zbus::message::Header;
use zbus::names::BusName;
use zbus::object_server::SignalEmitter;
use zbus::proxy::CacheProperties;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};
use zbus::{Connection, fdo};

use super::sessions::{RefusedSession, Session, SessionTable, node_above};
use super::{
    AskedShortcut, BindRequest, BoundShortcut, GlobalShortcuts, Notice, Press, SessionId,
    ShortcutsBackend, ShortcutsHandle, intake,
};
use crate::caller::{PORTAL_FRONTEND, require_portal_frontend, sender_of};
use crate::{Face, Reply};

type Props = HashMap<String, OwnedValue>;
/// `a(sa{sv})`: shortcuts, each its id and its properties.
type WireShortcuts = Vec<(String, HashMap<&'static str, Value<'static>>)>;

/// The interface's version: 2 has `ConfigureShortcuts`.
const VERSION: u32 = 2;
/// The version of the session objects' interface.
const SESSION_VERSION: u32 = 1;

/// A portal call's response: done, or not.
const DONE: u32 = 0;
const FAILED: u32 = 2;

/// What the face's objects share: the sessions, the compositor and how long it is waited
/// for.
pub(crate) struct Portal {
    sessions: Mutex<SessionTable>,
    backend: Arc<dyn ShortcutsBackend>,
    deadline: Duration,
    /// Where `Close` asks for its object to go once its call returned: the D-Bus thread's
    /// own loop (no task holds the connection).
    later: ShortcutsHandle,
    /// The WARNs of what an application asked too much of, each given once: it could ask on
    /// and on.
    told_full: Once,
    told_left_out: Once,
}

impl Portal {
    /// The portal of `shortcuts`, waiting `deadline` for each of the compositor's answers,
    /// and what the compositor tells it, for [`Self::relay`].
    pub(crate) fn new(
        shortcuts: GlobalShortcuts,
        deadline: Duration,
    ) -> (Arc<Self>, async_channel::Receiver<Notice>) {
        let portal = Arc::new(Self {
            sessions: Mutex::default(),
            backend: shortcuts.backend,
            deadline,
            later: shortcuts.handle,
            told_full: Once::new(),
            told_left_out: Once::new(),
        });
        (portal, shortcuts.notices)
    }

    fn sessions(&self) -> MutexGuard<'_, SessionTable> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Signals what the compositor tells until its handles are gone.
    pub(crate) async fn relay(
        self: &Arc<Self>,
        conn: &Connection,
        notices: async_channel::Receiver<Notice>,
    ) {
        while let Ok(notice) = notices.recv().await {
            let sent = match notice {
                Notice::Activated(press) => self.signal_press(conn, press, true).await,
                Notice::Deactivated(press) => self.signal_press(conn, press, false).await,
                Notice::Changed(id, shortcuts) => self.signal_change(conn, id, &shortcuts).await,
                Notice::Closed(path) => {
                    self.remove_object(conn, &path).await;
                    Ok(())
                }
            };
            if let Err(e) = sent {
                tracing::debug!(%e, "cannot signal the portal's frontend");
            }
        }
    }

    async fn signal_press(
        &self,
        conn: &Connection,
        press: Press,
        activated: bool,
    ) -> zbus::Result<()> {
        let Some(session) = self.sessions().get(press.session).cloned() else {
            return Ok(());
        };
        let emitter = emitter_to(conn, &session)?;
        let path = ObjectPath::try_from(session.path.as_str())?;
        let (id, time) = (press.id.as_str(), press.time_ms);
        if activated {
            GlobalShortcutsFace::activated(&emitter, path, id, time, HashMap::new()).await
        } else {
            GlobalShortcutsFace::deactivated(&emitter, path, id, time, HashMap::new()).await
        }
    }

    async fn signal_change(
        &self,
        conn: &Connection,
        id: SessionId,
        shortcuts: &[BoundShortcut],
    ) -> zbus::Result<()> {
        let Some(session) = self.sessions().get(id).cloned() else {
            return Ok(());
        };
        let emitter = emitter_to(conn, &session)?;
        let path = ObjectPath::try_from(session.path.as_str())?;
        GlobalShortcutsFace::shortcuts_changed(&emitter, path, on_the_wire(shortcuts)).await
    }

    /// Closes the sessions of each frontend whose name goes to another process or to none.
    /// Once the connection ends, or if the name cannot be followed, so do they all: nobody
    /// would be there to be told or to close one, and the keys would be taken for nothing.
    pub(crate) async fn watch_frontend(self: &Arc<Self>, conn: &Connection) {
        let changes = async {
            // No property cache: its task would hold the connection.
            let proxy = DBusProxy::builder(conn)
                .cache_properties(CacheProperties::No)
                .build()
                .await?;
            proxy
                .receive_name_owner_changed_with_args(&[(0, PORTAL_FRONTEND)])
                .await
        };
        let mut changes = match changes.await {
            Ok(changes) => changes,
            Err(e) => {
                tracing::warn!(
                    %e,
                    "cannot follow the portal's frontend: applications get no global shortcuts"
                );
                self.end();
                return;
            }
        };
        while let Some(change) = poll_fn(|cx| Pin::new(&mut changes).poll_next(cx)).await {
            let Ok(args) = change.args() else {
                continue;
            };
            let frontend = args.new_owner().as_ref().map(|name| name.as_str());
            let closed = self.sessions().close_all_but(frontend);
            for session in closed {
                self.backend.closed(session.id);
                self.remove_object(conn, &session.path).await;
            }
        }
        self.end();
    }

    /// The portal is served no longer.
    fn end(&self) {
        let closed = self.sessions().end();
        for session in closed {
            self.backend.closed(session.id);
        }
        self.later.ended();
    }

    /// Takes the object of the session that was at `path` away, and the nodes above it, up to
    /// one that a session is at or below. zbus drops an object with all that is below it, and
    /// the frontend puts a session whose name is in use below the one that has it: that one's
    /// object stays until those below closed.
    async fn remove_object(self: &Arc<Self>, conn: &Connection, path: &str) {
        let server = conn.object_server();
        let (mut next, mut gone) = (Some(path), None);
        while let Some(node) = next.filter(|node| self.sessions().within(node).is_empty()) {
            // Only a node that loses an interface goes: the application's has none.
            let _ = server.at(node, self.session_face(node)).await;
            let _ = server.remove::<SessionFace, _>(node).await;
            gone = Some(node);
            next = node_above(node);
        }
        // A session made meanwhile lost its object with the node above.
        let made = gone.map_or_else(Vec::new, |node| self.sessions().within(node));
        for path in made {
            let _ = server.at(path.as_str(), self.session_face(&path)).await;
        }
    }

    fn session_face(self: &Arc<Self>, path: &str) -> SessionFace {
        SessionFace {
            path: path.to_owned(),
            portal: Arc::clone(self),
        }
    }

    /// Closes a session of `app_id` that was never used, if it has as many as it may.
    async fn make_room(self: &Arc<Self>, conn: &Connection, app_id: &str) {
        let Some(session) = self.sessions().make_room(app_id) else {
            return;
        };
        tracing::debug!("an unused session of global shortcuts makes room for another");
        self.backend.closed(session.id);
        let told = async {
            let to = BusName::try_from(session.owner.as_str())?;
            let emitter = SignalEmitter::new(conn, session.path.as_str())?.set_destination(to);
            SessionFace::closed(&emitter).await
        };
        if let Err(e) = told.await {
            tracing::debug!(%e, "cannot signal the portal's frontend");
        }
        self.remove_object(conn, &session.path).await;
    }

    /// The session at `path` that `caller` made, or the call's refusal.
    fn owned(&self, path: &ObjectPath<'_>, caller: &str) -> fdo::Result<SessionId> {
        self.sessions()
            .owned(path.as_str(), caller)
            .map(|session| session.id)
            .ok_or_else(|| fdo::Error::InvalidArgs("no such session".into()))
    }

    /// The response of a call the compositor answers with `reply`.
    async fn answered(&self, reply: Reply<Vec<BoundShortcut>>) -> Option<(u32, Props)> {
        let shortcuts = match reply.wait(self.deadline).await {
            Ok(shortcuts) => shortcuts,
            Err(e) => {
                tracing::warn!(%e, "an application's global shortcuts are not bound");
                return None;
            }
        };
        let value = OwnedValue::try_from(Value::from(on_the_wire(&shortcuts))).ok()?;
        Some((DONE, HashMap::from([("shortcuts".to_owned(), value)])))
    }

    fn tell_refused(&self, e: &RefusedSession) {
        if *e == RefusedSession::TooMany {
            self.told_full.call_once(|| {
                tracing::warn!("too many sessions of global shortcuts: the next ones are refused");
            });
        }
        tracing::debug!(%e, "a session of global shortcuts is refused");
    }

    /// The shortcuts taken of those an application asks for.
    fn take(&self, asked: Vec<(String, Props)>) -> Vec<AskedShortcut> {
        let count = asked.len();
        let taken = intake::shortcuts(asked);
        if taken.len() < count {
            self.told_left_out.call_once(|| {
                tracing::warn!(
                    asked = count,
                    taken = taken.len(),
                    "an application's global shortcuts are not all taken (too many, or an id \
                     that is empty, too long, given twice or with control characters); no \
                     later ones are told"
                );
            });
        }
        taken
    }
}

/// The emitter of the face's signals to the frontend that made `session`, and to no other
/// client of the bus.
fn emitter_to<'a>(conn: &Connection, session: &'a Session) -> zbus::Result<SignalEmitter<'a>> {
    let to = BusName::try_from(session.owner.as_str())?;
    Ok(SignalEmitter::new(conn, Face::GlobalShortcuts.object_path())?.set_destination(to))
}

fn on_the_wire(shortcuts: &[BoundShortcut]) -> WireShortcuts {
    shortcuts
        .iter()
        .map(|shortcut| {
            let properties = HashMap::from([
                ("description", Value::from(shortcut.description.clone())),
                ("trigger_description", Value::from(shortcut.trigger.clone())),
            ]);
            (shortcut.id.clone(), properties)
        })
        .collect()
}

/// The face's object.
pub(crate) struct GlobalShortcutsFace {
    portal: Arc<Portal>,
}

impl GlobalShortcutsFace {
    /// The face of `portal`.
    pub(crate) fn new(portal: Arc<Portal>) -> Self {
        Self { portal }
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.GlobalShortcuts")]
impl GlobalShortcutsFace {
    /// A new session of the application `app_id`, whose object goes to `session_handle`.
    async fn create_session(
        &self,
        _handle: ObjectPath<'_>,
        session_handle: ObjectPath<'_>,
        app_id: String,
        _options: Props,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<(u32, Props)> {
        require_portal_frontend(conn, &header).await?;
        let caller = sender_of(&header)?;
        if !intake::is_app_id(&app_id) {
            tracing::debug!("a session of global shortcuts is refused: a bad application id");
            return Ok((FAILED, Props::new()));
        }
        let path = session_handle.as_str();
        self.portal.make_room(conn, &app_id).await;
        let made = self.portal.sessions().create(path, &caller, &app_id);
        if let Err(e) = made {
            self.portal.tell_refused(&e);
            return Ok((FAILED, Props::new()));
        }
        // The object of a session that closed here just now may be there yet, and serves.
        let object = self.portal.session_face(path);
        if let Err(e) = conn.object_server().at(path, object).await {
            tracing::warn!(%e, "cannot serve a session of global shortcuts");
            self.portal.sessions().close(path, &caller);
            return Ok((FAILED, Props::new()));
        }
        Ok((DONE, Props::new()))
    }

    /// Binds `shortcuts` to the session, in place of those it had: all of them, each with
    /// its keys (`trigger_description`, empty for one that has none).
    #[expect(
        clippy::too_many_arguments,
        reason = "the interface's arguments, and zbus's"
    )]
    async fn bind_shortcuts(
        &self,
        _handle: ObjectPath<'_>,
        session_handle: ObjectPath<'_>,
        shortcuts: Vec<(String, Props)>,
        _parent_window: String,
        _options: Props,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<(u32, Props)> {
        require_portal_frontend(conn, &header).await?;
        let caller = sender_of(&header)?;
        let session = self.portal.owned(&session_handle, &caller)?;
        self.portal.sessions().mark_used(session);
        let app_id = (self.portal.sessions().get(session))
            .map(|s| s.app_id.clone())
            .unwrap_or_default();
        let reply = self.portal.backend.bind(BindRequest {
            session,
            app_id,
            shortcuts: self.portal.take(shortcuts),
        });
        let answered = self.portal.answered(reply).await;
        if answered.is_none() {
            // It may bind them yet (the deadline passed), which the application is not told.
            self.portal.backend.closed(session);
        }
        Ok(answered.unwrap_or((FAILED, Props::new())))
    }

    /// The shortcuts the session bound; none before it bound any.
    async fn list_shortcuts(
        &self,
        _handle: ObjectPath<'_>,
        session_handle: ObjectPath<'_>,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<(u32, Props)> {
        require_portal_frontend(conn, &header).await?;
        let session = self.portal.owned(&session_handle, &sender_of(&header)?)?;
        let reply = self.portal.backend.shortcuts(session);
        let answered = self.portal.answered(reply).await;
        Ok(answered.unwrap_or((FAILED, Props::new())))
    }

    /// The application asks that the user be let choose the session's keys.
    async fn configure_shortcuts(
        &self,
        session_handle: ObjectPath<'_>,
        _parent_window: String,
        _options: Props,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        require_portal_frontend(conn, &header).await?;
        let session = self.portal.owned(&session_handle, &sender_of(&header)?)?;
        self.portal.backend.configure(session);
        Ok(())
    }

    /// The interface's version.
    #[zbus(property(emits_changed_signal = "const"), name = "version")]
    fn version(&self) -> u32 {
        VERSION
    }

    /// A shortcut's keys went down.
    #[zbus(signal)]
    async fn activated(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        shortcut_id: &str,
        timestamp: u64,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    /// A shortcut is held no longer.
    #[zbus(signal)]
    async fn deactivated(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        shortcut_id: &str,
        timestamp: u64,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    /// The session's shortcuts have other keys now.
    #[zbus(signal)]
    async fn shortcuts_changed(
        emitter: &SignalEmitter<'_>,
        session_handle: ObjectPath<'_>,
        shortcuts: WireShortcuts,
    ) -> zbus::Result<()>;
}

/// A session's object.
struct SessionFace {
    path: String,
    portal: Arc<Portal>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Session")]
impl SessionFace {
    /// Closes the session: its shortcuts are bound no longer.
    async fn close(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        let caller = sender_of(&header)?;
        let closed = self.portal.sessions().close(&self.path, &caller);
        let Some(session) = closed else {
            return Err(fdo::Error::AccessDenied(
                "the session is another caller's".into(),
            ));
        };
        self.portal.backend.closed(session.id);
        // Its object goes once this call returned.
        self.portal.later.closed(session.path);
        Ok(())
    }

    /// The session ended by itself: it made room ([`Portal::make_room`]).
    #[zbus(signal)]
    async fn closed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    /// The interface's version.
    #[zbus(property(emits_changed_signal = "const"), name = "version")]
    fn version(&self) -> u32 {
        SESSION_VERSION
    }
}
