// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m3-plan R3): the outputs before and after the machine's sleep, and when the machine
//! may sleep, against the headless fixture.

use std::io::Read;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use koke_dbus::logind::SleepDelay;
use koke_time::MonoTime;

use super::{Budget, INPUT_HOLD, SETTLE_LIMIT};
use crate::app::clock::pinned::Pin;
use crate::app::power::{PowerAnswer, PowerAsk};
use crate::config::{CONFIG_FILE, ModContext};
use crate::input::OutputId;
use crate::output::configure::{HeadId, Power};
use crate::testkit::client::POWER_ON;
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

/// The outputs of `fixture` go off for a sleep, and the machine may sleep.
fn go_to_sleep(fixture: &mut Fixture) {
    fixture.state_mut().prepare_for_sleep(delay().0);
    let asked = fixture.state_mut().take_power_requests();
    assert_eq!(heads(&asked, PowerAsk::SleepOff), 2, "{asked:?}");
    for id in fixture.output_ids() {
        fixture.state_mut().set_output_powered(id, false);
    }
    fixture.state_mut().settle_sleep(true);
}

/// Both outputs let on again after a sleep.
const RESUMED: [(HeadId, PowerAsk); 2] =
    [(HeadId(0), PowerAsk::Resume), (HeadId(1), PowerAsk::Resume)];

/// Should logind never tell of the wake (it went away while the machine slept), input lets
/// the outputs on again once [`INPUT_HOLD`] has passed since they were asked off, as the wake
/// would (also without `wake_on_input`, which is about the timeout's off), and once.
#[test]
fn the_hold_on_input_ends_without_the_wake() {
    for config in ["", "[power]\nwake_on_input = false\n"] {
        let start = MonoTime::from_since_origin(Duration::from_secs(100));
        let clock = Pin::at(start);
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let dir = tempfile::tempdir().expect("a directory");
        std::fs::write(dir.path().join(CONFIG_FILE), config).expect("written");
        fixture
            .state_mut()
            .start_config(Some(dir.path().to_owned()), ModContext::Tty);
        go_to_sleep(&mut fixture);

        clock.set(after(start, INPUT_HOLD - Duration::from_millis(1)));
        fixture.key_combo(&[KEY_A]);
        assert_eq!(fixture.state_mut().take_power_requests(), [], "too early");

        clock.set(after(start, INPUT_HOLD));
        fixture.key_combo(&[KEY_A]);
        assert_eq!(fixture.state_mut().take_power_requests(), RESUMED);
        fixture.key_combo(&[KEY_A]);
        fixture.state_mut().resumed_from_sleep();
        assert_eq!(fixture.state_mut().take_power_requests(), [], "once");
    }
}

/// While the machine still waits to sleep nothing takes the sleep as over, however long that
/// takes: not input, not the backend's own signs, not kokectl.
#[test]
fn a_sleep_that_still_waits_is_not_taken_as_over() {
    let start = MonoTime::from_since_origin(Duration::from_secs(100));
    let clock = Pin::at(start);
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let (delay, mut logind) = delay();
    fixture.state_mut().prepare_for_sleep(delay);
    fixture.state_mut().take_power_requests();

    clock.set(after(start, INPUT_HOLD * 2));
    fixture.key_combo(&[KEY_A]);
    let state = fixture.state_mut();
    state.sleep_is_over("a test");
    assert_eq!(state.take_power_requests(), []);
    assert_eq!(state.explicit_asks(Power::On), [PowerAsk::ExplicitOn]);
    assert!(held(&mut logind), "it goes on waiting");

    state.settle_sleep(true);
    assert!(released(&mut logind));
    state.sleep_is_over("a test");
    assert_eq!(state.take_power_requests(), RESUMED);
}

/// A sign that the session is used again (the TTY's: a VT switch back, the time slept) lets
/// the outputs on at once, without logind's word and without [`INPUT_HOLD`]; without a sleep
/// it does nothing. `kokectl output … power on` lets on what a sleep holds off, whatever was
/// told of its end.
#[test]
fn a_sign_that_the_sleep_is_over_lets_the_outputs_on_at_once() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    fixture.state_mut().sleep_is_over("a test");
    assert_eq!(fixture.state_mut().take_power_requests(), [], "no sleep");

    go_to_sleep(&mut fixture);
    let on = [PowerAsk::Resume, PowerAsk::ExplicitOn];
    assert_eq!(fixture.state_mut().explicit_asks(Power::On), on);
    assert_eq!(
        fixture.state_mut().explicit_asks(Power::Off),
        [PowerAsk::ExternalOff]
    );
    fixture.state_mut().sleep_is_over("a test");
    assert_eq!(fixture.state_mut().take_power_requests(), RESUMED);
    fixture.state_mut().sleep_is_over("a test");
    fixture.state_mut().resumed_from_sleep();
    assert_eq!(fixture.state_mut().take_power_requests(), [], "once");
}

/// An output the backend refused to power on after the sleep is asked on again by the next
/// input, as after the timeout; the others are not.
#[test]
fn an_output_refused_after_the_sleep_is_asked_on_again() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [first, second] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    go_to_sleep(&mut fixture);
    let state = fixture.state_mut();
    state.resumed_from_sleep();
    for _ in 0..2 {
        let asked = fixture.state_mut().take_power_requests();
        assert!(asked.contains(&RESUMED[0]), "{asked:?}");
        fixture.state_mut().set_output_powered(second, true);
        fixture
            .state_mut()
            .power_answered(HeadId(0), PowerAnswer::Refused);
        fixture.key_combo(&[KEY_A]);
    }

    assert_eq!(
        fixture.state_mut().take_power_requests(),
        [RESUMED[0], (HeadId(0), PowerAsk::Wake)]
    );
    fixture.state_mut().set_output_powered(first, true);
    fixture.key_combo(&[KEY_A]);
    assert_eq!(fixture.state_mut().take_power_requests(), [], "it is on");
}

/// An output-power client's on is taken as input is: it lets on what the sleep holds off once
/// [`INPUT_HOLD`] has passed, not before (a client that follows the user's activity asks it
/// as the machine goes down).
#[test]
fn a_clients_on_ends_the_sleep_as_input_does() {
    let start = MonoTime::from_since_origin(Duration::from_secs(100));
    let clock = Pin::at(start);
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let control = client.output_power("fixture-1").expect("a control");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    go_to_sleep(&mut fixture);

    client.set_output_power_mode(control, POWER_ON);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let explicit = (HeadId(0), PowerAsk::ExplicitOn);
    assert_eq!(fixture.state_mut().take_power_requests(), [explicit]);

    clock.set(after(start, INPUT_HOLD));
    client.set_output_power_mode(control, POWER_ON);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state_mut().take_power_requests(),
        [RESUMED[0], explicit, RESUMED[1]]
    );
}

/// Another output takes the place of the one on `head`, as off as that was: its monitor began
/// or ended to mirror, or changed its mode, or `outputs.toml` was read again.
fn made_anew(fixture: &mut Fixture, head: HeadId) -> OutputId {
    let state = fixture.state();
    let id = state.outputs.by_head(head).expect("the head's output");
    let frame = state.output_frame(id).expect("its frame");
    fixture.remove_output(id);
    let id = fixture.plug_output("anew", frame, head);
    fixture.state_mut().set_output_powered(id, false);
    id
}

/// An output made anew on its head during the sleep is let on whichever sign tells of the
/// wake; so is one made anew after the sign, before the loop takes the asks.
#[test]
fn an_output_made_anew_is_let_on_after_the_sleep() {
    type Sign = fn(&mut Fixture);
    let signs: [Sign; 3] = [
        |fixture| fixture.state_mut().resumed_from_sleep(),
        |fixture| fixture.state_mut().sleep_is_over("a test"),
        |fixture| fixture.key_combo(&[KEY_A]),
    ];
    for sign in signs {
        let start = MonoTime::from_since_origin(Duration::from_secs(100));
        let clock = Pin::at(start);
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        go_to_sleep(&mut fixture);
        clock.set(after(start, INPUT_HOLD));
        made_anew(&mut fixture, HeadId(1));
        sign(&mut fixture);
        assert_eq!(fixture.state_mut().take_power_requests(), RESUMED, "before");

        for id in fixture.output_ids() {
            fixture.state_mut().set_output_powered(id, true);
        }
        go_to_sleep(&mut fixture);
        clock.set(after(start, INPUT_HOLD * 2));
        sign(&mut fixture);
        made_anew(&mut fixture, HeadId(1));
        assert_eq!(fixture.state_mut().take_power_requests(), RESUMED, "after");
    }
}

/// A head whose output went during the sleep (it mirrors another now, or is disabled) is let
/// on with the others: the reason to stay off is its monitor's, which would come back dark
/// with nobody left to light it.
#[test]
fn a_head_without_an_output_is_let_on_after_the_sleep() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let second = fixture.output_ids()[1];
    go_to_sleep(&mut fixture);
    fixture.remove_output(second);

    fixture.state_mut().resumed_from_sleep();

    assert_eq!(fixture.state_mut().take_power_requests(), RESUMED);
    fixture.state_mut().resumed_from_sleep();
    assert_eq!(fixture.state_mut().take_power_requests(), [], "once");
}

/// A head the backend could not light after the sleep is asked on again by the next input, as one
/// with an output is, whatever became of its output meanwhile.
#[test]
fn a_head_refused_after_the_sleep_is_asked_on_again_without_its_output() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [first, second] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    go_to_sleep(&mut fixture);
    fixture.state_mut().resumed_from_sleep();
    fixture.state_mut().take_power_requests();
    fixture.state_mut().set_output_powered(first, true);
    fixture.remove_output(second);
    fixture
        .state_mut()
        .power_answered(HeadId(1), PowerAnswer::Refused);

    fixture.key_combo(&[KEY_A]);

    assert_eq!(
        fixture.state_mut().take_power_requests(),
        [RESUMED[1], (HeadId(1), PowerAsk::Wake)]
    );
}
