// SPDX-License-Identifier: GPL-3.0-or-later
//! What asks the outputs' power of the backend, against the headless fixture (m2-plan 3.26,
//! O5; m6-plan 3.24, W8): the DPMS timeout, the user's input (which wakes only what the
//! timeout put off), and what the policy's world shows.
//!
//! The tests stand in for the loop: they call `follow_idle` at the times they choose (the
//! DPMS countdown starts at the state's clock when the configuration is applied), take the
//! asks as the loop does, and tell the state what a backend powered.

use std::fs;
use std::time::Duration;

use koke_policy::contract::Event;
use koke_time::MonoTime;
use tempfile::TempDir;

use super::{PowerAnswer, PowerAsk, Resting};
use crate::config::{CONFIG_FILE, ModContext};
use crate::output::configure::HeadId;
use crate::testkit::client::{ClientSurface, ClientToplevel, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::KEY_A;

/// The heads of the two-output fixture, left to right.
const HEADS: [HeadId; 2] = [HeadId(0), HeadId(1)];

/// The fixture's state started with a `config.toml` of `text` (in a directory the caller
/// keeps for as long as the state reads it).
fn configured(fixture: &mut Fixture, text: &str) -> TempDir {
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join(CONFIG_FILE), text).expect("written");
    fixture
        .state_mut()
        .start_config(Some(dir.path().to_owned()), ModContext::Tty);
    dir
}

/// When the DPMS timeout is due, the only countdown of the fixture's state.
fn dpms_deadline(fixture: &mut Fixture) -> MonoTime {
    fixture
        .state_mut()
        .follow_idle(MonoTime::ORIGIN)
        .expect("the DPMS countdown")
}

fn before(t: MonoTime) -> MonoTime {
    MonoTime::from_since_origin(t.since_origin() - Duration::from_millis(1))
}

fn later(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("no overflow")
}

/// The two-output fixture with a one-minute DPMS timeout (and `extra` in `[power]`).
fn two_outputs_with_dpms(extra: &str) -> (Fixture, TempDir) {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let dir = configured(
        &mut fixture,
        &format!("[power]\ndpms_timeout = 60\n{extra}"),
    );
    (fixture, dir)
}

/// The DPMS timeout asks every output off for the idleness once, when it is due.
#[test]
fn the_dpms_timeout_asks_every_output_off_once() {
    let (mut fixture, _dir) = two_outputs_with_dpms("");
    let due = dpms_deadline(&mut fixture);

    fixture.state_mut().follow_idle(before(due));
    assert!(
        fixture.state_mut().take_power_requests().is_empty(),
        "not yet"
    );

    fixture.state_mut().follow_idle(due);
    assert_eq!(
        fixture.state_mut().take_power_requests(),
        HEADS.map(|head| (head, PowerAsk::IdleOff))
    );
    fixture
        .state_mut()
        .follow_idle(later(due, Duration::from_secs(3600)));
    assert!(fixture.state_mut().take_power_requests().is_empty(), "once");
}

/// Input wakes the outputs the timeout put off, and starts the countdown again; also when
/// the loop has not taken the DPMS timeout's ask yet.
#[test]
fn input_asks_the_outputs_that_are_off_on_again() {
    let (mut fixture, _dir) = two_outputs_with_dpms("");
    let due = dpms_deadline(&mut fixture);
    fixture.state_mut().follow_idle(due);
    fixture.state_mut().take_power_requests();
    for id in fixture.output_ids() {
        fixture.state_mut().set_output_powered(id, false);
    }

    fixture.key_combo(&[KEY_A]);

    assert_eq!(
        fixture.state_mut().take_power_requests(),
        HEADS.map(|head| (head, PowerAsk::Wake))
    );
    let again = fixture
        .state_mut()
        .follow_idle(due)
        .expect("counting again");
    assert!(again > due, "from the input on");

    fixture.state_mut().follow_idle(again);
    fixture.pointer_at(10.0, 10.0);
    assert_eq!(
        fixture.state_mut().take_power_requests(),
        HEADS.map(|head| (head, PowerAsk::Wake)),
        "the later ask supersedes the timeout's"
    );
    fixture.pointer_at(20.0, 10.0);
    assert!(
        fixture.state_mut().take_power_requests().is_empty(),
        "woken once"
    );
}

/// m6-plan 12.10 (a): input does not ask on an output asked off from outside (an
/// output-power client, kokectl), however long it stays off; it wakes only the outputs the
/// timeout put off.
#[test]
fn hold_input_leaves_an_output_asked_off_from_outside() {
    let (mut fixture, _dir) = two_outputs_with_dpms("");
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    fixture
        .state_mut()
        .request_output_power(right, PowerAsk::ExternalOff);
    fixture.state_mut().take_power_requests();
    fixture.state_mut().set_output_powered(right, false);

    fixture.key_combo(&[KEY_A]);
    assert!(fixture.state_mut().take_power_requests().is_empty());

    let due = dpms_deadline(&mut fixture);
    fixture.state_mut().follow_idle(due);
    fixture.state_mut().take_power_requests();
    fixture.state_mut().set_output_powered(left, false);
    fixture.key_combo(&[KEY_A]);
    assert_eq!(
        fixture.state_mut().take_power_requests(),
        HEADS.map(|head| (head, PowerAsk::Wake)),
        "the timeout's reason is taken away from both; the outside's stays (the backend's)"
    );
}

/// The input's wake is asked once. Whether the backend refused it is its own to know: each input
/// calls it, and it asks again as it sees fit (`app::always_lit`).
#[test]
fn a_refused_wake_is_the_backends_to_ask_again() {
    let (mut fixture, _dir) = two_outputs_with_dpms("");
    let due = dpms_deadline(&mut fixture);
    fixture.state_mut().follow_idle(due);
    fixture.state_mut().take_power_requests();
    for id in fixture.output_ids() {
        fixture.state_mut().set_output_powered(id, false);
    }
    fixture.key_combo(&[KEY_A]);
    fixture.state_mut().take_power_requests();

    assert!(fixture.state_mut().take_call());
    assert!(!fixture.state_mut().take_call(), "it was told");

    fixture
        .state_mut()
        .power_answered(HEADS[1], PowerAnswer::Refused);
    fixture.key_combo(&[KEY_A]);

    assert_eq!(fixture.state_mut().take_power_requests(), []);
    assert!(fixture.state_mut().take_call());
}

/// The idleness lasts until the user is active, whatever the outputs do meanwhile.
#[test]
fn the_session_rests_until_the_user_is_active() {
    let (mut fixture, _dir) = two_outputs_with_dpms("wake_on_input = false\n");
    assert_eq!(fixture.state_mut().resting(), Resting::default());
    let due = dpms_deadline(&mut fixture);
    fixture.state_mut().follow_idle(due);
    fixture.state_mut().take_power_requests();
    let first = fixture.output_ids()[0];
    fixture.state_mut().set_output_powered(first, true);
    let idle = Resting {
        idle: true,
        asleep: false,
    };
    assert_eq!(fixture.state_mut().resting(), idle);

    fixture.key_combo(&[KEY_A]);
    assert_eq!(fixture.state_mut().resting(), Resting::default());
}

/// An output the timeout put off whose head is let go (disabled, or a panel under the closed lid)
/// is not off for the idleness once that is over: the wake is the head's, not the output's.
#[test]
fn hold_the_input_wakes_a_head_whose_output_went() {
    let (mut fixture, _dir) = two_outputs_with_dpms("");
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let due = dpms_deadline(&mut fixture);
    fixture.state_mut().follow_idle(due);
    fixture.state_mut().take_power_requests();
    for id in [left, right] {
        fixture.state_mut().set_output_powered(id, false);
    }
    fixture.remove_output(right);

    fixture.key_combo(&[KEY_A]);
    assert_eq!(
        fixture.state_mut().take_power_requests(),
        HEADS.map(|head| (head, PowerAsk::Wake))
    );
    fixture.key_combo(&[KEY_A]);
    assert!(fixture.state_mut().take_power_requests().is_empty(), "once");
}

/// An output's asks wait in the order they came, with those a later one supersedes left
/// out: the timeout's off and an outside's off both stand.
#[test]
fn hold_an_outputs_asks_keep_their_reasons() {
    let (mut fixture, _dir) = two_outputs_with_dpms("");
    let left = fixture.output_ids()[0];
    let due = dpms_deadline(&mut fixture);
    fixture.state_mut().follow_idle(due);
    fixture
        .state_mut()
        .request_output_power(left, PowerAsk::ExternalOff);

    assert_eq!(
        fixture.state_mut().take_power_requests(),
        [
            (HEADS[0], PowerAsk::IdleOff),
            (HEADS[0], PowerAsk::ExternalOff),
            (HEADS[1], PowerAsk::IdleOff)
        ]
    );
}

/// Input that comes while every output is on asks nothing.
#[test]
fn input_while_the_outputs_are_on_asks_nothing() {
    let (mut fixture, _dir) = two_outputs_with_dpms("");
    fixture.key_combo(&[KEY_A]);
    fixture.pointer_at(10.0, 10.0);
    assert!(fixture.state_mut().take_power_requests().is_empty());
}

/// Without `wake_on_input`, input leaves the outputs off.
#[test]
fn without_wake_on_input_the_outputs_stay_off() {
    let (mut fixture, _dir) = two_outputs_with_dpms("wake_on_input = false\n");
    for id in fixture.output_ids() {
        fixture.state_mut().set_output_powered(id, false);
    }

    fixture.key_combo(&[KEY_A]);

    assert!(fixture.state_mut().take_power_requests().is_empty());
}

/// Maps a window of `client` and makes it fullscreen (on the first output).
fn map_fullscreen(fixture: &mut Fixture, client: &mut TestClient) -> ClientToplevel {
    let toplevel = fixture.map_toplevel(client).expect("a mapped toplevel");
    client.set_fullscreen(toplevel).expect("a request");
    fixture.roundtrip(client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("acked");
    fixture.roundtrip(client).expect("a roundtrip");
    toplevel
}

/// m2-plan 3.26: with `disable_on_fullscreen` (the default), a fullscreen window shown
/// holds the DPMS timeout back; without it, it does not.
#[test]
fn a_fullscreen_window_holds_the_dpms_timeout_back_when_configured() {
    for (extra, held) in [("", true), ("disable_on_fullscreen = false\n", false)] {
        let (mut fixture, _dir) = two_outputs_with_dpms(extra);
        let due = dpms_deadline(&mut fixture);
        let mut client = fixture.connect().expect("a client");
        map_fullscreen(&mut fixture, &mut client);

        fixture
            .state_mut()
            .follow_idle(later(due, Duration::from_secs(3600)));

        let asked = fixture.state_mut().take_power_requests();
        assert_eq!(asked.is_empty(), held, "{extra:?}: {asked:?}");
    }
}

/// An idle inhibitor on a shown window holds the DPMS timeout back; once it goes, the
/// countdown starts from then.
#[test]
fn an_idle_inhibitor_holds_the_dpms_timeout_back() {
    let (mut fixture, _dir) = two_outputs_with_dpms("");
    let due = dpms_deadline(&mut fixture);
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("a window");
    let inhibitor = client
        .inhibit_idle(ClientSurface::Toplevel(toplevel))
        .expect("an inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let late = later(due, Duration::from_secs(3600));
    fixture.state_mut().follow_idle(late);
    assert!(fixture.state_mut().take_power_requests().is_empty());

    client.destroy_idle_inhibitor(inhibitor);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let again = fixture.state_mut().follow_idle(late).expect("counting");
    assert_eq!(again, later(late, Duration::from_secs(60)));
    fixture.state_mut().follow_idle(again);
    assert_eq!(fixture.state_mut().take_power_requests().len(), 2);
}

/// The DPMS timeout counts only while an output is lit (CP-M2-5): a session paused (every
/// output dark, still powered) longer than the timeout asks nothing, so that the user comes
/// back to lit outputs; the countdown starts again at the activation.
#[test]
fn the_dpms_timeout_does_not_count_while_no_output_is_lit() {
    let (mut fixture, _dir) = two_outputs_with_dpms("");
    let due = dpms_deadline(&mut fixture);
    let ids = fixture.output_ids();
    for &id in &ids {
        fixture.state_mut().set_output_lit(id, false);
    }
    fixture.state_mut().follow_idle(before(due));

    let back = later(due, Duration::from_secs(3600));
    fixture.state_mut().follow_idle(back);
    assert!(
        fixture.state_mut().take_power_requests().is_empty(),
        "nothing while the session is paused"
    );
    for &id in &ids {
        fixture.state_mut().set_output_lit(id, true);
    }

    let again = fixture
        .state_mut()
        .follow_idle(back)
        .expect("counting again");
    assert_eq!(again, later(back, Duration::from_secs(60)));
    fixture.state_mut().follow_idle(again);
    assert_eq!(
        fixture.state_mut().take_power_requests(),
        HEADS.map(|head| (head, PowerAsk::IdleOff))
    );
}

/// `dpms_timeout = 0` never powers the outputs off; a reload that sets one starts its
/// countdown, and one that leaves `[power]` as it was does not start it again.
#[test]
fn the_dpms_timeout_follows_the_configuration() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let dir = configured(&mut fixture, "[power]\ndpms_timeout = 0\n");
    assert_eq!(fixture.state_mut().follow_idle(MonoTime::ORIGIN), None);

    fs::write(dir.path().join(CONFIG_FILE), "[power]\ndpms_timeout = 60\n").expect("written");
    fixture.state_mut().reload_config().expect("reloaded");
    let due = dpms_deadline(&mut fixture);

    fs::write(
        dir.path().join(CONFIG_FILE),
        "[power]\ndpms_timeout = 60\n[cursor]\nsize = 32\n",
    )
    .expect("written");
    fixture.state_mut().reload_config().expect("reloaded");
    assert_eq!(dpms_deadline(&mut fixture), due, "not started again");
}

/// The policy's world shows which outputs the backend powered, and the policy is told when
/// that changes.
#[test]
fn the_policy_sees_which_outputs_are_powered() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let right = fixture.output_ids()[1];
    let told = |fixture: &Fixture| {
        fixture
            .state()
            .policy_events()
            .iter()
            .filter_map(|event| match event {
                Event::OutputsChanged(outputs) => {
                    Some(outputs.iter().map(|o| o.powered).collect::<Vec<_>>())
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let before = told(&fixture).len();

    fixture.state_mut().set_output_powered(right, false);
    fixture.state_mut().set_output_powered(right, false);
    fixture.state_mut().set_output_powered(right, true);

    assert_eq!(
        told(&fixture)[before..],
        [vec![true, false], vec![true, true]],
        "once per change"
    );
}

/// An ask for an output that went is dropped.
#[test]
fn an_ask_for_an_output_that_went_is_dropped() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    fixture
        .state_mut()
        .request_output_power(left, PowerAsk::ExternalOff);
    fixture
        .state_mut()
        .request_output_power(right, PowerAsk::ExternalOff);

    fixture.remove_output(right);

    assert_eq!(
        fixture.state_mut().take_power_requests(),
        [(HeadId(0), PowerAsk::ExternalOff)]
    );
}

/// The input's wake is the head's until the loop takes it: an output made anew on the head
/// meanwhile is woken, and so is a monitor whose output went. An off goes with its output.
#[test]
fn a_wake_the_loop_has_not_taken_outlives_its_output() {
    let (mut fixture, _dir) = two_outputs_with_dpms("");
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let due = dpms_deadline(&mut fixture);
    fixture.state_mut().follow_idle(due);
    fixture.state_mut().take_power_requests();
    for id in [left, right] {
        fixture.state_mut().set_output_powered(id, false);
    }
    fixture.key_combo(&[KEY_A]);
    fixture
        .state_mut()
        .request_output_power(right, PowerAsk::ExternalOff);
    let frame = fixture.state().output_frame(right).expect("its frame");
    fixture.remove_output(right);
    let anew = fixture.plug_output("anew", frame, HEADS[1]);
    fixture.state_mut().set_output_powered(anew, false);

    assert_eq!(
        fixture.state_mut().take_power_requests(),
        HEADS.map(|head| (head, PowerAsk::Wake))
    );
}

#[test]
fn remote_input_wakes_idle_outputs() {
    for keyboard in [false, true] {
        let (mut f, _dir) = two_outputs_with_dpms("");
        let mut c = f.connect().unwrap();
        let due = dpms_deadline(&mut f);
        f.state_mut().follow_idle(due);
        f.state_mut().take_power_requests();
        for id in f.output_ids() {
            f.state_mut().set_output_powered(id, false);
        }
        if keyboard {
            c.start_virtual_keyboard().unwrap();
            c.virtual_key(KEY_A, true).unwrap();
        } else {
            c.virtual_pointer(None)
                .unwrap()
                .motion_absolute(0, 1, 1, 2, 2);
        }
        f.roundtrip(&mut c).unwrap();
        assert_eq!(
            f.state_mut().take_power_requests(),
            HEADS.map(|head| (head, PowerAsk::Wake))
        );
    }
}
