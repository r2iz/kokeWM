// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan 4.4 and 4.4a's output-power rows, C-11): the power controls on the wire,
//! against the headless fixture, whose tests stand in for the backend: they take the asks
//! as the loop does, tell the state what the backend powered (`set_output_powered`), and
//! answer what it did not carry out (`power_answered`).

use smithay::reexports::wayland_protocols_wlr::output_power_management::v1::server::{
    zwlr_output_power_manager_v1 as manager, zwlr_output_power_v1 as power,
};
use wayland_client::backend::WaylandError;

use crate::app::PowerAnswer;
use crate::app::PowerAsk;
use crate::app::census_keys::SHELL_OUTPUT_POWERS;
use crate::output::configure::HeadId;
use crate::protocols::protocol_xml::Element::{Event, Request};
use crate::protocols::protocol_xml::Gate::Since;
use crate::protocols::protocol_xml::{GateRow, OUTPUT_POWER_MANAGEMENT, ProtocolXml};
use crate::testkit::client::{
    ClientError, ClientOutputPower, OutputPowerEvent, POWER_OFF, POWER_ON, TestClient,
};
use crate::testkit::fixture::{Fixture, FixtureError};

/// The name of the fixture's first output (`wl_output.name`).
const FIRST: &str = "fixture-1";
/// The name of the two-output fixture's second output.
const SECOND: &str = "fixture-2";
/// `zwlr_output_power_v1.error.invalid_mode`.
const INVALID_MODE: u32 = 1;

const ON: OutputPowerEvent = OutputPowerEvent::Mode(POWER_ON);
const OFF: OutputPowerEvent = OutputPowerEvent::Mode(POWER_OFF);

/// A client of `fixture` with a power control of output `name`, told its first mode.
fn control(fixture: &mut Fixture, client: &mut TestClient, name: &str) -> ClientOutputPower {
    let control = client.output_power(name).expect("a control");
    fixture.roundtrip(client).expect("a roundtrip");
    control
}

#[test]
fn version_gate_the_global_is_of_version_1_to_an_ordinary_client() {
    let mut fixture = Fixture::new().expect("a fixture");
    let client = fixture.connect().expect("a client");
    assert_eq!(
        client.global_version("zwlr_output_power_manager_v1"),
        Some(1)
    );
}

/// A control is told its output's mode as it is made, and every change after; every control
/// of the output is told the same (no client holds an output for itself), and a control of
/// another output is not.
#[test]
fn lifetime_output_power_live_is_told_each_change_of_its_output() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [first, _] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let mut client = fixture.connect().expect("a client");
    let one = control(&mut fixture, &mut client, FIRST);
    let two = control(&mut fixture, &mut client, FIRST);
    let other = control(&mut fixture, &mut client, SECOND);
    assert_eq!(client.output_power_events(one), [ON]);

    fixture.state_mut().set_output_powered(first, false);
    fixture.state_mut().set_output_powered(first, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.output_power_events(one),
        [ON, OFF],
        "once per change"
    );
    assert_eq!(client.output_power_events(two), [ON, OFF]);
    assert_eq!(client.output_power_events(other), [ON]);

    let late = control(&mut fixture, &mut client, FIRST);
    assert_eq!(client.output_power_events(late), [OFF], "as it is now");
    fixture.state_mut().set_output_powered(first, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.output_power_events(one), [ON, OFF, ON]);
    assert_eq!(client.output_power_events(late), [OFF, ON]);
}

/// `set_mode` asks the backend in so many words (the outside's off, the explicit on), with
/// nothing told until the backend powers the output.
#[test]
fn set_mode_asks_the_output_off_from_outside_and_on_in_so_many_words() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let first = control(&mut fixture, &mut client, FIRST);
    let second = control(&mut fixture, &mut client, SECOND);

    client.set_output_power_mode(second, POWER_OFF);
    client.set_output_power_mode(first, POWER_OFF);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state_mut().take_power_requests(),
        [
            (HeadId(0), PowerAsk::ExternalOff),
            (HeadId(1), PowerAsk::ExternalOff)
        ]
    );
    assert_eq!(client.output_power_events(first), [ON], "not yet changed");

    client.set_output_power_mode(first, POWER_ON);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state_mut().take_power_requests(),
        [(HeadId(0), PowerAsk::ExplicitOn)]
    );
}

/// A client's off and on over and over between two loop iterations leave the last of each
/// kind (`PowerAsk::supersedes`): the asks do not pile up.
#[test]
fn a_clients_asks_do_not_pile_up_between_two_iterations() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let control = control(&mut fixture, &mut client, FIRST);
    for _ in 0..100 {
        client.set_output_power_mode(control, POWER_OFF);
        client.set_output_power_mode(control, POWER_ON);
    }
    client.set_output_power_mode(control, POWER_OFF);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        fixture.state_mut().take_power_requests(),
        [
            (HeadId(0), PowerAsk::ExplicitOn),
            (HeadId(0), PowerAsk::ExternalOff)
        ]
    );
}

/// KMS refusing the power (at once, or at the flip) leaves the output as it was: each of its
/// controls is told that mode again.
#[test]
fn a_refused_power_tells_the_mode_the_output_kept() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let asking = control(&mut fixture, &mut client, FIRST);
    let watching = control(&mut fixture, &mut client, FIRST);
    client.set_output_power_mode(asking, POWER_OFF);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.state_mut().take_power_requests();

    fixture
        .state_mut()
        .power_answered(HeadId(0), PowerAnswer::Refused);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.output_power_events(asking), [ON, ON]);
    assert_eq!(client.output_power_events(watching), [ON, ON]);
}

/// A backend that cannot power outputs (nested, headless): the controls whose ask it took
/// are told `failed` and are inert from then on (a nonexistent mode is no error any more);
/// the others stay live.
#[test]
fn lifetime_output_power_unsupported_fails_the_controls_that_asked_and_they_are_inert() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let asking = control(&mut fixture, &mut client, FIRST);
    let watching = control(&mut fixture, &mut client, FIRST);
    client.set_output_power_mode(asking, POWER_OFF);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let asked = fixture.state_mut().take_power_requests();
    assert_eq!(asked, [(HeadId(0), PowerAsk::ExternalOff)]);

    fixture
        .state_mut()
        .power_answered(HeadId(0), PowerAnswer::Unsupported);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.output_power_events(asking),
        [ON, OutputPowerEvent::Failed]
    );
    assert_eq!(client.output_power_events(watching), [ON]);

    client.set_output_power_mode(asking, 7);
    client.set_output_power_mode(asking, POWER_ON);
    fixture
        .roundtrip(&mut client)
        .expect("an inert control's requests are ignored");
    assert!(fixture.state_mut().take_power_requests().is_empty());
    let id = fixture.output_id();
    fixture.state_mut().set_output_powered(id, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.output_power_events(asking),
        [ON, OutputPowerEvent::Failed],
        "nothing after failed"
    );
    assert_eq!(client.output_power_events(watching), [ON, OFF]);
}

/// The backend's answer is about the asks it took: a control that asked after the take is
/// not failed by it.
#[test]
fn an_answer_is_about_the_asks_taken() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let control = control(&mut fixture, &mut client, FIRST);
    client.set_output_power_mode(control, POWER_OFF);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.state_mut().take_power_requests();
    fixture.state_mut().take_power_requests();

    fixture
        .state_mut()
        .power_answered(HeadId(0), PowerAnswer::Unsupported);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.output_power_events(control), [ON]);
}

/// A control of an output that goes is told `failed`; one asked of a `wl_output` whose
/// output is gone is made and told `failed` at once; neither is counted after.
#[test]
fn lifetime_output_power_of_an_output_that_went_fails() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [_, second] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let mut client = fixture.connect().expect("a client");
    let live = control(&mut fixture, &mut client, SECOND);
    let kept = control(&mut fixture, &mut client, FIRST);
    assert_eq!(fixture.census().count(SHELL_OUTPUT_POWERS), 2);

    fixture.remove_output(second);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.output_power_events(live),
        [ON, OutputPowerEvent::Failed]
    );
    let late = control(&mut fixture, &mut client, SECOND);
    assert_eq!(
        client.output_power_events(late),
        [OutputPowerEvent::Failed],
        "inert from the start"
    );
    assert_eq!(client.output_power_events(kept), [ON]);
    assert_eq!(fixture.census().count(SHELL_OUTPUT_POWERS), 1);

    client.set_output_power_mode(late, 9);
    fixture.roundtrip(&mut client).expect("ignored");
    client.destroy_output_power(late);
    client.destroy_output_power(live);
    fixture.roundtrip(&mut client).expect("a roundtrip");
}

/// `set_mode` of a mode the protocol does not have is the protocol error `invalid_mode`.
#[test]
fn a_nonexistent_mode_is_invalid_mode() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let control = control(&mut fixture, &mut client, FIRST);

    client.set_output_power_mode(control, 2);
    let refused = fixture.roundtrip(&mut client);

    assert!(
        matches!(
            &refused,
            Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e))))
                if e.code == INVALID_MODE && e.object_interface == "zwlr_output_power_v1"
        ),
        "{refused:?}"
    );
    assert!(fixture.state_mut().take_power_requests().is_empty());
}

/// The manager's `destroy` leaves the controls it made live (the XML).
#[test]
fn lifetime_output_power_manager_destroyed_keeps_its_controls() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let control = control(&mut fixture, &mut client, FIRST);
    client.destroy_output_power_manager();
    fixture.roundtrip(&mut client).expect("a roundtrip");

    client.set_output_power_mode(control, POWER_OFF);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state_mut().take_power_requests(),
        [(HeadId(0), PowerAsk::ExternalOff)]
    );
    let id = fixture.output_id();
    fixture.state_mut().set_output_powered(id, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.output_power_events(control), [ON, OFF]);
}

/// m6-plan 4.4a's ledger: the controls are counted from their making until they are
/// destroyed or their client goes.
#[test]
fn the_controls_are_counted_until_they_or_their_client_go() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let one = control(&mut fixture, &mut client, FIRST);
    control(&mut fixture, &mut client, FIRST);
    assert_eq!(fixture.census().count(SHELL_OUTPUT_POWERS), 2);

    client.destroy_output_power(one);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.census().count(SHELL_OUTPUT_POWERS), 1);

    fixture.disconnect(client).expect("the client goes");
    assert_eq!(fixture.census().count(SHELL_OUTPUT_POWERS), 0);
}

const MANAGER: &str = "zwlr_output_power_manager_v1";
const POWER: &str = "zwlr_output_power_v1";

/// What this module sends and takes (m6-plan 4.4a): the protocol has one version.
const GATES: [GateRow; 6] = [
    (
        MANAGER,
        Request("get_output_power"),
        Since(manager::REQ_GET_OUTPUT_POWER_SINCE),
    ),
    (
        MANAGER,
        Request("destroy"),
        Since(manager::REQ_DESTROY_SINCE),
    ),
    (POWER, Event("mode"), Since(1)),
    (POWER, Event("failed"), Since(1)),
    (POWER, Request("set_mode"), Since(power::REQ_SET_MODE_SINCE)),
    (POWER, Request("destroy"), Since(power::REQ_DESTROY_SINCE)),
];

/// ADR-030 decision 2 (C-36): every event and request against the XML's copy
/// (wayland-protocols-wlr 0.3.12).
#[test]
fn version_gate_every_event_and_request_against_the_xml() {
    let xml = ProtocolXml::read(&OUTPUT_POWER_MANAGEMENT);
    assert_eq!(
        xml.gate_mismatches(super::VERSION, &GATES),
        Vec::<String>::new()
    );
}
