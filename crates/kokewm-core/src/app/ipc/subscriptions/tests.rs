// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: the subscriptions on real sockets, with observations made up by the tests.

use std::os::unix::net::UnixStream;

use koke_ipc::event::{CaptureState, ConfigState, EventKind, Snapshot};
use koke_ipc::{QueueLimits, Received, Response, SubscriberLimits};
use koke_resource::census::Census;

use super::{ConnectionKey, Flushed, Subscriptions};
use crate::app::census_keys::IPC_SUBSCRIBERS;
use crate::app::ipc::observed::Observed;
use crate::app::ipc::tests::stream::StreamClient as Client;

/// The server's end (non-blocking) and the client's (non-blocking).
fn pair() -> (UnixStream, UnixStream) {
    let (server, client) = UnixStream::pair().expect("a socket pair");
    server.set_nonblocking(true).expect("non-blocking");
    client.set_nonblocking(true).expect("non-blocking");
    (server, client)
}

/// The state after `loads` configuration loads, with `sessions` captures.
fn observed(loads: u64, sessions: u32) -> Observed {
    Observed {
        snapshot: Snapshot {
            capture: Some(CaptureState {
                active: sessions > 0,
                sessions,
            }),
            config: Some(ConfigState {
                applied: false,
                message: format!("refused load {loads}"),
            }),
            ..Snapshot::default()
        },
        config_loads: loads,
    }
}

fn subscriber(
    subscriptions: &mut Subscriptions,
    kinds: &[EventKind],
) -> (ConnectionKey, UnixStream, Client) {
    let (server, client) = pair();
    let key = ConnectionKey::next();
    subscriptions
        .subscribe(key, kinds, &server)
        .expect("subscribed");
    (key, server, Client::new(client))
}

#[test]
fn a_subscriber_gets_a_snapshot_then_the_events() {
    let census = Census::default();
    let mut subscriptions = Subscriptions::new(&census);
    let (_key, _server, mut client) = subscriber(&mut subscriptions, &[]);
    assert_eq!(subscriptions.wanted(), EventKind::ALL.into_iter().collect());
    subscriptions.publish(observed(1, 0));
    subscriptions.publish(observed(2, 1));
    subscriptions.publish(observed(2, 1));
    client.read_all();
    match client.received.as_slice() {
        [
            Received::Sync {
                seq: 1,
                revision: 0,
                snapshot,
            },
            Received::Event { seq: 2, .. },
            Received::Event { seq: 3, .. },
        ] => assert_eq!(snapshot, &observed(1, 0).snapshot),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_wanted_kinds_are_those_picked() {
    let census = Census::default();
    let mut subscriptions = Subscriptions::new(&census);
    assert!(subscriptions.wanted().is_empty());
    let (a, _sa, _ca) = subscriber(&mut subscriptions, &[EventKind::Capture]);
    let (_b, _sb, _cb) = subscriber(&mut subscriptions, &[EventKind::Focus, EventKind::Capture]);
    assert_eq!(
        subscriptions.wanted(),
        [EventKind::Focus, EventKind::Capture].into_iter().collect()
    );
    subscriptions.unsubscribe(a);
    assert_eq!(subscriptions.len(), 1);
}

/// m6-plan 3 の 43: past 16 subscribers a new subscription is refused, as an error answer.
#[test]
fn subscribers_past_the_cap_are_refused() {
    let census = Census::default();
    let mut subscriptions = Subscriptions::new(&census);
    let held: Vec<_> = (0..16)
        .map(|_| subscriber(&mut subscriptions, &[]))
        .collect();
    let (server, _client) = pair();
    let refused = subscriptions
        .subscribe(ConnectionKey::next(), &[], &server)
        .expect_err("refused");
    assert!(
        matches!(
            refused.answer(),
            Response::Error {
                code: koke_ipc::ErrorCode::Refused,
                ..
            }
        ),
        "{refused}"
    );
    assert_eq!(census.snapshot().count(IPC_SUBSCRIBERS), 16);
    drop(held);
}

/// A subscriber whose client went is dropped at the next write; the census has none left.
#[test]
fn a_subscriber_whose_client_went_is_dropped_at_its_next_write() {
    let census = Census::default();
    let mut subscriptions = Subscriptions::new(&census);
    let (key, _server, client) = subscriber(&mut subscriptions, &[]);
    subscriptions.publish(observed(1, 0));
    assert_eq!(census.snapshot().count(IPC_SUBSCRIBERS), 1);
    drop(client);
    subscriptions.publish(observed(2, 0));
    assert_eq!(subscriptions.flush(key), Flushed::Gone);
    assert_eq!(subscriptions.len(), 0);
    let snapshot = census.snapshot();
    assert_eq!(
        (
            snapshot.count(IPC_SUBSCRIBERS),
            snapshot.bytes(IPC_SUBSCRIBERS)
        ),
        (0, 0)
    );
}

/// m6-plan 4.7's L2 at the subscriptions: a socket whose send buffer is small takes part of a
/// line longer than the buffer, then the events overflow the queue while that line is in
/// mid-send; the client reads whole JSON lines only, and `seq` skips at the lag alone
/// (`EventStream` checks it).
#[test]
fn an_overflow_after_a_partial_write_sends_whole_lines_and_a_lag() {
    let census = Census::default();
    let limits = SubscriberLimits {
        queue: QueueLimits {
            queued: 16 << 10,
            ..QueueLimits::default()
        },
        ..SubscriberLimits::default()
    };
    let mut subscriptions = Subscriptions::with_limits(&census, limits);
    let (_key, server, mut client) = subscriber(&mut subscriptions, &[]);
    rustix::net::sockopt::set_socket_send_buffer_size(&server, 1).expect("a small send buffer");
    let mut loads = 1;
    subscriptions.publish(observed(loads, 0));
    client.read_all();
    // The socket takes part of the next line only (12 KiB): it is in mid-send when the queue
    // overflows.
    loads += 1;
    let mut long = observed(loads, 0);
    long.snapshot.config.as_mut().unwrap().message = "m".repeat(12 << 10);
    subscriptions.publish(long);
    let unread = client.unread();
    assert!(
        !unread.is_empty() && !unread.ends_with(b"\n"),
        "a partial write: the socket holds {} bytes",
        unread.len()
    );
    // The client reads a few bytes now and then: lines are cut in the socket.
    for round in 0..400 {
        loads += 1;
        subscriptions.publish(observed(loads, 0));
        if round % 50 == 0 {
            client.read(37);
        }
    }
    assert!(
        census.snapshot().bytes(IPC_SUBSCRIBERS) > 0,
        "the subscriber holds what it was not sent"
    );
    // It reads all now: it lagged and synced again, and it hears the events after.
    for _ in 0..50 {
        client.read_all();
        loads += 1;
        subscriptions.publish(observed(loads, 0));
    }
    client.read_all();
    assert!(!client.lags().is_empty(), "it lagged");
    assert!(
        client.syncs().len() >= 2,
        "{} snapshots",
        client.syncs().len()
    );
    assert!(!client.events().is_empty());
    assert!(matches!(
        client.received.last(),
        Some(Received::Event { .. })
    ));
}

/// Many subscribers that never read are never cut off, and what they hold stays within each
/// queue's cap.
#[test]
fn many_subscribers_that_never_read_stay_within_their_caps() {
    let census = Census::default();
    let limits = SubscriberLimits {
        queue: QueueLimits {
            queued: 16 << 10,
            ..QueueLimits::default()
        },
        ..SubscriberLimits::default()
    };
    let mut subscriptions = Subscriptions::with_limits(&census, limits);
    let mut held: Vec<_> = (0..16)
        .map(|_| subscriber(&mut subscriptions, &[]))
        .collect();
    for loads in 1..2000 {
        subscriptions.publish(observed(loads, 0));
    }
    assert_eq!(subscriptions.len(), 16, "none is cut off");
    let snapshot = census.snapshot();
    assert_eq!(snapshot.count(IPC_SUBSCRIBERS), 16);
    // Each holds at most its queue and one line in mid-send.
    assert!(
        snapshot.bytes(IPC_SUBSCRIBERS) <= 16 * (16 << 10) + 16 * 512,
        "{} bytes",
        snapshot.bytes(IPC_SUBSCRIBERS)
    );
    // One reads at last: whole lines, a lag and a snapshot.
    let (_, _, client) = &mut held[3];
    for _ in 0..50 {
        client.read_all();
        subscriptions.publish(observed(3000, 0));
    }
    assert!(!client.lags().is_empty());
    assert!(client.syncs().len() >= 2);
}
