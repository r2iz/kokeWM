// SPDX-License-Identifier: GPL-3.0-or-later
//! `org.gnome.Mutter.ScreenCast` (m3-plan P5, 4.4, 3 の 46; ADR-024 decision 13): the
//! screen casts xdg-desktop-portal-gnome asks for, answered to the portal backend only.
//!
//! The order is Mutter's, as X5 recorded it (docs/research/evidence/m3-x5/README.md 1):
//! `CreateSession({})` gives a session object; `RecordMonitor(connector, {cursor-mode})`
//! or `RecordWindow({window-id, cursor-mode})` gives a stream object whose `Parameters`
//! say where the source is (a window's: the logical size its share shows when it is
//! recorded, [`WindowEntry::share_width`](super::WindowEntry::share_width); the stream's
//! buffers are negotiated later and may change, the parameters do not), and
//! `RecordVirtual({cursor-mode})` one that has none (ADR-051: nothing is there yet, and its
//! consumer chooses the size); `Start()` asks the
//! compositor for each cast (a PipeWire node) and each stream then signals
//! `PipeWireStreamAdded(node)`; `Stop()`, a cast the compositor ended
//! ([`MutterHandle::cast_closed`](super::MutterHandle::cast_closed)) or the session's owner
//! leaving the bus closes the session: its casts stop, it signals `Closed()` and its objects
//! go.
//!
//! A session made with the `SessionId` of a remote desktop session (`remote-desktop-session-id`,
//! ADR-042) goes with that one: it starts and closes with it, and its own `Start` and `Stop`
//! are refused.
//!
//! The session answers the unique name that made it, which had to be the portal backend
//! (`caller`). Version 4 of the API: `RecordArea` is not offered (m3-plan 11 章), which
//! xdg-desktop-portal-gnome does not call.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Str, Value};
use zbus::{Connection, fdo};

use super::cast_table::{CastTable, TableError};
use super::remote_desktop::Remotes;
use super::{
    CastId, CastRequest, CastSource, CursorMode, DisplayState, Monitor, MutterBackend,
    MutterHandle, Transform, call_error,
};
use crate::caller::require_portal_backend;

/// A call's options, or an object's parameters.
pub(super) type Props = HashMap<String, OwnedValue>;

/// The API version GNOME's 50 reports (X5's record), whose methods xdg-desktop-portal-gnome
/// 50 calls.
const VERSION: i32 = 4;
/// Mutter's paths of the sessions and the streams (`u<number>`).
const SESSION_PATH: &str = "/org/gnome/Mutter/ScreenCast/Session/u";
const STREAM_PATH: &str = "/org/gnome/Mutter/ScreenCast/Stream/u";

/// What the face's objects share: the sessions, the compositor and how long it is waited
/// for.
pub(crate) struct Casts {
    table: Mutex<CastTable>,
    backend: Arc<dyn MutterBackend>,
    deadline: Duration,
    /// Where `Stop` asks for its session to close once its call returned: the D-Bus
    /// thread's own loop (no task holds the connection).
    later: MutterHandle,
}

impl Casts {
    /// The casts of `backend`, waiting `deadline` for each of its answers; the sessions
    /// `Stop` closes are closed by whoever reads `later`'s notices.
    pub(crate) fn new(
        backend: Arc<dyn MutterBackend>,
        deadline: Duration,
        later: MutterHandle,
    ) -> Arc<Self> {
        Arc::new(Self {
            table: Mutex::new(CastTable::default()),
            backend,
            deadline,
            later,
        })
    }

    /// Closes the session `n` (`Stop` asked), if it is there.
    pub(crate) async fn close_session(&self, conn: &Connection, n: u64) {
        self.close(conn, n, None).await;
    }

    fn table(&self) -> std::sync::MutexGuard<'_, CastTable> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The compositor ended `cast`: its session closes.
    pub(crate) async fn cast_closed(&self, conn: &Connection, cast: CastId) {
        let session = self.table().session_of(cast);
        if let Some(n) = session {
            self.close(conn, n, Some(cast)).await;
        }
    }

    /// `owner` left the bus: its sessions close.
    pub(crate) async fn owner_gone(&self, conn: &Connection, owner: &str) {
        let sessions = self.table().owned_by(owner);
        for n in sessions {
            self.close(conn, n, None).await;
        }
    }

    /// Closes every session.
    pub(super) async fn close_all(&self, conn: &Connection) {
        let sessions = self.table().all();
        for n in sessions {
            self.close(conn, n, None).await;
        }
    }

    /// The number of the session `cast` belongs to.
    pub(super) fn session_of(&self, cast: CastId) -> Option<u64> {
        self.table().session_of(cast)
    }

    /// The cast of the stream at `path` in the session `n`.
    pub(super) fn cast_at(&self, n: u64, path: &str) -> Option<CastId> {
        let stream = path.strip_prefix(STREAM_PATH)?.parse().ok()?;
        self.table().cast_of(n, stream)
    }

    /// Records `source` in the session `n` of `caller`: the stream's number.
    pub(super) fn record_stream(
        &self,
        n: u64,
        caller: Option<&str>,
        source: CastSource,
        cursor: CursorMode,
    ) -> fdo::Result<u64> {
        self.table()
            .record(n, caller, source, cursor)
            .map_err(refused)
    }

    /// The streams of the session `n` to start ([`Self::start_streams`]) with the remote
    /// desktop session it goes with.
    pub(super) fn start_with_remote(&self, n: u64) -> fdo::Result<Vec<(u64, CastRequest)>> {
        self.table().start_with_remote(n).map_err(refused)
    }

    /// Has the compositor make the cast of each of the `streams` (their numbers and
    /// requests) of the session `n`: each signals its node. If one cannot be made, the
    /// session closes.
    pub(super) async fn start_streams(
        &self,
        conn: &Connection,
        n: u64,
        streams: Vec<(u64, CastRequest)>,
    ) -> fdo::Result<()> {
        for (stream, request) in streams {
            let id = request.id;
            let started = self.backend.start_cast(request).wait(self.deadline).await;
            let started = match started {
                Ok(started) => started,
                Err(e) => {
                    tracing::warn!(%e, "a screen cast could not start; its session closes");
                    // The compositor may still start it (the deadline passed): nothing else
                    // would stop it once its session is gone. A refused cast is not there.
                    self.backend.stop_cast(id);
                    self.close(conn, n, None).await;
                    return Err(call_error(e));
                }
            };
            if !self.table().cast_started(id) {
                // The session closed meanwhile (its owner left).
                self.backend.stop_cast(id);
                return Err(fdo::Error::Failed("the session closed".into()));
            }
            let path = format!("{STREAM_PATH}{stream}");
            if let Ok(emitter) = SignalEmitter::new(conn, path.as_str()) {
                StreamFace::pipe_wire_stream_added(&emitter, started.node)
                    .await
                    .map_err(|e| fdo::Error::Failed(e.to_string()))?;
            }
        }
        Ok(())
    }

    /// Closes the session `n`: the compositor stops its casts (but `ended`, which it ended
    /// itself), it signals `Closed`, and its objects go.
    pub(super) async fn close(&self, conn: &Connection, n: u64, ended: Option<CastId>) {
        let Some(closed) = self.table().close(n) else {
            return;
        };
        for cast in closed.casts.iter().filter(|c| Some(**c) != ended) {
            self.backend.stop_cast(*cast);
        }
        let path = format!("{SESSION_PATH}{n}");
        if let Ok(emitter) = SignalEmitter::new(conn, path.as_str())
            && let Err(e) = SessionFace::closed(&emitter).await
        {
            tracing::debug!(%e, "cannot signal the session's end");
        }
        let server = conn.object_server();
        for stream in closed.streams {
            let _ = server
                .remove::<StreamFace, _>(format!("{STREAM_PATH}{stream}"))
                .await;
        }
        let _ = server.remove::<SessionFace, _>(path).await;
        tracing::debug!(session = n, "a screen cast session closed");
    }
}

/// The `ScreenCast` face's object.
pub(crate) struct ScreenCastFace {
    casts: Arc<Casts>,
    remotes: Arc<Remotes>,
}

impl ScreenCastFace {
    /// The face of `casts`, whose sessions may go with one of `remotes`.
    pub(crate) fn new(casts: Arc<Casts>, remotes: Arc<Remotes>) -> Self {
        Self { casts, remotes }
    }

    /// A new session of `owner`, which goes with the remote desktop session `properties`
    /// name, if they name one: its number.
    pub(super) fn create(&self, owner: &str, properties: &Props) -> fdo::Result<u64> {
        let remote = properties.get("remote-desktop-session-id");
        let remote = remote.map(<&str>::try_from).transpose().map_err(|_| {
            fdo::Error::InvalidArgs("remote-desktop-session-id is no string".into())
        })?;
        let n = self.casts.table().create(owner).map_err(refused)?;
        if let Some(remote) = remote {
            if let Err(e) = self.remotes.link(remote, Some(owner), n) {
                self.casts.table().close(n);
                return Err(e);
            }
            self.casts.table().set_remote(n);
        }
        Ok(n)
    }
}

#[zbus::interface(name = "org.gnome.Mutter.ScreenCast")]
impl ScreenCastFace {
    /// A new session of the caller; the portal backend's only.
    async fn create_session(
        &self,
        properties: Props,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<OwnedObjectPath> {
        require_portal_backend(conn, &header).await?;
        let owner = header
            .sender()
            .map(|s| s.as_str().to_owned())
            .ok_or_else(|| fdo::Error::AccessDenied("a caller without a name".into()))?;
        let n = self.create(&owner, &properties)?;
        let path = owned_path(SESSION_PATH, n)?;
        let session = SessionFace {
            n,
            casts: Arc::clone(&self.casts),
        };
        conn.object_server()
            .at(&path, session)
            .await
            .map_err(|e| fdo::Error::Failed(e.to_string()))?;
        tracing::debug!(session = n, "a screen cast session was made");
        Ok(path)
    }

    /// The API's version.
    #[zbus(property, name = "Version")]
    fn version(&self) -> i32 {
        VERSION
    }
}

/// A session's object.
pub(crate) struct SessionFace {
    n: u64,
    casts: Arc<Casts>,
}

#[zbus::interface(name = "org.gnome.Mutter.ScreenCast.Session")]
impl SessionFace {
    /// Records the monitor on `connector`: a new stream of the session.
    async fn record_monitor(
        &self,
        connector: String,
        properties: Props,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<OwnedObjectPath> {
        let caller = sender(&header);
        self.casts
            .table()
            .check(self.n, caller.as_deref())
            .map_err(refused)?;
        let cursor = cursor_mode(&properties)?;
        let state = self
            .casts
            .backend
            .display_state()
            .wait(self.casts.deadline)
            .await
            .map_err(call_error)?;
        let monitor = state.monitors.iter().find(|m| m.id.connector == connector);
        let area = monitor.and_then(|m| Some((m.instance, monitor_area(&state, m)?)));
        let Some((instance, (x, y, w, h))) = area else {
            return Err(fdo::Error::InvalidArgs(format!(
                "no monitor on {connector}"
            )));
        };
        let parameters: Props = [
            ("position", pair(x, y)?),
            ("size", pair(w, h)?),
            (
                "output-name",
                OwnedValue::from(Str::from(connector.clone())),
            ),
            // The name of the monitor's region on an EI socket.
            ("mapping-id", OwnedValue::from(Str::from(connector.clone()))),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        let source = CastSource::Monitor {
            connector,
            instance,
        };
        self.record(conn, caller.as_deref(), source, cursor, parameters)
            .await
    }

    /// Records the window `window-id` (an id `Introspect.GetWindows` gave): a new stream of
    /// the session, whose `Parameters` tell the logical size the window's share shows now
    /// (`WindowEntry::share_width` and `share_height`, not the size `GetWindows` tells).
    async fn record_window(
        &self,
        properties: Props,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<OwnedObjectPath> {
        let caller = sender(&header);
        self.casts
            .table()
            .check(self.n, caller.as_deref())
            .map_err(refused)?;
        let cursor = cursor_mode(&properties)?;
        let id = properties
            .get("window-id")
            .and_then(|v| u64::try_from(v).ok())
            .ok_or_else(|| fdo::Error::InvalidArgs("no window-id".into()))?;
        let windows = self
            .casts
            .backend
            .windows()
            .wait(self.casts.deadline)
            .await
            .map_err(call_error)?;
        let Some(window) = windows.iter().find(|w| w.id == id) else {
            return Err(fdo::Error::InvalidArgs(format!("no window {id}")));
        };
        let size = (
            i32::try_from(window.share_width).unwrap_or(i32::MAX),
            i32::try_from(window.share_height).unwrap_or(i32::MAX),
        );
        let parameters: Props = [("size".to_owned(), pair(size.0, size.1)?)].into();
        let source = CastSource::Window { id };
        self.record(conn, caller.as_deref(), source, cursor, parameters)
            .await
    }

    /// Records a monitor made for the stream (it comes with the stream's consumer): a new
    /// stream of the session.
    async fn record_virtual(
        &self,
        properties: Props,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<OwnedObjectPath> {
        let caller = sender(&header);
        self.casts
            .table()
            .check(self.n, caller.as_deref())
            .map_err(refused)?;
        let cursor = cursor_mode(&properties)?;
        self.casts
            .backend
            .record_virtual()
            .wait(self.casts.deadline)
            .await
            .map_err(call_error)?;
        let (source, parameters) = (CastSource::Virtual, Props::new());
        self.record(conn, caller.as_deref(), source, cursor, parameters)
            .await
    }

    /// Starts the session: the compositor makes each cast, and each stream signals its
    /// node. If one cannot be made, the session closes.
    async fn start(
        &self,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        let caller = sender(&header);
        let streams = self
            .casts
            .table()
            .start(self.n, caller.as_deref())
            .map_err(refused)?;
        self.casts.start_streams(conn, self.n, streams).await
    }

    /// Stops the session: it closes.
    async fn stop(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        let caller = sender(&header);
        self.casts
            .table()
            .check_alone(self.n, caller.as_deref())
            .map_err(refused)?;
        // Its object goes once this call returned.
        self.casts.later.close_session(self.n);
        Ok(())
    }

    /// The session ended.
    #[zbus(signal)]
    pub(crate) async fn closed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

impl SessionFace {
    /// Adds a stream of `source` to the session, with its `parameters`.
    async fn record(
        &self,
        conn: &Connection,
        caller: Option<&str>,
        source: CastSource,
        cursor: CursorMode,
        parameters: Props,
    ) -> fdo::Result<OwnedObjectPath> {
        let stream = self.casts.record_stream(self.n, caller, source, cursor)?;
        let path = owned_path(STREAM_PATH, stream)?;
        conn.object_server()
            .at(&path, StreamFace { parameters })
            .await
            .map_err(|e| fdo::Error::Failed(e.to_string()))?;
        Ok(path)
    }
}

/// A stream's object.
pub(crate) struct StreamFace {
    parameters: Props,
}

#[zbus::interface(name = "org.gnome.Mutter.ScreenCast.Stream")]
impl StreamFace {
    /// Where the source is: a monitor's `position`, `size` (logical pixels), `output-name`
    /// and `mapping-id`; a window's `size`; nothing of a virtual monitor.
    #[zbus(property)]
    fn parameters(&self) -> Props {
        self.parameters
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.try_clone().ok()?)))
            .collect()
    }

    /// The stream's PipeWire node is there.
    #[zbus(signal, name = "PipeWireStreamAdded")]
    pub(crate) async fn pipe_wire_stream_added(
        emitter: &SignalEmitter<'_>,
        node_id: u32,
    ) -> zbus::Result<()>;
}

/// `(ii)`.
fn pair(a: i32, b: i32) -> fdo::Result<OwnedValue> {
    OwnedValue::try_from(Value::from((a, b))).map_err(|e| fdo::Error::Failed(e.to_string()))
}

fn sender(header: &Header<'_>) -> Option<String> {
    header.sender().map(|s| s.as_str().to_owned())
}

pub(super) fn owned_path(prefix: &str, n: u64) -> fdo::Result<OwnedObjectPath> {
    ObjectPath::try_from(format!("{prefix}{n}"))
        .map(OwnedObjectPath::from)
        .map_err(|e| fdo::Error::Failed(e.to_string()))
}

fn refused(e: TableError) -> fdo::Error {
    match e {
        TableError::NotOwner => fdo::Error::AccessDenied(e.to_string()),
        TableError::NoSession => fdo::Error::UnknownObject(e.to_string()),
        TableError::TooManySessions | TableError::TooManyStreams => {
            fdo::Error::LimitsExceeded(e.to_string())
        }
        TableError::Started | TableError::Empty | TableError::Remote => {
            fdo::Error::Failed(e.to_string())
        }
    }
}

/// The cursor's mode `properties` ask for (`cursor-mode`: 0 hidden, the default; 1
/// embedded; 2 metadata).
fn cursor_mode(properties: &Props) -> fdo::Result<CursorMode> {
    let Some(value) = properties.get("cursor-mode") else {
        return Ok(CursorMode::Hidden);
    };
    match u32::try_from(value) {
        Ok(0) => Ok(CursorMode::Hidden),
        Ok(1) => Ok(CursorMode::Embedded),
        Ok(2) => Ok(CursorMode::Metadata),
        _ => Err(fdo::Error::InvalidArgs("an unknown cursor-mode".into())),
    }
}

/// Where `monitor` is in the desktop: its logical monitor's position and its size in logical
/// pixels (its current mode in its scale, turned by its transform).
fn monitor_area(state: &DisplayState, monitor: &Monitor) -> Option<(i32, i32, i32, i32)> {
    let logical = state
        .logical_monitors
        .iter()
        .find(|l| l.monitors.contains(&monitor.id))?;
    let mode = monitor.modes.iter().find(|m| m.current)?;
    let (w, h) = match logical.transform {
        Transform::Rotate90
        | Transform::Rotate270
        | Transform::Flipped90
        | Transform::Flipped270 => (mode.height, mode.width),
        _ => (mode.width, mode.height),
    };
    let scaled = |n: i32| (f64::from(n) / logical.scale).round() as i32;
    Some((logical.x, logical.y, scaled(w), scaled(h)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mutter::{LogicalMonitor, Monitor, MonitorId, MonitorMode};

    fn props(cursor: Option<u32>) -> Props {
        cursor
            .map(|c| ("cursor-mode".to_owned(), OwnedValue::from(c)))
            .into_iter()
            .collect()
    }

    /// Mutter's numbers (the portal's hidden, embedded and metadata are 1, 2 and 4; the
    /// backend maps them): hidden without one.
    #[test]
    fn the_cursor_mode_is_mutters_numbering() {
        assert_eq!(cursor_mode(&props(None)), Ok(CursorMode::Hidden));
        assert_eq!(cursor_mode(&props(Some(0))), Ok(CursorMode::Hidden));
        assert_eq!(cursor_mode(&props(Some(1))), Ok(CursorMode::Embedded));
        assert_eq!(cursor_mode(&props(Some(2))), Ok(CursorMode::Metadata));
        assert!(cursor_mode(&props(Some(3))).is_err());
    }

    /// A monitor's stream is where its logical monitor is, of its logical size: a 3840x2160
    /// monitor at scale 1.5 turned 90 degrees is 1440x2560 logical pixels.
    #[test]
    fn a_monitor_stream_is_its_logical_monitors_area() {
        let id = MonitorId {
            connector: "DP-2".into(),
            vendor: "GSM".into(),
            product: "27GN950".into(),
            serial: String::new(),
        };
        let state = DisplayState {
            monitors: vec![Monitor {
                id: id.clone(),
                instance: 1,
                display_name: "GSM 27GN950".into(),
                builtin: false,
                modes: vec![MonitorMode {
                    width: 3840,
                    height: 2160,
                    refresh_mhz: 60_000,
                    preferred_scale: 1.5,
                    supported_scales: vec![1.5],
                    current: true,
                    preferred: true,
                }],
            }],
            logical_monitors: vec![LogicalMonitor {
                x: 1280,
                y: 0,
                scale: 1.5,
                transform: Transform::Rotate90,
                primary: false,
                monitors: vec![id],
            }],
        };
        let shown = &state.monitors[0];
        assert_eq!(monitor_area(&state, shown), Some((1280, 0, 1440, 2560)));
        let mut elsewhere = shown.clone();
        elsewhere.id.connector = "DP-3".into();
        assert_eq!(monitor_area(&state, &elsewhere), None);
    }
}
