// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::capture::CaptureHistory;
use crate::output::capture::CaptureImageKey;
use koke_geom::{Point, Scale120, Size, Transform};
use std::time::Duration;

fn frame(w: i32, h: i32, scale: u32, transform: Transform) -> OutputFrame {
    OutputFrame::new(
        Point::new(-120, 80),
        Size::new(w, h).unwrap(),
        Scale120::from_wire(scale).unwrap(),
        transform,
    )
    .unwrap()
}

#[test]
fn clips_output_local_edges_before_scaling_and_rotating() {
    let output = frame(900, 600, 180, Transform::_90);
    // Logical [-1, 5) x [3, 6) becomes physical [0, 8) x [5, 9).
    assert_eq!(
        crop(output, Some((-1, 3, 6, 3))),
        Rect::from_edges(5, 592, 9, 600).ok()
    );
    assert_eq!(
        crop(output, None),
        Some(Rect::from_size(output.mode_size()))
    );
}

#[test]
fn full_logical_extents_reach_the_last_pixel_for_every_transform() {
    for transform in Transform::ALL {
        let output = frame(2561, 1439, 480, transform);
        let size = output.logical_size_rounded();
        assert_eq!(
            crop(output, Some((0, 0, size.w(), size.h()))),
            Some(Rect::from_size(output.mode_size())),
            "{transform:?}"
        );
    }
}

#[test]
fn invalid_and_extreme_regions_do_not_wrap() {
    let output = frame(1920, 1080, 120, Transform::Normal);
    for region in [
        (1, 2, -1, 5),
        (0, 0, 10, 0),
        (1920, 0, 1, 1),
        (i32::MIN, 0, i32::MAX, 1),
    ] {
        assert_eq!(crop(output, Some(region)), None);
    }
    assert_eq!(
        crop(output, Some((1900, 1070, i32::MAX, i32::MAX))),
        Rect::from_edges(1900, 1070, 1920, 1080).ok(),
    );
}

#[test]
fn only_successful_copies_advance_each_outputs_history_in_draw_order() {
    let mut history = History::default();
    let first = OutputId(0);
    let other = OutputId(1);
    let frame = frame(900, 600, 120, Transform::Normal);
    let view = View {
        frame,
        cursor: false,
        tone: CaptureTone::Clip,
    };
    let old = CaptureHistory::new().now();
    let new = CaptureHistory::new().now();
    let (early, previous) = history.begin(first, view);
    assert_eq!(previous, None);
    let (late, previous) = history.begin(first, view);
    assert_eq!(previous, None);
    history.delivered(late, new);
    history.delivered(early, old);
    assert_eq!(history.begin(first, view).1, Some(new));
    assert_eq!(history.begin(other, view).1, None);
    let cursor = View {
        cursor: true,
        ..view
    };
    let hdr = View {
        tone: CaptureTone::ToneMapped,
        ..view
    };
    assert_eq!(history.begin(first, cursor).1, None);
    assert_eq!(history.begin(first, hdr).1, None);
    assert_eq!(history.begin(first, view).1, Some(new));
    history.retain(|id| id == other);
    assert_eq!(history.begin(first, view).1, None);
}

#[test]
fn only_dropped_tickets_request_another_draw() {
    let frame = frame(900, 600, 120, Transform::Normal);
    let view = View {
        frame,
        cursor: false,
        tone: CaptureTone::Clip,
    };
    let (sample, _) = History::default().begin(OutputId(0), view);
    let (ticket, receipt) = capture_ticket();
    let mut stage = Stage::Riding(receipt, sample, MonoTime::ORIGIN);
    assert!(matches!(stage.progress(), Progress::Pending));
    ticket.fulfil(CaptureOutcome::Unchanged);
    assert!(matches!(stage.progress(), Progress::Pending));
    assert!(matches!(stage, Stage::Waiting));

    let (ticket, receipt) = capture_ticket();
    stage = Stage::Riding(receipt, sample, MonoTime::ORIGIN);
    drop(ticket);
    assert!(matches!(stage.progress(), Progress::Retry));
    assert!(matches!(stage.progress(), Progress::Pending));

    let (ticket, receipt) = capture_ticket();
    stage = Stage::Riding(receipt, sample, MonoTime::ORIGIN);
    ticket.fulfil(CaptureOutcome::Refused);
    assert!(matches!(stage.progress(), Progress::Failed));
}

#[test]
fn the_copy_estimate_counts_both_images_and_rejects_overflow() {
    let scene = Size::new(1280, 800).unwrap();
    let crop = Size::new(20, 30).unwrap();
    assert_eq!(copy_bytes(scene, crop), Some(4 * (1280 * 800 + 20 * 30)));
    let huge = Size::new(i32::MAX, i32::MAX).unwrap();
    assert_eq!(copy_bytes(huge, huge), None);
}

#[cfg(feature = "testkit")]
#[test]
fn switching_regions_on_a_static_output_waits_for_new_damage() {
    use crate::testkit::fake_capture::FakeCaptureDrawer;
    use crate::testkit::fixture::Fixture;
    use wayland_client::protocol::wl_shm::Format;

    let mut fixture = Fixture::new().unwrap();
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_screencopy(3).unwrap();
    let mut drawer = FakeCaptureDrawer::new();
    let output = fixture.output_id();
    for x in [0, 40] {
        let frame = client
            .screencopy(&manager, "fixture-1", false, Some((x, 0, 10, 10)))
            .unwrap();
        let buffer = client
            .screencopy_buffer(Format::Xrgb8888, 10, 10, 40)
            .unwrap();
        frame.copy_with_damage(&buffer);
        fixture.settle(&mut [&mut client]).unwrap();
        let captures = fixture.state_mut().scene_for(output).captures;
        assert_eq!(captures.len(), 1);
        assert_eq!(drawer.draw(captures), usize::from(x == 0));
        drawer.complete();
        fixture.settle(&mut [&mut client]).unwrap();
    }
}

#[cfg(feature = "testkit")]
#[test]
fn pending_copies_share_a_byte_limit_and_destroy_releases_the_charge() {
    use crate::testkit::fixture::Fixture;
    use wayland_client::protocol::wl_shm::Format;
    use wayland_protocols_wlr::screencopy::v1::client::zwlr_screencopy_frame_v1::Event;

    // Each 2x2 readback also needs its own 1920x1200 image.
    let mut fixture = Fixture::two_outputs().unwrap();
    let mut client = fixture.connect().unwrap();
    let manager = client.bind_screencopy(3).unwrap();
    let submit = |client: &mut crate::testkit::client::TestClient| {
        let frame = client
            .screencopy(&manager, "fixture-1", false, Some((0, 0, 1, 1)))
            .unwrap();
        let buffer = client.screencopy_buffer(Format::Xrgb8888, 2, 2, 8).unwrap();
        frame.copy(&buffer);
        frame
    };
    let count = (512 * 1024 * 1024) / (4 * (1920 * 1200 + 2 * 2));
    let frames: Vec<_> = (0..count).map(|_| submit(&mut client)).collect();
    let excess = submit(&mut client);
    fixture.settle(&mut [&mut client]).unwrap();
    assert!(matches!(
        client.screencopy_events(&excess),
        [Event::Buffer { .. }, Event::BufferDone, Event::Failed]
    ));
    assert_eq!(fixture.state().captures_running(), count);
    frames[0].destroy();
    let replacement = submit(&mut client);
    fixture.settle(&mut [&mut client]).unwrap();
    assert_eq!(client.screencopy_events(&replacement).len(), 2);
    assert_eq!(fixture.state().captures_running(), count);
}

/// The image kept for an output is handed to its next copy alone; another size's, or another
/// output's, is not.
#[test]
fn a_kept_image_is_handed_to_one_copy_of_its_output() {
    let manager = ManagerData::default();
    let (full, other) = (Size::new(900, 600).unwrap(), Size::new(600, 900).unwrap());
    let mut images = IdleImages::default();
    let kept = images.take(OutputId(0), full);
    let same = |a: &CaptureImageKey, b: &CaptureImageKey| a.downgrade().ptr_eq(&b.downgrade());
    images.keep(idle(&kept, full, &manager));
    assert!(!same(&images.take(OutputId(1), full), &kept));
    assert!(!same(&images.take(OutputId(0), other), &kept));
    assert!(same(&images.take(OutputId(0), full), &kept));
    assert!(!same(&images.take(OutputId(0), full), &kept), "it is used");
}

/// The images no copy uses are one an output at most, and go with their manager, their
/// output's mode, after a while and with their device.
#[test]
fn a_kept_image_goes_once_no_copy_will_use_it() {
    let size = Size::new(900, 600).unwrap();
    let at = |ms| MonoTime::from_since_origin(Duration::from_millis(ms));
    let gone = |then: &dyn Fn(&mut IdleImages, ManagerData)| {
        let manager = ManagerData::default();
        let image = CaptureImageKey::new();
        let held = image.downgrade();
        let mut images = IdleImages::default();
        images.keep(idle(&image, size, &manager));
        drop(image);
        then(&mut images, manager);
        held.strong_count() == 0
    };
    assert!(!gone(
        &|images, _manager| images.sweep(at(999), |_| Some(size))
    ));
    assert!(gone(
        &|images, _manager| images.sweep(at(1000), |_| Some(size))
    ));
    assert!(gone(&|images, manager| {
        drop(manager);
        images.sweep(at(0), |_| Some(size));
    }));
    assert!(gone(&|images, _manager| images.sweep(at(0), |_| None)));
    assert!(gone(
        &|images, _manager| images.sweep(at(0), |_| Size::new(600, 900).ok())
    ));
    assert!(gone(&|images, _manager| images.clear()));
    assert!(gone(&|images, manager| {
        images.keep(idle(&CaptureImageKey::new(), size, &manager));
    }));
}

/// `image`, last used by a copy of `manager`'s of the first output.
fn idle(image: &CaptureImageKey, size: Size<i32, Framebuffer>, manager: &ManagerData) -> Idle {
    Idle {
        output: OutputId(0),
        size,
        image: image.clone(),
        manager: Arc::downgrade(&manager.0),
        since: MonoTime::ORIGIN,
    }
}
