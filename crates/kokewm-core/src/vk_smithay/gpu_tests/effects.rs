// SPDX-License-Identifier: GPL-3.0-or-later
//! The adapter's framebuffer effects on the GPU (M1b G3, L3).
//!
//! Most tests drive an output's `OutputRenderState` whose presenter is the TTY's
//! `DrmPresenter` over a `FakeScanout` of GBM buffers, so that Smithay's own
//! `OutputDamageTracker` decides what to capture and draw, at the buffer ages of a real
//! swapchain. Each frame on screen is read back by an independent device and compared with
//! colors computed here from the scene (an inverted backdrop is `1 - c` of what lies under
//! the effect). The others call the adapter's `EffectOps` directly. The child module
//! `cursor` checks the cursor tile (m3-plan C0) with the same rig, and `single_pass` the frames
//! that go to their target past the scene (ADR-011).

use std::cell::Cell;
use std::rc::Rc;

use koke_color::{DisplayLuminance, EncodePlan, Nits, OutputColor};
use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size};
use koke_gpu::census_keys::IMAGE_EFFECT_CACHE;
use koke_gpu::testing::{GpuTestEnv, SecondDevice};
use koke_render::reference::{Image10, Tolerance, compare, compare_10bit, write_ppm};
use smithay::backend::allocator::Buffer as _;
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, render_elements};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{Bind, Color32F, Frame, Renderer};
use smithay::output::{Output, PhysicalProperties, Subpixel};
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer as BufferCoords, Physical, Rectangle, Scale, Transform};

use super::{buffer, linear_dmabuf, phys, renderer, scene_of};
use crate::app::nested::{HostAllocator, host_allocator};
use crate::elements::backdrop::BackdropElement;
use crate::elements::effect::{BackdropEffect, EffectOps, EffectRenderer};
use crate::elements::scene::{
    OverlayKey, SceneBackdrop, SceneImage, SceneOverlay, SceneSnapshot, SceneSolid,
};
use crate::geom_bridge::transform_from_smithay;
use crate::output::drm::{DrmPresenter, ScanoutDepth};
use crate::output::render_state::{FrameOutcome, RenderEpoch};
use crate::output::{
    InvalidateReason, OutputPresenter, OutputRenderState, OutputSceneOps, OutputViewSource,
    PlaneFlags, PresentError, PresentOutcome,
};
use crate::testkit::fake_scanout::FakeScanout;
use crate::testkit::log_capture::capture as capture_log;
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};
use crate::vk_smithay::frame::{VkBackdrop, VkFrame};
use crate::vk_smithay::testing::{image, read_back, read_image};
use crate::vk_smithay::{OutputScene, VkRenderer, VkSmithayError};

mod cursor;
mod single_pass;

/// The output mode, in the framebuffer's orientation.
const MODE: (i32, i32) = (64, 48);
/// More frames than an unchanged output takes to redraw every buffer of its swapchain once
/// at its age (Smithay redraws a buffer of age 0 in full).
const SETTLE_FRAMES: usize = 8;

/// An opaque color: red, green, blue. Every color of these tests, its inverse and the blends
/// they make lie at least a fifth of a code away from the 8-bit rounding ties, so the
/// expected codes are exact.
type Rgb = [f64; 3];

const BACKGROUND: Rgb = [0.25, 0.75, 0.125];
const SQUARE: Rgb = [0.875, 0.375, 0.625];
const CORNER: [Rgb; 2] = [[0.0, 0.125, 1.0], [1.0, 0.875, 0.0]];
/// Premultiplied red, green, blue, alpha: the translucent element behind the effect.
const BEHIND: [f64; 4] = [0.125, 0.0, 0.125, 0.25];
/// Premultiplied: the translucent element in front of the effect, before and after it
/// changes.
const FRONT: [[f64; 4]; 2] = [[0.125, 0.125, 0.0, 0.25], [0.0, 0.0625, 0.125, 0.25]];

/// Where the elements lie on the output (Physical; inside 48x48, so that every transform
/// shows them). The opaque backgrounds are 64x64, which covers the output in every
/// orientation.
fn effect_at() -> Rectangle<i32, Physical> {
    phys(8, 8, 24, 24)
}

fn front_at() -> Rectangle<i32, Physical> {
    phys(24, 24, 16, 16)
}

fn behind_at() -> Rectangle<i32, Physical> {
    phys(12, 12, 8, 8)
}

fn corner_at() -> Rectangle<i32, Physical> {
    phys(42, 42, 6, 6)
}

/// The places of the moving square: away from the effect, across its right edge, inside it
/// and under the element behind it.
fn square_at(i: usize) -> Rectangle<i32, Physical> {
    [phys(36, 2, 6, 6), phys(28, 10, 6, 6), phys(16, 16, 6, 6)][i]
}

fn contains(r: Rectangle<i32, Physical>, (x, y): (i32, i32)) -> bool {
    x >= r.loc.x && x < r.loc.x + r.size.w && y >= r.loc.y && y < r.loc.y + r.size.h
}

/// Premultiplied source-over of `src` on the opaque `dst`.
fn over(src: [f64; 4], dst: Rgb) -> Rgb {
    [0, 1, 2].map(|c| src[c] + (1.0 - src[3]) * dst[c])
}

/// The Invert effect: each component clamped to [0, 1], then `1 - c`.
fn invert(c: Rgb) -> Rgb {
    c.map(|v| 1.0 - v.clamp(0.0, 1.0))
}

/// The 8-bit code of a component through the SDR encode.
fn code(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn color(c: [f64; 4]) -> Color32F {
    Color32F::new(c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32)
}

fn opaque(c: Rgb) -> Color32F {
    color([c[0], c[1], c[2], 1.0])
}

render_elements! {
    TestElement<R> where R: EffectRenderer;
    Solid = SolidColorRenderElement,
    Effect = CountingBackdrop,
}

/// The effect element, counting the captures that Smithay asks of it.
#[derive(Debug)]
struct CountingBackdrop {
    inner: BackdropElement,
    captures: Rc<Cell<usize>>,
}

impl Element for CountingBackdrop {
    fn id(&self) -> &Id {
        self.inner.id()
    }

    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        self.inner.src()
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
    }

    fn is_framebuffer_effect(&self) -> bool {
        self.inner.is_framebuffer_effect()
    }
}

impl<R: EffectRenderer> RenderElement<R> for CountingBackdrop {
    fn capture_framebuffer(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), R::Error> {
        self.captures.set(self.captures.get() + 1);
        RenderElement::<R>::capture_framebuffer(&self.inner, frame, src, dst, cache)
    }

    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        RenderElement::<R>::draw(&self.inner, frame, src, dst, damage, opaque_regions, cache)
    }
}

/// An element that keeps its identity across frames; a new commit changes its contents.
struct Part {
    id: Id,
    commit: CommitCounter,
}

impl Part {
    fn new() -> Self {
        Self {
            id: Id::new(),
            commit: CommitCounter::default(),
        }
    }

    fn solid<R: EffectRenderer>(
        &self,
        at: Rectangle<i32, Physical>,
        c: Color32F,
    ) -> TestElement<R> {
        SolidColorRenderElement::new(self.id.clone(), at, self.commit, c, Kind::Unspecified).into()
    }
}

/// What a test output shows: its elements, front to back, and the colors of its pixels.
trait TestScene {
    /// The elements of a frame of an output whose render state is at `epoch`.
    fn elements<R: EffectRenderer>(&mut self, epoch: RenderEpoch) -> Vec<TestElement<R>>;

    /// The color of the Physical pixel (x, y).
    fn color_at(&self, at: (i32, i32)) -> Rgb;
}

/// Front to back: a translucent element over a corner of the effect, the inverting effect,
/// a translucent element behind it, a square that moves, an opaque corner away from the
/// effect, and the opaque background.
struct EffectScene {
    front: Part,
    front_color: usize,
    effect: Option<Part>,
    /// The epoch the effect's id belongs to: the id is new in each epoch, as the overlays'
    /// ids will be (M1b G3b), so that an invalidated output captures again.
    effect_epoch: Option<RenderEpoch>,
    behind: Part,
    square: Part,
    square_at: usize,
    corner: Part,
    corner_color: usize,
    background: Part,
    captures: Rc<Cell<usize>>,
}

impl EffectScene {
    fn new() -> Self {
        Self {
            front: Part::new(),
            front_color: 0,
            effect: Some(Part::new()),
            effect_epoch: None,
            behind: Part::new(),
            square: Part::new(),
            square_at: 0,
            corner: Part::new(),
            corner_color: 0,
            background: Part::new(),
            captures: Rc::new(Cell::new(0)),
        }
    }

    fn captures(&self) -> usize {
        self.captures.get()
    }

    fn change_front(&mut self) {
        self.front_color = 1 - self.front_color;
        self.front.commit.increment();
    }

    fn change_corner(&mut self) {
        self.corner_color = 1 - self.corner_color;
        self.corner.commit.increment();
    }
}

impl TestScene for EffectScene {
    fn elements<R: EffectRenderer>(&mut self, epoch: RenderEpoch) -> Vec<TestElement<R>> {
        let mut elements = vec![self.front.solid(front_at(), color(FRONT[self.front_color]))];
        if let Some(effect) = &mut self.effect {
            if self.effect_epoch != Some(epoch) {
                effect.id = Id::new();
                self.effect_epoch = Some(epoch);
            }
            elements.push(
                CountingBackdrop {
                    inner: BackdropElement::new(
                        effect.id.clone(),
                        effect_at(),
                        effect.commit,
                        BackdropEffect::Invert,
                    ),
                    captures: Rc::clone(&self.captures),
                }
                .into(),
            );
        }
        elements.extend([
            self.behind.solid(behind_at(), color(BEHIND)),
            self.square.solid(square_at(self.square_at), opaque(SQUARE)),
            self.corner
                .solid(corner_at(), opaque(CORNER[self.corner_color])),
            self.background
                .solid(phys(0, 0, MODE.0, MODE.0), opaque(BACKGROUND)),
        ]);
        elements
    }

    fn color_at(&self, at: (i32, i32)) -> Rgb {
        let below = if contains(square_at(self.square_at), at) {
            SQUARE
        } else if contains(corner_at(), at) {
            CORNER[self.corner_color]
        } else {
            BACKGROUND
        };
        let below = if contains(behind_at(), at) {
            over(BEHIND, below)
        } else {
            below
        };
        let shown = if self.effect.is_some() && contains(effect_at(), at) {
            invert(below)
        } else {
            below
        };
        if contains(front_at(), at) {
            over(FRONT[self.front_color], shown)
        } else {
            shown
        }
    }
}

/// A white output with a gray square: the SDR and PQ codes of both are known.
struct GrayScene {
    square: Part,
    background: Part,
}

const GRAY: f64 = 0.25;

fn gray_at() -> Rectangle<i32, Physical> {
    phys(8, 8, 16, 16)
}

impl TestScene for GrayScene {
    fn elements<R: EffectRenderer>(&mut self, _epoch: RenderEpoch) -> Vec<TestElement<R>> {
        vec![
            self.square.solid(gray_at(), opaque([GRAY; 3])),
            self.background
                .solid(phys(0, 0, MODE.0, MODE.0), opaque([1.0; 3])),
        ]
    }

    fn color_at(&self, at: (i32, i32)) -> Rgb {
        if contains(gray_at(), at) {
            [GRAY; 3]
        } else {
            [1.0; 3]
        }
    }
}

type TtyOutput = OutputRenderState<OutputScene, DrmPresenter<FakeScanout<HostAllocator>>>;

/// One output on the test device: its render state over a fake scanout of GBM buffers (the
/// TTY's presenter), the renderer and an independent reader.
struct Rig {
    state: TtyOutput,
    vk: VkRenderer,
    frame: OutputFrame,
    transform: Transform,
    journal: TtyJournal,
    second: SecondDevice,
    env: GpuTestEnv,
}

impl Rig {
    /// A `MODE` output with the wl_output transform `transform`, at scale 1, encoding SDR
    /// into 8-bit buffers.
    fn new(test: &str, transform: Transform) -> Self {
        Self::with_scale(test, transform, Scale120::ONE)
    }

    /// [`Rig::new`] at `scale`.
    fn with_scale(test: &str, transform: Transform, scale: Scale120) -> Self {
        let env = GpuTestEnv::new(test);
        let mut vk = renderer(&env);
        let output = Output::new(
            "TEST-1".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "kokeWM".into(),
                model: "effects".into(),
                serial_number: String::new(),
            },
        );
        let frame = OutputFrame::new(
            Point::new(0, 0),
            Size::new(MODE.0, MODE.1).expect("a valid size"),
            scale,
            transform_from_smithay(transform),
        )
        .expect("a valid output frame");
        let scene = vk
            .create_output_scene(frame.mode_size())
            .expect("an output scene");
        let allocator = host_allocator(env.device()).expect("GBM on the render node");
        let journal = TtyJournal::new();
        let (formats, chain_journal) = (vk.render_formats(), journal.clone());
        let state = OutputRenderState::new(output, frame, scene, |output| {
            DrmPresenter::new(FakeScanout::new(
                output,
                allocator,
                formats,
                chain_journal,
                DeviceState::new(),
            ))
        });
        Self {
            state,
            vk,
            frame,
            transform,
            journal,
            second: env.second_device(),
            env,
        }
    }

    /// The output's Physical size.
    fn physical(&self) -> (i32, i32) {
        let size: smithay::utils::Size<i32, Physical> =
            self.transform.transform_size((MODE.0, MODE.1).into());
        (size.w, size.h)
    }

    /// Presents `scene` with the render state's view and presenter, as `present` does with
    /// its own elements, and flips a submitted frame at once.
    fn try_present(&mut self, scene: &mut impl TestScene) -> Result<PresentOutcome, PresentError> {
        let epoch = self.state.epoch();
        let (output, presenter) = self.state.scene_and_presenter_mut();
        let mut view = self.vk.view(output);
        let elements: Vec<TestElement<_>> = scene.elements(epoch);
        let outcome = presenter.present(&mut view, &elements, PlaneFlags::COMPOSITE)?;
        if let PresentOutcome::Queued(..) = outcome {
            let flipped = presenter.flipped().expect("a flip");
            assert!(flipped.is_some(), "the queued frame flipped");
        }
        Ok(outcome)
    }

    /// Presents `snapshot` with `OutputRenderState::present` (its overlays become elements
    /// there), which must submit a frame, and flips it at once.
    fn show(&mut self, snapshot: &SceneSnapshot, what: &str) {
        self.show_with(snapshot, PlaneFlags::COMPOSITE, what);
    }

    /// [`Rig::show`] with the planes `flags` allow; the frame's cursor outcome.
    fn show_with(
        &mut self,
        snapshot: &SceneSnapshot,
        flags: PlaneFlags,
        what: &str,
    ) -> crate::output::CursorOutcome {
        let cursor = match self.state.present(&mut self.vk, snapshot, flags) {
            Ok(FrameOutcome::Queued { planes, .. }) => planes.cursor,
            other => panic!("{what}: expected a queued frame, got {other:?}"),
        };
        let flipped = self.state.presenter_mut().flipped().expect("a flip");
        assert!(flipped.is_some(), "{what}: the queued frame flipped");
        cursor
    }

    /// Presents the unchanged `snapshot` until no buffer is left to redraw.
    fn settle_snapshot(&mut self, snapshot: &SceneSnapshot) {
        self.settle_snapshot_with(snapshot, PlaneFlags::COMPOSITE);
    }

    /// [`Rig::settle_snapshot`] with the planes `flags` allow.
    fn settle_snapshot_with(&mut self, snapshot: &SceneSnapshot, flags: PlaneFlags) {
        for _ in 0..SETTLE_FRAMES {
            match self.state.present(&mut self.vk, snapshot, flags) {
                Ok(FrameOutcome::Skipped | FrameOutcome::Captured { .. }) => return,
                Ok(FrameOutcome::Queued { .. }) => {
                    let flipped = self.state.presenter_mut().flipped().expect("a flip");
                    assert!(flipped.is_some(), "the queued frame flipped");
                }
                Err(e) => panic!("settling: {e:?}"),
            }
        }
        panic!("the output did not settle in {SETTLE_FRAMES} frames");
    }

    /// Presents the unchanged `scene` until no buffer is left to redraw; true if a frame was
    /// drawn.
    fn settle(&mut self, scene: &mut impl TestScene) -> bool {
        for drawn in 0..SETTLE_FRAMES {
            match self.try_present(scene) {
                Ok(PresentOutcome::Skipped) => return drawn > 0,
                Ok(PresentOutcome::Queued(..)) => {}
                Err(e) => panic!("settling: {e:?}"),
            }
        }
        panic!("the output did not settle in {SETTLE_FRAMES} frames");
    }

    /// [`Rig::try_present`], which must submit a frame.
    fn present(&mut self, scene: &mut impl TestScene, what: &str) {
        match self.try_present(scene) {
            Ok(PresentOutcome::Queued(..)) => {}
            other => panic!("{what}: expected a submitted frame, got {other:?}"),
        }
    }

    /// The buffer on screen.
    fn on_screen(&mut self) -> Dmabuf {
        self.state
            .presenter_mut()
            .chain()
            .on_screen()
            .expect("a frame on screen")
    }

    /// Where the Physical pixel `at` lies on the framebuffer.
    fn on_framebuffer(&self, at: (i32, i32)) -> (i32, i32) {
        let (w, h) = self.physical();
        let r: Rectangle<i32, Physical> = self
            .transform
            .invert()
            .transform_rect_in(Rectangle::new(at.into(), (1, 1).into()), &(w, h).into());
        (r.loc.x, r.loc.y)
    }

    /// The colors `scene` gives each framebuffer pixel.
    fn expected(&self, scene: &impl TestScene) -> Vec<Rgb> {
        self.expected_by(|at| scene.color_at(at))
    }

    /// The colors `color_at` gives each framebuffer pixel (from its Physical position).
    fn expected_by(&self, color_at: impl Fn((i32, i32)) -> Rgb) -> Vec<Rgb> {
        let (w, h) = self.physical();
        let mut pixels = vec![[0.0; 3]; (MODE.0 * MODE.1) as usize];
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = self.on_framebuffer((x, y));
                pixels[(fy * MODE.0 + fx) as usize] = color_at((x, y));
            }
        }
        pixels
    }

    /// The 8-bit frame on screen shows `scene` exactly.
    fn assert_shows(&mut self, scene: &impl TestScene, what: &str) {
        self.assert_shows_by(|at| scene.color_at(at), what);
    }

    /// The 8-bit frame on screen shows the colors of `color_at` exactly.
    fn assert_shows_by(&mut self, color_at: impl Fn((i32, i32)) -> Rgb, what: &str) {
        let colors = self.expected_by(color_at);
        let (w, h) = (MODE.0 as u32, MODE.1 as u32);
        let expected = image(w, h, DrmFourcc::Xrgb8888, |x, y| {
            let [r, g, b] = colors[(y * w + x) as usize].map(code);
            [r, g, b, 255]
        });
        let shown = self.on_screen();
        let actual = read_image(&self.second, &shown);
        if let Err(diff) = compare(&expected, &actual, Tolerance::Exact) {
            let dir = self.env.artifact_dir();
            let name: String = what
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            for (kind, img) in [("expected", &expected), ("actual", &actual)] {
                let _ = write_ppm(&dir.join(format!("{name}-{kind}.ppm")), img);
            }
            panic!(
                "{what} ({:?}): the frame on screen differs: {diff:?} (images in {})",
                self.transform,
                dir.display()
            );
        }
    }

    /// The backdrop images alive on the device, once its finished work is retired.
    fn backdrop_images(&mut self) -> u64 {
        self.env.settle();
        self.env.census().snapshot().count(IMAGE_EFFECT_CACHE)
    }

    fn finish(self) {
        let Self {
            state,
            vk,
            journal,
            second,
            env,
            ..
        } = self;
        drop((state, vk, journal, second));
        env.finish();
    }
}

/// A change of the scene, and how many captures the frame that shows it makes.
type Step = (&'static str, fn(&mut EffectScene), usize);

/// G-R2: under Smithay's damage tracker the effect captures only when what lies under it
/// changed, never inverts its own inversion, draws its backdrop again where only the front
/// changed, and frees its image once it is removed.
fn invert_effect_captures_only_when_what_is_under_it_changed(test: &str, transform: Transform) {
    let mut rig = Rig::new(test, transform);
    let mut scene = EffectScene::new();

    rig.present(&mut scene, "the first frame");
    assert_eq!(scene.captures(), 1, "the first frame captures");
    rig.assert_shows(&scene, "the first frame");
    assert!(rig.settle(&mut scene), "the other buffers were redrawn");
    assert_eq!(
        scene.captures(),
        1,
        "the buffers of age 0 draw the backdrop again"
    );
    rig.assert_shows(&scene, "the first frame, settled");

    let steps: [Step; 5] = [
        ("the square moves under the effect", |s| s.square_at = 1, 1),
        (
            "the front changes over the effect",
            EffectScene::change_front,
            0,
        ),
        (
            "the corner changes away from it",
            EffectScene::change_corner,
            0,
        ),
        ("the square moves within the effect", |s| s.square_at = 2, 1),
        ("the square leaves the effect", |s| s.square_at = 0, 1),
    ];
    for (what, change, captures) in steps {
        let before = scene.captures();
        change(&mut scene);
        rig.present(&mut scene, what);
        assert_eq!(scene.captures() - before, captures, "{what}: captures");
        rig.assert_shows(&scene, what);
        rig.settle(&mut scene);
        assert_eq!(
            scene.captures() - before,
            captures,
            "{what}: the other buffers draw the backdrop again"
        );
        rig.assert_shows(&scene, &format!("{what}, settled"));
    }
    assert_eq!(
        rig.backdrop_images(),
        1,
        "each capture reused the image of the backdrop it replaced"
    );

    scene.effect = None;
    rig.present(&mut scene, "the effect is removed");
    rig.assert_shows(&scene, "the effect is removed");
    assert_eq!(
        rig.backdrop_images(),
        0,
        "the removed effect's image is freed"
    );
    rig.finish();
}

#[test]
fn invert_effect_captures_only_when_what_is_under_it_changed_normal() {
    invert_effect_captures_only_when_what_is_under_it_changed(
        "invert_effect_captures_only_when_what_is_under_it_changed_normal",
        Transform::Normal,
    );
}

#[test]
fn invert_effect_captures_only_when_what_is_under_it_changed_rotated() {
    invert_effect_captures_only_when_what_is_under_it_changed(
        "invert_effect_captures_only_when_what_is_under_it_changed_rotated",
        Transform::_90,
    );
}

fn logical(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a valid size")).expect("a rect")
}

fn overlay_solid(key: u64, at: Rect<f64, GlobalLogical>, c: Rgb) -> SceneOverlay {
    SceneOverlay::Solid(SceneSolid {
        key: OverlayKey(key),
        rect: at,
        color: opaque(c),
    })
}

/// ADR-011 decision 6 with the overlays as elements (`OutputRenderState::present`): an
/// inverting backdrop overlay shows the inverse of what lies under it after the render state
/// is invalidated, and after it is reconfigured with a new scene whose backdrops do not know
/// the old capture: each time the backdrop is a new element, which Smithay captures again
/// (it would otherwise draw the old capture, which the new scene draws as nothing). The
/// image of the backdrop is reused each time.
#[test]
fn an_invalidated_output_captures_its_backdrop_overlays_again() {
    let mut rig = Rig::new(
        "an_invalidated_output_captures_its_backdrop_overlays_again",
        Transform::Normal,
    );
    let snapshot = SceneSnapshot {
        overlays: vec![
            SceneOverlay::Backdrop(SceneBackdrop {
                key: OverlayKey(1),
                rect: logical(8.0, 8.0, 24.0, 24.0),
                effect: BackdropEffect::Invert,
            }),
            overlay_solid(2, logical(16.0, 16.0, 6.0, 6.0), SQUARE),
            overlay_solid(3, logical(0.0, 0.0, 64.0, 64.0), BACKGROUND),
        ],
        ..SceneSnapshot::default()
    };
    let color_at = |at| {
        let below = if contains(phys(16, 16, 6, 6), at) {
            SQUARE
        } else {
            BACKGROUND
        };
        if contains(effect_at(), at) {
            invert(below)
        } else {
            below
        }
    };
    rig.show(&snapshot, "the first frame");
    rig.assert_shows_by(color_at, "the first frame");
    rig.settle_snapshot(&snapshot);
    assert_eq!(rig.backdrop_images(), 1);

    rig.state
        .invalidate_render_state(InvalidateReason::SessionResumed);
    rig.journal.take();
    rig.show(&snapshot, "the frame after the invalidation");
    assert!(
        rig.journal
            .entries()
            .contains(&TtyEntry::Draw { full: true }),
        "{:?}",
        rig.journal.entries()
    );
    rig.assert_shows_by(color_at, "the frame after the invalidation");
    rig.settle_snapshot(&snapshot);

    let scene = rig
        .vk
        .create_output_scene(rig.frame.mode_size())
        .expect("an output scene");
    rig.state
        .reconfigure(rig.frame, scene, InvalidateReason::Resized);
    rig.show(&snapshot, "the frame on the new scene");
    rig.assert_shows_by(color_at, "the frame on the new scene");
    rig.settle_snapshot(&snapshot);
    rig.assert_shows_by(color_at, "the new scene, settled");
    assert_eq!(rig.backdrop_images(), 1, "the old scene's image is freed");
    rig.finish();
}

/// An image overlay (the debug cursor's kind) is drawn one texel per physical pixel at its
/// snapped position, also at a fractional scale, and blends its premultiplied pixels over
/// what lies under it; moving it redraws both places.
#[test]
fn an_image_overlay_is_drawn_unscaled_and_blended() {
    let mut rig = Rig::with_scale(
        "an_image_overlay_is_drawn_unscaled_and_blended",
        Transform::Normal,
        Scale120::from_wire(180).expect("scale 1.5"),
    );
    // B, G, R, A: opaque pixels, then translucent ones (premultiplied).
    let texels: [[u8; 4]; 4] = [
        [0, 0, 255, 255],
        [200, 100, 50, 255],
        [0, 64, 64, 128],
        [32, 0, 16, 64],
    ];
    let (w, h) = (6, 4);
    let pixels: Rc<[u8]> = (0..w * h)
        .flat_map(|i| texels[(i % 4) as usize])
        .collect::<Vec<u8>>()
        .into();
    let snapshot = |x: f64| SceneSnapshot {
        overlays: vec![
            SceneOverlay::Image(SceneImage {
                key: OverlayKey(1),
                pixels: Rc::clone(&pixels),
                size: Size::new(w, h).expect("a valid size"),
                loc: Point::new(x, 2.0),
            }),
            overlay_solid(2, logical(0.0, 0.0, 64.0, 64.0), BACKGROUND),
        ],
        ..SceneSnapshot::default()
    };
    let color_at = |origin: (i32, i32)| {
        move |(x, y): (i32, i32)| {
            let (ix, iy) = (x - origin.0, y - origin.1);
            if !(0..w).contains(&ix) || !(0..h).contains(&iy) {
                return BACKGROUND;
            }
            let [b, g, r, a] = texels[((iy * w + ix) % 4) as usize].map(|v| f64::from(v) / 255.0);
            let top = [r, g, b];
            std::array::from_fn(|c| top[c] + (1.0 - a) * BACKGROUND[c])
        }
    };

    rig.show(&snapshot(4.0), "the image at (4, 2)");
    rig.assert_shows_by(color_at((6, 3)), "6x4 pixels at (6, 3) at scale 1.5");
    rig.settle_snapshot(&snapshot(4.0));

    rig.show(&snapshot(10.0), "the image moved");
    rig.assert_shows_by(color_at((15, 3)), "moved to (15, 3)");
    rig.finish();
}

/// M1a's encode.
fn sdr() -> EncodePlan {
    OutputColor::Sdr.encode_plan()
}

/// DP-2's HDR10, SDR white at 203 cd/m².
fn pq_color() -> OutputColor {
    let nits = |v| Nits::new(v).expect("a luminance");
    OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: DisplayLuminance {
            peak: nits(1107.1),
            max_frame_average: nits(972.2),
            min: nits(0.1064),
        },
    }
}

fn pq() -> EncodePlan {
    pq_color().encode_plan()
}

/// ADR-011 decisions 5 and 6 on the TTY's chain: `set_color` moves to a new epoch and
/// resets the buffer ages at once (the next frame is drawn in full), and the frames encode
/// with the scene's plan: a PQ plan into the 8-bit buffers is refused by koke-render, and
/// into 10-bit buffers it gives the PQ codes of `EncodePlan::apply`.
#[test]
fn set_color_redraws_in_full_with_the_new_plan() {
    let mut rig = Rig::new(
        "set_color_redraws_in_full_with_the_new_plan",
        Transform::Normal,
    );
    let mut scene = GrayScene {
        square: Part::new(),
        background: Part::new(),
    };
    rig.present(&mut scene, "the first frame");
    rig.assert_shows(&scene, "the first frame");
    rig.settle(&mut scene);
    let epoch = rig.state.epoch();
    rig.journal.take();

    rig.state
        .set_color(&OutputColor::Sdr, rig.state.color_epoch().next());

    let mut next = epoch;
    next.advance();
    assert_eq!(rig.state.epoch(), next, "one new epoch");
    rig.present(&mut scene, "the frame after set_color");
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: false },
            TtyEntry::Flip
        ]
    );
    rig.assert_shows(&scene, "the frame after set_color");

    rig.state
        .set_color(&pq_color(), rig.state.color_epoch().next());
    let refused = rig.try_present(&mut scene);
    assert!(
        matches!(&refused, Err(PresentError::Render(e)) if format!("{e:?}").contains("EncodeTarget")),
        "a PQ plan into 8-bit buffers: {refused:?}"
    );
    assert!(
        !rig.journal
            .entries()
            .iter()
            .any(|e| matches!(e, TtyEntry::Queue { .. })),
        "nothing was queued: {:?}",
        rig.journal.entries()
    );

    rig.state
        .presenter_mut()
        .set_format(ScanoutDepth::Bits10)
        .expect("10-bit scanout buffers");
    rig.journal.take();
    rig.present(&mut scene, "the first PQ frame");
    assert!(
        rig.journal
            .entries()
            .contains(&TtyEntry::Draw { full: true })
    );
    let shown = rig.on_screen();
    assert!(matches!(
        shown.format().code,
        DrmFourcc::Xrgb2101010 | DrmFourcc::Argb2101010
    ));
    let (w, h) = (MODE.0 as u32, MODE.1 as u32);
    let colors = rig.expected(&scene);
    let plan = pq();
    let expected = Image10::from_fn(w, h, koke_gpu::Fourcc::XRGB2101010, |x, y| {
        let [r, g, b] = plan
            .apply(colors[(y * w + x) as usize])
            .map(|v| (v * 1023.0).round() as u16);
        [r, g, b, Image10::MAX_ALPHA]
    });
    assert_eq!(
        expected.rgba(0, 0)[..3],
        [594; 3],
        "203 cd/m² white (C1's golden)"
    );
    let actual = Image10 {
        width: w,
        height: h,
        stride: w * 4,
        format: koke_gpu::Fourcc::XRGB2101010,
        bytes: read_back(&rig.second, &shown),
    };
    if let Err(diff) = compare_10bit(&expected, &actual, 1) {
        panic!("the PQ frame differs from the encode plan: {diff:?}");
    }
    rig.finish();
}

/// Starts a frame of the 16x16 test output.
fn frame16<'f, 'b>(
    view: &'f mut super::super::view::OutputRenderer<'_>,
    fb: &'f mut super::super::texture::VkFramebuffer<'b>,
) -> VkFrame<'f, 'b> {
    view.render(fb, (16, 16).into(), Transform::Normal)
        .expect("a frame")
}

fn capture(frame: &mut VkFrame<'_, '_>, region: Rectangle<i32, Physical>) -> VkBackdrop {
    let mut ops = frame;
    ops.capture_backdrop(region, BackdropEffect::Invert)
        .expect("a capture")
}

/// Draws `backdrop` at `dst`, all of it damaged.
fn draw(frame: &mut VkFrame<'_, '_>, backdrop: &VkBackdrop, dst: Rectangle<i32, Physical>) {
    let mut ops = frame;
    ops.draw_backdrop(backdrop, dst, &[Rectangle::from_size(dst.size)])
        .expect("a backdrop draw");
}

/// The 16x16 frame on screen, as red, green, blue codes by row.
fn shown16(second: &SecondDevice, target: &Dmabuf) -> Vec<[u8; 3]> {
    let img = read_image(second, target);
    (0..16)
        .flat_map(|y| (0..16).map(move |x| (x, y)))
        .map(|(x, y)| {
            let [r, g, b, _] = img.rgba(x, y);
            [r, g, b]
        })
        .collect()
}

/// `inside` within `r` and `outside` elsewhere, on the 16x16 output.
fn rect16(r: Rectangle<i32, Physical>, inside: Rgb, outside: Rgb) -> Vec<[u8; 3]> {
    (0..16)
        .flat_map(|y| (0..16).map(move |x| (x, y)))
        .map(|at| (if contains(r, at) { inside } else { outside }).map(code))
        .collect()
}

/// ADR-003 decision 2: a backdrop draws only once the frame that captured it was submitted.
/// The captures of a frame dropped before `finish`, of a frame that leaves an unknown scene
/// unrepaired and of a frame whose plan koke-render refuses draw nothing in later frames,
/// with one warning (under Smithay such a draw breaks the rule that an invalidated output's
/// backdrops are new elements); a capture of a submitted frame draws its inverted backdrop
/// where it was captured.
#[test]
fn backdrops_of_frames_dropped_or_failed_draw_nothing() {
    let env = GpuTestEnv::new("backdrops_of_frames_dropped_or_failed_draw_nothing");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let mut output = scene_of(&mut vk, 16, 16);
    let target_bo = buffer(&env, 16, 16, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&target_bo, 16, 16, DrmFourcc::Xrgb8888);
    let (whole, region) = (phys(0, 0, 16, 16), phys(4, 4, 8, 8));

    let (dropped, failed) = {
        let mut view = vk.view(&mut output);
        let mut fb = view.bind(&mut target).expect("bind the target");
        let mut frame = frame16(&mut view, &mut fb);
        frame.clear(opaque(BACKGROUND), &[whole]).expect("clear");
        let dropped = capture(&mut frame, region);
        drop(frame);

        let mut frame = frame16(&mut view, &mut fb);
        frame
            .clear(opaque(BACKGROUND), &[phys(0, 0, 16, 8)])
            .expect("clear");
        let failed = capture(&mut frame, region);
        assert!(matches!(
            frame.finish(),
            Err(VkSmithayError::IncompleteSceneRepair)
        ));
        (dropped, failed)
    };

    output.set_encode(&pq());
    let refused = {
        let mut view = vk.view(&mut output);
        let mut fb = view.bind(&mut target).expect("bind the target");
        let mut frame = frame16(&mut view, &mut fb);
        frame.clear(opaque(BACKGROUND), &[whole]).expect("clear");
        let refused = capture(&mut frame, region);
        let result = frame.finish();
        assert!(
            matches!(&result, Err(VkSmithayError::Render(e)) if format!("{e:?}").contains("EncodeTarget")),
            "{result:?}"
        );
        refused
    };
    output.set_encode(&sdr());

    let ((), log) = capture_log(|| {
        let mut view = vk.view(&mut output);
        let mut fb = view.bind(&mut target).expect("bind the target");
        let mut frame = frame16(&mut view, &mut fb);
        frame.clear(opaque(SQUARE), &[whole]).expect("clear");
        for backdrop in [&dropped, &failed, &refused] {
            draw(&mut frame, backdrop, region);
        }
        frame.finish().expect("a frame").wait().expect("done");
    });
    let warned = log.lines(
        "a backdrop of an unsubmitted frame or of another scene draws nothing (warned once)",
    );
    assert_eq!(warned.len(), 1, "warned once: {warned:?}");
    assert_eq!(warned[0].level, tracing::Level::WARN);
    assert_eq!(
        shown16(&second, &target),
        rect16(region, SQUARE, SQUARE),
        "no backdrop was drawn"
    );

    let live = {
        let mut view = vk.view(&mut output);
        let mut fb = view.bind(&mut target).expect("bind the target");
        let mut frame = frame16(&mut view, &mut fb);
        frame.clear(opaque(BACKGROUND), &[whole]).expect("clear");
        let live = capture(&mut frame, region);
        frame.finish().expect("a frame").wait().expect("done");

        let mut frame = frame16(&mut view, &mut fb);
        frame.clear(opaque(SQUARE), &[whole]).expect("clear");
        draw(&mut frame, &live, region);
        frame.finish().expect("a frame").wait().expect("done");
        live
    };
    assert_eq!(
        shown16(&second, &target),
        rect16(region, invert(BACKGROUND), SQUARE),
        "the submitted capture draws in a later frame"
    );
    drop((dropped, failed, refused, live));
    drop((output, vk, second, target));
    env.finish();
}

/// A backdrop repairs an unknown scene only where it draws: one of a dropped frame repairs
/// nothing (the frame fails), one of a submitted frame repairs its captured area.
#[test]
fn a_backdrop_repairs_only_what_it_draws() {
    let env = GpuTestEnv::new("a_backdrop_repairs_only_what_it_draws");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let mut output = scene_of(&mut vk, 16, 16);
    let target_bo = buffer(&env, 16, 16, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&target_bo, 16, 16, DrmFourcc::Xrgb8888);
    let (whole, top, bottom) = (phys(0, 0, 16, 16), phys(0, 0, 16, 8), phys(0, 8, 16, 8));

    {
        let mut view = vk.view(&mut output);
        let mut fb = view.bind(&mut target).expect("bind the target");
        let mut frame = frame16(&mut view, &mut fb);
        frame.clear(opaque(BACKGROUND), &[whole]).expect("clear");
        let live = capture(&mut frame, bottom);
        frame.finish().expect("a frame").wait().expect("done");

        let mut frame = frame16(&mut view, &mut fb);
        frame.clear(opaque(BACKGROUND), &[whole]).expect("clear");
        let dead = capture(&mut frame, bottom);
        drop(frame);

        let mut frame = frame16(&mut view, &mut fb);
        frame.clear(opaque(SQUARE), &[top]).expect("clear");
        draw(&mut frame, &dead, bottom);
        assert!(
            matches!(frame.finish(), Err(VkSmithayError::IncompleteSceneRepair)),
            "a backdrop that draws nothing repairs nothing"
        );

        let mut frame = frame16(&mut view, &mut fb);
        frame.clear(opaque(SQUARE), &[top]).expect("clear");
        draw(&mut frame, &live, bottom);
        frame
            .finish()
            .expect("the backdrop repairs the bottom half")
            .wait()
            .expect("done");
        drop((live, dead));
    }
    assert_eq!(
        shown16(&second, &target),
        rect16(bottom, invert(BACKGROUND), SQUARE)
    );
    drop((output, vk, second, target));
    env.finish();
}

/// What a frame reads where it has drawn nothing is what the scene's memory held, or black in
/// a frame told to clear the scene first.
#[test]
fn a_scene_cleared_first_shows_nothing_of_what_it_held() {
    let env = GpuTestEnv::new("a_scene_cleared_first_shows_nothing_of_what_it_held");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let mut output = scene_of(&mut vk, 16, 16);
    let target_bo = buffer(&env, 16, 16, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&target_bo, 16, 16, DrmFourcc::Xrgb8888);
    let (whole, bottom) = (phys(0, 0, 16, 16), phys(0, 8, 16, 8));
    for (clears, held) in [(false, BACKGROUND), (true, [0.0; 3])] {
        if clears {
            output.clear_first();
        }
        {
            let mut view = vk.view(&mut output);
            let mut fb = view.bind(&mut target).expect("bind the target");
            if !clears {
                let mut frame = frame16(&mut view, &mut fb);
                frame.clear(opaque(BACKGROUND), &[whole]).expect("clear");
                frame.finish().expect("a frame").wait().expect("done");
            }
            let mut frame = frame16(&mut view, &mut fb);
            let under = capture(&mut frame, bottom);
            frame.clear(opaque(SQUARE), &[whole]).expect("clear");
            draw(&mut frame, &under, bottom);
            frame.finish().expect("a frame").wait().expect("done");
        }
        assert_eq!(
            shown16(&second, &target),
            rect16(bottom, invert(held), SQUARE),
            "cleared: {clears}"
        );
    }
    drop((output, vk, second, target));
    env.finish();
}
