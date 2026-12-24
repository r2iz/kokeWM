// SPDX-License-Identifier: GPL-3.0-or-later
//! wlr-screencopy requests and events on the headless fixture.

mod dmabuf;

use wayland_client::backend::WaylandError;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::{Proxy, WEnum};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{Error, Event, Flags, ZwlrScreencopyFrameV1 as Frame},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 as Manager,
};

use super::{FakeCaptureDrawer, Fixture, Format, SessionCaps, TestClient, draw, rect, settle};
use crate::assert_census_eq;
use crate::output::capture::CaptureDest;
use crate::output::planes::Capture as PlaneCapture;
use crate::testkit::client::ClientError;
use crate::testkit::fixture::FixtureError;

fn full_output(fixture: &mut Fixture, client: &mut TestClient, manager: &Manager) -> Frame {
    let frame = client
        .screencopy(manager, "fixture-1", false, None)
        .unwrap();
    settle(fixture, &mut [client]);
    frame
}

fn offered_buffer(client: &mut TestClient, frame: &Frame, size: (u32, u32)) -> WlBuffer {
    let events = client.screencopy_events(frame);
    let [
        Event::Buffer {
            format: WEnum::Value(format),
            width,
            height,
            stride,
        },
        rest @ ..,
    ] = events
    else {
        panic!("expected a shm buffer offer, got {events:?}");
    };
    assert_eq!((*width, *height), size);
    assert_eq!(*format, Format::Xrgb8888);
    assert_eq!(*stride, width * 4);
    if frame.version() >= 3 {
        assert!(matches!(rest, [Event::BufferDone]), "{events:?}");
    } else {
        assert!(rest.is_empty(), "{events:?}");
    }
    client
        .screencopy_buffer(*format, *width, *height, *stride)
        .unwrap()
}

fn assert_ready(events: &[Event], damage: Option<(u32, u32, u32, u32)>) {
    let [
        Event::Flags { flags },
        boxes @ ..,
        Event::Ready { tv_nsec, .. },
    ] = events
    else {
        panic!("expected flags and ready, got {events:?}");
    };
    assert!(*tv_nsec < 1_000_000_000);
    assert_eq!(*flags, WEnum::Value(Flags::empty()));
    let damaged = match boxes {
        [] => None,
        [
            Event::Damage {
                x,
                y,
                width,
                height,
            },
        ] => Some((*x, *y, *width, *height)),
        _ => panic!("unexpected events before ready: {boxes:?}"),
    };
    assert_eq!(damaged, damage);
}

#[test]
fn wayfreeze_can_copy_after_destroying_the_manager_and_read_once_the_gpu_finishes() {
    let mut fixture = Fixture::new().unwrap();
    let base = fixture.census();
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_screencopy(3).unwrap();
    let frame = client
        .screencopy(&manager, "fixture-1", false, None)
        .unwrap();
    manager.destroy();
    settle(&mut fixture, &mut [&mut client]);
    let buffer = offered_buffer(&mut client, &frame, (1280, 800));
    assert_eq!(fixture.state().captures_running(), 0);
    frame.copy(&buffer);
    settle(&mut fixture, &mut [&mut client]);
    let mut drawer = FakeCaptureDrawer::new();
    let id = fixture.output_id();
    assert_eq!(fixture.state().captures_running(), 1);
    assert_eq!(
        fixture.state().capture_on_output(id),
        PlaneCapture::NoCursor
    );
    let captures = fixture.state_mut().scene_for(id).captures;
    assert_eq!(captures.len(), 1);
    assert!(!captures[0].cursor);
    assert_eq!(drawer.draw(captures), 1);
    settle(&mut fixture, &mut [&mut client]);
    assert_eq!(client.screencopy_events(&frame).len(), 2);
    drawer.complete();
    settle(&mut fixture, &mut [&mut client]);
    assert_ready(&client.screencopy_events(&frame)[2..], None);
    assert_eq!(fixture.state().captures_running(), 0);
    assert_eq!(fixture.state().capture_on_output(id), PlaneCapture::None);
    assert_eq!(draw(&mut fixture, &mut drawer), 0);
    frame.destroy();
    buffer.destroy();
    fixture.disconnect(client).unwrap();
    assert_census_eq!(base, fixture.census());
}

#[test]
fn older_versions_get_only_the_shm_offer_and_v2_can_ask_for_damage() {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    for version in [1, 2] {
        let manager = client.bind_screencopy(version).unwrap();
        let frame = client
            .screencopy(&manager, "fixture-1", true, None)
            .unwrap();
        settle(&mut fixture, &mut [&mut client]);
        let buffer = offered_buffer(&mut client, &frame, (1280, 800));
        if version == 1 {
            frame.copy(&buffer);
        } else {
            frame.copy_with_damage(&buffer);
        }
        settle(&mut fixture, &mut [&mut client]);
        let id = fixture.output_id();
        assert_eq!(
            fixture.state().capture_on_output(id),
            PlaneCapture::Embedded
        );
        let captures = fixture.state_mut().scene_for(id).captures;
        assert_eq!(captures.len(), 1);
        assert!(captures[0].cursor);
        assert_eq!(drawer.draw(captures), 1);
        drawer.complete();
        settle(&mut fixture, &mut [&mut client]);
        assert_ready(
            &client.screencopy_events(&frame)[1..],
            (version == 2).then_some((0, 0, 1280, 800)),
        );
        frame.destroy();
        buffer.destroy();
        manager.destroy();
    }
}

#[test]
fn a_region_is_clipped_in_output_local_logical_coordinates_then_scaled() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_screencopy(3).unwrap();
    let region = Some((-10, 780, 50, 40));
    let first = client
        .screencopy(&manager, "fixture-1", false, region)
        .unwrap();
    let second = client
        .screencopy(&manager, "fixture-2", false, region)
        .unwrap();
    settle(&mut fixture, &mut [&mut client]);
    let a = offered_buffer(&mut client, &first, (60, 30));
    let b = offered_buffer(&mut client, &second, (40, 20));
    first.copy_with_damage(&a);
    second.copy_with_damage(&b);
    settle(&mut fixture, &mut [&mut client]);
    let crops = [rect(0, 1170, 60, 1200), rect(0, 780, 40, 800)];
    for (id, expected) in fixture.output_ids().into_iter().zip(crops) {
        let captures = fixture.state_mut().scene_for(id).captures;
        let CaptureDest::Shm { crop, .. } = &captures[0].dest else {
            panic!("expected shm readback");
        };
        assert_eq!(*crop, Some(expected));
        let mut drawer = FakeCaptureDrawer::new();
        assert_eq!(drawer.draw(captures), 1);
        drawer.complete();
    }
    settle(&mut fixture, &mut [&mut client]);
    assert_ready(&client.screencopy_events(&first)[2..], Some((0, 0, 60, 30)));
    assert_ready(
        &client.screencopy_events(&second)[2..],
        Some((0, 0, 40, 20)),
    );
}

#[test]
fn empty_regions_fail_without_ending_the_client() {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_screencopy(3).unwrap();
    for region in [(0, 0, -1, 40), (1280, 20, 100, 20), (10, 10, 1, 0)] {
        let frame = client
            .screencopy(&manager, "fixture-1", false, Some(region))
            .unwrap();
        settle(&mut fixture, &mut [&mut client]);
        assert!(matches!(client.screencopy_events(&frame), [Event::Failed]));
        frame.destroy();
    }
    let frame = full_output(&mut fixture, &mut client, &manager);
    offered_buffer(&mut client, &frame, (1280, 800)).destroy();
}

fn assert_frame_error(fixture: &mut Fixture, client: &mut TestClient, expected: Error) {
    match fixture.roundtrip(client) {
        Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(error)))) => {
            assert_eq!(error.object_interface, "zwlr_screencopy_frame_v1");
            assert_eq!(error.code, expected as u32);
        }
        other => panic!("expected {expected:?}, got {other:?}"),
    }
}

#[test]
fn mismatching_shm_attributes_are_invalid_buffers() {
    for (format, width, height, stride) in [
        (Format::Argb8888, 1280, 800, 5120),
        (Format::Xrgb8888, 1279, 800, 5120),
        (Format::Xrgb8888, 1280, 799, 5120),
        (Format::Xrgb8888, 1280, 800, 5124),
    ] {
        let mut fixture = Fixture::new().unwrap();
        let mut client = fixture.connect().unwrap();
        let manager = client.bind_screencopy(3).unwrap();
        let frame = full_output(&mut fixture, &mut client, &manager);
        let buffer = client
            .screencopy_buffer(format, width, height, stride)
            .unwrap();
        frame.copy(&buffer);
        assert_frame_error(&mut fixture, &mut client, Error::InvalidBuffer);
    }
}

#[test]
fn a_single_pixel_buffer_is_an_invalid_buffer() {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_screencopy(3).unwrap();
    let frame = full_output(&mut fixture, &mut client, &manager);
    let buffer = client.pixel_buffer([u32::MAX; 4]).unwrap();
    frame.copy(&buffer);
    assert_frame_error(&mut fixture, &mut client, Error::InvalidBuffer);
}

#[test]
fn copy_and_copy_with_damage_share_the_one_use_limit() {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_screencopy(3).unwrap();
    let frame = full_output(&mut fixture, &mut client, &manager);
    let buffer = offered_buffer(&mut client, &frame, (1280, 800));
    frame.copy(&buffer);
    frame.copy_with_damage(&buffer);
    assert_frame_error(&mut fixture, &mut client, Error::AlreadyUsed);
}

#[test]
fn copy_with_damage_waits_for_a_change_since_the_same_managers_last_copy() {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_screencopy(3).unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let first = full_output(&mut fixture, &mut client, &manager);
    let buffer = offered_buffer(&mut client, &first, (1280, 800));
    first.copy(&buffer);
    settle(&mut fixture, &mut [&mut client]);
    assert_eq!(draw(&mut fixture, &mut drawer), 1);
    drawer.complete();
    settle(&mut fixture, &mut [&mut client]);
    assert_ready(&client.screencopy_events(&first)[2..], None);
    first.destroy();

    let next = full_output(&mut fixture, &mut client, &manager);
    let fresh = offered_buffer(&mut client, &next, (1280, 800));
    next.copy_with_damage(&fresh);
    settle(&mut fixture, &mut [&mut client]);
    assert_eq!(draw(&mut fixture, &mut drawer), 0);
    settle(&mut fixture, &mut [&mut client]);
    assert_eq!(client.screencopy_events(&next).len(), 2);
    drawer.frame(koke_render::EncodeDamage::Partial(vec![rect(
        10, 20, 30, 50,
    )]));
    assert_eq!(draw(&mut fixture, &mut drawer), 1);
    drawer.complete();
    settle(&mut fixture, &mut [&mut client]);
    // A fresh destination receives the entire image even for a small scene change.
    assert_ready(
        &client.screencopy_events(&next)[2..],
        Some((0, 0, 1280, 800)),
    );
}

#[test]
fn destroying_a_pending_frame_frees_its_capture_slot() {
    let mut fixture = Fixture::new().unwrap();
    fixture.state_mut().set_capture_session_caps(SessionCaps {
        per_client: 1,
        total: 2,
    });
    let base = fixture.census();
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_screencopy(3).unwrap();
    let first = full_output(&mut fixture, &mut client, &manager);
    let buffer = offered_buffer(&mut client, &first, (1280, 800));
    first.copy(&buffer);
    settle(&mut fixture, &mut [&mut client]);
    let excess = full_output(&mut fixture, &mut client, &manager);
    assert!(matches!(client.screencopy_events(&excess), [Event::Failed]));
    first.destroy();
    settle(&mut fixture, &mut [&mut client]);
    assert_eq!(draw(&mut fixture, &mut FakeCaptureDrawer::new()), 0);
    let again = full_output(&mut fixture, &mut client, &manager);
    offered_buffer(&mut client, &again, (1280, 800)).destroy();
    fixture.disconnect(client).unwrap();
    assert_census_eq!(base, fixture.census());
}

#[test]
fn removing_an_output_fails_its_in_flight_copy_once() {
    let mut fixture = Fixture::two_outputs().unwrap();
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_screencopy(3).unwrap();
    let frame = client
        .screencopy(&manager, "fixture-2", false, None)
        .unwrap();
    settle(&mut fixture, &mut [&mut client]);
    let buffer = offered_buffer(&mut client, &frame, (1280, 800));
    frame.copy(&buffer);
    settle(&mut fixture, &mut [&mut client]);
    let second = fixture.output_ids()[1];
    let mut drawer = FakeCaptureDrawer::new();
    assert_eq!(
        drawer.draw(fixture.state_mut().scene_for(second).captures),
        1
    );
    settle(&mut fixture, &mut [&mut client]);
    fixture.remove_output(second);
    settle(&mut fixture, &mut [&mut client]);
    assert!(matches!(
        &client.screencopy_events(&frame)[2..],
        [Event::Failed]
    ));
    drawer.complete();
    settle(&mut fixture, &mut [&mut client]);
    assert_eq!(client.screencopy_events(&frame).len(), 3);
}

/// The image the copy on the output's next frame is encoded into.
fn copy_image(fixture: &mut Fixture, drawer: &mut FakeCaptureDrawer) -> std::rc::Weak<()> {
    let id = fixture.output_id();
    let captures = fixture.state_mut().scene_for(id).captures;
    let [capture] = captures.as_slice() else {
        panic!("one copy: {captures:?}");
    };
    let CaptureDest::Shm { image, .. } = &capture.dest else {
        panic!("an shm copy: {capture:?}");
    };
    let image = image.downgrade();
    assert_eq!(drawer.draw(captures), 1);
    image
}

/// A recorder's copies (each frame's, of whatever region) are encoded into one image of the
/// output's: no image is made for each of them. Two copies in flight have one each, and none
/// is kept once the client is gone.
#[test]
fn a_recorders_copies_share_one_image() {
    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_screencopy(3).unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let mut first = None;
    for (region, size) in [
        (None, (1280, 800)),
        (Some((10, 20, 30, 40)), (30, 40)),
        (None, (1280, 800)),
    ] {
        let frame = client
            .screencopy(&manager, "fixture-1", false, region)
            .unwrap();
        settle(&mut fixture, &mut [&mut client]);
        let buffer = offered_buffer(&mut client, &frame, size);
        frame.copy(&buffer);
        settle(&mut fixture, &mut [&mut client]);
        let image = copy_image(&mut fixture, &mut drawer);
        let first = first.get_or_insert_with(|| image.clone());
        assert!(first.ptr_eq(&image), "{region:?}: the image kept");
        drawer.complete();
        settle(&mut fixture, &mut [&mut client]);
        assert_ready(&client.screencopy_events(&frame)[2..], None);
        frame.destroy();
        buffer.destroy();
    }

    let frames: Vec<Frame> = (0..2)
        .map(|_| full_output(&mut fixture, &mut client, &manager))
        .collect();
    let mut images = Vec::new();
    for frame in &frames {
        let buffer = offered_buffer(&mut client, frame, (1280, 800));
        frame.copy(&buffer);
        settle(&mut fixture, &mut [&mut client]);
        // The one before is drawn and not read back yet.
        images.push(copy_image(&mut fixture, &mut drawer));
    }
    assert!(first.as_ref().is_some_and(|first| first.ptr_eq(&images[0])));
    assert!(!images[0].ptr_eq(&images[1]), "in flight together");
    drawer.complete();
    settle(&mut fixture, &mut [&mut client]);
    let kept = |images: &[std::rc::Weak<()>]| {
        images
            .iter()
            .filter(|image| image.strong_count() > 0)
            .count()
    };
    assert_eq!(kept(&images), 1, "one image an output");
    fixture.disconnect(client).unwrap();
    settle(&mut fixture, &mut []);
    assert_eq!(kept(&images), 0);
}
