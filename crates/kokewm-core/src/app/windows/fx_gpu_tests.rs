// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 and L2 on the GPU (feature `gpu-tests`; run through `scripts/check-gpu.sh`): what fx
//! draws from snapshots, as the runtime has the renderer copy them and sample the windows'
//! layers (`runtime::queue_snapshots`, `crossfade::sample_crossfade_layers`): Wayfire's zap
//! (m4-plan E2), a ghost whose copy was dropped (J-1037), and grid's crossfade from a
//! window's old contents into its new ones of the same size in the same texture (m4-plan
//! E11: the shm A → B case, the translucent B that leaves nothing of A at its end, and the
//! opaque B). The zap's and the crossfades' frames at t = 0, ¼, ½, ¾ and 1 are compared with
//! the CPU reference of the same scene (m4-plan 6.2: its elements recorded through the same
//! damage tracker and the adapter's conversion, `frame_ops::replay`, each image the scene
//! samples of the color its contents have), and at a few pixels with what the effect means.

use std::time::Duration;

use koke_geom::Scale120;
use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_render::reference::{Image8, RefTexture, Tolerance};
use koke_render::{EncodeDamage, PassTimes};
use koke_time::{Clock as _, MonoTime};
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::Texture as _;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::utils::{Buffer, Rectangle, Transform};

use super::crossfade::sample_crossfade_layers;
use crate::app::clock::MonotonicClock;
use crate::app::gpu_tests::assert_matches;
use crate::app::policy::bridge::Effect;
use crate::app::runtime::queue_snapshots;
use crate::app::transitions::{
    Animation, AnimationCurve, AnimationEffect, TransitionChoice, TransitionTarget,
};
use crate::app::trial::{TrialPlace, Trials};
use crate::app::window_layers::WindowLayers;
use crate::elements::effect::SnapshotKey;
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::SceneSnapshot;
use crate::fx::{TransitionDefaults, Trigger};
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::recording::{RecordingFramebuffer, RecordingRenderer};
use crate::vk_smithay::frame_ops::{TextureFilters, replay};
use crate::vk_smithay::renderer::snapshots::Snapshot;
use crate::vk_smithay::testing;
use crate::wm::ops::{WindowMode, WmOp};
use crate::wm::{Desk, WindowId};

/// The window: white, 64x48.
const WINDOW: (i32, i32) = (64, 48);

/// What a runtime keeps beside the fixture for its frames: the windows' layers, and the
/// layers named for the latest frame.
#[derive(Default)]
pub(in crate::app) struct Frames {
    layers: WindowLayers,
    names: Vec<Snapshot>,
}

impl Frames {
    /// The scene of the fixture's output for `target` as the runtime makes it with the
    /// windows' UI decorations (`Runtime::scene_at`): the seeds' copies queued first, then the
    /// scene with its decorations' pieces made (their glasses admitted to the output's frame)
    /// and the crossfades' layers.
    pub(in crate::app) fn decorated_scene_at(
        &mut self,
        gpu: &mut GpuFixture,
        target: MonoTime,
    ) -> SceneSnapshot {
        let vk = gpu.renderer();
        queue_snapshots(gpu.fixture().state_mut(), &mut vk.borrow_mut());
        let mut scene = gpu.prepared_scene_at(target);
        let id = gpu.fixture().output_id();
        sample_crossfade_layers(
            gpu.fixture().state_mut(),
            &mut vk.borrow_mut(),
            &mut self.layers,
            &mut self.names,
            id,
            &mut scene,
        );
        scene
    }

    /// The scene of the fixture's output for `target` as the runtime makes it: the seeds'
    /// copies queued first, then the scene with the crossfades' layers.
    fn scene_at(&mut self, gpu: &mut GpuFixture, target: MonoTime) -> SceneSnapshot {
        let vk = gpu.renderer();
        let id = gpu.fixture().output_id();
        let mut vk = vk.borrow_mut();
        let state = gpu.fixture().state_mut();
        queue_snapshots(state, &mut vk);
        let mut scene = state.scene_at(id, target);
        sample_crossfade_layers(
            state,
            &mut vk,
            &mut self.layers,
            &mut self.names,
            id,
            &mut scene,
        );
        scene
    }

    /// Presents the fixture's output for `target` as the runtime does: the seeds' copies
    /// queued first, then the scene with the crossfades' layers.
    fn present_at(&mut self, gpu: &mut GpuFixture, target: MonoTime) -> bool {
        let scene = self.scene_at(gpu, target);
        gpu.present_scene(&scene)
    }

    /// Presents the fixture's output for `target` (as [`Self::present_at`]), reads it back,
    /// and compares it with the CPU reference of the same scene, its images of `colors`
    /// (`what` names the comparison). The output read back.
    fn present_matching(
        &mut self,
        gpu: &mut GpuFixture,
        target: MonoTime,
        colors: &Colors,
        what: &str,
    ) -> Image8 {
        let scene = self.scene_at(gpu, target);
        assert!(gpu.present_scene(&scene), "{what}: a frame");
        let actual = gpu.read_output();
        let expected = reference(gpu, &scene, colors);
        assert_matches(gpu, what, &expected, &actual, Tolerance::FILTERED);
        actual
    }

    /// Draws the frame for `target` anew, as [`Self::present_at`] makes it, and gives the
    /// GPU time of its passes.
    fn measured_at(&mut self, gpu: &mut GpuFixture, target: MonoTime) -> PassTimes {
        let scene = self.scene_at(gpu, target);
        gpu.present_measured(&scene)
    }
}

/// The colors of the images a scene samples, as the CPU reference paints them (each image
/// is of one color here): the snapshots (the ghosts', the crossfades' old contents), the
/// windows' layers (the crossfades' new contents) and the clients' buffers.
struct Colors {
    snapshots: [u8; 4],
    layers: [u8; 4],
    clients: [u8; 4],
}

/// The clear color of the presenter.
const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);

/// What the CPU reference draws for `scene` on the fixture's output: its elements made by a
/// recording renderer that resolves the scene's snapshots and layers at the sizes of the
/// fixture renderer's textures, recorded through a damage tracker drawing in full, converted
/// as the adapter converts them. Each image is of its color in `colors`; a snapshot or a
/// layer only where its contents are (the part a ghost or a crossfade samples: the windows
/// here have nothing outside their geometry), transparent around them, as the renderer
/// clears them before it draws them.
fn reference(gpu: &mut GpuFixture, scene: &SceneSnapshot, colors: &Colors) -> Image8 {
    let frame = gpu.frame();
    let vk = gpu.renderer();
    let mut recording = RecordingRenderer::new();
    let mut painted: Vec<(u64, [u8; 4], Rectangle<f64, Buffer>)> = Vec::new();
    let mut resolve = |recording: &mut RecordingRenderer,
                       key: SnapshotKey,
                       color: [u8; 4],
                       contents: Rectangle<f64, Buffer>| {
        let size = vk
            .borrow()
            .snapshot_texture(key)
            .expect("the renderer resolves the scene's image")
            .size();
        painted.push((recording.add_snapshot(key, size).id(), color, contents));
    };
    for ghost in scene.ghosts.iter().chain(&scene.overlay_ghosts) {
        let contents = Rectangle::from_size(ghost.content.to_f64());
        resolve(&mut recording, ghost.key, colors.snapshots, contents);
    }
    for crossfade in scene.windows.iter().filter_map(|w| w.crossfade.as_ref()) {
        let old = &crossfade.old;
        resolve(&mut recording, old.key, colors.snapshots, old.src);
        if let Some(new) = &crossfade.new {
            resolve(&mut recording, new.key, colors.layers, new.src);
        }
    }
    let placed = output_elements(&mut recording, scene, &frame, &mut OverlayCache::new())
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
    for op in replay(recorded, TextureFilters::default(), |texture| {
        let size = texture.size();
        let paint = painted.iter().find(|(id, ..)| *id == texture.id());
        let image =
            testing::image(
                size.w as u32,
                size.h as u32,
                DrmFourcc::Argb8888,
                |x, y| match paint {
                    None => colors.clients,
                    Some((_, color, contents)) => {
                        let (x, y) = (f64::from(x), f64::from(y));
                        let inside = x >= contents.loc.x
                            && x < contents.loc.x + contents.size.w
                            && y >= contents.loc.y
                            && y < contents.loc.y + contents.size.h;
                        if inside { *color } else { [0; 4] }
                    }
                },
            );
        RefTexture { image }
    }) {
        reference.record(op);
    }
    reference.finish(&EncodeDamage::Full, None)
}

/// The fixture with the heavy effects let through (their trial markers bypassed, as
/// `--debug-no-trial-markers` does) and the renderer's textures read by seeds.
pub(in crate::app) fn fixture(test: &str) -> GpuFixture {
    let mut gpu = GpuFixture::new(test);
    let context = gpu.renderer().borrow().seed_context();
    let state = gpu.fixture().state_mut();
    state.set_seed_context(context);
    state.start_effects(Trials::open(TrialPlace {
        state: None,
        bypass: true,
        build: None,
    }));
    gpu
}

/// Maps a white `WINDOW` window of `client`; its id and where its frame is.
fn map_white(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
) -> (ClientToplevel, WindowId, Rect<f64, GlobalLogical>) {
    let toplevel = client.create_toplevel().expect("a toplevel");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let (width, height) = WINDOW;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("mapped");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let state = gpu.fixture().state();
    let id = state.windows().focus().expect("the new window");
    let rect = state.windows().rect(id).expect("its frame");
    (toplevel, id, rect)
}

/// The red channel at (`x`, `y`) (the windows here are grey).
fn red(image: &Image8, x: f64, y: f64) -> u8 {
    image.rgba(x as u32, y as u32)[0]
}

fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// m4-plan E2 (J-1111): Wayfire's close, zap 250 ms linear, at t = 0, ¼, ½, ¾ and 1 as the
/// CPU reference draws the same scene (6.2); halfway the window's last contents folded into a
/// line two pixels high across its whole width, at its middle, at half its alpha; three
/// quarters in, the line is narrower than the window; at its end nothing.
#[test]
fn a_zapped_window_folds_into_a_line_on_the_gpu() {
    let mut gpu = fixture("a_zapped_window_folds_into_a_line_on_the_gpu");
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, _, rect) = map_white(&mut gpu, &mut client);
    assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
    gpu.read_output();
    gpu.fixture()
        .state_mut()
        .set_transition_defaults(TransitionDefaults::wayfire());

    let start = MonotonicClock.now();
    client.unmap(toplevel).expect("the window unmaps");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");

    let (left, top) = (rect.left(), rect.top());
    let (w, h) = (f64::from(WINDOW.0), f64::from(WINDOW.1));
    let middle = top + h / 2.0;
    let white = Colors {
        snapshots: [255; 4],
        layers: [255; 4],
        clients: [255; 4],
    };
    for (ms, what) in [
        (0, "zap-t0"),
        (62, "zap-t025"),
        (125, "zap-t05"),
        (188, "zap-t075"),
        (250, "zap-t1"),
    ] {
        let image = frames.present_matching(&mut gpu, after(start, ms), &white, what);
        match ms {
            0 => assert_eq!(
                red(&image, left + 2.0, top + 2.0),
                255,
                "the window as it was"
            ),
            125 => {
                let line = red(&image, left + w / 2.0, middle - 0.5);
                assert!((40..230).contains(&line), "a line at half alpha: {line}");
                assert!(
                    red(&image, left + 2.0, middle - 0.5) > 0,
                    "across the whole width"
                );
                for y in [top + 2.0, middle - 6.0, middle + 6.0, top + h - 2.0] {
                    assert_eq!(
                        red(&image, left + w / 2.0, y),
                        0,
                        "folded: nothing at y {y}"
                    );
                }
            }
            188 => {
                assert!(
                    red(&image, left + w / 2.0, middle - 0.5) > 0,
                    "the line's middle"
                );
                assert_eq!(red(&image, left + 2.0, middle - 0.5), 0, "narrower");
            }
            _ => {}
        }
    }
    // The close took effect as the roundtrip dispatched it, a little after `start`.
    frames.present_at(&mut gpu, after(start, 300));
    assert_eq!(
        red(&gpu.read_output(), left + w / 2.0, middle - 0.5),
        0,
        "nothing at its end"
    );
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// J-1037: when koke-render drops the draw that copies a ghost's snapshot (it could not record
/// it), the ghost ends at once: nothing of it is drawn, though its transition would run on.
#[test]
fn a_ghost_whose_copy_was_dropped_ends_on_the_gpu() {
    let mut gpu = fixture("a_ghost_whose_copy_was_dropped_ends_on_the_gpu");
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, _, rect) = map_white(&mut gpu, &mut client);
    assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
    gpu.read_output();
    let mut defaults = TransitionDefaults::AT_ONCE;
    defaults.set(
        Trigger::Close,
        TransitionDefaults::wayfire().of(Trigger::Close).cloned(),
    );
    gpu.fixture().state_mut().set_transition_defaults(defaults);
    let start = MonotonicClock.now();
    client.unmap(toplevel).expect("the window unmaps");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(frames.present_at(&mut gpu, after(start, 20)));
    let (x, y) = (rect.left() + 32.0, rect.top() + 24.0);
    assert!(red(&gpu.read_output(), x, y) > 0, "the ghost shows");

    let output = gpu.fixture().output_id();
    let area = Rect::new(
        Point::new(0.0, 0.0),
        Size::new(160.0, 120.0).expect("a size"),
    )
    .expect("the output");
    let draw = {
        let state = gpu.fixture().state_mut();
        let fx = state.fx_mut();
        fx.begin_frame(output, after(start, 30));
        let ghosts = fx.ghosts(output, Desk::Monitors, &area, after(start, 30), true);
        ghosts[0].image.snapshot.draw().expect("a copied snapshot")
    };
    gpu.fixture().state_mut().offscreen_dropped(&[draw]);

    frames.present_at(&mut gpu, after(start, 40));
    assert_eq!(red(&gpu.read_output(), x, y), 0, "the ghost ended");
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// When every output goes dark in [`a_ghost_ends_once_every_output_is_dark_or_gone_on_the_gpu`],
/// or the last one goes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Dark {
    /// Before the runtime queued the copy of the ghost's seed.
    BeforeTheCopy,
    /// Once the copy is queued, before a submission recorded it.
    WithTheCopyQueued,
    /// After a frame drew the ghost.
    AfterAFrame,
    /// The last output goes, after a frame drew the ghost.
    Gone,
}

/// The runtime's work before its frames: the seeds' copies queued, or cancelled.
fn queue(gpu: &mut GpuFixture) {
    let vk = gpu.renderer();
    let mut vk = vk.borrow_mut();
    queue_snapshots(gpu.fixture().state_mut(), &mut vk);
}

/// CP-M4-3 Q3-1: a ghost ends once every output is dark, or the last output went: nothing
/// would draw it, and no frame would copy its snapshot, whose seed or pending copy holds its
/// client's buffer. Whether that happens before its copy is queued, once it is queued, or
/// after a frame drew the ghost, the ghost ends, and a copy no submission recorded is
/// cancelled, letting the client's buffer go (the red side: the ghost and its copy wait for
/// an output to light up).
#[test]
fn a_ghost_ends_once_every_output_is_dark_or_gone_on_the_gpu() {
    let mut gpu = fixture("a_ghost_ends_once_every_output_is_dark_or_gone_on_the_gpu");
    let output = gpu.fixture().output_id();
    let mut defaults = TransitionDefaults::AT_ONCE;
    defaults.set(
        Trigger::Close,
        Some(crate::fx::TransitionSpec {
            effect: crate::fx::EffectKind::Fade,
            duration: Duration::from_secs(5),
            curve: koke_anim::Curve::wf_linear(),
            params: None,
        }),
    );
    gpu.fixture().state_mut().set_transition_defaults(defaults);
    let ghosts = |gpu: &mut GpuFixture| gpu.fixture().state_mut().fx_mut().ghost_count();
    for dark in [
        Dark::BeforeTheCopy,
        Dark::WithTheCopyQueued,
        Dark::AfterAFrame,
        Dark::Gone,
    ] {
        let mut frames = Frames::default();
        let mut client = gpu.fixture().connect().expect("a client");
        let (toplevel, _, _) = map_white(&mut gpu, &mut client);
        assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
        gpu.release_host_buffers();
        // The frame holds the buffer no more: only the ghost's seed or copy may.
        gpu.settle();
        let buffer = client.shm_buffer(toplevel).expect("its buffer");
        client.unmap(toplevel).expect("the window unmaps");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(ghosts(&mut gpu), 1, "{dark:?}: its ghost");
        match dark {
            Dark::BeforeTheCopy => {}
            Dark::WithTheCopyQueued => queue(&mut gpu),
            Dark::AfterAFrame | Dark::Gone => {
                assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
                gpu.release_host_buffers();
            }
        }
        if dark == Dark::Gone {
            assert!(gpu.fixture().state_mut().remove_output(output));
        } else {
            gpu.fixture().state_mut().set_output_lit(output, false);
        }
        queue(&mut gpu);
        assert_eq!(ghosts(&mut gpu), 0, "{dark:?}: the ghost ended");
        if matches!(dark, Dark::BeforeTheCopy | Dark::WithTheCopyQueued) {
            gpu.settle();
            gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
            assert!(
                client.is_released(buffer),
                "{dark:?}: no copy holds the buffer"
            );
        }
        gpu.fixture().state_mut().set_output_lit(output, true);
        drop(frames);
        drop(client);
        gpu.settle();
    }
    gpu.finish();
}

/// Window `id` of `client` (its toplevel `toplevel`, its frame at `rect`) goes to a place of
/// the same size 80 px right and 60 px down with grid's crossfade, here linear over 300 ms,
/// and its client then commits new contents into the same buffer (each byte inverted: the
/// same texture, uploaded after the command). Where it goes, and when.
fn crossfade_away(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    id: WindowId,
    rect: Rect<f64, GlobalLogical>,
) -> (Rect<f64, GlobalLogical>, MonoTime) {
    let to = Rect::new(
        Point::new(rect.left() + 80.0, rect.top() + 60.0),
        rect.size(),
    )
    .expect("the new place");
    let crossfade = TransitionChoice::Declared(Animation {
        effect: AnimationEffect::Crossfade,
        duration: Duration::from_millis(300),
        curve: AnimationCurve::Linear,
    });
    let start = MonotonicClock.now();
    gpu.fixture().state_mut().apply_batch(vec![
        Effect::Transition(TransitionTarget::Resize(id), crossfade),
        Effect::Wm(WmOp::Place(id, to)),
    ]);
    client
        .rewrite(toplevel, [0, 0, WINDOW.0, WINDOW.1])
        .expect("B in the same buffer");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    (to, start)
}

/// m4-plan E11: a window the policy moves with grid's crossfade (`crossfade_away`: white A,
/// then transparent B in the same buffer) is drawn from its old place to its new one, A
/// fading into B, as the CPU reference draws the same scene at t = 0, ¼, ½, ¾ and 1 (6.2):
/// halfway, half of A over the black, where the window is halfway; nearly at its end, nearly
/// nothing of A (B is translucent: the two draws of the rejected approximation would show A
/// whole); at its end nothing.
#[test]
fn a_crossfade_blends_the_old_contents_into_the_new_on_the_gpu() {
    let mut gpu = fixture("a_crossfade_blends_the_old_contents_into_the_new_on_the_gpu");
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id, rect) = map_white(&mut gpu, &mut client);
    assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
    gpu.read_output();
    let (to, start) = crossfade_away(&mut gpu, &mut client, toplevel, id, rect);

    let middle = |r: &Rect<f64, GlobalLogical>, t: f64| {
        (
            r.left() + (to.left() - r.left()) * t + f64::from(WINDOW.0) / 2.0,
            r.top() + (to.top() - r.top()) * t + f64::from(WINDOW.1) / 2.0,
        )
    };
    let a_into_b = Colors {
        snapshots: [255; 4],
        layers: [0; 4],
        clients: [0; 4],
    };
    for (ms, what) in [
        (0, "crossfade-translucent-t0"),
        (75, "crossfade-translucent-t025"),
        (150, "crossfade-translucent-t05"),
        (225, "crossfade-translucent-t075"),
        (300, "crossfade-translucent-t1"),
    ] {
        let image = frames.present_matching(&mut gpu, after(start, ms), &a_into_b, what);
        if ms == 150 {
            let (x, y) = middle(&rect, 0.5);
            let mixed = red(&image, x, y);
            assert!((40..230).contains(&mixed), "half of A: {mixed}");
            let (ox, oy) = middle(&rect, 0.0);
            assert_eq!(red(&image, ox, oy), 0, "nothing left at the old place");
            let (nx, ny) = middle(&rect, 1.0);
            assert_eq!(
                red(&image, nx + 20.0, ny + 20.0),
                0,
                "nor at the new one yet"
            );
        }
    }

    assert!(
        frames.present_at(&mut gpu, after(start, 290)),
        "nearly at its end"
    );
    let late = gpu.read_output();
    let (x, y) = middle(&rect, 290.0 / 300.0);
    let left = red(&late, x, y);
    assert!(
        left < 100,
        "nearly nothing of A over a translucent B: {left}"
    );

    frames.present_at(&mut gpu, after(start, 400));
    let end = gpu.read_output();
    let (nx, ny) = middle(&rect, 1.0);
    assert_eq!(red(&end, nx, ny), 0, "B as it is: transparent");
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// Judgment-log 141 (m7 of the fixup's review): a window whose client committed a buffer of
/// another size after the last frame has no old contents to cross-fade from (nothing of its
/// latest commit can be had): grid's crossfade goes at once, said once at DEBUG with why.
#[test]
fn a_crossfade_without_its_old_contents_goes_at_once_and_says_why_on_the_gpu() {
    use tracing::Level;

    use crate::testkit::log_capture::capture;
    use crate::vk_smithay::renderer::snapshots::NoSeed;

    let mut gpu = fixture("a_crossfade_without_its_old_contents_goes_at_once_and_says_why");
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id, rect) = map_white(&mut gpu, &mut client);
    assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
    gpu.read_output();
    let (width, height) = (WINDOW.0 + 16, WINDOW.1 + 12);
    client
        .attach_shm(toplevel, ShmContents::White { width, height })
        .expect("a larger buffer");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let to = Rect::new(
        Point::new(rect.left() + 80.0, rect.top() + 60.0),
        rect.size(),
    )
    .expect("the new place");
    let crossfade = TransitionChoice::Declared(Animation {
        effect: AnimationEffect::Crossfade,
        duration: Duration::from_millis(300),
        curve: AnimationCurve::Linear,
    });
    let ((), log) = capture(|| {
        gpu.fixture().state_mut().apply_batch(vec![
            Effect::Transition(TransitionTarget::Resize(id), crossfade),
            Effect::Wm(WmOp::Place(id, to)),
        ]);
    });
    let said: Vec<_> = log
        .lines("a crossfade goes without its old contents")
        .into_iter()
        .map(|line| (line.level, line.field("why").map(str::to_owned)))
        .collect();
    assert_eq!(
        said,
        [(Level::DEBUG, Some(NoSeed::NothingLeft.to_string()))],
        "{log:?}"
    );
    assert!(
        gpu.fixture().state().fx.crossfade_image(id).is_none(),
        "no crossfade"
    );
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// m4-plan E11 and 6.2, the opaque new contents: a transparent window A that grid's crossfade
/// moves (`crossfade_away`) as its client commits opaque white B into the same buffer is
/// drawn as the CPU reference draws the same scene at t = 0, ¼, ½, ¾ and 1: B grows from
/// nothing to whole over the black; at its end, B as it is.
#[test]
fn a_crossfade_into_opaque_contents_on_the_gpu() {
    let mut gpu = fixture("a_crossfade_into_opaque_contents_on_the_gpu");
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .expect("mapped");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let id = gpu.fixture().state().windows().focus().expect("the window");
    let rect = gpu.fixture().state().windows().rect(id).expect("its frame");
    assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
    gpu.read_output();
    let (to, start) = crossfade_away(&mut gpu, &mut client, toplevel, id, rect);

    let into_white = Colors {
        snapshots: [0; 4],
        layers: [255; 4],
        clients: [255; 4],
    };
    let (w, h) = (f64::from(WINDOW.0), f64::from(WINDOW.1));
    for (ms, what, t) in [
        (0, "crossfade-opaque-t0", 0.0),
        (75, "crossfade-opaque-t025", 0.25),
        (150, "crossfade-opaque-t05", 0.5),
        (225, "crossfade-opaque-t075", 0.75),
        (300, "crossfade-opaque-t1", 1.0),
    ] {
        let image = frames.present_matching(&mut gpu, after(start, ms), &into_white, what);
        let (x, y) = (
            rect.left() + (to.left() - rect.left()) * t + w / 2.0,
            rect.top() + (to.top() - rect.top()) * t + h / 2.0,
        );
        let shown = f64::from(red(&image, x, y));
        assert!(
            (shown - 255.0 * t).abs() <= 4.0,
            "{what}: {t} of B: {shown}"
        );
    }
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// The rule of trigger `trigger` for every window: `effect` over 300 ms.
fn rule(
    trigger: koke_policy::contract::AnimationTrigger,
    effect: koke_policy::contract::Effect,
) -> koke_policy::contract::AnimationRule {
    koke_policy::contract::AnimationRule {
        trigger,
        window_match: None,
        spec: koke_policy::contract::AnimationSpec {
            effect,
            duration_ms: 300,
            curve: None,
            params: None,
            user_effect: None,
        },
    }
}

/// Lets the batches that wait go (their timeout, `wm::txn`), and queues the seeds' copies as
/// the runtime does before its next frame: whether window `id` cross-fades at `target`.
fn crossfades_at(
    frames: &mut Frames,
    gpu: &mut GpuFixture,
    id: WindowId,
    target: MonoTime,
) -> bool {
    let state = gpu.fixture().state_mut();
    if let Some(due) = state.txn_deadline() {
        state.apply_due_batches(due);
    }
    let scene = frames.scene_at(gpu, target);
    let state = gpu.fixture().state();
    let window = state
        .windows()
        .get(id)
        .expect("the window")
        .window()
        .clone();
    scene
        .windows
        .iter()
        .find(|w| w.window == window)
        .expect("the window in the scene")
        .crossfade
        .is_some()
}

/// CP-M4-4 R2-1 (ADR-022's table of transitions: the client maximizes or fullscreens a
/// window, trigger `STATE`): a client's maximize cross-fades as the policy's `STATE` rule
/// says, from the release of its transaction; the first rule that matches chooses, so a
/// `NONE` before it maximizes at once.
#[test]
fn a_client_maximize_crossfades_by_the_state_rule_on_the_gpu() {
    use koke_policy::contract::{AnimationTrigger, Effect as Fx};

    let mut gpu = fixture("a_client_maximize_crossfades_by_the_state_rule_on_the_gpu");
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id, _) = map_white(&mut gpu, &mut client);
    assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
    gpu.read_output();

    gpu.fixture()
        .state_mut()
        .declare_animation_rules(vec![rule(AnimationTrigger::State, Fx::Crossfade)]);
    client.set_maximized(toplevel).expect("maximize");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        gpu.fixture().state().windows().mode(id),
        Some(WindowMode::Maximized)
    );
    let start = MonotonicClock.now();
    assert!(
        crossfades_at(&mut frames, &mut gpu, id, after(start, 100)),
        "the STATE rule's crossfade"
    );
    assert!(
        !crossfades_at(&mut frames, &mut gpu, id, after(start, 700)),
        "over"
    );

    gpu.fixture().state_mut().declare_animation_rules(vec![
        rule(AnimationTrigger::State, Fx::None),
        rule(AnimationTrigger::State, Fx::Crossfade),
    ]);
    client.unset_maximized(toplevel).expect("unmaximize");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        gpu.fixture().state().windows().mode(id),
        Some(WindowMode::Normal)
    );
    assert!(
        !crossfades_at(&mut frames, &mut gpu, id, after(start, 800)),
        "NONE first: at once"
    );
    assert!(gpu.fixture().state().fx.crossfade_image(id).is_none());
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// Where fx draws window `id` in `scene` while it cross-fades (`None`: it does not).
fn drawn_crossfading(
    gpu: &mut GpuFixture,
    scene: &SceneSnapshot,
    id: WindowId,
) -> Option<Rect<f64, GlobalLogical>> {
    let window = gpu
        .fixture()
        .state()
        .windows()
        .get(id)
        .expect("the window")
        .window()
        .clone();
    scene
        .windows
        .iter()
        .find(|w| w.window == window)
        .filter(|w| w.crossfade.is_some())
        .and_then(|w| w.visual.as_ref())
        .map(|visual| visual.drawn)
}

/// judgment-log 129 (J-8933, J-8948; J-1228 said the opposite): with a `STATE` rule of the
/// crossfade, the client's fullscreen cross-fades from where the window was to the cover of
/// its output, from the release of its transaction (the commit of its new size, or the
/// deadline of the batch that waits for it); once over, the window rests on the cover. Its
/// seed went with that cover: a crossfade the policy commands after it starts from the cover,
/// not from where the window was before the fullscreen (J-1228's check, kept).
#[test]
fn a_client_fullscreen_crossfades_by_the_state_rule_from_where_the_window_was_on_the_gpu() {
    use koke_policy::contract::{AnimationTrigger, Effect as Fx};

    let mut gpu = fixture(
        "a_client_fullscreen_crossfades_by_the_state_rule_from_where_the_window_was_on_the_gpu",
    );
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id, rect) = map_white(&mut gpu, &mut client);
    let before = Rect::new(Point::new(40.0, 30.0), rect.size()).expect("a place");
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, before)));
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
    gpu.read_output();
    gpu.fixture()
        .state_mut()
        .declare_animation_rules(vec![rule(AnimationTrigger::State, Fx::Crossfade)]);
    client.set_fullscreen(toplevel).expect("fullscreen");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        gpu.fixture().state().windows().mode(id),
        Some(WindowMode::Fullscreen)
    );
    // The window covers its output with the commit of its new size, or at the deadline of
    // the batch that waits for it (2026-11-16, Note 4): the crossfade starts then.
    let state = gpu.fixture().state_mut();
    if let Some(due) = state.txn_deadline() {
        state.apply_due_batches(due);
    }
    let released = MonotonicClock.now();
    // The client here keeps its size: the window rests at the cover's corner.
    let covering = gpu.fixture().state().windows().rect(id).expect("its frame");
    assert_ne!(covering.origin(), before.origin(), "it covers its output");

    let scene = frames.scene_at(&mut gpu, after(released, 1));
    let drawn = drawn_crossfading(&mut gpu, &scene, id).expect("it cross-fades");
    assert!(
        (drawn.left() - before.left()).abs() < 2.0 && (drawn.top() - before.top()).abs() < 2.0,
        "from where it was: {drawn:?}, {before:?}, not {covering:?}"
    );
    assert!(
        !crossfades_at(&mut frames, &mut gpu, id, after(released, 700)),
        "over"
    );
    assert_eq!(gpu.fixture().state().windows().rect(id), Some(covering));

    let to = Rect::new(Point::new(20.0, 20.0), before.size()).expect("a place");
    let crossfade = TransitionChoice::Declared(Animation {
        effect: AnimationEffect::Crossfade,
        duration: Duration::from_millis(300),
        curve: AnimationCurve::Linear,
    });
    gpu.fixture().state_mut().apply_batch(vec![
        Effect::Transition(TransitionTarget::Resize(id), crossfade),
        Effect::Wm(WmOp::Place(id, to)),
    ]);
    let state = gpu.fixture().state_mut();
    if let Some(due) = state.txn_deadline() {
        state.apply_due_batches(due);
    }
    // fx's simulation went on to the last frame's target: the policy's crossfade starts there.
    let scene = frames.scene_at(&mut gpu, after(released, 701));
    let drawn = drawn_crossfading(&mut gpu, &scene, id).expect("the policy's crossfade");
    assert!(
        (drawn.left() - covering.left()).abs() < 2.0
            && (drawn.top() - covering.top()).abs() < 2.0
            && (drawn.width() - covering.width()).abs() < 4.0
            && (drawn.height() - covering.height()).abs() < 4.0,
        "from where it covers the output: {drawn:?}, not {before:?}"
    );
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// judgment-log 129 (J-8933, J-8935): the policy's fullscreen with grid's crossfade (what the
/// SDK's `ToggleState` with a transition sends) cross-fades into the cover of the window's
/// output, and its way back to the window's own place cross-fades too.
#[test]
fn a_policy_fullscreen_with_a_crossfade_crossfades_both_ways_on_the_gpu() {
    let mut gpu = fixture("a_policy_fullscreen_with_a_crossfade_crossfades_both_ways_on_the_gpu");
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let (_toplevel, id, rect) = map_white(&mut gpu, &mut client);
    let before = Rect::new(Point::new(40.0, 30.0), rect.size()).expect("a place");
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, before)));
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
    gpu.read_output();
    let crossfade = || {
        Effect::Transition(
            TransitionTarget::Resize(id),
            TransitionChoice::Declared(Animation {
                effect: AnimationEffect::Crossfade,
                duration: Duration::from_millis(300),
                curve: AnimationCurve::Linear,
            }),
        )
    };

    let start = MonotonicClock.now();
    gpu.fixture().state_mut().apply_batch(vec![
        crossfade(),
        Effect::Wm(WmOp::SetMode(id, WindowMode::Fullscreen)),
    ]);
    assert_eq!(
        gpu.fixture().state().windows().mode(id),
        Some(WindowMode::Fullscreen)
    );
    assert!(
        crossfades_at(&mut frames, &mut gpu, id, after(start, 100)),
        "into the cover"
    );
    assert!(
        !crossfades_at(&mut frames, &mut gpu, id, after(start, 700)),
        "over"
    );
    let covering = gpu.fixture().state().windows().rect(id).expect("its frame");
    assert_ne!(covering.origin(), before.origin(), "it covers its output");

    // fx's simulation went on to the last frame's target: the way back starts there.
    let back = after(start, 700);
    gpu.fixture().state_mut().apply_batch(vec![
        crossfade(),
        Effect::Wm(WmOp::SetMode(id, WindowMode::Normal)),
    ]);
    assert_eq!(
        gpu.fixture().state().windows().mode(id),
        Some(WindowMode::Normal)
    );
    assert!(
        crossfades_at(&mut frames, &mut gpu, id, after(back, 100)),
        "back to its place"
    );
    assert!(
        !crossfades_at(&mut frames, &mut gpu, id, after(back, 700)),
        "over"
    );
    let placed = gpu.fixture().state().windows().rect(id).expect("its frame");
    assert_eq!(placed.origin(), before.origin(), "its own place");
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// judgment-log 129 (J-8933): a fullscreen that chose no crossfade goes at once, as before:
/// the client's with no rule of trigger `STATE`, and the policy's without a transition
/// though a `STATE` rule of the crossfade is declared (the `STATE` rules are the client's).
#[test]
fn a_fullscreen_that_chose_no_crossfade_goes_at_once_on_the_gpu() {
    use koke_policy::contract::{AnimationTrigger, Effect as Fx};

    let mut gpu = fixture("a_fullscreen_that_chose_no_crossfade_goes_at_once_on_the_gpu");
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id, _) = map_white(&mut gpu, &mut client);
    assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
    gpu.read_output();
    let start = MonotonicClock.now();

    client.set_fullscreen(toplevel).expect("fullscreen");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        gpu.fixture().state().windows().mode(id),
        Some(WindowMode::Fullscreen)
    );
    assert!(
        !crossfades_at(&mut frames, &mut gpu, id, after(start, 50)),
        "the client's, no rule: at once"
    );
    assert!(gpu.fixture().state().fx.crossfade_image(id).is_none());
    client.unset_fullscreen(toplevel).expect("unfullscreen");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        gpu.fixture().state().windows().mode(id),
        Some(WindowMode::Normal)
    );
    assert!(!crossfades_at(&mut frames, &mut gpu, id, after(start, 100)));

    gpu.fixture()
        .state_mut()
        .declare_animation_rules(vec![rule(AnimationTrigger::State, Fx::Crossfade)]);
    gpu.fixture().state_mut().apply_batch(vec![
        Effect::Transition(TransitionTarget::Resize(id), TransitionChoice::Configured),
        Effect::Wm(WmOp::SetMode(id, WindowMode::Fullscreen)),
    ]);
    assert_eq!(
        gpu.fixture().state().windows().mode(id),
        Some(WindowMode::Fullscreen)
    );
    assert!(
        !crossfades_at(&mut frames, &mut gpu, id, after(start, 150)),
        "the policy's without a transition: at once"
    );
    assert!(gpu.fixture().state().fx.crossfade_image(id).is_none());
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// CP-M4-4 R2-1, the frozen table kept: the `STATE` rules are the client's; the policy's
/// place and size state without a transition, and a snap, go at once whatever they say.
#[test]
fn a_policy_place_without_transition_ignores_the_state_rule_on_the_gpu() {
    use koke_policy::contract::{AnimationTrigger, Effect as Fx};

    use crate::app::arrange::Batch;

    let mut gpu = fixture("a_policy_place_without_transition_ignores_the_state_rule_on_the_gpu");
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let (_toplevel, id, rect) = map_white(&mut gpu, &mut client);
    assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
    gpu.read_output();
    gpu.fixture()
        .state_mut()
        .declare_animation_rules(vec![rule(AnimationTrigger::State, Fx::Crossfade)]);
    let start = MonotonicClock.now();
    let output = gpu.fixture().output_id();

    let to = Rect::new(
        Point::new(rect.left() + 80.0, rect.top() + 60.0),
        Size::new(rect.width() + 40.0, rect.height()).expect("a size"),
    )
    .expect("the new place");
    let unspecified =
        || Effect::Transition(TransitionTarget::Resize(id), TransitionChoice::Configured);
    gpu.fixture()
        .state_mut()
        .apply_batch(vec![unspecified(), Effect::Wm(WmOp::Place(id, to))]);
    assert!(
        !crossfades_at(&mut frames, &mut gpu, id, after(start, 50)),
        "a place"
    );
    gpu.fixture().state_mut().apply_batch(vec![
        unspecified(),
        Effect::Wm(WmOp::SetMode(id, WindowMode::Maximized)),
    ]);
    assert!(
        !crossfades_at(&mut frames, &mut gpu, id, after(start, 100)),
        "a size state"
    );
    let state = gpu.fixture().state_mut();
    let mut batch = Batch::default();
    state.set_mode(id, WindowMode::Normal, &mut batch);
    state.maximize_on(id, output, &mut batch);
    state.commit_batch(batch);
    assert!(
        !crossfades_at(&mut frames, &mut gpu, id, after(start, 150)),
        "a snap"
    );
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// CP-M4-4 R2-2: a place at once (`NONE`) during grid's crossfade ends it as the window's
/// transaction lets the place go: the window is drawn where it rests, and the old contents
/// go. One while the crossfade's seed waits for its transaction drops the seed: its release
/// starts nothing.
#[test]
fn a_place_at_once_ends_the_crossfade_on_the_gpu() {
    let mut gpu = fixture("a_place_at_once_ends_the_crossfade_on_the_gpu");
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let (toplevel, id, rect) = map_white(&mut gpu, &mut client);
    assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
    gpu.read_output();
    let (to, start) = crossfade_away(&mut gpu, &mut client, toplevel, id, rect);
    assert!(
        crossfades_at(&mut frames, &mut gpu, id, after(start, 100)),
        "on its way"
    );

    let at_once = || Effect::Transition(TransitionTarget::Resize(id), TransitionChoice::AtOnce);
    let third = Rect::new(Point::new(to.left() + 40.0, to.top()), to.size()).expect("a place");
    gpu.fixture()
        .state_mut()
        .apply_batch(vec![at_once(), Effect::Wm(WmOp::Place(id, third))]);
    assert!(
        !crossfades_at(&mut frames, &mut gpu, id, after(start, 150)),
        "ended with the place"
    );
    assert!(gpu.fixture().state().fx.crossfade_image(id).is_none());
    assert_eq!(gpu.fixture().state().windows().rect(id), Some(third));

    let crossfade = TransitionChoice::Declared(Animation {
        effect: AnimationEffect::Crossfade,
        duration: Duration::from_millis(300),
        curve: AnimationCurve::Linear,
    });
    let larger = Rect::new(
        third.origin(),
        Size::new(third.width() + 40.0, third.height()).expect("a size"),
    )
    .expect("a larger place");
    gpu.fixture().state_mut().apply_batch(vec![
        Effect::Transition(TransitionTarget::Resize(id), crossfade),
        Effect::Wm(WmOp::Place(id, larger)),
    ]);
    gpu.fixture()
        .state_mut()
        .apply_batch(vec![at_once(), Effect::Wm(WmOp::Place(id, rect))]);
    assert!(
        !crossfades_at(&mut frames, &mut gpu, id, after(start, 200)),
        "the seed went with the place at once"
    );
    let placed = gpu.fixture().state().windows().rect(id).expect("its frame");
    assert_eq!(
        placed.origin(),
        larger.origin(),
        "the held place applied last"
    );
    assert!(gpu.fixture().state().fx.crossfade_image(id).is_none());
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// grid's slot from a maximize (the default policy's `Mod+Right` on a maximized window): the
/// restore and the slot in one batch, both with the crossfade, cross-fade once, to the slot.
#[test]
fn a_slot_from_a_maximize_crossfades_to_the_slot_on_the_gpu() {
    let mut gpu = fixture("a_slot_from_a_maximize_crossfades_to_the_slot_on_the_gpu");
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let (_toplevel, id, rect) = map_white(&mut gpu, &mut client);
    assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
    gpu.read_output();
    let crossfade = || {
        Effect::Transition(
            TransitionTarget::Resize(id),
            TransitionChoice::Declared(Animation {
                effect: AnimationEffect::Crossfade,
                duration: Duration::from_millis(300),
                curve: AnimationCurve::Linear,
            }),
        )
    };
    gpu.fixture().state_mut().apply_batch(vec![
        Effect::Transition(TransitionTarget::Resize(id), TransitionChoice::AtOnce),
        Effect::Wm(WmOp::SetMode(id, WindowMode::Maximized)),
    ]);
    let start = MonotonicClock.now();
    assert!(!crossfades_at(&mut frames, &mut gpu, id, after(start, 10)));

    let slot = Rect::new(
        Point::new(rect.left() + 100.0, rect.top()),
        Size::new(rect.width() + 20.0, rect.height() + 20.0).expect("a size"),
    )
    .expect("a slot");
    gpu.fixture().state_mut().apply_batch(vec![
        crossfade(),
        Effect::Wm(WmOp::SetMode(id, WindowMode::Normal)),
        crossfade(),
        Effect::Wm(WmOp::Place(id, slot)),
    ]);
    assert!(
        crossfades_at(&mut frames, &mut gpu, id, after(start, 100)),
        "to the slot"
    );
    let placed = gpu.fixture().state().windows().rect(id).expect("its frame");
    assert_eq!(placed.origin(), slot.origin(), "its client keeps its size");
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// m4-plan E4: an overlay panel that unmaps, or goes, fades out as configured (Wayfire's
/// `fade_duration = 250ms circle` for the overlay layer) from a snapshot of its last contents,
/// frame after frame without a commit; at the fade's end nothing of it shows.
#[test]
fn an_overlay_panel_fades_out_as_it_unmaps_or_goes_on_the_gpu() {
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

    use crate::testkit::client::LayerSpec;

    let mut gpu = fixture("an_overlay_panel_fades_out_as_it_unmaps_or_goes_on_the_gpu");
    let mut frames = Frames::default();
    assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
    gpu.read_output();
    gpu.fixture().state_mut().animate_as_configured();
    let mut client = gpu.fixture().connect().expect("a client");
    // The latest target: the simulation's time, at which the changes take effect.
    let mut sim = MonotonicClock.now();
    for destroy in [false, true] {
        let panel = client
            .create_layer_surface(&LayerSpec::centered(
                Layer::Overlay,
                (64, 48),
                KeyboardInteractivity::None,
            ))
            .expect("a panel");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        client.ack_layer_and_attach(panel).expect("mapped");
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        // Past the fade in's end, which the simulation reaches with this frame: the fade out
        // starts there (a change takes effect at the simulation's time).
        let start = after(sim.max(MonotonicClock.now()), 400);
        frames.present_at(&mut gpu, start);
        assert_eq!(
            red(&gpu.read_output(), 80.0, 60.0),
            255,
            "{destroy}: faded in"
        );

        if destroy {
            client.destroy_layer_surface(panel).expect("the panel goes");
        } else {
            client.unmap_layer(panel).expect("the panel unmaps");
        }
        gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        assert!(
            frames.present_at(&mut gpu, after(start, 125)),
            "{destroy}: a frame"
        );
        let fading = red(&gpu.read_output(), 80.0, 60.0);
        assert!(
            fading > 0 && fading < 255,
            "{destroy}: fading out: {fading}"
        );
        sim = after(start, 300);
        frames.present_at(&mut gpu, sim);
        assert_eq!(red(&gpu.read_output(), 80.0, 60.0), 0, "{destroy}: gone");
        if !destroy {
            client.destroy_layer_surface(panel).expect("the panel goes");
            gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
        }
    }
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// Judgment-log 141 (T-W8): an overlay panel that commits its contents again and unmaps right
/// after, before any frame drew that commit (checked between the two: m10 of the fixup's
/// review), still fades out, from its last drawn contents (its persistent shm texture).
#[test]
fn an_overlay_panel_unmapped_right_after_a_commit_still_fades_out_on_the_gpu() {
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

    use crate::testkit::client::LayerSpec;

    let mut gpu = fixture("an_overlay_panel_unmapped_right_after_a_commit_still_fades_out");
    let mut frames = Frames::default();
    assert!(frames.present_at(&mut gpu, MonotonicClock.now()));
    gpu.read_output();
    gpu.fixture().state_mut().animate_as_configured();
    let mut client = gpu.fixture().connect().expect("a client");
    let panel = client
        .create_layer_surface(&LayerSpec::centered(
            Layer::Overlay,
            (64, 48),
            KeyboardInteractivity::None,
        ))
        .expect("a panel");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    client.ack_layer_and_attach(panel).expect("mapped");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    // Past the fade in's end: the fade out starts there.
    let start = after(MonotonicClock.now(), 400);
    frames.present_at(&mut gpu, start);
    assert_eq!(red(&gpu.read_output(), 80.0, 60.0), 255, "faded in");

    client.redraw_layer(panel).expect("drawn again");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let panels = gpu.fixture().state().overlay_panels();
    let [shown] = &panels[..] else {
        panic!("one overlay panel shows: {panels:?}");
    };
    assert!(
        !gpu.renderer().borrow().holds_latest(shown),
        "no frame drew the panel's new commit"
    );
    client.unmap_layer(panel).expect("the panel unmaps");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        gpu.fixture().state().fx().ghost_count(),
        1,
        "its ghost, from its last drawn contents"
    );
    assert!(frames.present_at(&mut gpu, after(start, 125)), "a frame");
    let fading = red(&gpu.read_output(), 80.0, 60.0);
    assert!(fading > 0 && fading < 255, "fading out: {fading}");
    frames.present_at(&mut gpu, after(start, 300));
    assert_eq!(red(&gpu.read_output(), 80.0, 60.0), 0, "gone");
    client.destroy_layer_surface(panel).expect("the panel goes");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}

/// The median of `times`.
fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

/// m4-plan 6.3 (ADR-027 decision 12): the GPU time, from the passes' timestamps, of a
/// 1600x1000 white window on a 3840x2160 output at 1.5 drawn in full: as it is; in grid's
/// crossfade (a 10 s linear one, 100 ms in: the snapshot's copy once, its window's layer once,
/// then the scene's blend of the two; budget 0.6 ms for the copy and the scene's difference);
/// and its zap (a 10 s linear one, 100 ms in: the copy once, then the ghost; budget 0.6 ms for
/// the copy). Medians of 12 frames after 4, the validation on, the user's desktop on the same
/// GPU: printed for the record; a tenfold overrun fails.
#[test]
fn the_zap_and_the_crossfade_against_their_budgets() {
    let mut gpu = fixture("the_zap_and_the_crossfade_against_their_budgets");
    gpu.set_output(3840, 2160, Scale120::from_wire(180).expect("a scale"));
    let mut frames = Frames::default();
    let mut client = gpu.fixture().connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: 1600,
                height: 1000,
            },
        )
        .expect("mapped");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let id = gpu.fixture().state().windows().focus().expect("the window");
    let rect = gpu.fixture().state().windows().rect(id).expect("its frame");
    let scene_of = |frames: &mut Frames, gpu: &mut GpuFixture, target: MonoTime| {
        median(
            (0..16)
                .map(|_| frames.measured_at(gpu, target).scene)
                .skip(4)
                .collect(),
        )
    };
    let plain = scene_of(&mut frames, &mut gpu, MonotonicClock.now());

    let slow = Duration::from_secs(10);
    let to = Rect::new(
        Point::new(rect.left() + 200.0, rect.top() + 100.0),
        rect.size(),
    )
    .expect("the new place");
    let start = MonotonicClock.now();
    gpu.fixture().state_mut().apply_batch(vec![
        Effect::Transition(
            TransitionTarget::Resize(id),
            TransitionChoice::Declared(Animation {
                effect: AnimationEffect::Crossfade,
                duration: slow,
                curve: AnimationCurve::Linear,
            }),
        ),
        Effect::Wm(WmOp::Place(id, to)),
    ]);
    // 100 ms in: a later target would jump the simulation, which ends every animation.
    let halfway = after(start, 100);
    let first = frames.measured_at(&mut gpu, halfway);
    let copy = first.snapshot.expect("the crossfade's copy");
    let layer = first
        .layer
        .unwrap_or_else(|| panic!("the window's layer: {first:?}"));
    let crossfade = scene_of(&mut frames, &mut gpu, halfway);

    let mut zap = TransitionDefaults::AT_ONCE;
    zap.set(
        Trigger::Close,
        TransitionDefaults::wayfire()
            .of(Trigger::Close)
            .cloned()
            .map(|spec| crate::fx::TransitionSpec {
                duration: slow,
                ..spec
            }),
    );
    gpu.fixture().state_mut().set_transition_defaults(zap);
    let closed = MonotonicClock.now().max(after(halfway, 0));
    client.unmap(toplevel).expect("the window unmaps");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let zapping = after(closed, 100);
    let ghost_copy = frames
        .measured_at(&mut gpu, zapping)
        .snapshot
        .expect("the ghost's copy");
    let ghost = scene_of(&mut frames, &mut gpu, zapping);

    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let report = format!(
        "E2/E11, 1600x1000 window, 3840x2160 at 1.5 (validation on):\n\
         scene as it is {:.3} ms; crossfade 100 ms in: copy {:.3} ms, layer {:.3} ms, scene {:.3} ms \
         ({:+.3} ms); zap 100 ms in: copy {:.3} ms, scene {:.3} ms ({:+.3} ms)\n",
        ms(plain),
        ms(copy),
        ms(layer),
        ms(crossfade),
        ms(crossfade) - ms(plain),
        ms(ghost_copy),
        ms(ghost),
        ms(ghost) - ms(plain),
    );
    eprint!("{report}");
    assert!(ms(copy) + (ms(crossfade) - ms(plain)) < 6.0, "{report}");
    assert!(ms(ghost_copy) < 6.0, "{report}");
    drop(frames);
    drop(client);
    gpu.settle();
    gpu.finish();
}
