// SPDX-License-Identifier: GPL-3.0-or-later
//! The width and height of a dmabuf's `zwp_linux_buffer_params_v1.create` and `create_immed`
//! through a compositor (L2; Smithay patch 23): one below 1 ends its client with
//! `invalid_dimensions`, and kokeWM serves the others. Smithay posted the error and went on:
//! a negative width or height reached `Size::new`'s debug assertion, and a height of 0 let a
//! plane's offset plus stride overflow a u32; the session profile keeps both checks, so
//! either ended the session.

use std::os::fd::OwnedFd;

use smithay::backend::allocator::Fourcc;
use tracing::Level;
use wayland_client::backend::WaylandError;
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_buffer_params_v1;

use crate::testkit::client::{ClientError, DmabufCreate, DmabufSpec, DmabufSpecPlane};
use crate::testkit::fixture::{Fixture, FixtureError};
use crate::testkit::log_capture::capture;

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

/// A memfd of `len` bytes, for a plane.
fn memfd(len: u64) -> OwnedFd {
    let fd = rustix::fs::memfd_create("params", rustix::fs::MemfdFlags::CLOEXEC).expect("a memfd");
    rustix::fs::ftruncate(&fd, len).expect("its size");
    fd
}

/// An XRGB8888 LINEAR dmabuf of `width` x `height` with `planes`.
fn spec(width: i32, height: i32, planes: Vec<DmabufSpecPlane>) -> DmabufSpec {
    DmabufSpec {
        width,
        height,
        fourcc: Fourcc::Xrgb8888 as u32,
        modifier: 0,
        planes,
    }
}

/// A client creates the dmabuf of `spec` as `how` says; its next roundtrip ends it with
/// `invalid_dimensions` and `message`, logging no ERROR and one WARN at most; then another
/// client maps a window and is served.
fn ends_with_invalid_dimensions(spec: DmabufSpec, how: DmabufCreate, message: &str) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    client.create_dmabuf_with(spec, how).expect("sent");

    let (error, log) = capture(|| protocol_error(fixture.roundtrip(&mut client)));
    assert_eq!(
        error,
        (
            "zwp_linux_buffer_params_v1".to_owned(),
            zwp_linux_buffer_params_v1::Error::InvalidDimensions as u32,
            message.to_owned()
        )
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

/// Patch 23 (N4): `create_immed` with a width of -1 and no plane (the plane checks never
/// read the width).
#[test]
fn a_negative_width_ends_its_client_with_invalid_dimensions() {
    ends_with_invalid_dimensions(
        spec(-1, 1, Vec::new()),
        DmabufCreate::Immediate,
        "invalid width",
    );
}

/// Patch 23 (N4): `create` with a height of -1 and a plane of stride 0, whose checked end
/// (offset + stride * height) is then 0 and inside its file.
#[test]
fn a_negative_height_ends_its_client_with_invalid_dimensions() {
    let plane = DmabufSpecPlane {
        fd: memfd(256),
        offset: 0,
        stride: 0,
    };
    ends_with_invalid_dimensions(
        spec(1, -1, vec![plane]),
        DmabufCreate::Async,
        "invalid height",
    );
}

/// Patch 23 (P3): a height of 0 and a plane of one byte at offset 1 with a stride of
/// u32::MAX: the checked end is the offset, inside the file, and the offset plus the stride
/// overflowed a u32. The height is the first error, and the client gets that one.
#[test]
fn a_zero_height_with_an_offset_and_stride_past_u32_ends_its_client() {
    let plane = DmabufSpecPlane {
        fd: memfd(1),
        offset: 1,
        stride: u32::MAX,
    };
    ends_with_invalid_dimensions(
        spec(1, 0, vec![plane]),
        DmabufCreate::Immediate,
        "invalid height",
    );
}
