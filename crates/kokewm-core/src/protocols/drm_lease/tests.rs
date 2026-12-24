// SPDX-License-Identifier: GPL-3.0-or-later
//! drm-lease-v1 on the wire (ADR-044), against the headless fixture, whose tests stand in
//! for the TTY mode: they list the global, say what is on offer, and answer the leases asked
//! for.

use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;

use wayland_client::backend::WaylandError;

use super::{DrmLeaseHandler as _, LeaseId, Offer};
use crate::protocols::protocol_xml::Element::{Event, Request};
use crate::protocols::protocol_xml::Gate::Since;
use crate::protocols::protocol_xml::{DRM_LEASE, GateRow, ProtocolXml};
use crate::testkit::client::{
    ClientError, ClientLeaseConnector, LeaseAnswer, LeaseTold, TestClient,
};
use crate::testkit::fixture::{Fixture, FixtureError};

const GLOBAL: &str = "wp_drm_lease_device_v1";
const HEADSET: u32 = 77;
const OTHER: u32 = 78;
const DUPLICATE_CONNECTOR: u32 = 1;
const EMPTY_LEASE: u32 = 2;

fn offer(connector: u32, name: &str) -> Offer {
    Offer {
        connector,
        name: name.into(),
        description: format!("the monitor on {name}"),
    }
}

fn told(at: usize, connector: u32, name: &str) -> LeaseTold {
    LeaseTold::Offered(
        ClientLeaseConnector(at),
        name.into(),
        format!("the monitor on {name}"),
        connector,
    )
}

fn any_fd() -> io::Result<OwnedFd> {
    Ok(File::open("/dev/null")?.into())
}

fn greet(fixture: &mut Fixture) {
    fixture
        .state_mut()
        .greet_lease_clients(any_fd)
        .expect("the fds open");
}

/// A fixture with the global listed and `offers`, and a client greeted.
fn offering(offers: Vec<Offer>) -> (Fixture, TestClient) {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().list_lease_device(true);
    fixture.state_mut().offer_leases(offers);
    let mut client = fixture.connect().expect("a client");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    greet(&mut fixture);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (fixture, client)
}

fn error_code(result: Result<(), FixtureError>) -> Option<u32> {
    match result {
        Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => Some(e.code),
        _ => None,
    }
}

#[test]
fn the_global_is_listed_only_while_the_backend_says_so() {
    let mut fixture = Fixture::new().expect("a fixture");
    let version = |fixture: &mut Fixture| {
        let client = fixture.connect().expect("a client");
        client.global_version(GLOBAL)
    };
    assert_eq!(version(&mut fixture), None, "no backend listed it");
    fixture.state_mut().list_lease_device(true);
    assert!(fixture.state_mut().list_lease_device(true).is_none());
    assert_eq!(version(&mut fixture), Some(super::VERSION));
    assert!(fixture.state_mut().list_lease_device(false).is_some());
    assert_eq!(version(&mut fixture), None);
    assert!(fixture.state_mut().list_lease_device(false).is_none());
}

#[test]
fn a_client_is_told_nothing_before_the_fd_then_all_that_is_on_offer() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().list_lease_device(true);
    fixture
        .state_mut()
        .offer_leases(vec![offer(HEADSET, "DP-3"), offer(OTHER, "DP-4")]);
    let mut client = fixture.connect().expect("a client");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(fixture.state_mut().drm_leases().has_ungreeted());
    fixture
        .state_mut()
        .offer_leases(vec![offer(OTHER, "DP-4"), offer(HEADSET, "DP-3")]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.take_lease_told(), []);

    let refused = fixture
        .state_mut()
        .greet_lease_clients(|| Err(io::ErrorKind::PermissionDenied.into()));
    assert!(refused.is_err());
    assert!(fixture.state_mut().drm_leases().has_ungreeted(), "later");

    greet(&mut fixture);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!fixture.state_mut().drm_leases().has_ungreeted());
    assert_eq!(
        client.take_lease_told(),
        [
            LeaseTold::Fd,
            told(0, OTHER, "DP-4"),
            told(1, HEADSET, "DP-3"),
            LeaseTold::Done
        ]
    );
}

#[test]
fn a_device_with_nothing_on_offer_says_done() {
    let (_fixture, mut client) = offering(Vec::new());
    assert_eq!(client.take_lease_told(), [LeaseTold::Fd, LeaseTold::Done]);
}

#[test]
fn a_change_of_the_offers_is_told_once_and_ends_with_done() {
    let (mut fixture, mut client) = offering(vec![offer(HEADSET, "DP-3")]);
    client.take_lease_told();

    let both = vec![offer(HEADSET, "DP-3"), offer(OTHER, "DP-4")];
    fixture.state_mut().offer_leases(both.clone());
    fixture.state_mut().offer_leases(both);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.take_lease_told(),
        [told(1, OTHER, "DP-4"), LeaseTold::Done]
    );

    fixture.state_mut().offer_leases(vec![offer(OTHER, "DP-4")]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.take_lease_told(),
        [
            LeaseTold::Withdrawn(ClientLeaseConnector(0)),
            LeaseTold::Done
        ]
    );

    let another = Offer {
        description: "another monitor".into(),
        ..offer(OTHER, "DP-4")
    };
    fixture.state_mut().offer_leases(vec![another]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.take_lease_told(),
        [
            LeaseTold::Withdrawn(ClientLeaseConnector(1)),
            LeaseTold::Offered(
                ClientLeaseConnector(2),
                "DP-4".into(),
                "another monitor".into(),
                OTHER
            ),
            LeaseTold::Done
        ],
        "another monitor is another offer"
    );
}

/// A client that keeps its binding of a global listed no longer still learns what is on offer.
#[test]
fn a_binding_outlives_the_listing_of_the_global() {
    let (mut fixture, mut client) = offering(vec![offer(HEADSET, "DP-3")]);
    client.take_lease_told();
    fixture.state_mut().offer_leases(Vec::new());
    fixture.state_mut().list_lease_device(false);
    fixture
        .state_mut()
        .offer_leases(vec![offer(HEADSET, "DP-3")]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.take_lease_told(),
        [
            LeaseTold::Withdrawn(ClientLeaseConnector(0)),
            LeaseTold::Done,
            told(1, HEADSET, "DP-3"),
            LeaseTold::Done
        ]
    );
}

#[test]
fn a_lease_is_asked_granted_and_finished_once() {
    let (mut fixture, mut client) = offering(vec![offer(HEADSET, "DP-3"), offer(OTHER, "DP-4")]);
    let lease = client
        .ask_lease(&[ClientLeaseConnector(1), ClientLeaseConnector(0)])
        .expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let asks = fixture.state_mut().drm_leases().take_asks();
    let [ask] = &asks[..] else {
        panic!("one ask: {asks:?}");
    };
    assert_eq!(ask.connectors, [OTHER, HEADSET]);
    assert_eq!(fixture.state_mut().drm_leases().take_asks(), []);

    let fd = any_fd().expect("an fd");
    let leases = fixture.state_mut().drm_leases();
    leases.grant(ask.id, fd);
    leases.finish(ask.id);
    leases.finish(ask.id);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.lease_answers(lease),
        [LeaseAnswer::Granted, LeaseAnswer::Finished]
    );
    assert!(client.take_lease_fd(lease).is_some());

    client.destroy_lease(lease);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        fixture.state_mut().drm_leases().take_ended(),
        [],
        "it had ended already"
    );
}

/// The leases a client destroys, or dies with, are told; one it destroys before it was
/// answered is not even asked.
#[test]
fn a_lease_its_client_gives_up_is_told() {
    let (mut fixture, mut client) = offering(vec![offer(HEADSET, "DP-3")]);
    let given_up = client.ask_lease(&[ClientLeaseConnector(0)]).expect("one");
    client.destroy_lease(given_up);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state_mut().drm_leases().take_asks(), []);
    assert_eq!(fixture.state_mut().drm_leases().take_ended(), []);

    let granted = |client: &mut TestClient, fixture: &mut Fixture| -> LeaseId {
        fixture.roundtrip(client).expect("a roundtrip");
        let leases = fixture.state_mut().drm_leases();
        let id = leases.take_asks()[0].id;
        leases.grant(id, any_fd().expect("an fd"));
        id
    };
    let destroyed = client.ask_lease(&[ClientLeaseConnector(0)]).expect("one");
    let first = granted(&mut client, &mut fixture);
    client.destroy_lease(destroyed);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state_mut().drm_leases().take_ended(), [first]);

    client.ask_lease(&[ClientLeaseConnector(0)]).expect("one");
    let second = granted(&mut client, &mut fixture);
    drop(client);
    let mut other = fixture.connect().expect("a client");
    fixture.roundtrip(&mut other).expect("a roundtrip");
    assert_eq!(fixture.state_mut().drm_leases().take_ended(), [second]);
}

/// A connector withdrawn before the request is submitted refuses the lease; the connector's
/// object destroyed does not.
#[test]
fn a_request_with_a_withdrawn_connector_is_finished_not_an_error() {
    let (mut fixture, mut client) = offering(vec![offer(HEADSET, "DP-3")]);
    let request = client
        .lease_request(&[ClientLeaseConnector(0)])
        .expect("a request");
    fixture.state_mut().offer_leases(Vec::new());
    fixture
        .state_mut()
        .offer_leases(vec![offer(HEADSET, "DP-3")]);
    let refused = client.submit_lease(request);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.lease_answers(refused), [LeaseAnswer::Finished]);
    assert_eq!(fixture.state_mut().drm_leases().take_asks(), []);

    let again = client
        .lease_request(&[ClientLeaseConnector(1)])
        .expect("a request");
    client.destroy_lease_connector(ClientLeaseConnector(1));
    client.submit_lease(again);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state_mut().drm_leases().take_asks().len(), 1);
}

#[test]
fn a_released_device_offers_nothing_more_but_its_connectors_are_withdrawn() {
    let (mut fixture, mut client) = offering(vec![offer(HEADSET, "DP-3")]);
    let lease = client.ask_lease(&[ClientLeaseConnector(0)]).expect("one");
    client.take_lease_told();
    client.release_lease_device();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let another = offer(HEADSET + 1, "DP-4");
    fixture.state_mut().offer_leases(vec![another]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.take_lease_told(),
        [
            LeaseTold::Released,
            LeaseTold::Withdrawn(ClientLeaseConnector(0))
        ]
    );
    assert_eq!(client.lease_answers(lease), []);
    assert_eq!(fixture.state_mut().drm_leases().take_asks().len(), 1);
}

#[test]
fn a_connector_requested_twice_and_a_lease_of_none_are_errors() {
    let (mut fixture, mut client) = offering(vec![offer(HEADSET, "DP-3")]);
    client
        .ask_lease(&[ClientLeaseConnector(0), ClientLeaseConnector(0)])
        .expect("a request");
    let twice = fixture.roundtrip(&mut client);
    assert_eq!(error_code(twice), Some(DUPLICATE_CONNECTOR));

    let mut client = fixture.connect().expect("a client");
    client.ask_lease(&[]).expect("a request");
    let empty = fixture.roundtrip(&mut client);
    assert_eq!(error_code(empty), Some(EMPTY_LEASE));
    assert_eq!(fixture.state_mut().drm_leases().take_asks(), []);
}

const DEVICE: &str = "wp_drm_lease_device_v1";
const CONNECTOR: &str = "wp_drm_lease_connector_v1";
const REQUEST: &str = "wp_drm_lease_request_v1";
const LEASE: &str = "wp_drm_lease_v1";

const GATES: [GateRow; 17] = [
    (DEVICE, Request("create_lease_request"), Since(1)),
    (DEVICE, Request("release"), Since(1)),
    (DEVICE, Event("drm_fd"), Since(1)),
    (DEVICE, Event("connector"), Since(1)),
    (DEVICE, Event("done"), Since(1)),
    (DEVICE, Event("released"), Since(1)),
    (CONNECTOR, Event("name"), Since(1)),
    (CONNECTOR, Event("description"), Since(1)),
    (CONNECTOR, Event("connector_id"), Since(1)),
    (CONNECTOR, Event("done"), Since(1)),
    (CONNECTOR, Event("withdrawn"), Since(1)),
    (CONNECTOR, Request("destroy"), Since(1)),
    (REQUEST, Request("request_connector"), Since(1)),
    (REQUEST, Request("submit"), Since(1)),
    (LEASE, Event("lease_fd"), Since(1)),
    (LEASE, Event("finished"), Since(1)),
    (LEASE, Request("destroy"), Since(1)),
];

#[test]
fn version_gate_the_table_agrees_with_the_xml() {
    assert_eq!(
        ProtocolXml::read(&DRM_LEASE).gate_mismatches(super::VERSION, &GATES),
        Vec::<String>::new()
    );
}
