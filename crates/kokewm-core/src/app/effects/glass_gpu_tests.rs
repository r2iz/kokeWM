// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 (m6-plan U8 and its notes; C-45; feature `gpu-tests`, through `scripts/check-gpu.sh`):
//! the decorations' glasses through the app's render path on the GPU, the scene prepared as
//! the runtime prepares it (`State::paint_ui_decorations`: the output frame's
//! `AeroFrame`, each window's cover) and each frame handed back as the backends hand it
//! (`State::aero_frame_done`):
//!
//! - a glass under a translucent client blurs what lies behind the window, as the CPU
//!   reference of the same scene does, and over an opaque (alpha-less) client it is the frame
//!   alone,
//! - `kokectl effects status` (the IPC's answer) tells the glasses drawn,
//! - a closed window's glass is let go of at the output's next frames (its blur's image goes),
//! - a glass past the output's blur area draws the blur it kept, and blurs again in turn once
//!   something under it changed, the output then going idle (judgment-log 134),
//! - while fx draws a window mapped (scaled and moved by a zoom, faded by its opacity, moved by
//!   grid's crossfade) its glass blurs where fx draws the window, at the window's alpha, as the
//!   CPU reference of the same frame does, and a window fx turns keeps its tint alone
//!   (judgment-log 136),
//! - a closing window's glass blurs under its ghost where fx draws the ghost, at its alpha, as
//!   the CPU reference of the same frame does, and goes with it (judgment-log 139).

mod client_glass;

use std::time::Duration;

use koke_anim::Curve;
use koke_geom::{GlobalLogical, Rect};
use koke_ipc::reply::{self, Effects};
use koke_ipc::{Request, Response};
use koke_render::EncodeDamage;
use koke_render::reference::{Image8, Image10, RefTexture, Tolerance, compare_10bit};
use koke_resource::census::Census;
use koke_time::{Clock as _, MonoTime};
use koke_ui::Color;
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::Texture as _;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::utils::Transform;
use wayland_client::protocol::wl_shm;

use crate::app::State;
use crate::app::clock::MonotonicClock;
use crate::app::deferred::AppData;
use crate::app::gpu_tests::assert_matches;
use crate::app::ipc::{IpcTarget, answer};
use crate::app::output_change::{OutputChange, OutputChangeError, PowerChange};
use crate::app::policy::bridge::Effect;
use crate::app::policy::images::{ImageBudget, ImageStore};
use crate::app::services::RestartError;
use crate::app::supervisor::{ServiceId, SupervisorError};
use crate::app::transitions::{
    Animation, AnimationCurve, AnimationEffect, TransitionChoice as Choice, TransitionTarget,
};
use crate::app::ui::paint::decorations::{UiPaint, UiShows};
use crate::app::ui::paint::frames::{AtRest, attach};
use crate::app::ui::paint::images::ImageCopy;
use crate::app::ui::paint::testing::RecordingStore;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::text_cache::testing::library;
use crate::app::windows::fx_gpu_tests::{Frames, fixture as seeded_fixture};
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::SceneSnapshot;
use crate::fx::{EffectKind, EffectParams, TransitionChoice, TransitionSpec};
use crate::testkit::client::{ClientToplevel, DecorationMode, ShmContents, TestClient};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::recording::{RecordingFramebuffer, RecordingRenderer, RecordingTexture};
use crate::vk_smithay::frame::aero::reference_of_in;
use crate::vk_smithay::testing;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);

/// The output: 256 × 160 at scale 1.
const OUTPUT: (i32, i32) = (256, 160);

/// The background: a red window on the left half, a blue one on the right (sizes apart, so
/// that the reference tells their textures apart).
const RED: (i32, i32) = (130, 160);
const BLUE: (i32, i32) = (126, 160);
/// The decorated window in front, across their edge, and where its frame (its decoration's
/// box) goes.
const FRONT: (i32, i32) = (120, 80);
const FRONT_AT: (f64, f64) = (68.0, 30.0);

/// Moves window `id`'s frame to `at`, at its size, as a policy's place command does.
fn place(gpu: &mut GpuFixture, id: WindowId, at: (f64, f64)) {
    let state = gpu.fixture().state_mut();
    let rect = state.windows().rect(id).expect("a frame");
    let to = koke_geom::Rect::new(koke_geom::Point::new(at.0, at.1), rect.size()).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(id, to)));
}

/// Maps a toplevel of `contents` at `at`, decorated by kokeWM if `decorated`, filled with
/// `pixel` (its B, G, R and A bytes) if any; its id.
fn map(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    contents: ShmContents,
    pixel: Option<[u8; 4]>,
    at: (f64, f64),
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
        .ack_configure_and_attach_shm(toplevel, contents)
        .expect("mapped");
    if let Some(pixel) = pixel {
        client
            .fill(toplevel, pixel, [0, 0, 4096, 4096])
            .expect("filled");
    }
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    let id = gpu
        .fixture()
        .state()
        .windows()
        .focus()
        .expect("the new window");
    place(gpu, id, at);
    (toplevel, id)
}

/// A scene of glass: the red and blue background and, across their edge, a window of
/// `front` decorated with a glass (radius 6, a light tint, unless [`GlassScene::clear_on`]),
/// its decoration published.
struct GlassScene {
    gpu: GpuFixture,
    client: TestClient,
    front: (ClientToplevel, WindowId),
    revision: UiSceneRevision,
}

impl GlassScene {
    fn new(test: &str, front: ShmContents) -> Self {
        Self::on(GpuFixture::new(test), front)
    }

    /// The scene on `gpu`'s output.
    fn on(gpu: GpuFixture, front: ShmContents) -> Self {
        Self::decorated(gpu, front, |size| {
            super::glass_tests::glass_decoration(size, 6.0, None, None)
        })
    }

    /// The scene on `gpu`'s output, its window's glass clear (no tint): what the window shows
    /// over its translucent client is its blur alone, at its alpha.
    fn clear_on(gpu: GpuFixture, front: ShmContents) -> Self {
        Self::decorated(gpu, front, |size| {
            super::glass_tests::tinted_glass_decoration(size, 6.0, Color(0), None, None)
        })
    }

    /// The scene on `gpu`'s output, its window decorated by `decoration` of its size.
    fn decorated(
        mut gpu: GpuFixture,
        front: ShmContents,
        decoration: impl Fn((u32, u32)) -> UiSceneRevision,
    ) -> Self {
        gpu.set_output(OUTPUT.0, OUTPUT.1, koke_geom::Scale120::ONE);
        let mut client = gpu.fixture().connect().expect("a client");
        let white = |(width, height)| ShmContents::White { width, height };
        map(
            &mut gpu,
            &mut client,
            white(RED),
            Some([0x20, 0x20, 0xE0, 0xFF]),
            (0.0, 0.0),
            false,
        );
        map(
            &mut gpu,
            &mut client,
            white(BLUE),
            Some([0xE0, 0x60, 0x10, 0xFF]),
            (f64::from(RED.0), 0.0),
            false,
        );
        let front = map(&mut gpu, &mut client, front, None, FRONT_AT, true);
        let size = gpu
            .fixture()
            .state()
            .windows()
            .get(front.1)
            .expect("the window")
            .window()
            .geometry()
            .size;
        let revision = decoration((size.w as u32, size.h as u32));
        gpu.fixture()
            .state_mut()
            .ui_paint
            .published(front.1, Some(UiShows::Decoration(revision.clone())));
        Self {
            gpu,
            client,
            front,
            revision,
        }
    }

    /// The CPU reference of the output's frame now: the same scene, its decoration's pieces
    /// made for the recording renderer as the runtime makes them (the output frame's glasses
    /// and covers), recorded through a fresh damage tracker and drawn as the adapter would,
    /// the clients' textures as their buffers hold them.
    fn reference(&mut self, front: impl Fn(u32, u32) -> [u8; 4]) -> Image8 {
        let id = self.gpu.fixture().output_id();
        let scene = self.gpu.fixture().state_mut().scene_for(id);
        self.reference_frame(scene, front, DrmFourcc::Xrgb8888)
            .finish(&EncodeDamage::Full, None)
    }

    /// [`Self::reference`] of the frame for `target` (fx's looks sampled then, as the
    /// presented frame's), its window's client transparent. The crossfades of `drawn` (the
    /// scene the GPU drew: their layers named for its frame) are given to the same windows;
    /// their images are transparent, as the client's contents are.
    fn reference_at(&mut self, target: MonoTime, drawn: Option<&SceneSnapshot>) -> Image8 {
        let id = self.gpu.fixture().output_id();
        let mut scene = self.gpu.fixture().state_mut().scene_at(id, target);
        if let Some(drawn) = drawn {
            for w in &mut scene.windows {
                w.crossfade = drawn
                    .windows
                    .iter()
                    .find(|d| d.window == w.window)
                    .and_then(|d| d.crossfade.clone());
            }
        }
        self.reference_frame(scene, |_, _| [0; 4], DrmFourcc::Xrgb8888)
            .finish(&EncodeDamage::Full, None)
    }

    /// [`Self::reference`] of a 10-bit output, encoded with `plan`.
    fn reference_10bit(
        &mut self,
        front: impl Fn(u32, u32) -> [u8; 4],
        plan: &koke_color::EncodePlan,
    ) -> Image10 {
        let id = self.gpu.fixture().output_id();
        let scene = self.gpu.fixture().state_mut().scene_for(id);
        let format = self.gpu.output_format().unwrap_or(DrmFourcc::Xrgb2101010);
        self.reference_frame(scene, front, format)
            .finish_10bit(plan, &EncodeDamage::Full, None)
    }

    /// The reference's frame of `scene` on a target of `format`, not finished. The images its
    /// crossfades sample are transparent, at the sizes the GPU's renderer has them.
    fn reference_frame(
        &mut self,
        scene: SceneSnapshot,
        front: impl Fn(u32, u32) -> [u8; 4],
        format: DrmFourcc,
    ) -> koke_render::reference::RefFrame {
        self.reference_frame_with(scene, front, format, |_, _| [0; 4])
    }

    /// [`Self::reference_frame`], the images its ghosts draw painted by `ghost` (in their
    /// pixels, from their corner), at the sizes the GPU's renderer has them.
    fn reference_frame_with(
        &mut self,
        mut scene: SceneSnapshot,
        front: impl Fn(u32, u32) -> [u8; 4],
        format: DrmFourcc,
        ghost: impl Fn(u32, u32) -> [u8; 4],
    ) -> koke_render::reference::RefFrame {
        let gpu = &mut self.gpu;
        let frame = gpu.frame();
        let id = gpu.fixture().output_id();
        let census = Census::default();
        let mut paint: UiPaint<RecordingTexture> = UiPaint::new(&census, library());
        paint.published(
            self.front.1,
            Some(UiShows::Decoration(self.revision.clone())),
        );
        let mut images: ImageStore<ImageCopy<RecordingTexture>> =
            ImageStore::new(&census, ImageBudget::PLAN);
        let store = RecordingStore::default();
        let size = frame.physical_size();
        let mut aero = gpu.fixture().state_mut().glass_frame(
            id,
            (size.w(), size.h()).into(),
            crate::elements::ui::aero::BackdropTable::default(),
        );
        attach(
            &mut paint,
            &mut images,
            &store,
            id,
            &frame,
            &mut scene,
            &AtRest,
            Some(&mut aero),
        );
        let mut recording = RecordingRenderer::new();
        let vk = gpu.renderer();
        let sampled: Vec<u64> = scene
            .windows
            .iter()
            .filter_map(|w| w.crossfade.as_ref())
            .flat_map(|c| std::iter::once(c.old.key).chain(c.new.as_ref().map(|n| n.key)))
            .map(|key| {
                let size = vk
                    .borrow()
                    .snapshot_texture(key)
                    .expect("the renderer resolves the scene's image")
                    .size();
                recording.add_snapshot(key, size).id()
            })
            .collect();
        let ghosts: Vec<u64> = scene
            .ghosts
            .iter()
            .map(|g| {
                let size = vk
                    .borrow()
                    .snapshot_texture(g.key)
                    .expect("the renderer resolves the scene's ghost")
                    .size();
                recording.add_snapshot(g.key, size).id()
            })
            .collect();
        let placed = output_elements(&mut recording, &scene, &frame, &mut OverlayCache::new())
            .expect("the elements");
        assert!(placed.unplaced.is_empty(), "{:?}", placed.unplaced);
        let (w, h) = (frame.mode_size().w(), frame.mode_size().h());
        let mut framebuffer = RecordingFramebuffer::new((w, h).into());
        let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
        tracker
            .render_output(&mut recording, &mut framebuffer, 0, &placed.elements, CLEAR)
            .expect("the recording renderer does not fail");
        let recorded = recording.frames().last().expect("a recorded frame").clone();
        let texture = |t: &RecordingTexture| {
            let s = t.size();
            let (tw, th) = (s.w as u32, s.h as u32);
            let image = match (s.w, s.h) {
                _ if sampled.contains(&t.id()) => {
                    testing::image(tw, th, DrmFourcc::Argb8888, |_, _| [0; 4])
                }
                _ if ghosts.contains(&t.id()) => {
                    testing::image(tw, th, DrmFourcc::Argb8888, &ghost)
                }
                RED => testing::image(tw, th, DrmFourcc::Argb8888, |_, _| [0xE0, 0x20, 0x20, 0xFF]),
                BLUE => {
                    testing::image(tw, th, DrmFourcc::Argb8888, |_, _| [0x10, 0x60, 0xE0, 0xFF])
                }
                _ => testing::image(tw, th, DrmFourcc::Argb8888, &front),
            };
            RefTexture { image }
        };
        reference_of_in(&recorded, texture, format)
    }

    /// Presents a frame and reads it back.
    fn frame(&mut self) -> Image8 {
        assert!(self.gpu.present(), "a frame");
        self.gpu.read_output()
    }

    /// Presents the frame for `target` (its presentation time, which fx samples) and reads it
    /// back.
    fn frame_at(&mut self, target: MonoTime) -> Image8 {
        assert!(self.gpu.present_at(target), "a frame");
        self.gpu.read_output()
    }

    /// Where fx draws the window in the frame for `target`, and at what alpha (`None`: fx
    /// draws it as it is).
    fn drawn_at(&mut self, target: MonoTime) -> Option<(Rect<f64, GlobalLogical>, f64)> {
        let id = self.gpu.fixture().output_id();
        let scene = self.gpu.fixture().state_mut().scene_at(id, target);
        self.drawn_in(&scene)
    }

    /// Where fx draws the window in `scene`, and at what alpha (`None`: as it is).
    fn drawn_in(&mut self, scene: &SceneSnapshot) -> Option<(Rect<f64, GlobalLogical>, f64)> {
        let window = self
            .gpu
            .fixture()
            .state()
            .windows()
            .get(self.front.1)
            .expect("the window")
            .window()
            .clone();
        scene
            .windows
            .iter()
            .find(|w| w.window == window)
            .expect("the window in the scene")
            .visual
            .as_ref()
            .map(|v| (v.drawn, v.alpha))
    }

    /// Where the window's frame rests.
    fn rest(&mut self) -> Rect<f64, GlobalLogical> {
        self.gpu
            .fixture()
            .state()
            .windows()
            .rect(self.front.1)
            .expect("its frame")
    }

    /// The output's glasses that blurred mapped with their windows in its latest frame
    /// (`kokectl effects status`'s `mapped`).
    fn mapped_now(&mut self) -> u64 {
        let output = self.gpu.fixture().output_id();
        self.gpu
            .fixture()
            .state()
            .blur_status()
            .into_iter()
            .find(|(o, _)| *o == output)
            .map_or(0, |(_, s)| s.mapped.latest)
    }

    /// Ends the test: the client goes, the fixture settles.
    fn finish(mut self) {
        self.client
            .destroy_toplevel(self.front.0)
            .expect("destroyed");
        self.gpu
            .fixture()
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
        drop(self.client);
        self.gpu.fixture().settle(&mut []).expect("settled");
        self.gpu.settle();
        self.gpu.finish();
    }
}

/// C-45 `aero_glass_under_a_translucent_client` through the app: the window's client is
/// transparent, so its pixels show the glass, which blurs the red and blue edge behind the
/// window as the CPU reference blurs it; the edge stays sharp away from the window.
#[test]
fn a_glass_under_a_translucent_client_blurs_through_the_app() {
    let mut s = GlassScene::new(
        "a_glass_under_a_translucent_client_blurs_through_the_app",
        ShmContents::Sparse {
            width: FRONT.0,
            height: FRONT.1,
            stride: FRONT.0 * 4,
        },
    );
    let actual = s.frame();
    let expected = s.reference(|_, _| [0; 4]);
    assert_matches(
        &mut s.gpu,
        "glass-translucent",
        &expected,
        &actual,
        Tolerance::FILTERED,
    );
    // Under the client (its frame at FRONT_AT, the client 24 below and 6 right of it), at
    // the edge, red and blue mix (blurred); above the window the edge is sharp.
    let edge = RED.0 as u32;
    let [r, _, b, _] = actual.rgba(edge, 110);
    assert!(r > 0x40 && b > 0x40, "blurred: {r} {b}");
    let [lr, _, lb, _] = actual.rgba(edge - 1, 20);
    let [rr, _, rb, _] = actual.rgba(edge, 20);
    assert!(lr > 0xC0 && lb < 0x40, "sharp: {lr} {lb}");
    assert!(rr < 0x40 && rb > 0xC0, "sharp: {rr} {rb}");
    s.finish();
}

/// C-44 and C-45 on an HDR output through the app (J-4444): the same glass under a
/// translucent client, the output's frames encoded with HDR10's PQ plan into 10-bit host
/// buffers, is the CPU reference's same scene encoded with that plan (within 2 codes, as
/// koke-render's blur L3 on HDR), and blurs the edge under the client.
#[test]
fn a_glass_under_a_translucent_client_blurs_through_the_app_on_hdr() {
    let name = "a_glass_under_a_translucent_client_blurs_through_the_app_on_hdr";
    let mut gpu = GpuFixture::ten_bit(name);
    let hdr = hdr10();
    gpu.next_output_color(&hdr);
    let mut s = GlassScene::on(
        gpu,
        ShmContents::Sparse {
            width: FRONT.0,
            height: FRONT.1,
            stride: FRONT.0 * 4,
        },
    );
    assert!(s.gpu.present(), "a frame");
    let actual = s.gpu.read_output_10bit();
    let expected = s.reference_10bit(|_, _| [0; 4], &hdr.encode_plan());
    if let Err(diff) = compare_10bit(&expected, &actual, 2) {
        let dir = s.gpu.env().artifact_dir();
        let _ = std::fs::write(dir.join("glass-hdr-diff.txt"), format!("{diff:?}"));
        panic!("the HDR glass differs from the reference: {diff:?}");
    }
    let edge = RED.0 as u32;
    let [r, _, b, _] = actual.rgba(edge, 110);
    let [lr, _, lb, _] = actual.rgba(edge - 1, 20);
    assert!(r > lb && b > lb, "blurred under the client: {r} {b}");
    assert!(lr > lb, "sharp above the window: {lr} {lb}");
    s.finish();
}

/// HDR10 with SDR white at 203 cd/m² (the effects' tests' output).
fn hdr10() -> koke_color::OutputColor {
    let nits = |v| koke_color::Nits::new(v).expect("a luminance");
    koke_color::OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: koke_color::DisplayLuminance {
            peak: nits(1107.1),
            max_frame_average: nits(972.2),
            min: nits(0.1064),
        },
    }
}

/// Over an opaque client (alpha-less: XRGB) the glass is the frame alone, through the app:
/// the frame matches the reference, and the client shows as it is.
#[test]
fn over_an_opaque_client_the_glass_is_the_frame_alone_through_the_app() {
    let mut s = GlassScene::new(
        "over_an_opaque_client_the_glass_is_the_frame_alone_through_the_app",
        ShmContents::PatternIn(wl_shm::Format::Xrgb8888),
    );
    let actual = s.frame();
    // XRGB8888's B, G, R bytes from the pattern's rows of PATTERN_STRIDE bytes.
    let pattern = |x: u32, y: u32| {
        use crate::testkit::client::{PATTERN_OFFSET, PATTERN_STRIDE, pattern_byte};
        let i = PATTERN_OFFSET as usize + y as usize * PATTERN_STRIDE as usize + x as usize * 4;
        [
            pattern_byte(i + 2),
            pattern_byte(i + 1),
            pattern_byte(i),
            0xFF,
        ]
    };
    let expected = s.reference(pattern);
    assert_matches(
        &mut s.gpu,
        "glass-opaque",
        &expected,
        &actual,
        Tolerance::FILTERED,
    );
    s.finish();
}

/// The IPC's view of the tests' state: `effects status` asks for nothing a backend does.
struct Asks<'a>(&'a mut State);

impl AppData for Asks<'_> {
    fn state_mut(&mut self) -> &mut State {
        self.0
    }
}

impl IpcTarget for Asks<'_> {
    fn change_output(&mut self, _change: &OutputChange) -> Result<(), OutputChangeError> {
        Err(OutputChangeError::Unsupported)
    }

    fn power_outputs(&mut self, _change: &PowerChange) -> Result<(), OutputChangeError> {
        Err(OutputChangeError::Unsupported)
    }

    fn restart_service(&mut self, svc: ServiceId) -> Result<(), RestartError> {
        Err(SupervisorError::Unknown(svc).into())
    }
}

/// `kokectl effects status` tells the output's glasses drawn on the GPU: its blur enabled,
/// blurred at least once in a batch.
#[test]
fn effects_status_tells_the_glass_drawn() {
    let mut s = GlassScene::new(
        "effects_status_tells_the_glass_drawn",
        ShmContents::Sparse {
            width: FRONT.0,
            height: FRONT.1,
            stride: FRONT.0 * 4,
        },
    );
    s.frame();
    let status = |s: &mut GlassScene| -> Effects {
        let mut asks = Asks(s.gpu.fixture().state_mut());
        match answer(&mut asks, Request::EffectsStatus) {
            Response::Ok(value) => reply::decode(value).expect("effects status"),
            other => panic!("{other:?}"),
        }
    };
    let told = status(&mut s);
    assert_eq!(told.blur.len(), 1, "{:?}", told.blur);
    assert_eq!(told.blur[0].state, "enabled");
    assert!(told.blur[0].blurs >= 1, "{:?}", told.blur[0]);
    assert!(told.blur[0].batches >= 1, "{:?}", told.blur[0]);
    s.finish();
}

/// A closed window's glass is let go of at its output's next frame, through the app: the
/// loop's look at the windows (`State::run_ui_paint`) finds its glass gone, and the frame
/// after it hands it to the output's scene to forget (koke-render's `Backdrops::forget_glass`;
/// the cache would keep it until 256 other glasses were drawn).
#[test]
fn a_closed_window_s_glass_is_let_go_of() {
    let mut s = GlassScene::new(
        "a_closed_window_s_glass_is_let_go_of",
        ShmContents::Sparse {
            width: FRONT.0,
            height: FRONT.1,
            stride: FRONT.0 * 4,
        },
    );
    s.frame();
    let output = s.gpu.fixture().output_id();
    let to_forget = |s: &mut GlassScene| s.gpu.fixture().state().effects.glasses_to_forget(output);
    let run_ui_paint = |s: &mut GlassScene| {
        let renderer = s.gpu.renderer();
        s.gpu
            .fixture()
            .state_mut()
            .run_ui_paint(&mut *renderer.borrow_mut());
    };
    run_ui_paint(&mut s);
    assert_eq!(to_forget(&mut s), 0, "the window is there");

    s.client.destroy_toplevel(s.front.0).expect("destroyed");
    s.gpu
        .fixture()
        .roundtrip(&mut s.client)
        .expect("a roundtrip");
    run_ui_paint(&mut s);
    assert!(to_forget(&mut s) >= 1, "its glass is to be forgotten");
    s.gpu.present();
    s.gpu.release_host_buffers();
    assert_eq!(to_forget(&mut s), 0, "the frame forgot it");
    drop(s.client);
    s.gpu.fixture().settle(&mut []).expect("settled");
    s.gpu.settle();
    s.gpu.finish();
}

/// Judgment-log 134 (J-10060): a glass past its output's blur area keeps its blur and blurs
/// again in turn, through the app. Over a red background on the 256 × 160 output (a blur area
/// of 81,920 px), three windows' glasses of radius 4: the lowest's covers the output (40,960
/// px), the middle one's (at the top left) and the front one's (on the right) read more than
/// the 40,960 left after them, so the lowest's is past the area, but it can blur after the
/// front one's. A corner at the bottom left lies under the lowest's glass alone.
///
/// - The lowest's glass, which has no blur at first, blurs again within the attempts its
///   wait takes and one more; once each glass so made stale blurred again, no redraw is asked.
/// - Its client changes in the corner (above its glass alone): the frame draws its kept blur
///   there (`GlassStats::kept` grows), and no blur runs.
/// - The background changes in the corner (under its glass alone): its kept blur is drawn
///   again, though stale (the glasses above it blur anew: Smithay damages all of a glass it
///   asks to capture); it is stale and the output is asked to draw again; within the
///   attempts its wait takes and two more it blurs again, and then no redraw is asked.
#[test]
fn a_glass_past_the_area_keeps_its_blur_and_is_refreshed_through_the_app() {
    use super::kept::REFRESH_AFTER_FRAMES;
    const LOWEST: (i32, i32) = (256, 160);
    const MIDDLE: (i32, i32) = (150, 70);
    const IN_FRONT: (i32, i32) = (150, 130);
    /// The corner: what changes, in the lowest window's client (its frame at the output's
    /// corner, the client 24 below and 6 right of it) and in the background.
    const IN_CLIENT: [i32; 4] = [4, 106, 40, 20];
    const IN_BACKGROUND: [i32; 4] = [10, 130, 40, 20];
    let mut gpu =
        GpuFixture::new("a_glass_past_the_area_keeps_its_blur_and_is_refreshed_through_the_app");
    gpu.set_output(OUTPUT.0, OUTPUT.1, koke_geom::Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let (background, _) = map(
        &mut gpu,
        &mut client,
        ShmContents::White {
            width: OUTPUT.0,
            height: OUTPUT.1,
        },
        Some([0x20, 0x20, 0xE0, 0xFF]),
        (0.0, 0.0),
        false,
    );
    let sparse = |(width, height): (i32, i32)| ShmContents::Sparse {
        width,
        height,
        stride: width * 4,
    };
    let windows: Vec<(ClientToplevel, WindowId)> = [
        (LOWEST, (0.0, 0.0)),
        (MIDDLE, (0.0, 0.0)),
        (IN_FRONT, (100.0, 0.0)),
    ]
    .into_iter()
    .map(|(size, at)| map(&mut gpu, &mut client, sparse(size), None, at, true))
    .collect();
    for &(_, id) in &windows {
        let size = gpu
            .fixture()
            .state()
            .windows()
            .get(id)
            .expect("the window")
            .window()
            .geometry()
            .size;
        let revision =
            super::glass_tests::glass_decoration((size.w as u32, size.h as u32), 4.0, None, None);
        gpu.fixture()
            .state_mut()
            .ui_paint
            .published(id, Some(UiShows::Decoration(revision)));
    }
    let output = gpu.fixture().output_id();
    let stale_ids = |gpu: &GpuFixture| -> Vec<u64> {
        gpu.stale_glasses()
            .into_iter()
            .map(|(id, _)| id.0)
            .collect()
    };
    // A frame: whether the output asks for its next frame for a stale glass (as a window in
    // motion does: `State::output_animating`), and the glasses' counts after it.
    let present = |gpu: &mut GpuFixture| -> (bool, koke_render::GlassStats) {
        gpu.present();
        gpu.release_host_buffers();
        let state = gpu.fixture().state_mut();
        let redraw = state.kept_glasses_need_frame(output);
        let told = state.blur_status();
        let stats = told
            .iter()
            .find(|(o, _)| *o == output)
            .map(|(_, s)| s.glass)
            .unwrap_or_default();
        (redraw, stats)
    };
    let past_kept = |gpu: &mut GpuFixture| -> u64 {
        let told = gpu.fixture().state().blur_status();
        told.iter()
            .find(|(o, _)| *o == output)
            .map_or(0, |(_, s)| s.past_area.kept)
    };

    // The lowest's glass has no blur yet: it is stale, and blurs again in turn; then the
    // middle one's, which the lowest's refresh made stale; then the output goes idle.
    let (redraw, _) = present(&mut gpu);
    let first_stale = stale_ids(&gpu);
    assert!(
        redraw && first_stale.len() == 1,
        "the lowest glass has no blur: {first_stale:?}"
    );
    let mut attempts = 1;
    while gpu
        .stale_glasses()
        .iter()
        .any(|(id, _)| first_stale.contains(&id.0))
    {
        assert!(
            attempts <= REFRESH_AFTER_FRAMES + 2,
            "the lowest glass blurs within {} attempts",
            REFRESH_AFTER_FRAMES + 2
        );
        present(&mut gpu);
        attempts += 1;
    }
    let mut idle = false;
    for _ in 0..3 * (REFRESH_AFTER_FRAMES + 2) {
        if !present(&mut gpu).0 {
            idle = true;
            break;
        }
    }
    assert!(
        idle,
        "the output goes idle once each stale glass blurred again"
    );
    assert!(gpu.stale_glasses().is_empty(), "{:?}", gpu.stale_glasses());
    assert_eq!(past_kept(&mut gpu), 1, "the lowest glass is past the area");

    // Its client changes in the corner: its kept blur is drawn there, no blur runs.
    let (_, before) = present(&mut gpu);
    client
        .fill(windows[0].0, [0x10, 0x10, 0x10, 0x40], IN_CLIENT)
        .expect("filled");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let (redraw, after) = present(&mut gpu);
    assert_eq!(
        (after.kept, after.runs),
        (before.kept + 1, before.runs),
        "the lowest glass draws its kept blur: {before:?} then {after:?}"
    );
    assert!(
        !redraw && gpu.stale_glasses().is_empty(),
        "nothing changed under it"
    );

    // The background changes in the corner: under the lowest glass alone.
    client
        .fill(background, [0xE0, 0x60, 0x10, 0xFF], IN_BACKGROUND)
        .expect("filled");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let (redraw, changed) = present(&mut gpu);
    assert_eq!(
        changed.kept,
        after.kept + 1,
        "the lowest glass draws its kept blur, stale: {after:?} then {changed:?}"
    );
    // Smithay damages all of a glass it asks to capture, which lies under the glasses above
    // it: those two blur anew, within the area.
    assert!(
        changed.runs <= after.runs + 2,
        "the lowest glass does not blur: {after:?} then {changed:?}"
    );
    let stale = stale_ids(&gpu);
    assert!(
        redraw && stale.len() == 1,
        "the lowest glass is stale: {stale:?}"
    );
    let mut attempts = 0;
    while gpu
        .stale_glasses()
        .iter()
        .any(|(id, _)| stale.contains(&id.0))
    {
        attempts += 1;
        assert!(
            attempts <= REFRESH_AFTER_FRAMES + 2,
            "the lowest glass blurs again within {} attempts",
            REFRESH_AFTER_FRAMES + 2
        );
        present(&mut gpu);
    }
    let mut idle = false;
    for _ in 0..3 * (REFRESH_AFTER_FRAMES + 2) {
        if !present(&mut gpu).0 {
            idle = true;
            break;
        }
    }
    assert!(
        idle,
        "no redraw is asked once each stale glass blurred again"
    );

    for (toplevel, _) in windows {
        client.destroy_toplevel(toplevel).expect("destroyed");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// The first column of the blue window: the red and blue edge is between it and the column
/// before.
const EDGE: u32 = RED.0 as u32;

/// The bare background's step across the edge: the red channel of red (0xE0) less blue's.
const SHARP: i32 = 0xE0 - 0x10;

/// How sharp the red and blue edge is in row `y` of `image`: the red channel's step from the
/// last red column to the first blue one ([`SHARP`] over the bare background; a blur spreads
/// it, a tint over it scales it).
fn step(image: &Image8, y: f64) -> i32 {
    let y = y as u32;
    i32::from(image.rgba(EDGE - 1, y)[0]) - i32::from(image.rgba(EDGE, y)[0])
}

/// The front window's client: transparent (its buffer all zero), so its pixels show its glass.
fn transparent_front() -> ShmContents {
    ShmContents::Sparse {
        width: FRONT.0,
        height: FRONT.1,
        stride: FRONT.0 * 4,
    }
}

fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// The rows of the output nearest `inner` that lie 2 px or more outside it (whole rows, so
/// that no edge of `inner`'s shape reaches them), above it and below it, within `outer`:
/// `None` where `outer` leaves none.
fn rows_outside(
    inner: Rect<f64, GlobalLogical>,
    outer: Rect<f64, GlobalLogical>,
) -> [Option<f64>; 2] {
    let above = (inner.top() - 3.0).floor();
    let below = (inner.bottom() + 2.0).ceil();
    [
        (above >= outer.top()).then_some(above),
        (below + 1.0 <= outer.bottom().min(f64::from(OUTPUT.1))).then_some(below),
    ]
}

impl GlassScene {
    /// The window's decoration box in `scene` (its UI tree's root: its client grown by the
    /// decoration's insets, 24 px above and 6 px on its other sides) where it rests, and where
    /// fx draws it if fx draws the window: the box mapped as fx maps the window's frame from
    /// where it rests onto where it is drawn (a rectangle onto a rectangle; no turn here). The
    /// window manager's frame keeps its own insets (the scene publishes the decoration by
    /// hand), so the box is not the frame.
    fn decoration_boxes(
        &mut self,
        scene: &SceneSnapshot,
    ) -> (Rect<f64, GlobalLogical>, Option<Rect<f64, GlobalLogical>>) {
        let window = self
            .gpu
            .fixture()
            .state()
            .windows()
            .get(self.front.1)
            .expect("the window")
            .window()
            .clone();
        let w = scene
            .windows
            .iter()
            .find(|w| w.window == window)
            .expect("the window in the scene");
        let (cw, ch) = (f64::from(FRONT.0), f64::from(FRONT.1));
        let (x, y) = (w.loc.x(), w.loc.y());
        let rest = Rect::from_edges(x - 6.0, y - 24.0, x + cw + 6.0, y + ch + 6.0).expect("a box");
        let drawn = w.visual.as_ref().map(|v| {
            let (sx, sy) = (
                v.drawn.width() / v.rest.width(),
                v.drawn.height() / v.rest.height(),
            );
            let mx = |x: f64| v.drawn.left() + (x - v.rest.left()) * sx;
            let my = |y: f64| v.drawn.top() + (y - v.rest.top()) * sy;
            Rect::from_edges(
                mx(rest.left()),
                my(rest.top()),
                mx(rest.right()),
                my(rest.bottom()),
            )
            .expect("a box")
        });
        (rest, drawn)
    }
}

/// Judgment-log 136 (J-10223, J-10228; S3's G1): the built-in zoom of an opening window from
/// 0.85 (linear over 400 ms, with its fade), at its middle (the frame scaled to 0.925 about
/// its middle, at an alpha of ½): the window's clear glass over its translucent client blurs
/// the red and blue edge where fx draws the window, as the CPU reference of the same frame
/// does, and the output's counts say that a glass blurred mapped. Apart from the reference:
/// under the mapped decoration box the edge is mixed by at least half the window's share (its
/// step below ¾ of the bare background's at an alpha of ½), and in the rest box's margins
/// outside the mapped box it is as sharp as the bare background's (no glass where the
/// window rests).
#[test]
fn a_zooming_windows_glass_blurs_under_its_mapped_rect_through_the_app() {
    let name = "a_zooming_windows_glass_blurs_under_its_mapped_rect_through_the_app";
    let mut s = GlassScene::clear_on(GpuFixture::new(name), transparent_front());
    let at_rest = s.frame();
    let start = MonotonicClock.now();
    let id = s.gpu.fixture().output_id();
    let resting = s.gpu.fixture().state_mut().scene_at(id, start);
    let (rest, none) = s.decoration_boxes(&resting);
    assert!(none.is_none(), "the window rests");
    let middle = (rest.top() + rest.bottom()) / 2.0 + 20.0;
    assert!(
        step(&at_rest, middle) < SHARP / 2,
        "at rest its glass blurs the edge: {}",
        step(&at_rest, middle)
    );
    let zoom = TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Zoom,
        duration: Duration::from_millis(400),
        curve: Curve::Linear,
        params: Some(EffectParams::Zoom { from_scale: 0.85 }),
    });
    let window = s.front.1;
    s.gpu
        .fixture()
        .state_mut()
        .fx_mut()
        .show(window, &zoom, start);
    let target = after(start, 200);
    let actual = s.frame_at(target);
    let mapped = s.mapped_now();
    let expected = s.reference_at(target, None);
    assert_matches(
        &mut s.gpu,
        "glass-zoom-t05",
        &expected,
        &actual,
        Tolerance::FILTERED,
    );
    let frame = s.rest();
    let (drawn, alpha) = s.drawn_at(target).expect("fx draws the window");
    assert!(
        (alpha - 0.5).abs() < 1e-6 && (drawn.width() / frame.width() - 0.925).abs() < 1e-6,
        "halfway: {drawn:?} at {alpha} of {frame:?}"
    );
    let zoomed = s.gpu.fixture().state_mut().scene_at(id, target);
    let (rest, mapped_box) = s.decoration_boxes(&zoomed);
    let mapped_box = mapped_box.expect("mapped");
    let middle = (mapped_box.top() + mapped_box.bottom()) / 2.0 + 20.0;
    let under = step(&actual, middle);
    assert!(
        under < SHARP * 3 / 4,
        "the edge is mixed under the mapped box {mapped_box:?}: {under}"
    );
    for y in rows_outside(mapped_box, rest) {
        let y = y.expect("a margin of the rest box outside the mapped box");
        let margin = step(&actual, y);
        assert!(
            margin >= SHARP - 4,
            "the edge is sharp in the rest box's margin at {y} ({rest:?} about {mapped_box:?}): {margin}"
        );
    }
    assert_eq!(mapped, 1, "the output's counts: a glass blurred mapped");
    s.finish();
}

/// Judgment-log 136 (J-10219, J-10232, J-10235; S3's G2): a window at half its opacity (the
/// opacity wheel's: fx draws it where it rests at an alpha of ½) blends its clear glass at
/// that alpha: the frames of the window at opacity 1 and ½ match their CPU references, and at
/// the red and blue edge under the window the share the blur took (how far each side's pixel
/// moved from the bare background toward the other color) is half the opaque window's; the
/// output's counts say that the half-opaque window's glass blurred mapped.
#[test]
fn a_half_opaque_windows_glass_blends_at_half_through_the_app() {
    let name = "a_half_opaque_windows_glass_blends_at_half_through_the_app";
    let mut s = GlassScene::clear_on(GpuFixture::new(name), transparent_front());
    let window = s.front.1;
    let id = s.gpu.fixture().output_id();
    let scene = s.gpu.fixture().state_mut().scene_for(id);
    let (rest, _) = s.decoration_boxes(&scene);
    let y = ((rest.top() + rest.bottom()) / 2.0 + 20.0) as u32;
    let mut shares = Vec::new();
    for (look, opacity) in [("whole", 1.0), ("half", 0.5)] {
        s.gpu
            .fixture()
            .state_mut()
            .fx_mut()
            .set_opacity(window, opacity);
        let now = MonotonicClock.now();
        let actual = s.frame_at(now);
        let mapped = s.mapped_now();
        let expected = s.reference_at(now, None);
        assert_matches(
            &mut s.gpu,
            &format!("glass-opacity-{look}"),
            &expected,
            &actual,
            Tolerance::FILTERED,
        );
        let shown = s.drawn_at(now).map(|(_, alpha)| alpha);
        assert!(
            match shown {
                None => opacity == 1.0,
                Some(alpha) => (alpha - opacity).abs() < 1e-6,
            },
            "{look}: fx draws it at its opacity: {shown:?}"
        );
        assert_eq!(mapped, u64::from(opacity < 1.0), "{look}: blurred mapped");
        // Red into the first blue column (blue's red is 0x10), blue into the last red one
        // (red's blue is 0x20).
        let red_in = f64::from(actual.rgba(EDGE, y)[0]) - f64::from(0x10);
        let blue_in = f64::from(actual.rgba(EDGE - 1, y)[2]) - f64::from(0x20);
        shares.push([red_in, blue_in]);
    }
    let (whole, half) = (shares[0], shares[1]);
    assert!(
        whole.iter().all(|&share| share > 40.0),
        "the opaque window's glass blurs the edge: {whole:?}"
    );
    for (w, h) in whole.into_iter().zip(half) {
        let ratio = h / w;
        assert!(
            (ratio - 0.5).abs() <= 0.08,
            "at half the opacity, half the share: {h} of {w} ({ratio})"
        );
    }
    s.finish();
}

/// Judgment-log 136 (J-10234; S3's G3): grid's crossfade moving the window (linear over 300
/// ms, from where it rests to 40 px left and 30 px up; its client commits nothing new): the
/// window's clear glass moves with its decoration from the old box to the new one. At ¼ and ¾
/// of the way, the window drawn from its old and new contents on one plane (its raw layer
/// drawn for the frame: `crossfade_window_elements`), the frame matches its CPU reference;
/// under the drawn decoration box the edge is mixed by at least half the window's share (its
/// step below `1 - alpha / 2` of the bare background's), and in the new box's band above the
/// drawn one and the old box's band below it the edge is as sharp as the bare background's;
/// the output's counts say that a glass blurred mapped.
#[test]
fn a_crossfading_windows_glass_follows_its_rect_through_the_app() {
    let name = "a_crossfading_windows_glass_follows_its_rect_through_the_app";
    let mut s = GlassScene::clear_on(seeded_fixture(name), transparent_front());
    let mut frames = Frames::default();
    let scene = frames.decorated_scene_at(&mut s.gpu, MonotonicClock.now());
    let (old, none) = s.decoration_boxes(&scene);
    assert!(none.is_none(), "the window rests");
    assert!(s.gpu.present_scene(&scene), "a frame");
    s.gpu.read_output();
    let window = s.front.1;
    let frame = s.rest();
    let to = Rect::new(
        koke_geom::Point::new(frame.left() - 40.0, frame.top() - 30.0),
        frame.size(),
    )
    .expect("the new place");
    let crossfade = Choice::Declared(Animation {
        effect: AnimationEffect::Crossfade,
        duration: Duration::from_millis(300),
        curve: AnimationCurve::Linear,
    });
    let start = MonotonicClock.now();
    s.gpu.fixture().state_mut().apply_batch(vec![
        Effect::Transition(TransitionTarget::Resize(window), crossfade),
        Effect::Wm(WmOp::Place(window, to)),
    ]);
    s.gpu
        .fixture()
        .roundtrip(&mut s.client)
        .expect("a roundtrip");
    let toplevel = s
        .gpu
        .fixture()
        .state()
        .windows()
        .get(window)
        .expect("the window")
        .window()
        .clone();
    for (ms, what) in [(75, "glass-crossfade-t025"), (225, "glass-crossfade-t075")] {
        let target = after(start, ms);
        let scene = frames.decorated_scene_at(&mut s.gpu, target);
        let crossfade = scene
            .windows
            .iter()
            .find(|w| w.window == toplevel)
            .and_then(|w| w.crossfade.as_ref())
            .expect("the window cross-fades");
        assert!(
            crossfade.new.is_some(),
            "{what}: its raw layer drawn for the frame"
        );
        let (_, alpha) = s.drawn_in(&scene).expect("fx draws the window");
        let (new, drawn) = s.decoration_boxes(&scene);
        let drawn = drawn.expect("mapped");
        assert!(s.gpu.present_scene(&scene), "{what}: a frame");
        let actual = s.gpu.read_output();
        let mapped = s.mapped_now();
        let expected = s.reference_at(target, Some(&scene));
        assert_matches(&mut s.gpu, what, &expected, &actual, Tolerance::FILTERED);
        let under = step(&actual, (drawn.top() + drawn.bottom()) / 2.0 + 20.0);
        assert!(
            f64::from(under) < f64::from(SHARP) * (1.0 - alpha / 2.0),
            "{what}: the edge is mixed under the drawn box {drawn:?} at {alpha}: {under}"
        );
        // Above the drawn box, the new box's rows alone; below it, the old box's alone.
        let [above, _] = rows_outside(drawn, new);
        let [_, below] = rows_outside(drawn, old);
        let above = above.expect("a band of the new box above the drawn one");
        let below = below.expect("a band of the old box below the drawn one");
        assert!(
            above + 1.0 <= old.top() && below >= new.bottom(),
            "{what}: {above} above the old box {old:?}, {below} below the new one {new:?}"
        );
        for y in [above, below] {
            let band = step(&actual, y);
            assert!(
                band >= SHARP - 4,
                "{what}: the edge is sharp outside the drawn box {drawn:?} at {y}: {band}"
            );
        }
        assert_eq!(mapped, 1, "{what}: the output's counts");
    }
    drop(frames);
    s.finish();
}

/// Judgment-log 136 (J-10230; S3's G4): a window wrot turns by 45° about its middle keeps its
/// glass's tint alone (its glass is not mapped with it): the frame matches its CPU reference;
/// under the turned window, at its decoration's middle, the red and blue edge stays sharp
/// under the tint (its step above a third of the bare background's: the tint of an alpha of
/// ½ halves it, a blur would spread it), the tint drawn there, and no glass blurred mapped.
#[test]
fn a_turned_windows_glass_stays_its_tint_through_the_app() {
    let name = "a_turned_windows_glass_stays_its_tint_through_the_app";
    let mut s = GlassScene::new(name, transparent_front());
    s.frame();
    let window = s.front.1;
    let id = s.gpu.fixture().output_id();
    let scene = s.gpu.fixture().state_mut().scene_for(id);
    let (rest, _) = s.decoration_boxes(&scene);
    s.gpu
        .fixture()
        .state_mut()
        .fx_mut()
        .set_rotation(window, std::f64::consts::FRAC_PI_4);
    let now = MonotonicClock.now();
    let actual = s.frame_at(now);
    let mapped = s.mapped_now();
    let expected = s.reference_at(now, None);
    assert_matches(
        &mut s.gpu,
        "glass-turned",
        &expected,
        &actual,
        Tolerance::FILTERED,
    );
    assert!(s.drawn_at(now).is_some(), "fx draws the window turned");
    let middle = (rest.top() + rest.bottom()) / 2.0;
    let under = step(&actual, middle);
    assert!(
        under > SHARP / 3,
        "the edge stays sharp under the turned window: {under}"
    );
    let [r, ..] = actual.rgba(EDGE - 1, middle as u32);
    assert!(r < 0xE0 - 0x20, "its tint over the red: {r}");
    assert_eq!(mapped, 0, "no glass blurred mapped");
    s.finish();
}

/// The bar of [`a_closing_windows_glass_blurs_under_its_ghost_through_the_app`]'s decoration:
/// opaque green (its R, G, B and A).
const BAR: [u8; 4] = [0x20, 0xA0, 0x20, 0xFF];

/// Judgment-log 139 (S3's T3.3; D14–D16): a closing window's glass blurs under its ghost,
/// through the app. The window of the glass scene, its client transparent and its glass
/// clear (its decoration's bar opaque green: something its ghost's image holds besides the
/// glass), closes with a zoom (to half its size, fading, linear over 400 ms). Halfway (the
/// ghost scaled to ¾ about the frame's middle, at an alpha of ½) the frame matches the CPU
/// reference of the same frame (the ghost's image painted as it holds the decoration: the
/// bar, the rest transparent), the red and blue edge is mixed under the mapped decoration box
/// by at least half the window's share and as sharp as the bare background's in the rest
/// box's margins outside it, and the output's counts say that a glass blurred mapped. At its
/// end the edge under the rest box is the bare background's again.
#[test]
fn a_closing_windows_glass_blurs_under_its_ghost_through_the_app() {
    let name = "a_closing_windows_glass_blurs_under_its_ghost_through_the_app";
    let mut s = GlassScene::decorated(seeded_fixture(name), transparent_front(), |size| {
        let [r, g, b, a] = BAR;
        let bar = Color(u32::from_be_bytes([r, g, b, a]));
        super::glass_tests::barred_glass_decoration(size, 6.0, Color(0), bar)
    });
    let mut frames = Frames::default();
    let scene = frames.decorated_scene_at(&mut s.gpu, MonotonicClock.now());
    let (rest, none) = s.decoration_boxes(&scene);
    assert!(none.is_none(), "the window rests");
    assert!(s.gpu.present_scene(&scene), "a frame");
    let at_rest = s.gpu.read_output();
    let middle = (rest.top() + rest.bottom()) / 2.0 + 20.0;
    assert!(
        step(&at_rest, middle) < SHARP / 2,
        "at rest its glass blurs the edge: {}",
        step(&at_rest, middle)
    );
    let mut defaults = crate::fx::TransitionDefaults::AT_ONCE;
    defaults.set(
        crate::fx::Trigger::Close,
        Some(TransitionSpec {
            effect: EffectKind::Zoom,
            duration: Duration::from_millis(400),
            curve: Curve::Linear,
            params: Some(EffectParams::Zoom { from_scale: 0.5 }),
        }),
    );
    s.gpu
        .fixture()
        .state_mut()
        .set_transition_defaults(defaults);

    let window = s.front.1;
    let start = MonotonicClock.now();
    s.client.unmap(s.front.0).expect("the window unmaps");
    s.gpu
        .fixture()
        .roundtrip(&mut s.client)
        .expect("a roundtrip");
    let image = s
        .gpu
        .fixture()
        .state()
        .window_closing_freeze(window)
        .expect("the commit froze the close")
        .image;
    let target = after(start, 200);
    let scene = frames.decorated_scene_at(&mut s.gpu, target);
    let [ghost] = &scene.ghosts[..] else {
        panic!("its ghost: {}", scene.ghosts.len());
    };
    let made = (ghost.glass.glasses.len(), ghost.glass.pieces.is_some());
    let (drawn, alpha) = (ghost.drawn, f64::from(ghost.alpha));
    let (sx, sy) = (
        drawn.width() / image.width(),
        drawn.height() / image.height(),
    );
    assert!(
        (sx - 0.75).abs() < 0.02 && (alpha - 0.5).abs() < 0.04,
        "halfway: {drawn:?} at {alpha} of {image:?}"
    );
    let mx = |x: f64| drawn.left() + (x - image.left()) * sx;
    let my = |y: f64| drawn.top() + (y - image.top()) * sy;
    let mapped_box = Rect::from_edges(
        mx(rest.left()),
        my(rest.top()),
        mx(rest.right()),
        my(rest.bottom()),
    )
    .expect("a box");
    assert!(s.gpu.present_scene(&scene), "a frame");
    let actual = s.gpu.read_output();
    let mapped = s.mapped_now();
    // The ghost's image: the decoration's box (the frame's corner 1 px in) holds the bar over
    // the glass (6 px in from the sides, 24 px high), the rest transparent (scale 1).
    let (bx, by) = (
        (rest.left() + 6.0 - image.left()) as u32,
        (rest.top() - image.top()) as u32,
    );
    let bw = (rest.width() - 12.0) as u32;
    let id = s.gpu.fixture().output_id();
    let reference = s.gpu.fixture().state_mut().scene_at(id, target);
    let expected = s
        .reference_frame_with(
            reference,
            |_, _| [0; 4],
            DrmFourcc::Xrgb8888,
            |x, y| {
                if (bx..bx + bw).contains(&x) && (by..by + 24).contains(&y) {
                    BAR
                } else {
                    [0; 4]
                }
            },
        )
        .finish(&EncodeDamage::Full, None);
    assert_matches(
        &mut s.gpu,
        "glass-ghost-t05",
        &expected,
        &actual,
        Tolerance::FILTERED,
    );
    let middle = (mapped_box.top() + mapped_box.bottom()) / 2.0 + 20.0;
    let under = step(&actual, middle);
    assert!(
        under < SHARP * 3 / 4,
        "the edge is mixed under the mapped box {mapped_box:?}: {under}"
    );
    for y in rows_outside(mapped_box, rest) {
        let y = y.expect("a margin of the rest box outside the mapped box");
        let margin = step(&actual, y);
        assert!(
            margin >= SHARP - 4,
            "the edge is sharp in the rest box's margin at {y} ({rest:?} about {mapped_box:?}): {margin}"
        );
    }
    assert_eq!(mapped, 1, "the output's counts: a glass blurred mapped");
    assert_eq!(made, (1, true), "its glass, made where the ghost is drawn");
    drop(scene);

    let scene = frames.decorated_scene_at(&mut s.gpu, after(start, 450));
    assert!(scene.ghosts.is_empty(), "the ghost ended");
    assert!(s.gpu.present_scene(&scene), "a frame");
    let end = s.gpu.read_output();
    let middle = (rest.top() + rest.bottom()) / 2.0 + 20.0;
    assert!(
        step(&end, middle) >= SHARP - 4,
        "the glass went with the ghost: {}",
        step(&end, middle)
    );
    drop(scene);
    s.gpu
        .fixture()
        .state_mut()
        .set_transition_defaults(crate::fx::TransitionDefaults::AT_ONCE);
    drop(frames);
    s.finish();
}
