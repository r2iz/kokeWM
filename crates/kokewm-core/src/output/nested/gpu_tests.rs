// SPDX-License-Identifier: GPL-3.0-or-later
//! GPU tests of the nested presenter (feature `gpu-tests`). Run through `scripts/check-gpu.sh`.
//!
//! The real `VkRenderer` draws into GBM host buffers (`DmabufAllocator<GbmAllocator>`, as
//! in production) handed to a `FakeHostSurface`; an independent device (`SecondDevice`)
//! reads the committed buffers back, waiting for the frame's implicit fence as the host
//! would. The expected images are computed on the CPU from opaque solid rectangles whose
//! channels are 0 or 1, so every pixel must match exactly. A difference leaves its images
//! in the test's artifact directory.
// TODO(M1a stage 3):
// - `incomplete_scene_repair_then_recovers` compares the recovered frame with the clear
//   color, because the test client's shm buffer is transparent black. Once `TestClient`
//   has pattern buffers, map an opaque pattern and compare with a CPU image that has it at
//   the snapped (8, 4).

use std::collections::VecDeque;
use std::fs::File;
use std::path::{Path, PathBuf};

use koke_geom::{OutputFrame, Point, Scale120, Transform as GeomTransform};
use koke_gpu::testing::{GpuTestEnv, SecondDevice};
use koke_render::reference::{diff_image, write_ppm};
use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufAllocator};
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBufferFlags, GbmDevice};
use smithay::backend::allocator::{Buffer as _, Format, Fourcc, Modifier};
use smithay::backend::renderer::damage::{self, OutputDamageTracker};
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{Bind, Color32F};
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::utils::{Buffer as BufferCoords, Physical, Rectangle, Transform};

use super::NestedPresenter;
use crate::backend::nested::HostBufferId;
use crate::backend::nested::window::CommitPlan;
use crate::elements::scene::{SceneSnapshot, SceneWindow};
use crate::output::render_state::FrameOutcome;
use crate::output::{
    InvalidateReason, OutputPresenter, OutputRenderState, OutputViewSource, PresentError,
    PresentOutcome,
};
use crate::testkit::fake_host::{FakeHostSurface, HostRequest};
use crate::testkit::fixture::Fixture;
use crate::vk_smithay::testing::{self, read_back};
use crate::vk_smithay::{ModifierPolicy, OutputScene, VkRenderer, VkSmithayError};

const W: i32 = 96;
const H: i32 = 64;
const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);
const BLACK: Rgb = [0, 0, 0];

type Rgb = [u8; 3];
type GbmDmabufAllocator = DmabufAllocator<GbmAllocator<File>>;
type Presenter = NestedPresenter<FakeHostSurface, GbmDmabufAllocator>;
type NestedState = OutputRenderState<OutputScene, Presenter>;

/// The render node of the test device (as `GpuTestEnv` picks it).
fn node() -> PathBuf {
    std::env::var_os("KOKE_GPU_NODE").map_or_else(|| "/dev/dri/renderD128".into(), PathBuf::from)
}

/// The production allocator of host buffers, on the test device's render node.
fn allocator() -> GbmDmabufAllocator {
    let file = File::options()
        .read(true)
        .write(true)
        .open(node())
        .expect("open the render node");
    let gbm = GbmDevice::new(file).expect("GBM on the render node");
    DmabufAllocator(GbmAllocator::new(gbm, GbmBufferFlags::RENDERING))
}

fn host_modifier(env: &GpuTestEnv) -> Modifier {
    Modifier::from(koke_gpu::testing::render_modifier(env.device(), koke_gpu::Fourcc::XRGB8888).0)
}

fn host(modifier: Modifier) -> FakeHostSurface {
    FakeHostSurface::new(FormatSet::from_iter([Format {
        code: Fourcc::Xrgb8888,
        modifier,
    }]))
}

fn renderer(env: &GpuTestEnv) -> VkRenderer {
    let render = koke_render::Renderer::new(env.device()).expect("koke-render on the test device");
    let policy = if host_modifier(env) == Modifier::Linear {
        ModifierPolicy::Linear
    } else {
        ModifierPolicy::Tiled
    };
    VkRenderer::new(render, policy)
}

fn output_scene(vk: &mut VkRenderer, w: i32, h: i32) -> OutputScene {
    vk.create_output_scene(koke_geom::Size::new(w, h).expect("a valid size"))
        .expect("a scene")
}

fn output(w: i32, h: i32) -> Output {
    let output = Output::new(
        "nested-gpu-test".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "kokeWM".into(),
            model: "test".into(),
            serial_number: String::new(),
        },
    );
    set_mode(&output, w, h);
    output
}

fn set_mode(output: &Output, w: i32, h: i32) {
    output.change_current_state(
        Some(Mode {
            size: (w, h).into(),
            refresh: 60_000,
        }),
        Some(Transform::Normal),
        Some(Scale::Integer(1)),
        Some((0, 0).into()),
    );
}

fn host_presenter(env: &GpuTestEnv, output: &Output) -> Presenter {
    let modifier = host_modifier(env);
    NestedPresenter::new(
        host(modifier),
        allocator(),
        (Fourcc::Xrgb8888, vec![modifier]),
        output,
        env.census().clone(),
    )
}

fn plan(w: i32, h: i32) -> CommitPlan {
    CommitPlan {
        ack: None,
        viewport_dst: koke_geom::Size::new(w, h).expect("a valid size"),
    }
}

fn full(w: i32, h: i32) -> Vec<Rectangle<i32, BufferCoords>> {
    vec![Rectangle::new((0, 0).into(), (w, h).into())]
}

/// The host releases `id`, and the presenter learns of it.
fn release(presenter: &mut Presenter, id: HostBufferId) {
    presenter.host_mut().release(id);
    presenter.released(id);
}

/// The latest buffer commit: its buffer and damage.
fn last_commit(host: &FakeHostSurface) -> (HostBufferId, Vec<Rectangle<i32, BufferCoords>>) {
    host.requests()
        .iter()
        .rev()
        .find_map(|r| match r {
            HostRequest::Commit { id, damage, .. } => Some((*id, damage.clone())),
            _ => None,
        })
        .expect("a buffer commit")
}

/// The pixels of `buf` (XRGB8888) as read by an independent device, which waits for the
/// buffer's implicit write fence.
fn read_rgb(second: &SecondDevice, buf: &Dmabuf) -> Vec<Rgb> {
    read_back(second, buf)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|[b, g, r, _]| [*r, *g, *b])
        .collect()
}

/// Asserts that two images are equal, reporting the first differing pixel; the images of a
/// difference are written to the test's artifact directory.
fn assert_image(env: &GpuTestEnv, actual: &[Rgb], expected: &[Rgb], w: i32, what: &str) {
    if let Err(report) = check_image(actual, expected, w, what) {
        let dir = env.artifact_dir();
        write_failure_images(&dir, what, actual, expected, w);
        panic!("{report}; see {}", dir.display());
    }
}

/// Checks that two images are equal; on a difference, reports the first differing pixel.
fn check_image(actual: &[Rgb], expected: &[Rgb], w: i32, what: &str) -> Result<(), String> {
    assert_eq!(actual.len(), expected.len(), "{what}: image size");
    let differing: Vec<usize> = (0..actual.len())
        .filter(|&i| actual[i] != expected[i])
        .collect();
    let Some(&first) = differing.first() else {
        return Ok(());
    };
    let w = usize::try_from(w).expect("a positive width");
    Err(format!(
        "{what}: {} pixels differ; first at ({}, {}): {:?}, expected {:?}",
        differing.len(),
        first % w,
        first / w,
        actual[first],
        expected[first],
    ))
}

/// Writes the images of a difference, `w` pixels wide, to `dir`: `<what>-expected.ppm`,
/// `<what>-actual.ppm` and `<what>-diff.ppm` ([`diff_image`]), with `what` made a file name.
/// A failure to write is only reported.
fn write_failure_images(dir: &Path, what: &str, actual: &[Rgb], expected: &[Rgb], w: i32) {
    let width = u32::try_from(w).expect("a positive width");
    let image = |pixels: &[Rgb]| {
        let height = u32::try_from(pixels.len()).expect("a small image") / width;
        testing::image(width, height, Fourcc::Xrgb8888, |x, y| {
            let [r, g, b] = pixels[(y * width + x) as usize];
            [r, g, b, 255]
        })
    };
    let (expected, actual) = (image(expected), image(actual));
    let diff = diff_image(&expected, &actual);
    let name: String = what
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    for (suffix, img) in [
        ("expected", &expected),
        ("actual", &actual),
        ("diff", &diff),
    ] {
        let path = dir.join(format!("{name}-{suffix}.ppm"));
        if let Err(e) = write_ppm(&path, img) {
            eprintln!("{}: {e}", path.display());
        }
    }
}

/// L4: a difference is reported at its first pixel, and its images are the expected and
/// actual images and their difference, named after the check.
#[test]
fn a_differing_image_is_reported_with_its_diff() {
    let expected = [BLACK, [255, 0, 0]];
    assert_eq!(check_image(&expected, &expected, 2, "same"), Ok(()));
    let actual = [BLACK, [0, 255, 0]];
    let report = check_image(&actual, &expected, 2, "wrong").expect_err("a difference");
    assert!(
        report.contains("1 pixels differ; first at (1, 0)"),
        "{report}"
    );

    let dir = tempfile::tempdir().expect("a directory");
    write_failure_images(dir.path(), "script 1, frame 2", &actual, &expected, 2);
    for (name, pixels) in [
        ("expected", [0, 0, 0, 255, 0, 0]),
        ("actual", [0, 0, 0, 0, 255, 0]),
        ("diff", [0, 0, 0, 255, 255, 0]),
    ] {
        let path = dir.path().join(format!("script_1__frame_2-{name}.ppm"));
        let written = std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut ppm = b"P6\n2 1\n255\n".to_vec();
        ppm.extend(pixels);
        assert_eq!(written, ppm, "{name}");
    }
}

/// An opaque solid rectangle whose identity survives across frames.
#[derive(Clone, Debug)]
struct Part {
    id: Id,
    rect: Rectangle<i32, Physical>,
    commit: CommitCounter,
    rgb: Rgb,
}

impl Part {
    fn new(x: i32, y: i32, w: i32, h: i32, rgb: Rgb) -> Self {
        Self {
            id: Id::new(),
            rect: Rectangle::new((x, y).into(), (w, h).into()),
            commit: CommitCounter::default(),
            rgb,
        }
    }

    fn recolor(&mut self, rgb: Rgb) {
        self.rgb = rgb;
        self.commit.increment();
    }

    fn element(&self) -> SolidColorRenderElement {
        let c = |v: u8| f32::from(v) / 255.0;
        SolidColorRenderElement::new(
            self.id.clone(),
            self.rect,
            self.commit,
            Color32F::new(c(self.rgb[0]), c(self.rgb[1]), c(self.rgb[2]), 1.0),
            Kind::Unspecified,
        )
    }
}

/// The element list of `parts` (listed back to front), front to back as Smithay wants it.
fn elements(parts: &[Part]) -> Vec<SolidColorRenderElement> {
    parts.iter().rev().map(Part::element).collect()
}

/// The CPU image of `parts` (back to front) on the clear color: the full redraw.
fn paint(parts: &[Part], w: i32, h: i32) -> Vec<Rgb> {
    let mut px = vec![BLACK; usize::try_from(w * h).expect("a positive size")];
    for part in parts {
        let r = part.rect;
        for y in r.loc.y.max(0)..(r.loc.y + r.size.h).min(h) {
            for x in r.loc.x.max(0)..(r.loc.x + r.size.w).min(w) {
                px[usize::try_from(y * w + x).expect("inside the image")] = part.rgb;
            }
        }
    }
    px
}

/// A deterministic xorshift generator for the scripts.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: i32) -> i32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        i32::try_from(self.0 % u64::try_from(n).expect("a positive bound")).expect("below n")
    }

    fn rgb(&mut self) -> Rgb {
        // Any of the 7 non-black colors with channels 0 or 255.
        let bits = self.below(7) + 1;
        [0, 1, 2].map(|c| if (bits >> c) & 1 == 1 { 255 } else { 0 })
    }

    fn rect(&mut self) -> (i32, i32, i32, i32) {
        (
            self.below(W + 16) - 8,
            self.below(H + 16) - 8,
            self.below(40) + 4,
            self.below(30) + 4,
        )
    }
}

/// About 20 scripts of partial updates over a swapchain of three buffers in rotation (the
/// host holds the latest two): every presented frame, and the buffer shown after a skipped
/// frame, matches the full redraw (the GPU version of ADR-011's
/// `persistent_scene_plus_age_matches_full_redraw`).
#[test]
fn damage_tracker_over_3_slot_swapchain_matches_full_redraw() {
    let env = GpuTestEnv::new("damage_tracker_over_3_slot_swapchain_matches_full_redraw");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let output = output(W, H);

    for seed in 1..=20_u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut presenter = host_presenter(&env, &output);
        let mut scene = output_scene(&mut vk, W, H);
        let mut parts: Vec<Part> = (0..3)
            .map(|_| {
                let (x, y, w, h) = rng.rect();
                Part::new(x, y, w, h, rng.rgb())
            })
            .collect();
        let mut held = VecDeque::new();
        let mut slots = std::collections::HashSet::new();

        for frame in 0..12 {
            if frame > 0 {
                let i = usize::try_from(rng.below(i32::try_from(parts.len()).expect("few parts")))
                    .expect("an index");
                match rng.below(6) {
                    0 => {
                        let (x, y, _, _) = rng.rect();
                        parts[i].rect.loc = (x, y).into();
                    }
                    1 => {
                        let rgb = rng.rgb();
                        parts[i].recolor(rgb);
                    }
                    2 if parts.len() < 6 => {
                        let (x, y, w, h) = rng.rect();
                        let at =
                            usize::try_from(rng.below(i32::try_from(parts.len()).expect("few")))
                                .expect("an index");
                        parts.insert(at, Part::new(x, y, w, h, rng.rgb()));
                    }
                    3 if parts.len() > 1 => {
                        parts.remove(i);
                    }
                    4 => {
                        let (_, _, w, h) = rng.rect();
                        parts[i].rect.size = (w, h).into();
                    }
                    _ => {}
                }
            }
            let what = format!("script {seed}, frame {frame}");

            let outcome = {
                let mut view = vk.view(&mut scene);
                presenter
                    .present(&mut view, &elements(&parts), plan(W, H))
                    .unwrap_or_else(|e| panic!("{what}: {e}"))
            };
            if let PresentOutcome::Queued(..) = outcome {
                let (id, _) = last_commit(presenter.host());
                slots.insert(id);
                held.push_back(id);
                while held.len() > 2 {
                    release(&mut presenter, held.pop_front().expect("a held buffer"));
                }
            }

            let shown = presenter
                .host()
                .last_committed()
                .expect("a committed buffer")
                .clone();
            assert_image(
                &env,
                &read_rgb(&second, &shown),
                &paint(&parts, W, H),
                W,
                &what,
            );
        }
        assert!(
            slots.len() <= 3,
            "script {seed}: {} buffers in rotation",
            slots.len()
        );
    }
    drop(vk);
    env.finish();
}

/// After `invalidate_render_state` the next frame is drawn in full, even though the host
/// buffers and the scene hold other contents that the damage tracker does not know of.
#[test]
fn invalidate_render_state_forces_full_frame() {
    let env = GpuTestEnv::new("invalidate_render_state_forces_full_frame");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let output = output(W, H);
    let scene = output_scene(&mut vk, W, H);
    let mut state = NestedState::new(output, frame(W, H), scene, |output| {
        host_presenter(&env, output)
    });
    let empty = SceneSnapshot::default();

    let first = state
        .present(&mut vk, &empty, plan(W, H))
        .expect("the first frame");
    assert!(matches!(first, FrameOutcome::Queued { .. }), "{first:?}");
    let (id, damage) = last_commit(state.presenter_mut().host());
    assert_eq!(damage, full(W, H));
    release(state.presenter_mut(), id);

    // Another writer paints the free host buffer and the scene white, unknown to the
    // damage tracker.
    let target = state
        .presenter_mut()
        .host()
        .buffer(id)
        .expect("a live buffer")
        .clone();
    paint_white(&mut vk, state.scene_mut(), &target);
    let skipped = state
        .present(&mut vk, &empty, plan(W, H))
        .expect("an undamaged frame");
    assert!(matches!(skipped, FrameOutcome::Skipped), "{skipped:?}");
    let white = vec![[255; 3]; usize::try_from(W * H).expect("a positive size")];
    assert_image(
        &env,
        &read_rgb(&second, &target),
        &white,
        W,
        "the stale buffer",
    );

    state.invalidate_render_state(InvalidateReason::SessionResumed);
    let redrawn = state
        .present(&mut vk, &empty, plan(W, H))
        .expect("the invalidated frame");

    assert!(
        matches!(redrawn, FrameOutcome::Queued { .. }),
        "{redrawn:?}"
    );
    let (again, damage) = last_commit(state.presenter_mut().host());
    assert_eq!(again, id, "the free buffer is reused");
    assert_eq!(damage, full(W, H));
    assert_image(
        &env,
        &read_rgb(&second, &target),
        &paint(&[], W, H),
        W,
        "the invalidated frame",
    );
    drop(state);
    drop(vk);
    env.finish();
}

/// A scene that forgot its contents without the rest of the render state (a missed
/// invalidation) makes the partial frame fail with `IncompleteSceneRepair` before
/// anything is submitted; the render state invalidates itself on that render error, and
/// the next frame redraws everything.
#[test]
fn incomplete_scene_repair_then_recovers() {
    let env = GpuTestEnv::new("incomplete_scene_repair_then_recovers");
    let second = env.second_device();
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let window = fixture
        .state()
        .windows()
        .iter()
        .map(|(_, record)| record.window().clone())
        .next()
        .expect("one window");
    let snapshot = |x: f64, y: f64| SceneSnapshot {
        windows: vec![SceneWindow {
            window: window.clone(),
            loc: Point::new(x, y),
            decoration: None,
            visual: None,
            layer: None,
            crossfade: None,
        }],
        ..SceneSnapshot::default()
    };
    let mut vk = renderer(&env);
    let output = output(W, H);
    let scene = output_scene(&mut vk, W, H);
    let mut state = NestedState::new(output, frame(W, H), scene, |output| {
        host_presenter(&env, output)
    });

    let first = state
        .present(&mut vk, &snapshot(0.0, 0.0), plan(W, H))
        .expect("the first frame");
    assert!(matches!(first, FrameOutcome::Queued { .. }), "{first:?}");
    let (id, _) = last_commit(state.presenter_mut().host());
    release(state.presenter_mut(), id);
    let commits = state.presenter_mut().host().requests().len();
    let epoch = state.epoch();

    // The free host buffer and the scene become white behind the render state's back, so
    // only a full redraw shows the expected image.
    let target = state
        .presenter_mut()
        .host()
        .buffer(id)
        .expect("a live buffer")
        .clone();
    paint_white(&mut vk, state.scene_mut(), &target);
    let white = vec![[255; 3]; usize::try_from(W * H).expect("a positive size")];
    assert_image(
        &env,
        &read_rgb(&second, &target),
        &white,
        W,
        "the stale buffer",
    );
    crate::output::OutputSceneOps::invalidate(state.scene_mut());
    let err = state
        .present(&mut vk, &snapshot(8.0, 4.0), plan(W, H))
        .expect_err("a partial frame over an unknown scene");

    let PresentError::Render(e) = &err.error else {
        panic!("a render error: {:?}", err.error);
    };
    assert!(
        matches!(
            e.downcast_ref::<damage::Error<VkSmithayError>>(),
            Some(damage::Error::Rendering(
                VkSmithayError::IncompleteSceneRepair
            ))
        ),
        "{e}"
    );
    assert_eq!(
        state.presenter_mut().host().requests().len(),
        commits,
        "nothing reached the host"
    );
    assert_eq!(
        state.epoch().get(),
        epoch.get() + 1,
        "the render error invalidated"
    );

    let recovered = state
        .present(&mut vk, &snapshot(8.0, 4.0), plan(W, H))
        .expect("the recovering frame");
    assert!(
        matches!(recovered, FrameOutcome::Queued { .. }),
        "{recovered:?}"
    );
    let (again, damage) = last_commit(state.presenter_mut().host());
    assert_eq!(again, id, "the painted buffer is reused");
    assert_eq!(damage, full(W, H));
    // The test client's shm buffer is transparent black, so the frame is the clear color
    // everywhere: nothing of the white is left.
    assert_image(
        &env,
        &read_rgb(&second, &target),
        &paint(&[], W, H),
        W,
        "recovered",
    );
    drop(target);
    // The window's surface state caches the adapter's textures: release every handle to it,
    // and let the server process the disconnect so the surface data is dropped, before the
    // device is checked.
    drop(state);
    drop(window);
    drop(client);
    fixture
        .settle(&mut [])
        .expect("the disconnect is processed");
    drop(fixture);
    drop(vk);
    env.finish();
}

/// The presenter on the real GPU: registration once per buffer, full then partial damage,
/// the drawn pixels, a resize, and the census and fds back to the baseline after churn.
#[test]
fn nested_presenter_real_gpu_fake_host() {
    let mut env = GpuTestEnv::new("nested_presenter_real_gpu_fake_host");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let output = output(W, H);
    let mut presenter = host_presenter(&env, &output);
    let mut scene = output_scene(&mut vk, W, H);
    cycle(&mut env, &mut vk, &mut scene, &mut presenter, W, H);
    // Warm up the reading device too: it keeps its latest completion fence.
    let warm = presenter
        .host()
        .last_committed()
        .expect("a committed buffer")
        .clone();
    read_rgb(&second, &warm);
    drop(warm);
    let baseline = env.baseline();

    let mut part = Part::new(8, 8, 16, 16, [255, 0, 0]);
    let outcome = present_parts(&mut vk, &mut scene, &mut presenter, &[part.clone()], W, H);
    assert!(matches!(outcome, PresentOutcome::Queued(..)), "{outcome:?}");
    let (id, _) = last_commit(presenter.host());
    release(&mut presenter, id);
    part.recolor([0, 255, 0]);
    present_parts(&mut vk, &mut scene, &mut presenter, &[part.clone()], W, H);
    let (again, damage) = last_commit(presenter.host());
    assert_eq!(again, id, "the released buffer is reused with age 1");
    assert_eq!(damage, [Rectangle::new((8, 8).into(), (16, 16).into())]);
    let shown = presenter
        .host()
        .buffer(again)
        .expect("a live buffer")
        .clone();
    assert_image(
        &env,
        &read_rgb(&second, &shown),
        &paint(&[part.clone()], W, H),
        W,
        "partial frame",
    );
    // A clone of a host buffer keeps its render-target cache entry alive.
    drop(shown);
    release(&mut presenter, again);
    let expected_mod = host_modifier(&env);
    let registrations = presenter
        .host()
        .requests()
        .iter()
        .filter(
            |r| matches!(r, HostRequest::Register { modifier, .. } if *modifier == expected_mod),
        )
        .count();
    assert_eq!(
        registrations, 3,
        "each of the three buffers is registered once"
    );

    let (w2, h2) = (64, 48);
    set_mode(&output, w2, h2);
    let mut small = output_scene(&mut vk, w2, h2);
    present_parts(&mut vk, &mut small, &mut presenter, &[part.clone()], w2, h2);
    let (resized, damage) = last_commit(presenter.host());
    assert_eq!(damage, full(w2, h2));
    let shown = presenter
        .host()
        .buffer(resized)
        .expect("a live buffer")
        .clone();
    assert_eq!(shown.size(), (w2, h2).into());
    assert_image(
        &env,
        &read_rgb(&second, &shown),
        &paint(&[part], w2, h2),
        w2,
        "resized frame",
    );
    drop(shown);
    release(&mut presenter, resized);
    for _ in 0..10 {
        cycle(&mut env, &mut vk, &mut small, &mut presenter, w2, h2);
    }

    set_mode(&output, W, H);
    drop(small);
    cycle(&mut env, &mut vk, &mut scene, &mut presenter, W, H);
    vk.sweep_caches();
    env.assert_back_to(&baseline);
    drop(presenter);
    drop(scene);
    drop(vk);
    env.finish();
}

/// Presents `parts` (back to front) on a `w`x`h` output.
fn present_parts(
    vk: &mut VkRenderer,
    scene: &mut OutputScene,
    presenter: &mut Presenter,
    parts: &[Part],
    w: i32,
    h: i32,
) -> PresentOutcome {
    let mut view = vk.view(scene);
    presenter
        .present(&mut view, &elements(parts), plan(w, h))
        .expect("a successful present")
}

/// Three frames with the host holding up to three buffers, then every buffer released and
/// the GPU waited for (the submit slots are few; a host would pace the frames).
fn cycle(
    env: &mut GpuTestEnv,
    vk: &mut VkRenderer,
    scene: &mut OutputScene,
    presenter: &mut Presenter,
    w: i32,
    h: i32,
) {
    let mut held = Vec::new();
    for i in 0..3 {
        let part = Part::new(i, i, 8, 8, [255, 0, 0]);
        present_parts(vk, scene, presenter, &[part], w, h);
        held.push(last_commit(presenter.host()).0);
    }
    for id in held {
        release(presenter, id);
    }
    env.settle();
}

/// The output frame of a `w`x`h` output at scale 1.
fn frame(w: i32, h: i32) -> OutputFrame {
    OutputFrame::new(
        Point::new(0, 0),
        koke_geom::Size::new(w, h).expect("a valid size"),
        Scale120::from_wire(120).expect("a valid scale"),
        GeomTransform::Normal,
    )
    .expect("a valid output frame")
}

/// Paints `target` and `scene` white with a damage tracker of its own.
fn paint_white(vk: &mut VkRenderer, scene: &mut OutputScene, target: &Dmabuf) {
    let mut tracker = OutputDamageTracker::new((W, H), 1.0, Transform::Normal);
    let white = SolidColorRenderElement::new(
        Id::new(),
        Rectangle::from_size((W, H).into()),
        CommitCounter::default(),
        Color32F::new(1.0, 1.0, 1.0, 1.0),
        Kind::Unspecified,
    );
    let mut view = vk.view(scene);
    let mut dmabuf = target.clone();
    let mut fb = view.bind(&mut dmabuf).expect("bind the host buffer");
    tracker
        .render_output(&mut view, &mut fb, 0, &[white], CLEAR)
        .expect("paint the buffer white");
}
