// SPDX-License-Identifier: GPL-3.0-or-later
//! The machine's sleep that waits for the lock screen (`[lock] before_sleep`): the locker
//! first, then the outputs, each within its limit.

use std::io::Read;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use koke_dbus::logind::SleepDelay;

use super::*;
use crate::app::clock::pinned::Pin;
use crate::app::power::PowerAsk;
use crate::testkit::log_capture::capture;

/// The limits under logind's default delay (5 s): the lock screen's, and the whole's.
const LOCK: Duration = Duration::from_millis(2500);
const WHOLE: Duration = Duration::from_millis(4500);

/// A sleep of the machine that logind announced at `START` to a session with `text`'s
/// configuration.
struct Sleep {
    fixture: Fixture,
    /// logind's end of the delay: end-of-file once it is released.
    logind: UnixStream,
    clock: Pin,
}

fn delay() -> (SleepDelay, UnixStream) {
    let (logind, given) = UnixStream::pair().expect("a pair");
    logind.set_nonblocking(true).expect("non-blocking");
    (SleepDelay::holding(OwnedFd::from(given)), logind)
}

impl Sleep {
    fn announced_to(mut fixture: Fixture) -> Self {
        let clock = Pin::at(START);
        let (delay, logind) = delay();
        fixture.state_mut().prepare_for_sleep(delay);
        Self {
            fixture,
            logind,
            clock,
        }
    }

    /// The loop's iteration `d` after the announcement: when it wants the next one.
    fn follow(&mut self, d: Duration) -> Option<MonoTime> {
        let now = after(START, d);
        self.clock.set(now);
        self.fixture.state_mut().follow_sleep(now)
    }

    /// How many outputs were asked off for the sleep since the last look.
    fn asked_off(&mut self) -> usize {
        let asked = self.fixture.state_mut().take_power_requests();
        assert!(asked.iter().all(|(_, ask)| *ask == PowerAsk::SleepOff));
        asked.len()
    }

    /// Whether the machine still waits.
    fn waits(&mut self) -> bool {
        !matches!(self.logind.read(&mut [0]), Ok(0))
    }

    /// The machine may sleep. A process another test starts holds a copy of the delay's fd
    /// until its exec, so the end-of-file may come a little later.
    fn may_sleep(&mut self) -> bool {
        (0..5_000).any(|_| {
            let released = !self.waits();
            if !released {
                std::thread::sleep(Duration::from_millis(1));
            }
            released
        })
    }

    /// The runtime starts the locker that was asked for.
    fn start_locker(&mut self) {
        assert_eq!(locker(&mut self.fixture, START, false), the_locker());
        self.fixture.state_mut().locker_started(Some(PID), START);
    }
}

/// The locker starts, and the outputs stay on until its lock screen is on each of them; then
/// they go off, and the machine sleeps once they are.
#[test]
fn the_sleep_waits_for_the_lock_screen_then_for_the_outputs() {
    let mut sleep = Sleep::announced_to(configured(LOCKER));
    sleep.start_locker();
    sleep.follow(Duration::ZERO);
    assert_eq!(sleep.asked_off(), 0, "the outputs show the lock first");
    assert!(!sleep.fixture.state().sleep_waits());
    sleep.fixture.state_mut().settle_sleep(true);
    assert!(sleep.waits(), "settled outputs are not what it waits for");

    let mut client = sleep.fixture.connect().expect("a lock client");
    let surfaces = lock(&mut sleep.fixture, &mut client);
    show(&mut sleep.fixture);
    sleep.follow(Duration::from_millis(300));
    assert_eq!(sleep.asked_off(), 0, "locked, by the covers alone");

    draw(&mut sleep.fixture, &mut client, &surfaces);
    show(&mut sleep.fixture);
    let shown = Duration::from_millis(400);
    assert_eq!(
        sleep.follow(shown),
        Some(after(START, shown + Duration::from_secs(2))),
        "the outputs' limit"
    );
    assert_eq!(sleep.asked_off(), 2);
    assert!(sleep.fixture.state().sleep_waits());
    assert!(sleep.waits(), "the outputs turn off");
    sleep.fixture.state_mut().settle_sleep(true);
    assert!(sleep.may_sleep());
}

/// While it waits for the lock screen the loop looks again soon by itself, and at the limit at
/// the latest.
#[test]
fn a_wait_for_the_lock_screen_looks_again() {
    let mut sleep = Sleep::announced_to(configured(LOCKER));
    let look = sleep.follow(Duration::ZERO).expect("another look");
    assert!(look > START && look <= after(START, Duration::from_millis(100)));
    let near = LOCK - Duration::from_millis(1);
    assert_eq!(sleep.follow(near), Some(after(START, LOCK)));
}

/// A locker that never locks does not keep the machine awake: at its limit the outputs go off
/// all the same, with a WARN, and at the whole's limit the machine sleeps, below the 5 s
/// logind waits.
#[test]
fn a_locker_that_fails_does_not_hold_the_sleep() {
    let mut sleep = Sleep::announced_to(configured(LOCKER));
    sleep.start_locker();
    sleep.follow(LOCK - Duration::from_millis(1));
    assert_eq!(sleep.asked_off(), 0);
    let ((), events) = capture(|| {
        assert_eq!(sleep.follow(LOCK), Some(after(START, WHOLE)));
    });
    assert_eq!(
        warnings(&events),
        ["the lock screen was not up in time: the machine sleeps anyway"]
    );
    assert_eq!(sleep.asked_off(), 2);
    assert!(sleep.waits());

    let ((), events) = capture(|| assert_eq!(sleep.follow(WHOLE), None));
    assert_eq!(
        warnings(&events),
        ["the outputs were not ready in time: the machine sleeps anyway"]
    );
    assert!(sleep.may_sleep());
}

/// While the sleep waits, a locker that went without a lock screen gets a successor: one that
/// ended before it locked, and one whose lock client died after.
#[test]
fn a_locker_that_dies_during_the_wait_is_started_again() {
    let mut sleep = Sleep::announced_to(configured(LOCKER));
    sleep.start_locker();
    sleep.follow(DETACHED);
    let now = after(START, DETACHED);
    assert_eq!(locker(&mut sleep.fixture, now, false), the_locker());
    sleep.fixture.state_mut().locker_started(Some(PID), now);

    let mut client = sleep.fixture.connect().expect("a lock client");
    lock(&mut sleep.fixture, &mut client);
    sleep.follow(DETACHED);
    assert_eq!(locker(&mut sleep.fixture, now, true), None, "it locks");
    sleep.fixture.disconnect(client).expect("it died");
    sleep.follow(DETACHED * 2);
    let now = after(START, DETACHED * 2);
    assert_eq!(locker(&mut sleep.fixture, now, true), the_locker());
    assert_eq!(sleep.asked_off(), 0, "the outputs wait for it");
}

/// A configuration that no longer asks for the lock ends the wait for it.
#[test]
fn a_wait_ends_with_the_configuration_that_asked_for_it() {
    let mut sleep = Sleep::announced_to(configured(LOCKER));
    sleep.start_locker();
    let config = crate::config::parse("").expect("a configuration");
    sleep.fixture.state_mut().use_config(config);
    sleep.follow(Duration::from_millis(50));
    assert_eq!(sleep.asked_off(), 2);
}

/// A locker that cannot be started is not waited for.
#[test]
fn a_locker_that_does_not_start_is_not_waited_for() {
    let mut sleep = Sleep::announced_to(configured(LOCKER));
    assert_eq!(locker(&mut sleep.fixture, START, false), the_locker());
    sleep.fixture.state_mut().locker_started(None, START);
    assert_eq!(sleep.asked_off(), 2);
    sleep.fixture.state_mut().settle_sleep(true);
    assert!(sleep.may_sleep());
}

/// A session whose lock screen is up already gets no second locker, and its outputs go off at
/// once; one whose lock client has yet to draw is waited for, without a second locker.
#[test]
fn a_locked_session_sleeps_under_its_lock() {
    for drawn in [true, false] {
        let mut fixture = configured(LOCKER);
        let mut client = fixture.connect().expect("a lock client");
        let surfaces = lock(&mut fixture, &mut client);
        if drawn {
            draw(&mut fixture, &mut client, &surfaces);
        }
        show(&mut fixture);
        let mut sleep = Sleep::announced_to(fixture);
        assert_eq!(locker(&mut sleep.fixture, START, false), None);
        sleep.follow(Duration::ZERO);
        assert_eq!(sleep.asked_off(), if drawn { 2 } else { 0 });
        if !drawn {
            draw(&mut sleep.fixture, &mut client, &surfaces);
            show(&mut sleep.fixture);
            sleep.follow(Duration::from_millis(50));
            assert_eq!(sleep.asked_off(), 2);
        }
    }
}

/// With every output dark (DPMS, another VT) nothing is to be shown: the lock alone is waited
/// for.
#[test]
fn with_dark_outputs_the_lock_alone_is_waited_for() {
    let mut fixture = configured(LOCKER);
    for id in fixture.output_ids() {
        fixture.state_mut().set_output_lit(id, false);
        fixture.state_mut().set_output_powered(id, false);
    }
    let mut sleep = Sleep::announced_to(fixture);
    sleep.start_locker();
    sleep.follow(Duration::ZERO);
    assert!(!sleep.fixture.state().sleep_waits(), "unlocked still");
    let mut client = sleep.fixture.connect().expect("a lock client");
    lock(&mut sleep.fixture, &mut client);
    sleep.follow(Duration::from_millis(50));
    assert!(sleep.fixture.state().sleep_waits(), "on to the outputs");
}

/// `before_sleep = false`, or no command: as without `[lock]`, the outputs go off at once.
#[test]
fn without_before_sleep_the_outputs_go_off_at_once() {
    for text in [
        "",
        "[lock]\nbefore_sleep = true",
        "[lock]\ncommand = [\"the-locker\"]\nbefore_sleep = false",
    ] {
        let mut sleep = Sleep::announced_to(configured(text));
        assert_eq!(locker(&mut sleep.fixture, START, false), None, "{text}");
        assert_eq!(sleep.asked_off(), 2, "{text}");
        assert!(sleep.fixture.state().sleep_waits(), "{text}");
    }
}

/// Without a delay to hold (logind gave none) the machine does not wait: the locker starts all
/// the same, and the outputs go off at once.
#[test]
fn without_a_delay_the_locker_starts_and_nothing_waits() {
    let mut fixture = configured(LOCKER);
    fixture.state_mut().prepare_for_sleep(SleepDelay::empty());
    assert_eq!(locker(&mut fixture, START, false), the_locker());
    assert_eq!(fixture.state_mut().take_power_requests().len(), 2);
}

/// An announcement repeated while the sleep waits for the lock screen (it comes without a
/// delay: logind's is held already) changes nothing.
#[test]
fn a_repeated_announcement_goes_on_waiting() {
    let mut sleep = Sleep::announced_to(configured(LOCKER));
    sleep.start_locker();
    let state = sleep.fixture.state_mut();
    state.prepare_for_sleep(SleepDelay::empty());
    sleep.follow(Duration::from_millis(100));
    assert_eq!(sleep.asked_off(), 0);
    assert!(sleep.waits());
    assert_eq!(
        sleep.follow(LOCK),
        Some(after(START, WHOLE)),
        "the first announcement's limits"
    );
}

/// The wake during the wait for the lock screen ends it: a lock screen that comes up later
/// does not turn the outputs off.
#[test]
fn a_wake_ends_the_wait_for_the_lock_screen() {
    let mut sleep = Sleep::announced_to(configured(LOCKER));
    sleep.start_locker();
    sleep.fixture.state_mut().resumed_from_sleep();
    assert!(sleep.may_sleep(), "nothing is held any more");
    let mut client = sleep.fixture.connect().expect("a lock client");
    lock_screen_up(&mut sleep.fixture, &mut client);
    assert_eq!(sleep.follow(LOCK), None);
    assert_eq!(sleep.asked_off(), 0);
}
