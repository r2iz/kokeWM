// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::output::RenderingFallback;
use crate::testkit::fake_scanout::{CommitFailure, PlaneRefusal};
use std::rc::Rc;

fn deep(color: OutputColor) -> Rig {
    let mut rig = Rig::with_planes(FakePlanes {
        primary: true,
        overlays: 1,
        cursor: true,
    });
    rig.render
        .presenter_mut()
        .set_format(ScanoutDepth::Bits10)
        .unwrap();
    rig.render
        .set_color(&color, rig.render.color_epoch().next());
    rig.deep = Some(color);
    rig.feed();
    let xr30 = Format {
        code: Fourcc::Xrgb2101010,
        modifier: Modifier::Linear,
    };
    let formats = FormatSet::from_iter(plane_formats().iter().copied().chain([xr30]));
    rig.feedback = Some(
        OutputFeedback::new(rig.fixture.dmabuf_main_device(), &formats, card(), &formats).unwrap(),
    );
    if color != OutputColor::Sdr {
        let manager = rig.client.bind_color_manager(2).unwrap();
        let creator = rig.client.create_params(manager).unwrap();
        for request in [
            ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
            ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
            ParamsRequest::MaxCll(1000),
        ] {
            rig.client.params(creator, request).unwrap();
        }
        let description = rig.client.create_from_params(creator).unwrap();
        rig.settle();
        let surface = rig.client.get_color_surface(manager, rig.toplevel).unwrap();
        rig.client
            .set_surface_description(surface, description, 0)
            .unwrap();
    }
    rig.show(Fourcc::Xrgb2101010, (W, H));
    rig
}

#[test]
fn deep_scanout_hdr10_immediate_obeys_the_applied_hint_and_submitted_planes() {
    use crate::app::profiles::{OutputSettings, OutputWishes};
    use crate::output::configure::HeadIdentity;
    use wayland_protocols::wp::tearing_control::v1::client::wp_tearing_control_v1::PresentationHint;

    let mut rig = deep(hdr_color());
    rig.render
        .presenter_mut()
        .chain_mut()
        .set_async_capable(true);
    let id = HeadIdentity {
        make: "test".into(),
        model: "HDR10".into(),
        serial: String::new(),
        connector: "DP-1".into(),
    };
    let profile = OutputWishes::default().changed(
        &id,
        OutputSettings {
            tearing: Some(true),
            ..Default::default()
        },
    );
    assert!(profile.allows_tearing(&id) && rig.render.presenter().supports_async_page_flip());
    rig.immediate = Some(Default::default());
    let submit = |rig: &mut Rig, capture, direct, expected| {
        let (_, frame, planes, _) = rig.frame(capture).unwrap();
        let queued = rig.render.presenter().last_queued().unwrap();
        assert_eq!(matches!(planes.primary, PrimaryOutcome::Scanout(_)), direct);
        assert_eq!(queued.frame.gpu_work.is_none(), direct);
        assert_eq!(
            (
                queued.armed_async,
                queued.requested_async,
                queued.async_flip
            ),
            expected,
            "frame {frame:?} ({capture:?}, {planes:?})"
        );
        rig.flip(frame);
        queued
    };
    let ordinary = (false, false, false);
    let transition = (true, false, false);
    let immediate = (true, true, true);
    let next = |rig: &mut Rig| rig.show(Fourcc::Xrgb2101010, (W, H));
    submit(&mut rig, Capture::None, true, ordinary);
    next(&mut rig);
    let hint = rig.client.request_async(rig.toplevel);
    rig.client.commit(rig.toplevel).unwrap();
    rig.settle();
    submit(&mut rig, Capture::None, true, ordinary);
    next(&mut rig);
    submit(&mut rig, Capture::None, true, immediate);
    next(&mut rig);
    rig.render.presenter_mut().chain_mut().reject_next_async();
    submit(&mut rig, Capture::None, true, (true, true, false));
    next(&mut rig);
    submit(&mut rig, Capture::Embedded, false, transition);
    next(&mut rig);
    submit(&mut rig, Capture::None, true, transition);
    next(&mut rig);
    submit(&mut rig, Capture::None, true, immediate);

    rig.fixture.pointer_at(10.0, 10.0);
    rig.settle();
    rig.show_cursor = true;
    rig.client.set_cursor_surface((4, 4), (1, 1)).unwrap();
    rig.settle();
    next(&mut rig);
    submit(&mut rig, Capture::None, true, transition);
    rig.show_cursor = false;
    next(&mut rig);
    submit(&mut rig, Capture::None, true, transition);

    let mut brighter = hdr_color();
    if let OutputColor::Hdr10 { display, .. } = &mut brighter {
        display.peak = Nits::new(1200.).unwrap();
    }
    for color in [brighter, OutputColor::Sdr, hdr_color()] {
        rig.render
            .set_color(&color, rig.render.color_epoch().next());
        rig.deep = Some(color);
        next(&mut rig);
        submit(
            &mut rig,
            Capture::None,
            color != OutputColor::Sdr,
            transition,
        );
    }
    rig.render.presenter_mut().turn_off().unwrap();
    rig.planes.disabled();
    next(&mut rig);
    assert!(submit(&mut rig, Capture::None, true, transition).modeset);
    next(&mut rig);
    submit(&mut rig, Capture::None, true, immediate);
    next(&mut rig);
    hint.set_presentation_hint(PresentationHint::Vsync);
    rig.client.commit(rig.toplevel).unwrap();
    rig.settle();
    submit(&mut rig, Capture::None, true, ordinary);
}

#[test]
fn deep_scanout_residency_feedback_and_rejection() {
    for color in [OutputColor::Sdr, hdr_color()] {
        let mut rig = deep(color);
        let root = rig.root();
        let mut displayed = rig.buffer;
        for n in 0..3 {
            let (flags, id, outcome, changed) = rig.frame(Capture::None).unwrap();
            assert!(flags.primary && !flags.overlay, "{color:?}: {flags:?}");
            assert_eq!(
                outcome.elements.get(&root),
                Some(&ElementOutcome::ZeroCopy),
                "{color:?} {outcome:?}"
            );
            assert!(matches!(outcome.primary, PrimaryOutcome::Scanout(_)));
            assert_eq!(changed, n == 0);
            assert!(
                rig.render
                    .presenter()
                    .last_queued()
                    .unwrap()
                    .frame
                    .gpu_work
                    .is_none()
            );
            rig.flip(id);
            assert_eq!(rig.holds(), [HoldState::OnScreen(id)]);
            assert!(rig.feedbacks().1);
            let feedback = rig.client.surface_dmabuf_feedback(rig.toplevel).unwrap();
            assert_eq!(
                feedback.tranches[0].formats,
                [(Fourcc::Xrgb2101010 as u32, 0)]
            );
            assert!(!feedback.tranches[1].scanout);
            displayed = rig.buffer;
            rig.show(Fourcc::Xrgb2101010, (W, H));
        }
        let held = rig.holds();
        rig.render
            .presenter_mut()
            .chain_mut()
            .fail_next_queue(CommitFailure::Kms);
        assert!(rig.try_frame(Capture::None).is_err());
        assert_eq!(rig.holds(), held);
        assert!(!rig.released(displayed));
        let (_, retry, outcome, _) = rig.frame(Capture::None).unwrap();
        assert_eq!(outcome.primary, PrimaryOutcome::Composited);
        assert!(
            rig.render
                .presenter()
                .last_queued()
                .unwrap()
                .frame
                .gpu_work
                .is_some()
        );
        assert_eq!(rig.holds(), held);
        assert!(!rig.released(displayed));
        rig.flip(retry);
        assert!(rig.released(displayed));
        assert!(rig.holds().is_empty());
        rig.show(Fourcc::Xrgb2101010, (W, H));
        let (_, id, outcome, _) = rig.frame(Capture::None).unwrap();
        assert!(matches!(outcome.primary, PrimaryOutcome::Scanout(_)));
        rig.flip(id);
        let held = rig.holds();
        rig.show(Fourcc::Xrgb2101010, (W, H));
        rig.render
            .presenter_mut()
            .chain_mut()
            .refuse_next(PlaneRefusal::Primary(RenderingFallback::ScanoutFailed));
        let (_, frame, outcome, _) = rig.frame(Capture::None).unwrap();
        assert_eq!(outcome.primary, PrimaryOutcome::Composited);
        assert_eq!(rig.holds(), held);
        rig.flip(frame);
        assert!(rig.holds().is_empty());
        for capture in [Capture::NoCursor, Capture::Embedded] {
            rig.show(Fourcc::Xrgb2101010, (W, H));
            let (flags, frame, outcome, _) = rig.frame(capture).unwrap();
            assert!(!flags.primary && !flags.overlay);
            assert_eq!(outcome.primary, PrimaryOutcome::Composited);
            rig.flip(frame);
        }
        rig.show(Fourcc::Xrgb2101010, (W, H));
        let (_, id, _, _) = rig.frame(Capture::None).unwrap();
        rig.flip(id);
        let displayed = rig.buffer;
        rig.show(Fourcc::Xrgb2101010, (W, H));
        assert!(!rig.released(displayed));
        rig.render.presenter_mut().turn_off().unwrap();
        rig.planes.disabled();
        assert!(rig.released(displayed));
        assert!(rig.holds().is_empty());
    }
}

#[test]
fn hdr_cursor_memory_is_pq_and_is_reused_until_the_image_changes() {
    use crate::elements::overlay::{OverlayCache, output_elements};
    use crate::elements::scene::{SceneCursor, SceneImage};
    use smithay::backend::renderer::element::{RenderElement as _, UnderlyingStorage};
    let color = hdr_color();
    let mut rig = deep(color);
    let mut cache = OverlayCache::new();
    let mut facts = rig.facts(Capture::None, false);
    facts.settings.hdr10 = false;
    let mut scene = rig.scene();
    let pixels: Rc<[u8]> = Rc::from([255, 255, 255, 255, 0, 0, 0, 0]);
    let mut first = None;
    for x in [1.0, 5.0] {
        scene.cursor = Some(SceneCursor::Image(SceneImage {
            key: OverlayKey(1),
            pixels: pixels.clone(),
            size: Size::new(2, 1).unwrap(),
            loc: Point::new(x, 1.0),
        }));
        let flags = rig
            .planes
            .wish(&facts, &color, &mut scene, &rig.frame, now());
        assert!(flags.cursor && !flags.primary);
        cache.offer_cursor_plane(flags.cursor);
        let placed = output_elements(&mut rig.renderer, &scene, &rig.frame, &mut cache).unwrap();
        let Some(UnderlyingStorage::Memory(memory)) =
            placed.elements[0].underlying_storage(&mut rig.renderer)
        else {
            panic!("expected encoded ARGB8888");
        };
        assert_eq!(*first.get_or_insert(memory.as_ptr()), memory.as_ptr());
        assert_eq!(memory.to_vec(), [148, 148, 148, 255, 0, 0, 0, 0]);
    }
    if let Some(SceneCursor::Image(image)) = &mut scene.cursor {
        image.pixels = Rc::from([0, 0, 0, 127, 0, 0, 0, 0]);
    }
    let flags = rig
        .planes
        .wish(&facts, &color, &mut scene, &rig.frame, now());
    assert!(!flags.cursor);
}

#[test]
fn hdr_cursor_refusal_composites_the_whole_frame() {
    use crate::elements::scene::{SceneCursor, SceneImage};
    let mut rig = deep(hdr_color());
    let image = SceneImage {
        key: OverlayKey(1),
        pixels: Rc::from([255, 255, 255, 255]),
        size: Size::new(1, 1).unwrap(),
        loc: Point::new(1.0, 1.0),
    };
    let cursor = |scene: &mut SceneSnapshot| scene.cursor = Some(SceneCursor::Image(image.clone()));
    let (flags, first, outcome, _) = rig.frame_with(Capture::None, cursor).unwrap();
    assert!(flags.primary && flags.cursor);
    assert!(matches!(outcome.primary, PrimaryOutcome::Scanout(_)));
    assert_eq!(outcome.cursor, CursorOutcome::OnPlane);
    rig.flip(first);
    rig.render
        .presenter_mut()
        .chain_mut()
        .refuse_next(PlaneRefusal::Cursor(crate::output::NotTakenAt::Test));
    rig.show(Fourcc::Xrgb2101010, (W, H));
    let (_, second, outcome, _) = rig.frame_with(Capture::None, cursor).unwrap();
    assert_eq!(outcome.primary, PrimaryOutcome::Composited);
    assert!(matches!(outcome.cursor, CursorOutcome::NotTaken(_)));
    rig.flip(second);
    assert!(rig.holds().is_empty());
}

#[test]
fn deep_scanout_requires_the_swapchain_modifier_and_opaque_coverage() {
    for color in [OutputColor::Sdr, hdr_color()] {
        let mut rig = deep(color);
        for (code, modifier) in [
            (Fourcc::Xrgb2101010, Modifier::I915_x_tiled),
            (Fourcc::Argb2101010, Modifier::Linear),
        ] {
            let buffer = rig
                .client
                .create_dmabuf_with(
                    DmabufSpec {
                        width: W,
                        height: H,
                        fourcc: code as u32,
                        modifier: u64::from(modifier),
                        planes: vec![DmabufSpecPlane {
                            fd: signaled_plane(),
                            offset: 0,
                            stride: (W * 4).unsigned_abs(),
                        }],
                    },
                    DmabufCreate::Immediate,
                )
                .unwrap();
            rig.client.attach_buffer(rig.toplevel, buffer).unwrap();
            rig.settle();
            let (_, id, planes, _) = rig.frame(Capture::None).unwrap();
            assert_eq!(planes.primary, PrimaryOutcome::Composited);
            assert!(planes.overlays.is_empty());
            assert!(rig.holds().is_empty());
            rig.flip(id);
        }
    }
}

#[test]
fn deep_scanout_client_cursor_uses_a_snapshot_and_respects_capture() {
    let mut rig = deep(hdr_color());
    rig.fixture.pointer_at(10.0, 10.0);
    rig.settle();
    rig.show_cursor = true;
    rig.client.set_cursor_surface((4, 4), (1, 1)).unwrap();
    rig.settle();
    let mut scene = rig.scene();
    let facts = rig.facts(Capture::None, false);
    let flags = rig
        .planes
        .wish(&facts, &hdr_color(), &mut scene, &rig.frame, now());
    assert!(flags.cursor);
    assert_eq!(&scene.encoded_cursor.unwrap()[..4], &[148, 148, 148, 255]);
    for capture in [Capture::None, Capture::NoCursor, Capture::Embedded] {
        rig.show(Fourcc::Xrgb2101010, (W, H));
        let (flags, id, planes, _) = rig.frame(capture).unwrap();
        assert_eq!(flags.primary, capture == Capture::None);
        assert_eq!(
            planes.cursor == CursorOutcome::OnPlane,
            capture != Capture::Embedded
        );
        rig.flip(id);
    }
    rig.client
        .set_cursor_surface_with(
            crate::testkit::client::ShmContents::SizedPattern {
                width: 4,
                height: 4,
            },
            (1, 1),
        )
        .unwrap();
    rig.settle();
    rig.show(Fourcc::Xrgb2101010, (W, H));
    let (flags, id, planes, _) = rig.frame(Capture::None).unwrap();
    assert!(!flags.primary && !flags.cursor);
    assert_eq!(planes.primary, PrimaryOutcome::Composited);
    rig.flip(id);
}

#[test]
#[ignore = "fake-chain CPU timing, including the Wayland commit and flip"]
fn deep_scanout_frame_cost() {
    const FRAMES: u32 = 200;
    for color in [OutputColor::Sdr, hdr_color()] {
        let mut rig = deep(color);
        for (capture, refused) in [
            (Capture::None, false),
            (Capture::None, true),
            (Capture::Embedded, false),
        ] {
            let mut direct = 0;
            let mut draws = 0;
            let started = now();
            for _ in 0..FRAMES {
                rig.show(Fourcc::Xrgb2101010, (W, H));
                if refused {
                    rig.render
                        .presenter_mut()
                        .chain_mut()
                        .refuse_next(PlaneRefusal::Primary(RenderingFallback::ScanoutFailed));
                }
                let (_, id, planes, _) = rig.frame(capture).unwrap();
                direct += u32::from(matches!(planes.primary, PrimaryOutcome::Scanout(_)));
                draws += u32::from(
                    rig.render
                        .presenter()
                        .last_queued()
                        .unwrap()
                        .frame
                        .gpu_work
                        .is_some(),
                );
                rig.flip(id);
            }
            let elapsed = now().saturating_duration_since(started) / FRAMES;
            println!(
                "{color:?} {capture:?} refused={refused} {direct}/{FRAMES} direct, {draws} draws, {elapsed:?}/frame"
            );
            assert_eq!(
                (direct, draws),
                if capture == Capture::None && !refused {
                    (FRAMES, 0)
                } else {
                    (0, FRAMES)
                }
            );
        }
    }
}

#[test]
fn deep_scanout_vetoed_cursor_is_never_encoded() {
    use crate::elements::scene::{SceneCursor, SceneImage};
    let mut rig = deep(hdr_color());
    let facts = rig.facts(Capture::None, false);
    let mut scene = rig.scene();
    scene.cursor = Some(SceneCursor::Image(SceneImage {
        key: OverlayKey(7),
        pixels: Rc::from([255; 4]),
        size: Size::new(1, 1).unwrap(),
        loc: Point::new(1., 1.),
    }));
    scene.overlays.push(SceneOverlay::Backdrop(SceneBackdrop {
        key: OverlayKey(3),
        rect: Rect::new(Point::new(8., 8.), Size::new(16., 16.).unwrap()).unwrap(),
        effect: BackdropEffect::Invert,
    }));
    let flags = rig
        .planes
        .wish(&facts, &hdr_color(), &mut scene, &rig.frame, now());
    assert!(!flags.cursor);
    assert!(scene.encoded_cursor.is_none());
    assert_eq!(
        rig.planes.cursor.unwrap().reason,
        crate::output::planes::CursorReason::Effect
    );
}

#[test]
fn deep_scanout_unchanged_pq_video_enters_and_leaves_an_xr30_pipewire_cast() {
    use crate::testkit::{fake_capture::FakeCaptureDrawer, fake_cast_stream::FakeCastStreams};
    use koke_dbus::{
        Reply,
        mutter::{CastId, CastRequest, CastSource, CursorMode},
    };
    use koke_pipewire::{Memory, VideoFormat, XRGB2101010};
    use std::os::unix::fs::FileExt;
    use std::time::Duration;
    for cursor in [CursorMode::Metadata, CursorMode::Embedded] {
        let color = hdr_color();
        let mut rig = deep(color);
        let output = rig.fixture.output_id();
        rig.fixture.change_output(output_frame());
        let state = rig.fixture.state_mut();
        state.use_config(parse("[capture]\npipewire_hdr = true").unwrap());
        state.output_color_presented(
            output,
            crate::app::color::outputs::output_description(&color, koke_color::Primaries::BT2020),
        );
        state.probe_hdr_casts(|_| true);
        rig.fixture.pointer_at(10., 10.);
        rig.settle();
        rig.show_cursor = true;
        rig.client.set_cursor_surface((4, 4), (1, 1)).unwrap();
        rig.settle();
        let video = rig.buffer;
        let (_, record) = rig.fixture.state().windows().iter().next().unwrap();
        let surface = record.window().toplevel().unwrap().wl_surface();
        let decode = surface_color_plan(surface).unwrap().decode.unwrap();
        let adapt = koke_color::OutputAdapt::for_window(color.adapt_target().unwrap(), [&decode]);
        let (_, first, planes, _) = rig.frame(Capture::None).unwrap();
        assert!(matches!(planes.primary, PrimaryOutcome::Scanout(_)));
        assert_eq!(planes.cursor, CursorOutcome::OnPlane);
        rig.flip(first);
        let id = CastId::from_raw(7);
        let streams = FakeCastStreams::default();
        let state = rig.fixture.state_mut();
        state.serve_casts(Box::new(streams.clone()));
        let (answer, reply) = Reply::channel();
        state.start_cast(
            CastRequest {
                id,
                source: CastSource::Monitor {
                    connector: "fixture-1".into(),
                },
                cursor,
            },
            answer,
        );
        let stream = streams.opened()[0].clone();
        assert_eq!(stream.offers()[0].formats[0].fourcc, XRGB2101010);
        stream.ready(42);
        stream.negotiate(
            VideoFormat {
                fourcc: XRGB2101010,
                width: W as u32,
                height: H as u32,
                max_fps: (60, 1),
                memory: Memory::Memfd,
            },
            2,
        );
        state.dispatch_casts();
        reply.wait_blocking(Duration::from_secs(1)).unwrap();
        let embedded = cursor == CursorMode::Embedded;
        let mode = state.capture_on_output(output);
        assert_eq!(
            mode,
            if embedded {
                Capture::Embedded
            } else {
                Capture::NoCursor
            }
        );
        let mut captures = Vec::new();
        let (_, second, planes, _) = rig
            .frame_with(mode, |scene| captures = scene.captures.clone())
            .unwrap();
        assert_eq!(planes.primary, PrimaryOutcome::Composited);
        assert_eq!(planes.cursor == CursorOutcome::OnPlane, !embedded);
        rig.flip(second);
        let [capture] = captures.as_slice() else {
            panic!("expected a single negotiated capture")
        };
        assert!(capture.requires_pq());
        assert_eq!(capture.cursor, embedded);
        let CaptureDest::Memfd(dest) = &capture.dest else {
            panic!("expected XR30 memfd")
        };
        assert_eq!(dest.format, Fourcc::Xrgb2101010);
        let plan = capture.color_plan(Some(color.encode_plan()));
        // The fake renderer does not sample a DMA-BUF. Feed a PQ sample through
        // the committed surface decode and the negotiated capture encode.
        let gray = 594. / 1023.;
        let white = adapt.apply(decode.apply([gray, gray, gray, 1.]));
        let mut reference = koke_render::reference::RefFrame::new(
            2,
            1,
            crate::vk_smithay::formats::fourcc_to_gpu(dest.format),
        );
        reference.record(koke_render::ops::DrawOp::Clear {
            color: koke_render::ops::Premultiplied([1., 0., 0., 1.]),
            at: vec![Rect::from_size(Size::new(1, 1).unwrap())],
        });
        reference.record(koke_render::ops::DrawOp::Clear {
            color: koke_render::ops::Premultiplied(white.map(|v| v as f32)),
            at: vec![Rect::new(Point::new(1, 0), Size::new(1, 1).unwrap()).unwrap()],
        });
        let pixel = reference.finish_10bit(&plan, &koke_render::EncodeDamage::Full, None);
        std::fs::File::from(dest.fd.try_clone().unwrap())
            .write_all_at(&pixel.bytes, 0)
            .unwrap();
        let mut drawer = FakeCaptureDrawer::new();
        drawer.set_hdr(true);
        drawer.frame(koke_render::EncodeDamage::Full);
        assert_eq!(drawer.draw(captures), 1);
        for job in rig
            .fixture
            .state_mut()
            .offscreen_captures(&mut |_, _, _| false)
        {
            drawer.draw(job.captures);
        }
        drawer.complete();
        rig.fixture.state_mut().refresh_published();
        let queued = stream.take_queued();
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].meta.cursor.is_some(), !embedded);
        let red = (3_u32 << 30) | (545 << 20) | (335 << 10) | 225;
        assert_eq!(
            &stream.pixels(queued[0].buffer).unwrap()[..4],
            &red.to_le_bytes()
        );
        let white = (3_u32 << 30) | (594 << 20) | (594 << 10) | 594;
        assert_eq!(
            &stream.pixels(queued[0].buffer).unwrap()[4..8],
            &white.to_le_bytes()
        );
        rig.fixture.state_mut().stop_cast(id);
        let mode = rig.fixture.state().capture_on_output(output);
        assert_eq!(mode, Capture::None);
        let (_, last, planes, _) = rig.frame(mode).unwrap();
        assert!(matches!(planes.primary, PrimaryOutcome::Scanout(_)));
        assert_eq!(planes.cursor, CursorOutcome::OnPlane);
        rig.flip(last);
        assert!(!rig.released(video));
    }
}
