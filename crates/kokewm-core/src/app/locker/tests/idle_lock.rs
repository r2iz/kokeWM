// SPDX-License-Identifier: GPL-3.0-or-later
//! The idle lock (`[lock] after`): its countdown beside the DPMS timeout's, what holds it
//! back, and what does not.

use koke_time::Clock;

use super::*;
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::testkit::client::ClientToplevel;
use crate::testkit::input_codes::KEY_A;
use crate::testkit::log_capture::capture;

/// The idle time of the tests' configuration.
const IDLE: Duration = Duration::from_secs(60);

/// A locker after [`IDLE`], and no DPMS timeout.
fn idle_locked() -> Fixture {
    configured(&format!("{LOCKER}after = 60\n"))
}

/// Whether a lock is asked for at `d` after `START`, the loop following the idleness then.
fn locks_at(fixture: &mut Fixture, clock: &Pin, d: Duration) -> bool {
    let now = after(START, d);
    clock.set(now);
    fixture.state_mut().follow_idle(now);
    locker(fixture, now, false).is_some()
}

/// The session is locked once it was idle for so long, once, and input counts from its start
/// again.
#[test]
fn the_session_is_locked_after_its_idle_time() {
    let clock = Pin::at(START);
    let mut fixture = idle_locked();
    let due = fixture.state_mut().follow_idle(START);
    assert_eq!(due, Some(after(START, IDLE)), "the loop's deadline");
    let ms = Duration::from_millis(1);
    assert!(!locks_at(&mut fixture, &clock, IDLE - ms));
    fixture.key_combo(&[KEY_A]);
    assert!(!locks_at(&mut fixture, &clock, IDLE), "active since");
    assert!(locks_at(&mut fixture, &clock, IDLE * 2 - ms));
    assert!(!locks_at(&mut fixture, &clock, IDLE * 10), "once");
}

/// Without `after`, or without a command, there is no countdown; `after` alone is told.
#[test]
fn without_after_or_a_command_nothing_counts() {
    let mut fixture = configured(LOCKER);
    assert_eq!(fixture.state_mut().follow_idle(START), None);
    let (mut fixture, events) =
        capture(|| configured("[power]\ndpms_timeout = 0\n[lock]\nafter = 60\n"));
    assert_eq!(fixture.state_mut().follow_idle(START), None);
    assert_eq!(
        warnings(&events),
        ["[lock] after locks nothing without a [lock] command"]
    );
}

/// What holds the DPMS timeout back holds the idle lock back too: a program's inhibitor, and
/// a fullscreen window unless `disable_on_fullscreen` is off.
#[test]
fn the_inhibitors_of_the_dpms_timeout_hold_the_lock_back() {
    let clock = Pin::at(START);
    let mut fixture = idle_locked();
    fixture.state_mut().programs_hold_idle(1);
    assert!(!locks_at(&mut fixture, &clock, IDLE * 2), "inhibited");
    fixture.state_mut().programs_hold_idle(0);
    assert!(!locks_at(&mut fixture, &clock, IDLE * 2), "from now on");
    assert!(locks_at(&mut fixture, &clock, IDLE * 3));

    for (power, held) in [("", true), ("disable_on_fullscreen = false\n", false)] {
        clock.set(START);
        let mut fixture = configured(&format!(
            "[lock]\ncommand = [\"the-locker\"]\nafter = 60\n[power]\ndpms_timeout = 0\n{power}"
        ));
        let mut client = fixture.connect().expect("a client");
        fullscreen(&mut fixture, &mut client);
        assert_eq!(locks_at(&mut fixture, &clock, IDLE), !held, "{power:?}");
    }
}

/// `client` maps a fullscreen window.
fn fullscreen(fixture: &mut Fixture, client: &mut TestClient) -> ClientToplevel {
    let toplevel = fixture.map_toplevel(client).expect("a window");
    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("acked");
    fixture.roundtrip(client).expect("a roundtrip");
    toplevel
}

/// Nor does a fullscreen window that only a shared, virtual output shows (ADR-051): the desk
/// may be left alone all the same.
#[test]
fn a_fullscreen_window_on_a_virtual_output_locks_too() {
    let clock = Pin::at(START);
    let mut fixture = idle_locked();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fullscreen(&mut fixture, &mut client);
    let mode = crate::app::virtual_outputs::mode(1280, 720, 60).expect("a mode");
    (fixture.state_mut().want_virtual_output(mode)).expect("room");
    fixture.follow_virtual_outputs();
    assert!(!locks_at(&mut fixture, &clock, IDLE * 2), "on a monitor");

    let state = fixture.state_mut();
    let window = state.windows().focus().expect("a window");
    (state.send_window(window, None, Some("VIRTUAL-1"))).expect("sent");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("acked");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!locks_at(&mut fixture, &clock, IDLE * 2), "from now on");
    assert!(locks_at(&mut fixture, &clock, IDLE * 3));
}

/// Dark outputs do not hold the lock back, as they do the DPMS timeout: DPMS came first, or
/// the user is on another VT, and the session is as alone.
#[test]
fn a_dark_session_is_locked_too() {
    let clock = Pin::at(START);
    let mut fixture = idle_locked();
    for id in fixture.output_ids() {
        fixture.state_mut().set_output_lit(id, false);
    }
    assert!(!locks_at(
        &mut fixture,
        &clock,
        IDLE - Duration::from_secs(1)
    ));
    assert!(locks_at(&mut fixture, &clock, IDLE));
}

/// A session that is locked already gets no second locker.
#[test]
fn a_locked_session_is_left_alone() {
    let clock = Pin::at(START);
    let mut fixture = idle_locked();
    let mut client = fixture.connect().expect("a lock client");
    lock_screen_up(&mut fixture, &mut client);
    assert!(!locks_at(&mut fixture, &clock, IDLE));
}

/// A reload that leaves `[lock]` as it is does not start the countdown again; one that changes
/// `after` does.
#[test]
fn a_reload_counts_again_only_when_the_idle_time_changed() {
    let clock = Pin::at(START);
    let mut fixture = idle_locked();
    clock.set(after(START, IDLE / 2));
    for (seconds, due) in [
        (60, after(START, IDLE)),
        (90, after(MonotonicClock.now(), Duration::from_secs(90))),
    ] {
        let text = format!("{LOCKER}after = {seconds}\n");
        fixture
            .state_mut()
            .use_config(parse(&text).expect("a configuration"));
        let now = MonotonicClock.now();
        assert_eq!(fixture.state_mut().follow_idle(now), Some(due), "{seconds}");
    }
}
