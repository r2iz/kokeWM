// SPDX-License-Identifier: GPL-3.0-or-later
//! `wl_shm_pool.resize` to a size of 0 or below through a compositor (L2; Smithay patch 23):
//! it ends its client with `wl_shm.invalid_fd` on the pool, the error Smithay already posted,
//! and kokeWM serves the others. At 0 Smithay went on and unwrapped a `NonZeroUsize` of the
//! size, a panic in every profile, which ended the session.

use std::os::fd::OwnedFd;

use tracing::Level;
use wayland_client::backend::WaylandError;
use wayland_client::protocol::wl_shm;

use crate::testkit::client::ClientError;
use crate::testkit::fixture::{Fixture, FixtureError};
use crate::testkit::log_capture::capture;

/// The size of the pools the tests make.
const POOL_LEN: i32 = 4096;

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

/// A memfd of [`POOL_LEN`] bytes.
fn pool_file() -> OwnedFd {
    let fd = rustix::fs::memfd_create("pool", rustix::fs::MemfdFlags::CLOEXEC).expect("a memfd");
    rustix::fs::ftruncate(&fd, POOL_LEN.unsigned_abs().into()).expect("its size");
    fd
}

/// A client resizes a new pool to `new_size`; its next roundtrip ends it with `invalid_fd`
/// on the pool, logging no ERROR and one WARN at most; then another client maps a window and
/// is served.
fn resized_to(new_size: i32) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let file = pool_file();
    client
        .resize_new_shm_pool(&file, POOL_LEN, new_size)
        .expect("sent");

    let (error, log) = capture(|| protocol_error(fixture.roundtrip(&mut client)));
    assert_eq!(
        error,
        (
            "wl_shm_pool".to_owned(),
            wl_shm::Error::InvalidFd as u32,
            "invalid wl_shm_pool size".to_owned()
        ),
        "{new_size}"
    );
    assert!(log.at_or_above(Level::ERROR).is_empty(), "{log:?}");
    assert!(log.at_or_above(Level::WARN).len() <= 1, "{log:?}");

    let mut other = fixture.connect().expect("another client");
    fixture
        .map_toplevel(&mut other)
        .expect("another client's window");
    drop(client);
    fixture.settle(&mut [&mut other]).expect("settled");
    assert_eq!(
        fixture.state().windows().len(),
        1,
        "the other client's window alone"
    );
    fixture
        .roundtrip(&mut other)
        .expect("the other client stays");
}

/// Patch 23 (P2): a pool resized to 0.
#[test]
fn a_pool_resized_to_zero_ends_its_client_with_invalid_fd() {
    resized_to(0);
}

/// Patch 23 (P2): a pool resized below 0 gets the same error (it did not panic: the size
/// became a huge usize that the mapping refused).
#[test]
fn a_pool_resized_below_zero_ends_its_client_with_invalid_fd() {
    resized_to(-1);
    resized_to(i32::MIN);
}
