// SPDX-License-Identifier: GPL-3.0-or-later
//! `org.gnome.Mutter.InputCapture` (ADR-042): the sessions through which
//! xdg-desktop-portal-gnome lets a program have the user's own input once the pointer leaves
//! the desktop, answered to the portal backend only.
//!
//! `CreateSession(capabilities)` gives a session object, made once the user agreed. The
//! session reads the outputs (`GetZones`), puts barriers on the desktop's outer edges
//! (`AddBarrier`, for the zones of the serial it read), gives its program an EI socket
//! (`ConnectToEIS`) and waits for the pointer from `Enable` on. `Activated` tells that a
//! capture began, `Deactivated` that the compositor ended it; `Disabled` that none begins
//! until the next `Enable`; `ZonesChanged` that the barriers are gone with the outputs they
//! stood around. `Close()`, an end the compositor tells ([`CaptureNotice::Closed`]) or its
//! owner leaving the bus closes the session: it signals `Closed()` and its object goes.
//!
//! A session answers the unique name that made it, which had to be the portal backend, and
//! only that hears its signals. The clipboard, on the same object, is `clipboard`'s.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedFd, OwnedObjectPath, Value};
use zbus::{Connection, fdo};

use super::clipboard::{ClipboardFace, Clipboards};
use super::remote_desktop::{caller, emitter_to};
use super::screen_cast::{Props, owned_path};
use super::{
    BarrierRefusal, CaptureId, CaptureNotice, CaptureRequest, ClipboardUser, DeviceKinds, Line,
    MutterBackend, MutterHandle, call_error,
};
use crate::Reply;
use crate::caller::{require_portal_backend, sender_of};

/// Mutter's path of the sessions (`u<number>`).
const SESSION_PATH: &str = "/org/gnome/Mutter/InputCapture/Session/u";

/// The most sessions one caller has at a time.
const PER_CALLER: usize = 64;

/// An output as `GetZones` tells it: width, height, x, y.
type WireZone = (u32, u32, i32, i32);

/// What the face's objects share: whose each session is, the compositor and how long it is
/// waited for.
pub(crate) struct Captures {
    table: Mutex<Table>,
    clipboards: Arc<Clipboards>,
    backend: Arc<dyn MutterBackend>,
    deadline: Duration,
    /// Where `Close` asks for its session to close once its call returned.
    later: MutterHandle,
}

#[derive(Default)]
struct Table {
    /// The number of the next session (never used twice).
    next: u64,
    /// Each session with the unique bus name that made it, the only one it answers.
    sessions: Vec<(CaptureId, String)>,
    /// No session is made any more: nobody would tell when its owner goes.
    shut: bool,
}

impl Captures {
    /// The sessions of `backend`, waiting `deadline` for each of its answers, that
    /// `clipboards` admits; those `Close` closes are closed by whoever reads `later`'s
    /// notices.
    pub(crate) fn new(
        backend: Arc<dyn MutterBackend>,
        deadline: Duration,
        later: MutterHandle,
        clipboards: Arc<Clipboards>,
    ) -> Arc<Self> {
        Arc::new(Self {
            table: Mutex::default(),
            clipboards,
            backend,
            deadline,
            later,
        })
    }

    fn table(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Opens a session of `owner` for `kinds` of device.
    fn open(&self, owner: &str, kinds: DeviceKinds) -> fdo::Result<CaptureId> {
        let mut table = self.table();
        if table.shut {
            return Err(fdo::Error::Failed(
                "kokeWM cannot tell when a caller leaves the bus".into(),
            ));
        }
        let owned = table.sessions.iter().filter(|(_, of)| of == owner);
        if owned.count() >= PER_CALLER {
            return Err(fdo::Error::LimitsExceeded(format!(
                "the caller has {PER_CALLER} input capture sessions, the most one may"
            )));
        }
        let id = CaptureId(table.next);
        table.next += 1;
        table.sessions.push((id, owner.to_owned()));
        self.backend.input_capture(CaptureRequest::Open(id, kinds));
        self.clipboards.admit(ClipboardUser::Capture(id), owner);
        Ok(id)
    }

    /// Checks that the session `id` is there and `caller`'s.
    fn check(&self, id: CaptureId, caller: Option<&str>) -> fdo::Result<()> {
        match self.owner_of(id) {
            None => Err(fdo::Error::UnknownObject(
                "no such input capture session".into(),
            )),
            Some(owner) if caller != Some(owner.as_str()) => Err(fdo::Error::AccessDenied(
                "the input capture session belongs to another caller".into(),
            )),
            Some(_) => Ok(()),
        }
    }

    fn owner_of(&self, id: CaptureId) -> Option<String> {
        let table = self.table();
        let session = table.sessions.iter().find(|(of, _)| *of == id);
        session.map(|(_, owner)| owner.clone())
    }

    /// Hands the compositor `request` of the session `id` of `caller`.
    fn ask(&self, id: CaptureId, caller: Option<&str>, request: CaptureRequest) -> fdo::Result<()> {
        self.check(id, caller)?;
        self.backend.input_capture(request);
        Ok(())
    }

    /// The compositor's answer to `request` of the session `id` of `caller`.
    async fn answer<T>(
        &self,
        id: CaptureId,
        caller: Option<&str>,
        request: impl FnOnce(crate::Answer<T>) -> CaptureRequest,
    ) -> fdo::Result<T> {
        let (answer, reply) = Reply::channel();
        self.ask(id, caller, request(answer))?;
        reply.wait(self.deadline).await.map_err(call_error)
    }

    async fn zones(
        &self,
        id: CaptureId,
        caller: Option<&str>,
    ) -> fdo::Result<(u32, Vec<WireZone>)> {
        let zones = self
            .answer(id, caller, |answer| CaptureRequest::Zones(id, answer))
            .await?;
        let wire = zones.zones.iter().map(|z| (z.width, z.height, z.x, z.y));
        Ok((zones.serial, wire.collect()))
    }

    async fn add_barrier(
        &self,
        id: CaptureId,
        caller: Option<&str>,
        serial: u32,
        line: Line,
    ) -> fdo::Result<u32> {
        let added = self.answer(id, caller, |answer| CaptureRequest::AddBarrier {
            id,
            serial,
            line,
            answer,
        });
        added.await?.map_err(|refusal| match refusal {
            BarrierRefusal::OldZones => fdo::Error::Failed("the zones changed".into()),
            BarrierRefusal::Misplaced => fdo::Error::InvalidArgs(format!(
                "{line:?} is not on the outer edge of the desktop, within one zone"
            )),
            BarrierRefusal::TooMany => fdo::Error::LimitsExceeded("too many barriers".into()),
        })
    }

    /// Closes the session `id` (`Close` asked), if it is there.
    pub(crate) async fn close_session(&self, conn: &Connection, id: CaptureId) {
        if self.close(conn, id).await {
            self.backend.input_capture(CaptureRequest::Close(id));
        }
    }

    /// `owner` left the bus: its sessions close.
    pub(crate) async fn owner_gone(&self, conn: &Connection, owner: &str) {
        let sessions = self.table().sessions.clone();
        for (id, _) in sessions.iter().filter(|(_, of)| of == owner) {
            self.close_session(conn, *id).await;
        }
    }

    /// Nobody tells any more when a caller leaves the bus: every session closes, and none is
    /// made any more.
    pub(crate) async fn owners_unknown(&self, conn: &Connection) {
        let sessions = {
            let mut table = self.table();
            table.shut = true;
            table.sessions.clone()
        };
        for (id, _) in sessions {
            self.close_session(conn, id).await;
        }
    }

    /// The compositor tells of a session.
    pub(crate) async fn told(&self, conn: &Connection, notice: CaptureNotice) {
        let id = match notice {
            CaptureNotice::Closed(id) => {
                self.close(conn, id).await;
                return;
            }
            CaptureNotice::Activated { id, .. }
            | CaptureNotice::Deactivated { id, .. }
            | CaptureNotice::Disabled(id)
            | CaptureNotice::ZonesChanged(id) => id,
        };
        let Some(owner) = self.owner_of(id) else {
            return;
        };
        let told = async {
            let to = emitter_to(conn, path_of(id), &owner)?;
            match notice {
                CaptureNotice::Activated {
                    barrier,
                    activation,
                    cursor,
                    ..
                } => CaptureSessionFace::activated(&to, barrier, activation, cursor).await,
                CaptureNotice::Deactivated { activation, .. } => {
                    CaptureSessionFace::deactivated(&to, activation).await
                }
                CaptureNotice::Disabled(_) => CaptureSessionFace::disabled(&to).await,
                CaptureNotice::ZonesChanged(_) => CaptureSessionFace::zones_changed(&to).await,
                CaptureNotice::Closed(_) => Ok(()),
            }
        };
        if let Err(e) = told.await {
            tracing::warn!(%e, session = id.get(), "cannot tell of an input capture");
        }
    }

    /// Takes the session `id` off the bus, signalling `Closed`; false if it is not there.
    async fn close(&self, conn: &Connection, id: CaptureId) -> bool {
        let owner = {
            let mut table = self.table();
            let Some(at) = table.sessions.iter().position(|(of, _)| *of == id) else {
                return false;
            };
            table.sessions.remove(at).1
        };
        self.clipboards.dismiss(ClipboardUser::Capture(id));
        let path = path_of(id);
        if let Ok(to) = emitter_to(conn, path.clone(), &owner)
            && let Err(e) = CaptureSessionFace::closed(&to).await
        {
            tracing::debug!(%e, "cannot signal the session's end");
        }
        let server = conn.object_server();
        let _ = server.remove::<ClipboardFace, _>(path.as_str()).await;
        let _ = server.remove::<CaptureSessionFace, _>(path.as_str()).await;
        tracing::debug!(session = id.get(), "an input capture session closed");
        true
    }
}

/// The `InputCapture` face's object.
pub(crate) struct InputCaptureFace {
    captures: Arc<Captures>,
}

impl InputCaptureFace {
    /// The face of `captures`.
    pub(crate) fn new(captures: Arc<Captures>) -> Self {
        Self { captures }
    }
}

#[zbus::interface(name = "org.gnome.Mutter.InputCapture")]
impl InputCaptureFace {
    /// A new session of the caller for the devices of `capabilities` (the portal's bits: 1 a
    /// keyboard, 2 a pointer, 4 a touchscreen, which kokeWM lacks); the portal backend's
    /// only.
    async fn create_session(
        &self,
        capabilities: u32,
        #[zbus(connection)] conn: &Connection,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<OwnedObjectPath> {
        require_portal_backend(conn, &header).await?;
        let kinds = DeviceKinds::from_bits(capabilities);
        if kinds == DeviceKinds::default() {
            return Err(fdo::Error::InvalidArgs(format!(
                "no device of the capabilities {capabilities}"
            )));
        }
        let owner = sender_of(&header)?;
        let id = self.captures.open(&owner, kinds)?;
        let session = CaptureSessionFace {
            id,
            captures: Arc::clone(&self.captures),
        };
        let clipboards = Arc::clone(&self.captures.clipboards);
        let clipboard = ClipboardFace::new(ClipboardUser::Capture(id), clipboards);
        let path = owned_path(SESSION_PATH, id.get())?;
        let server = conn.object_server();
        let made = async {
            server.at(&path, session).await?;
            server.at(&path, clipboard).await
        };
        if let Err(e) = made.await {
            self.captures.close_session(conn, id).await;
            return Err(fdo::Error::Failed(e.to_string()));
        }
        tracing::debug!(session = id.get(), "an input capture session was made");
        Ok(path)
    }

    /// The kinds of device kokeWM can capture, as the portal's bits.
    #[zbus(property(emits_changed_signal = "const"))]
    fn supported_capabilities(&self) -> u32 {
        DeviceKinds::ALL.bits()
    }
}

/// A session's object.
pub(crate) struct CaptureSessionFace {
    id: CaptureId,
    captures: Arc<Captures>,
}

// `spawn = false`: zbus runs the calls one after the other, in the order they came: a
// barrier must not come before the `ClearBarriers` it was sent after.
#[zbus::interface(name = "org.gnome.Mutter.InputCapture.Session", spawn = false)]
impl CaptureSessionFace {
    /// The outputs, and the serial that names them to `AddBarrier`.
    async fn get_zones(
        &self,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<(u32, Vec<WireZone>)> {
        self.captures.zones(self.id, caller(&header)).await
    }

    /// A barrier along `position` (x1, y1, x2, y2) for the zones of `serial`: its id.
    async fn add_barrier(
        &self,
        serial: u32,
        position: Line,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<u32> {
        self.captures
            .add_barrier(self.id, caller(&header), serial, position)
            .await
    }

    /// Takes the barriers away, and disables the session.
    fn clear_barriers(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.ask(&header, CaptureRequest::ClearBarriers(self.id))
    }

    /// A capture begins from now on when the pointer leaves the desktop over a barrier.
    fn enable(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.ask(&header, CaptureRequest::Enable(self.id))
    }

    /// None begins any more, and one that goes on ends.
    fn disable(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.ask(&header, CaptureRequest::Disable(self.id))
    }

    /// Ends the capture that goes on; the pointer goes to `cursor_position` (`(dd)`), if
    /// `options` have it.
    fn release(&self, options: Props, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        let cursor = cursor_position(&options)?;
        self.ask(&header, CaptureRequest::Release(self.id, cursor))
    }

    /// The socket the program receives the input on over EI.
    #[zbus(name = "ConnectToEIS")]
    async fn connect_to_eis(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<OwnedFd> {
        let id = self.id;
        let connect = |answer| CaptureRequest::ConnectToEis(id, answer);
        let fd = self.captures.answer(id, caller(&header), connect).await?;
        Ok(OwnedFd::from(fd))
    }

    /// Closes the session.
    fn close(&self, #[zbus(header)] header: Header<'_>) -> fdo::Result<()> {
        self.captures.check(self.id, caller(&header))?;
        self.captures.later.close_capture(self.id);
        Ok(())
    }

    /// The pointer left the desktop over the barrier `barrier_id` at `cursor_position`: the
    /// input goes to the program, as capture `activation_id` (EI's sequence number).
    #[zbus(signal)]
    async fn activated(
        emitter: &SignalEmitter<'_>,
        barrier_id: u32,
        activation_id: u32,
        cursor_position: (f64, f64),
    ) -> zbus::Result<()>;

    /// The compositor ended the capture `activation_id`.
    #[zbus(signal)]
    async fn deactivated(emitter: &SignalEmitter<'_>, activation_id: u32) -> zbus::Result<()>;

    /// The outputs changed: the barriers are gone.
    #[zbus(signal)]
    async fn zones_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    /// No capture begins until the next `Enable`.
    #[zbus(signal)]
    async fn disabled(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    /// The session ended.
    #[zbus(signal)]
    async fn closed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

impl CaptureSessionFace {
    fn ask(&self, header: &Header<'_>, request: CaptureRequest) -> fdo::Result<()> {
        self.captures.ask(self.id, caller(header), request)
    }
}

/// The path of the session `id`'s object.
pub(super) fn path_of(id: CaptureId) -> String {
    format!("{SESSION_PATH}{}", id.get())
}

/// Where `options` of `Release` put the pointer, if they do.
fn cursor_position(options: &Props) -> fdo::Result<Option<(f64, f64)>> {
    let Some(value) = options.get("cursor_position") else {
        return Ok(None);
    };
    let Value::Structure(point) = &**value else {
        return Err(no_point());
    };
    match point.fields() {
        [Value::F64(x), Value::F64(y)] if x.is_finite() && y.is_finite() => Ok(Some((*x, *y))),
        _ => Err(no_point()),
    }
}

fn no_point() -> fdo::Error {
    fdo::Error::InvalidArgs("cursor_position is no point".into())
}

#[cfg(test)]
mod tests {
    use zbus::zvariant::OwnedValue;

    use super::*;
    use crate::mutter::{CaptureAsked, DisplayState, FakeAnswers, FakeMutterBackend, Zone, Zones};

    const OWNER: Option<&str> = Some(":1.4");

    fn desk(answers: FakeAnswers) -> (Arc<Captures>, Arc<FakeMutterBackend>, CaptureId) {
        let backend = Arc::new(FakeMutterBackend::new(DisplayState::default(), answers));
        let (later, _) = MutterHandle::channel();
        let deadline = Duration::from_millis(200);
        let clipboards = Clipboards::new(Arc::clone(&backend) as _, deadline);
        let captures = Captures::new(Arc::clone(&backend) as _, deadline, later, clipboards);
        let id = captures.open(":1.4", DeviceKinds::ALL).unwrap();
        (captures, backend, id)
    }

    /// A session tells the compositor what its owner asks, and nobody else's wishes.
    #[test]
    fn a_session_answers_its_owner_alone() {
        let (captures, backend, id) = desk(FakeAnswers::Answer);
        captures.ask(id, OWNER, CaptureRequest::Enable(id)).unwrap();
        for stranger in [Some(":1.5"), None] {
            let refused = captures.ask(id, stranger, CaptureRequest::Disable(id));
            assert!(matches!(refused, Err(fdo::Error::AccessDenied(_))));
        }
        let gone = CaptureId(7);
        let refused = captures.ask(gone, OWNER, CaptureRequest::Enable(gone));
        assert!(matches!(refused, Err(fdo::Error::UnknownObject(_))));
        assert_eq!(
            backend.capture_requests(),
            [
                CaptureAsked::Open(id, DeviceKinds::ALL),
                CaptureAsked::Enable(id)
            ]
        );
        assert_ne!(captures.open(":1.4", DeviceKinds::ALL).unwrap(), id);
    }

    #[test]
    fn a_caller_has_so_many_sessions() {
        let (captures, _backend, _) = desk(FakeAnswers::Answer);
        let open = |owner| captures.open(owner, DeviceKinds::ALL);
        for _ in 1..PER_CALLER {
            open(":1.4").unwrap();
        }
        assert!(matches!(open(":1.4"), Err(fdo::Error::LimitsExceeded(_))));
        open(":1.5").unwrap();
    }

    #[test]
    fn the_zones_and_barriers_are_the_compositors_answers() {
        let (captures, backend, id) = desk(FakeAnswers::Answer);
        backend.set_zones(Zones {
            serial: 3,
            zones: vec![Zone {
                x: -100,
                y: 20,
                width: 100,
                height: 50,
            }],
        });
        let zones = async_io::block_on(captures.zones(id, OWNER));
        assert_eq!(zones.unwrap(), (3, vec![(100, 50, -100, 20)]));
        let line = (-100, 20, -100, 69);
        let add = |serial| async_io::block_on(captures.add_barrier(id, OWNER, serial, line));
        assert_eq!(add(3).unwrap(), 1);
        assert!(matches!(add(2), Err(fdo::Error::Failed(_))));
    }

    /// A compositor that does not answer is not waited for longer than the deadline.
    #[test]
    fn a_silent_compositor_refuses() {
        for answers in [FakeAnswers::Never, FakeAnswers::Drop] {
            let (captures, _backend, id) = desk(answers);
            assert!(async_io::block_on(captures.zones(id, OWNER)).is_err());
        }
    }

    #[test]
    fn the_pointer_comes_back_to_a_finite_point() {
        let options = |value: Value<'static>| -> Props {
            let value = OwnedValue::try_from(value).unwrap();
            [("cursor_position".to_owned(), value)].into()
        };
        let read = |value| cursor_position(&options(value));
        assert_eq!(cursor_position(&Props::new()).unwrap(), None);
        assert_eq!(read(Value::from((1.5, -2.0))).unwrap(), Some((1.5, -2.0)));
        for wrong in [
            Value::from((f64::NAN, 0.0)),
            Value::from((1_u32, 2_u32)),
            Value::from(4.0),
        ] {
            assert!(matches!(read(wrong), Err(fdo::Error::InvalidArgs(_))));
        }
    }
}
