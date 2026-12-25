// SPDX-License-Identifier: GPL-3.0-or-later
//! The session's lock on a private system bus with logind's stand-in (ADR-024).

use std::os::unix::net::UnixStream;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use koke_dbus::logind::SleepEvent;
use koke_dbus::mutter::{DisplayState, FakeAnswers, FakeMutterBackend};
use koke_dbus::{BusAddress, DbusConfig, DbusEvent, DbusService, Faces};
use zbus::zvariant::OwnedObjectPath;

use crate::testkit::daemons::{BusKind, PrivateBus};
use crate::testkit::sandbox::Sandbox;

const TIMEOUT: Duration = Duration::from_secs(10);
const LOGIND: &str = "org.freedesktop.login1";
const LOGIND_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";
const OWN_SESSION: &str = "/org/freedesktop/login1/session/_31";
const OTHER_SESSION: &str = "/org/freedesktop/login1/session/_32";

/// logind's manager as far as a session uses it. Each call goes to `asked`.
struct Manager {
    asked: mpsc::Sender<String>,
    /// Whether it knows the caller's session.
    knows_session: bool,
    /// The ends of the inhibitors it gave, held for as long as it lives.
    kept: std::sync::Mutex<Vec<UnixStream>>,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl Manager {
    fn inhibit(
        &self,
        what: String,
        _who: String,
        _why: String,
        mode: String,
    ) -> zbus::fdo::Result<zbus::zvariant::OwnedFd> {
        let (kept, given) =
            UnixStream::pair().map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        self.kept.lock().unwrap().push(kept);
        let _ = self.asked.send(format!("Inhibit({what}, {mode})"));
        Ok(std::os::fd::OwnedFd::from(given).into())
    }

    fn get_session(&self, id: String) -> zbus::fdo::Result<OwnedObjectPath> {
        let _ = self.asked.send(format!("GetSession({id})"));
        if self.knows_session {
            Ok(OwnedObjectPath::try_from(OWN_SESSION).expect("a path"))
        } else {
            Err(zbus::fdo::Error::Failed("no session".into()))
        }
    }

    #[zbus(property, name = "InhibitDelayMaxUSec")]
    fn inhibit_delay_max_usec(&self) -> u64 {
        30_000_000
    }
}

/// The session's object.
struct Session {
    asked: mpsc::Sender<String>,
}

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl Session {
    fn set_locked_hint(&self, locked: bool) {
        let _ = self.asked.send(format!("SetLockedHint({locked})"));
    }
}

/// A private system bus with logind's stand-in, and koke-dbus watching it.
struct Rig {
    service: DbusService,
    asked: mpsc::Receiver<String>,
    events: mpsc::Receiver<DbusEvent>,
    sleeps: mpsc::Receiver<SleepEvent>,
    logind: zbus::blocking::Connection,
    _bus: PrivateBus,
    _sandbox: Sandbox,
}

impl Rig {
    fn start(test: &str, follows_lock: bool, knows_session: bool) -> Self {
        let sandbox = Sandbox::for_test(test).expect("a sandbox");
        let bus = PrivateBus::start(&sandbox, BusKind::System, &[]).expect("a system bus");
        let address = BusAddress::parse(bus.address().to_str().expect("UTF-8")).expect("a path");
        let (asked_tx, asked) = mpsc::channel();
        let manager = Manager {
            asked: asked_tx.clone(),
            knows_session,
            kept: Default::default(),
        };
        let logind = zbus::blocking::connection::Builder::address(address.as_str())
            .and_then(|b| b.name(LOGIND))
            .and_then(|b| b.serve_at(LOGIND_PATH, manager))
            .and_then(|b| b.serve_at(OWN_SESSION, Session { asked: asked_tx }))
            .and_then(|b| b.build())
            .expect("logind's stand-in");
        let config = DbusConfig::new(None, Faces::none()).with_logind(Some(address));
        let config = if follows_lock {
            config.with_session_lock()
        } else {
            config
        };
        let (events_tx, events) = mpsc::channel();
        let (sleeps_tx, sleeps) = mpsc::channel();
        let (service, _handle) = DbusService::start(
            config,
            Arc::new(FakeMutterBackend::new(
                DisplayState::default(),
                FakeAnswers::Answer,
            )),
            move |event| {
                let _ = events_tx.send(event);
            },
            move |sleep| {
                let _ = sleeps_tx.send(sleep);
            },
        )
        .expect("the D-Bus thread");
        assert_eq!(events.recv_timeout(TIMEOUT), Ok(DbusEvent::Ready));
        Self {
            service,
            asked,
            events,
            sleeps,
            logind,
            _bus: bus,
            _sandbox: sandbox,
        }
    }

    /// What logind was asked next, in some order.
    fn asked(&self, calls: usize) -> Vec<String> {
        let mut asked: Vec<String> = (0..calls)
            .map(|_| self.asked.recv_timeout(TIMEOUT).expect("a call"))
            .collect();
        asked.sort();
        asked
    }

    fn signal(&self, session: &str, name: &str) {
        self.logind
            .emit_signal(None::<()>, session, SESSION, name, &())
            .expect("a signal");
    }

    fn sleeps(&self) -> SleepEvent {
        self.logind
            .emit_signal(
                None::<()>,
                LOGIND_PATH,
                MANAGER,
                "PrepareForSleep",
                &(true,),
            )
            .expect("a signal");
        self.sleeps.recv_timeout(TIMEOUT).expect("a sleep")
    }
}

/// The session's lock on logind: what kokeWM says of it is the session's hint, and logind's
/// asks to that session, and to no other, come in their order. The delay inhibitor beside it
/// tells how long logind waits.
#[test]
fn the_sessions_lock_is_followed_on_logind() {
    let rig = Rig::start("ll", true, true);
    assert_eq!(rig.asked(2), ["GetSession(auto)", "Inhibit(sleep, delay)"]);
    rig.service.set_locked_hint(false);
    // Told once the session is followed: its signals are heard from here on.
    assert_eq!(rig.asked(1), ["SetLockedHint(false)"]);

    rig.signal(OTHER_SESSION, "Unlock");
    rig.signal(OWN_SESSION, "Lock");
    rig.signal(OWN_SESSION, "Unlock");
    rig.signal(OWN_SESSION, "Lock");
    for event in [
        DbusEvent::LockAsked,
        DbusEvent::UnlockAsked,
        DbusEvent::LockAsked,
    ] {
        assert_eq!(rig.events.recv_timeout(TIMEOUT), Ok(event));
    }
    rig.service.set_locked_hint(true);
    assert_eq!(rig.asked(1), ["SetLockedHint(true)"]);

    let SleepEvent::Preparing(delay) = rig.sleeps() else {
        panic!("a sleep");
    };
    assert!(delay.holds());
    assert_eq!(delay.longest(), Duration::from_secs(30));
}

/// A logind that does not know the session (kokeWM runs in none) still tells of the sleeps;
/// what kokeWM says of the lock goes nowhere.
#[test]
fn without_a_session_the_sleeps_are_still_followed() {
    let rig = Rig::start("ln", true, false);
    assert_eq!(rig.asked(2), ["GetSession(auto)", "Inhibit(sleep, delay)"]);
    rig.service.set_locked_hint(true);
    assert!(matches!(rig.sleeps(), SleepEvent::Preparing(delay) if delay.holds()));
    assert!(rig.asked.try_recv().is_err(), "no hint");
}

/// Without being asked to follow the lock (nested), koke-dbus leaves the session alone.
#[test]
fn a_nested_sessions_lock_is_not_logins() {
    let rig = Rig::start("le", false, true);
    assert_eq!(rig.asked(1), ["Inhibit(sleep, delay)"]);
    rig.service.set_locked_hint(true);
    assert!(matches!(rig.sleeps(), SleepEvent::Preparing(delay) if delay.holds()));
    assert!(rig.asked.try_recv().is_err(), "nothing about the session");
}
