// SPDX-License-Identifier: GPL-3.0-or-later
//! The session's lock on a headless kokewm (`[lock]`; ADR-024), with a stand-in for logind on
//! the sandbox's private system bus: logind's ask starts the locker, logind learns of the
//! lock and of the unlock, and its own unlock does nothing; a sleep waits for the lock screen
//! on every output, and is let go within logind's time when the locker never locks.
//!
//! The locker kokewm starts here only tells that it was started. The lock client is the
//! test's own, so that the test says when the lock screen comes up.

use std::fs;
use std::io::Read as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use kokewm_core::testkit::client::TestClient;
use kokewm_core::testkit::daemons::{BusKind, PrivateBus};
use nix::sys::signal::Signal;
use zbus::zvariant::{OwnedFd, OwnedObjectPath};

use crate::artifacts::Artifacts;
use crate::deadline::{Deadline, poll};
use crate::headless::HeadlessSession;
use crate::kokewm::{Kokewm, Launch};

const LOGIND: &str = "org.freedesktop.login1";
const LOGIND_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";
const SESSION_PATH: &str = "/org/freedesktop/login1/session/_31";
const OUTPUTS: [&str; 2] = ["HEADLESS-1", "HEADLESS-2"];
const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);
/// logind's default `InhibitDelayMaxSec`.
const DEFAULT_DELAY: Duration = Duration::from_secs(5);
/// A logind that waits long enough for the lock screen of a slow machine.
const LONG_DELAY: Duration = Duration::from_secs(30);

/// logind's manager as far as kokewm uses it. An inhibitor is one end of a socket pair: the
/// kept end reads end-of-file once kokewm releases it.
struct Manager {
    asked: mpsc::Sender<String>,
    kept: Arc<Mutex<Vec<UnixStream>>>,
    longest: Duration,
}

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl Manager {
    fn inhibit(
        &self,
        what: String,
        _who: String,
        _why: String,
        mode: String,
    ) -> zbus::fdo::Result<OwnedFd> {
        let (kept, given) =
            UnixStream::pair().map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        kept.set_nonblocking(true)
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        self.kept.lock().unwrap().push(kept);
        let _ = self.asked.send(format!("Inhibit({what}, {mode})"));
        Ok(std::os::fd::OwnedFd::from(given).into())
    }

    fn get_session(&self, id: String) -> OwnedObjectPath {
        let _ = self.asked.send(format!("GetSession({id})"));
        OwnedObjectPath::try_from(SESSION_PATH).expect("an object path")
    }

    #[zbus(property, name = "InhibitDelayMaxUSec")]
    fn inhibit_delay_max_usec(&self) -> u64 {
        u64::try_from(self.longest.as_micros()).expect("a short time")
    }
}

/// The session's object of logind.
struct Session {
    asked: mpsc::Sender<String>,
}

#[zbus::interface(name = "org.freedesktop.login1.Session")]
impl Session {
    fn set_locked_hint(&self, locked: bool) {
        let _ = self.asked.send(format!("SetLockedHint({locked})"));
    }
}

/// A headless kokewm of two outputs with a `[lock]` command, and its logind.
struct Rig {
    kokewm: Kokewm,
    asked: mpsc::Receiver<String>,
    kept: Arc<Mutex<Vec<UnixStream>>>,
    logind: zbus::blocking::Connection,
    /// Gets one line each time kokewm starts the locker.
    starts: PathBuf,
    _bus: PrivateBus,
    _session: HeadlessSession,
}

impl Rig {
    fn start(artifacts: &Artifacts, longest: Duration) -> Self {
        let session = HeadlessSession::start();
        let bus = PrivateBus::start(session.sandbox(), BusKind::System, &[])
            .expect("the sandbox's system bus");
        let (asked_tx, asked) = mpsc::channel();
        let kept = Arc::new(Mutex::new(Vec::new()));
        let manager = Manager {
            asked: asked_tx.clone(),
            kept: Arc::clone(&kept),
            longest,
        };
        let address = bus.address().to_str().expect("a UTF-8 address").to_owned();
        let logind = zbus::blocking::connection::Builder::address(address.as_str())
            .and_then(|b| b.name(LOGIND))
            .and_then(|b| b.serve_at(LOGIND_PATH, manager))
            .and_then(|b| b.serve_at(SESSION_PATH, Session { asked: asked_tx }))
            .and_then(|b| b.build())
            .expect("logind's stand-in");

        let starts = artifacts.path("starts");
        let config = artifacts.path("config");
        fs::create_dir(&config).expect("kokewm's configuration directory");
        fs::write(
            config.join("config.toml"),
            format!(
                "[ime]\nenabled = false\n\n[power]\nlogind = true\n\n[lock]\n\
                 command = [\"sh\", \"-c\", \"echo started >> '{}'; exec sleep 600\"]\n",
                starts.display()
            ),
        )
        .expect("kokewm's configuration");
        let args = [
            "--backend",
            "headless",
            "--outputs",
            "1920x1080@60,1280x720@60",
            "--validation",
            "fatal",
            "--census-check",
            "--config-dir",
            config.to_str().expect("a UTF-8 path"),
        ];
        let launch = Launch {
            wire_log: false,
            commit_trace: false,
            ..Launch::default()
        };
        let kokewm = Kokewm::start(&session, artifacts, &args, launch);
        let rig = Self {
            kokewm,
            asked,
            kept,
            logind,
            starts,
            _bus: bus,
            _session: session,
        };
        assert_eq!(
            rig.asked(3),
            [
                "GetSession(auto)",
                "Inhibit(sleep, delay)",
                "SetLockedHint(false)"
            ],
            "at kokewm's start"
        );
        rig
    }

    /// The next `calls` calls to logind, sorted: the sleep and the lock are followed apart.
    fn asked(&self, calls: usize) -> Vec<String> {
        let mut asked: Vec<String> = (0..calls)
            .map(|_| self.asked.recv_timeout(TIMEOUT).expect("a call to logind"))
            .collect();
        asked.sort();
        asked
    }

    /// logind's signal `name` to the session.
    fn signal(&self, name: &str) {
        self.logind
            .emit_signal(None::<()>, SESSION_PATH, SESSION, name, &())
            .expect("a signal");
    }

    /// logind tells that the machine is about to sleep, or that it woke.
    fn prepare_for_sleep(&self, start: bool) {
        self.logind
            .emit_signal(
                None::<()>,
                LOGIND_PATH,
                MANAGER,
                "PrepareForSleep",
                &(start,),
            )
            .expect("a signal");
    }

    /// Whether kokewm released the inhibitor it took as its `n`th.
    fn released(&self, n: usize) -> bool {
        let kept = self.kept.lock().unwrap();
        let mut end = &kept[n];
        matches!(end.read(&mut [0]), Ok(0))
    }

    fn starts(&self) -> usize {
        fs::read_to_string(&self.starts).map_or(0, |text| text.lines().count())
    }

    fn wait_for_starts(&self, starts: usize) {
        let started = poll(TIMEOUT, POLL, || (self.starts() >= starts).then_some(()));
        assert!(started.is_some(), "kokewm starts the locker");
        assert_eq!(self.starts(), starts, "once for each lock");
    }

    fn wait_for_log(&self, text: &str) {
        let logged = poll(TIMEOUT, POLL, || {
            self.kokewm.log().contains(text).then_some(())
        });
        assert!(logged.is_some(), "kokewm logs {text:?}");
    }

    fn end(mut self) {
        self.kokewm.signal(Signal::SIGTERM);
        self.kokewm.expect_exit(0, Duration::from_secs(20));
        let failures = self.kokewm.exit_check_failures();
        assert!(failures.is_empty(), "failed exit checks: {failures:#?}");
    }
}

/// `client` locks the session with a lock surface on each output, drawn, and is told it
/// locked.
fn lock(client: &mut TestClient) {
    client.lock_session().expect("a lock");
    for output in OUTPUTS {
        let surface = client.lock_surface(output).expect("a lock surface");
        let configured = poll(TIMEOUT, POLL, || {
            client.roundtrip_blocking().expect("a round trip");
            (!client.lock_surface_sizes(surface).is_empty()).then_some(())
        });
        assert!(configured.is_some(), "{output}'s surface is configured");
        client
            .ack_lock_surface_and_attach(surface)
            .expect("a drawn lock surface");
    }
    let locked = poll(TIMEOUT, POLL, || {
        client.roundtrip_blocking().expect("a round trip");
        client.is_locked().then_some(())
    });
    assert!(locked.is_some(), "the client is told it locked");
}

fn unlock(client: &mut TestClient) {
    client.unlock_session().expect("an unlock");
    client.roundtrip_blocking().expect("a round trip");
}

#[test]
fn headless_session_lock_follows_logind() {
    let artifacts = Artifacts::new("headless_session_lock_follows_logind");
    let rig = Rig::start(&artifacts, LONG_DELAY);
    let mut client = rig.kokewm.connect();

    rig.signal("Lock");
    rig.wait_for_starts(1);
    lock(&mut client);
    assert_eq!(rig.asked(1), ["SetLockedHint(true)"]);

    rig.signal("Lock");
    rig.signal("Unlock");
    rig.wait_for_log("only its lock client unlocks it");
    client.roundtrip_blocking().expect("a round trip");
    assert!(client.is_locked() && !client.is_lock_finished());
    assert_eq!(rig.starts(), 1, "no second locker over a lock");
    unlock(&mut client);
    assert_eq!(
        rig.asked(1),
        ["SetLockedHint(false)"],
        "told of the client's unlock, and of nothing before it"
    );

    rig.prepare_for_sleep(true);
    rig.wait_for_starts(2);
    assert!(!rig.released(0), "the sleep waits for the lock screen");
    lock(&mut client);
    let let_go = poll(TIMEOUT, POLL, || rig.released(0).then_some(()));
    assert!(let_go.is_some(), "the machine sleeps behind the lock");
    rig.wait_for_log("the lock screen is up");
    rig.wait_for_log("the outputs are powered off before the machine sleeps");
    assert!(
        !rig.kokewm.log().contains("the machine sleeps anyway"),
        "within limits"
    );
    rig.prepare_for_sleep(false);
    assert_eq!(
        rig.asked(2),
        ["Inhibit(sleep, delay)", "SetLockedHint(true)"]
    );
    assert!(!rig.released(1), "held until the next sleep");
    unlock(&mut client);
    assert_eq!(rig.asked(1), ["SetLockedHint(false)"]);

    drop(client);
    rig.end();
}

#[test]
fn headless_session_lock_that_never_comes_lets_the_machine_sleep() {
    let artifacts = Artifacts::new("headless_session_lock_that_never_comes_lets_the_machine_sleep");
    let rig = Rig::start(&artifacts, DEFAULT_DELAY);

    let logind_waits = Deadline::after(DEFAULT_DELAY);
    rig.prepare_for_sleep(true);
    let let_go = logind_waits.poll(POLL, || rig.released(0).then_some(()));
    assert!(
        let_go.is_some(),
        "kokewm lets go before logind stops waiting"
    );
    assert_eq!(rig.starts(), 1);
    rig.wait_for_log("the outputs are powered off before the machine sleeps");
    let log = rig.kokewm.log();
    let gave_up = log.find("the lock screen was not up in time: the machine sleeps anyway");
    let dark = log.find("the outputs are powered off before the machine sleeps");
    assert!(
        gave_up.is_some() && gave_up < dark,
        "a WARN, then the outputs off"
    );
    rig.end();
}
