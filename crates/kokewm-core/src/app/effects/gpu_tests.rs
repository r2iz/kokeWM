// SPDX-License-Identifier: GPL-3.0-or-later
//! L3: the effects of m4-plan E1, E6, E7, E14–E19 on the GPU (feature `gpu-tests`;
//! run through `scripts/check-gpu.sh`). The output is read back by an independent device and
//! compared with the CPU reference of the same scene (its elements recorded through the same
//! damage tracker and the adapter's conversion, `frame_ops::replay`), and at a few pixels with
//! what the effect means: the opening's zoom at t = 0, ½ and 1, Wayfire's decoration and
//! shadow at the five scales focused and not, a window's opacity, a window wrot turns
//! (E16), annotate's line (E19), and the post-processing of a zoomed or lensed output
//! (E17, E18) with its time.

use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{Point, Rect, Scale120, Size};
use koke_render::EncodeDamage;
use koke_render::reference::{Image8, RefTexture, Tolerance};
use koke_time::{Clock as _, MonoTime};
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::utils::Transform;

use crate::app::clock::MonotonicClock;
use crate::app::gpu_tests::assert_matches;
use crate::app::overview::product_tests::{CUBE, faces as cube_faces};
use crate::app::policy::bridge::Effect;
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::fx::{EffectKind, InPlace, TransitionChoice, TransitionSpec, Trigger};
use crate::testkit::client::{ClientToplevel, DecorationMode, ShmContents, TestClient};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::recording::{RecordingFramebuffer, RecordingRenderer};
use crate::vk_smithay::frame_ops::{TextureFilters, replay};
use crate::vk_smithay::testing;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The clear color of the presenter.
const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);

/// What the CPU reference draws for the fixture's scene on its output for `target`, every
/// client texture white (the windows here are white).
pub(super) fn reference(gpu: &mut GpuFixture, target: MonoTime) -> Image8 {
    let frame = gpu.frame();
    let id = gpu.fixture().output_id();
    let mut scene = gpu.fixture().state_mut().scene_at(id, target);
    // The decorations are UI trees' (m6-plan U6: the emergency frame's too).
    crate::app::ui::paint::testing::attach_recorded(gpu.fixture().state_mut(), id, &mut scene);
    let mut recording = RecordingRenderer::new();
    let placed = output_elements(&mut recording, &scene, &frame, &mut OverlayCache::new())
        .expect("the elements");
    assert!(placed.unplaced.is_empty(), "{:?}", placed.unplaced);
    let size = frame.mode_size();
    let mut framebuffer = RecordingFramebuffer::new((size.w(), size.h()).into());
    let mut tracker = OutputDamageTracker::new(
        (size.w(), size.h()),
        frame.scale().as_f64(),
        Transform::Normal,
    );
    tracker
        .render_output(&mut recording, &mut framebuffer, 0, &placed.elements, CLEAR)
        .expect("the recording renderer does not fail");
    let recorded = recording.frames().last().expect("a recorded frame");
    let (w, h) = (size.w() as u32, size.h() as u32);
    let mut reference = testing::ref_frame(w, h, DrmFourcc::Xrgb8888);
    for op in replay(recorded, TextureFilters::default(), |_| RefTexture {
        image: testing::image(512, 512, DrmFourcc::Argb8888, |_, _| [255; 4]),
    }) {
        reference.record(op);
    }
    if let Some(warp) = scene
        .post
        .as_ref()
        .and_then(|post| post.warp)
        .and_then(|warp| warp.on(&frame))
    {
        reference.post_process(warp);
    }
    reference.finish(&EncodeDamage::Full, None)
}

/// Maps a white `width`x`height` window of `client`, decorated by kokeWM if `decorated`; its
/// id.
pub(super) fn map_white(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    (width, height): (i32, i32),
    decorated: bool,
) -> (ClientToplevel, WindowId) {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    if decorated {
        client
            .decorate(toplevel, Some(DecorationMode::Server))
            .expect("a decoration");
    }
    client.commit(toplevel).expect("the initial commit");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("mapped");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let id = gpu
        .fixture()
        .state()
        .windows()
        .focus()
        .expect("the new window");
    (toplevel, id)
}

/// The red channel of `image` at (`x`, `y`).
pub(super) fn red(image: &Image8, x: u32, y: u32) -> u8 {
    image.rgba(x, y)[0]
}

pub(super) fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// m4-plan E1: Wayfire's opening (zoom 400 ms circle) of a white 64x48 window at the origin:
/// nothing at t = 0; halfway the window at the circle's progress (sqrt(3)/2 ≈ 0.866) of
/// white, scaled to 1/3 + 2/3 of that about its middle; at its end the window as it is. The
/// built-in zoom and the default package's standing for it (E4's visual parity gate on the
/// GPU: m7-plan 7's tolerance, the built-in's).
#[test]
fn an_opening_window_zooms_in_on_the_gpu() {
    for declared in [false, true] {
        zooms_in_on_the_gpu(declared);
    }
}

fn zooms_in_on_the_gpu(declared: bool) {
    let name = if declared {
        "an_opening_window_zooms_in_on_the_gpu_declared"
    } else {
        "an_opening_window_zooms_in_on_the_gpu"
    };
    let mut gpu = GpuFixture::new(name);
    let mut client = gpu.fixture().connect().expect("a client");
    let (_, id) = map_white(&mut gpu, &mut client, (64, 48), false);
    assert!(gpu.present(), "the window as it is");
    gpu.read_output();
    let start = MonotonicClock.now();
    let spec = TransitionSpec {
        effect: EffectKind::Zoom,
        duration: Duration::from_millis(400),
        curve: Curve::wf_circle(),
        params: None,
    };
    let open = if declared {
        let package = super::declared::default_package::declarations();
        let state = gpu.fixture().state_mut();
        state.declared_effects_changed(&package);
        super::declared::default_package::choice(state, id, Trigger::Open, true, &spec)
    } else {
        TransitionChoice::Animate(spec)
    };
    assert_eq!(matches!(open, TransitionChoice::Declared(_)), declared);
    gpu.fixture().state_mut().fx_mut().show(id, &open, start);

    for (ms, what) in [
        (0, "t0"),
        (100, "t025"),
        (200, "t05"),
        (300, "t075"),
        (400, "t1"),
    ] {
        let target = after(start, ms);
        assert!(gpu.present_at(target), "{what}: a frame");
        let actual = gpu.read_output();
        let expected = reference(&mut gpu, target);
        assert_matches(
            &mut gpu,
            &format!("zoom-{what}{}", if declared { "-declared" } else { "" }),
            &expected,
            &actual,
            Tolerance::FILTERED,
        );
        match what {
            "t0" => assert_eq!(red(&actual, 32, 24), 0, "nothing at its start"),
            "t05" => {
                let center = red(&actual, 32, 24);
                assert!(
                    center.abs_diff(221) <= 2,
                    "the circle's 0.866 of white: {center}"
                );
                assert_eq!(red(&actual, 1, 24), 0, "scaled to 0.91 about its middle");
            }
            "t1" => {
                assert_eq!((red(&actual, 0, 0), red(&actual, 63, 47)), (255, 255));
                assert_eq!(red(&actual, 64, 24), 0);
            }
            _ => {}
        }
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m4-plan E6, E7: Wayfire's decoration and shadow around a white 64x48 window over a white
/// window behind, at the scales 1, 1.25, 1.5, 1.75 and 2, focused and not: the reference's
/// pixels, the translucent title bar over the window behind (#222222AA focused, #333333DD
/// not, over white), and the shadow below the frame that darkens the white behind.
#[test]
fn the_decoration_and_its_shadow_at_five_scales() {
    let mut gpu = GpuFixture::new("the_decoration_and_its_shadow_at_five_scales");
    let mut client = gpu.fixture().connect().expect("a client");
    let (_, behind) = map_white(&mut gpu, &mut client, (400, 300), false);
    let (_, decorated) = map_white(&mut gpu, &mut client, (64, 48), true);
    let frame = Rect::new(
        Point::new(20.0, 10.0),
        Size::new(70.0, 79.0).expect("a size"),
    )
    .expect("a frame");
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(decorated, frame)));
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");

    for wire in [120, 150, 180, 210, 240] {
        let scale = Scale120::from_wire(wire).expect("a scale");
        gpu.set_output(320, 240, scale);
        for focused in [true, false] {
            let focus = if focused { decorated } else { behind };
            gpu.fixture()
                .state_mut()
                .apply_effect(Effect::Wm(WmOp::Focus(Some(focus))));
            if !focused {
                // The focus raised the window behind: the decorated one goes in front again.
                gpu.fixture()
                    .state_mut()
                    .apply_effect(Effect::Wm(WmOp::Raise(decorated)));
            }
            let now = MonotonicClock.now();
            assert!(gpu.present_at(now), "scale {wire}: a frame");
            let actual = gpu.read_output();
            let expected = reference(&mut gpu, now);
            let what = format!(
                "decoration-{wire}-{}",
                if focused { "focused" } else { "not" }
            );
            assert_matches(&mut gpu, &what, &expected, &actual, Tolerance::FILTERED);
            let k = scale.as_f64();
            let px = |v: f64| (v * k).round() as u32;
            // On the title bar, a pixel below its top and right of its left end: above the
            // buttons (the minimize button may fit right at the left end at some scales).
            let bar_top = (38.0 * k).round() - (25.0 * k).round();
            let bar = red(&actual, px(23.0) + 2, bar_top as u32 + 1);
            let tint: f64 = if focused {
                f64::from(0x22) * f64::from(0xaa) / 255.0 + 255.0 * (1.0 - f64::from(0xaa) / 255.0)
            } else {
                f64::from(0x33) * f64::from(0xdd) / 255.0 + 255.0 * (1.0 - f64::from(0xdd) / 255.0)
            };
            assert!(
                (f64::from(bar) - tint).abs() <= 1.5,
                "{what}: the title bar over white is {tint}, not {bar}"
            );
            // Just below the frame's bottom: the shadow darkens the white behind.
            let below = red(&actual, px(55.0), px(10.0 + 79.0 + 3.0));
            assert!(below < 250, "{what}: the shadow below the frame: {below}");
            // Far right of the frame: past the shadow's reach.
            assert_eq!(red(&actual, px(90.0 + 66.0), px(40.0)), 255, "{what}");
        }
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m4-plan E14, E15: a window at an opacity of its own (alpha's) and a window the fast
/// switcher dims (0.7) show that much of their white over black; whole, the window is its
/// plain surface again.
#[test]
fn a_windows_opacity_on_the_gpu() {
    let mut gpu = GpuFixture::new("a_windows_opacity_on_the_gpu");
    let mut client = gpu.fixture().connect().expect("a client");
    let (_, id) = map_white(&mut gpu, &mut client, (64, 48), false);

    for (look, value) in [("half", 128u8), ("dimmed", 179), ("whole", 255)] {
        let fx = gpu.fixture().state_mut().fx_mut();
        match look {
            "half" => fx.set_opacity(id, 0.5),
            "dimmed" => {
                fx.set_opacity(id, 1.0);
                fx.set_in_place(Some(InPlace {
                    alphas: [(id, 0.7)].into(),
                    front: None,
                }));
            }
            _ => fx.set_in_place(None),
        }
        let now = MonotonicClock.now();
        assert!(gpu.present_at(now), "{look}: a frame");
        let actual = gpu.read_output();
        let expected = reference(&mut gpu, now);
        assert_matches(
            &mut gpu,
            &format!("opacity-{look}"),
            &expected,
            &actual,
            Tolerance::EDGED,
        );
        let center = red(&actual, 32, 24);
        assert!(center.abs_diff(value) <= 1, "{look}: {center}, not {value}");
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m4-plan E16: a decorated white 64x48 window wrot turned by 45° about its frame's middle,
/// at the scales 1 and 1.5: the reference's pixels (surface, decoration and shadow turned
/// together), the window's own middle still white, a pixel near its bottom-left corner left
/// by the turn; straight again, the window as it is, its plain surface.
#[test]
fn a_turned_window_on_the_gpu() {
    let mut gpu = GpuFixture::new("a_turned_window_on_the_gpu");
    let mut client = gpu.fixture().connect().expect("a client");
    let (_, id) = map_white(&mut gpu, &mut client, (64, 48), true);
    let frame = Rect::new(
        Point::new(100.0, 60.0),
        Size::new(70.0, 79.0).expect("a size"),
    )
    .expect("a frame");
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, frame)));
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");

    for wire in [120, 180] {
        let scale = Scale120::from_wire(wire).expect("a scale");
        gpu.set_output(320, 240, scale);
        let k = scale.as_f64();
        let px = |v: f64| (v * k).round() as u32;
        for (look, radians) in [("turned", std::f64::consts::FRAC_PI_4), ("straight", 0.0)] {
            gpu.fixture().state_mut().fx_mut().set_rotation(id, radians);
            let now = MonotonicClock.now();
            assert!(gpu.present_at(now), "{look} at {wire}: a frame");
            let actual = gpu.read_output();
            let expected = reference(&mut gpu, now);
            let what = format!("wrot-{look}-{wire}");
            assert_matches(&mut gpu, &what, &expected, &actual, Tolerance::FILTERED);
            assert_eq!(
                red(&actual, px(135.0), px(105.0)),
                255,
                "{what}: its middle"
            );
            let corner = red(&actual, px(104.0), px(135.0));
            if radians == 0.0 {
                assert_eq!(corner, 255, "{what}: its corner");
            } else {
                assert!(corner < 64, "{what}: the turn left its corner: {corner}");
            }
        }
        let output = gpu.fixture().output_id();
        let scene = gpu.fixture().state_mut().scene_for(output);
        assert!(scene.windows[0].visual.is_none(), "straight: as it is");
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m4-plan E19: annotate's line (3 logical pixels of red) drawn with Alt+Super and the left
/// button over a white window, at the scales 1 and 1.5: the reference's pixels, red on the
/// line, white beside it.
#[test]
fn an_annotation_on_the_gpu() {
    use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTALT, KEY_LEFTMETA};

    let mut gpu = GpuFixture::new("an_annotation_on_the_gpu");
    let mut client = gpu.fixture().connect().expect("a client");
    let (_, id) = map_white(&mut gpu, &mut client, (300, 200), false);
    let at = gpu
        .fixture()
        .state()
        .windows()
        .rect(id)
        .expect("placed")
        .origin();
    let (x, y) = (at.x(), at.y());
    let fixture = gpu.fixture();
    fixture.pointer_at(x + 20.0, y + 40.0);
    fixture.key(KEY_LEFTALT, true);
    fixture.key(KEY_LEFTMETA, true);
    fixture.button(BTN_LEFT, true);
    fixture.pointer_at(x + 120.0, y + 40.0);
    fixture.pointer_at(x + 150.0, y + 90.5);
    fixture.button(BTN_LEFT, false);
    fixture.key(KEY_LEFTMETA, false);
    fixture.key(KEY_LEFTALT, false);
    // No cursor in the frames: the reference does not draw one.
    fixture.inject(crate::input::InputEvent::PointerLeft);

    for wire in [120, 180] {
        let scale = Scale120::from_wire(wire).expect("a scale");
        gpu.set_output(320, 240, scale);
        let k = scale.as_f64();
        let px = |v: f64| (v * k).round() as u32;
        let now = MonotonicClock.now();
        assert!(gpu.present_at(now), "{wire}: a frame");
        let actual = gpu.read_output();
        let expected = reference(&mut gpu, now);
        let what = format!("annotate-{wire}");
        assert_matches(&mut gpu, &what, &expected, &actual, Tolerance::EDGED);
        let on = actual.rgba(px(x + 70.0), px(y + 40.0));
        assert_eq!(&on[..3], &[255, 0, 0], "{what}: on the line");
        let beside = actual.rgba(px(x + 70.0), px(y + 46.0));
        assert_eq!(&beside[..3], &[255, 255, 255], "{what}: beside it");
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m4-plan E17, E18: a white 64x48 window over black, its output zoomed 2× (nearest) about
/// the window's middle and then under Wayfire's lens (radius 450, zoom 7) there: the
/// reference's pixels (the scene sampled through the warp), the window magnified past where
/// it ends (white at x 70 zoomed, at 130 through the lens; black past them), and the frames
/// timed as post-processed; as it is again, the window ends at 64.
#[test]
fn a_zoomed_and_a_lensed_output_on_the_gpu() {
    use crate::app::trial::{TrialPlace, Trials};
    use crate::fx::OutputLevel;
    use crate::input::InputEvent;

    let mut gpu = GpuFixture::new("a_zoomed_and_a_lensed_output_on_the_gpu");
    gpu.set_output(320, 240, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let (_, id) = map_white(&mut gpu, &mut client, (64, 48), false);
    let at = gpu.fixture().state().windows().rect(id).expect("placed");
    assert_eq!((at.left(), at.top()), (0.0, 0.0), "at the output's corner");
    gpu.fixture()
        .state_mut()
        .start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: true,
            build: None,
        }));
    let output = gpu.fixture().output_id();

    for (look, level, to, inside, outside) in [
        ("zoom", OutputLevel::Zoom, 2.0, 70, 100),
        ("lens", OutputLevel::Lens, 1.0, 130, 160),
        ("plain", OutputLevel::Lens, 0.0, 60, 66),
    ] {
        let now = MonotonicClock.now();
        let fx = gpu.fixture().state_mut().fx_mut();
        fx.set_level(output, OutputLevel::Zoom, 1.0, None, now);
        fx.set_level(output, level, to, None, now);
        // The warp centers on the pointer, kept once it leaves (no cursor in the frames:
        // the reference draws none).
        gpu.fixture().pointer_at(32.0, 24.0);
        let _ = gpu.fixture().state_mut().scene_at(output, now);
        gpu.fixture().inject(InputEvent::PointerLeft);
        assert!(gpu.present_at(now), "{look}: a frame");
        let actual = gpu.read_output();
        let expected = reference(&mut gpu, now);
        assert_matches(
            &mut gpu,
            &format!("post-{look}"),
            &expected,
            &actual,
            Tolerance::FILTERED,
        );
        assert_eq!(red(&actual, inside, 24), 255, "{look}: white at {inside}");
        assert_eq!(red(&actual, outside, 24), 0, "{look}: black at {outside}");
        let times = gpu.present_measured_passes_at(now);
        assert_eq!(times.post.is_some(), look != "plain", "{look}: {times:?}");
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m4-plan 6.3 (ADR-027 decision 12): the GPU time of the post-processing (Post) of a
/// 3840x2160 output at 1.5 drawn in full, zoomed 2× (budget 0.8 ms) and under Wayfire's
/// lens (budget 1.0 ms), against its plain encode: the median of 12 frames after 4, the
/// validation on. The Post time is the warped encode, the encode included (J-1182): what
/// the warp adds is its difference from the plain encode, which the budgets are held to
/// here (the fixture's target is linear memory, slower to write than a scanout's tiles).
/// Printed for the record; a tenfold overrun fails.
#[test]
fn the_post_processing_time_against_its_budgets() {
    use crate::app::trial::{TrialPlace, Trials};
    use crate::fx::OutputLevel;

    let mut gpu = GpuFixture::new("the_post_processing_time_against_its_budgets");
    gpu.set_output(3840, 2160, Scale120::from_wire(180).expect("a scale"));
    let mut client = gpu.fixture().connect().expect("a client");
    let _ = map_white(&mut gpu, &mut client, (1600, 1000), false);
    gpu.fixture()
        .state_mut()
        .start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: true,
            build: None,
        }));
    let output = gpu.fixture().output_id();
    let median = |gpu: &mut GpuFixture, pick: fn(&koke_render::PassTimes) -> Duration| {
        let mut times: Vec<Duration> = (0..16)
            .map(|_| pick(&gpu.present_measured_passes_at(MonotonicClock.now())))
            .skip(4)
            .collect();
        times.sort();
        times[times.len() / 2]
    };
    let plain = median(&mut gpu, |t| t.encode);
    let now = MonotonicClock.now();
    gpu.fixture()
        .state_mut()
        .fx_mut()
        .set_level(output, OutputLevel::Zoom, 2.0, None, now);
    let zoom = median(&mut gpu, |t| t.post.unwrap_or_default());
    let fx = gpu.fixture().state_mut().fx_mut();
    fx.set_level(output, OutputLevel::Zoom, 1.0, None, now);
    fx.set_level(output, OutputLevel::Lens, 1.0, None, now);
    let lens = median(&mut gpu, |t| t.post.unwrap_or_default());

    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let report = format!(
        "E17/E18 post-processing, 3840x2160 at 1.5, median of 12 frames (validation on):\n\
         the plain encode: {:.3} ms\n\
         zoomed 2x, nearest (Post): {:.3} ms, +{:.3} ms (budget 0.8)\n\
         Wayfire's lens, linear (Post): {:.3} ms, +{:.3} ms (budget 1.0)\n",
        ms(plain),
        ms(zoom),
        ms(zoom) - ms(plain),
        ms(lens),
        ms(lens) - ms(plain),
    );
    let path = gpu.env().artifact_dir().join("result.txt");
    std::fs::write(&path, &report).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    println!("{report}");
    assert!(
        ms(zoom) - ms(plain) < 8.0 && ms(lens) - ms(plain) < 10.0,
        "{report}"
    );

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// J-2930 (CP-M5b-0's D-2 on the cube, L3): a PQ window with an untagged subsurface on the
/// cube's shown face takes its raw layer (the runtime attaches it for the face) and is drawn
/// from it, adapted once: the face shows the window, lit.
#[test]
fn a_curved_window_of_two_surfaces_on_the_cube_is_drawn_from_its_layer() {
    use crate::testkit::client::ParamsRequest;
    use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
        Primaries, TransferFunction,
    };

    let mut gpu =
        GpuFixture::new("a_curved_window_of_two_surfaces_on_the_cube_is_drawn_from_its_layer");
    let mut client = gpu.fixture().connect().expect("a client");
    let manager = client.bind_color_manager(2).expect("a manager");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let (toplevel, a) = map_white(&mut gpu, &mut client, (64, 48), false);
    let color = client
        .get_color_surface(manager, toplevel)
        .expect("a color object");
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    ] {
        client.params(creator, request).expect("a request");
    }
    let description = client.create_from_params(creator).expect("a description");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    client
        .set_surface_description(color, description, 0)
        .expect("a set");
    let subsurface = client
        .create_subsurface(toplevel, (8, 8))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("a buffer");
    client.commit(toplevel).expect("the parent's commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let size = gpu
        .fixture()
        .state()
        .windows()
        .rect(a)
        .expect("placed")
        .size();
    let at = Rect::new(Point::new(150.0, 90.0), size).expect("a frame");
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(a, at)));
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");

    gpu.set_output(320, 240, Scale120::ONE);
    cube_groups(&mut gpu, &[(a, 1)]);
    turn_cube(&mut gpu, (160.0, 120.0), 30f64.to_radians() / 0.02);
    assert!(
        gpu.fixture().state().overview_shown().is_some(),
        "the cube shows"
    );
    assert_eq!(
        gpu.fixture().state().overview_shown().map(|(mode, _)| mode),
        Some(CUBE)
    );
    let target = after(MonotonicClock.now(), 400);
    let scene = gpu.present_prepared_at(target);
    let faces = cube_faces(gpu.fixture().state(), &scene);
    let face = faces
        .iter()
        .find(|f| f.windows == [a])
        .expect("the face shown");
    assert_eq!(face.layered, [true], "the face's window takes its layer");
    assert_eq!(gpu.window_layers(), 1, "one layer, the window's");
    let actual = gpu.read_output();
    let middle = face
        .map
        .map(koke_geom::Point::new(182.0, 114.0))
        .expect("maps");
    let lit = red(&actual, middle.x() as u32, middle.y() as u32);
    assert!(lit > 128, "the window shows, lit at 30°: {lit}");

    gpu.fixture().state_mut().effects_device_lost();
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// J-3062's open item (J-2972 for the cube's panels, L3): an NV12 background panel (a video
/// wallpaper, its buffer filled by the device) on the cube's shown face takes its raw layer
/// (the runtime attaches it while the cube shows) and is drawn from it, decoded: the face
/// shows the panel's gray where the panel rests, lit, where a plane of the surface would
/// draw nothing.
#[test]
fn a_ycbcr_panel_on_the_cube_is_drawn_from_its_layer() {
    use koke_color::ycbcr::CodeDepth;
    use smithay::backend::allocator::{Fourcc, Modifier};
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

    use crate::elements::scene::SceneLayer;
    use crate::testkit::client::{DmabufCreate, DmabufSpec, DmabufSpecPlane, LayerSpec};
    use crate::vk_smithay::testing::export_ycbcr;

    let mut gpu = GpuFixture::with_checked_client_formats(
        "a_ycbcr_panel_on_the_cube_is_drawn_from_its_layer",
    );
    gpu.set_output(320, 240, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let panel = client
        .create_layer_surface(&LayerSpec::centered(
            Layer::Background,
            (64, 48),
            KeyboardInteractivity::None,
        ))
        .expect("a layer surface");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    client.ack_layer_and_attach(panel).expect("a drawn panel");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let picture = koke_render::reference::YcbcrPicture::from_fn(
        (64, 48),
        CodeDepth::Bits8,
        |_, _| 200,
        |_, _| [128, 128],
    )
    .expect("a picture");
    let export = export_ycbcr(
        gpu.renderer().borrow().gpu(),
        Fourcc::Nv12,
        Modifier::Linear,
        &picture,
    );
    let planes = export.planes();
    let spec = DmabufSpec {
        width: 64,
        height: 48,
        fourcc: Fourcc::Nv12 as u32,
        modifier: u64::from(Modifier::Linear),
        planes: planes
            .iter()
            .map(|p| DmabufSpecPlane {
                fd: p.fd.try_clone_to_owned().expect("dup a plane fd"),
                offset: p.offset,
                stride: p.stride,
            })
            .collect(),
    };
    drop(planes);
    let buffer = client
        .create_dmabuf_with(spec, DmabufCreate::Immediate)
        .expect("a client dmabuf");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    client
        .attach_layer_buffer(panel, buffer)
        .expect("the video's frame");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    // The device's fill ends; the commit waits for its implicit write fence.
    gpu.settle();
    gpu.fixture()
        .pump_until(&mut [&mut client], |f, _| {
            f.census().count(crate::app::census_keys::FENCE_WAITS) == 0
        })
        .expect("the commit applies once the device's fill signals");

    cube_groups(&mut gpu, &[]);
    turn_cube(&mut gpu, (160.0, 120.0), 30f64.to_radians() / 0.02);
    assert!(
        gpu.fixture().state().overview_shown().is_some(),
        "the cube shows"
    );
    let target = after(MonotonicClock.now(), 400);
    let scene = gpu.present_prepared_at(target);
    let shown = scene
        .layers
        .iter()
        .find(|shown| shown.layer == SceneLayer::Background)
        .expect("the panel");
    assert!(shown.raw_layer.is_some(), "the panel takes its layer");
    assert_eq!(gpu.window_layers(), 1, "one layer, the panel's");
    let actual = gpu.read_output();
    assert_eq!(
        gpu.fixture().state().overview_shown().map(|(mode, _)| mode),
        Some(CUBE)
    );
    let faces = cube_faces(gpu.fixture().state(), &scene);
    // Group 1's face, the nearer of the two (no window on either).
    let face = faces.first().expect("the face shown");
    let middle = face
        .map
        .map(koke_geom::Point::new(160.0, 120.0))
        .expect("maps");
    let lit = red(&actual, middle.x() as u32, middle.y() as u32);
    assert!(lit > 100, "the panel shows, lit at 30°: {lit}");

    gpu.fixture().state_mut().effects_device_lost();
    drop(client);
    drop(export);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m4-plan 6.3 (ADR-027 decision 12): the GPU time of the scene pass, from its timestamps, of
/// a 3840x2160 output at 1.5 drawn in full: 10 white 600x400 windows, as they are against
/// with kokeWM's decoration and shadow (budget 0.3 ms), and a 1600x1000 window halfway
/// through its opening (a plane at 0.91 and 0.87 opacity, budget 0.3 ms) and turned by 45°
/// (wrot's plane: E16, the opening's budget, J-1168) and under 500 pieces of annotate's line
/// (E19, budget 0.2 ms) against as it is.
/// The median of 12 frames after 4, the validation on, the user's desktop on the same GPU:
/// printed for the record; a tenfold overrun fails.
#[test]
fn the_effects_scene_time_against_their_budgets() {
    let mut gpu = GpuFixture::new("the_effects_scene_time_against_their_budgets");
    gpu.set_output(3840, 2160, Scale120::from_wire(180).expect("a scale"));
    let mut client = gpu.fixture().connect().expect("a client");
    let measure = |gpu: &mut GpuFixture| {
        let mut times: Vec<Duration> = (0..16)
            .map(|_| gpu.present_measured_at(MonotonicClock.now()))
            .skip(4)
            .collect();
        times.sort();
        times[times.len() / 2]
    };
    let place = |gpu: &mut GpuFixture, ids: &[WindowId]| {
        for (i, &id) in ids.iter().enumerate() {
            let (col, row) = ((i % 5) as f64, (i / 5) as f64);
            let at = Rect::new(
                Point::new(40.0 + col * 500.0, 80.0 + row * 650.0),
                gpu.fixture()
                    .state()
                    .windows()
                    .rect(id)
                    .expect("placed")
                    .size(),
            )
            .expect("a frame");
            gpu.fixture()
                .state_mut()
                .apply_effect(Effect::Wm(WmOp::Place(id, at)));
        }
    };

    let plain: Vec<WindowId> = (0..10)
        .map(|_| map_white(&mut gpu, &mut client, (450, 300), false).1)
        .collect();
    place(&mut gpu, &plain);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let without = measure(&mut gpu);
    let mut decorated_client = gpu.fixture().connect().expect("a client");
    let decorated: Vec<WindowId> = (0..10)
        .map(|_| map_white(&mut gpu, &mut decorated_client, (450, 300), true).1)
        .collect();
    for &id in &plain {
        gpu.fixture()
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::SetMinimized(id, true)));
    }
    place(&mut gpu, &decorated);
    gpu.fixture()
        .roundtrip(&mut decorated_client)
        .expect("a roundtrip");
    let with = measure(&mut gpu);
    for &id in &decorated {
        gpu.fixture()
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::SetMinimized(id, true)));
    }

    let mut big = gpu.fixture().connect().expect("a client");
    let (_, window) = map_white(&mut gpu, &mut big, (1600, 1000), false);
    let as_it_is = measure(&mut gpu);
    let start = MonotonicClock.now();
    let open = TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Zoom,
        duration: Duration::from_millis(400),
        curve: Curve::wf_circle(),
        params: None,
    });
    gpu.fixture()
        .state_mut()
        .fx_mut()
        .show(window, &open, start);
    let mut times: Vec<Duration> = (0..16)
        .map(|_| gpu.present_measured_at(after(start, 200)))
        .skip(4)
        .collect();
    times.sort();
    let opening = times[times.len() / 2];
    gpu.fixture()
        .state_mut()
        .fx_mut()
        .set_rotation(window, std::f64::consts::FRAC_PI_4);
    let mut times: Vec<Duration> = (0..16)
        .map(|_| gpu.present_measured_at(after(start, 1000)))
        .skip(4)
        .collect();
    times.sort();
    let turned = times[times.len() / 2];
    gpu.fixture().state_mut().fx_mut().set_rotation(window, 0.0);
    {
        use crate::input::InputEvent;
        use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTALT, KEY_LEFTMETA};
        let fixture = gpu.fixture();
        let output = fixture.output_id();
        // The fixture's own record of its output is the size it started with: the motions
        // name the 4K output's logical points themselves.
        let mut time_us = 1_000_000_000;
        let mut move_to = |fixture: &mut crate::testkit::fixture::Fixture, x: f64, y: f64| {
            time_us += 1000;
            fixture.inject(InputEvent::PointerMotionAbsolute {
                output,
                at: Point::new(x, y),
                time_us,
            });
        };
        move_to(fixture, 100.0, 100.0);
        fixture.key(KEY_LEFTALT, true);
        fixture.key(KEY_LEFTMETA, true);
        fixture.button(BTN_LEFT, true);
        for i in 1..=500 {
            let i = f64::from(i);
            move_to(
                fixture,
                100.0 + 4.0 * i,
                100.0 + 60.0 * (i / 7.0).sin().abs(),
            );
        }
        fixture.button(BTN_LEFT, false);
        fixture.key(KEY_LEFTMETA, false);
        fixture.key(KEY_LEFTALT, false);
        fixture.inject(InputEvent::PointerLeft);
    }
    let annotated = measure(&mut gpu);

    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let report = format!(
        "E1/E6/E7 scene pass, 3840x2160 at 1.5, median of 12 frames (validation on):\n\
         10 windows of 450x300 as they are: {:.3} ms\n\
         the same with the decoration and the shadow: {:.3} ms, +{:.3} ms (budget 0.3)\n\
         a 1600x1000 window as it is: {:.3} ms\n\
         the same halfway through its opening: {:.3} ms, +{:.3} ms (budget 0.3)\n\
         the same turned 45 degrees by wrot (E16): {:.3} ms, +{:.3} ms (budget 0.3)\n\
         the same as it is under 500 pieces of annotate's line (E19): {:.3} ms, +{:.3} ms \
         (budget 0.2)\n",
        ms(without),
        ms(with),
        ms(with) - ms(without),
        ms(as_it_is),
        ms(opening),
        ms(opening) - ms(as_it_is),
        ms(turned),
        ms(turned) - ms(as_it_is),
        ms(annotated),
        ms(annotated) - ms(as_it_is),
    );
    let path = gpu.env().artifact_dir().join("result.txt");
    std::fs::write(&path, &report).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    println!("{report}");
    assert!(ms(with) - ms(without) < 3.0, "{report}");
    assert!(ms(opening) - ms(as_it_is) < 3.0, "{report}");
    assert!(ms(turned) - ms(as_it_is) < 3.0, "{report}");
    assert!(ms(annotated) - ms(as_it_is) < 2.0, "{report}");

    drop((client, decorated_client, big));
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// The fixture's output with groups 1–4 on the grid's first row, showing group 1; `windows`
/// (each with its group) in them; the heavy effects' trials bypassed; on the product path
/// (the default package's declared cube: `overview::product_tests::product`).
fn cube_groups(gpu: &mut GpuFixture, windows: &[(WindowId, u32)]) {
    use koke_policy::contract::{
        Command, GridCell, GroupDecl, GroupId as PolicyGroupId, PolicyOutputId,
    };

    use crate::app::policy::bridge::policy_window;
    use crate::app::trial::{TrialPlace, Trials};

    let output = gpu.fixture().output_id();
    let mut commands = vec![Command::DeclareGroups(
        (1..=4)
            .map(|n| GroupDecl {
                id: PolicyGroupId(n),
                name: format!("{n}"),
                output: None,
                cell: Some(GridCell {
                    column: n - 1,
                    row: 0,
                }),
            })
            .collect(),
    )];
    commands.extend(windows.iter().map(|&(id, group)| Command::SetGroup {
        id: policy_window(id),
        group: Some(PolicyGroupId(group)),
    }));
    commands.push(Command::ActivateGroup {
        output: PolicyOutputId(output.0),
        group: PolicyGroupId(1),
        transition: None,
    });
    let state = gpu.fixture().state_mut();
    state.apply_commands(commands, 2);
    state.start_effects(Trials::open(TrialPlace {
        state: None,
        bypass: true,
        build: None,
    }));
    // The product path (O4's stage 3): the default package's declared cube opens.
    crate::app::overview::product_tests::product(gpu.fixture());
}

/// Opens the cube with Alt, Ctrl and the left button at the output's logical point `at` and
/// drags it `dx` logical pixels across (the button stays down); the cursor is hidden then, as a
/// finger's is (the reference draws none, and a pointer that left would close the cube).
fn turn_cube(gpu: &mut GpuFixture, at: (f64, f64), dx: f64) {
    use crate::input::InputEvent;
    use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTALT, KEY_LEFTCTRL};

    let fixture = gpu.fixture();
    let output = fixture.output_id();
    // The fixture's own record of its output is the size it started with: the motions name
    // the output's logical points themselves.
    let mut time_us = 2_000_000_000;
    let mut move_to = |fixture: &mut crate::testkit::fixture::Fixture, x: f64, y: f64| {
        time_us += 1000;
        fixture.inject(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(x, y),
            time_us,
        });
    };
    move_to(fixture, at.0, at.1);
    fixture.key(KEY_LEFTALT, true);
    fixture.key(KEY_LEFTCTRL, true);
    fixture.button(BTN_LEFT, true);
    move_to(fixture, at.0 + dx, at.1);
    fixture.state_mut().touch_cursor(true);
}

/// m4-plan E12's L3 (6.2: the cube at 30°): plain white 64x48 windows in groups 1 and 2,
/// the cube open and turned 30° to the right (26.18 logical pixels at
/// Wayfire's 0.02), at the scales 1 and 1.5: the reference's pixels (each face in
/// perspective, cut off at its edges, darkened by its light, over Wayfire's #1A1A1A); the
/// window of the face shown darkened but lit, the face of group 4 coming in from the left
/// black (no window there), the background in the corner.
#[test]
fn the_cube_turned_30_degrees_on_the_gpu() {
    let mut gpu = GpuFixture::new("the_cube_turned_30_degrees_on_the_gpu");
    let mut client = gpu.fixture().connect().expect("a client");
    // The CPU reference replays client textures only. Cube parity tests cover server frames.
    let (_, a) = map_white(&mut gpu, &mut client, (64, 48), false);
    let (_, b) = map_white(&mut gpu, &mut client, (64, 48), false);
    for (id, x, y) in [(a, 150.0, 90.0), (b, 60.0, 40.0)] {
        let size = gpu
            .fixture()
            .state()
            .windows()
            .rect(id)
            .expect("placed")
            .size();
        let at = Rect::new(Point::new(x, y), size).expect("a frame");
        gpu.fixture()
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, at)));
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");

    for wire in [120, 180] {
        let scale = Scale120::from_wire(wire).expect("a scale");
        gpu.set_output(320, 240, scale);
        cube_groups(&mut gpu, &[(a, 1), (b, 2)]);
        turn_cube(&mut gpu, (160.0, 120.0), 30f64.to_radians() / 0.02);
        let output = gpu.fixture().output_id();
        assert_eq!(
            gpu.fixture().state().overview_shown(),
            Some((CUBE, output)),
            "{wire}: the default package's cube shows"
        );
        let target = after(MonotonicClock.now(), 400);
        assert!(gpu.present_at(target), "{wire}: a frame");
        let actual = gpu.read_output();
        let expected = reference(&mut gpu, target);
        let what = format!("cube-30-{wire}");
        assert_matches(&mut gpu, &what, &expected, &actual, Tolerance::FILTERED);
        // For the record (the golden is the reference's).
        let path = gpu.env().artifact_dir().join(format!("{what}.ppm"));
        koke_render::reference::write_ppm(&path, &actual)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));

        let scene = gpu.fixture().state_mut().scene_at(output, target);
        let faces = cube_faces(gpu.fixture().state(), &scene);
        let windows: Vec<&[WindowId]> = faces.iter().map(|f| f.windows.as_slice()).collect();
        assert_eq!(
            windows,
            [&[a][..], &[][..]],
            "{what}: the face shown, and group 4's from the left"
        );
        let shown = &faces[0];
        let k = scale.as_f64();
        let middle = shown
            .map
            .map(koke_geom::Point::new(182.0 * k, 125.0 * k))
            .expect("maps");
        let lit = red(&actual, middle.x() as u32, middle.y() as u32);
        assert!(
            lit > 128 && lit < 255,
            "{what}: the window, lit at 30°: {lit}"
        );
        let left = faces[1]
            .map
            .map(koke_geom::Point::new(300.0 * k, 120.0 * k))
            .expect("maps");
        assert_eq!(
            red(&actual, left.x() as u32, left.y() as u32),
            0,
            "{what}: group 4's face is black"
        );
        assert_eq!(red(&actual, 1, 1), 26, "{what}: the background");

        gpu.fixture().state_mut().effects_device_lost();
        assert!(gpu.fixture().state().overview_shown().is_none());
        gpu.fixture()
            .button(crate::testkit::input_codes::BTN_LEFT, false);
        gpu.fixture()
            .inject(crate::input::InputEvent::KeyboardReset { held: Vec::new() });
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m4-plan 6.3 (ADR-027 decision 12): the GPU time of the scene pass, from its timestamps, of
/// a 3840x2160 output at 1.5 drawn in full with the cube (budget 3.0 ms, its faces drawn
/// straight in perspective: J-1187): four groups of five decorated white 600x400 windows,
/// turned 45° (two faces at once) and square on, against the desktop as it is. The median of
/// 12 frames after 4, the validation on: printed for the record; a tenfold overrun fails.
#[test]
fn the_cubes_scene_time_against_its_budget() {
    let mut gpu = GpuFixture::new("the_cubes_scene_time_against_its_budget");
    gpu.set_output(3840, 2160, Scale120::from_wire(180).expect("a scale"));
    let mut client = gpu.fixture().connect().expect("a client");
    let mut grouped = Vec::new();
    for group in 1..=4 {
        for i in 0..5 {
            let (_, id) = map_white(&mut gpu, &mut client, (600, 400), true);
            let at = Rect::new(
                Point::new(60.0 + f64::from(i) * 380.0, 80.0 + f64::from(i) * 180.0),
                gpu.fixture()
                    .state()
                    .windows()
                    .rect(id)
                    .expect("placed")
                    .size(),
            )
            .expect("a frame");
            gpu.fixture()
                .state_mut()
                .apply_effect(Effect::Wm(WmOp::Place(id, at)));
            grouped.push((id, group));
        }
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    cube_groups(&mut gpu, &grouped);
    let measure = |gpu: &mut GpuFixture, target: MonoTime| {
        let mut times: Vec<Duration> = (0..16)
            .map(|_| gpu.present_measured_at(target))
            .skip(4)
            .collect();
        times.sort();
        times[times.len() / 2]
    };
    let desktop = measure(&mut gpu, MonotonicClock.now());
    turn_cube(&mut gpu, (1280.0, 720.0), 45f64.to_radians() / 0.02);
    let target = after(MonotonicClock.now(), 400);
    let output = gpu.fixture().output_id();
    let faces = |gpu: &mut GpuFixture| {
        let scene = gpu.fixture().state_mut().scene_at(output, target);
        let faces = cube_faces(gpu.fixture().state(), &scene);
        (!faces.is_empty()).then_some(faces.len())
    };
    assert_eq!(faces(&mut gpu), Some(2), "turned 45 degrees: two faces");
    let turned = measure(&mut gpu, target);
    gpu.fixture()
        .inject(crate::input::InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(1280.0, 720.0),
            time_us: 3_000_000_000,
        });
    assert_eq!(faces(&mut gpu), Some(1), "square on: one face");
    let square = measure(&mut gpu, target);

    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let report = format!(
        "E12 scene pass, 3840x2160 at 1.5, median of 12 frames (validation on):\n\
         the desktop as it is (group 1's 5 windows): {:.3} ms\n\
         the cube turned 45 degrees (two faces of 5 windows): {:.3} ms (budget 3.0)\n\
         the cube square on (one face): {:.3} ms (budget 3.0)\n",
        ms(desktop),
        ms(turned),
        ms(square),
    );
    let path = gpu.env().artifact_dir().join("result.txt");
    std::fs::write(&path, &report).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    println!("{report}");
    assert!(ms(turned) < 30.0 && ms(square) < 30.0, "{report}");

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}
