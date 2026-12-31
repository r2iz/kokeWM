// SPDX-License-Identifier: GPL-3.0-or-later

use koke_color::{DisplayLuminance, ImageDescription, Nits, OutputColor, Primaries};
use koke_pipewire::XRGB2101010;
use smithay::backend::allocator::Fourcc;

use super::*;
use crate::app::color::outputs::output_description;
use crate::output::capture::{CaptureDest, CaptureOutcome};

const HDR: VideoFormat = VideoFormat {
    fourcc: XRGB2101010,
    ..FORMAT
};

pub(super) fn hdr_fixture() -> Fixture {
    let mut fixture = Fixture::new().unwrap();
    let config = crate::config::parse("[capture]\npipewire_hdr = true").unwrap();
    fixture.state_mut().use_config(config);
    let id = fixture.output_id();
    fixture
        .state_mut()
        .output_color_presented(id, ImageDescription::windows_bt2100());
    fixture.state_mut().probe_hdr_casts(|_| true);
    fixture
}

#[test]
fn hdr_requires_opt_in_a_pq_monitor_and_a_supported_readback() {
    for (opt_in, pq, supports) in [
        (false, true, true),
        (true, false, true),
        (true, true, false),
        (true, true, true),
    ] {
        let mut fixture = Fixture::new().unwrap();
        if opt_in {
            fixture
                .state_mut()
                .use_config(crate::config::parse("[capture]\npipewire_hdr = true").unwrap());
        }
        let id = fixture.output_id();
        if pq {
            fixture
                .state_mut()
                .output_color_presented(id, ImageDescription::windows_bt2100());
        }
        fixture.state_mut().probe_hdr_casts(|_| supports);
        let (_, stream, _reply) = start(&mut fixture);
        let formats = &stream.offers()[0].formats;
        let enabled = opt_in && pq && supports;
        assert_eq!(formats[0].fourcc == XRGB2101010, enabled);
        assert_eq!(formats[usize::from(enabled)].fourcc, XRGB8888);
        assert_eq!(formats.len(), 4 + usize::from(enabled));
    }
}

#[test]
fn hdr_monitor_legacy_client_keeps_sdr_and_window_offers_stay_sdr() {
    let mut fixture = hdr_fixture();
    let (_client, _window) = mapped(&mut fixture);
    let window = published_window(&fixture);
    let (_, stream) = streaming(&mut fixture, 2);
    let mut drawer = FakeCaptureDrawer::new();
    drawer.set_hdr(true);
    assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
    assert_eq!(stream.take_queued().len(), 1);
    fixture.state_mut().stop_cast(CastId::from_raw(7));
    let (_, window_stream) = window_cast(&mut fixture, window);
    assert!(
        window_stream.offers()[0]
            .formats
            .iter()
            .all(|f| f.fourcc != XRGB2101010)
    );
}

#[test]
fn negotiated_xr30_encodes_absolute_pq_from_the_scene_with_bt2020_primaries() {
    let mut fixture = hdr_fixture();
    let (_, stream, reply) = start(&mut fixture);
    placed(&mut fixture, &stream, reply, HDR, 2);
    let id = fixture.output_id();
    let captures = fixture.state_mut().scene_for(id).captures;
    let [capture] = captures.as_slice() else {
        panic!("a monitor capture")
    };
    let CaptureDest::Memfd(dest) = &capture.dest else {
        panic!("a stream memfd")
    };
    assert_eq!(dest.format, Fourcc::Xrgb2101010);
    assert!(capture.requires_pq());
    assert_eq!(dest.stride, 1280 * 4);
    let nits = |v| Nits::new(v).unwrap();
    let source = OutputColor::Hdr10 {
        reference_white: nits(203.),
        display: DisplayLuminance {
            peak: nits(1000.),
            max_frame_average: nits(400.),
            min: nits(0.01),
        },
    }
    .encode_plan();
    let plan = capture.color_plan(Some(source));
    let code = |rgb| plan.apply(rgb).map(|v| (v * 1023.).round() as u32);
    assert_eq!(code([0.; 3]), [0; 3]);
    assert_eq!(code([1.; 3]), [594; 3]);
    assert_eq!(code([(1000.0_f64 / 203.).powf(1. / 2.2); 3]), [769; 3]);
    assert_eq!(code([1., 0., 0.]), [545, 335, 225]);
    let mut reference = koke_render::reference::RefFrame::new(
        1,
        1,
        crate::vk_smithay::formats::fourcc_to_gpu(dest.format),
    );
    reference.record(koke_render::ops::DrawOp::Clear {
        color: koke_render::ops::Premultiplied([1., 0., 0., 1.]),
        at: vec![koke_geom::Rect::from_size(size(1, 1))],
    });
    let pixel = reference.finish_10bit(&plan, &EncodeDamage::Full, None);
    let word = (3_u32 << 30) | (545 << 20) | (335 << 10) | 225;
    assert_eq!(pixel.bytes, word.to_le_bytes());
    assert_eq!(
        capture
            .color_plan(Some(OutputColor::Sdr.encode_plan()))
            .pq(),
        None
    );
}

#[test]
fn a_mode_switch_retires_pending_hdr_frames_even_before_old_buffers_are_removed() {
    let mut fixture = hdr_fixture();
    let (_, stream, reply) = start(&mut fixture);
    placed(&mut fixture, &stream, reply, HDR, 3);
    let mut drawer = FakeCaptureDrawer::new();
    drawer.set_hdr(true);
    assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
    assert_eq!(stream.take_queued().len(), 1);
    next_deadline();
    assert_eq!(frame(&mut fixture, &mut drawer, true, false), 1);
    let id = fixture.output_id();
    fixture
        .state_mut()
        .output_color_presented(id, output_description(&OutputColor::Sdr, Primaries::BT709));
    drawer.complete();
    fixture.state_mut().refresh_published();
    assert_eq!(stream.offers().last().unwrap().formats[0].fourcc, XRGB8888);
    assert!(stream.take_queued().is_empty());
    stream.consume();
    let new = stream.negotiate(FORMAT, 2);
    fixture.state_mut().dispatch_casts();
    drawer.set_hdr(false);
    next_deadline();
    assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
    assert!(new.contains(&stream.take_queued()[0].buffer));
}

#[test]
fn revoked_cast_cannot_publish_a_pending_hdr_frame() {
    let mut fixture = hdr_fixture();
    let (_, stream, reply) = start(&mut fixture);
    placed(&mut fixture, &stream, reply, HDR, 2);
    let mut drawer = FakeCaptureDrawer::new();
    drawer.set_hdr(true);
    assert_eq!(frame(&mut fixture, &mut drawer, true, false), 1);
    fixture.state_mut().stop_cast(CastId::from_raw(7));
    drawer.complete();
    fixture.state_mut().refresh_published();
    assert!(stream.dropped());
    assert!(stream.take_queued().is_empty());
}

#[test]
fn a_refused_hdr_render_falls_back_only_until_the_next_pq_mode() {
    let mut fixture = hdr_fixture();
    let (_, stream, reply) = start(&mut fixture);
    placed(&mut fixture, &stream, reply, HDR, 2);
    let id = fixture.output_id();
    let capture = fixture.state_mut().scene_for(id).captures.pop().unwrap();
    capture.ticket.fulfil(CaptureOutcome::Refused);
    fixture.state_mut().refresh_published();
    assert!(stream.take_queued().is_empty());
    assert_eq!(stream.offers().last().unwrap().formats[0].fourcc, XRGB8888);
    stream.negotiate(FORMAT, 2);
    fixture.state_mut().dispatch_casts();
    let mut drawer = FakeCaptureDrawer::new();
    next_deadline();
    assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
    assert_eq!(stream.take_queued().len(), 1);
    assert_eq!(stream.offers().len(), 2);

    fixture
        .state_mut()
        .output_color_presented(id, output_description(&OutputColor::Sdr, Primaries::BT709));
    fixture.state_mut().refresh_published();
    fixture
        .state_mut()
        .output_color_presented(id, ImageDescription::windows_bt2100());
    fixture.state_mut().probe_hdr_casts(|_| true);
    fixture.state_mut().refresh_published();
    assert_eq!(stream.offers().len(), 3);
    assert_eq!(
        stream.offers().last().unwrap().formats[0].fourcc,
        XRGB2101010
    );
}

#[test]
fn a_refusal_during_resize_does_not_disable_hdr_at_the_new_size() {
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let mut fixture = hdr_fixture();
    let (_, stream, reply) = start(&mut fixture);
    placed(&mut fixture, &stream, reply, HDR, 2);
    let id = fixture.output_id();
    let capture = fixture.state_mut().scene_for(id).captures.pop().unwrap();
    fixture.change_output(
        OutputFrame::new(
            Point::new(0, 0),
            Size::new(1920, 1200).unwrap(),
            Scale120::ONE,
            Transform::Normal,
        )
        .unwrap(),
    );
    fixture.state_mut().probe_hdr_casts(|_| true);
    capture.ticket.fulfil(CaptureOutcome::Refused);
    fixture.state_mut().refresh_published();
    assert!(stream.take_queued().is_empty());
    assert_eq!(stream.offers().len(), 1);
    pin.set(
        t0.checked_add(koke_pipewire::QUIET + Duration::from_millis(1))
            .unwrap(),
    );
    fixture.state_mut().capture_deadline_passed();
    let offers = stream.offers();
    assert_eq!(offers.len(), 2);
    assert_eq!((offers[1].width, offers[1].height), (1920, 1200));
    assert_eq!(offers[1].formats[0].fourcc, XRGB2101010);
}

#[test]
fn an_sdr_scene_or_delivery_error_loses_one_frame_and_releases_the_hdr_buffer() {
    use crate::output::capture::{CaptureDelivery, CaptureDrawn, DeliveryError};
    use std::task::Poll;

    #[derive(Debug)]
    struct Failed;
    impl CaptureDelivery for Failed {
        fn poll(&mut self) -> Poll<Result<(), DeliveryError>> {
            Poll::Ready(Err(DeliveryError(
                std::io::Error::other("readback failed").into(),
            )))
        }
    }

    for sdr in [true, false] {
        let mut fixture = hdr_fixture();
        let (_, stream, reply) = start(&mut fixture);
        placed(&mut fixture, &stream, reply, HDR, 1);
        let mut drawer = FakeCaptureDrawer::new();
        if sdr {
            assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
        } else {
            let id = fixture.output_id();
            let capture = fixture.state_mut().scene_for(id).captures.pop().unwrap();
            capture.ticket.fulfil(CaptureOutcome::Drawn(CaptureDrawn {
                scene: crate::capture::CaptureHistory::new().now(),
                damage: EncodeDamage::Full,
                tone: Some(capture.tone),
                delivery: Box::new(Failed),
            }));
            fixture.state_mut().refresh_published();
        }
        assert!(stream.take_queued().is_empty());
        assert_eq!(stream.offers().len(), 1);
        drawer.set_hdr(true);
        next_deadline();
        assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
        assert_eq!(stream.take_queued().len(), 1);
    }
}

#[test]
fn a_failed_readback_probe_is_retried_when_the_monitor_reenters_pq() {
    let mut fixture = Fixture::new().unwrap();
    fixture
        .state_mut()
        .use_config(crate::config::parse("[capture]\npipewire_hdr = true").unwrap());
    let id = fixture.output_id();
    fixture
        .state_mut()
        .output_color_presented(id, ImageDescription::windows_bt2100());
    fixture.state_mut().probe_hdr_casts(|_| false);
    let (_, stream, _reply) = start(&mut fixture);
    assert_eq!(stream.offers()[0].formats[0].fourcc, XRGB8888);
    fixture
        .state_mut()
        .probe_hdr_casts(|_| panic!("cached in the same mode"));
    fixture
        .state_mut()
        .output_color_presented(id, output_description(&OutputColor::Sdr, Primaries::BT709));
    fixture.state_mut().probe_hdr_casts(|_| false);
    fixture
        .state_mut()
        .output_color_presented(id, ImageDescription::windows_bt2100());
    fixture.state_mut().probe_hdr_casts(|_| true);
    fixture.state_mut().refresh_published();
    assert_eq!(
        stream.offers().last().unwrap().formats[0].fourcc,
        XRGB2101010
    );
}

#[test]
fn a_stream_claiming_an_unsupported_hdr_memory_type_is_offered_sdr() {
    let mut fixture = hdr_fixture();
    let (_, stream, reply) = start(&mut fixture);
    let invalid = VideoFormat {
        memory: Memory::Dmabuf { modifier: 0 },
        ..HDR
    };
    placed(&mut fixture, &stream, reply, invalid, 0);
    assert_eq!(stream.offers().last().unwrap().formats[0].fourcc, XRGB8888);
    stream.negotiate(invalid, 0);
    fixture.state_mut().dispatch_casts();
    assert_eq!(stream.offers().len(), 2);
}

fn refresh(fixture: &mut Fixture, hz: i32) {
    let output = &fixture
        .state()
        .outputs
        .get(fixture.output_id())
        .unwrap()
        .output;
    let mode = output.current_mode().unwrap();
    output.change_current_state(
        Some(smithay::output::Mode {
            refresh: hz * 1000,
            ..mode
        }),
        None,
        None,
        None,
    );
    fixture.state_mut().refresh_published();
}

#[test]
fn sdr_window_and_monitor_keep_their_buffers_across_fps_only_changes() {
    for (window, pq) in [(true, false), (false, false), (false, true)] {
        let mut fixture = if pq {
            hdr_fixture()
        } else {
            Fixture::new().unwrap()
        };
        let (_client, _window) = mapped(&mut fixture);
        let t0 = MonotonicClock.now();
        let pin = Pin::at(t0);
        let mut drawer = FakeCaptureDrawer::new();
        let stream = if window {
            let id = published_window(&fixture);
            let (_, stream) = window_cast(&mut fixture, id);
            assert_eq!(draw_offscreens(&mut fixture, &mut drawer, true).len(), 1);
            stream
        } else {
            let (_, stream) = streaming(&mut fixture, 2);
            assert_eq!(frame(&mut fixture, &mut drawer, true, false), 1);
            stream
        };
        for hz in [144, 60, 144, 60, 144] {
            refresh(&mut fixture, hz);
        }
        pin.set(
            t0.checked_add(koke_pipewire::QUIET + Duration::from_millis(1))
                .unwrap(),
        );
        fixture.state_mut().capture_deadline_passed();
        assert_eq!(stream.offers().len(), 1);
        drawer.complete();
        fixture.state_mut().refresh_published();
        assert_eq!(stream.take_queued().len(), 1);
    }
}

#[test]
fn hdr_refresh_changes_settle_before_one_offer_and_do_not_delay_sdr() {
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let mut fixture = hdr_fixture();
    let (_, stream, reply) = start(&mut fixture);
    placed(&mut fixture, &stream, reply, HDR, 2);
    let mut drawer = FakeCaptureDrawer::new();
    drawer.set_hdr(true);
    assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
    let first = stream.take_queued().pop().unwrap();
    for hz in [144, 60, 120, 60] {
        refresh(&mut fixture, hz);
    }
    let settled = t0
        .checked_add(koke_pipewire::QUIET + Duration::from_millis(1))
        .unwrap();
    pin.set(settled);
    fixture.state_mut().refresh_published();
    assert_eq!(stream.offers().len(), 1);
    for hz in [90, 120, 144] {
        refresh(&mut fixture, hz);
    }
    assert_eq!(stream.offers().len(), 1);
    let next = settled
        .checked_add(koke_pipewire::QUIET + Duration::from_millis(1))
        .unwrap();
    pin.set(next);
    fixture.state_mut().refresh_published();
    assert_eq!(stream.offers().len(), 2);
    assert_eq!(stream.offers()[1].max_fps, 144);
    let new = stream.negotiate(
        VideoFormat {
            max_fps: (144, 1),
            ..HDR
        },
        2,
    );
    fixture.state_mut().dispatch_casts();
    pin.set(next.checked_add(Duration::from_millis(8)).unwrap());
    assert_eq!(frame(&mut fixture, &mut drawer, false, true), 1);
    let queued = stream.take_queued();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].seq, first.seq + 1);
    assert_ne!(queued[0].buffer, first.buffer);
    assert!(new.contains(&queued[0].buffer));
    assert_eq!(queued[0].meta.damage, [(0, 0, 1280, 800)]);
    refresh(&mut fixture, 60);
    let id = fixture.output_id();
    fixture
        .state_mut()
        .output_color_presented(id, output_description(&OutputColor::Sdr, Primaries::BT709));
    fixture.state_mut().refresh_published();
    assert_eq!(stream.offers().len(), 3);
    assert_eq!(stream.offers()[2].formats[0].fourcc, XRGB8888);
    pin.set(
        next.checked_add(koke_pipewire::QUIET + Duration::from_millis(1))
            .unwrap(),
    );
    fixture.state_mut().refresh_published();
    assert_eq!(stream.offers().len(), 3);
}

#[test]
fn a_refresh_skipped_during_format_loss_is_offered_once_when_xr30_resumes() {
    for through_sdr in [true, false] {
        let pin = Pin::at(MonotonicClock.now());
        let settle = |fixture: &mut Fixture| {
            pin.set(
                MonotonicClock
                    .now()
                    .checked_add(koke_pipewire::QUIET)
                    .unwrap(),
            );
            fixture.state_mut().refresh_published();
        };
        let mut fixture = hdr_fixture();
        let (_, stream, reply) = start(&mut fixture);
        placed(&mut fixture, &stream, reply, HDR, 2);
        refresh(&mut fixture, 144);
        stream.lose_format();
        stream.remove_buffers();
        fixture.state_mut().dispatch_casts();
        settle(&mut fixture);
        settle(&mut fixture);
        assert_eq!(stream.offers().len(), 1);

        if through_sdr {
            stream.negotiate(FORMAT, 2);
            fixture.state_mut().dispatch_casts();
            fixture.state_mut().refresh_published();
            settle(&mut fixture);
            settle(&mut fixture);
            assert_eq!(stream.offers().len(), 1);
            stream.lose_format();
            stream.remove_buffers();
        }
        stream.negotiate(HDR, 2);
        fixture.state_mut().dispatch_casts();
        fixture.state_mut().refresh_published();
        assert_eq!(stream.offers().len(), 1);
        settle(&mut fixture);
        assert_eq!(stream.offers().len(), 2);
        assert_eq!(stream.offers()[1].max_fps, 144);
        assert!(stream.offers()[1].offers_hdr());
        settle(&mut fixture);
        settle(&mut fixture);
        assert_eq!(stream.offers().len(), 2);
    }
}

#[test]
fn a_settled_refresh_change_retries_a_refused_hdr_mode_once() {
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let mut fixture = hdr_fixture();
    let (_, stream, reply) = start(&mut fixture);
    placed(&mut fixture, &stream, reply, HDR, 1);
    let id = fixture.output_id();
    let capture = fixture.state_mut().scene_for(id).captures.pop().unwrap();
    capture.ticket.fulfil(CaptureOutcome::Refused);
    fixture.state_mut().refresh_published();
    stream.negotiate(FORMAT, 2);
    fixture.state_mut().dispatch_casts();
    assert_eq!(stream.offers()[1].formats[0].fourcc, XRGB8888);
    for hz in [90, 120, 144] {
        refresh(&mut fixture, hz);
    }
    assert_eq!(stream.offers().len(), 2);
    pin.set(
        t0.checked_add(koke_pipewire::QUIET + Duration::from_millis(1))
            .unwrap(),
    );
    fixture.state_mut().capture_deadline_passed();
    fixture.state_mut().refresh_published();
    let offers = stream.offers();
    assert_eq!(offers.len(), 3);
    assert_eq!(offers[2].max_fps, 144);
    assert!(offers[2].offers_hdr());
}

fn publish_resize(fixture: &mut Fixture, width: i32, height: i32) {
    fixture.change_output(
        OutputFrame::new(
            Point::new(0, 0),
            Size::new(width, height).unwrap(),
            Scale120::ONE,
            Transform::Normal,
        )
        .unwrap(),
    );
    fixture.state_mut().refresh_published();
}

#[test]
fn a_pq_resize_published_before_the_probe_waits_for_both_the_probe_and_debounce() {
    for (probe_first, had_hdr) in [(true, true), (false, true), (true, false)] {
        let t0 = MonotonicClock.now();
        let pin = Pin::at(t0);
        let (mut fixture, stream) = if had_hdr {
            let mut fixture = hdr_fixture();
            let (_, stream, reply) = start(&mut fixture);
            placed(&mut fixture, &stream, reply, HDR, 2);
            (fixture, stream)
        } else {
            let mut fixture = Fixture::new().unwrap();
            let (_, stream) = streaming(&mut fixture, 2);
            fixture
                .state_mut()
                .use_config(crate::config::parse("[capture]\npipewire_hdr = true").unwrap());
            let id = fixture.output_id();
            fixture
                .state_mut()
                .output_color_presented(id, ImageDescription::windows_bt2100());
            (fixture, stream)
        };
        publish_resize(&mut fixture, 1920, 1200);
        assert_eq!(stream.offers().len(), 1);
        let settle = || {
            pin.set(
                t0.checked_add(koke_pipewire::QUIET + Duration::from_millis(1))
                    .unwrap(),
            )
        };
        if !probe_first {
            settle();
            fixture.state_mut().capture_deadline_passed();
            assert_eq!(stream.offers().len(), 1);
        }
        fixture.state_mut().probe_hdr_casts(|_| true);
        fixture.state_mut().refresh_published();
        if probe_first {
            assert_eq!(stream.offers().len(), 1);
            settle();
            fixture.state_mut().capture_deadline_passed();
        }
        let offers = stream.offers();
        assert_eq!(offers.len(), 2);
        assert_eq!((offers[1].width, offers[1].height), (1920, 1200));
        assert!(offers[1].offers_hdr());
    }
}

#[test]
fn returning_to_the_original_pq_size_before_settling_keeps_the_stream_and_buffer() {
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let mut fixture = hdr_fixture();
    let (_, stream, reply) = start(&mut fixture);
    placed(&mut fixture, &stream, reply, HDR, 1);
    let mut drawer = FakeCaptureDrawer::new();
    drawer.set_hdr(true);
    assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
    let first = stream.take_queued()[0].buffer;
    consume(&mut fixture, &stream);
    publish_resize(&mut fixture, 1920, 1200);
    fixture.state_mut().probe_hdr_casts(|_| true);
    fixture.state_mut().refresh_published();
    publish_resize(&mut fixture, 1280, 800);
    fixture.state_mut().refresh_published();
    fixture.state_mut().probe_hdr_casts(|_| true);
    fixture.state_mut().refresh_published();
    pin.set(
        t0.checked_add(koke_pipewire::QUIET + Duration::from_millis(1))
            .unwrap(),
    );
    fixture.state_mut().capture_deadline_passed();
    assert_eq!(stream.offers().len(), 1);
    assert_eq!(frame(&mut fixture, &mut drawer, true, true), 1);
    let queued = stream.take_queued();
    assert_eq!(queued[0].buffer, first);
    assert_eq!(queued[0].meta.damage, [(0, 0, 1280, 800)]);
}

#[test]
fn actual_hdr_loss_during_a_pending_resize_retires_frames_immediately() {
    enum Loss {
        OptOut,
        LeftPq,
        Unsupported,
    }
    for loss in [Loss::OptOut, Loss::LeftPq, Loss::Unsupported] {
        let mut fixture = hdr_fixture();
        let (_, stream, reply) = start(&mut fixture);
        placed(&mut fixture, &stream, reply, HDR, 1);
        let mut drawer = FakeCaptureDrawer::new();
        drawer.set_hdr(true);
        assert_eq!(frame(&mut fixture, &mut drawer, true, false), 1);
        publish_resize(&mut fixture, 1920, 1200);
        assert_eq!(stream.offers().len(), 1);
        match loss {
            Loss::OptOut => fixture
                .state_mut()
                .use_config(crate::config::parse("[capture]\npipewire_hdr = false").unwrap()),
            Loss::LeftPq => {
                let id = fixture.output_id();
                fixture.state_mut().output_color_presented(
                    id,
                    output_description(&OutputColor::Sdr, Primaries::BT709),
                );
            }
            Loss::Unsupported => fixture.state_mut().probe_hdr_casts(|_| false),
        }
        drawer.complete();
        fixture.state_mut().refresh_published();
        assert!(stream.take_queued().is_empty());
        assert_eq!(stream.offers().len(), 2);
        assert!(!stream.offers()[1].offers_hdr());
    }
}
