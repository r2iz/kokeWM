// SPDX-License-Identifier: GPL-3.0-or-later
//! Aero's elements on the GPU through the app's path (m6-plan U8's L3 and its notes; C-44,
//! C-45, C-53): windows' decorations painted into Aero's elements over a busy background,
//! drawn by Smithay's damage tracker into one target frame after frame (at its age, so the
//! glasses blur again only when what they read changed, and draw their kept blurs
//! otherwise), each frame read back and compared with the CPU reference's full frame of the
//! same scene (the same elements recorded and replayed through the adapter's conversions):
//!
//! - a glass under a translucent client blurs what lies behind the window, and the client's
//!   pixels show it (C-45 `aero_glass_under_a_translucent_client`),
//! - over an opaque client the glass is the frame alone,
//! - three windows whose glasses overlap, as the lower ones change (the CP-M6-1 note's
//!   three-glass scene, through the app),
//! - a glass read under an occluding window above it (C-53 `aero_blur_under_an_occluded_window`),
//! - gradient and image fills, a glow added and fills screened and multiplied (C-44),
//! - fills and what is cut around the client while an effect maps and fades their window
//!   (J-12546): as the window drawn there, at its alpha, without seams,
//! - a device rebuild: the next renderer blurs the same pixels, one device is left,
//! - a glass past the output's blur area (judgment-log 134): it draws the blur it kept, as
//!   the GPU drew it before, after a change under it, and blurs again in turn; after a move
//!   or on another render epoch it has none to draw, and its tint shows alone.
//!
//! The windows' glasses are admitted as the app's frames admit them (`admit_frame`, the
//! frontmost window's first), within twice the output's pixels or a test's blur area.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use koke_geom::{Affine2, Homography, OutputPhysical, Point, Scale120};
use koke_gpu::census_keys::DEVICES;
use koke_gpu::testing::GpuTestEnv;
use koke_render::EncodeDamage;
use koke_render::reference::{Image8, RefTexture, Tolerance, compare, write_ppm};
use koke_resource::census::Census;
use koke_time::MonoTime;
use koke_ui::{
    AtRest, Backdrop, Blend, Color, Combination, Content, Decoration, Direction, Fill,
    FixedAdvance, Gradient, GradientShape, ImageFill, Insets, LayoutInput, Length, Node,
    PointerState, Selection, Shadow, Sides, Stop, Style, Tree, UiScene, WindowFacts, WindowSize,
    layout,
};
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::damage::{Error as DamageError, OutputDamageTracker};
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::backend::renderer::{Bind, Color32F, ImportMem};
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer as BufferCoords, Physical, Rectangle, Scale, Transform};

use super::generations::own_device;
use super::{buffer, linear_dmabuf, phys, scene_of};
use crate::app::effects::kept::{KeptGlasses, REFRESH_AFTER_FRAMES};
use crate::elements::effect::EffectRenderer;
use crate::elements::scene::EffectNamespace;
use crate::elements::ui::aero::{AeroFrame, BackdropTable, ClientCover, FrameWindow, admit_frame};
use crate::elements::ui::{
    UiDraw, UiElement, UiElementIds, UiImage, UiOps, UiPlace, UiTextBands, UiTextRun, UiUnder,
    scene_pieces, ui_elements,
};
use crate::input::OutputId;
use crate::output::OutputViewSource;
use crate::testkit::recording::{
    RecordedFrame, RecordingFramebuffer, RecordingRenderer, RecordingTexture,
};
use crate::vk_smithay::frame::aero as ops;
use crate::vk_smithay::frame::is_blur_allocation;
use crate::vk_smithay::testing::{image, read_image};
use crate::vk_smithay::texture::VkTexture;
use crate::vk_smithay::{OutputScene, VkRenderer, VkSmithayError};
use crate::wm::WindowId;

const W: i32 = 256;
const H: i32 = 160;
const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);

/// An element of the tests' outputs: a decoration's, or a solid (a client, the background).
enum Scene<R: EffectRenderer> {
    Ui(UiElement<R>),
    Solid(SolidColorRenderElement),
}

impl<R: EffectRenderer> Element for Scene<R> {
    fn id(&self) -> &Id {
        match self {
            Self::Ui(e) => e.id(),
            Self::Solid(e) => e.id(),
        }
    }

    fn current_commit(&self) -> CommitCounter {
        match self {
            Self::Ui(e) => e.current_commit(),
            Self::Solid(e) => e.current_commit(),
        }
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        match self {
            Self::Ui(e) => e.src(),
            Self::Solid(e) => e.src(),
        }
    }

    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        match self {
            Self::Ui(e) => e.geometry(scale),
            Self::Solid(e) => e.geometry(scale),
        }
    }

    fn damage_since(
        &self,
        scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        match self {
            Self::Ui(e) => e.damage_since(scale, commit),
            Self::Solid(e) => e.damage_since(scale, commit),
        }
    }

    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        match self {
            Self::Ui(e) => e.opaque_regions(scale),
            Self::Solid(e) => e.opaque_regions(scale),
        }
    }

    fn alpha(&self) -> f32 {
        match self {
            Self::Ui(e) => e.alpha(),
            Self::Solid(e) => e.alpha(),
        }
    }

    fn is_framebuffer_effect(&self) -> bool {
        match self {
            Self::Ui(e) => e.is_framebuffer_effect(),
            Self::Solid(_) => false,
        }
    }
}

impl<R: EffectRenderer> RenderElement<R> for Scene<R> {
    fn capture_framebuffer(
        &self,
        frame: &mut R::Frame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        cache: &UserDataMap,
    ) -> Result<(), R::Error> {
        match self {
            Self::Ui(e) => e.capture_framebuffer(frame, src, dst, cache),
            Self::Solid(_) => Ok(()),
        }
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
        match self {
            Self::Ui(e) => e.draw(frame, src, dst, damage, opaque_regions, cache),
            Self::Solid(e) => {
                RenderElement::<R>::draw(e, frame, src, dst, damage, opaque_regions, cache)
            }
        }
    }
}

/// A solid of a kept id.
#[derive(Clone)]
struct Part {
    id: Id,
    at: Rectangle<i32, Physical>,
    color: Color32F,
    commit: CommitCounter,
}

impl Part {
    fn new(at: Rectangle<i32, Physical>, color: Color32F) -> Self {
        Self {
            id: Id::new(),
            at,
            color,
            commit: CommitCounter::default(),
        }
    }

    fn element(&self) -> SolidColorRenderElement {
        SolidColorRenderElement::new(
            self.id.clone(),
            self.at,
            self.commit,
            self.color,
            Kind::Unspecified,
        )
    }

    fn moved(&mut self, to: Rectangle<i32, Physical>) {
        self.at = to;
        self.commit.increment();
    }
}

/// The app's side for the tests: plain premultiplied colors (the tint ignored), the opacity
/// as a texture's tint, no text, the declared images of `images`, and the output's frame.
struct Draw<T> {
    images: HashMap<Vec<u8>, UiImage<T>>,
    frame: Option<AeroFrame>,
}

impl<T: Clone> UiDraw<T> for Draw<T> {
    fn shape_color(&self, color: Color, opacity: f32, _tint: Color) -> Color32F {
        let [r, g, b, a] = color.rgba().map(|c| f32::from(c) / 255.0);
        let a = a * opacity;
        Color32F::new(r * a, g * a, b * a, a)
    }

    fn texture_tint(&self, opacity: f32, _tint: Color) -> [f32; 4] {
        [opacity; 4]
    }

    fn text(&mut self, _run: &UiTextRun<'_>) -> Option<UiTextBands<T>> {
        None
    }

    fn image(&mut self, key: &[u8]) -> Option<UiImage<T>> {
        self.images.get(key).cloned()
    }

    fn aero(&mut self) -> Option<&mut AeroFrame> {
        self.frame.as_mut()
    }
}

/// A decoration: a frame 6 px wide around a client of `client` px and a bar of 24 above it,
/// its root painted with `root` and its bar with `bar`.
fn decoration(root: Style, bar: Style, client: (u32, u32)) -> UiScene {
    let bar = Node::new(2, Content::Box).with_style(Style {
        height: Some(Length::Px(24.0)),
        ..bar
    });
    let area = Node::new(3, Content::ClientArea).with_style(Style {
        grow: Some(1.0),
        ..Style::default()
    });
    let root = Node::boxed(1, vec![bar, area]).with_style(Style {
        direction: Some(Direction::Column),
        corner_radius: Some(6.0),
        padding: Some(Sides {
            top: 0.0,
            right: 6.0,
            bottom: 6.0,
            left: 6.0,
        }),
        ..root
    });
    let tree = Arc::new(
        Tree::new(Decoration {
            insets: Insets {
                top: 24,
                right: 6,
                bottom: 6,
                left: 6,
            },
            root,
            ..Decoration::default()
        })
        .expect("a tree"),
    );
    let facts = WindowFacts::default();
    let selection = Selection::new(&tree, Combination(0), &PointerState::default());
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts,
        WindowSize {
            width: client.0,
            height: client.1,
        },
        &FixedAdvance::default(),
    );
    UiScene::new(&tree, &selection, &layout(&input), &facts, &AtRest)
}

fn glass(radius: f32, tint: Color, saturation: f32) -> Style {
    Style {
        backdrop: Some(Backdrop {
            blur_radius: radius,
            saturation: Some(saturation),
            tint,
            under_client: None,
        }),
        ..Style::default()
    }
}

/// A window of the scene: its decoration, where it lies, and its client (a solid), and how
/// an effect draws its decoration (its map and alpha), if one does.
#[derive(Clone)]
struct Window {
    scene: UiScene,
    place: UiPlace,
    client: Part,
    under: Option<(Homography<OutputPhysical, OutputPhysical>, f32)>,
}

impl Window {
    fn new(id: u32, scene: UiScene, at: (f64, f64), client: Color32F) -> Self {
        Self::at_scale(id, scene, at, 120, client)
    }

    /// [`Self::new`] on an output of the scale `wire` (in 1/120).
    fn at_scale(id: u32, scene: UiScene, at: (f64, f64), wire: u32, client: Color32F) -> Self {
        let place = UiPlace {
            window: WindowId::from_parts(id, 1),
            origin: Point::new(at.0, at.1),
            scale: Scale120::from_wire(wire).expect("a scale"),
        };
        let r = place.rect(scene.client());
        let client = Part::new(
            phys(
                r.left().round() as i32,
                r.top().round() as i32,
                r.width().round() as i32,
                r.height().round() as i32,
            ),
            client,
        );
        Self {
            scene,
            place,
            client,
            under: None,
        }
    }

    /// The window as an effect draws it: its decoration mapped by `map`, at `alpha`.
    fn under(self, map: &Affine2<OutputPhysical>, alpha: f32) -> Self {
        Self {
            under: Some((map.homography(), alpha)),
            ..self
        }
    }
}

/// What the tests draw: a busy background (stripes and a moving square), windows lowest
/// first, and an occluder above them all.
#[derive(Clone)]
struct World {
    stripes: Vec<Part>,
    square: Part,
    windows: Vec<Window>,
    occluder: Option<Part>,
}

impl World {
    fn new(windows: Vec<Window>) -> Self {
        let colors = [
            Color32F::new(0.9, 0.2, 0.1, 1.0),
            Color32F::new(0.1, 0.6, 0.9, 1.0),
            Color32F::new(0.95, 0.9, 0.2, 1.0),
            Color32F::new(0.2, 0.15, 0.3, 1.0),
        ];
        let stripes = (0..W / 8)
            .map(|i| Part::new(phys(8 * i, 0, 8, H), colors[i as usize % 4]))
            .collect();
        Self {
            stripes,
            square: Part::new(phys(4, 130, 12, 12), Color32F::new(1.0, 1.0, 1.0, 1.0)),
            windows,
            occluder: None,
        }
    }

    /// The elements of the world for a renderer of `R`, front to back, the images of
    /// `images`, the glasses blurring if `blurs`, within twice the output's pixels.
    fn elements<R: EffectRenderer>(
        &self,
        images: &HashMap<Vec<u8>, UiImage<R::TextureId>>,
        ids: &mut UiElementIds,
        blurs: bool,
    ) -> Vec<Scene<R>>
    where
        R::TextureId: Clone,
    {
        self.elements_in(images, ids, AeroFrame::new((W, H).into(), blurs))
            .0
    }

    /// As [`Self::elements`], the windows' glasses admitted to `frame` as the app's frame
    /// admits them (each window's pieces made, lowest window first, then its glasses admitted
    /// in one pass from the front: `admit_frame`); the frame, as it was left.
    fn elements_in<R: EffectRenderer>(
        &self,
        images: &HashMap<Vec<u8>, UiImage<R::TextureId>>,
        ids: &mut UiElementIds,
        mut frame: AeroFrame,
    ) -> (Vec<Scene<R>>, AeroFrame)
    where
        R::TextureId: Clone,
    {
        let mut draw = Draw {
            images: images.clone(),
            frame: None,
        };
        let mut made = Vec::new();
        for w in &self.windows {
            frame.window(
                w.place.window,
                ClientCover::of_elements([&w.client.element()], Scale::from(1.0)),
            );
            draw.frame = Some(frame);
            made.push(scene_pieces(
                &w.scene,
                &w.place,
                &mut draw,
                ids,
                &mut UiOps::per_frame(),
                false,
            ));
            frame = draw.frame.take().expect("the frame");
        }
        let mut windows: Vec<FrameWindow<'_, R::TextureId>> = self
            .windows
            .iter()
            .zip(made.iter_mut())
            .rev()
            .map(|(w, pieces)| FrameWindow {
                holder: w.place.window.into(),
                drawn: true,
                pieces,
            })
            .collect();
        admit_frame(&mut frame, &mut windows);
        drop(windows);
        let mut out = Vec::new();
        if let Some(o) = &self.occluder {
            out.push(Scene::Solid(o.element()));
        }
        for (w, pieces) in self.windows.iter().zip(&made).rev() {
            out.push(Scene::Solid(w.client.element()));
            let under = w.under.as_ref().map(|(map, alpha)| UiUnder {
                map,
                alpha: *alpha,
                effects: EffectNamespace::default(),
            });
            out.extend(ui_elements::<R>(pieces, under).into_iter().map(Scene::Ui));
        }
        out.push(Scene::Solid(self.square.element()));
        out.extend(self.stripes.iter().rev().map(|s| Scene::Solid(s.element())));
        (out, frame)
    }
}

/// The output of [`Kept`]'s kept blurs.
const KEPT_OUTPUT: OutputId = OutputId(1);

/// The output's kept blurs over a test's frames, as the effects keep them (`KeptGlasses`: told
/// what each frame made, and after it the scene's stale glasses), on a clock of 144 Hz frames;
/// the blur area the next frame admits within (`None`: twice the output's pixels) and the
/// render epoch it draws at.
struct Kept {
    glasses: KeptGlasses,
    now: MonoTime,
    area: Option<u64>,
    epoch: u64,
}

impl Kept {
    fn new() -> Self {
        Self {
            glasses: KeptGlasses::default(),
            now: MonoTime::ORIGIN,
            area: None,
            epoch: 0,
        }
    }
}

/// The GPU side: a renderer, its output's scene, a target and one damage tracker.
struct Gpu {
    vk: VkRenderer,
    output: OutputScene,
    target: Dmabuf,
    _bo: koke_gpu::testing::TestBuffer,
    tracker: OutputDamageTracker,
    ids: UiElementIds,
    age: usize,
    images: HashMap<Vec<u8>, UiImage<VkTexture>>,
}

impl Gpu {
    fn new(env: &GpuTestEnv, mut vk: VkRenderer) -> Self {
        let output = scene_of(&mut vk, W, H);
        let bo = buffer(env, W as u32, H as u32, DrmFourcc::Xrgb8888);
        let target = linear_dmabuf(&bo, W, H, DrmFourcc::Xrgb8888);
        Self {
            vk,
            output,
            target,
            _bo: bo,
            tracker: OutputDamageTracker::new((W, H), 1.0, Transform::Normal),
            ids: UiElementIds::default(),
            age: 0,
            images: HashMap::new(),
        }
    }

    /// Uploads the declared image `key` of `pixels` (ABGR8888, premultiplied).
    fn image(&mut self, key: &[u8], (w, h): (u32, u32), pixels: &[u8]) {
        let texture = self
            .vk
            .import_memory(
                pixels,
                DrmFourcc::Abgr8888,
                (w as i32, h as i32).into(),
                false,
            )
            .expect("an image");
        self.images.insert(
            key.to_vec(),
            UiImage {
                texture,
                size: (w, h),
            },
        );
    }

    /// Draws a frame of `world` at the target's age; the target as read back.
    fn frame(
        &mut self,
        second: &koke_gpu::testing::SecondDevice,
        world: &World,
        blurs: bool,
    ) -> Image8 {
        self.try_frame(second, world, blurs).expect("a frame")
    }

    /// As `frame`; a failed frame's error, after which the next frame draws all of the
    /// target again (a new damage tracker, as the app's invalidation gives).
    fn try_frame(
        &mut self,
        second: &koke_gpu::testing::SecondDevice,
        world: &World,
        blurs: bool,
    ) -> Result<Image8, DamageError<VkSmithayError>> {
        self.try_frame_in(second, world, AeroFrame::new((W, H).into(), blurs))
            .map(|(image, _)| image)
    }

    /// Draws a frame of `world` at the target's age, its glasses admitted to `kept`'s frame
    /// (its blur area, its render epoch on the output's table, its view of the kept blurs), as
    /// the app draws it: what the frame made is told to `kept`, and after it the scene's stale
    /// glasses. The target as read back, and whether the output is asked to draw again.
    fn frame_kept(
        &mut self,
        second: &koke_gpu::testing::SecondDevice,
        world: &World,
        kept: &mut Kept,
    ) -> (Image8, bool) {
        let table = BackdropTable::new(self.output.backdrops().generation()).at_epoch(kept.epoch);
        let mut frame = AeroFrame::new((W, H).into(), true)
            .drawn_with(table)
            .with_kept(kept.glasses.view(KEPT_OUTPUT, kept.now));
        if let Some(area) = kept.area {
            frame = frame.with_blur_area(area);
        }
        let (shown, frame) = self.try_frame_in(second, world, frame).expect("a frame");
        kept.glasses.made(KEPT_OUTPUT, frame.kept_report());
        let stale = self
            .output
            .backdrops()
            .stale_glasses()
            .into_iter()
            .map(|(id, marks)| (id.0, marks));
        let redraw = kept.glasses.frame_done(KEPT_OUTPUT, stale, kept.now);
        kept.now = kept
            .now
            .checked_add(Duration::from_micros(6_944))
            .expect("a time");
        (shown, redraw)
    }

    /// The output's render state is invalidated (as on another render epoch): the next frame
    /// draws all of the target again (a new damage tracker).
    fn invalidate(&mut self) {
        self.tracker = OutputDamageTracker::new((W, H), 1.0, Transform::Normal);
        self.age = 0;
    }

    /// As `try_frame`, the glasses admitted to `frame`; the frame, as it was left.
    fn try_frame_in(
        &mut self,
        second: &koke_gpu::testing::SecondDevice,
        world: &World,
        frame: AeroFrame,
    ) -> Result<(Image8, AeroFrame), DamageError<VkSmithayError>> {
        let (elements, frame) = world.elements_in(&self.images, &mut self.ids, frame);
        let drawn = {
            let mut view = self.vk.view(&mut self.output);
            let mut fb = view.bind(&mut self.target).expect("bind the target");
            self.tracker
                .render_output(&mut view, &mut fb, self.age, &elements, CLEAR)
                .map(|result| result.sync.wait().expect("the frame completes"))
        };
        if let Err(e) = drawn {
            self.invalidate();
            return Err(e);
        }
        self.age = 1;
        Ok((read_image(second, &self.target), frame))
    }
}

/// A declared image of the tests: its key, size and pixels (ABGR8888, premultiplied).
type DeclaredImage = (Vec<u8>, (u32, u32), Vec<u8>);

/// The CPU reference of a full frame of `world`: its elements recorded with a fresh tracker,
/// each recorded call converted as the adapter converts it and drawn on the reference.
fn reference(world: &World, images: &[DeclaredImage], blurs: bool) -> Image8 {
    let mut renderer = RecordingRenderer::new();
    let mut pixels: HashMap<u64, Image8> = HashMap::new();
    let mut recorded: HashMap<Vec<u8>, UiImage<RecordingTexture>> = HashMap::new();
    for (key, (w, h), bytes) in images {
        let texture = renderer
            .import_memory(
                bytes,
                DrmFourcc::Abgr8888,
                (*w as i32, *h as i32).into(),
                false,
            )
            .expect("an image");
        let at = |x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
        };
        pixels.insert(texture.id(), image(*w, *h, DrmFourcc::Abgr8888, at));
        recorded.insert(
            key.clone(),
            UiImage {
                texture,
                size: (*w, *h),
            },
        );
    }
    let elements =
        world.elements::<RecordingRenderer>(&recorded, &mut UiElementIds::default(), blurs);
    let mut fb = RecordingFramebuffer::new((W, H).into());
    let mut tracker = OutputDamageTracker::new((W, H), 1.0, Transform::Normal);
    tracker
        .render_output(&mut renderer, &mut fb, 0, &elements, CLEAR)
        .expect("the recording renderer does not fail");
    let frame = renderer.take_frames().pop().expect("a frame");
    draw_recorded(&frame, &pixels)
}

/// Draws the recorded `frame` on the CPU reference, as the adapter would.
fn draw_recorded(frame: &RecordedFrame, pixels: &HashMap<u64, Image8>) -> Image8 {
    let texture = |t: &RecordingTexture| RefTexture {
        image: pixels[&t.id()].clone(),
    };
    ops::reference_of(frame, texture).finish(&EncodeDamage::Full, None)
}

/// `actual` is `expected` within `tol` (the blurs' filtered tolerance, or the shapes' and
/// paints' edged one); else the two images go to the artifacts.
fn check_within(
    env: &GpuTestEnv,
    name: &str,
    expected: &Image8,
    actual: &Image8,
    tol: Tolerance,
) -> Result<(), String> {
    compare(expected, actual, tol).map_err(|diff| {
        let dir = env.artifact_dir();
        for (what, img) in [("expected", expected), ("actual", actual)] {
            let _ = write_ppm(&dir.join(format!("{name}-{what}.ppm")), img);
        }
        format!("{name}: {diff:?}")
    })
}

fn check(env: &GpuTestEnv, name: &str, expected: &Image8, actual: &Image8) -> Result<(), String> {
    check_within(env, name, expected, actual, Tolerance::FILTERED)
}

fn assert_ok(failures: Vec<String>) {
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn gpu(env: &GpuTestEnv) -> VkRenderer {
    super::renderer(env)
}

const TINT: Color = Color(0x1020_4040);

/// A glass under a translucent client blurs what lies behind the window: the client's pixels
/// show the blur (they differ from the same window without a glass), and every frame is the
/// reference's; over an opaque client the glass is the frame alone and the client shows as
/// it is (C-45).
#[test]
fn aero_glass_under_a_translucent_client() {
    let env = GpuTestEnv::new("aero_glass_under_a_translucent_client");
    let second = env.second_device();
    let mut g = Gpu::new(&env, gpu(&env));
    let mut failures = Vec::new();
    let translucent = Color32F::new(0.1, 0.1, 0.1, 0.4);
    let scene = decoration(glass(5.0, TINT, 1.0), Style::default(), (120, 70));
    let mut world = World::new(vec![Window::new(
        1,
        scene.clone(),
        (30.0, 20.0),
        translucent,
    )]);
    for step in 0..3 {
        if step == 1 {
            // Under the window, within the glass's read.
            world.square.moved(phys(60, 60, 12, 12));
        }
        let shown = g.frame(&second, &world, true);
        let expected = reference(&world, &[], true);
        failures.extend(check(&env, &format!("translucent-{step}"), &expected, &shown).err());
        if step == 0 {
            // The same window whose glass is its tint alone: the client's pixels differ
            // across the stripes behind it (they show the blur, not the stripes as they are).
            let plain = World::new(vec![Window::new(
                1,
                decoration(glass(0.0, TINT, 1.0), Style::default(), (120, 70)),
                (30.0, 20.0),
                translucent,
            )]);
            let unblurred = reference(&plain, &[], true);
            let client = world.windows[0].client.at;
            let y = client.loc.y as u32 + 30;
            let differ = (0..client.size.w as u32)
                .map(|dx| client.loc.x as u32 + dx)
                .filter(|&x| shown.rgba(x, y) != unblurred.rgba(x, y))
                .count();
            assert!(
                differ * 2 > client.size.w as usize,
                "the client's pixels show the blur behind it: {differ} of {}",
                client.size.w
            );
        }
    }
    // An opaque client: the frame alone blurs, the client shows as it is.
    let opaque = Color32F::new(0.3, 0.5, 0.2, 1.0);
    let mut world = World::new(vec![Window::new(2, scene, (30.0, 20.0), opaque)]);
    let shown = g.frame(&second, &world, true);
    failures.extend(check(&env, "opaque", &reference(&world, &[], true), &shown).err());
    world.square.moved(phys(80, 60, 12, 12));
    let shown = g.frame(&second, &world, true);
    failures.extend(check(&env, "opaque-moved", &reference(&world, &[], true), &shown).err());
    assert_ok(failures);
    drop((g, second));
    env.finish();
}

/// Three windows whose glasses overlap (each reads the lower's tinted glass and client):
/// the frames as the background under the lowest changes, a window moves, and the screen
/// rests, each the reference's (the CP-M6-1 note's three-glass scene through the app); and
/// with the output's blur fallen back, the tint alone.
#[test]
fn aero_three_glasses_through_the_app() {
    let env = GpuTestEnv::new("aero_three_glasses_through_the_app");
    let second = env.second_device();
    let mut g = Gpu::new(&env, gpu(&env));
    let mut failures = Vec::new();
    let translucent = Color32F::new(0.15, 0.1, 0.05, 0.5);
    let opaque = Color32F::new(0.8, 0.8, 0.75, 1.0);
    let make = |r: f32| decoration(glass(r, TINT, 1.3), Style::default(), (80, 50));
    let mut world = World::new(vec![
        Window::new(1, make(4.0), (10.0, 10.0), translucent),
        Window::new(2, make(6.0), (60.0, 40.0), opaque),
        Window::new(3, make(3.0), (170.0, 30.0), translucent),
    ]);
    for step in 0..5 {
        match step {
            // Left of the lowest window's box, within what its glass reads.
            1 => world.square.moved(phys(2, 40, 6, 10)),
            2 => {
                let w = &mut world.windows[2];
                *w = Window::new(3, w.scene.clone(), (150.0, 60.0), translucent);
            }
            _ => {}
        }
        let shown = g.frame(&second, &world, true);
        let expected = reference(&world, &[], true);
        failures.extend(check(&env, &format!("three-{step}"), &expected, &shown).err());
    }
    let shown = g.frame(&second, &world, false);
    failures.extend(
        check(
            &env,
            "three-fallen-back",
            &reference(&world, &[], false),
            &shown,
        )
        .err(),
    );
    let shown = g.frame(&second, &world, true);
    failures.extend(check(&env, "three-probe", &reference(&world, &[], true), &shown).err());
    assert_ok(failures);
    drop((g, second));
    env.finish();
}

/// A glass read under an opaque window above it: what lies below it there is drawn before
/// it reads (C-53 `aero_blur_under_an_occluded_window`).
#[test]
fn aero_blur_under_an_occluded_window() {
    let env = GpuTestEnv::new("aero_blur_under_an_occluded_window");
    let second = env.second_device();
    let mut g = Gpu::new(&env, gpu(&env));
    let mut failures = Vec::new();
    let scene = decoration(glass(6.0, TINT, 1.0), Style::default(), (100, 60));
    let mut world = World::new(vec![Window::new(
        1,
        scene,
        (20.0, 20.0),
        Color32F::new(0.1, 0.1, 0.1, 0.5),
    )]);
    // Right of the glass's box (which ends at x 132), over what it reads there.
    world.occluder = Some(Part::new(
        phys(134, 10, 60, 90),
        Color32F::new(0.2, 0.7, 0.3, 1.0),
    ));
    for step in 0..3 {
        if step == 1 {
            world.square.moved(phys(136, 60, 6, 6));
        }
        if step == 2 {
            world.square.moved(phys(110, 70, 8, 8));
        }
        let shown = g.frame(&second, &world, true);
        failures.extend(
            check(
                &env,
                &format!("occluded-{step}"),
                &reference(&world, &[], true),
                &shown,
            )
            .err(),
        );
    }
    assert_ok(failures);
    drop((g, second));
    env.finish();
}

/// The checkered 8 × 8 image of the fills, premultiplied ABGR8888.
fn checker() -> Vec<u8> {
    (0..64)
        .flat_map(|i| {
            let (x, y) = (i % 8, i / 8);
            if (x / 2 + y / 2) % 2 == 0 {
                [200u8, 40, 40, 255]
            } else {
                [20, 40, 160, 200]
            }
        })
        .collect()
}

/// Gradient and image fills (fixed to the node, the window and the screen; stretched,
/// tiled, covering), a glow added and fills screened and multiplied: the reference's (C-44
/// at the app's path; koke-render's L3 holds the paints' and blends' formulas on SDR and HDR).
#[test]
fn aero_fills_and_blends_match_the_reference() {
    let env = GpuTestEnv::new("aero_fills_and_blends_match_the_reference");
    let second = env.second_device();
    let mut g = Gpu::new(&env, gpu(&env));
    let key = vec![7u8; 4];
    let pixels = checker();
    g.image(&key, (8, 8), &pixels);
    let images = [(key.clone(), (8u32, 8u32), pixels)];
    let stops = vec![
        Stop {
            offset: 0.0,
            color: Color(0xFF40_20FF),
        },
        Stop {
            offset: 0.6,
            color: Color(0x20C0_FF80),
        },
        Stop {
            offset: 1.0,
            color: Color(0x2020_FF00),
        },
    ];
    let fill = |anchor, fit| {
        Fill::Image(ImageFill {
            image_key: key.clone(),
            anchor: Some(anchor),
            fit: Some(fit),
            opacity: Some(0.8),
        })
    };
    let windows = vec![
        Window::new(
            1,
            decoration(
                Style {
                    fill: Some(Fill::Gradient(Gradient {
                        shape: Some(GradientShape::Linear(120.0)),
                        stops: stops.clone(),
                    })),
                    ..Style::default()
                },
                Style {
                    fill: Some(fill(koke_ui::Anchor::Node, koke_ui::Fit::Tile)),
                    blend: Some(Blend::Screen),
                    shadows: Some(vec![Shadow {
                        color: Color(0xFFE0_8090),
                        radius: 5.0,
                        offset_x: 0.0,
                        offset_y: 0.0,
                        spread: 2.0,
                        blend: Some(Blend::Add),
                    }]),
                    ..Style::default()
                },
                (70, 40),
            ),
            (12.0, 12.0),
            Color32F::new(0.3, 0.3, 0.3, 1.0),
        ),
        Window::new(
            2,
            decoration(
                Style {
                    fill: Some(Fill::Gradient(Gradient {
                        shape: Some(GradientShape::Radial(koke_ui::Radial {
                            center: Some(koke_ui::Origin { x: 0.3, y: 0.2 }),
                            radius: 0.7,
                        })),
                        stops,
                    })),
                    blend: Some(Blend::Multiply),
                    ..Style::default()
                },
                Style {
                    fill: Some(fill(koke_ui::Anchor::Screen, koke_ui::Fit::Cover)),
                    ..Style::default()
                },
                (80, 50),
            ),
            (120.0, 40.0),
            Color32F::new(0.3, 0.3, 0.3, 1.0),
        ),
        Window::new(
            3,
            decoration(
                Style::default(),
                Style {
                    fill: Some(fill(koke_ui::Anchor::Window, koke_ui::Fit::Stretch)),
                    ..Style::default()
                },
                (60, 30),
            ),
            (20.0, 100.0),
            Color32F::new(0.3, 0.3, 0.3, 1.0),
        ),
    ];
    let world = World::new(windows);
    let shown = g.frame(&second, &world, true);
    let expected = reference(&world, &images, true);
    let failures = check_within(&env, "fills", &expected, &shown, Tolerance::EDGED)
        .err()
        .into_iter()
        .collect();
    assert_ok(failures);
    drop((g, second));
    env.finish();
}

/// A glass past its output's blur budget (m6-plan 4.11: the blur images' 64 MiB, set here
/// below one glass's image): the frame fails as its blur images' memory running out, the
/// error that falls the output's blur back to the tint (`Effects::blur_allocation_failed`);
/// the next frame, the glass's tint alone, is the reference's; with room again, it blurs.
#[test]
fn aero_a_glass_past_the_blur_budget_falls_back_to_its_tint() {
    let env = GpuTestEnv::new("aero_a_glass_past_the_blur_budget_falls_back_to_its_tint");
    let second = env.second_device();
    let mut g = Gpu::new(&env, gpu(&env));
    let mut failures = Vec::new();
    let scene = decoration(glass(5.0, TINT, 1.0), Style::default(), (120, 70));
    let world = World::new(vec![Window::new(
        1,
        scene,
        (30.0, 20.0),
        Color32F::new(0.1, 0.1, 0.1, 0.4),
    )]);
    g.output.parts_mut().1.set_blur_budget(1024);
    match g.try_frame(&second, &world, true) {
        Err(DamageError::Rendering(e)) if is_blur_allocation(&e) => {}
        Err(e) => panic!("not the blur's images: {e:?}"),
        Ok(_) => panic!("the frame blurred past the budget"),
    }
    let shown = g.frame(&second, &world, false);
    failures.extend(check(&env, "tint", &reference(&world, &[], false), &shown).err());
    g.output
        .parts_mut()
        .1
        .set_blur_budget(koke_render::BLUR_BYTES);
    let shown = g.frame(&second, &world, true);
    failures.extend(check(&env, "blurred", &reference(&world, &[], true), &shown).err());
    assert_ok(failures);
    drop((g, second));
    env.finish();
}

/// An opaque 8 × 8 image of 16 colors in 2 × 2 cells, premultiplied ABGR8888.
fn opaque_cells() -> Vec<u8> {
    (0..64)
        .flat_map(|i| {
            let (x, y) = (i % 8 / 2, i / 8 / 2);
            [(x * 70) as u8, (y * 70) as u8, ((x + y) * 30) as u8, 255]
        })
        .collect()
}

/// An image fixed to the window or the screen stays where the window or the screen has it
/// while the node's own transform (1 px moved, scaled, turned) moves the node over it; one
/// fixed to the node moves with it; each frame is the reference's (ADR-031 decision 38).
/// A pixel the node covers whole shows the same over a black and a white background.
#[test]
fn aero_images_fixed_to_the_window_or_the_screen_stay_under_the_nodes_transform() {
    let env = GpuTestEnv::new(
        "aero_images_fixed_to_the_window_or_the_screen_stay_under_the_nodes_transform",
    );
    let second = env.second_device();
    let mut g = Gpu::new(&env, gpu(&env));
    let key = vec![9u8; 4];
    let pixels = opaque_cells();
    g.image(&key, (8, 8), &pixels);
    let images = [(key.clone(), (8u32, 8u32), pixels)];
    let transforms: [(&str, Style); 4] = [
        ("still", Style::default()),
        (
            "moved",
            Style {
                offset: Some(koke_ui::Vec2 { x: 1.0, y: 0.0 }),
                ..Style::default()
            },
        ),
        (
            "scaled",
            Style {
                scale: Some(koke_ui::Vec2 { x: 1.2, y: 1.2 }),
                ..Style::default()
            },
        ),
        (
            "turned",
            Style {
                rotation: Some(8.0),
                ..Style::default()
            },
        ),
    ];
    let world_of = |anchor, fit, moved: &Style, background: Color32F| {
        let bar = Style {
            fill: Some(Fill::Image(ImageFill {
                image_key: key.clone(),
                anchor: Some(anchor),
                fit: Some(fit),
                opacity: Some(1.0),
            })),
            ..moved.clone()
        };
        let mut world = World::new(vec![Window::new(
            1,
            decoration(Style::default(), bar, (140, 80)),
            (40.0, 24.0),
            Color32F::new(0.0, 0.0, 0.0, 0.0),
        )]);
        world.stripes = vec![Part::new(phys(0, 0, W, H), background)];
        world.square = Part::new(phys(0, 0, 1, 1), background);
        world
    };
    let black = Color32F::new(0.0, 0.0, 0.0, 1.0);
    let white = Color32F::new(1.0, 1.0, 1.0, 1.0);
    let mut failures = Vec::new();
    for (anchor, fit) in [
        (koke_ui::Anchor::Window, koke_ui::Fit::Stretch),
        (koke_ui::Anchor::Screen, koke_ui::Fit::Cover),
        (koke_ui::Anchor::Node, koke_ui::Fit::Stretch),
    ] {
        // What each transform shows, and where the node covers its pixels whole.
        let mut shown: Vec<(Image8, Vec<(u32, u32)>)> = Vec::new();
        for (name, moved) in &transforms {
            let over_black = world_of(anchor, fit, moved, black);
            let on_black = g.frame(&second, &over_black, false);
            let expected = reference(&over_black, &images, false);
            let name = format!("{anchor:?}-{name}");
            failures
                .extend(check_within(&env, &name, &expected, &on_black, Tolerance::EDGED).err());
            let on_white = g.frame(&second, &world_of(anchor, fit, moved, white), false);
            let covered = (0..H as u32)
                .flat_map(|y| (0..W as u32).map(move |x| (x, y)))
                .filter(|&(x, y)| on_black.rgba(x, y) == on_white.rgba(x, y))
                .collect();
            shown.push((on_black, covered));
        }
        let (still, still_covered) = &shown[0];
        for ((name, _), (image, covered)) in transforms.iter().zip(&shown).skip(1) {
            let both: Vec<_> = covered
                .iter()
                .filter(|p| still_covered.contains(p))
                .collect();
            assert!(
                both.len() > 1000,
                "{anchor:?}-{name}: {} pixels",
                both.len()
            );
            let differ = both
                .iter()
                .filter(|&&&(x, y)| {
                    let (a, b) = (image.rgba(x, y), still.rgba(x, y));
                    (0..4).any(|c| a[c].abs_diff(b[c]) > 1)
                })
                .count();
            let fixed = !matches!(anchor, koke_ui::Anchor::Node);
            if fixed && differ > 0 {
                failures.push(format!(
                    "{anchor:?}-{name}: {differ} of {} pixels moved with the node",
                    both.len()
                ));
            }
            if !fixed && differ * 8 <= both.len() {
                failures.push(format!(
                    "{anchor:?}-{name}: only {differ} of {} pixels moved with the node",
                    both.len()
                ));
            }
        }
    }
    assert_ok(failures);
    drop((g, second));
    env.finish();
}

/// An even background (opaque) for the windows an effect draws.
const EVEN: Color32F = Color32F::new(0.2, 0.4, 0.6, 1.0);

/// `window` alone over [`EVEN`].
fn over_even(window: Window) -> World {
    let mut world = World::new(vec![window]);
    world.stripes = vec![Part::new(phys(0, 0, W, H), EVEN)];
    world.square = Part::new(phys(0, 0, 1, 1), EVEN);
    world
}

/// A decoration around a client of 100 × 60 whose root is filled with `fill`: cut around the
/// client if `around` (a backdrop's `under_client: false`, its glass clear).
fn filled(fill: Fill, around: bool) -> UiScene {
    let backdrop = around.then_some(Backdrop {
        blur_radius: 0.0,
        saturation: None,
        tint: Color(0),
        under_client: Some(false),
    });
    let root = Style {
        fill: Some(fill),
        backdrop,
        ..Style::default()
    };
    decoration(root, Style::default(), (100, 60))
}

/// A window of no client pixels (its client clear), its decoration `scene` where it rests.
fn bare(scene: &UiScene) -> Window {
    let clear = Color32F::new(0.0, 0.0, 0.0, 0.0);
    Window::new(1, scene.clone(), (20.0, 4.0), clear)
}

/// The most any channel of any pixel of `a` differs from `b`'s, and the first pixel that
/// differs as much.
fn most_apart(a: &Image8, b: impl Fn(u32, u32) -> [u8; 4]) -> (u8, (u32, u32)) {
    let mut most = (0, (0, 0));
    for (x, y) in (0..H as u32).flat_map(|y| (0..W as u32).map(move |x| (x, y))) {
        let (p, q) = (a.rgba(x, y), b(x, y));
        let apart = (0..3).map(|c| p[c].abs_diff(q[c])).max().unwrap_or(0);
        if apart > most.0 {
            most = (apart, (x, y));
        }
    }
    most
}

/// J-12546: while an effect draws a window, its decoration's gradient and image fills (over
/// all of the box and cut around the client) are drawn as the window's shapes are: under fx's
/// identity as where it rests; scaled by 1.5 as the same window drawn at the scale 1.5; at an
/// alpha of ½ halfway between the background and the fill where it rests. Each frame is the
/// CPU reference's too.
#[test]
fn aero_fills_under_an_effect_are_the_window_drawn_there() {
    let env = GpuTestEnv::new("aero_fills_under_an_effect_are_the_window_drawn_there");
    let second = env.second_device();
    let mut g = Gpu::new(&env, gpu(&env));
    let key = vec![5u8; 4];
    let pixels = checker();
    g.image(&key, (8, 8), &pixels);
    let images = [(key.clone(), (8u32, 8u32), pixels)];
    let gradient = |shape| {
        Fill::Gradient(Gradient {
            shape: Some(shape),
            stops: vec![
                Stop {
                    offset: 0.0,
                    color: Color(0xFF40_20FF),
                },
                Stop {
                    offset: 1.0,
                    color: Color(0x20C0_FF60),
                },
            ],
        })
    };
    let image = |anchor, fit| {
        Fill::Image(ImageFill {
            image_key: key.clone(),
            anchor: Some(anchor),
            fit: Some(fit),
            opacity: Some(0.8),
        })
    };
    let linear = || gradient(GradientShape::Linear(120.0));
    let radial = GradientShape::Radial(koke_ui::Radial {
        center: Some(koke_ui::Origin { x: 0.3, y: 0.2 }),
        radius: 0.7,
    });
    let node = || image(koke_ui::Anchor::Node, koke_ui::Fit::Tile);
    let window = || image(koke_ui::Anchor::Window, koke_ui::Fit::Stretch);
    let looks = [
        ("linear", filled(linear(), false)),
        ("linear-around", filled(linear(), true)),
        ("radial", filled(gradient(radial), false)),
        ("node-image", filled(node(), false)),
        ("node-image-around", filled(node(), true)),
        ("window-image", filled(window(), false)),
        ("window-image-around", filled(window(), true)),
        (
            "solid-around",
            filled(Fill::Solid(Color(0xE0A0_2080)), true),
        ),
    ];
    let even = [51, 102, 153, 255];
    let mut failures = Vec::new();
    for (look, scene) in looks {
        let mut shown = |what: &str, window: Window| {
            let world = over_even(window);
            let name = format!("under-{look}-{what}");
            g.invalidate();
            let image = g.frame(&second, &world, false);
            let expected = reference(&world, &images, false);
            failures.extend(check_within(&env, &name, &expected, &image, Tolerance::EDGED).err());
            image
        };
        let rest = shown("rest", bare(&scene));
        let still = shown("still", bare(&scene).under(&Affine2::identity(), 1.0));
        let half = shown("half", bare(&scene).under(&Affine2::identity(), 0.5));
        let grown = Affine2::scaling(1.5, 1.5);
        let grown = shown("grown", bare(&scene).under(&grown, 1.0));
        let clear = Color32F::new(0.0, 0.0, 0.0, 0.0);
        let large = Window::at_scale(1, scene.clone(), (30.0, 6.0), 180, clear);
        let large = shown("large", large);
        let (drawn, _) = most_apart(&rest, |_, _| even);
        assert!(drawn > 40, "{look}: the fill shows where it rests: {drawn}");
        let mixed = |x, y| {
            let p = rest.rgba(x, y);
            std::array::from_fn(|c| ((u16::from(p[c]) + u16::from(even[c])) / 2) as u8)
        };
        for (what, (most, at), by) in [
            ("as at rest", most_apart(&still, |x, y| rest.rgba(x, y)), 1),
            ("at half its alpha", most_apart(&half, mixed), 2),
            ("grown", most_apart(&grown, |x, y| large.rgba(x, y)), 2),
        ] {
            if most > by {
                failures.push(format!("{look}, {what}: {most} apart at {at:?}"));
            }
        }
    }
    assert_ok(failures);
    drop((g, second));
    env.finish();
}

/// J-12546: what a decoration cuts around its client (a backdrop's `under_client: false`: a
/// solid fill, a gradient, the glass's tint) is drawn once around it while an effect draws the
/// window, in the hole nothing, for a map that scales it to a fraction of its px (0.85, moved
/// by a part of a px), without a seam where its cuts meet, and for one that turns it, whose
/// cuts' edges are not compared.
#[test]
fn aero_what_is_cut_around_the_client_stays_around_it_under_an_effect() {
    let env = GpuTestEnv::new("aero_what_is_cut_around_the_client_stays_around_it_under_an_effect");
    let second = env.second_device();
    let mut g = Gpu::new(&env, gpu(&env));
    // Green over the even background, at ¾ of its alpha.
    let green = Color(0x20E0_40C0);
    let even_green = Fill::Gradient(Gradient {
        shape: Some(GradientShape::Linear(90.0)),
        stops: [0.0, 1.0]
            .map(|offset| Stop {
                offset,
                color: green,
            })
            .to_vec(),
    });
    let mut tinted = glass(0.0, green, 1.0);
    if let Some(backdrop) = &mut tinted.backdrop {
        backdrop.under_client = Some(false);
    }
    let looks = [
        ("solid", filled(Fill::Solid(green), true)),
        ("gradient", filled(even_green, true)),
        ("tint", decoration(tinted, Style::default(), (100, 60))),
    ];
    let middle = Point::new(77.0, 49.0);
    let shrunk = Affine2::scaling(0.85, 0.85)
        .about(middle)
        .then(&Affine2::translation(0.3, 0.7));
    let turned = Affine2::rotation(0.35)
        .about(middle)
        .then(&Affine2::translation(20.0, 30.0));
    let mut failures = Vec::new();
    for (look, scene) in looks {
        let place = bare(&scene).place;
        let (whole, client) = (place.rect(scene.outer()), place.rect(scene.client()));
        for (what, map, alpha, seams) in [
            ("shrunk", &shrunk, 1.0, true),
            ("shrunk-half", &shrunk, 0.5, true),
            ("turned", &turned, 1.0, false),
            ("turned-half", &turned, 0.5, false),
        ] {
            let world = over_even(bare(&scene).under(map, alpha));
            let name = format!("around-{look}-{what}");
            g.invalidate();
            let shown = g.frame(&second, &world, false);
            let expected = reference(&world, &[], false);
            failures.extend(check_within(&env, &name, &expected, &shown, Tolerance::EDGED).err());
            let a = f64::from(alpha) * f64::from(0xC0) / 255.0;
            let over = |c: f64, even: f64| c * a + even * (1.0 - a);
            let around = [
                over(f64::from(0x20), 51.0),
                over(f64::from(0xE0), 102.0),
                over(f64::from(0x40), 153.0),
            ];
            let back = map.inverse().expect("a map");
            // How far (in the window's own px) `p` is inside `r`: negative outside.
            let inside = |r: &koke_geom::Rect<f64, OutputPhysical>, x: f64, y: f64| {
                (x - r.left())
                    .min(r.right() - x)
                    .min(y - r.top())
                    .min(r.bottom() - y)
            };
            let (mut ring, mut hole, mut wrong) = (0, 0, Vec::new());
            for (x, y) in (0..H as u32).flat_map(|y| (0..W as u32).map(move |x| (x, y))) {
                let p = back.map(Point::new(f64::from(x) + 0.5, f64::from(y) + 0.5));
                let (box_in, client_in) =
                    (inside(&whole, p.x(), p.y()), inside(&client, p.x(), p.y()));
                // Off the box's rounded corners.
                let by_x = (p.x() - whole.left()).min(whole.right() - p.x());
                let by_y = (p.y() - whole.top()).min(whole.bottom() - p.y());
                let cornered = by_x < 8.0 && by_y < 8.0;
                let near = |v: f64, edges: [f64; 2]| edges.iter().any(|e| (v - e).abs() < 2.0);
                let seam = near(p.x(), [client.left(), client.right()])
                    || near(p.y(), [client.top(), client.bottom()]);
                let want = if box_in < -2.0 || client_in > 2.0 {
                    hole += usize::from(client_in > 2.0);
                    [51.0, 102.0, 153.0]
                } else if box_in > 2.0 && client_in < -2.0 && !cornered && (seams || !seam) {
                    ring += 1;
                    around
                } else {
                    continue;
                };
                let got = shown.rgba(x, y);
                if (0..3).any(|c| (f64::from(got[c]) - want[c]).abs() > 2.0) {
                    wrong.push(((x, y), got, want));
                }
            }
            assert!(
                ring > 1000 && hole > 1000,
                "{name}: {ring} around, {hole} in"
            );
            if let Some(first) = wrong.first() {
                failures.push(format!(
                    "{name}: {} of {} pixels are not once around the client: {first:?}",
                    wrong.len(),
                    ring + hole
                ));
            }
        }
    }
    assert_ok(failures);
    drop((g, second));
    env.finish();
}

/// A device rebuild: the next renderer, on a new device with a new output scene and damage
/// tracker (an invalidated output), blurs the same pixels; the earlier device goes once
/// nothing keeps it, and one device is left (ADR-021; m6-plan 4.9's row of the blur's
/// pipelines, chain and kept blurs).
#[test]
fn aero_glasses_are_built_again_after_a_device_rebuild() {
    let env = GpuTestEnv::new("aero_glasses_are_built_again_after_a_device_rebuild");
    let second = env.second_device();
    let census = Census::default();
    let scene = decoration(glass(5.0, TINT, 1.2), Style::default(), (100, 60));
    let world = World::new(vec![
        Window::new(
            1,
            scene.clone(),
            (20.0, 20.0),
            Color32F::new(0.1, 0.1, 0.1, 0.5),
        ),
        Window::new(2, scene, (90.0, 50.0), Color32F::new(0.6, 0.6, 0.6, 1.0)),
    ]);
    let expected = reference(&world, &[], true);
    let mut device = own_device(&env, &census);
    let mut failures = Vec::new();
    for rebuild in 0..3 {
        let policy = if device
            .formats()
            .render_modifiers(koke_gpu::Fourcc::XRGB8888)
            .iter()
            .any(|m| m.modifier == koke_gpu::Modifier::LINEAR)
        {
            crate::vk_smithay::ModifierPolicy::Linear
        } else {
            crate::vk_smithay::ModifierPolicy::Tiled
        };
        let vk = VkRenderer::new(
            koke_render::Renderer::new(&device).expect("koke-render"),
            policy,
        );
        let mut g = Gpu::new(&env, vk);
        for step in 0..2 {
            let shown = g.frame(&second, &world, true);
            failures.extend(
                check(
                    &env,
                    &format!("rebuild-{rebuild}-{step}"),
                    &expected,
                    &shown,
                )
                .err(),
            );
        }
        let next = own_device(&env, &census);
        let Gpu {
            vk,
            output,
            target,
            _bo,
            tracker,
            images,
            ..
        } = g;
        drop((tracker, images, output, target, _bo));
        vk.retire();
        assert!(
            device.destroy().is_ok(),
            "rebuild {rebuild}: nothing keeps the device"
        );
        assert_eq!(
            census.snapshot().count(DEVICES),
            1,
            "rebuild {rebuild}: one device"
        );
        device = next;
    }
    assert!(device.destroy().is_ok());
    assert_ok(failures);
    drop(second);
    env.finish();
}

/// CP-M6-3 G4-6 (J-4390's counts): a frame whose damage lies above a glass alone (its
/// translucent client changed) draws the glass's earlier blur without a capture: the filter
/// does not run, and the reuse is counted once (and the glass is drawn as recently used).
#[test]
fn aero_a_glass_drawn_without_a_capture_counts_its_reuse() {
    let env = GpuTestEnv::new("aero_a_glass_drawn_without_a_capture_counts_its_reuse");
    let second = env.second_device();
    let mut g = Gpu::new(&env, gpu(&env));
    let mut failures = Vec::new();
    let scene = decoration(glass(5.0, TINT, 1.0), Style::default(), (120, 70));
    let mut world = World::new(vec![Window::new(
        1,
        scene,
        (30.0, 20.0),
        Color32F::new(0.1, 0.1, 0.1, 0.4),
    )]);
    let shown = g.frame(&second, &world, true);
    failures.extend(check(&env, "first", &reference(&world, &[], true), &shown).err());
    let before = g.output.backdrops().glass_stats();
    assert!(before.runs > 0, "the first frame blurs: {before:?}");
    let client = &mut world.windows[0].client;
    client.color = Color32F::new(0.2, 0.05, 0.1, 0.4);
    client.commit.increment();
    let shown = g.frame(&second, &world, true);
    failures.extend(check(&env, "above", &reference(&world, &[], true), &shown).err());
    let after = g.output.backdrops().glass_stats();
    assert_eq!(after.runs, before.runs, "nothing changed under the glass");
    assert_eq!(
        after.reuses,
        before.reuses + 1,
        "its earlier blur drawn again, counted once"
    );
    assert_ok(failures);
    drop((g, second));
    env.finish();
}

/// Judgment-log 145 (C5-5 of the M8 review): a frame whose damage over a glass lies in its
/// read margin alone (a translucent element above the glass changed there, outside its box)
/// draws nothing of its blur and counts nothing: no reuse of a glass that blurs, no kept blur
/// of one past the area ([`KEPT_AREA`]), and no blur run. A change over its box (its
/// translucent client) then draws its blur and counts it once. The lowest window of
/// [`three_apart`]: its box ends at x = 82, it reads to x = 100, the middle one from x = 102.
#[test]
fn aero_a_glass_damaged_in_its_read_margin_alone_counts_nothing() {
    let env = GpuTestEnv::new("aero_a_glass_damaged_in_its_read_margin_alone_counts_nothing");
    let second = env.second_device();
    let mut failures = Vec::new();
    for past_area in [false, true] {
        let case = if past_area { "kept" } else { "reused" };
        let counted = |s: koke_render::GlassStats| if past_area { s.kept } else { s.reuses };
        let mut g = Gpu::new(&env, gpu(&env));
        let mut kept = Kept::new();
        let mut world = three_apart();
        world.occluder = Some(Part::new(
            phys(86, 40, 8, 8),
            Color32F::new(0.2, 0.2, 0.2, 0.5),
        ));
        g.frame_kept(&second, &world, &mut kept);
        if past_area {
            kept.area = Some(KEPT_AREA);
        }
        let before = g.output.backdrops().glass_stats();
        let occluder = world.occluder.as_mut().expect("the occluder");
        occluder.color = Color32F::new(0.5, 0.1, 0.1, 0.5);
        occluder.commit.increment();
        g.frame_kept(&second, &world, &mut kept);
        let margin = g.output.backdrops().glass_stats();
        if margin != before {
            failures.push(format!(
                "{case}: damage in the read margin alone counts nothing: {before:?} then \
                 {margin:?}"
            ));
        }
        let client = &mut world.windows[0].client;
        client.color = Color32F::new(0.2, 0.05, 0.1, 0.4);
        client.commit.increment();
        g.frame_kept(&second, &world, &mut kept);
        let body = g.output.backdrops().glass_stats();
        if counted(body) != counted(margin) + 1 || body.runs != margin.runs {
            failures.push(format!(
                "{case}: damage over its box draws its blur, counted once, none blurred anew: \
                 {margin:?} then {body:?}"
            ));
        }
        drop(g);
    }
    assert_ok(failures);
    drop(second);
    env.finish();
}

/// Three windows apart, each with a glass of radius 4 (a reach of 18 px) under a translucent
/// client, lowest first: one of 60 × 40 at (10, 10), whose glass reads 9,800 px; one of 60 ×
/// 40 at (120, 80), whose glass reads 10,584 px; and in front one of 40 × 30 at (200, 10),
/// whose glass reads 6,512 px. What one glass reads does not meet what another reads.
fn three_apart() -> World {
    let make = |client| decoration(glass(4.0, TINT, 1.0), Style::default(), client);
    let translucent = Color32F::new(0.1, 0.1, 0.1, 0.4);
    World::new(vec![
        Window::new(1, make((60, 40)), (10.0, 10.0), translucent),
        Window::new(2, make((60, 40)), (120.0, 80.0), translucent),
        Window::new(3, make((40, 30)), (200.0, 10.0), translucent),
    ])
}

/// The blur area of the frames past it in the tests of [`three_apart`]: the front window's
/// glass and the middle one's, not the lowest's after them (judgment-log 134's order: the
/// frontmost window's glasses, then those whose wait is over, then the rest from the front),
/// but the lowest's right after the front window's.
const KEPT_AREA: u64 = 20_000;

/// Where `window`'s glass shows whole: its decoration's box (its client and the frame's 6 px
/// and bar's 24 px) within its corners (6 px).
fn glass_box(window: &Window) -> Rectangle<i32, Physical> {
    let client = window.client.at;
    phys(
        client.loc.x - 6 + 7,
        client.loc.y - 24 + 7,
        client.size.w + 12 - 14,
        client.size.h + 30 - 14,
    )
}

/// The pixels of `image` within `r`.
fn crop(image: &Image8, r: Rectangle<i32, Physical>) -> Image8 {
    Image8::from_fn(r.size.w as u32, r.size.h as u32, image.format, |x, y| {
        image.rgba(r.loc.x as u32 + x, r.loc.y as u32 + y)
    })
}

/// How many pixels of `r` differ by more than 2 in a channel between `a` and `b`, and how
/// many there are.
fn differing(a: &Image8, b: &Image8, r: Rectangle<i32, Physical>) -> (usize, usize) {
    let (a, b) = (crop(a, r), crop(b, r));
    let all = (0..b.height).flat_map(|y| (0..b.width).map(move |x| (x, y)));
    let differ = all
        .filter(|&(x, y)| {
            let (p, q) = (a.rgba(x, y), b.rgba(x, y));
            (0..4).any(|c| p[c].abs_diff(q[c]) > 2)
        })
        .count();
    (differ, (b.width * b.height) as usize)
}

/// Judgment-log 134 (J-10041, J-10060): a glass past the output's blur area draws the blur
/// its output kept of it. The first frame blurs every glass (within twice the output's
/// pixels); the next, within [`KEPT_AREA`], has the lowest past it while the square moves
/// under it: inside its box the frame is the first frame's (the GPU's own blur of before, not
/// one of the scene now, nor its tint alone), the kept blur is counted, the glass is stale
/// and the output asked to draw again. Within the attempts it waits (K) and one more, a frame
/// lets it blur again, and it is the CPU reference's with every glass blurred; then nothing
/// is stale and the output is not asked to draw again.
#[test]
fn aero_a_glass_past_the_area_draws_its_kept_blur() {
    let env = GpuTestEnv::new("aero_a_glass_past_the_area_draws_its_kept_blur");
    let second = env.second_device();
    let mut g = Gpu::new(&env, gpu(&env));
    let mut kept = Kept::new();
    let mut world = three_apart();
    let mut failures = Vec::new();
    let (first, redraw) = g.frame_kept(&second, &world, &mut kept);
    assert!(!redraw, "nothing is stale");
    failures.extend(check(&env, "kept-first", &reference(&world, &[], true), &first).err());
    let before = g.output.backdrops().glass_stats();

    kept.area = Some(KEPT_AREA);
    world.square.moved(phys(30, 40, 12, 12));
    let (shown, redraw) = g.frame_kept(&second, &world, &mut kept);
    let lowest = glass_box(&world.windows[0]);
    failures.extend(
        compare(
            &crop(&first, lowest),
            &crop(&shown, lowest),
            Tolerance::Exact,
        )
        .err()
        .map(|d| format!("the lowest glass draws the blur it kept: {d:?}")),
    );
    let tint_alone = reference(&world, &[], false);
    let (differ, all) = differing(&tint_alone, &shown, lowest);
    if differ * 4 <= all {
        failures.push(format!(
            "the lowest glass draws a blur, not its tint alone: {differ} of {all} pixels differ"
        ));
    }
    let (differ, all) = differing(&reference(&world, &[], true), &shown, lowest);
    if differ == 0 {
        failures.push(format!(
            "the lowest glass draws the blur of before, not one of the scene now: {all} pixels \
             alike"
        ));
    }
    let after = g.output.backdrops().glass_stats();
    if (after.kept, after.runs) != (before.kept + 1, before.runs) {
        failures.push(format!(
            "its kept blur drawn and counted, no glass blurred: {before:?} then {after:?}"
        ));
    }
    let stale = g.output.backdrops().stale_glasses();
    if stale.len() != 1 || !redraw {
        failures.push(format!(
            "the lowest glass is stale ({stale:?}) and the output asked to draw again \
             ({redraw})"
        ));
    }

    let mut refreshed = None;
    for attempt in 1..=REFRESH_AFTER_FRAMES + 2 {
        let (shown, redraw) = g.frame_kept(&second, &world, &mut kept);
        if g.output.backdrops().stale_glasses().is_empty() {
            refreshed = Some((attempt, shown, redraw));
            break;
        }
    }
    match refreshed {
        Some((attempt, shown, redraw)) => {
            failures.extend(
                check(
                    &env,
                    &format!("kept-refreshed-{attempt}"),
                    &reference(&world, &[], true),
                    &shown,
                )
                .err(),
            );
            if redraw {
                failures.push(format!(
                    "after its refresh (attempt {attempt}) no redraw is asked"
                ));
            }
        }
        None => failures.push(format!(
            "the lowest glass blurs again within {} attempts",
            REFRESH_AFTER_FRAMES + 2
        )),
    }
    assert_ok(failures);
    drop((g, second));
    env.finish();
}

/// Judgment-log 134 (J-10045, J-10060): a glass past the output's blur area whose kept blur
/// no longer applies draws nothing, and its tint shows alone (inside its box, the CPU
/// reference with the glasses' tints alone): after its window moved (the blur's region and
/// read changed), and on another render epoch of the output (an invalidation of its render
/// state: no blur is drawn across it), the first frame having blurred every glass.
#[test]
fn aero_a_kept_glass_draws_its_tint_after_a_move_or_a_render_epoch() {
    let env = GpuTestEnv::new("aero_a_kept_glass_draws_its_tint_after_a_move_or_a_render_epoch");
    let second = env.second_device();
    let mut failures = Vec::new();
    for case in ["moved", "epoch"] {
        let mut g = Gpu::new(&env, gpu(&env));
        let mut kept = Kept::new();
        let mut world = three_apart();
        g.frame_kept(&second, &world, &mut kept);
        kept.area = Some(KEPT_AREA);
        if case == "moved" {
            let w = &mut world.windows[0];
            let color = w.client.color;
            *w = Window::new(1, w.scene.clone(), (16.0, 14.0), color);
        } else {
            kept.epoch += 1;
            g.invalidate();
        }
        let (shown, _) = g.frame_kept(&second, &world, &mut kept);
        let lowest = glass_box(&world.windows[0]);
        let tint_alone = reference(&world, &[], false);
        failures.extend(
            check(
                &env,
                &format!("kept-{case}"),
                &crop(&tint_alone, lowest),
                &crop(&shown, lowest),
            )
            .err(),
        );
        let stale = g.output.backdrops().stale_glasses();
        if stale.len() != 1 {
            failures.push(format!(
                "{case}: the lowest glass, which has no kept blur, is stale: {stale:?}"
            ));
        }
        drop(g);
    }
    assert_ok(failures);
    drop(second);
    env.finish();
}
