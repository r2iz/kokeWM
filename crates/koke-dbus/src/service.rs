// SPDX-License-Identifier: GPL-3.0-or-later
//! The D-Bus thread (m3-plan 3 の 17): one thread of its own, running zbus on async-io with
//! zbus's executor ticked there (no tokio, no executor thread of zbus's; async-io's own
//! driver thread and the `blocking` pool zbus connects a unix socket through are the
//! runtime's helpers, not a second D-Bus thread). It connects to the addresses the app
//! gave: on the session bus it publishes the faces, tells the app when it is
//! [`Ready`](DbusEvent::Ready), relays the compositor's notices as signals and tells the app
//! of a name lost later ([`DbusEvent::NameLost`], with a WARN: its connection closed); on the
//! system bus it holds logind's delay inhibitor, tells the app of each sleep and follows the
//! lock of its session ([`logind`](crate::logind)). Each call it makes on a bus waits at most the config's call
//! deadline. It ends when the [`DbusService`] is dropped, which closes the connections and
//! so gives the names and the inhibitor back (see [`DbusService`]'s drop for what may
//! outlive it).

use std::cell::RefCell;
use std::future::{Future, pending, poll_fn};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use zbus::Connection;
use zbus::export::futures_core::Stream;
use zbus::fdo::{DBusProxy, NameLostStream, RequestNameFlags};
use zbus::object_server::SignalEmitter;
use zbus::proxy::CacheProperties;

use crate::bus_socket::CloseOnExecStream;
use crate::logind::session::{BusSession, watch_lock};
use crate::logind::{BusLogind, SleepEvent, watch_sleep};
use crate::mutter::{
    Captures, Casts, Clipboards, DisplayConfigFace, IdleHolds, InputCaptureFace, IntrospectFace,
    MutterBackend, MutterHandle, Notice, PowerManagementFace, RemoteDesktopFace, Remotes,
    SCREEN_SAVER_LEGACY_PATH, ScreenCastFace, ScreenSaverFace, ScreenshotFace, ServiceChannelFace,
};
use crate::publish::{FaceHost, publish};
use crate::shortcuts::{GlobalShortcuts, GlobalShortcutsFace, Portal};
use crate::{BusAddress, DbusConfig, DbusError, DbusEvent, Face, Faces, deadline};

/// How long connecting to a bus may take (a socket whose daemon does not answer).
const CONNECT_DEADLINE: Duration = Duration::from_secs(5);
/// How long closing a connection may take at the end.
const CLOSE_DEADLINE: Duration = Duration::from_secs(1);
/// How long a screenshot may take at least: the outputs' next frames, their readback, and
/// writing the PNG of every output (GDBus callers wait 25 s).
const SHOT_DEADLINE: Duration = Duration::from_secs(10);
/// The D-Bus thread's stack. zbus's futures are polled deep, with large frames in an
/// unoptimized build: with the thread's future on the heap, the faces' private-bus tests
/// still need between 1.5 and 2 MiB of the 2 MiB a thread gets by default, and an earlier
/// form of the name watch needed more (judgment-log 138).
const STACK_SIZE: usize = 8 << 20;

/// kokeWM's D-Bus faces and its watch of logind, served from a thread of their own while
/// this lives.
///
/// Dropping it ends the thread by dropping its work, without ticking the connections'
/// executors again: zbus's queued clean-up (the `RemoveMatch` of a dropped signal stream)
/// and a reply still on its way (an inhibitor fd logind sent) are not processed, and may keep
/// a connection, its names or that inhibitor until the process ends. kokeWM drops it only
/// when its session ends, before the process exits; restarting it within a process would
/// first have to drain the connections (ADR-024, CP-M3-1b addendum).
#[derive(Debug)]
pub struct DbusService {
    /// Closed when the service is dropped: the thread's signal to end.
    stop: Option<async_channel::Sender<()>>,
    /// Whether the session is locked, for logind's hint.
    locked_hints: async_channel::Sender<bool>,
    thread: Option<JoinHandle<()>>,
}

impl DbusService {
    /// Publishes `config`'s faces, answered by `mutter`, watches logind if `config` says so,
    /// and returns the service with the handle the compositor tells the faces of its
    /// changes through. `events` hears what becomes of the faces ([`DbusEvent`]) and `sleep`
    /// each sleep ([`SleepEvent`]), from the D-Bus thread (or from this call).
    ///
    /// Without a face to publish, or without a session bus address (a WARN then), nothing
    /// is published and `events` hears [`DbusEvent::Ready`] at once. A bus that cannot be
    /// reached is a WARN and Ready too. Without a system bus address, logind is not watched
    /// (a WARN). No thread starts when there is nothing to do.
    ///
    /// # Errors
    /// The thread could not be started.
    pub fn start(
        config: DbusConfig,
        mutter: Arc<dyn MutterBackend>,
        events: impl Fn(DbusEvent) + Send + 'static,
        sleep: impl Fn(SleepEvent) + Send + 'static,
    ) -> Result<(Self, MutterHandle), DbusError> {
        Self::launch(config, mutter, None, events, sleep)
    }

    /// As [`Self::start`], with `shortcuts` behind [`Face::GlobalShortcuts`], which is not
    /// published without them.
    ///
    /// # Errors
    /// As [`Self::start`]'s.
    pub fn start_with_shortcuts(
        config: DbusConfig,
        mutter: Arc<dyn MutterBackend>,
        shortcuts: GlobalShortcuts,
        events: impl Fn(DbusEvent) + Send + 'static,
        sleep: impl Fn(SleepEvent) + Send + 'static,
    ) -> Result<(Self, MutterHandle), DbusError> {
        Self::launch(config, mutter, Some(shortcuts), events, sleep)
    }

    fn launch(
        mut config: DbusConfig,
        mutter: Arc<dyn MutterBackend>,
        shortcuts: Option<GlobalShortcuts>,
        events: impl Fn(DbusEvent) + Send + 'static,
        sleep: impl Fn(SleepEvent) + Send + 'static,
    ) -> Result<(Self, MutterHandle), DbusError> {
        if shortcuts.is_none() {
            config.faces.remove(Face::GlobalShortcuts);
        }
        let (handle, notices) = MutterHandle::channel();
        let later_handle = handle.clone();
        let session = if config.faces.is_empty() {
            None
        } else {
            if config.session.is_none() {
                tracing::warn!(
                    "no session bus address is given: the D-Bus faces are not published"
                );
            }
            config.session.clone()
        };
        if session.is_none() {
            events(DbusEvent::Ready);
        }
        // Dropped where nobody will ask through them, which their handle tells.
        let shortcuts =
            shortcuts.filter(|_| session.is_some() && config.faces.contains(Face::GlobalShortcuts));
        let system = config.logind.clone().and_then(|system| {
            if system.is_none() {
                tracing::warn!(
                    "no system bus address is given: logind's delay inhibitor is not taken"
                );
            }
            system
        });
        let (locked_hints, hinted) = async_channel::unbounded();
        if session.is_none() && system.is_none() {
            let idle = Self {
                stop: None,
                locked_hints,
                thread: None,
            };
            return Ok((idle, handle));
        }
        let (stop, stopped) = async_channel::bounded(1);
        let thread = thread::Builder::new()
            .name("koke-dbus".into())
            .stack_size(STACK_SIZE)
            .spawn(move || {
                let _tells = TellsOfPanic(&events);
                let worker = Worker {
                    config,
                    mutter,
                    events: &events,
                    sleep: &sleep,
                    later: later_handle,
                    opened: RefCell::new(Vec::new()),
                };
                let faces = async {
                    if let Some(address) = session {
                        worker.faces(&address, notices, shortcuts).await;
                    }
                    pending::<()>().await;
                };
                let logind = async {
                    if let Some(address) = system {
                        worker.logind(&address, hinted).await;
                    }
                    pending::<()>().await;
                };
                // On the heap: the faces' future, zbus's futures within it, is large.
                async_io::block_on(Box::pin(deadline::first(
                    async {
                        let _ = stopped.recv().await;
                    },
                    deadline::first(faces, logind),
                )));
                worker.close_connections();
            })
            .map_err(DbusError::Thread)?;
        let service = Self {
            stop: Some(stop),
            locked_hints,
            thread: Some(thread),
        };
        Ok((service, handle))
    }

    /// Tells logind whether the app's session is locked (its `LockedHint`), where the
    /// session's lock is followed ([`DbusConfig::with_session_lock`]); nothing otherwise.
    pub fn set_locked_hint(&self, locked: bool) {
        // Where no session is followed, nobody reads it.
        let _ = self.locked_hints.try_send(locked);
    }
}

impl Drop for DbusService {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the D-Bus thread panicked");
        }
    }
}

/// Tells the app of the panic that unwinds the D-Bus thread. Its connections and the backend
/// may stay behind then, which would tell it nothing.
struct TellsOfPanic<'a>(&'a dyn Fn(DbusEvent));

impl Drop for TellsOfPanic<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            (self.0)(DbusEvent::Panicked);
        }
    }
}

/// What the D-Bus thread runs.
struct Worker<'a> {
    config: DbusConfig,
    mutter: Arc<dyn MutterBackend>,
    events: &'a (dyn Fn(DbusEvent) + Send),
    sleep: &'a (dyn Fn(SleepEvent) + Send),
    /// The faces' own notices (a session `Stop` closes after its call).
    later: MutterHandle,
    /// The connections made, closed when the thread ends: a task left on a connection's
    /// executor (a signal stream's unsubscription) would otherwise keep it, and its names
    /// and inhibitor, open.
    opened: RefCell<Vec<Connection>>,
}

impl Worker<'_> {
    /// Closes the connections made (each within [`CLOSE_DEADLINE`]).
    fn close_connections(&self) {
        for conn in self.opened.take() {
            let closed = async_io::block_on(deadline::within(CLOSE_DEADLINE, conn.close()));
            if !matches!(closed, Some(Ok(()))) {
                tracing::debug!("a D-Bus connection did not close cleanly");
            }
        }
    }

    /// Connects to the session bus, publishes, then relays `notices` until the thread is
    /// stopped. Returns at once (after Ready) if the bus cannot be reached.
    async fn faces(
        &self,
        address: &BusAddress,
        notices: async_channel::Receiver<Notice>,
        shortcuts: Option<GlobalShortcuts>,
    ) {
        let Some(conn) = connect(address, "session", self.config.call_deadline).await else {
            (self.events)(DbusEvent::Ready);
            return;
        };
        self.opened.borrow_mut().push(conn.clone());
        ticked(&conn, self.serve(&conn, notices, shortcuts)).await;
    }

    async fn serve(
        &self,
        conn: &Connection,
        notices: async_channel::Receiver<Notice>,
        shortcuts: Option<GlobalShortcuts>,
    ) {
        let serial = Arc::new(AtomicU32::new(1));
        let casts = Casts::new(
            Arc::clone(&self.mutter),
            self.config.answer_deadline,
            self.later.clone(),
        );
        let clipboards = Clipboards::new(Arc::clone(&self.mutter), self.config.answer_deadline);
        let remotes = Remotes::new(
            Arc::clone(&self.mutter),
            self.config.answer_deadline,
            self.later.clone(),
            Arc::clone(&casts),
            Arc::clone(&clipboards),
        );
        let captures = Captures::new(
            Arc::clone(&self.mutter),
            self.config.answer_deadline,
            self.later.clone(),
            Arc::clone(&clipboards),
        );
        // One holds of the idleness for the faces that give them (ScreenSaver, PowerManagement).
        let holds = Arc::new(IdleHolds::new(Arc::clone(&self.mutter), self.later.clone()));
        let shortcuts = shortcuts.map(|s| Portal::new(s, self.config.answer_deadline));
        let host = BusHost {
            conn,
            mutter: &self.mutter,
            deadline: self.config.answer_deadline,
            serial: &serial,
            casts: &casts,
            remotes: &remotes,
            captures: &captures,
            holds: &holds,
            shortcuts: shortcuts.as_ref().map(|(portal, _)| portal),
        };
        // Followed from before the names are taken: a loss right after Ready is told too.
        let losses = name_losses(conn).await;
        let published = publish(&host, &self.config.faces, self.events).await;
        let shortcuts = shortcuts.filter(|_| published.contains(Face::GlobalShortcuts));
        // On this thread's future, not a task of the connection's executor: a task would
        // hold the connection, which would then outlive the service (and keep the names).
        let owners = async {
            let sessions = [Face::ScreenCast, Face::RemoteDesktop, Face::InputCapture];
            if sessions.into_iter().any(|face| published.contains(face)) {
                watch_owners(conn, &remotes, &captures).await;
                remotes.owners_unknown(conn).await;
                captures.owners_unknown(conn).await;
            }
            pending::<()>().await;
        };
        let names = async {
            if let Some(losses) = losses {
                tell_names_lost(losses, &published, self.events).await;
            }
            pending::<()>().await;
        };
        let relay = async {
            while let Ok(notice) = notices.recv().await {
                match notice {
                    Notice::MonitorsChanged => {
                        if published.contains(Face::DisplayConfig) {
                            serial.fetch_add(1, Ordering::Relaxed);
                        }
                        signal(conn, &published, Face::DisplayConfig).await;
                    }
                    Notice::WindowsChanged => signal(conn, &published, Face::Introspect).await,
                    Notice::CastClosed(id) => remotes.cast_closed(conn, id).await,
                    Notice::CloseSession(n) => casts.close_session(conn, n).await,
                    Notice::IdleHeld(held) => tell_has_inhibit(conn, &published, held).await,
                    Notice::Remote(notice) => remotes.told(conn, notice).await,
                    Notice::CloseRemote(id) => remotes.close_session(conn, id).await,
                    Notice::Capture(notice) => captures.told(conn, notice).await,
                    Notice::CloseCapture(id) => captures.close_session(conn, id).await,
                    Notice::Clipboard(user, notice) => clipboards.told(conn, user, notice).await,
                }
            }
            pending::<()>().await;
        };
        let shortcuts = async {
            if let Some((portal, notices)) = &shortcuts {
                let frontend = async {
                    portal.watch_frontend(conn).await;
                    pending::<()>().await;
                };
                deadline::first(portal.relay(conn, notices.clone()), frontend).await;
            }
            pending::<()>().await;
        };
        let watches = deadline::first(owners, deadline::first(names, shortcuts));
        deadline::first(relay, watches).await;
    }

    /// Connects to the system bus, holds logind's delay inhibitor there and, if the config
    /// says so, follows the session's lock (`hints` is what logind is told of it), until the
    /// thread is stopped. Returns (with a WARN) if the bus cannot be reached. Either of the
    /// two goes on without the other.
    async fn logind(&self, address: &BusAddress, hints: async_channel::Receiver<bool>) {
        let Some(conn) = connect(address, "system", self.config.call_deadline).await else {
            return;
        };
        self.opened.borrow_mut().push(conn.clone());
        let sleeps = async {
            match BusLogind::follow(&conn).await {
                Ok(mut logind) => watch_sleep(&mut logind, self.sleep).await,
                Err(e) => tracing::warn!(%e, "cannot follow logind: sleeps are not delayed"),
            }
            pending::<()>().await;
        };
        let lock = async {
            if self.config.session_lock {
                match BusSession::follow(&conn).await {
                    Ok(mut session) => watch_lock(&mut session, hints, self.events).await,
                    Err(e) => tracing::warn!(
                        %e,
                        "logind does not give the session: its asks to lock are not heard"
                    ),
                }
            } else {
                drop(hints);
            }
            pending::<()>().await;
        };
        ticked(&conn, deadline::first(sleeps, lock)).await;
    }
}

/// The connection to the `kind` bus at `address`, whose calls fail once `call_deadline`
/// passes without their answer, or `None` (a WARN). It runs on a [`CloseOnExecStream`]: no
/// fd it receives reaches a process the compositor starts (J-6846).
async fn connect(address: &BusAddress, kind: &str, call_deadline: Duration) -> Option<Connection> {
    let opened = async {
        let stream = CloseOnExecStream::connect(address.socket_path()).await?;
        let conn = zbus::connection::Builder::socket(stream)
            .internal_executor(false)
            .method_timeout(call_deadline)
            .build()
            .await?;
        match address.guid() {
            Some(guid) if conn.server_guid().as_str() != guid => {
                Err(zbus::Error::Handshake(format!(
                    "the bus's GUID is {}, not the address's {guid}",
                    conn.server_guid()
                )))
            }
            _ => Ok(conn),
        }
    };
    match deadline::within(CONNECT_DEADLINE, opened).await {
        Some(Ok(conn)) => Some(conn),
        Some(Err(e)) => {
            tracing::warn!(%e, kind, "cannot connect to the bus: what is on it is not done");
            None
        }
        None => {
            tracing::warn!(
                timeout = ?CONNECT_DEADLINE,
                kind,
                "the bus did not answer: what is on it is not done"
            );
            None
        }
    }
}

/// Runs `work` with `conn`'s executor ticked on this thread meanwhile.
async fn ticked(conn: &Connection, work: impl Future<Output = ()>) {
    let ticks = async {
        loop {
            conn.executor().tick().await;
        }
    };
    deadline::first(ticks, work).await;
}

/// Closes the remote desktop, screen cast and input capture sessions of each unique name that leaves the
/// bus (Mutter closes a session whose owner is gone), until the connection ends or if the
/// names cannot be followed at all.
async fn watch_owners(conn: &Connection, remotes: &Remotes, captures: &Captures) {
    let changes = async {
        // No property cache: its task would hold the connection.
        let proxy = DBusProxy::builder(conn)
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        proxy.receive_name_owner_changed().await
    };
    let mut changes = match changes.await {
        Ok(changes) => changes,
        Err(e) => {
            tracing::warn!(%e, "cannot follow the bus's names: no remote desktop or input capture is given");
            return;
        }
    };
    while let Some(change) = poll_fn(|cx| Pin::new(&mut changes).poll_next(cx)).await {
        let Ok(args) = change.args() else {
            continue;
        };
        if args.new_owner().is_none() && args.name().starts_with(':') {
            remotes.owner_gone(conn, args.name()).await;
            captures.owner_gone(conn, args.name()).await;
        }
    }
}

/// The bus's `NameLost` signals to the connection, which end when the connection closes, or
/// `None` (a WARN: a name lost later is not told).
async fn name_losses(conn: &Connection) -> Option<NameLostStream> {
    let losses = async {
        // No property cache: its task would hold the connection.
        let proxy = DBusProxy::builder(conn)
            .cache_properties(CacheProperties::No)
            .build()
            .await?;
        proxy.receive_name_lost().await
    };
    match losses.await {
        Ok(losses) => Some(losses),
        Err(e) => {
            tracing::warn!(%e, "cannot follow the D-Bus faces' names: a name lost later is not told");
            None
        }
    }
}

/// Tells `events` of each face of `published` whose name the connection loses (`losses`),
/// each with a WARN, until the connection ends. A name is taken without queueing and without
/// letting another replace it, so the bus takes none away from a live connection
/// (judgment-log 138): in practice every name goes at once, when the connection closes.
async fn tell_names_lost(
    mut losses: NameLostStream,
    published: &Faces,
    events: &dyn Fn(DbusEvent),
) {
    let mut held = published.clone();
    while let Some(signal) = poll_fn(|cx| Pin::new(&mut losses).poll_next(cx)).await {
        let Ok(args) = signal.args() else {
            continue;
        };
        let lost_face = held
            .iter()
            .find(|face| face.bus_name() == args.name().as_str());
        if let Some(face) = lost_face {
            held.remove(face);
            tracing::warn!(
                name = face.bus_name(),
                "the bus took a D-Bus face's name away: the face no longer answers"
            );
            events(DbusEvent::NameLost(face.bus_name()));
        }
    }
    if held.is_empty() {
        return;
    }
    let names = held
        .iter()
        .map(Face::bus_name)
        .collect::<Vec<_>>()
        .join(" ");
    tracing::warn!(
        names = names.as_str(),
        "the connection to the session bus closed: the D-Bus faces no longer answer"
    );
    for face in held.iter() {
        events(DbusEvent::NameLost(face.bus_name()));
    }
}

/// Signals PowerManagement's `HasInhibitChanged(held)`, if that face is published.
async fn tell_has_inhibit(conn: &Connection, published: &Faces, held: bool) {
    if !published.contains(Face::PowerManagement) {
        return;
    }
    let sent = match SignalEmitter::new(conn, Face::PowerManagement.object_path()) {
        Ok(emitter) => PowerManagementFace::has_inhibit_changed(&emitter, held).await,
        Err(e) => Err(e),
    };
    if let Err(e) = sent {
        tracing::debug!(%e, "cannot signal that the idleness is held back or let go");
    }
}

/// Emits `face`'s change signal, if it is published.
async fn signal(conn: &Connection, published: &Faces, face: Face) {
    if !published.contains(face) {
        return;
    }
    let sent = match SignalEmitter::new(conn, face.object_path()) {
        Ok(emitter) => match face {
            Face::DisplayConfig => DisplayConfigFace::monitors_changed(&emitter).await,
            Face::Introspect => IntrospectFace::windows_changed(&emitter).await,
            Face::ScreenCast
            | Face::ServiceChannel
            | Face::Screenshot
            | Face::ScreenSaver
            | Face::PowerManagement
            | Face::RemoteDesktop
            | Face::InputCapture
            | Face::GlobalShortcuts => Ok(()),
        },
        Err(e) => Err(e),
    };
    if let Err(e) = sent {
        tracing::debug!(%e, ?face, "cannot signal the change");
    }
}

/// The faces' objects and names on a bus connection.
struct BusHost<'a> {
    conn: &'a Connection,
    mutter: &'a Arc<dyn MutterBackend>,
    deadline: Duration,
    serial: &'a Arc<AtomicU32>,
    casts: &'a Arc<Casts>,
    remotes: &'a Arc<Remotes>,
    captures: &'a Arc<Captures>,
    holds: &'a Arc<IdleHolds>,
    shortcuts: Option<&'a Arc<Portal>>,
}

impl FaceHost for BusHost<'_> {
    type Error = zbus::Error;

    async fn serve(&self, face: Face) -> zbus::Result<()> {
        let server = self.conn.object_server();
        let backend = Arc::clone(self.mutter);
        let path = face.object_path();
        match face {
            Face::ScreenCast => {
                let face = ScreenCastFace::new(Arc::clone(self.casts), Arc::clone(self.remotes));
                server.at(path, face).await?;
            }
            Face::DisplayConfig => {
                let object =
                    DisplayConfigFace::new(backend, self.deadline, Arc::clone(self.serial));
                server.at(path, object).await?;
            }
            Face::Introspect => {
                server
                    .at(path, IntrospectFace::new(backend, self.deadline))
                    .await?;
            }
            Face::ServiceChannel => {
                server
                    .at(path, ServiceChannelFace::new(backend, self.deadline))
                    .await?;
            }
            Face::Screenshot => {
                let deadline = SHOT_DEADLINE.max(self.deadline);
                server
                    .at(path, ScreenshotFace::new(backend, deadline))
                    .await?;
            }
            Face::ScreenSaver => {
                for path in [path, SCREEN_SAVER_LEGACY_PATH] {
                    let face = ScreenSaverFace::new(Arc::clone(self.holds));
                    server.at(path, face).await?;
                }
            }
            Face::PowerManagement => {
                server
                    .at(path, PowerManagementFace::new(Arc::clone(self.holds)))
                    .await?;
            }
            Face::RemoteDesktop => {
                server
                    .at(path, RemoteDesktopFace::new(Arc::clone(self.remotes)))
                    .await?;
            }
            Face::InputCapture => {
                server
                    .at(path, InputCaptureFace::new(Arc::clone(self.captures)))
                    .await?;
            }
            Face::GlobalShortcuts => {
                if let Some(portal) = self.shortcuts {
                    server
                        .at(path, GlobalShortcutsFace::new(Arc::clone(portal)))
                        .await?;
                }
            }
        }
        Ok(())
    }

    async fn request_name(&self, face: Face) -> zbus::Result<bool> {
        match self
            .conn
            .request_name_with_flags(face.bus_name(), RequestNameFlags::DoNotQueue.into())
            .await
        {
            Ok(_) => Ok(true),
            Err(zbus::Error::NameTaken) => Ok(false),
            Err(e) => Err(e),
        }
    }

    async fn withdraw(&self, face: Face) {
        let server = self.conn.object_server();
        let path = face.object_path();
        let removed = match face {
            Face::ScreenCast => server.remove::<ScreenCastFace, _>(path).await,
            Face::DisplayConfig => server.remove::<DisplayConfigFace, _>(path).await,
            Face::Introspect => server.remove::<IntrospectFace, _>(path).await,
            Face::ServiceChannel => server.remove::<ServiceChannelFace, _>(path).await,
            Face::Screenshot => server.remove::<ScreenshotFace, _>(path).await,
            Face::ScreenSaver => {
                let legacy = server
                    .remove::<ScreenSaverFace, _>(SCREEN_SAVER_LEGACY_PATH)
                    .await;
                server.remove::<ScreenSaverFace, _>(path).await.and(legacy)
            }
            Face::PowerManagement => server.remove::<PowerManagementFace, _>(path).await,
            Face::RemoteDesktop => server.remove::<RemoteDesktopFace, _>(path).await,
            Face::InputCapture => server.remove::<InputCaptureFace, _>(path).await,
            Face::GlobalShortcuts => server.remove::<GlobalShortcutsFace, _>(path).await,
        };
        if let Err(e) = removed {
            tracing::debug!(%e, ?face, "cannot withdraw the face's object");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::mutter::{DisplayState, FakeAnswers, FakeMutterBackend};

    fn backend() -> Arc<dyn MutterBackend> {
        Arc::new(FakeMutterBackend::new(
            DisplayState::default(),
            FakeAnswers::Answer,
        ))
    }

    fn start(config: DbusConfig) -> (DbusService, Vec<DbusEvent>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&events);
        let (service, _handle) = DbusService::start(
            config,
            backend(),
            move |e| heard.lock().unwrap().push(e),
            |_| {},
        )
        .expect("a service");
        let events = events.lock().unwrap().clone();
        (service, events)
    }

    /// m3-plan 3 の 47: without an address nothing is published (no thread, no bus looked
    /// for), and the app is not kept waiting.
    #[test]
    fn without_an_address_nothing_is_published_and_it_is_ready_at_once() {
        let (service, events) = start(DbusConfig::new(None, Faces::all()));
        assert!(service.thread.is_none());
        assert_eq!(events, [DbusEvent::Ready]);
    }

    /// Watching logind without a system bus address is a WARN: no thread either.
    #[test]
    fn without_any_address_no_thread_starts() {
        let config = DbusConfig::new(None, Faces::all()).with_logind(None);
        let (service, events) = start(config);
        assert!(service.thread.is_none());
        assert_eq!(events, [DbusEvent::Ready]);
    }

    /// The faces are ready at once when there is none, while the thread watches logind.
    #[test]
    fn watching_logind_alone_is_ready_at_once() {
        let system = BusAddress::parse("unix:path=/nonexistent/koke-dbus-test/system").unwrap();
        let (service, events) =
            start(DbusConfig::new(None, Faces::none()).with_logind(Some(system)));
        assert!(service.thread.is_some());
        assert_eq!(events, [DbusEvent::Ready]);
    }

    #[test]
    fn without_a_face_nothing_is_published_and_it_is_ready_at_once() {
        let address = BusAddress::parse("unix:path=/nonexistent/bus").unwrap();
        let (service, events) = start(DbusConfig::new(Some(address), Faces::none()));
        assert!(service.thread.is_none());
        assert_eq!(events, [DbusEvent::Ready]);
    }

    /// A bus that is not there is a WARN and Ready: the app starts what waited for it.
    #[test]
    fn an_unreachable_bus_publishes_nothing_and_is_ready() {
        let address = BusAddress::parse("unix:path=/nonexistent/koke-dbus-test/bus").unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&events);
        let (tx, rx) = std::sync::mpsc::channel();
        let (service, _handle) = DbusService::start(
            DbusConfig::new(Some(address), Faces::all()),
            backend(),
            move |e| {
                heard.lock().unwrap().push(e);
                let _ = tx.send(());
            },
            |_| {},
        )
        .expect("a service");
        rx.recv_timeout(Duration::from_secs(10)).expect("an event");
        drop(service);
        assert_eq!(*events.lock().unwrap(), [DbusEvent::Ready]);
    }

    /// The app hears of the thread's panic (here its own, in what it does on Ready).
    #[test]
    fn a_panic_of_the_thread_is_told() {
        let address = BusAddress::parse("unix:path=/nonexistent/koke-dbus-test/bus").unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        let (_service, _handle) = DbusService::start(
            DbusConfig::new(Some(address), Faces::all()),
            backend(),
            move |e| {
                let _ = tell.send(e);
                assert_ne!(e, DbusEvent::Ready, "a panic for the test");
            },
            |_| {},
        )
        .expect("a service");
        let next = || told.recv_timeout(Duration::from_secs(10));
        assert_eq!(next(), Ok(DbusEvent::Ready));
        assert_eq!(next(), Ok(DbusEvent::Panicked));
    }
}
