// SPDX-License-Identifier: GPL-3.0-or-later
//! `org.gnome.Mutter.RemoteDesktop` (ADR-042): the sessions through which
//! xdg-desktop-portal-gnome gives a program the keyboard and the pointer, answered to the
//! portal backend only.
//!
//! The order is the backend's own: `CreateSession()` gives a session object as soon as a
//! program asks the portal for one; a ScreenCast session made with its `SessionId`
//! (`remote-desktop-session-id`) goes with it; once the user agreed, `Start()` starts both.
//! From then on the session's `Notify*` calls are inputs of the seat, and `ConnectToEIS`
//! gives a socket the program sends its inputs on itself. `Stop()`, an end the compositor
//! tells ([`RemoteNotice::Closed`]), the end of one of its screen casts or its owner leaving
//! the bus closes the session: it signals `Closed()`, its screen cast session closes with
//! it, and the objects go.
//!
//! A session answers the unique name that made it, which had to be the portal backend
//! (`caller`). There is no touchscreen: `SupportedDeviceTypes` leaves it out and the touch
//! calls are refused with `NotSupported`. The clipboard is `clipboard`'s.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use zbus::message::Header;
use zbus::names::BusName;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedFd, OwnedObjectPath, Value};
use zbus::{Connection, fdo};

use super::clipboard::{ClipboardFace, Clipboards};
use super::remote_table::{RemoteError, RemoteTable, session_id};
use super::screen_cast::{Casts, Props, owned_path};
use super::{
    AxisSource, CastId, ClipboardUser, DeviceKinds, LockKeys, MutterBackend, MutterHandle,
    RemoteId, RemoteInput, RemoteNotice, RemoteRequest, call_error,
};
use crate::Reply;
use crate::caller::{require_portal_backend, sender_of};

/// The API version GNOME's 50 reports (X5's record).
const VERSION: i32 = 1;
/// Mutter's path of the sessions (`u<number>`).
const SESSION_PATH: &str = "/org/gnome/Mutter/RemoteDesktop/Session/u";

/// What the face's objects share: the sessions, the screen casts that go with them, the
/// compositor and how long it is waited for.
pub(crate) struct Remotes {
    table: Mutex<RemoteTable>,
    /// The lock keys as the compositor last told of them.
    locks: Mutex<LockKeys>,
    casts: Arc<Casts>,
    clipboards: Arc<Clipboards>,
    backend: Arc<dyn MutterBackend>,
    deadline: Duration,
    /// Where `Stop` asks for its session to close once its call returned.
    later: MutterHandle,
}

/// Why a session closes.
#[derive(Clone, Copy)]
enum End {
    /// Its caller stopped it or went, or it could not start: the compositor is told.
    Caller,
    /// The compositor ended it.
    Compositor,
    /// The compositor ended this cast of its screen cast session, and is told of the rest.
    Cast(CastId),
}

impl Remotes {
    /// The sessions of `backend`, waiting `deadline` for each of its answers, that `casts`'
    /// sessions may go with and that `clipboards` admits once they start; those `Stop` closes
    /// are closed by whoever reads `later`'s notices.
    pub(crate) fn new(
        backend: Arc<dyn MutterBackend>,
        deadline: Duration,
        later: MutterHandle,
        casts: Arc<Casts>,
        clipboards: Arc<Clipboards>,
    ) -> Arc<Self> {
        Arc::new(Self {
            table: Mutex::new(RemoteTable::default()),
            locks: Mutex::new(LockKeys::default()),
            casts,
            clipboards,
            backend,
            deadline,
            later,
        })
    }

    pub(super) fn table(&self) -> MutexGuard<'_, RemoteTable> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn locks(&self) -> LockKeys {
        *self.locks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hands `request` to the compositor.
    fn ask(&self, request: RemoteRequest) {
        self.backend.remote_desktop(request);
    }

    /// The compositor's answer to `request`, asked with where to answer.
    async fn answer<T>(
        &self,
        request: impl FnOnce(crate::Answer<T>) -> RemoteRequest,
    ) -> fdo::Result<T> {
        let (answer, reply) = Reply::channel();
        self.ask(request(answer));
        reply.wait(self.deadline).await.map_err(call_error)
    }

    /// Has the screen cast session `casts` of `caller` go with the session it names by its
    /// `SessionId`.
    pub(super) fn link(&self, named: &str, caller: Option<&str>, casts: u64) -> fdo::Result<()> {
        self.table()
            .link(named, caller, casts)
            .map_err(|e| match e {
                RemoteError::NoSession => fdo::Error::InvalidArgs(e.to_string()),
                e => refused(e),
            })
    }

    /// An input of the session `id` of `caller`, once it started.
    fn input(&self, id: RemoteId, caller: Option<&str>, input: RemoteInput) -> fdo::Result<()> {
        self.table().check_started(id, caller).map_err(refused)?;
        self.ask(RemoteRequest::Input(id, input));
        Ok(())
    }

    /// The cast of the stream at `path`, which must be one of the screen cast session that
    /// goes with the session `id`.
    fn cast_at(&self, id: RemoteId, path: &str) -> fdo::Result<CastId> {
        let casts = self.table().casts_of(id);
        casts
            .and_then(|n| self.casts.cast_at(n, path))
            .ok_or_else(|| fdo::Error::InvalidArgs(format!("no stream {path} of the session")))
    }

    /// A socket the caller speaks EI on, for the kinds of device `options` name.
    async fn connect_to_eis(
        &self,
        id: RemoteId,
        caller: Option<&str>,
        options: &Props,
    ) -> fdo::Result<OwnedFd> {
        self.table().check_started(id, caller).map_err(refused)?;
        let kinds = device_kinds(options)?;
        let fd = self
            .answer(|answer| RemoteRequest::ConnectToEis(id, kinds, answer))
            .await?;
        Ok(OwnedFd::from(fd))
    }

    /// Starts the session `id` of `caller`, and then the screen cast session that goes with
    /// it. If the compositor cannot start either, both close. A screen cast session that
    /// records nothing yet refuses the start, and nothing closes.
    async fn start(
        &self,
        conn: &Connection,
        id: RemoteId,
        caller: Option<&str>,
    ) -> fdo::Result<()> {
        let casts = self.table().startable(id, caller).map_err(refused)?;
        let streams = match casts {
            Some(n) => Some((n, self.casts.start_with_remote(n)?)),
            None => None,
        };
        self.table().start(id);
        if let Some(owner) = caller {
            self.clipboards.admit(ClipboardUser::Remote(id), owner);
        }
        let started = async {
            let casts = streams.iter().flat_map(|(_, streams)| streams);
            let casts = casts.map(|(_, request)| request.id).collect();
            let locks = self
                .answer(|answer| RemoteRequest::Start(id, casts, answer))
                .await?;
            // It may have closed meanwhile (its owner left).
            self.table().check(id, caller).map_err(refused)?;
            self.locks_changed(conn, locks).await;
            match streams {
                Some((n, streams)) => self.casts.start_streams(conn, n, streams).await,
                None => Ok(()),
            }
        };
        let started = started.await;
        if let Err(e) = &started {
            tracing::warn!(%e, session = id.get(), "a remote desktop session could not start");
            self.close(conn, id, End::Caller).await;
        }
        started
    }

    /// `caller` stops the session `id`: it closes once the call returned.
    fn stop(&self, id: RemoteId, caller: Option<&str>) -> fdo::Result<()> {
        self.table().check(id, caller).map_err(refused)?;
        self.later.close_remote(id);
        Ok(())
    }

    /// Closes the session `id` (`Stop` asked), if it is there.
    pub(crate) async fn close_session(&self, conn: &Connection, id: RemoteId) {
        self.close(conn, id, End::Caller).await;
    }

    /// The compositor ended `cast`: its screen cast session closes, with the remote desktop
    /// session it goes with.
    pub(crate) async fn cast_closed(&self, conn: &Connection, cast: CastId) {
        let session = self
            .casts
            .session_of(cast)
            .and_then(|n| self.table().session_of(n));
        match session {
            Some(id) => self.close(conn, id, End::Cast(cast)).await,
            None => self.casts.cast_closed(conn, cast).await,
        }
    }

    /// `owner` left the bus: its sessions close, those of the screen casts too.
    pub(crate) async fn owner_gone(&self, conn: &Connection, owner: &str) {
        let sessions = self.table().owned_by(owner);
        for id in sessions {
            self.close(conn, id, End::Caller).await;
        }
        self.casts.owner_gone(conn, owner).await;
    }

    /// Nobody tells any more when a caller leaves the bus (the connection closed, or the
    /// bus's names could not be followed): every session closes, those of the screen casts
    /// too, and no remote desktop session is made any more.
    pub(crate) async fn owners_unknown(&self, conn: &Connection) {
        let sessions = self.table().shut();
        for id in sessions {
            self.close(conn, id, End::Caller).await;
        }
        self.casts.close_all(conn).await;
    }

    /// The compositor tells of a session.
    pub(crate) async fn told(&self, conn: &Connection, notice: RemoteNotice) {
        match notice {
            RemoteNotice::Closed(id) => self.close(conn, id, End::Compositor).await,
            RemoteNotice::LockKeys(locks) => self.locks_changed(conn, locks).await,
        }
    }

    /// Closes the session `id`, if it is there: the compositor ends what it started for it,
    /// the screen cast session that goes with it closes, it signals `Closed`, and its
    /// objects go.
    async fn close(&self, conn: &Connection, id: RemoteId, end: End) {
        let Some(closed) = self.table().close(id) else {
            return;
        };
        self.clipboards.dismiss(ClipboardUser::Remote(id));
        if closed.started && !matches!(end, End::Compositor) {
            self.ask(RemoteRequest::Stop(id));
        }
        if let Some(n) = closed.casts {
            let ended = match end {
                End::Cast(cast) => Some(cast),
                End::Caller | End::Compositor => None,
            };
            self.casts.close(conn, n, ended).await;
        }
        let path = path_of(id);
        if let Ok(emitter) = SignalEmitter::new(conn, path.as_str())
            && let Err(e) = RemoteSessionFace::closed(&emitter).await
        {
            tracing::debug!(%e, "cannot signal the session's end");
        }
        let server = conn.object_server();
        let _ = server.remove::<ClipboardFace, _>(path.as_str()).await;
        let _ = server.remove::<RemoteSessionFace, _>(path.as_str()).await;
        tracing::debug!(session = id.get(), "a remote desktop session closed");
    }

    /// The lock keys are as `locks` says: each session's properties follow. Those of a
    /// session that has not started too: its owner may have read them already.
    async fn locks_changed(&self, conn: &Connection, locks: LockKeys) {
        let was = std::mem::replace(
            &mut *self.locks.lock().unwrap_or_else(PoisonError::into_inner),
            locks,
        );
        if was == locks {
            return;
        }
        let sessions = self.table().all();
        for (id, owner) in sessions {
            let told = async {
                let emitter = emitter_to(conn, path_of(id), &owner)?;
                let interface = conn
                    .object_server()
                    .interface::<_, RemoteSessionFace>(path_of(id))
                    .await?;
                let face = interface.get().await;
                if was.caps != locks.caps {
                    face.caps_lock_state_changed(&emitter).await?;
                }
                if was.num != locks.num {
                    face.num_lock_state_changed(&emitter).await?;
                }
                zbus::Result::Ok(())
            };
            if let Err(e) = told.await {
                tracing::debug!(%e, "cannot tell a session of the lock keys");
            }
        }
    }
}

/// The `RemoteDesktop` face's object.
pub(crate) struct RemoteDesktopFace {
    remotes: Arc<Remotes>,
}

impl RemoteDesktopFace {
    /// The face of `remotes`.
    pub(crate) fn new(remotes: Arc<Remotes>) -> Self {
        Self { remotes }
    }
}

#[zbus::interface(name = "org.gnome.Mutter.RemoteDesktop")]
impl RemoteDesktopFace {
    /// A new session of the caller; the portal backend's only.
    async fn create_session(
        &self,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<OwnedObjectPath> {
        require_portal_backend(conn, &header).await?;
        let owner = sender_of(&header)?;
        let id = self.remotes.table().create(&owner).map_err(refused)?;
        let path = owned_path(SESSION_PATH, id.get())?;
        let session = RemoteSessionFace {
            id,
            remotes: Arc::clone(&self.remotes),
        };
        let clipboard = ClipboardFace::new(
            ClipboardUser::Remote(id),
            Arc::clone(&self.remotes.clipboards),
        );
        let server = conn.object_server();
        let made = async {
            server.at(&path, session).await?;
            server.at(&path, clipboard).await
        };
        made.await.map_err(|e| fdo::Error::Failed(e.to_string()))?;
        tracing::debug!(session = id.get(), "a remote desktop session was made");
        Ok(path)
    }

    /// The kinds of device kokeWM has, as the portal's bits.
    #[zbus(property(emits_changed_signal = "const"))]
    fn supported_device_types(&self) -> u32 {
        DeviceKinds::ALL.bits()
    }

    /// The API's version.
    #[zbus(property(emits_changed_signal = "const"), name = "Version")]
    fn version(&self) -> i32 {
        VERSION
    }
}

/// A session's object.
pub(crate) struct RemoteSessionFace {
    id: RemoteId,
    remotes: Arc<Remotes>,
}

// `spawn = false`: zbus runs the calls one after the other, in the order they came. The
// backend sends the `Notify*` of a program without waiting for each, and a key's press must
// not come after its release. Its price: while `Start`, `ConnectToEIS` or a pipe of the
// clipboard waits for the compositor, for its answers' deadline at most, so do the calls of
// the other faces.
#[zbus::interface(name = "org.gnome.Mutter.RemoteDesktop.Session", spawn = false)]
impl RemoteSessionFace {
    /// Starts the session, and the screen cast session that goes with it.
    async fn start(
        &self,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        self.remotes.start(conn, self.id, caller(&header)).await
    }

    /// Stops the session: it closes.
    fn stop(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.remotes.stop(self.id, caller(&header))
    }

    /// The key of the evdev code `keycode` goes down or up.
    fn notify_keyboard_keycode(
        &self,
        keycode: u32,
        state: bool,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        let key = RemoteInput::Key {
            code: keycode,
            pressed: state,
        };
        self.input(&header, key)
    }

    /// The key that gives the XKB `keysym` goes down or up.
    fn notify_keyboard_keysym(
        &self,
        keysym: u32,
        state: bool,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        let key = RemoteInput::Keysym {
            keysym,
            pressed: state,
        };
        self.input(&header, key)
    }

    /// The pointer's `button` (an evdev code) goes down or up.
    fn notify_pointer_button(
        &self,
        button: i32,
        state: bool,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        let code = u32::try_from(button)
            .map_err(|_| fdo::Error::InvalidArgs(format!("no button {button}")))?;
        let button = RemoteInput::Button {
            code,
            pressed: state,
        };
        self.input(&header, button)
    }

    /// Scrolls smoothly by `dx`, `dy`. `flags`: 1 when the scroll ends here, and what it
    /// comes from (2 a wheel, 4 a finger, 8 another continuous motion; a finger without one).
    fn notify_pointer_axis(
        &self,
        dx: f64,
        dy: f64,
        flags: u32,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        let (source, finish) = axis_flags(flags)?;
        let (dx, dy) = finite(dx, dy)?;
        let axis = RemoteInput::Axis {
            dx,
            dy,
            source,
            finish,
        };
        self.input(&header, axis)
    }

    /// Turns the wheel of `axis` (0 vertical, 1 horizontal) by `steps`.
    fn notify_pointer_axis_discrete(
        &self,
        axis: u32,
        steps: i32,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        let horizontal = match axis {
            0 => false,
            1 => true,
            _ => return Err(fdo::Error::InvalidArgs(format!("no axis {axis}"))),
        };
        self.input(&header, RemoteInput::AxisDiscrete { horizontal, steps })
    }

    /// Moves the pointer by `dx`, `dy`.
    fn notify_pointer_motion_relative(
        &self,
        dx: f64,
        dy: f64,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        let (dx, dy) = finite(dx, dy)?;
        self.input(&header, RemoteInput::Motion { dx, dy })
    }

    /// Moves the pointer to `x`, `y` of what `stream` shows: the path of a stream of the
    /// screen cast session that goes with the session.
    fn notify_pointer_motion_absolute(
        &self,
        stream: &str,
        x: f64,
        y: f64,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        self.remotes
            .table()
            .check(self.id, caller(&header))
            .map_err(refused)?;
        let cast = self.remotes.cast_at(self.id, stream)?;
        let (x, y) = finite(x, y)?;
        self.input(&header, RemoteInput::MotionAbsolute { cast, x, y })
    }

    /// Refused, as the touch calls below: a session has no touchscreen.
    fn notify_touch_down(
        &self,
        _stream: &str,
        _slot: u32,
        _x: f64,
        _y: f64,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        self.touch(&header)
    }

    fn notify_touch_motion(
        &self,
        _stream: &str,
        _slot: u32,
        _x: f64,
        _y: f64,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        self.touch(&header)
    }

    fn notify_touch_up(&self, _slot: u32, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.touch(&header)
    }

    /// A socket the caller speaks EI on, for the kinds of device of `device-types` (every
    /// kind without it). Each call gives another.
    #[zbus(name = "ConnectToEIS")]
    async fn connect_to_eis(
        &self,
        options: Props,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<OwnedFd> {
        self.remotes
            .connect_to_eis(self.id, caller(&header), &options)
            .await
    }

    /// [`ClipboardFace`]'s `Enable`, under its older name; so are the calls below.
    fn enable_clipboard(
        &self,
        options: Props,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        self.remotes
            .clipboards
            .enable(self.clipboard(), caller(&header), &options)
    }

    fn disable_clipboard(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.remotes
            .clipboards
            .disable(self.clipboard(), caller(&header))
    }

    fn set_selection(&self, options: Props, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.remotes
            .clipboards
            .offer(self.clipboard(), caller(&header), &options)
    }

    async fn selection_read(
        &self,
        mime_type: String,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<OwnedFd> {
        self.remotes
            .clipboards
            .read(self.clipboard(), caller(&header), mime_type)
            .await
    }

    async fn selection_write(
        &self,
        serial: u32,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<OwnedFd> {
        self.remotes
            .clipboards
            .write(self.clipboard(), caller(&header), serial)
            .await
    }

    fn selection_write_done(
        &self,
        serial: u32,
        success: bool,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<()> {
        self.remotes
            .clipboards
            .write_done(self.clipboard(), caller(&header), serial, success)
    }

    /// The session ended.
    #[zbus(signal)]
    pub(crate) async fn closed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    /// The clipboard has another owner.
    #[zbus(signal)]
    pub(super) async fn selection_owner_changed(
        emitter: &SignalEmitter<'_>,
        options: HashMap<&str, Value<'_>>,
    ) -> zbus::Result<()>;

    /// A program pastes what the session offers.
    #[zbus(signal)]
    pub(super) async fn selection_transfer(
        emitter: &SignalEmitter<'_>,
        mime_type: &str,
        serial: u32,
    ) -> zbus::Result<()>;

    /// What a ScreenCast session names the session by to go with it.
    #[zbus(property(emits_changed_signal = "const"))]
    fn session_id(&self, #[zbus(header)] header: Option<Header<'_>>) -> fdo::Result<String> {
        self.check_reader(header.as_ref())?;
        Ok(session_id(self.id))
    }

    /// Caps Lock is on.
    #[zbus(property)]
    fn caps_lock_state(&self, #[zbus(header)] header: Option<Header<'_>>) -> fdo::Result<bool> {
        self.check_reader(header.as_ref())?;
        Ok(self.remotes.locks().caps)
    }

    /// Num Lock is on.
    #[zbus(property)]
    fn num_lock_state(&self, #[zbus(header)] header: Option<Header<'_>>) -> fdo::Result<bool> {
        self.check_reader(header.as_ref())?;
        Ok(self.remotes.locks().num)
    }
}

impl RemoteSessionFace {
    fn clipboard(&self) -> ClipboardUser {
        ClipboardUser::Remote(self.id)
    }

    fn input(&self, header: &Header<'_>, input: RemoteInput) -> fdo::Result<()> {
        self.remotes.input(self.id, caller(header), input)
    }

    fn touch(&self, header: &Header<'_>) -> fdo::Result<()> {
        self.remotes
            .table()
            .check(self.id, caller(header))
            .map_err(refused)?;
        Err(fdo::Error::NotSupported(
            "a session has no touchscreen".into(),
        ))
    }

    /// Checks that a property is read by the session's owner, or (without a header) by
    /// kokeWM itself, to signal its change.
    fn check_reader(&self, header: Option<&Header<'_>>) -> fdo::Result<()> {
        match header {
            Some(header) => self
                .remotes
                .table()
                .check(self.id, caller(header))
                .map_err(refused),
            None => Ok(()),
        }
    }
}

/// The unique name of a call's sender, if it has one.
pub(super) fn caller<'h>(header: &'h Header<'_>) -> Option<&'h str> {
    header.sender().map(|name| name.as_str())
}

/// The path of the session `id`'s object.
pub(super) fn path_of(id: RemoteId) -> String {
    format!("{SESSION_PATH}{}", id.get())
}

/// Where the signals of the session at `path` go that only its `owner` is to hear.
pub(super) fn emitter_to<'a>(
    conn: &Connection,
    path: String,
    owner: &'a str,
) -> zbus::Result<SignalEmitter<'a>> {
    Ok(SignalEmitter::new(conn, path)?.set_destination(BusName::try_from(owner)?))
}

/// The D-Bus error of a step the table refused.
fn refused(e: RemoteError) -> fdo::Error {
    match e {
        RemoteError::NotOwner => fdo::Error::AccessDenied(e.to_string()),
        RemoteError::TooMany => fdo::Error::LimitsExceeded(e.to_string()),
        RemoteError::NoSession => fdo::Error::UnknownObject(e.to_string()),
        RemoteError::Shut
        | RemoteError::Started
        | RemoteError::NotStarted
        | RemoteError::HasCasts => fdo::Error::Failed(e.to_string()),
    }
}

/// `x` and `y`, unless either is infinite or no number.
fn finite(x: f64, y: f64) -> fdo::Result<(f64, f64)> {
    if x.is_finite() && y.is_finite() {
        Ok((x, y))
    } else {
        Err(fdo::Error::InvalidArgs("not a finite number".into()))
    }
}

/// What `flags` of `NotifyPointerAxis` say: what scrolls, and whether the scroll ends.
fn axis_flags(flags: u32) -> fdo::Result<(AxisSource, bool)> {
    const FINISH: u32 = 1;
    const WHEEL: u32 = 2;
    const FINGER: u32 = 4;
    const CONTINUOUS: u32 = 8;
    let source = match flags & !FINISH {
        0 | FINGER => AxisSource::Finger,
        WHEEL => AxisSource::Wheel,
        CONTINUOUS => AxisSource::Continuous,
        _ => {
            return Err(fdo::Error::InvalidArgs(format!(
                "unknown axis flags {flags}"
            )));
        }
    };
    Ok((source, flags & FINISH != 0))
}

/// The kinds of device `options` ask for (`device-types`; every kind without it). Those
/// kokeWM lacks are left out: the backend passes on what the program asked the portal for.
fn device_kinds(options: &Props) -> fdo::Result<DeviceKinds> {
    let Some(value) = options.get("device-types") else {
        return Ok(DeviceKinds::ALL);
    };
    let bits =
        u32::try_from(value).map_err(|_| fdo::Error::InvalidArgs("device-types is no u".into()))?;
    match DeviceKinds::from_bits(bits) {
        kinds if kinds == DeviceKinds::default() => Err(fdo::Error::InvalidArgs(format!(
            "no device of the types {bits}"
        ))),
        kinds => Ok(kinds),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    use zbus::zvariant::OwnedValue;

    use super::*;
    use crate::mutter::{
        CastSource, CursorMode, DisplayState, FakeAnswers, FakeMutterBackend, Notice, RemoteAsked,
    };

    const OWNER: Option<&str> = Some(":1.4");
    const OTHER: Option<&str> = Some(":1.5");

    struct Desk {
        remotes: Arc<Remotes>,
        casts: Arc<Casts>,
        backend: Arc<FakeMutterBackend>,
        notices: async_channel::Receiver<Notice>,
    }

    fn desk(answers: FakeAnswers) -> Desk {
        let backend = Arc::new(FakeMutterBackend::new(DisplayState::default(), answers));
        let (later, notices) = MutterHandle::channel();
        let deadline = Duration::from_millis(200);
        let casts = Casts::new(Arc::clone(&backend) as _, deadline, later.clone());
        let remotes = Remotes::new(
            Arc::clone(&backend) as _,
            deadline,
            later,
            Arc::clone(&casts),
            Clipboards::new(Arc::clone(&backend) as _, deadline),
        );
        Desk {
            remotes,
            casts,
            backend,
            notices,
        }
    }

    fn props(entries: &[(&str, u32)]) -> Props {
        entries
            .iter()
            .map(|(k, v)| ((*k).to_owned(), OwnedValue::from(*v)))
            .collect()
    }

    /// Inputs go on in the order they came, from the owner of a started session only.
    #[test]
    fn inputs_go_on_in_order_from_the_owner_of_a_started_session() {
        let d = desk(FakeAnswers::Answer);
        let id = d.remotes.table().create(":1.4").unwrap();
        let key = |pressed| RemoteInput::Key { code: 30, pressed };
        let motion = RemoteInput::Motion { dx: 1.5, dy: -2.0 };
        assert!(matches!(
            d.remotes.input(id, OWNER, key(true)),
            Err(fdo::Error::Failed(_))
        ));
        d.remotes.table().start(id);
        for caller in [OTHER, None] {
            assert!(matches!(
                d.remotes.input(id, caller, key(true)),
                Err(fdo::Error::AccessDenied(_))
            ));
        }
        for input in [key(true), motion, key(false)] {
            d.remotes.input(id, OWNER, input).unwrap();
        }
        assert_eq!(
            d.backend.remote_requests(),
            [key(true), motion, key(false)].map(|input| RemoteAsked::Input(id, input))
        );
    }

    /// A stream is one of the screen cast session that goes with the session, by its path.
    #[test]
    fn a_stream_is_one_of_the_sessions_own_screen_casts() {
        let d = desk(FakeAnswers::Answer);
        let id = d.remotes.table().create(":1.4").unwrap();
        let monitor = || CastSource::Monitor {
            connector: "DP-2".into(),
            instance: 1,
        };
        let stream = |n| {
            d.casts
                .record_stream(n, OWNER, monitor(), CursorMode::Hidden)
                .unwrap()
        };
        let face = super::super::ScreenCastFace::new(Arc::clone(&d.casts), Arc::clone(&d.remotes));
        let named: Props = [(
            "remote-desktop-session-id".to_owned(),
            OwnedValue::from(zbus::zvariant::Str::from(session_id(id))),
        )]
        .into();
        let own = face.create(":1.4", &named).unwrap();
        let foreign = face.create(":1.4", &Props::new()).unwrap();
        let (own_stream, foreign_stream) = (stream(own), stream(foreign));
        let path = |n: u64| format!("/org/gnome/Mutter/ScreenCast/Stream/u{n}");

        let cast = d.remotes.cast_at(id, &path(own_stream)).unwrap();
        let streams = d.casts.start_with_remote(own).unwrap();
        assert_eq!(streams[0].1.id, cast);
        for wrong in [
            path(foreign_stream),
            path(own_stream + 100),
            format!("{}x", path(own_stream)),
            String::new(),
            "0".into(),
        ] {
            assert!(
                matches!(
                    d.remotes.cast_at(id, &wrong),
                    Err(fdo::Error::InvalidArgs(_))
                ),
                "{wrong:?}"
            );
        }
    }

    /// `remote-desktop-session-id` names a session of the same caller: an unknown one or
    /// another caller's makes no screen cast session.
    #[test]
    fn a_screen_cast_session_goes_with_its_callers_session_only() {
        let d = desk(FakeAnswers::Answer);
        let id = d.remotes.table().create(":1.4").unwrap();
        let face = super::super::ScreenCastFace::new(Arc::clone(&d.casts), Arc::clone(&d.remotes));
        let named = |value: OwnedValue| -> Props {
            [("remote-desktop-session-id".to_owned(), value)].into()
        };
        let text = |s: String| OwnedValue::from(zbus::zvariant::Str::from(s));
        let made = |owner, value| face.create(owner, &named(value));

        assert!(matches!(
            made(":1.4", text("another".into())),
            Err(fdo::Error::InvalidArgs(_))
        ));
        assert!(matches!(
            made(":1.4", OwnedValue::from(3u32)),
            Err(fdo::Error::InvalidArgs(_))
        ));
        assert!(matches!(
            made(":1.5", text(session_id(id))),
            Err(fdo::Error::AccessDenied(_))
        ));
        let n = made(":1.4", text(session_id(id))).unwrap();
        assert_eq!(d.remotes.table().casts_of(id), Some(n));
        assert!(matches!(
            made(":1.4", text(session_id(id))),
            Err(fdo::Error::Failed(_))
        ));
    }

    /// `ConnectToEIS`: a socket for the kinds asked for that kokeWM has, another each time;
    /// every kind without `device-types`.
    #[test]
    fn an_ei_socket_is_for_the_kinds_asked_for() {
        let d = desk(FakeAnswers::Answer);
        let id = d.remotes.table().create(":1.4").unwrap();
        let connect = |caller, options: &[(&str, u32)]| {
            async_io::block_on(d.remotes.connect_to_eis(id, caller, &props(options)))
        };
        assert!(matches!(connect(OWNER, &[]), Err(fdo::Error::Failed(_))));
        d.remotes.table().start(id);
        assert!(matches!(
            connect(OTHER, &[]),
            Err(fdo::Error::AccessDenied(_))
        ));
        assert!(matches!(
            connect(OWNER, &[("device-types", 4)]),
            Err(fdo::Error::InvalidArgs(_))
        ));
        assert!(d.backend.remote_requests().is_empty(), "none was asked");

        let first = connect(OWNER, &[("device-types", 7)]).unwrap();
        connect(OWNER, &[("device-types", 1)]).unwrap();
        connect(OWNER, &[]).unwrap();
        let keyboard = DeviceKinds {
            keyboard: true,
            pointer: false,
        };
        assert_eq!(
            d.backend.remote_requests(),
            [DeviceKinds::ALL, keyboard, DeviceKinds::ALL]
                .map(|kinds| RemoteAsked::ConnectToEis(id, kinds))
        );
        let mut client = UnixStream::from(std::os::fd::OwnedFd::from(first));
        client.write_all(b"hi").unwrap();
        let mut sockets = d.backend.take_eis_sockets();
        assert_eq!(sockets.len(), 3);
        let mut got = [0; 2];
        sockets[0].read_exact(&mut got).unwrap();
        assert_eq!(&got, b"hi");
    }

    /// A compositor that refuses (drops the question) or does not answer fails the call.
    #[test]
    fn a_refused_ei_socket_fails_the_call() {
        for answers in [FakeAnswers::Drop, FakeAnswers::Never] {
            let d = desk(answers);
            let id = d.remotes.table().create(":1.4").unwrap();
            d.remotes.table().start(id);
            let e = async_io::block_on(d.remotes.connect_to_eis(id, OWNER, &Props::new()))
                .expect_err("failed");
            assert!(
                matches!(e, fdo::Error::Failed(_) | fdo::Error::TimedOut(_)),
                "{e:?}"
            );
        }
    }

    /// `Stop` leaves the closing to the D-Bus thread's loop, after the call.
    #[test]
    fn stop_asks_for_the_close_after_the_call() {
        let d = desk(FakeAnswers::Answer);
        let id = d.remotes.table().create(":1.4").unwrap();
        assert!(d.remotes.stop(id, OTHER).is_err());
        assert!(d.notices.try_recv().is_err());
        d.remotes.stop(id, OWNER).unwrap();
        assert_eq!(d.notices.try_recv(), Ok(Notice::CloseRemote(id)));
    }

    #[test]
    fn the_axis_flags_are_the_scrolls_source_and_end() {
        for (flags, source, finish) in [
            (0, AxisSource::Finger, false),
            (1, AxisSource::Finger, true),
            (2, AxisSource::Wheel, false),
            (4, AxisSource::Finger, false),
            (5, AxisSource::Finger, true),
            (8, AxisSource::Continuous, false),
            (9, AxisSource::Continuous, true),
        ] {
            assert_eq!(axis_flags(flags), Ok((source, finish)), "{flags}");
        }
        for flags in [6, 10, 12, 14, 16, u32::MAX] {
            assert!(axis_flags(flags).is_err(), "{flags}");
        }
    }

    #[test]
    fn a_position_is_finite() {
        assert_eq!(finite(1.0, -2.0), Ok((1.0, -2.0)));
        for (x, y) in [
            (f64::NAN, 0.0),
            (0.0, f64::INFINITY),
            (f64::NEG_INFINITY, 0.0),
        ] {
            assert!(finite(x, y).is_err(), "{x} {y}");
        }
    }
}
