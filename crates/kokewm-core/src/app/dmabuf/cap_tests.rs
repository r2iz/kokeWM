// SPDX-License-Identifier: GPL-3.0-or-later
//! One client's live dmabuf wl_buffers capped by count and by the bytes of their plane files,
//! through a compositor (L2; judgment-log 135, F8): past a cap the client alone is ended with
//! `wl_display.error(no_memory)`; at half a cap kokeWM's log tells what it holds, once. The
//! caps are lowered for the tests (`State::set_dmabuf_caps`).

use std::os::fd::OwnedFd;

use wayland_client::backend::WaylandError;

use super::buffers::DmabufCaps;
use crate::app::census_keys::DMABUF_BUFFERS;
use crate::testkit::client::{ClientError, DMABUF_PLANE_LEN, DmabufCreate, TestClient};
use crate::testkit::fixture::{Fixture, FixtureError};
use crate::testkit::log_capture::capture;

fn plane() -> OwnedFd {
    let fd = rustix::fs::memfd_create("cap", rustix::fs::MemfdFlags::CLOEXEC).expect("a memfd");
    rustix::fs::ftruncate(&fd, DMABUF_PLANE_LEN).expect("its size");
    fd
}

fn create(client: &mut TestClient, n: usize) {
    for _ in 0..n {
        client
            .create_dmabuf(plane(), DmabufCreate::Immediate)
            .expect("a dmabuf");
    }
}

/// The interface, code and message of the protocol error that ended the client whose
/// roundtrip gave `result`.
fn protocol_error(result: Result<(), FixtureError>) -> (String, u32, String) {
    match result {
        Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => {
            (e.object_interface, e.code, e.message)
        }
        other => panic!("not a protocol error: {other:?}"),
    }
}

fn capped(caps: DmabufCaps) -> Fixture {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().set_dmabuf_caps(caps);
    fixture
}

/// J-10128/J-10129: a client's dmabuf past the count cap ends it with `no_memory` on its
/// wl_display, the message naming the count and the cap; another client at the cap stays,
/// and the ended one's buffers are let go.
#[test]
fn a_client_past_the_count_cap_alone_is_ended_with_no_memory() {
    let mut fixture = capped(DmabufCaps {
        buffers: 4,
        bytes: u64::MAX,
    });
    let mut over = fixture.connect().expect("a client");
    let mut at_cap = fixture.connect().expect("a client");
    create(&mut at_cap, 4);
    fixture.roundtrip(&mut at_cap).expect("four are fine");

    create(&mut over, 5);
    let ((), log) = capture(|| {
        assert_eq!(
            protocol_error(fixture.roundtrip(&mut over)),
            (
                "wl_display".to_owned(),
                2,
                "too many dmabuf wl_buffers: 5 live (limit 4)".to_owned()
            )
        );
    });

    let ended = log.lines("a client is ended: past its cap of dmabuf wl_buffers (no_memory)");
    assert_eq!(ended.len(), 1, "{log:?}");
    assert_eq!(ended[0].level, tracing::Level::WARN);
    let pid = std::process::id();
    assert!(
        ended[0]
            .field("holder")
            .is_some_and(|h| h.starts_with(&format!("pid:{pid},live:4,never:4,"))),
        "{:?}",
        ended[0]
    );
    fixture
        .roundtrip(&mut at_cap)
        .expect("the other client stays");
    drop(over);
    fixture.settle(&mut [&mut at_cap]).expect("settled");
    assert_eq!(
        fixture.census().count(DMABUF_BUFFERS),
        4,
        "the other's four"
    );
}

/// judgment-log 135.7: a client ended by a protocol error is told in kokeWM's log, once, by
/// its pid, the interface and the code (never the message). A create_immed past the cap ends
/// its client twice (`no_memory`, then the import's own `invalid_wl_buffer`, which the
/// client never gets): the line tells the first.
#[test]
fn a_client_ended_by_a_protocol_error_is_told_once_by_its_pid() {
    let mut fixture = capped(DmabufCaps {
        buffers: 1,
        bytes: u64::MAX,
    });
    let mut client = fixture.connect().expect("a client");
    create(&mut client, 2);

    let ((), log) = capture(|| {
        let (interface, code, _) = protocol_error(fixture.roundtrip(&mut client));
        assert_eq!((interface.as_str(), code), ("wl_display", 2));
    });

    let ended = log.lines("a client was ended by a protocol error");
    assert_eq!(ended.len(), 1, "{log:?}");
    assert_eq!(ended[0].level, tracing::Level::WARN);
    let pid = std::process::id().to_string();
    for (name, value) in [
        ("pid", pid.as_str()),
        ("interface", "wl_display"),
        ("code", "2"),
    ] {
        assert_eq!(ended[0].field(name), Some(value), "{name}: {:?}", ended[0]);
    }
    assert_eq!(ended[0].field("message"), None);
}

/// J-10128: the bytes of a client's distinct plane files are capped too.
#[test]
fn a_client_past_the_byte_cap_is_ended_with_no_memory() {
    let mut fixture = capped(DmabufCaps {
        buffers: u64::MAX,
        bytes: 3 * DMABUF_PLANE_LEN,
    });
    let mut over = fixture.connect().expect("a client");
    let mut other = fixture.connect().expect("a client");
    create(&mut other, 3);
    fixture.roundtrip(&mut other).expect("at the cap");

    create(&mut over, 4);

    assert_eq!(
        protocol_error(fixture.roundtrip(&mut over)),
        (
            "wl_display".to_owned(),
            2,
            format!(
                "too much dmabuf memory: {} bytes of plane files (limit {})",
                4 * DMABUF_PLANE_LEN,
                3 * DMABUF_PLANE_LEN
            )
        )
    );
    fixture
        .roundtrip(&mut other)
        .expect("the other client stays");
}

/// J-10128: half a cap (of either) is one WARN with what the client holds, by release state;
/// the buffers past it are quiet until the cap.
#[test]
fn half_a_cap_is_told_once() {
    let mut fixture = capped(DmabufCaps {
        buffers: 4,
        bytes: u64::MAX,
    });
    let mut client = fixture.connect().expect("a client");

    let ((), log) = capture(|| {
        create(&mut client, 1);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        create(&mut client, 2);
        fixture.roundtrip(&mut client).expect("a roundtrip");
    });

    let half = log.lines("a client holds half the dmabuf wl_buffers or bytes it may");
    assert_eq!(half.len(), 1, "{log:?}");
    assert_eq!(half[0].level, tracing::Level::WARN);
    let pid = std::process::id();
    assert!(
        half[0]
            .field("holder")
            .is_some_and(|h| h.starts_with(&format!(
                "pid:{pid},live:2,never:2,unreleased:0,released_idle:0,"
            ))),
        "{:?}",
        half[0]
    );
    assert_eq!(half[0].field("cap_buffers"), Some("4"));
}

/// C6-8 (judgment-log 145, the user's Q3): half a cap is told once per connection: a client
/// that reached it, destroyed every buffer (none live, the census back at 0) and reaches it
/// again is not told twice.
#[test]
fn half_a_cap_is_told_once_per_connection() {
    let mut fixture = capped(DmabufCaps {
        buffers: 4,
        bytes: u64::MAX,
    });
    let mut client = fixture.connect().expect("a client");

    let ((), log) = capture(|| {
        let first: Vec<_> = (0..2)
            .map(|_| {
                client
                    .create_dmabuf(plane(), DmabufCreate::Immediate)
                    .expect("a dmabuf")
            })
            .collect();
        fixture.roundtrip(&mut client).expect("a roundtrip");
        for buffer in first {
            client.destroy_dmabuf(buffer).expect("destroyed");
        }
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            fixture.census().count(DMABUF_BUFFERS),
            0,
            "the premise: none live"
        );
        create(&mut client, 2);
        fixture.roundtrip(&mut client).expect("a roundtrip");
    });

    let half = log.lines("a client holds half the dmabuf wl_buffers or bytes it may");
    assert_eq!(half.len(), 1, "{log:?}");
}
