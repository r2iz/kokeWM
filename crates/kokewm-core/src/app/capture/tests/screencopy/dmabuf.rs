// SPDX-License-Identifier: GPL-3.0-or-later
//! Copies of whole outputs into the clients' dmabufs (v3). The fixture imports any fd as a
//! dmabuf's plane; a pipe stands in for the buffers' fences.

use std::os::fd::AsFd as _;

use rustix::fs::{MemfdFlags, memfd_create};
use smithay::backend::allocator::{Buffer as _, Format as DrmFormat, Fourcc, Modifier};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_buffer_params_v1::{Flags as BufferFlags, ZwpLinuxBufferParamsV1 as Params},
    zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1 as LinuxDmabuf,
};

use super::*;
use crate::app::census_keys::CAPTURE_WAITS;
use crate::drm_modifiers::I915_4_TILED;

const OUTPUT: (u32, u32) = (1280, 800);

/// The linux-dmabuf global of a test client's connection, on a queue of its own: the test
/// client attaches the dmabufs it makes, and hands out no `wl_buffer` of theirs.
#[derive(Default)]
struct Dmabufs {
    global: Option<u32>,
}

impl Dispatch<WlRegistry, ()> for Dmabufs {
    fn event(
        dmabufs: &mut Self,
        _: &WlRegistry,
        event: wl_registry::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name, interface, ..
        } = event
            && interface == LinuxDmabuf::interface().name
        {
            dmabufs.global = Some(name);
        }
    }
}

delegate_noop!(Dmabufs: ignore LinuxDmabuf);
delegate_noop!(Dmabufs: ignore Params);
delegate_noop!(Dmabufs: ignore WlBuffer);

/// A LINEAR dmabuf of `client`'s, of `(width, height)` and `format`, to copy `frame` into.
fn dmabuf(
    fixture: &mut Fixture,
    client: &mut TestClient,
    frame: &Frame,
    (width, height): (u32, u32),
    format: Fourcc,
) -> WlBuffer {
    let backend = frame.backend().upgrade().expect("the client's connection");
    let connection = Connection::from_backend(backend);
    let mut queue: EventQueue<Dmabufs> = connection.new_event_queue();
    let qh = queue.handle();
    let registry = connection.display().get_registry(&qh, ());
    settle(fixture, &mut [client]);
    let mut dmabufs = Dmabufs::default();
    queue.dispatch_pending(&mut dmabufs).expect("its globals");
    let global: LinuxDmabuf = registry.bind(dmabufs.global.expect("linux-dmabuf"), 3, &qh, ());
    let params = global.create_params(&qh, ());
    let plane = memfd_create("screencopy", MemfdFlags::CLOEXEC).expect("a memfd");
    rustix::fs::ftruncate(&plane, u64::from(width * 4 * height)).expect("its size");
    params.add(plane.as_fd(), 0, 0, width * 4, 0, 0);
    let flags = BufferFlags::empty();
    let (width, height) = (width as i32, height as i32);
    let buffer = params.create_immed(width, height, format as u32, flags, &qh, ());
    settle(fixture, &mut [client]);
    buffer
}

/// The renderer draws captures into XRGB8888 dmabufs of `modifier`. The device is none of the
/// machine's: only the image-copy sessions name it.
fn draws_dmabufs(fixture: &mut Fixture, modifier: Modifier) {
    let format = DrmFormat {
        code: Fourcc::Xrgb8888,
        modifier,
    };
    fixture
        .state_mut()
        .offer_capture_dmabuf(0, &[format].into_iter().collect());
}

/// The captures' buffers are in use until the returned end is written to.
fn hold_buffers(fixture: &mut Fixture) -> std::os::fd::OwnedFd {
    let (fence, signal) = rustix::pipe::pipe().unwrap();
    fixture.state_mut().hold_capture_frames_on(Some(fence));
    signal
}

/// A frame of version 3 of a whole output offers a dmabuf after the shm buffer and before
/// `buffer_done`; an older one, and one of a part of the output, the shm buffer alone.
#[test]
fn a_whole_output_offers_a_dmabuf_from_version_3() {
    let mut fixture = Fixture::new().unwrap();
    draws_dmabufs(&mut fixture, Modifier::Linear);
    let mut client = fixture.connect().unwrap();
    for (version, region, offers) in [
        (3, None, true),
        (3, Some((0, 0, 1280, 800)), true),
        (3, Some((0, 0, 1280, 799)), false),
        (2, None, false),
        (1, None, false),
    ] {
        let manager = client.bind_screencopy(version).unwrap();
        let frame = client
            .screencopy(&manager, "fixture-1", false, region)
            .unwrap();
        settle(&mut fixture, &mut [&mut client]);
        let events = client.screencopy_events(&frame);
        let told = format!("{version} {region:?}: {events:?}");
        match events {
            [
                Event::Buffer { .. },
                Event::LinuxDmabuf {
                    format,
                    width,
                    height,
                },
                Event::BufferDone,
            ] => {
                assert!(offers, "{told}");
                assert_eq!(*format, Fourcc::Xrgb8888 as u32);
                assert_eq!((*width, *height), OUTPUT);
            }
            [Event::Buffer { .. }, Event::BufferDone] => assert!(!offers && version == 3, "{told}"),
            [Event::Buffer { .. }] => assert!(!offers && version < 3, "{told}"),
            _ => panic!("{told}"),
        }
    }
}

/// A copy into a dmabuf is encoded right into it: no image of the compositor's, no readback.
/// It rides once the buffer's pending users are done, and is ready once the GPU is.
#[test]
fn a_dmabuf_is_drawn_into_once_it_is_idle() {
    let mut fixture = Fixture::new().unwrap();
    draws_dmabufs(&mut fixture, Modifier::Linear);
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_screencopy(3).unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let frame = full_output(&mut fixture, &mut client, &manager);
    let buffer = dmabuf(&mut fixture, &mut client, &frame, OUTPUT, Fourcc::Xrgb8888);
    let signal = hold_buffers(&mut fixture);
    frame.copy_with_damage(&buffer);
    settle(&mut fixture, &mut [&mut client]);
    assert_eq!(fixture.census().count(CAPTURE_WAITS), 1);
    assert_eq!(draw(&mut fixture, &mut drawer), 0, "its buffer is in use");

    rustix::io::write(&signal, b"x").unwrap();
    settle(&mut fixture, &mut [&mut client]);
    assert_eq!(fixture.census().count(CAPTURE_WAITS), 0);
    let id = fixture.output_id();
    let captures = fixture.state_mut().scene_for(id).captures;
    let [capture] = captures.as_slice() else {
        panic!("one copy: {captures:?}");
    };
    let CaptureDest::AwaitedDmabuf(target) = &capture.dest else {
        panic!("encoded into the client's buffer: {capture:?}");
    };
    assert_eq!(target.format().code, Fourcc::Xrgb8888);
    assert_eq!(capture.since, None, "all of it: what it holds is unknown");
    assert_eq!(drawer.draw(captures), 1);
    settle(&mut fixture, &mut [&mut client]);
    assert_eq!(client.screencopy_events(&frame).len(), 3, "the GPU draws");
    drawer.complete();
    settle(&mut fixture, &mut [&mut client]);
    let whole = Some((0, 0, OUTPUT.0, OUTPUT.1));
    assert_ready(&client.screencopy_events(&frame)[3..], whole);
}

/// Copies into dmabufs hold no memory of the compositor's: as many as a client asks for ride
/// at once, where the shm copies' images are capped.
#[test]
fn dmabuf_copies_take_nothing_of_the_shm_copies_cap() {
    let mut fixture = Fixture::new().unwrap();
    draws_dmabufs(&mut fixture, Modifier::Linear);
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_screencopy(3).unwrap();
    let signal = hold_buffers(&mut fixture);
    rustix::io::write(&signal, b"x").unwrap();
    // 1280 × 800 pixels: 63 shm copies take 512 MiB with their readbacks (8 MiB each).
    let frames: Vec<Frame> = (0..64)
        .map(|_| full_output(&mut fixture, &mut client, &manager))
        .collect();
    let first = &frames[0];
    let buffer = dmabuf(&mut fixture, &mut client, first, OUTPUT, Fourcc::Xrgb8888);
    for frame in &frames {
        frame.copy(&buffer);
    }
    settle(&mut fixture, &mut [&mut client]);
    let mut drawer = FakeCaptureDrawer::new();
    assert_eq!(draw(&mut fixture, &mut drawer), 64);
}

/// A copy whose buffer's users cannot be told (no dma-buf behind its plane), or whose layout
/// the renderer cannot draw into, fails: the client may copy into another buffer.
#[test]
fn a_dmabuf_that_cannot_be_drawn_into_fails_its_copy() {
    for (modifier, why) in [
        (Modifier::Linear, "no dma-buf"),
        (I915_4_TILED, "not LINEAR"),
    ] {
        let mut fixture = Fixture::new().unwrap();
        draws_dmabufs(&mut fixture, modifier);
        let mut client = fixture.connect().unwrap();
        let manager = client.bind_screencopy(3).unwrap();
        let frame = full_output(&mut fixture, &mut client, &manager);
        let buffer = dmabuf(&mut fixture, &mut client, &frame, OUTPUT, Fourcc::Xrgb8888);
        frame.copy(&buffer);
        settle(&mut fixture, &mut [&mut client]);
        assert!(
            matches!(&client.screencopy_events(&frame)[3..], [Event::Failed]),
            "{why}"
        );
        assert_eq!(draw(&mut fixture, &mut FakeCaptureDrawer::new()), 0);
        // An shm copy still works.
        let next = full_output(&mut fixture, &mut client, &manager);
        let shm = client
            .screencopy_buffer(Format::Xrgb8888, OUTPUT.0, OUTPUT.1, OUTPUT.0 * 4)
            .unwrap();
        next.copy(&shm);
        settle(&mut fixture, &mut [&mut client]);
        assert_eq!(draw(&mut fixture, &mut FakeCaptureDrawer::new()), 1);
    }
}

/// A dmabuf of another size or format than the frame offered, or one a frame did not offer,
/// is an invalid buffer.
#[test]
fn mismatching_dmabufs_are_invalid_buffers() {
    for (drawn, region, size, format) in [
        (true, None, (1280, 799), Fourcc::Xrgb8888),
        (true, None, OUTPUT, Fourcc::Argb8888),
        (true, Some((0, 0, 64, 32)), (64, 32), Fourcc::Xrgb8888),
        (false, None, OUTPUT, Fourcc::Xrgb8888),
    ] {
        let mut fixture = Fixture::new().unwrap();
        if drawn {
            draws_dmabufs(&mut fixture, Modifier::Linear);
        }
        let mut client = fixture.connect().unwrap();
        let manager = client.bind_screencopy(3).unwrap();
        let frame = client
            .screencopy(&manager, "fixture-1", false, region)
            .unwrap();
        let buffer = dmabuf(&mut fixture, &mut client, &frame, size, format);
        frame.copy(&buffer);
        assert_frame_error(&mut fixture, &mut client, Error::InvalidBuffer);
    }
}

/// The device lost: a copy that waits for its buffer fails as the others do, and its wait
/// ends; so does the wait of a frame its client destroyed.
#[test]
fn a_copy_that_ends_gives_up_its_wait() {
    let mut fixture = Fixture::new().unwrap();
    draws_dmabufs(&mut fixture, Modifier::Linear);
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_screencopy(3).unwrap();
    let _signal = hold_buffers(&mut fixture);
    for lost in [true, false] {
        let frame = full_output(&mut fixture, &mut client, &manager);
        let buffer = dmabuf(&mut fixture, &mut client, &frame, OUTPUT, Fourcc::Xrgb8888);
        frame.copy(&buffer);
        settle(&mut fixture, &mut [&mut client]);
        assert_eq!(fixture.census().count(CAPTURE_WAITS), 1);
        if lost {
            fixture.state_mut().capture_device_lost();
        } else {
            frame.destroy();
        }
        settle(&mut fixture, &mut [&mut client]);
        assert_eq!(fixture.census().count(CAPTURE_WAITS), 0, "lost: {lost}");
        if lost {
            let events = client.screencopy_events(&frame);
            assert!(matches!(&events[3..], [Event::Failed]), "{events:?}");
        }
    }
}
