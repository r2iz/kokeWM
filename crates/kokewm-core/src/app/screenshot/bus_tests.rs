// SPDX-License-Identifier: GPL-3.0-or-later
//! The picks on a private session bus (m6-plan X1): koke-dbus's `Shell.Screenshot` face, the
//! app's backend and the main loop. `InteractiveScreenshot` waits for the user however long
//! they take: Escape answers `(false, "")`, a second pick meanwhile is the call's error, and
//! a caller that leaves the bus withdraws its pick (the compositor is told at once and
//! answers nobody).

use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use calloop::EventLoop;
use calloop::channel::Event;
use koke_dbus::mutter::{MutterHandle, PICK_BUSY, PICK_CANCELLED};
use koke_dbus::{BusAddress, DbusConfig, DbusEvent, DbusService, Faces};
use koke_time::Clock as _;

use crate::app::clock::MonotonicClock;
use crate::app::portal::{PortalBackend, PortalMessage};
use crate::testkit::daemons::{BusKind, PrivateBus};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::KEY_ESC;
use crate::testkit::sandbox::Sandbox;

const TIMEOUT: Duration = Duration::from_secs(10);
/// The faces' answer deadline in these tests: short, so that a pick held past it is quick.
const ANSWER_DEADLINE: Duration = Duration::from_millis(200);
const SCREENSHOT: &str = "org.gnome.Shell.Screenshot";
const SCREENSHOT_PATH: &str = "/org/gnome/Shell/Screenshot";
const PORTAL_BACKEND: &str = "org.freedesktop.impl.portal.desktop.gnome";

fn address(bus: &PrivateBus) -> BusAddress {
    BusAddress::parse(bus.address().to_str().expect("UTF-8")).expect("a unix socket path")
}

/// The main loop whose channel answers the faces' questions from the fixture.
fn main_loop() -> (EventLoop<'static, Fixture>, Arc<PortalBackend>) {
    let event_loop: EventLoop<'static, Fixture> = EventLoop::try_new().expect("a loop");
    let (sender, channel) = calloop::channel::channel();
    event_loop
        .handle()
        .insert_source(channel, |event, _, fixture: &mut Fixture| {
            if let Event::Msg(PortalMessage::Query(query)) = event {
                fixture.state_mut().answer_portal(query);
            }
        })
        .expect("the channel's source");
    (event_loop, Arc::new(PortalBackend::new(sender)))
}

/// The faces on the bus at `address`, answered by `backend` within [`ANSWER_DEADLINE`], once
/// they are published.
fn start(address: BusAddress, backend: Arc<PortalBackend>) -> (DbusService, MutterHandle) {
    let (events_tx, events) = mpsc::channel();
    let (service, handle) = DbusService::start(
        DbusConfig::new(Some(address), Faces::all()).with_answer_deadline(ANSWER_DEADLINE),
        backend,
        move |event| {
            let _ = events_tx.send(event);
        },
        |_| {},
    )
    .expect("the D-Bus thread");
    assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));
    (service, handle)
}

/// The portal backend's connection: it owns the backend's name.
fn portal_backend(address: &BusAddress) -> zbus::blocking::Connection {
    let conn = zbus::blocking::connection::Builder::address(address.as_str())
        .expect("an address")
        .build()
        .expect("a connection");
    conn.request_name(PORTAL_BACKEND).expect("the name");
    conn
}

/// `InteractiveScreenshot` on `conn`: its answer, or the name of its error.
fn interactive(conn: &zbus::blocking::Connection) -> Result<(bool, String), String> {
    call(conn, "InteractiveScreenshot", &())?
        .body()
        .deserialize()
        .map_err(|e| format!("{e}"))
}

/// `SelectArea` on `conn`: its answer, or the name of its error.
fn select_area(conn: &zbus::blocking::Connection) -> Result<(i32, i32, i32, i32), String> {
    call(conn, "SelectArea", &())?
        .body()
        .deserialize()
        .map_err(|e| format!("{e}"))
}

/// `Screenshot(false, false, name)` on `conn`: its answer, or the name of its error.
fn screenshot(conn: &zbus::blocking::Connection, name: &str) -> Result<(bool, String), String> {
    call(conn, "Screenshot", &(false, false, name))?
        .body()
        .deserialize()
        .map_err(|e| format!("{e}"))
}

/// `method` of `Shell.Screenshot` with `body` on `conn`: its reply, or the name of its error.
fn call<B>(
    conn: &zbus::blocking::Connection,
    method: &str,
    body: &B,
) -> Result<zbus::Message, String>
where
    B: serde::ser::Serialize + zbus::zvariant::DynamicType,
{
    conn.call_method(
        Some(SCREENSHOT),
        SCREENSHOT_PATH,
        Some(SCREENSHOT),
        method,
        body,
    )
    .map_err(|e| match e {
        zbus::Error::MethodError(name, _, _) => name.to_string(),
        e => format!("failed: {e}"),
    })
}

/// Runs the loop until `done` holds of the fixture, for at most [`TIMEOUT`].
fn pump_until(
    event_loop: &mut EventLoop<'static, Fixture>,
    fixture: &mut Fixture,
    what: &str,
    done: impl Fn(&mut Fixture) -> bool,
) {
    let start = MonotonicClock.now();
    while !done(fixture) {
        event_loop
            .dispatch(Some(Duration::from_millis(5)), fixture)
            .expect("a dispatch");
        fixture.state_mut().refresh_published();
        assert!(
            MonotonicClock.now().saturating_duration_since(start) < TIMEOUT,
            "{what} did not happen"
        );
    }
}

/// m6-plan 4.6 on the wire: the pick waits for the user past every deadline of the faces
/// (it is held three times the answer deadline);
/// a second one meanwhile is refused (`Failed`: busy) and the first goes on; Escape answers
/// `(false, "")`, the cancel xdg-desktop-portal-gnome passes on.
#[test]
fn an_interactive_screenshot_waits_for_the_user_and_escape_cancels_it() {
    let sandbox = Sandbox::for_test("pick-esc").expect("a sandbox");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let shots = tempfile::tempdir().expect("a directory");
    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .set_screenshot_dir(shots.path().to_owned());
    let (mut event_loop, backend) = main_loop();
    let (service, handle) = start(address(&bus), backend);
    fixture.state_mut().link_portal(handle);

    let conn = portal_backend(&address(&bus));
    let first = {
        let conn = conn.clone();
        thread::spawn(move || interactive(&conn))
    };
    pump_until(&mut event_loop, &mut fixture, "the pick", |f| {
        f.state().screenshot_owns_input()
    });
    let second = {
        let conn = conn.clone();
        thread::spawn(move || interactive(&conn))
    };
    let start = MonotonicClock.now();
    while !second.is_finished() {
        event_loop
            .dispatch(Some(Duration::from_millis(5)), &mut fixture)
            .expect("a dispatch");
        assert!(MonotonicClock.now().saturating_duration_since(start) < TIMEOUT);
    }
    assert_eq!(
        second.join().expect("the second call"),
        Err(PICK_BUSY.to_owned()),
        "busy, as GNOME Shell names it"
    );
    assert!(fixture.state().screenshot_owns_input(), "the first goes on");
    // The user takes longer than the faces' answer deadline (wave 4a audit; koke-dbus's L0
    // `a_pick_waits_past_the_answer_deadline` holds the face itself to it).
    let start = MonotonicClock.now();
    while MonotonicClock.now().saturating_duration_since(start) < ANSWER_DEADLINE * 3 {
        event_loop
            .dispatch(Some(Duration::from_millis(5)), &mut fixture)
            .expect("a dispatch");
    }
    assert!(!first.is_finished(), "the pick waits past the deadline");
    assert!(fixture.state().screenshot_owns_input());

    fixture.key_combo(&[KEY_ESC]);
    let start = MonotonicClock.now();
    while !first.is_finished() {
        event_loop
            .dispatch(Some(Duration::from_millis(5)), &mut fixture)
            .expect("a dispatch");
        assert!(MonotonicClock.now().saturating_duration_since(start) < TIMEOUT);
    }
    assert_eq!(
        first.join().expect("the first call"),
        Ok((false, String::new()))
    );
    assert_eq!(std::fs::read_dir(shots.path()).unwrap().count(), 0);
    drop(service);
}

/// m6-plan 4.6 (PR-21): a caller that leaves the bus while its pick is open withdraws it:
/// the faces see its name go and tell the compositor (`pick_abandoned`), whose pick ends
/// at once, unanswered, with no look of the loop's at the answer.
#[test]
fn a_caller_that_leaves_the_bus_withdraws_its_pick() {
    let sandbox = Sandbox::for_test("pick-gone").expect("a sandbox");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut event_loop, backend) = main_loop();
    let (service, handle) = start(address(&bus), backend);
    fixture.state_mut().link_portal(handle);

    let conn = portal_backend(&address(&bus));
    let call = zbus::Message::method_call(SCREENSHOT_PATH, "InteractiveScreenshot")
        .and_then(|b| b.destination(SCREENSHOT))
        .and_then(|b| b.interface(SCREENSHOT))
        .and_then(|b| b.build(&()))
        .expect("a call");
    conn.send(&call).expect("sent");
    pump_until(&mut event_loop, &mut fixture, "the pick", |f| {
        f.state().screenshot_owns_input()
    });
    conn.close().expect("the caller leaves");
    // The loop's own look at the answer is not run: the faces' word ends it.
    let start = MonotonicClock.now();
    while fixture.state().screenshot_owns_input() {
        event_loop
            .dispatch(Some(Duration::from_millis(5)), &mut fixture)
            .expect("a dispatch");
        assert!(
            MonotonicClock.now().saturating_duration_since(start) < TIMEOUT,
            "the faces did not withdraw the pick"
        );
    }
    drop(service);
}

/// m6-plan X2 on the wire: `SelectArea` answers the area the user drags out, and a cancel is
/// the call's error by GNOME Shell's name (`G_IO_ERROR_CANCELLED`): its answer has no room
/// for one.
#[test]
fn select_area_answers_the_area_and_a_cancel_is_gnome_shells_error() {
    let sandbox = Sandbox::for_test("pick-area").expect("a sandbox");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut event_loop, backend) = main_loop();
    let (service, handle) = start(address(&bus), backend);
    fixture.state_mut().link_portal(handle);
    let conn = portal_backend(&address(&bus));

    let select = |conn: &zbus::blocking::Connection| {
        let conn = conn.clone();
        thread::spawn(move || select_area(&conn))
    };
    let picked = select(&conn);
    pump_until(&mut event_loop, &mut fixture, "the area pick", |f| {
        f.state().screenshot_owns_input()
    });
    fixture.pointer_at(10.0, 20.0);
    fixture.button(crate::testkit::input_codes::BTN_LEFT, true);
    fixture.pointer_at(110.0, 70.0);
    fixture.button(crate::testkit::input_codes::BTN_LEFT, false);
    let start = MonotonicClock.now();
    while !picked.is_finished() {
        event_loop
            .dispatch(Some(Duration::from_millis(5)), &mut fixture)
            .expect("a dispatch");
        assert!(MonotonicClock.now().saturating_duration_since(start) < TIMEOUT);
    }
    assert_eq!(picked.join().expect("the call"), Ok((10, 20, 100, 50)));

    let cancelled = select(&conn);
    pump_until(&mut event_loop, &mut fixture, "the second pick", |f| {
        f.state().screenshot_owns_input()
    });
    fixture.key_combo(&[KEY_ESC]);
    let start = MonotonicClock.now();
    while !cancelled.is_finished() {
        event_loop
            .dispatch(Some(Duration::from_millis(5)), &mut fixture)
            .expect("a dispatch");
        assert!(MonotonicClock.now().saturating_duration_since(start) < TIMEOUT);
    }
    assert_eq!(
        cancelled.join().expect("the call"),
        Err(PICK_CANCELLED.to_owned())
    );
    drop(service);
}

/// Wave 4a's audit (J-4662) asked whether the answer deadline of `Shell.Screenshot` is held
/// off on the faces' thread as the pick's stub's seemed to be: it is not. A screenshot whose
/// outputs never draw (this loop draws no frame) is the call's `TimedOut` once the face's
/// deadline passes, here the 10 s floor of a screenshot's (the faces' own answer deadline is
/// 200 ms: the stub of the audit waited the 10 s too, which is why its 200 ms seemed held
/// off), and not unboundedly later (20 s: the bound leaves room for a loaded parallel run;
/// the wave 4b audit), while the face goes on answering: a `FlashArea` asked meanwhile is
/// answered before the shot.
#[test]
fn a_screenshot_nobody_draws_times_out_at_its_deadline() {
    let sandbox = Sandbox::for_test("shot-deadline").expect("a sandbox");
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[]).expect("a bus");
    let shots = tempfile::tempdir().expect("a directory");
    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .set_screenshot_dir(shots.path().to_owned());
    let (mut event_loop, backend) = main_loop();
    let (service, handle) = start(address(&bus), backend);
    fixture.state_mut().link_portal(handle);
    let conn = portal_backend(&address(&bus));

    let asked = MonotonicClock.now();
    let shot = {
        let conn = conn.clone();
        thread::spawn(move || {
            let answer = screenshot(&conn, "shot");
            (answer, MonotonicClock.now())
        })
    };
    let mut flash = None;
    while !shot.is_finished() {
        event_loop
            .dispatch(Some(Duration::from_millis(5)), &mut fixture)
            .expect("a dispatch");
        let waited = MonotonicClock.now().saturating_duration_since(asked);
        if flash.is_none() && waited >= Duration::from_secs(1) {
            let conn = conn.clone();
            flash = Some(thread::spawn(move || {
                let answer = call(&conn, "FlashArea", &(0i32, 0i32, 10i32, 10i32)).map(drop);
                (answer, MonotonicClock.now())
            }));
        }
        assert!(
            waited < Duration::from_secs(30),
            "the shot was not answered"
        );
    }
    let (answer, at) = shot.join().expect("the call");
    let took = at.saturating_duration_since(asked);
    let (flashed, flashed_at) = flash
        .expect("a flash asked while the shot waited")
        .join()
        .expect("the flash");
    assert_eq!(flashed, Ok(()), "the face answers meanwhile");
    assert!(flashed_at < at, "the flash is answered before the shot");
    assert_eq!(
        answer,
        Err("org.freedesktop.DBus.Error.TimedOut".to_owned())
    );
    assert!(
        took >= Duration::from_secs(10),
        "{took:?}: not before the deadline"
    );
    assert!(
        took < Duration::from_secs(20),
        "{took:?}: held off past the deadline"
    );
    drop(service);
}
