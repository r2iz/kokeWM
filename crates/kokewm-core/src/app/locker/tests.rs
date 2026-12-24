// SPDX-License-Identifier: GPL-3.0-or-later
//! The session's locker against the headless fixture (ADR-024): when one is to be started,
//! what logind is told of the lock, and (in the submodules) the sleep that waits for the lock
//! screen and the idle lock. The tests stand in for the runtime, which starts the program, and
//! for the backend's loop, which shows each output's lock scene.

mod idle_lock;
mod sleep_lock;

use std::time::Duration;

use koke_time::MonoTime;
use nix::unistd::Pid;
use tracing::Level;

use super::{COMING_UP, DETACHED, LockReason};
use crate::config::parse;
use crate::testkit::client::{ClientLockSurface, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::{CapturedLog, capture};

/// A locker, and no other countdown.
const LOCKER: &str = "[power]\ndpms_timeout = 0\n[lock]\ncommand = [\"the-locker\", \"-f\"]\n";
/// The wl_output names of the fixture's outputs.
const OUTPUTS: [&str; 2] = ["fixture-1", "fixture-2"];
/// A program's pid, which no test signals or waits for.
const PID: Pid = Pid::from_raw(1_000_000_000);
const START: MonoTime = MonoTime::ORIGIN;
const DID_NOT_LOCK: &str = "the session's locker did not lock the session";

fn after(at: MonoTime, d: Duration) -> MonoTime {
    at.checked_add(d).expect("no overflow")
}

/// A fixture of two outputs with the configuration `text`.
fn configured(text: &str) -> Fixture {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    fixture
        .state_mut()
        .use_config(parse(text).expect("a configuration"));
    fixture
}

/// `client` locks the session and makes a lock surface on each output, without contents.
fn lock(fixture: &mut Fixture, client: &mut TestClient) -> Vec<ClientLockSurface> {
    client.lock_session().expect("a lock");
    fixture.roundtrip(client).expect("a roundtrip");
    let surfaces = OUTPUTS.map(|name| client.lock_surface(name).expect("a lock surface"));
    fixture.roundtrip(client).expect("a roundtrip");
    surfaces.into()
}

/// `client` draws its lock surfaces.
fn draw(fixture: &mut Fixture, client: &mut TestClient, surfaces: &[ClientLockSurface]) {
    for &surface in surfaces {
        client
            .ack_lock_surface_and_attach(surface)
            .expect("a drawn lock surface");
    }
    fixture.roundtrip(client).expect("a roundtrip");
}

/// Each output's next frame of the locked session reaches the screen.
fn show(fixture: &mut Fixture) {
    for id in fixture.output_ids() {
        assert!(fixture.state_mut().scene_lock(id).is_some(), "locked");
        fixture.state_mut().lock_frame_shown(id);
    }
}

/// `client` locks the session, and its lock screen is up.
fn lock_screen_up(fixture: &mut Fixture, client: &mut TestClient) {
    let surfaces = lock(fixture, client);
    draw(fixture, client, &surfaces);
    show(fixture);
    fixture.roundtrip(client).expect("a roundtrip");
    assert!(client.is_locked());
}

/// The locker the runtime is to start at `now`, while the one started before runs or not.
fn locker(fixture: &mut Fixture, now: MonoTime, runs: bool) -> Option<Vec<String>> {
    fixture.state_mut().take_locker(now, |pid| {
        assert_eq!(pid, PID, "the locker started before");
        runs
    })
}

fn warnings(log: &CapturedLog) -> Vec<&str> {
    let warned = log.at_or_above(Level::WARN);
    warned.iter().map(|e| e.message.as_str()).collect()
}

fn the_locker() -> Option<Vec<String>> {
    Some(vec!["the-locker".into(), "-f".into()])
}

/// Without a `[lock] command` no ask starts anything.
#[test]
fn without_a_command_nothing_starts() {
    let mut fixture = configured("");
    for reason in [LockReason::Logind, LockReason::Sleep, LockReason::Idle] {
        fixture.state_mut().ask_lock(reason);
        assert_eq!(locker(&mut fixture, START, false), None, "{reason:?}");
    }
}

/// An ask starts the locker once; another ask starts a second one only once the first is no
/// longer coming up: it ended without locking, or did not lock for too long. Either is told,
/// and the loop looks by itself when it may be.
#[test]
fn a_locker_that_comes_up_is_not_started_twice() {
    let mut fixture = configured(LOCKER);
    assert_eq!(locker(&mut fixture, START, false), None, "not asked for");
    fixture.state_mut().ask_lock(LockReason::Logind);
    assert_eq!(locker(&mut fixture, START, false), the_locker());
    fixture.state_mut().locker_started(Some(PID), START);
    assert_eq!(locker(&mut fixture, START, true), None, "once");

    assert_eq!(
        fixture.state().locker_due(START),
        Some(after(START, DETACHED))
    );
    fixture.state_mut().ask_lock(LockReason::Sleep);
    assert_eq!(
        locker(&mut fixture, START, false),
        None,
        "its program ended: another process of it may go on"
    );

    let soon = after(START, DETACHED);
    let (started, events) = capture(|| {
        fixture.state_mut().ask_lock(LockReason::Sleep);
        assert_eq!(locker(&mut fixture, soon, true), None, "it comes up");
        assert_eq!(locker(&mut fixture, soon, false), None, "the ask is over");
        fixture.state_mut().ask_lock(LockReason::Sleep);
        locker(&mut fixture, soon, false)
    });
    assert_eq!(started, the_locker(), "it ended");
    assert_eq!(warnings(&events), [DID_NOT_LOCK]);

    fixture.state_mut().locker_started(Some(PID), soon);
    let late = after(soon, COMING_UP);
    assert_eq!(
        fixture.state().locker_due(after(soon, DETACHED)),
        Some(late)
    );
    let (started, events) = capture(|| {
        fixture.state_mut().ask_lock(LockReason::Idle);
        locker(&mut fixture, late, true)
    });
    assert_eq!(started, the_locker(), "it hangs");
    assert_eq!(warnings(&events), [DID_NOT_LOCK]);
}

/// While a lock client holds the session, from its request on, no second locker starts; once
/// it unlocked, the next ask starts one, whatever became of the program started before.
#[test]
fn a_locked_session_gets_no_second_locker() {
    let mut fixture = configured(LOCKER);
    fixture.state_mut().ask_lock(LockReason::Logind);
    assert_eq!(locker(&mut fixture, START, false), the_locker());
    fixture.state_mut().locker_started(Some(PID), START);

    let mut client = fixture.connect().expect("a lock client");
    let surfaces = lock(&mut fixture, &mut client);
    fixture.state_mut().ask_lock(LockReason::Sleep);
    assert_eq!(locker(&mut fixture, START, false), None, "it locks");
    draw(&mut fixture, &mut client, &surfaces);
    show(&mut fixture);
    fixture.state_mut().ask_lock(LockReason::Idle);
    assert_eq!(locker(&mut fixture, START, false), None, "it locked");

    client.unlock_session().expect("an unlock");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let later = after(START, DETACHED);
    fixture.state_mut().ask_lock(LockReason::Logind);
    assert_eq!(locker(&mut fixture, later, true), the_locker());
}

/// A locker that locks and dies at once, again and again, is not started more often than each
/// [`DETACHED`]. The ask in between is not lost: the loop looks again when it is due.
#[test]
fn lockers_that_die_are_started_at_intervals() {
    let mut fixture = configured(LOCKER);
    fixture.state_mut().ask_lock(LockReason::Logind);
    assert_eq!(locker(&mut fixture, START, false), the_locker());
    fixture.state_mut().locker_started(Some(PID), START);
    let mut client = fixture.connect().expect("a lock client");
    lock(&mut fixture, &mut client);
    assert_eq!(locker(&mut fixture, START, true), None, "it locks");
    assert_eq!(fixture.state().locker_due(START), None);
    fixture.disconnect(client).expect("it died");

    let soon = after(START, Duration::from_millis(50));
    let due = after(START, DETACHED);
    fixture.state_mut().ask_lock(LockReason::Logind);
    assert_eq!(locker(&mut fixture, soon, true), None, "too soon");
    assert_eq!(fixture.state().locker_due(soon), Some(due));
    assert_eq!(locker(&mut fixture, due, true), the_locker());
}

/// A session whose lock client died stays locked with nobody to unlock it: an ask starts a
/// locker, which can take it over.
#[test]
fn an_abandoned_session_gets_a_locker() {
    let mut fixture = configured(LOCKER);
    let mut client = fixture.connect().expect("a lock client");
    lock_screen_up(&mut fixture, &mut client);
    fixture.disconnect(client).expect("the lock client went");
    fixture.state_mut().ask_lock(LockReason::Logind);
    assert_eq!(locker(&mut fixture, START, false), the_locker());
}

/// logind is told whether the session is locked: at the start, once the lock holds (not while
/// it is asked for), nothing new while the lock client died and another took the session over,
/// and at the unlock.
#[test]
fn the_hint_follows_the_lock() {
    let mut fixture = configured("");
    let hint = |fixture: &mut Fixture| fixture.state_mut().take_locked_hint();
    assert_eq!(hint(&mut fixture), Some(false), "at the start");
    assert_eq!(hint(&mut fixture), None, "told");

    let mut client = fixture.connect().expect("a lock client");
    lock(&mut fixture, &mut client);
    assert_eq!(hint(&mut fixture), None, "the desktop may still show");
    show(&mut fixture);
    assert_eq!(hint(&mut fixture), Some(true));
    assert_eq!(hint(&mut fixture), None);

    fixture.disconnect(client).expect("the lock client went");
    for id in fixture.output_ids() {
        fixture.state_mut().scene_lock(id).expect("still locked");
    }
    assert_eq!(hint(&mut fixture), None, "still locked");

    let mut second = fixture.connect().expect("another lock client");
    lock(&mut fixture, &mut second);
    assert_eq!(hint(&mut fixture), None, "locked all along");
    show(&mut fixture);
    assert_eq!(hint(&mut fixture), None, "taken over");
    second.unlock_session().expect("an unlock");
    fixture.roundtrip(&mut second).expect("a roundtrip");
    assert_eq!(hint(&mut fixture), Some(false));
}

/// logind's `Unlock` leaves the session locked, and its lock client in charge.
#[test]
fn loginds_unlock_unlocks_nothing() {
    let mut fixture = configured(LOCKER);
    let mut client = fixture.connect().expect("a lock client");
    lock_screen_up(&mut fixture, &mut client);
    fixture.state_mut().unlock_asked();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(fixture.state().session_locked());
    assert!(client.is_locked() && !client.is_lock_finished());
}

/// The lock screen is up once every lit output shows a lock surface with contents: the lock
/// itself holds before, by the cover alone.
#[test]
fn the_cover_alone_is_not_the_lock_screen() {
    let mut fixture = configured("");
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let up = |fixture: &mut Fixture| fixture.state_mut().lock_presented();
    let mut client = fixture.connect().expect("a lock client");
    assert!(!up(&mut fixture), "unlocked");

    let surfaces = lock(&mut fixture, &mut client);
    show(&mut fixture);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.is_locked(), "the covers hide the desktop");
    assert!(!up(&mut fixture), "only the covers");

    draw(&mut fixture, &mut client, &surfaces);
    assert!(!up(&mut fixture), "drawn, and in no frame yet");
    for (output, all) in [(left, false), (right, true)] {
        fixture.state_mut().scene_lock(output).expect("locked");
        assert!(!up(&mut fixture), "its frame is not on the screen yet");
        fixture.state_mut().lock_frame_shown(output);
        assert_eq!(up(&mut fixture), all);
    }

    fixture.state_mut().set_output_lit(right, false);
    assert!(up(&mut fixture), "a dark output shows nothing");
    fixture.state_mut().set_output_lit(right, true);
    assert!(!up(&mut fixture), "lit again, and no frame of it shown yet");
    show(&mut fixture);
    assert!(up(&mut fixture));

    client.unlock_session().expect("an unlock");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!up(&mut fixture));
}
