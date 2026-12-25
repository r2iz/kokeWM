// SPDX-License-Identifier: GPL-3.0-or-later
//! koke-dbus's GlobalShortcuts face behind the real xdg-desktop-portal, on a private bus:
//! what the frontend asks of the backend and what of the backend's signals reaches an
//! application (ADR-037).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use koke_dbus::mutter::{DisplayState, FakeAnswers, FakeMutterBackend, MutterHandle};
use koke_dbus::shortcuts::{
    BindRequest, BoundShortcut, FakeShortcutsBackend, GlobalShortcuts, SessionId, ShortcutsBackend,
    ShortcutsHandle,
};
use koke_dbus::{Answer, BusAddress, DbusConfig, DbusEvent, DbusService, Face, Faces, Reply};
use zbus::blocking::Connection;
use zbus::zvariant::{ObjectPath, Value};

use super::portal_app::{DESKTOP, DESKTOP_PATH, PortalApp, PortalBus, Props, Told};
use crate::testkit::daemons::{BusKind, PrivateBus};
use crate::testkit::sandbox::Sandbox;

const TIMEOUT: Duration = Duration::from_secs(10);
/// How long nothing is waited for.
const QUIET: Duration = Duration::from_millis(300);
const BACKEND: &str = "org.freedesktop.impl.portal.desktop.kokewm";
const IMPL: &str = "org.freedesktop.impl.portal.GlobalShortcuts";
/// Where the frontend puts its sessions.
const SESSIONS: &str = "/org/freedesktop/portal/desktop/session";
const TALK: &str = "org.example.Talk";
const OTHER: &str = "org.example.Other";

struct Served<B> {
    backend: Arc<B>,
    handle: ShortcutsHandle,
    service: (DbusService, MutterHandle),
}

/// The GlobalShortcuts face on the bus at `address`, once it is published.
fn serve(address: BusAddress) -> Served<FakeShortcutsBackend> {
    let config = DbusConfig::new(Some(address), Faces::none().with(Face::GlobalShortcuts));
    serve_with(config, FakeShortcutsBackend::default())
}

fn serve_with<B: ShortcutsBackend + 'static>(config: DbusConfig, backend: B) -> Served<B> {
    let (served, events) = launch(config, backend);
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));
    served
}

/// The D-Bus thread of `config`, and what it tells of its faces.
fn launch<B: ShortcutsBackend + 'static>(
    config: DbusConfig,
    backend: B,
) -> (Served<B>, mpsc::Receiver<DbusEvent>) {
    let backend = Arc::new(backend);
    let (shortcuts, handle) = GlobalShortcuts::new(Arc::clone(&backend) as Arc<_>);
    let (events_tx, events) = mpsc::channel();
    let mutter = FakeMutterBackend::new(DisplayState::default(), FakeAnswers::Answer);
    let service = DbusService::start_with_shortcuts(
        config,
        Arc::new(mutter),
        shortcuts,
        move |event| {
            let _ = events_tx.send(event);
        },
        |_| {},
    )
    .expect("the D-Bus thread");
    let served = Served {
        backend,
        handle,
        service,
    };
    (served, events)
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("not in time: {what}");
}

/// The contract with the frontend that no fake can show: a session, its shortcuts (one
/// without keys among them), their listing and configuration (the frontend's version 2),
/// the signals sent to the frontend alone, and the session's end.
#[test]
fn an_application_binds_hears_and_closes_through_the_real_frontend() {
    let Some(bus) = PortalBus::start("gs-face", &[TALK, OTHER]) else {
        return;
    };
    let served = serve(bus.address());
    let talk = PortalApp::register(&bus, TALK);
    let other = PortalApp::register(&bus, OTHER);

    let session = talk.create_session().expect("a session");
    assert_eq!(talk.list(&session), Ok(vec![]), "nothing is bound yet");
    let bound = talk.bind(
        &session,
        &[
            ("talk", "Push to talk", Some("CTRL+ALT+t")),
            ("mute", "Mute", None),
        ],
    );
    let keys = vec![
        ("talk".to_owned(), "CTRL+ALT+t".to_owned()),
        ("mute".to_owned(), String::new()),
    ];
    assert_eq!(bound, Ok(keys.clone()));
    assert_eq!(talk.list(&session), Ok(keys));

    let request = served.backend.bound().remove(0);
    assert_eq!(request.app_id, TALK);
    assert_eq!(request.shortcuts[0].description, "Push to talk");
    let id = request.session;

    talk.configure(&session).expect("the frontend's version 2");
    wait_until("ConfigureShortcuts", || served.backend.configured() == [id]);

    let others = other.create_session().expect("a session");
    other
        .bind(&others, &[("talk", "Its own", None)])
        .expect("bound");
    served.handle.activated(id, "talk".into(), 1234);
    served.handle.deactivated(id, "talk".into(), 1300);
    assert_eq!(talk.told(), Told::Activated("talk".into(), 1234));
    assert_eq!(talk.told(), Told::Deactivated("talk".into(), 1300));
    let changed = BoundShortcut {
        id: "talk".into(),
        description: "Push to talk".into(),
        trigger: "F13".into(),
    };
    served.handle.changed(id, vec![changed]);
    assert_eq!(
        talk.told(),
        Told::Changed(vec![("talk".into(), "F13".into())])
    );
    other.told_nothing(QUIET);

    talk.close(&session);
    wait_until("the session's Close", || {
        served.backend.closed_sessions() == [id]
    });
    served.handle.activated(id, "talk".into(), 1400);
    talk.told_nothing(QUIET);

    // An application that leaves the bus.
    let others = served.backend.bound()[1].session;
    other.leave();
    wait_until("the session of an application that went", || {
        served.backend.closed_sessions() == [id, others]
    });
    drop(served.service);
}

/// A stand-in for the frontend: a client of the bus that has its name and calls the backend
/// as it does.
struct Frontend(Connection);

impl Frontend {
    fn start(address: &BusAddress) -> Self {
        let conn = connect(address);
        conn.request_name(DESKTOP).expect("the frontend's name");
        Self(conn)
    }

    /// Makes the session `name` and binds `talk` to it: the response to the binding.
    fn bind(&self, name: &str) -> u32 {
        assert_eq!(create(&self.0, name), Ok(0));
        bind(&self.0, name).expect("an answer")
    }
}

/// The path of the session `name`.
fn session(name: &str) -> ObjectPath<'static> {
    ObjectPath::try_from(format!("{SESSIONS}/1_1/{name}")).expect("a path")
}

/// The response to `member`, called with `body` from `conn`, or the name of its error.
fn call<B>(conn: &Connection, member: &str, body: &B) -> Result<u32, String>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    let reply = named(conn.call_method(Some(BACKEND), DESKTOP_PATH, Some(IMPL), member, body))?;
    let response: Result<(u32, Props), _> = reply.body().deserialize();
    // ConfigureShortcuts answers with nothing.
    Ok(response.map_or(0, |(response, _)| response))
}

fn named(reply: zbus::Result<zbus::Message>) -> Result<zbus::Message, String> {
    reply.map_err(|e| match e {
        zbus::Error::MethodError(name, _, _) => name.to_string(),
        other => panic!("no answer: {other}"),
    })
}

fn options() -> HashMap<&'static str, Value<'static>> {
    HashMap::new()
}

fn request() -> ObjectPath<'static> {
    ObjectPath::try_from("/org/freedesktop/portal/desktop/request/1_1/r").expect("a path")
}

fn create(conn: &Connection, name: &str) -> Result<u32, String> {
    let body = (request(), session(name), TALK, options());
    call(conn, "CreateSession", &body)
}

fn bind(conn: &Connection, name: &str) -> Result<u32, String> {
    let body = (
        request(),
        session(name),
        vec![("talk", options())],
        "",
        options(),
    );
    call(conn, "BindShortcuts", &body)
}

fn close(conn: &Connection, name: &str) -> Result<(), String> {
    let interface = Some("org.freedesktop.impl.portal.Session");
    named(conn.call_method(Some(BACKEND), session(name), interface, "Close", &())).map(drop)
}

/// The signals of `interface` that `conn` gets from now on: their names.
fn signals(conn: &Connection, interface: &'static str) -> mpsc::Receiver<String> {
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(interface)
        .expect("an interface")
        .build();
    let signals =
        zbus::blocking::MessageIterator::for_match_rule(rule, conn, None).expect("a match rule");
    let (heard_tx, heard) = mpsc::channel();
    std::thread::spawn(move || {
        for message in signals.flatten() {
            let member = message.header().member().expect("a signal").to_string();
            let _ = heard_tx.send(member);
        }
    });
    heard
}

/// Another client of the bus is refused every call, and hears nothing of a press though it
/// asks for every signal.
#[test]
fn only_the_frontend_is_answered_and_told() {
    let sandbox = Sandbox::for_test("gs-only").expect("a sandbox");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let address = BusAddress::parse(bus.address().to_str().expect("UTF-8")).expect("a path");
    let served = serve(address.clone());
    let frontend = Frontend::start(&address);
    assert_eq!(frontend.bind("a"), 0);
    let id = served.backend.bound()[0].session;

    let nosy = connect(&address);
    let (told, heard) = (signals(&frontend.0, IMPL), signals(&nosy, IMPL));
    served.handle.activated(id, "talk".into(), 1);
    served.handle.deactivated(id, "talk".into(), 2);
    assert_eq!(told.recv_timeout(TIMEOUT).as_deref(), Ok("Activated"));
    assert_eq!(told.recv_timeout(TIMEOUT).as_deref(), Ok("Deactivated"));
    assert!(heard.recv_timeout(QUIET).is_err(), "it is the frontend's");

    let denied = Err("org.freedesktop.DBus.Error.AccessDenied".to_owned());
    assert_eq!(create(&nosy, "mine"), denied);
    assert_eq!(bind(&nosy, "a"), denied);
    let listed = call(&nosy, "ListShortcuts", &(request(), session("a")));
    assert_eq!(listed, denied);
    let configure = (session("a"), "", options());
    assert_eq!(call(&nosy, "ConfigureShortcuts", &configure), denied);
    assert_eq!(close(&nosy, "a").map(|()| 0), denied);
    assert_eq!(served.backend.bound().len(), 1);
    assert_eq!(served.backend.configured(), [] as [SessionId; 0]);
    assert_eq!(served.backend.closed_sessions(), [] as [SessionId; 0]);

    assert_eq!(call(&frontend.0, "ConfigureShortcuts", &configure), Ok(0));
    assert_eq!(close(&frontend.0, "a"), Ok(()));
}

/// The frontend puts a session whose token is in use below the one that has it. That one's
/// end takes neither the other's object nor its shortcuts, and once both closed nothing of
/// theirs stays on the bus.
#[test]
fn a_session_below_another_outlives_it() {
    let sandbox = Sandbox::for_test("gs-below").expect("a sandbox");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let address = BusAddress::parse(bus.address().to_str().expect("UTF-8")).expect("a path");
    let served = serve(address.clone());
    let frontend = Frontend::start(&address);
    let nodes = || {
        let introspectable = Some("org.freedesktop.DBus.Introspectable");
        let reply = (frontend.0)
            .call_method(Some(BACKEND), SESSIONS, introspectable, "Introspect", &())
            .expect("an answer");
        reply.body().deserialize::<String>().expect("XML")
    };
    for names in [["tok", "tok/7"], ["tok/7", "tok"]] {
        let before = served.backend.closed_sessions().len();
        assert_eq!(frontend.bind("tok"), 0);
        assert_eq!(frontend.bind("tok/7"), 0);
        assert!(nodes().contains("1_1"), "{}", nodes());
        assert_eq!(close(&frontend.0, names[0]), Ok(()));
        // The object of the first goes, or not, after its answer.
        std::thread::sleep(QUIET);
        assert_eq!(close(&frontend.0, names[1]), Ok(()), "{names:?}");
        assert_eq!(served.backend.closed_sessions().len(), before + 2);
        wait_until("their nodes", || !nodes().contains("1_1"));
    }
}

/// Sessions that were left before they were made, which nobody closes, do not shut their
/// application out: the oldest unused one goes, and the frontend is told.
#[test]
fn unused_sessions_make_room_for_new_ones() {
    let sandbox = Sandbox::for_test("gs-room").expect("a sandbox");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let address = BusAddress::parse(bus.address().to_str().expect("UTF-8")).expect("a path");
    let served = serve(address.clone());
    let frontend = Frontend::start(&address);
    let told = signals(&frontend.0, "org.freedesktop.impl.portal.Session");
    let made: Vec<_> = (0..17)
        .map(|n| create(&frontend.0, &format!("s{n}")))
        .collect();
    assert_eq!(made, vec![Ok(0); 17]);
    assert_eq!(told.recv_timeout(TIMEOUT).as_deref(), Ok("Closed"));
    assert_eq!(served.backend.closed_sessions().len(), 1);
    assert_eq!(bind(&frontend.0, "s16"), Ok(0));
    assert!(bind(&frontend.0, "s0").is_err(), "it went");
}

fn connect(address: &BusAddress) -> Connection {
    zbus::blocking::connection::Builder::address(address.as_str())
        .expect("an address")
        .build()
        .expect("a connection")
}

/// The sessions of a frontend that restarts, and of one whose bus goes, close: their keys
/// would be taken for nobody.
#[test]
fn the_sessions_end_with_their_frontend_and_with_the_bus() {
    let sandbox = Sandbox::for_test("gs-gone").expect("a sandbox");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let address = BusAddress::parse(bus.address().to_str().expect("UTF-8")).expect("a path");
    let served = serve(address.clone());
    let sessions = || -> Vec<_> { served.backend.bound().iter().map(|r| r.session).collect() };

    let first = Frontend::start(&address);
    assert_eq!(first.bind("a"), 0);
    first.0.close().expect("the frontend goes");
    wait_until("the sessions of the frontend that went", || {
        served.backend.closed_sessions() == sessions()
    });

    let second = Frontend::start(&address);
    assert_eq!(second.bind("a"), 0, "the path is free again");
    assert_eq!(sessions().len(), 2);
    assert!(served.handle.is_served());
    drop(bus);
    wait_until("the sessions of the bus that went", || {
        served.backend.closed_sessions() == sessions() && !served.handle.is_served()
    });
}

/// The compositor can tell that nobody asks through the portal (`kokectl shortcuts list` says
/// so): its face is not asked for, or another process has its name.
#[test]
fn a_portal_that_is_not_published_is_not_served() {
    let sandbox = Sandbox::for_test("gs-taken").expect("a sandbox");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let address = BusAddress::parse(bus.address().to_str().expect("UTF-8")).expect("a path");
    let not_asked = DbusConfig::new(Some(address.clone()), Faces::none());
    let served = serve_with(not_asked, FakeShortcutsBackend::default());
    assert!(!served.handle.is_served());

    let other = connect(&address);
    other.request_name(BACKEND).expect("the backend's name");
    let taken = DbusConfig::new(Some(address), Faces::none().with(Face::GlobalShortcuts));
    let (served, events) = launch(taken, FakeShortcutsBackend::default());
    let lost = events.recv_timeout(TIMEOUT);
    assert_eq!(lost, Ok(DbusEvent::NameLost(BACKEND)));
    wait_until("the shortcuts let go", || !served.handle.is_served());
}

/// A compositor that never answers, and hears of the sessions that close.
#[derive(Default)]
struct Silent {
    unanswered: Mutex<Vec<Answer<Vec<BoundShortcut>>>>,
    closed: Mutex<Vec<SessionId>>,
}

impl ShortcutsBackend for Silent {
    fn bind(&self, request: BindRequest) -> Reply<Vec<BoundShortcut>> {
        self.shortcuts(request.session)
    }

    fn shortcuts(&self, _: SessionId) -> Reply<Vec<BoundShortcut>> {
        let (answer, reply) = Reply::channel();
        self.unanswered.lock().expect("the answers").push(answer);
        reply
    }

    fn configure(&self, _: SessionId) {}

    fn closed(&self, session: SessionId) {
        self.closed.lock().expect("the sessions").push(session);
    }
}

/// The application is told that nothing is bound, and so is the compositor, which may bind
/// it late.
#[test]
fn a_binding_the_compositor_does_not_answer_in_time_is_taken_back() {
    let sandbox = Sandbox::for_test("gs-late").expect("a sandbox");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let address = BusAddress::parse(bus.address().to_str().expect("UTF-8")).expect("a path");
    let faces = Faces::none().with(Face::GlobalShortcuts);
    let config = DbusConfig::new(Some(address.clone()), faces);
    let served = serve_with(
        config.with_answer_deadline(Duration::from_millis(50)),
        Silent::default(),
    );
    let frontend = Frontend::start(&address);
    assert_eq!(frontend.bind("a"), 2, "it ended in another way");
    assert_eq!(served.backend.closed.lock().expect("the sessions").len(), 1);
}

/// Without the compositor's shortcuts, the backend's name is not taken: the frontend would
/// find a backend that knows nothing.
#[test]
fn without_shortcuts_the_backends_name_is_not_taken() {
    let sandbox = Sandbox::for_test("gs-none").expect("a sandbox");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let address = BusAddress::parse(bus.address().to_str().expect("UTF-8")).expect("a path");
    let (events_tx, events) = mpsc::channel();
    let faces = Faces::none()
        .with(Face::Introspect)
        .with(Face::GlobalShortcuts);
    let mutter = FakeMutterBackend::new(DisplayState::default(), FakeAnswers::Answer);
    let _service = DbusService::start(
        DbusConfig::new(Some(address.clone()), faces),
        Arc::new(mutter),
        move |event| {
            let _ = events_tx.send(event);
        },
        |_| {},
    )
    .expect("the D-Bus thread");
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));
    let conn = connect(&address);
    let bus = zbus::blocking::fdo::DBusProxy::new(&conn).expect("the bus");
    let has = |name: &str| {
        bus.name_has_owner(name.try_into().expect("a name"))
            .expect("an answer")
    };
    assert!(has("org.gnome.Shell.Introspect"));
    assert!(!has(BACKEND));
}
