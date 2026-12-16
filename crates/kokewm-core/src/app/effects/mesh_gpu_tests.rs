// SPDX-License-Identifier: GPL-3.0-or-later
//! L3: the windows fx bends on a mesh, on the GPU (m4-plan E3, E5; feature `gpu-tests`, run
//! through `scripts/check-gpu.sh`): Wayfire's squeezimize at t = ¼, ½ and ¾, a dragged
//! window's wobble from its drag to its rest, and a window of two surfaces bent as its raw
//! layer, each against the CPU reference of the same scene (`gpu_tests::reference`) and at a
//! few pixels with what the effect means; and their GPU time against the budgets of m4-plan
//! 6.3.

use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{GlobalLogical, Point, Rect, Scale120, Size};
use koke_render::reference::Tolerance;
use koke_time::{Clock as _, MonoTime};

use super::gpu_tests::{after, map_white, red, reference};
use crate::app::clock::MonotonicClock;
use crate::app::gpu_tests::assert_matches;
use crate::app::policy::bridge::Effect;
use crate::fx::{EffectKind, EffectParams, TransitionChoice, TransitionSpec};
use crate::testkit::client::ShmContents;
use crate::testkit::gpu_fixture::GpuFixture;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rectangle")
}

/// Places window `id` at `at`.
fn place(gpu: &mut GpuFixture, id: WindowId, at: Rect<f64, GlobalLogical>) {
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, at)));
}

/// Wayfire's minimize: squeezimize over `ms` along the sigmoid into `target`.
fn squeezimize(ms: u64, target: Rect<f64, GlobalLogical>) -> TransitionChoice {
    TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Squeezimize,
        duration: Duration::from_millis(ms),
        curve: Curve::wf_sigmoid(),
        params: Some(EffectParams::Squeezimize {
            target: Some(target),
        }),
    })
}

/// How far ahead of now a fling starts: what the fixture does before the grab (the place)
/// steps the simulation to now at most, so the grab, the drag and the release take effect at
/// their own times.
const FLING_LEAD: Duration = Duration::from_millis(200);

/// When a fling starts: the first point of the wobbly grid (k/240 s from the clock's origin,
/// ADR-006 decision 7) [`FLING_LEAD`] or more from now. The mesh steps on that grid, so a
/// fling's grab, drag and release fall on the same points of it on every run, and so do the
/// bends its frames sample: a start a different fraction of a step off the grid each run bent
/// the window differently each run, and an edge pixel that the GPU and the CPU reference
/// cover differently came and went with it (J-3647, J-3297).
fn fling_start() -> MonoTime {
    const SECOND: u128 = 1_000_000_000;
    const GRID: u128 = 240;
    let earliest = (MonotonicClock.now().since_origin() + FLING_LEAD).as_nanos();
    let point = (earliest * GRID).div_ceil(SECOND);
    let at = u64::try_from((point * SECOND).div_ceil(GRID)).expect("a time of this era");
    MonoTime::from_since_origin(Duration::from_nanos(at))
}

/// Grabs window `id` resting at `from` at `start`, drags it to `to` in 20 ms and lets it go:
/// the window manager has it at `to`.
fn fling(
    gpu: &mut GpuFixture,
    id: WindowId,
    from: Rect<f64, GlobalLogical>,
    to: Rect<f64, GlobalLogical>,
    start: MonoTime,
) {
    place(gpu, id, to);
    let fx = gpu.fixture().state_mut().fx_mut();
    let grip = Point::new(from.left() + 5.0, from.top() + 5.0);
    fx.grab(
        id,
        &crate::fx::SimulationChoice::BuiltIn(koke_anim::WobblyParams::WAYFIRE),
        from,
        Scale120::ONE,
        grip,
        start,
    );
    fx.drag_to(id, to, Scale120::ONE, after(start, 20));
    fx.release(id, after(start, 21));
}

/// m4-plan E3: Wayfire's minimize (squeezimize 500 ms sigmoid) of a white 64x48 window at the
/// origin into the middle of the 160x120 output's bottom edge: the reference's pixels at
/// t = ¼, ½ and ¾ (the sigmoid's progress); at ¼ and ½ the top row is still whole while the
/// rows below narrow towards the target, at ¾ the top row has narrowed and moved down too.
#[test]
fn a_minimizing_window_squeezes_on_the_gpu() {
    let mut gpu = GpuFixture::new("a_minimizing_window_squeezes_on_the_gpu");
    let mut client = gpu.fixture().connect().expect("a client");
    let (_, id) = map_white(&mut gpu, &mut client, (64, 48), false);
    assert!(gpu.present(), "the window as it is");
    gpu.read_output();
    let start = MonotonicClock.now();
    // fx is driven past the gate here: the squeeze is drawn only while the gate lets
    // squeezimize run (CX5-3), so its trial is bypassed.
    gpu.fixture().state_mut().bypass_trial_markers();
    let bottom_middle = rect(80.0, 120.0, 0.0, 0.0);
    gpu.fixture()
        .state_mut()
        .fx_mut()
        .hide(id, &squeezimize(500, bottom_middle), start);

    for (ms, what) in [(125, "t025"), (250, "t05"), (375, "t075")] {
        let target = after(start, ms);
        assert!(gpu.present_at(target), "{what}: a frame");
        let actual = gpu.read_output();
        let expected = reference(&mut gpu, target);
        assert_matches(
            &mut gpu,
            &format!("squeezimize-{what}"),
            &expected,
            &actual,
            Tolerance::EDGED,
        );
        // The target is a point: the rows narrow to nothing as they go into it, the lower
        // ones first.
        match what {
            "t025" => assert_eq!(red(&actual, 2, 1), 255, "the top row still whole"),
            "t05" => {
                assert_eq!(red(&actual, 32, 1), 255, "the top row still whole");
                assert_eq!(
                    red(&actual, 50, 13),
                    255,
                    "a quarter down, narrowed to the right"
                );
                assert_eq!(red(&actual, 2, 30), 0, "the lower rows narrowed away");
            }
            "t075" => {
                assert_eq!(red(&actual, 2, 1), 0, "the top row narrowed and moved down");
                assert_eq!(
                    red(&actual, 32, 1),
                    0,
                    "the top row narrowed and moved down"
                );
            }
            _ => {}
        }
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m4-plan E5: a white 64x48 window flung 40 px right and 20 px down in 20 ms wobbles on its
/// mesh (the reference's pixels on frames after the release), and comes to rest exactly
/// where it was dropped, as its plain surface.
#[test]
fn a_flung_window_wobbles_and_rests_on_the_gpu() {
    let mut gpu = GpuFixture::new("a_flung_window_wobbles_and_rests_on_the_gpu");
    let mut client = gpu.fixture().connect().expect("a client");
    let (_, id) = map_white(&mut gpu, &mut client, (64, 48), false);
    let (from, to) = (rect(20.0, 20.0, 64.0, 48.0), rect(60.0, 40.0, 64.0, 48.0));
    place(&mut gpu, id, from);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "the window as it is");
    gpu.read_output();
    let start = fling_start();
    fling(&mut gpu, id, from, to, start);

    for ms in [30, 60, 120, 240] {
        let target = after(start, ms);
        assert!(gpu.present_at(target), "{ms} ms: a frame");
        let actual = gpu.read_output();
        let expected = reference(&mut gpu, target);
        assert_matches(
            &mut gpu,
            &format!("wobbly-{ms}"),
            &expected,
            &actual,
            Tolerance::EDGED,
        );
    }
    let output = gpu.fixture().output_id();
    let mut target = after(start, 240);
    while gpu.fixture().state_mut().fx_mut().needs_frame(output) {
        target = after(target, 16);
        gpu.present_at(target);
        gpu.read_output();
        assert!(
            target < after(start, 3300),
            "it rests within 3 s of the release"
        );
    }
    target = after(target, 16);
    gpu.present_at(target);
    let actual = gpu.read_output();
    for (x, y) in [(60, 40), (123, 87), (90, 60)] {
        assert_eq!(red(&actual, x, y), 255, "the window at ({x}, {y})");
    }
    for (x, y) in [(59, 60), (124, 60), (90, 39), (90, 88), (30, 30)] {
        assert_eq!(red(&actual, x, y), 0, "nothing at ({x}, {y})");
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m4-plan E5: a white 64x48 window with a white 16x16 subsurface on it, flung, is bent as one
/// image, its raw layer: one layer kept, and the pixels of the CPU reference of the same draw
/// (the scene the GPU drew, its layer a white image of its size) on frames of the wobble. A
/// reference that bends each surface is not the same image: where a fold of the mesh passes
/// the subsurface's edge, that edge's own coverage shows a pixel past the fold, which the
/// layer, the surfaces composed before the bend, does not have.
#[test]
fn a_window_of_two_surfaces_wobbles_as_its_layer_on_the_gpu() {
    let mut gpu = GpuFixture::new("a_window_of_two_surfaces_wobbles_as_its_layer_on_the_gpu");
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id) = map_white(&mut gpu, &mut client, (64, 48), false);
    let sub = client
        .create_subsurface(toplevel, (8, 8))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(
            sub,
            ShmContents::White {
                width: 16,
                height: 16,
            },
        )
        .expect("its buffer");
    client.commit(toplevel).expect("the parent's commit");
    let (from, to) = (rect(20.0, 20.0, 64.0, 48.0), rect(60.0, 40.0, 64.0, 48.0));
    place(&mut gpu, id, from);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "the window as it is");
    gpu.read_output();
    assert_eq!(
        gpu.window_layers(),
        0,
        "no layer while the window is as it is"
    );
    let start = fling_start();
    fling(&mut gpu, id, from, to, start);

    for ms in [30, 90] {
        let target = after(start, ms);
        let scene = gpu.present_prepared_at(target);
        let actual = gpu.read_output();
        assert_eq!(gpu.window_layers(), 1, "one layer, the window's");
        let layer = scene.windows[0].layer.as_ref().expect("bent as its layer");
        assert_eq!(
            layer.rect,
            smithay::utils::Rectangle::from_size((64, 48).into()),
            "{ms} ms: the layer covers both surfaces, the subsurface inside the toplevel"
        );
        let expected = painted_reference(&mut gpu, scene, |_| [255; 4]);
        assert_matches(
            &mut gpu,
            &format!("layer-wobbly-{ms}"),
            &expected,
            &actual,
            Tolerance::EDGED,
        );
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// The frames of a fling are the same whenever it starts: the reference of a white 64x48
/// window with a white 16x16 subsurface (the scene of
/// `a_window_of_two_surfaces_wobbles_as_its_layer_on_the_gpu`) 30 ms into its fling, in two
/// sessions whose flings start a while apart, is the same image. The GPU's frame is held to
/// the reference's, so a fling whose bend changed from run to run tried a different edge of
/// the two's rasterizations each run (J-3647, J-3297).
#[test]
fn a_flings_frames_do_not_depend_on_when_it_starts() {
    let bent = |test: &str, wait: Duration| {
        let mut gpu = GpuFixture::new(test);
        let mut client = gpu.fixture().connect().expect("a client");
        let (toplevel, id) = map_white(&mut gpu, &mut client, (64, 48), false);
        let sub = client
            .create_subsurface(toplevel, (8, 8))
            .expect("a subsurface");
        client
            .attach_subsurface_shm(
                sub,
                ShmContents::White {
                    width: 16,
                    height: 16,
                },
            )
            .expect("its buffer");
        client.commit(toplevel).expect("the parent's commit");
        let (from, to) = (rect(20.0, 20.0, 64.0, 48.0), rect(60.0, 40.0, 64.0, 48.0));
        place(&mut gpu, id, from);
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        assert!(gpu.present(), "the window as it is");
        gpu.read_output();
        std::thread::sleep(wait);
        let start = fling_start();
        fling(&mut gpu, id, from, to, start);
        let bent = reference(&mut gpu, after(start, 30));
        drop(client);
        gpu.fixture().settle(&mut []).expect("settled");
        gpu.settle();
        gpu.finish();
        bent
    };
    let first = bent(
        "a_flings_frames_do_not_depend_on_when_it_starts-1",
        Duration::ZERO,
    );
    // A wait that is no whole number of the wobbly grid's 1/240 s steps.
    let second = bent(
        "a_flings_frames_do_not_depend_on_when_it_starts-2",
        Duration::from_micros(1_700),
    );
    assert!(
        first == second,
        "the two flings bent the window differently"
    );
}

/// What the CPU reference draws for `scene` on the fixture's output, each texture of the
/// color `paint` gives its size. A window of `scene` with its raw layer (a scene
/// [`GpuFixture::present_prepared_at`] presented) is bent as the layer, a texture of the
/// layer's size standing in for it; one without (the state's own scene) is bent surface by
/// surface.
fn painted_reference(
    gpu: &mut GpuFixture,
    mut scene: crate::elements::scene::SceneSnapshot,
    paint: impl Fn(smithay::utils::Size<i32, smithay::utils::Buffer>) -> [u8; 4],
) -> koke_render::reference::Image8 {
    use koke_render::EncodeDamage;
    use koke_render::reference::RefTexture;
    use smithay::backend::allocator::Fourcc as DrmFourcc;
    use smithay::backend::renderer::damage::OutputDamageTracker;
    use smithay::backend::renderer::{Color32F, ImportMem as _};
    use smithay::utils::Transform;

    use crate::elements::overlay::{OverlayCache, output_elements};
    use crate::testkit::recording::{RecordingFramebuffer, RecordingRenderer};
    use crate::vk_smithay::frame_ops::{TextureFilters, replay};
    use crate::vk_smithay::testing;

    let frame = gpu.frame();
    let mut recording = RecordingRenderer::new();
    for layer in scene.windows.iter_mut().filter_map(|w| w.layer.as_mut()) {
        let size = layer.rect.size;
        let pixels = vec![0; usize::try_from(size.w * size.h * 4).expect("a layer's size")];
        let stand_in = recording
            .import_memory(&pixels, DrmFourcc::Argb8888, (size.w, size.h).into(), false)
            .expect("a stand-in of the layer");
        layer.texture = std::rc::Rc::new(stand_in);
    }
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
        .render_output(
            &mut recording,
            &mut framebuffer,
            0,
            &placed.elements,
            Color32F::new(0.0, 0.0, 0.0, 1.0),
        )
        .expect("the recording renderer does not fail");
    let recorded = recording.frames().last().expect("a recorded frame");
    let (w, h) = (size.w() as u32, size.h() as u32);
    let mut reference = testing::ref_frame(w, h, DrmFourcc::Xrgb8888);
    for op in replay(recorded, TextureFilters::default(), |texture| {
        let size = texture.size();
        let color = paint(size);
        RefTexture {
            image: testing::image(size.w as u32, size.h as u32, DrmFourcc::Argb8888, |_, _| {
                color
            }),
        }
    }) {
        reference.record(op);
    }
    reference.finish(&EncodeDamage::Full, None)
}

/// `actual` (the GPU's bend of the window's layer, its surfaces composed) is `expected` (the
/// CPU reference's bend of each surface) but along the edges inside the layer, where the
/// layer's bilinear filter blends the two colors and the reference covers each surface's
/// edge: fewer pixels off by more than 2 than the subsurface's edge has (16 + 16 + 16 + 16),
/// and nearly as many pixels of `color` (the subsurface's, or what shows where it was).
fn assert_bent_alike(
    what: &str,
    expected: &koke_render::reference::Image8,
    actual: &koke_render::reference::Image8,
    color: [u8; 4],
) {
    let pixels = || {
        (0..actual.height)
            .flat_map(|y| (0..actual.width).map(move |x| (x, y)))
            .collect::<Vec<_>>()
    };
    let off = pixels()
        .into_iter()
        .filter(|&(x, y)| {
            let (a, e) = (actual.rgba(x, y), expected.rgba(x, y));
            a.iter().zip(e).any(|(a, e)| a.abs_diff(e) > 2)
        })
        .count();
    let of_color = |image: &koke_render::reference::Image8| {
        pixels()
            .into_iter()
            .filter(|&(x, y)| image.rgba(x, y)[..3] == color[..3])
            .count()
    };
    let (want, got) = (of_color(expected), of_color(actual));
    assert!(
        off <= 64 && want > 0 && got * 10 >= want * 8,
        "{what}: {off} pixels off by more than 2; {got} of {want} pixels of {color:?}"
    );
}

/// CP-M4-4 R1-4: a window of a red 64x48 surface with a white 16x16 subsurface on it at
/// (8, 8), flung, is bent as its raw layer: what the GPU draws is the CPU reference of the
/// surfaces bent (red, the subsurface white over it): a layer that sampled
/// the parent alone would show red where the subsurface is. A frame for the same target with
/// nothing changed draws nothing (no damage); the subsurface's commit alone (transparent
/// now) changes the layer's revision, damages the window and shows red there.
#[test]
fn a_window_of_two_colors_wobbles_as_its_composed_layer_on_the_gpu() {
    let mut gpu =
        GpuFixture::new("a_window_of_two_colors_wobbles_as_its_composed_layer_on_the_gpu");
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id) = map_white(&mut gpu, &mut client, (64, 48), false);
    client
        .fill(toplevel, [0, 0, 255, 255], [0, 0, 64, 48])
        .expect("red");
    let sub = client
        .create_subsurface(toplevel, (8, 8))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(
            sub,
            ShmContents::White {
                width: 16,
                height: 16,
            },
        )
        .expect("its buffer");
    client.commit(toplevel).expect("the parent's commit");
    let (from, to) = (rect(20.0, 20.0, 64.0, 48.0), rect(60.0, 40.0, 64.0, 48.0));
    place(&mut gpu, id, from);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "the window as it is");
    gpu.read_output();
    let start = fling_start();
    fling(&mut gpu, id, from, to, start);

    const RED: [u8; 4] = [255, 0, 0, 255];
    const WHITE: [u8; 4] = [255; 4];
    const CLEAR: [u8; 4] = [0; 4];
    let target = after(start, 30);
    let scene = gpu.present_prepared_at(target);
    let first_layer = scene.windows[0]
        .layer
        .as_ref()
        .expect("bent as its layer")
        .revision;
    let first = gpu.read_output();
    let output = gpu.fixture().output_id();
    let surfaces = gpu.fixture().state_mut().scene_at(output, target);
    let reference = painted_reference(
        &mut gpu,
        surfaces,
        |size| {
            if size.w == 16 { WHITE } else { RED }
        },
    );
    assert_bent_alike("layer-two-colors-30", &reference, &first, WHITE);
    assert!(
        !gpu.present_at(target),
        "nothing changed: no damage, no frame"
    );

    client
        .attach_subsurface_shm(
            sub,
            ShmContents::Sparse {
                width: 16,
                height: 16,
                stride: 64,
            },
        )
        .expect("transparent now, of the same size");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let scene = gpu.present_prepared_at(target);
    let second_layer = scene.windows[0]
        .layer
        .as_ref()
        .expect("bent as its layer")
        .revision;
    assert_ne!(
        second_layer, first_layer,
        "the subsurface's commit changes the layer"
    );
    let second = gpu.read_output();
    let surfaces = gpu.fixture().state_mut().scene_at(output, target);
    let reference = painted_reference(
        &mut gpu,
        surfaces,
        |size| {
            if size.w == 16 { CLEAR } else { RED }
        },
    );
    assert_bent_alike("layer-two-colors-30-after", &reference, &second, RED);
    let white = |image: &koke_render::reference::Image8| {
        (0..image.height)
            .flat_map(|y| (0..image.width).map(move |x| (x, y)))
            .filter(|&(x, y)| image.rgba(x, y)[..3] == WHITE[..3])
            .count()
    };
    assert_eq!(
        white(&second),
        0,
        "nothing of the subsurface's white is left"
    );
    let changed = (0..second.height)
        .flat_map(|y| (0..second.width).map(move |x| (x, y)))
        .filter(|&(x, y)| first.rgba(x, y) != second.rgba(x, y))
        .count();
    assert!(
        changed >= white(&first),
        "the subsurface's pixels changed: {changed} of {}",
        white(&first)
    );

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m4-plan 6.3 (ADR-027 decision 12): the GPU time of a 3840x2160 output at 1.5 drawn in
/// full with a 1600x1000 white window: as it is, halfway through its squeezimize (budget 0.3
/// ms over it), wobbling as one surface (0.3 ms), and wobbling as its layer with a
/// subsurface (0.8 ms: the layer's draw on frames whose client committed, and the scene).
/// The median of 12 frames after 4, the validation on, the user's desktop on the same GPU:
/// printed for the record; a tenfold overrun fails.
#[test]
fn the_meshes_gpu_time_against_their_budgets() {
    let mut gpu = GpuFixture::new("the_meshes_gpu_time_against_their_budgets");
    gpu.set_output(3840, 2160, Scale120::from_wire(180).expect("a scale"));
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id) = map_white(&mut gpu, &mut client, (1600, 1000), false);
    let at = rect(200.0, 200.0, 1600.0, 1000.0);
    place(&mut gpu, id, at);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let median = |mut times: Vec<Duration>| {
        times.sort();
        times[times.len() / 2]
    };
    let scene_at = |gpu: &mut GpuFixture, target: MonoTime| {
        median(
            (0..16)
                .map(|_| gpu.present_measured_at(target))
                .skip(4)
                .collect(),
        )
    };
    let as_it_is = scene_at(&mut gpu, MonotonicClock.now());

    let start = MonotonicClock.now();
    gpu.fixture().state_mut().fx_mut().hide(
        id,
        &squeezimize(500, rect(1280.0, 1440.0, 0.0, 0.0)),
        start,
    );
    let squeezing = scene_at(&mut gpu, after(start, 250));
    gpu.fixture()
        .state_mut()
        .fx_mut()
        .show(id, &TransitionChoice::AtOnce, after(start, 260));

    let start = after(start, 300);
    let moved = rect(260.0, 230.0, 1600.0, 1000.0);
    fling(&mut gpu, id, at, moved, start);
    let wobbling = scene_at(&mut gpu, after(start, 60));

    let sub = client
        .create_subsurface(toplevel, (100, 100))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(
            sub,
            ShmContents::White {
                width: 64,
                height: 64,
            },
        )
        .expect("its buffer");
    client.commit(toplevel).expect("the parent's commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let start = after(start, 3500);
    fling(&mut gpu, id, moved, at, start);
    let mut layer = Vec::new();
    let mut scene = Vec::new();
    for round in 0..16 {
        // A commit of the subsurface: the layer is drawn again for the frame.
        client
            .attach_subsurface_shm(
                sub,
                ShmContents::White {
                    width: 64,
                    height: 64,
                },
            )
            .expect("its buffer");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        let times = gpu.present_measured_passes_at(after(start, 60 + round));
        if round >= 4 {
            layer.push(times.layer.expect("the layer drawn again"));
            scene.push(times.scene);
        }
    }
    let (layer, layered) = (median(layer), median(scene));

    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let report = format!(
        "E3/E5 GPU time, 3840x2160 at 1.5, a 1600x1000 window, median of 12 frames \
         (validation on):\n\
         scene as it is: {:.3} ms\n\
         halfway through its squeezimize: {:.3} ms, +{:.3} ms (budget 0.3)\n\
         wobbling, one surface: {:.3} ms, +{:.3} ms (budget 0.3)\n\
         wobbling as its layer (two surfaces): layer {:.3} ms + scene {:.3} ms = +{:.3} ms \
         over as it is (budget 0.8)\n",
        ms(as_it_is),
        ms(squeezing),
        ms(squeezing) - ms(as_it_is),
        ms(wobbling),
        ms(wobbling) - ms(as_it_is),
        ms(layer),
        ms(layered),
        ms(layer) + ms(layered) - ms(as_it_is),
    );
    let path = gpu.env().artifact_dir().join("result.txt");
    std::fs::write(&path, &report).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    println!("{report}");
    assert!(ms(squeezing) - ms(as_it_is) < 3.0, "{report}");
    assert!(ms(wobbling) - ms(as_it_is) < 3.0, "{report}");
    assert!(ms(layer) + ms(layered) - ms(as_it_is) < 8.0, "{report}");

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}
