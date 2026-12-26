// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (ADR-046): the gamma controls on the wire, against the headless fixture, whose tests
//! stand in for the backend: they tell the state the steps of an output's ramps
//! (`set_gamma_steps`), read the output's correction as the loop does, and tell what KMS
//! refused (`gamma_ramp_refused`).

use smithay::reexports::wayland_protocols_wlr::gamma_control::v1::server::{
    zwlr_gamma_control_manager_v1 as manager, zwlr_gamma_control_v1 as control,
};
use std::os::fd::AsFd as _;

use wayland_client::backend::WaylandError;

use crate::app::census_keys::SHELL_GAMMA_CONTROLS;
use crate::input::OutputId;
use crate::output::correction::GammaRamp;
use crate::protocols::protocol_xml::Element::{Event, Request};
use crate::protocols::protocol_xml::Gate::Since;
use crate::protocols::protocol_xml::{GAMMA_CONTROL, GateRow, ProtocolXml};
use crate::testkit::client::{ClientError, ClientGammaControl, GammaEvent, TestClient};
use crate::testkit::fixture::{Fixture, FixtureError};

/// The name of the fixture's first output (`wl_output.name`).
const FIRST: &str = "fixture-1";
/// The name of the two-output fixture's second output.
const SECOND: &str = "fixture-2";
/// `zwlr_gamma_control_v1.error.invalid_gamma`.
const INVALID_GAMMA: u32 = 1;

const WARM: [u16; 6] = [0, 65535, 0, 40000, 0, 20000];
const COLD: [u16; 6] = [0, 30000, 0, 40000, 0, 65535];

/// A fixture of two outputs whose CRTCs take ramps of two steps.
fn two_outputs() -> (Fixture, [OutputId; 2]) {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [first, second] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    for id in [first, second] {
        fixture.state_mut().set_gamma_steps(id, Some(2));
    }
    (fixture, [first, second])
}

/// A gamma control of output `name`, told its first event.
fn control(fixture: &mut Fixture, client: &mut TestClient, name: &str) -> ClientGammaControl {
    let control = client.gamma_control(name).expect("a control");
    fixture.roundtrip(client).expect("a roundtrip");
    control
}

fn ramp_of(fixture: &mut Fixture, id: OutputId) -> Option<GammaRamp> {
    fixture.state_mut().output_correction(id).ramp
}

fn ramp(table: &[u16]) -> Option<GammaRamp> {
    GammaRamp::from_table(table)
}

#[test]
fn version_gate_the_global_is_of_version_1_to_an_ordinary_client() {
    let mut fixture = Fixture::new().expect("a fixture");
    let client = fixture.connect().expect("a client");
    assert_eq!(
        client.global_version("zwlr_gamma_control_manager_v1"),
        Some(1)
    );
}

#[test]
fn a_control_is_told_the_steps_and_sets_its_outputs_ramp() {
    let (mut fixture, [first, second]) = two_outputs();
    let mut client = fixture.connect().expect("a client");
    let warm = control(&mut fixture, &mut client, FIRST);
    assert_eq!(client.gamma_events(warm), [GammaEvent::Size(2)]);
    assert_eq!(ramp_of(&mut fixture, first), None, "nothing set yet");

    client.set_gamma(warm, &WARM);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(ramp_of(&mut fixture, first), ramp(&WARM));
    assert_eq!(ramp_of(&mut fixture, second), None, "another output's");

    client.set_gamma(warm, &COLD);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        ramp_of(&mut fixture, first),
        ramp(&COLD),
        "the last one set"
    );
    assert_eq!(client.gamma_events(warm), [GammaEvent::Size(2)]);
}

/// wlsunset writes each table into the one file it made, and leaves the offset where it is.
#[test]
fn a_file_the_client_writes_again_is_read_at_each_request() {
    use std::os::unix::fs::FileExt as _;
    let bytes = |table: &[u16]| -> Vec<u8> { table.iter().flat_map(|v| v.to_ne_bytes()).collect() };
    let (mut fixture, [first, _]) = two_outputs();
    let mut client = fixture.connect().expect("a client");
    let control = control(&mut fixture, &mut client, FIRST);
    let file = std::fs::File::from(
        rustix::fs::memfd_create("gamma", rustix::fs::MemfdFlags::CLOEXEC).expect("a memfd"),
    );
    for table in [WARM, COLD] {
        file.write_all_at(&bytes(&table), 0).expect("a table");
        client.set_gamma_file(control, file.as_fd());
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(ramp_of(&mut fixture, first), ramp(&table));
    }
}

/// One control an output: the first keeps it, and a second is told `failed`, whichever client
/// asks; once the first goes, the next one asked is granted.
#[test]
fn a_second_control_of_an_output_fails_and_the_first_keeps_it() {
    let (mut fixture, [first, _]) = two_outputs();
    let mut one = fixture.connect().expect("a client");
    let mut other = fixture.connect().expect("another client");
    let holder = control(&mut fixture, &mut one, FIRST);
    one.set_gamma(holder, &WARM);
    fixture.roundtrip(&mut one).expect("a roundtrip");

    let same_client = control(&mut fixture, &mut one, FIRST);
    let refused = control(&mut fixture, &mut other, FIRST);
    let elsewhere = control(&mut fixture, &mut other, SECOND);
    assert_eq!(one.gamma_events(same_client), [GammaEvent::Failed]);
    assert_eq!(other.gamma_events(refused), [GammaEvent::Failed]);
    assert_eq!(other.gamma_events(elsewhere), [GammaEvent::Size(2)]);

    // A control that failed is inert, and its going takes nothing from the one that holds.
    other.set_gamma(refused, &COLD);
    other.destroy_gamma_control(refused);
    fixture.roundtrip(&mut other).expect("a roundtrip");
    assert_eq!(ramp_of(&mut fixture, first), ramp(&WARM));
    assert_eq!(one.gamma_events(holder), [GammaEvent::Size(2)]);

    one.destroy_gamma_control(holder);
    fixture.roundtrip(&mut one).expect("a roundtrip");
    let next = control(&mut fixture, &mut other, FIRST);
    assert_eq!(other.gamma_events(next), [GammaEvent::Size(2)]);
}

#[test]
fn the_ramp_goes_with_its_control_and_with_its_client() {
    let (mut fixture, [first, second]) = two_outputs();
    let mut client = fixture.connect().expect("a client");
    let one = control(&mut fixture, &mut client, FIRST);
    let two = control(&mut fixture, &mut client, SECOND);
    client.set_gamma(one, &WARM);
    client.set_gamma(two, &WARM);
    client.destroy_gamma_control_manager();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(ramp_of(&mut fixture, first), ramp(&WARM));

    client.destroy_gamma_control(one);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(ramp_of(&mut fixture, first), None);
    assert_eq!(ramp_of(&mut fixture, second), ramp(&WARM));

    fixture.disconnect(client).expect("the client goes");
    assert_eq!(ramp_of(&mut fixture, second), None);
}

/// The headless and nested backends tell no steps: their outputs take no ramp. So does a CRTC
/// without GAMMA_LUT, or whose GAMMA_LUT_SIZE is 0.
#[test]
fn a_control_of_an_output_without_a_gamma_ramp_fails() {
    let mut fixture = Fixture::new().expect("a fixture");
    let [only] = fixture.output_ids()[..] else {
        panic!("one output");
    };
    let mut client = fixture.connect().expect("a client");
    let untold = control(&mut fixture, &mut client, FIRST);
    assert_eq!(client.gamma_events(untold), [GammaEvent::Failed]);

    for steps in [None, Some(0), Some(super::MAX_STEPS + 1)] {
        fixture.state_mut().set_gamma_steps(only, steps);
        let control = control(&mut fixture, &mut client, FIRST);
        assert_eq!(
            client.gamma_events(control),
            [GammaEvent::Failed],
            "{steps:?}"
        );
    }
    assert_eq!(fixture.census().count(SHELL_GAMMA_CONTROLS), 0);
}

/// A client can win no more after its output went: it is told once, and what it sets then is
/// ignored.
#[test]
fn a_control_fails_once_as_its_output_goes() {
    let (mut fixture, [_, second]) = two_outputs();
    let mut client = fixture.connect().expect("a client");
    let control = control(&mut fixture, &mut client, SECOND);
    client.set_gamma(control, &WARM);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert!(fixture.state_mut().remove_output(second));
    client.set_gamma(control, &COLD);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.gamma_events(control),
        [GammaEvent::Size(2), GammaEvent::Failed]
    );
    assert_eq!(ramp_of(&mut fixture, second), None);
    assert_eq!(fixture.census().count(SHELL_GAMMA_CONTROLS), 0);
}

#[test]
fn a_ramp_the_backend_refuses_fails_its_control_and_goes() {
    let (mut fixture, [first, _]) = two_outputs();
    let mut client = fixture.connect().expect("a client");
    let refused = control(&mut fixture, &mut client, FIRST);
    client.set_gamma(refused, &WARM);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.state_mut().gamma_ramp_refused(first);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.gamma_events(refused),
        [GammaEvent::Size(2), GammaEvent::Failed]
    );
    assert_eq!(ramp_of(&mut fixture, first), None);
    let again = control(&mut fixture, &mut client, FIRST);
    assert_eq!(client.gamma_events(again), [GammaEvent::Size(2)]);
}

/// The XML: a table that is not three times the gamma size is a protocol error.
#[test]
fn a_table_of_the_wrong_size_is_invalid_gamma_and_ends_the_client() {
    for table in [&WARM[..4], &[0; 9]] {
        let (mut fixture, [first, _]) = two_outputs();
        let mut client = fixture.connect().expect("a client");
        let control = control(&mut fixture, &mut client, FIRST);
        client.set_gamma(control, &WARM);
        fixture.roundtrip(&mut client).expect("a roundtrip");

        client.set_gamma(control, table);
        match fixture.roundtrip(&mut client) {
            Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => {
                assert_eq!(e.code, INVALID_GAMMA);
                assert_eq!(e.object_interface, "zwlr_gamma_control_v1");
            }
            other => panic!("no protocol error: {other:?}"),
        }
        assert_eq!(ramp_of(&mut fixture, first), None, "its ramp went with it");
    }
}

/// A pipe is not read (nobody may ever write to it): the control fails, and the client goes
/// on.
#[test]
fn a_table_in_a_pipe_fails_the_control_without_waiting() {
    let (mut fixture, [first, _]) = two_outputs();
    let mut client = fixture.connect().expect("a client");
    let piped = control(&mut fixture, &mut client, FIRST);
    client.set_gamma(piped, &WARM);
    let (reader, _writer) = rustix::pipe::pipe().expect("a pipe");

    client.set_gamma_file(piped, reader.as_fd());
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.gamma_events(piped),
        [GammaEvent::Size(2), GammaEvent::Failed]
    );
    assert_eq!(ramp_of(&mut fixture, first), None);
    assert_eq!(fixture.census().count(SHELL_GAMMA_CONTROLS), 0);
}

#[test]
fn the_controls_are_counted_until_they_or_their_client_go() {
    let (mut fixture, _) = two_outputs();
    let mut client = fixture.connect().expect("a client");
    let one = control(&mut fixture, &mut client, FIRST);
    control(&mut fixture, &mut client, SECOND);
    assert_eq!(fixture.census().count(SHELL_GAMMA_CONTROLS), 2);

    client.destroy_gamma_control(one);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.census().count(SHELL_GAMMA_CONTROLS), 1);

    fixture.disconnect(client).expect("the client goes");
    assert_eq!(fixture.census().count(SHELL_GAMMA_CONTROLS), 0);
}

const MANAGER: &str = "zwlr_gamma_control_manager_v1";
const CONTROL: &str = "zwlr_gamma_control_v1";

/// What this module sends and takes: the protocol has one version.
const GATES: [GateRow; 6] = [
    (
        MANAGER,
        Request("get_gamma_control"),
        Since(manager::REQ_GET_GAMMA_CONTROL_SINCE),
    ),
    (
        MANAGER,
        Request("destroy"),
        Since(manager::REQ_DESTROY_SINCE),
    ),
    (CONTROL, Event("gamma_size"), Since(1)),
    (CONTROL, Event("failed"), Since(1)),
    (
        CONTROL,
        Request("set_gamma"),
        Since(control::REQ_SET_GAMMA_SINCE),
    ),
    (
        CONTROL,
        Request("destroy"),
        Since(control::REQ_DESTROY_SINCE),
    ),
];

/// ADR-030 decision 2: every event and request against the XML's copy
/// (wayland-protocols-wlr 0.3.12).
#[test]
fn version_gate_every_event_and_request_against_the_xml() {
    let xml = ProtocolXml::read(&GAMMA_CONTROL);
    assert_eq!(
        xml.gate_mismatches(super::VERSION, &GATES),
        Vec::<String>::new()
    );
}
