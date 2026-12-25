// SPDX-License-Identifier: GPL-3.0-or-later
//! ADR-042 on a private session bus: the RemoteDesktop face, the app's sessions and a window
//! under them, called as xdg-desktop-portal-gnome calls them.

use std::fs::File;
use std::io::Write as _;

use reis::event::DeviceCapability;
use zbus::blocking::{Connection, MessageIterator, fdo::PropertiesProxy};
use zbus::zvariant::{OwnedFd, OwnedObjectPath, Str, Value};

use super::*;
use crate::app::census_keys::{EI_CONNECTIONS, REMOTE_DESKTOPS};
use crate::app::ei_connections::EiConnectionId;
use crate::testkit::client::SeatEvent;
use crate::testkit::ei_client::EiClient;
use crate::testkit::fake_cast_stream::FakeCastStreams;
use crate::testkit::input_codes::{KEY_A, KEY_B};
use crate::testkit::pipe::read_all;

pub(super) const REMOTE_DESKTOP: &str = "org.gnome.Mutter.RemoteDesktop";
const REMOTE_DESKTOP_PATH: &str = "/org/gnome/Mutter/RemoteDesktop";
const REMOTE_SESSION: &str = "org.gnome.Mutter.RemoteDesktop.Session";
const CLIPBOARD: &str = "org.gnome.Mutter.Clipboard";
const TEXT: &str = "text/plain;charset=utf-8";

pub(super) const ACCESS_DENIED: &str = "org.freedesktop.DBus.Error.AccessDenied";

/// A window on the compositor, the faces on a private bus, and the portal backend there.
pub(super) struct Desk {
    pub(super) fixture: Fixture,
    app: TestClient,
    event_loop: EventLoop<'static, Fixture>,
    pub(super) portal: Connection,
    // Dropped in this order: the service leaves the bus before the bus ends.
    _service: DbusService,
    pub(super) bus: PrivateBus,
    _sandbox: Sandbox,
}

impl Desk {
    pub(super) fn new(test: &str) -> Self {
        let sandbox = sandbox(test);
        let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let (event_loop, backend) = main_loop();
        let (service, handle, events) = start(address(&bus), backend);
        fixture.state_mut().link_portal(handle);
        assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));
        let mut app = fixture.connect().expect("a client");
        fixture.map_toplevel(&mut app).expect("a mapped toplevel");
        fixture.pointer_at(10.0, 10.0);
        let portal = Client::connect(&address(&bus)).unwrap().conn;
        portal.request_name(PORTAL_BACKEND).unwrap();
        let mut desk = Self {
            fixture,
            app,
            event_loop,
            portal,
            _service: service,
            bus,
            _sandbox: sandbox,
        };
        desk.keys();
        desk
    }

    /// Runs `call` elsewhere while the main loop answers the faces.
    pub(super) fn during<T: Send>(&mut self, call: impl FnOnce() -> T + Send) -> T {
        thread::scope(|scope| {
            let call = scope.spawn(call);
            pump_until(&mut self.event_loop, &mut self.fixture, |_| {
                call.is_finished()
            });
            let answer = call.join().expect("the call");
            // What it asked for without an answer waits still.
            let now = Some(Duration::ZERO);
            let dispatched = self.event_loop.dispatch(now, &mut self.fixture);
            dispatched.expect("a dispatch");
            answer
        })
    }

    /// Lets the main loop run until `done`.
    pub(super) fn until(&mut self, done: impl FnMut(&mut Fixture) -> bool) {
        pump_until(&mut self.event_loop, &mut self.fixture, done);
    }

    /// A call of the session at `path` by the portal backend.
    fn call<B>(&mut self, path: &str, method: &str, body: &B) -> zbus::Result<zbus::Message>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType + Sync,
    {
        let portal = self.portal.clone();
        self.during(move || call(&portal, path, REMOTE_SESSION, method, body))
    }

    /// A call of the clipboard of `service`'s session at `path` by the portal backend.
    pub(super) fn clipboard<B>(
        &mut self,
        (service, path): (&str, &str),
        method: &str,
        body: &B,
    ) -> zbus::Result<zbus::Message>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType + Sync,
    {
        let portal = self.portal.clone();
        self.during(move || portal.call_method(Some(service), path, Some(CLIPBOARD), method, body))
    }

    /// The clipboard of `service`'s running session at `path`, not enabled yet: it is the
    /// session's owner's alone and once it is enabled, the session reads what the window
    /// copied, and the window pastes what the session offers.
    pub(super) fn clipboard_goes_both_ways(&mut self, service: &str, path: &str) {
        let of = (service, path);
        let by_session = |told: &zbus::Message| {
            let (options,): (Props,) = told.body().deserialize().unwrap();
            bool::try_from(&options["session-is-owner"]).unwrap()
        };
        let pipe = |answer: zbus::Result<zbus::Message>| {
            let fd: OwnedFd = answer.expect("a pipe").body().deserialize().unwrap();
            std::os::fd::OwnedFd::from(fd)
        };
        self.app.create_data_device().unwrap();
        let owners = self.signals(path, CLIPBOARD, "SelectionOwnerChanged");
        let transfers = self.signals(path, CLIPBOARD, "SelectionTransfer");
        let types = OwnedValue::try_from(Value::from(vec![TEXT])).unwrap();
        let offer: Props = [("mime-types".to_owned(), types)].into();
        let early = self.clipboard(of, "SetSelection", &(&offer,));
        assert_eq!(error_name(early), ACCESS_DENIED);
        let other = Client::connect(&address(&self.bus)).unwrap().conn;
        let enable = (Props::new(),);
        let stranger = other.call_method(Some(service), path, Some(CLIPBOARD), "Enable", &enable);
        assert_eq!(error_name(stranger), ACCESS_DENIED);

        self.clipboard(of, "Enable", &enable).expect("enabled");
        self.app.set_selection(TEXT, b"copied here").unwrap();
        self.fixture.roundtrip(&mut self.app).unwrap();
        assert!(!by_session(&self.next(&owners)));
        let from = pipe(self.clipboard(of, "SelectionRead", &(TEXT,)));
        self.fixture.roundtrip(&mut self.app).unwrap();
        assert_eq!(read_all(from, TIMEOUT), "copied here");

        self.clipboard(of, "SetSelection", &(&offer,))
            .expect("offered");
        assert!(by_session(&self.next(&owners)));
        self.fixture.roundtrip(&mut self.app).unwrap();
        let pasted = self.app.receive_selection(TEXT).unwrap();
        self.fixture.roundtrip(&mut self.app).unwrap();
        let asked = self.next(&transfers);
        let (mime_type, serial): (String, u32) = asked.body().deserialize().unwrap();
        assert_eq!(mime_type, TEXT);
        let into = pipe(self.clipboard(of, "SelectionWrite", &(serial,)));
        File::from(into).write_all(b"copied far away").unwrap();
        assert_eq!(read_all(pasted, TIMEOUT), "copied far away");
    }

    /// Kills the bus, which tells nobody of the callers' going.
    pub(super) fn kill_bus(&self) {
        let daemon = nix::unistd::Pid::from_raw(i32::try_from(self.bus.pid()).expect("a pid"));
        nix::sys::signal::kill(daemon, nix::sys::signal::Signal::SIGKILL).expect("killed");
    }

    /// A new session, not started.
    fn create(&mut self) -> String {
        create(&self.portal).expect("a session")
    }

    /// The program's end of a socket of the session at `path`, its devices offered, and what
    /// the loop knows the socket by.
    fn connect(&mut self, path: &str) -> (EiConnectionId, EiClient) {
        let types: Props = [("device-types".to_owned(), OwnedValue::from(7_u32))].into();
        let answer = self.call(path, "ConnectToEIS", &(types,));
        let socket: OwnedFd = answer.expect("a socket").body().deserialize().unwrap();
        let (id, _) = self.fixture.state_mut().take_ei_watches().remove(0);
        let mut client = EiClient::sender(socket.into());
        assert!(self.pump(id, &mut client));
        (id, client)
    }

    /// Lets both ends of `client`'s socket take in all there is; false once it is closed.
    pub(super) fn pump(&mut self, id: EiConnectionId, client: &mut EiClient) -> bool {
        let mut up = true;
        for _ in 0..8 {
            up &= client.pump();
            self.fixture.state_mut().dispatch_ei(id);
        }
        up
    }

    /// The keys the window got since the last call.
    pub(super) fn keys(&mut self) -> Vec<(u32, bool)> {
        self.fixture.roundtrip(&mut self.app).expect("settled");
        let key = |event| match event {
            SeatEvent::Key { key, pressed } => Some((key, pressed)),
            _ => None,
        };
        let events = self.app.take_seat_events();
        events.into_iter().filter_map(key).collect()
    }

    /// The signals `member` of `interface` at the session `path`, as the portal hears them.
    pub(super) fn signals(
        &self,
        path: &str,
        interface: &str,
        member: &str,
    ) -> mpsc::Receiver<zbus::Message> {
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(interface)
            .unwrap()
            .member(member)
            .unwrap()
            .path(path)
            .unwrap()
            .build()
            .to_owned();
        let heard = MessageIterator::for_match_rule(rule, &self.portal, None).unwrap();
        let (tell, signals) = mpsc::channel();
        thread::spawn(move || heard.map_while(Result::ok).try_for_each(|m| tell.send(m)));
        signals
    }

    /// The next of `signals`.
    pub(super) fn next(&mut self, signals: &mpsc::Receiver<zbus::Message>) -> zbus::Message {
        let mut heard = None;
        self.until(|_| {
            heard = heard.take().or_else(|| signals.try_recv().ok());
            heard.is_some()
        });
        heard.unwrap()
    }
}

fn call<B>(
    conn: &Connection,
    path: &str,
    interface: &str,
    method: &str,
    body: &B,
) -> zbus::Result<zbus::Message>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    conn.call_method(Some(REMOTE_DESKTOP), path, Some(interface), method, body)
}

fn create(conn: &Connection) -> zbus::Result<String> {
    let made = call(
        conn,
        REMOTE_DESKTOP_PATH,
        REMOTE_DESKTOP,
        "CreateSession",
        &(),
    )?;
    let path: OwnedObjectPath = made.body().deserialize()?;
    Ok(path.as_str().to_owned())
}

fn property(conn: &Connection, path: &str, interface: &str, name: &str) -> OwnedValue {
    PropertiesProxy::builder(conn)
        .destination(REMOTE_DESKTOP)
        .unwrap()
        .path(path)
        .unwrap()
        .build()
        .unwrap()
        .get(interface.try_into().unwrap(), name)
        .unwrap()
}

/// From `CreateSession` to `Closed`: only the portal backend gets a session, which takes
/// inputs once it started, from its owner alone; the keys reach the window, and go up at
/// `Stop`.
#[test]
fn a_programs_keys_reach_the_window_through_the_face() {
    let mut desk = Desk::new("rd");
    let other = Client::connect(&address(&desk.bus)).unwrap().conn;
    assert_eq!(error_name(create(&other)), ACCESS_DENIED);
    let types = property(
        &desk.portal,
        REMOTE_DESKTOP_PATH,
        REMOTE_DESKTOP,
        "SupportedDeviceTypes",
    );
    assert_eq!(u32::try_from(types), Ok(3), "a keyboard and a pointer");

    let session = desk.create();
    let early = desk.call(&session, "NotifyKeyboardKeycode", &(KEY_A, true));
    assert_eq!(error_name(early), "org.freedesktop.DBus.Error.Failed");
    desk.call(&session, "Start", &()).expect("started");
    assert_eq!(desk.fixture.census().count(REMOTE_DESKTOPS), 1);
    assert!(desk.fixture.state().remotely_controlled());

    let press = (KEY_A, true);
    let stranger = call(
        &other,
        &session,
        REMOTE_SESSION,
        "NotifyKeyboardKeycode",
        &press,
    );
    assert_eq!(error_name(stranger), ACCESS_DENIED);
    desk.call(&session, "NotifyKeyboardKeycode", &press)
        .expect("a press");
    assert_eq!(desk.keys(), [press]);
    let touch = desk.call(&session, "NotifyTouchUp", &(0_u32,));
    assert_eq!(error_name(touch), "org.freedesktop.DBus.Error.NotSupported");

    let closed = desk.signals(&session, REMOTE_SESSION, "Closed");
    desk.call(&session, "Stop", &()).expect("stopped");
    desk.next(&closed);
    assert!(!desk.fixture.state().remotely_controlled());
    assert_eq!(desk.keys(), [(KEY_A, false)]);
    assert_eq!(desk.fixture.census().count(REMOTE_DESKTOPS), 0);
    let gone = desk.call(&session, "NotifyKeyboardKeycode", &press);
    assert_eq!(error_name(gone), "org.freedesktop.DBus.Error.UnknownObject");
}

/// The socket of `ConnectToEIS` drives the window; the portal backend leaving the bus ends
/// it, and what it held goes up.
#[test]
fn an_ei_socket_from_the_face_ends_with_its_caller() {
    let mut desk = Desk::new("ei");
    let session = desk.create();
    desk.call(&session, "Start", &()).expect("started");
    let (id, mut client) = desk.connect(&session);
    client.start(DeviceCapability::Keyboard);
    client.key(KEY_B, true);
    assert!(desk.pump(id, &mut client));
    assert_eq!(desk.keys(), [(KEY_B, true)]);

    let portal = Client::connect(&address(&desk.bus)).unwrap().conn;
    drop(std::mem::replace(&mut desk.portal, portal));
    desk.until(|f| !f.state().remotely_controlled());
    assert_eq!(desk.keys(), [(KEY_B, false)]);
    assert_eq!(desk.fixture.census().count(EI_CONNECTIONS), 0);
    assert!(!desk.pump(id, &mut client), "the socket is closed");
}

/// The program going, whose socket is the only one it can have, closes the session.
#[test]
fn a_session_closes_with_its_ei_connection() {
    let mut desk = Desk::new("eig");
    let session = desk.create();
    desk.call(&session, "Start", &()).expect("started");
    let closed = desk.signals(&session, REMOTE_SESSION, "Closed");
    let (id, client) = desk.connect(&session);
    drop(client);
    assert!(!desk.fixture.state_mut().dispatch_ei(id));
    desk.next(&closed);
    let gone = desk.call(&session, "NotifyKeyboardKeycode", &(KEY_A, true));
    assert_eq!(error_name(gone), "org.freedesktop.DBus.Error.UnknownObject");
}

/// The session bus going ends the sessions with their EI sockets: nobody could end them any more.
#[test]
fn the_sessions_end_with_the_session_bus() {
    let mut desk = Desk::new("bus");
    let session = desk.create();
    desk.call(&session, "Start", &()).expect("started");
    let (id, mut client) = desk.connect(&session);
    client.start(DeviceCapability::Keyboard);
    client.key(KEY_B, true);
    assert!(desk.pump(id, &mut client));
    assert_eq!(desk.keys(), [(KEY_B, true)]);

    desk.kill_bus();
    desk.until(|f| !f.state().remotely_controlled());
    assert_eq!(desk.keys(), [(KEY_B, false)]);
    assert!(!desk.pump(id, &mut client), "the socket is closed");
}

/// The clipboard, on the interface xdg-desktop-portal-gnome 51 calls.
#[test]
fn the_clipboard_goes_both_ways_through_the_face() {
    let mut desk = Desk::new("cb");
    let session = desk.create();
    desk.call(&session, "Start", &()).expect("started");
    desk.clipboard_goes_both_ways(REMOTE_DESKTOP, &session);
}

/// A screen cast session made with a remote desktop session's id starts and ends with it,
/// and an absolute motion is in its stream's picture.
#[test]
fn a_screen_cast_goes_with_its_remote_desktop() {
    let mut desk = Desk::new("rc");
    let streams = FakeCastStreams::default();
    let state = desk.fixture.state_mut();
    state.serve_casts(Box::new(streams.clone()));
    let session = desk.create();
    let id = property(&desk.portal, &session, REMOTE_SESSION, "SessionId");
    let id = String::try_from(id).unwrap();

    let make = |id: &str| {
        let id = OwnedValue::from(Str::from(id));
        let properties: Props = [("remote-desktop-session-id".to_owned(), id)].into();
        cast_call(
            &desk.portal,
            SCREEN_CAST_PATH,
            SCREEN_CAST,
            "CreateSession",
            &(properties,),
        )
    };
    assert_eq!(
        error_name(make("nobody's")),
        "org.freedesktop.DBus.Error.InvalidArgs"
    );
    let casts: OwnedObjectPath = make(&id).expect("a session").body().deserialize().unwrap();
    let portal = desk.portal.clone();
    let path = casts.clone();
    let stream: OwnedObjectPath = desk
        .during(move || {
            cast_call(
                &portal,
                path.as_str(),
                CAST_SESSION,
                "RecordMonitor",
                &("fixture-2", Props::new()),
            )
        })
        .expect("a stream")
        .body()
        .deserialize()
        .unwrap();
    let alone = cast_call(&desk.portal, casts.as_str(), CAST_SESSION, "Start", &());
    assert!(alone.is_err(), "the remote desktop session starts it");

    let portal = desk.portal.clone();
    let path = session.clone();
    let started = thread::spawn(move || call(&portal, &path, REMOTE_SESSION, "Start", &()));
    desk.until(|_| !streams.opened().is_empty());
    streams.opened()[0].ready(7);
    desk.until(|f| {
        f.state_mut().dispatch_casts();
        started.is_finished()
    });
    started.join().unwrap().expect("started");

    let to = (stream.as_str(), 30.0, 40.0);
    desk.call(&session, "NotifyPointerMotionAbsolute", &to)
        .expect("a motion");
    let second = desk.fixture.output_ids()[1];
    let corner = desk
        .fixture
        .state()
        .output_frame(second)
        .unwrap()
        .logical_rect()
        .to_f64();
    assert_eq!(
        desk.fixture.state().pointer_location(),
        Point::new(corner.left() + 30.0, corner.top() + 40.0)
    );

    desk.call(&session, "Stop", &()).expect("stopped");
    desk.until(|f| !f.state().remotely_controlled());
    desk.until(|_| streams.opened()[0].dropped());
}
