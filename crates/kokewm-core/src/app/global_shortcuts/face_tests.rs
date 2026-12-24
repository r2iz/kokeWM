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
use zbus::zvariant::{ObjectPath, Value};

use super::portal_app::{DESKTOP, DESKTOP_PATH, PortalApp, PortalBus, Props, Told};
use crate::testkit::daemons::{BusKind, PrivateBus};
use crate::testkit::sandbox::Sandbox;

const TIMEOUT: Duration = Duration::from_secs(10);
/// How long nothing is waited for.
const QUIET: Duration = Duration::from_millis(300);
const BACKEND: &str = "org.freedesktop.impl.portal.desktop.kokewm";
const IMPL: &str = "org.freedesktop.impl.portal.GlobalShortcuts";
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

/// A client of the bus that hears every signal the bus lets it hear learns nothing of a
/// press, and a call from another than the frontend is refused.
#[test]
fn only_the_frontend_is_answered_and_told() {
    let Some(bus) = PortalBus::start("gs-only", &[TALK]) else {
        return;
    };
    let served = serve(bus.address());
    let talk = PortalApp::register(&bus, TALK);
    let session = talk.create_session().expect("a session");
    talk.bind(&session, &[("talk", "Push to talk", None)])
        .expect("bound");
    let id = served.backend.bound()[0].session;

    let nosy = bus.connect();
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(IMPL)
        .expect("an interface")
        .build();
    let signals =
        zbus::blocking::MessageIterator::for_match_rule(rule, &nosy, None).expect("a match rule");
    let (heard_tx, heard) = mpsc::channel();
    std::thread::spawn(move || {
        for message in signals.flatten() {
            let _ = heard_tx.send(message.header().member().map(ToString::to_string));
        }
    });
    served.handle.activated(id, "talk".into(), 1);
    assert_eq!(talk.told(), Told::Activated("talk".into(), 1));
    assert!(
        heard.recv_timeout(QUIET).is_err(),
        "a signal for the frontend"
    );

    let options = HashMap::<&str, Value<'_>>::new;
    let path = |p: &'static str| ObjectPath::try_from(p).expect("a path");
    let mine = "/org/freedesktop/portal/desktop/session/1_1/mine";
    let request = path("/org/freedesktop/portal/desktop/request/1_1/r");
    let call = |member: &str, body: &dyn Fn() -> zbus::Result<zbus::Message>| match body() {
        Err(zbus::Error::MethodError(name, _, _)) => name.to_string(),
        other => panic!("{member} is answered: {other:?}"),
    };
    let denied = "org.freedesktop.DBus.Error.AccessDenied";
    let to = |member: &'static str| (Some(BACKEND), DESKTOP_PATH, Some(IMPL), member);
    let created = call("CreateSession", &|| {
        let (name, at, interface, member) = to("CreateSession");
        nosy.call_method(
            name,
            at,
            interface,
            member,
            &(&request, path(mine), TALK, options()),
        )
    });
    assert_eq!(created, denied);
    let listed = call("ListShortcuts", &|| {
        let (name, at, interface, member) = to("ListShortcuts");
        nosy.call_method(name, at, interface, member, &(&request, &session))
    });
    assert_eq!(listed, denied);
    let closed = call("Close", &|| {
        nosy.call_method(
            Some(BACKEND),
            &session,
            Some("org.freedesktop.impl.portal.Session"),
            "Close",
            &(),
        )
    });
    assert_eq!(closed, denied);
    assert_eq!(served.backend.closed_sessions(), [] as [SessionId; 0]);
}

/// A stand-in for the frontend: a client of the bus that has its name and calls the backend
/// as it does.
struct Frontend(zbus::blocking::Connection);

impl Frontend {
    fn start(address: &BusAddress) -> Self {
        let conn = connect(address);
        conn.request_name(DESKTOP).expect("the frontend's name");
        Self(conn)
    }

    fn session(name: &str) -> ObjectPath<'_> {
        let path = format!("/org/freedesktop/portal/desktop/session/1_1/{name}");
        ObjectPath::try_from(path).expect("a path")
    }

    /// The response to `member`, called with `body`.
    fn call<B>(&self, member: &str, body: &B) -> u32
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        let reply = (self.0)
            .call_method(Some(BACKEND), DESKTOP_PATH, Some(IMPL), member, body)
            .unwrap_or_else(|e| panic!("{member}: {e}"));
        let (response, _): (u32, Props) = reply.body().deserialize().expect("(ua{sv})");
        response
    }

    /// Makes the session `name` and binds `talk` to it: the response to the binding.
    fn bind(&self, name: &str) -> u32 {
        let request =
            ObjectPath::try_from("/org/freedesktop/portal/desktop/request/1_1/r").expect("a path");
        let options = HashMap::<&str, Value<'_>>::new;
        let session = Self::session(name);
        let created = self.call("CreateSession", &(&request, &session, TALK, options()));
        assert_eq!(created, 0);
        let shortcuts = vec![("talk", options())];
        let body = (&request, &session, shortcuts, "", options());
        self.call("BindShortcuts", &body)
    }
}

fn connect(address: &BusAddress) -> zbus::blocking::Connection {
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
