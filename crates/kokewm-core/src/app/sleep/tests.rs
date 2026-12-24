// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m3-plan R3): the outputs before and after the machine's sleep, and when the machine
//! may sleep, against the headless fixture.

use std::io::Read;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use koke_dbus::logind::SleepDelay;
use koke_time::{Clock, MonoTime};

use super::{Budget, INPUT_HOLD, SETTLE_LIMIT};
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::power::PowerAsk;
use crate::output::configure::HeadId;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::KEY_A;

/// A delay, and logind's end of it: it reads end-of-file once the delay is released.
fn delay() -> (SleepDelay, UnixStream) {
    let (logind, given) = UnixStream::pair().expect("a pair");
    logind.set_nonblocking(true).expect("non-blocking");
    (SleepDelay::holding(OwnedFd::from(given)), logind)
}

/// Whether logind's end reads end-of-file: the delay was released. A process another test
/// spawns holds a copy of the delay's fd until it execs, so the end-of-file may come a little
/// later: it is read again a millisecond apart, a bounded number of times (as
/// `Fixture::disconnect` waits; chapter 151's CP2 review, G1 and F3).
fn released(logind: &mut UnixStream) -> bool {
    for _ in 0..5_000 {
        match logind.read(&mut [0]) {
            Ok(0) => return true,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            _ => return false,
        }
    }
    false
}

/// Whether logind's end does not read end-of-file now: the delay is held.
fn held(logind: &mut UnixStream) -> bool {
    !matches!(logind.read(&mut [0]), Ok(0))
}

fn after(at: MonoTime, d: Duration) -> MonoTime {
    at.checked_add(d).expect("no overflow")
}

fn heads(asked: &[(HeadId, PowerAsk)], ask: PowerAsk) -> usize {
    asked.iter().filter(|(_, a)| *a == ask).count()
}

/// m3-plan R3: the announcement asks every output that is on off, and the machine waits
/// until the backend reports them settled; the wake asks them on again.
#[test]
fn the_outputs_go_off_before_the_sleep_and_on_after_it() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let (delay, mut logind) = delay();
    let state = fixture.state_mut();

    state.prepare_for_sleep(delay);
    let asked = state.take_power_requests();
    assert_eq!(
        (asked.len(), heads(&asked, PowerAsk::SleepOff)),
        (2, 2),
        "{asked:?}"
    );
    assert!(state.sleep_waits());
    assert!(held(&mut logind), "held while the outputs turn off");

    state.settle_sleep(false);
    assert!(held(&mut logind), "a flip is still pending");
    state.settle_sleep(true);
    assert!(released(&mut logind), "the machine may sleep");
    assert!(!state.sleep_waits());

    state.resumed_from_sleep();
    let asked = state.take_power_requests();
    assert_eq!(
        (asked.len(), heads(&asked, PowerAsk::Resume)),
        (2, 2),
        "{asked:?}"
    );
}

/// An output already off (DPMS) is left off after the wake.
#[test]
fn an_output_off_before_the_announcement_stays_off_after_the_wake() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let off = fixture.output_ids()[1];
    let state = fixture.state_mut();
    state.set_output_powered(off, false);

    state.prepare_for_sleep(delay().0);
    assert_eq!(state.take_power_requests().len(), 1);
    state.resumed_from_sleep();
    let asked = state.take_power_requests();
    assert_eq!(asked.len(), 1);
    assert_eq!(heads(&asked, PowerAsk::Resume), 1);
}

/// The machine waits for the outputs at most their limit, counted from its own announcement,
/// not from an earlier one's.
#[test]
fn the_outputs_limit_releases_the_delay() {
    let start = MonoTime::from_since_origin(Duration::from_secs(100));
    let clock = Pin::at(start);
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let state = fixture.state_mut();
    let (first, mut first_logind) = delay();
    state.prepare_for_sleep(first);
    assert_eq!(state.follow_sleep(start), Some(after(start, SETTLE_LIMIT)));
    state.resumed_from_sleep();
    assert!(released(&mut first_logind), "the wake lets it go");
    assert_eq!(state.follow_sleep(start), None);

    let later = after(start, Duration::from_secs(1));
    clock.set(later);
    let (second, mut second_logind) = delay();
    state.prepare_for_sleep(second);
    let limit = after(later, SETTLE_LIMIT);
    assert_eq!(
        state.follow_sleep(after(start, SETTLE_LIMIT)),
        Some(limit),
        "not the earlier limit's"
    );
    assert!(held(&mut second_logind));
    assert_eq!(state.follow_sleep(limit), None);
    assert!(released(&mut second_logind), "its own limit");
    assert!(!state.sleep_waits());
}

/// A logind that waits less than the outputs' own limit is not outwaited: the delay is let go
/// a tenth before logind would no longer wait.
#[test]
fn the_limits_stay_below_what_logind_waits() {
    let secs = Duration::from_secs;
    let ms = Duration::from_millis;
    for (longest, lock, whole) in [
        (secs(5), ms(2500), ms(4500)),
        (secs(2), ms(900), ms(1800)),
        (secs(30), secs(10), secs(27)),
        (secs(1), ms(450), ms(900)),
        (Duration::ZERO, Duration::ZERO, Duration::ZERO),
    ] {
        assert_eq!(Budget::of(longest), Budget { lock, whole }, "{longest:?}");
    }

    let start = MonoTime::from_since_origin(secs(100));
    let _clock = Pin::at(start);
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let state = fixture.state_mut();
    let (delay, mut logind) = delay();
    state.prepare_for_sleep(delay.with_longest(secs(1)));
    assert_eq!(state.follow_sleep(start), Some(after(start, ms(900))));
    state.follow_sleep(after(start, ms(900)));
    assert!(released(&mut logind));
}

/// Without an inhibitor (logind gave none) the outputs still go off; nothing waits.
#[test]
fn a_sleep_without_a_delay_still_powers_the_outputs_off() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let state = fixture.state_mut();
    state.prepare_for_sleep(SleepDelay::empty());
    assert_eq!(heads(&state.take_power_requests(), PowerAsk::SleepOff), 2);
    state.settle_sleep(true);
    state.resumed_from_sleep();
    assert_eq!(heads(&state.take_power_requests(), PowerAsk::Resume), 2);
}

/// Input after the announcement (the release of the key that asked for the sleep, a palm on
/// the touchpad as the lid closes) does not ask the outputs on while the machine goes down:
/// the outputs stay off, and no flip is pending across the sleep. The wake asks them on, and
/// input wakes them again after it.
#[test]
fn input_before_the_wake_leaves_the_outputs_off() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    fixture.state_mut().prepare_for_sleep(SleepDelay::empty());
    fixture.key_combo(&[KEY_A]);
    fixture.pointer_at(10.0, 10.0);
    let asked = fixture.state_mut().take_power_requests();
    assert_eq!(
        (asked.len(), heads(&asked, PowerAsk::SleepOff)),
        (2, 2),
        "the asks off stand: {asked:?}"
    );
    for id in fixture.output_ids() {
        fixture.state_mut().set_output_powered(id, false);
    }
    fixture.key_combo(&[KEY_A]);
    assert!(
        fixture.state_mut().take_power_requests().is_empty(),
        "input leaves the outputs off until the wake"
    );

    fixture.state_mut().resumed_from_sleep();
    let asked = fixture.state_mut().take_power_requests();
    assert_eq!(
        (asked.len(), heads(&asked, PowerAsk::Resume)),
        (2, 2),
        "{asked:?}"
    );
}

/// m6-plan 3.24 (ADR-030 decision 24): logind's wake lets on only what the sleep put off;
/// an output the DPMS timeout put off before the sleep is the input's wake's after it.
#[test]
fn the_wake_leaves_the_timeouts_off_to_the_input() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let ids = fixture.output_ids();
    fixture.state_mut().dpms_idle();
    fixture.state_mut().take_power_requests();
    fixture.state_mut().set_output_powered(ids[1], false);

    fixture.state_mut().prepare_for_sleep(SleepDelay::empty());
    assert_eq!(
        fixture.state_mut().take_power_requests(),
        [(HeadId(0), PowerAsk::SleepOff)],
        "the output that was on"
    );
    fixture.state_mut().set_output_powered(ids[0], false);
    fixture.state_mut().resumed_from_sleep();
    assert_eq!(
        fixture.state_mut().take_power_requests(),
        [(HeadId(0), PowerAsk::Resume)]
    );
    fixture.key_combo(&[KEY_A]);
    assert_eq!(
        heads(&fixture.state_mut().take_power_requests(), PowerAsk::Wake),
        2,
        "input wakes what the timeout put off"
    );
}

/// Should logind never tell of the wake (it went away while the machine slept), input wakes
/// the outputs again once [`INPUT_HOLD`] has passed since the announcement.
#[test]
fn the_hold_on_input_ends_without_the_wake() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let state = fixture.state_mut();
    assert!(
        !state.sleep_holds_input(MonotonicClock.now()),
        "no sleep yet"
    );
    state.prepare_for_sleep(SleepDelay::empty());
    let announced = MonotonicClock.now();
    assert!(state.sleep_holds_input(announced));
    let later = announced.checked_add(INPUT_HOLD).expect("no overflow");
    assert!(!state.sleep_holds_input(later));
}
