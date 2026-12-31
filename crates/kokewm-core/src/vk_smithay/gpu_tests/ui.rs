// SPDX-License-Identifier: GPL-3.0-or-later
//! The decorations' draw path on the GPU (m6-plan U4's L3): a revision painted through the
//! text cache (the real text worker, the bundled test fonts), the renderer's UI textures and
//! the elements, drawn by Smithay's damage tracker, is what the CPU reference draws of the
//! same elements recorded and replayed:
//!
//! - the title at five scales (its raster's texels on whole pixels, the subpixel offsets),
//! - the color and alpha table (a translucent chromatic fill, at an opacity, α = 0, a
//!   translucent colored text) on an SDR output, and the same fills' PQ codes on an HDR one,
//! - a title of color glyphs (the bundled Noto Color Emoji subset's red and blue squares)
//!   in a translucent chromatic color at an opacity keeps the glyphs' colors at the color's
//!   α times the opacity, on SDR and PQ (C-18),
//! - ten device rebuilds: each renderer takes the titles up again from the CPU rasters and
//!   draws the same pixels, one device is left, the earlier handles do not resolve,
//! - a smaller title drawn at its buffer's age leaves no old glyph (4.12),
//! - translucent tints on fills, a text and an image are the values worked by hand (the tint
//!   premultiplied: CP-M6-3 G3-1),
//! - a title's box that shrank draws nothing of the previous raster past its edge (CP-M6-3
//!   G3-3),
//! - a bar turned and scaled by its transform, its rounded box (an SDF drawn under the map)
//!   and its title (the raster's planes mapped), at three scales (m6-plan U4 and U5's L3;
//!   J-4429).

use std::collections::HashMap;
use std::sync::Arc;

use koke_color::{DisplayLuminance, EncodePlan, Nits, OutputColor};
use koke_geom::{Point, Scale120};
use koke_gpu::census_keys::DEVICES;
use koke_gpu::testing::GpuTestEnv;
use koke_render::EncodeDamage;
use koke_render::reference::{
    Image8, Image10, RefFrame, RefTexture, Tolerance, compare, write_ppm,
};
use koke_resource::census::Census;
use koke_ui::{
    Animator, Color, Combination, Content, Decoration, Direction, Fill, FixedAdvance, Insets,
    LayoutInput, Length, Look, Node, NodeId, PointerState, Selection, Style, Text, Tree,
    WindowFacts, WindowSize, layout,
};
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::{Bind, Color32F, ImportMem};
use smithay::utils::Transform;

use super::generations::own_device;
use super::{buffer, linear_dmabuf, renderer, scene_of};
use crate::app::ui::paint::scene::{Painter, revision_elements};
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::text_cache::testing::{Rig, window};
use crate::app::ui::text_cache::{TextCacheLimits, UiTextureStore, UploadBudget};
use crate::elements::ui::place::TextAt;
use crate::elements::ui::{UiElementIds, UiImage, UiPlace};
use crate::output::{OutputSceneOps, OutputViewSource};
use crate::testkit::recording::{
    RecordedFrame, RecordingError, RecordingFramebuffer, RecordingRenderer, RecordingTexture,
};
use crate::vk_smithay::frame_ops::{TextureFilters, replay};
use crate::vk_smithay::testing::{image, read_back, read_image};
use crate::vk_smithay::texture::VkTexture;
use crate::vk_smithay::{OutputScene, VkRenderer};

/// The output, physical px.
const OUTPUT: (i32, i32) = (512, 128);
/// The clear color: an opaque blend-space blue-gray.
const BACKGROUND: Color32F = Color32F::new(0.25, 0.5, 0.75, 1.0);
const NO_IMAGES: fn(&[u8]) -> Option<UiImage<VkTexture>> = |_| None;

/// The recording renderer as a generation of UI textures, keeping each texture's pixels for
/// the CPU reference (and its census row).
#[derive(Default)]
struct ReferenceStore {
    renderer: RecordingRenderer,
    pixels: HashMap<u64, Image8>,
    counted: Vec<koke_resource::census::Tracked>,
}

impl UiTextureStore for ReferenceStore {
    type Texture = RecordingTexture;
    type Error = RecordingError;

    fn upload(
        &mut self,
        width: u32,
        height: u32,
        pixels: &[u8],
        counted: koke_resource::census::Tracked,
    ) -> Result<RecordingTexture, RecordingError> {
        let t = self.renderer.import_memory(
            pixels,
            DrmFourcc::Abgr8888,
            (width as i32, height as i32).into(),
            false,
        )?;
        let at = |x: u32, y: u32| {
            let i = ((y * width + x) * 4) as usize;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };
        self.pixels
            .insert(t.id(), image(width, height, DrmFourcc::Abgr8888, at));
        self.counted.push(counted);
        Ok(t)
    }

    fn holds(&self, texture: &RecordingTexture) -> bool {
        self.pixels.contains_key(&texture.id())
    }
}

/// The parts of a test decoration: a bar of `bar` with a title in `ink`, swatches and an
/// image (node 30), for a window `width` logical px wide.
#[derive(Clone)]
struct Parts {
    title: &'static str,
    ink: Color,
    /// The title's opacity.
    title_opacity: Option<f32>,
    bar: Color,
    swatches: Vec<(Color, f32)>,
    image: Option<Vec<u8>>,
    width: u32,
    /// The bar's rotation (degrees) and scale about its center, its box rounded.
    turn: Option<(f32, f32)>,
}

impl Parts {
    fn title(title: &'static str) -> Self {
        Self {
            title,
            ink: Color(0xFFFF_FFFF),
            title_opacity: None,
            bar: Color(0x2222_22FF),
            swatches: Vec::new(),
            image: None,
            width: 160,
            turn: None,
        }
    }
}

/// A track's tints of the nodes it names (the others at rest).
struct Tints(Vec<(u32, Color)>);

impl Animator for Tints {
    fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
        self.0
            .iter()
            .find(|(n, _)| NodeId(*n) == node)
            .map(|&(_, tint)| Look {
                tint,
                ..target.clone()
            })
    }
}

/// A bar `width` × 28 logical px with its title, then a row of 24 × 24 swatches, each a fill
/// at an opacity, and the image if there is one.
fn revision(parts: &Parts) -> UiSceneRevision {
    let title = Node::new(3, Content::Text(Text::WindowTitle)).with_style(Style {
        grow: Some(1.0),
        color: Some(parts.ink),
        opacity: parts.title_opacity,
        ..Style::default()
    });
    let bar = Node::boxed(2, vec![title]).with_style(Style {
        height: Some(Length::Px(28.0)),
        fill: Some(Fill::Solid(parts.bar)),
        corner_radius: parts.turn.map(|_| 6.0),
        rotation: parts.turn.map(|(degrees, _)| degrees),
        scale: parts.turn.map(|(_, by)| koke_ui::Vec2 { x: by, y: by }),
        origin: parts.turn.map(|_| koke_ui::Origin { x: 0.5, y: 0.5 }),
        ..Style::default()
    });
    let mut swatches: Vec<Node> = parts
        .swatches
        .iter()
        .zip(10..)
        .map(|(&(color, opacity), id)| {
            Node::new(id, Content::Box).with_style(Style {
                width: Some(Length::Px(24.0)),
                height: Some(Length::Px(24.0)),
                fill: Some(Fill::Solid(color)),
                opacity: Some(opacity),
                ..Style::default()
            })
        })
        .collect();
    if let Some(key) = &parts.image {
        swatches.push(
            Node::new(30, Content::Image(key.clone())).with_style(Style {
                width: Some(Length::Px(24.0)),
                height: Some(Length::Px(24.0)),
                ..Style::default()
            }),
        );
    }
    let row = Node::boxed(5, swatches).with_style(Style {
        direction: Some(Direction::Row),
        height: Some(Length::Px(24.0)),
        ..Style::default()
    });
    let root =
        Node::boxed(1, vec![bar, row, Node::new(4, Content::ClientArea)]).with_style(Style {
            direction: Some(Direction::Column),
            ..Style::default()
        });
    let tree = Arc::new(
        Tree::new(Decoration {
            insets: Insets {
                top: 52,
                right: 0,
                bottom: 0,
                left: 0,
            },
            root,
            ..Decoration::default()
        })
        .expect("a tree"),
    );
    let facts = WindowFacts {
        title: parts.title,
        ..WindowFacts::default()
    };
    let selection = Selection::new(&tree, Combination(0), &PointerState::default());
    let input = LayoutInput::new(
        &tree,
        &selection,
        &facts,
        WindowSize {
            width: parts.width,
            height: 10,
        },
        &FixedAdvance::default(),
    );
    let laid = layout(&input);
    UiSceneRevision::new(tree, selection, laid, &facts)
}

fn place(wire: u32) -> UiPlace {
    UiPlace {
        window: window(1),
        origin: Point::new(8.0, 4.0),
        scale: Scale120::from_wire(wire).expect("a scale"),
    }
}

/// Makes the text cache draw `revision`'s titles in `store`: asks, takes the results,
/// uploads.
fn prepare<T: Clone, S: UiTextureStore<Texture = T>>(
    rig: &mut Rig<T>,
    store: &mut S,
    revision: &UiSceneRevision,
    place: &UiPlace,
) {
    for _ in 0..3 {
        texts(rig, &*store, revision, place);
        rig.pump();
        rig.upload_all(store);
    }
}

/// The textures of `revision`'s titles at `place` that the text cache hands out in
/// `store`'s generation (asking for what it does not have).
fn texts<T: Clone, S: UiTextureStore<Texture = T>>(
    rig: &mut Rig<T>,
    store: &S,
    revision: &UiSceneRevision,
    place: &UiPlace,
) -> Vec<T> {
    text_bands(rig, store, revision, place)
        .into_iter()
        .map(|(t, _, _)| t)
        .collect()
}

/// [`texts`] with each band's first row and its title's place.
fn text_bands<T: Clone, S: UiTextureStore<Texture = T>>(
    rig: &mut Rig<T>,
    store: &S,
    revision: &UiSceneRevision,
    place: &UiPlace,
) -> Vec<(T, u32, TextAt)> {
    use crate::elements::ui::{UiDraw, UiTextRun};
    let mut painter = Painter {
        texts: &mut rig.cache,
        store,
        images: |_: &[u8]| -> Option<UiImage<T>> { None },
        icons: None,
        viewer: crate::app::ui::text_cache::TextViewer::Output(crate::input::OutputId(
            place.scale.wire().get(),
        )),
        aero: None,
        under: None,
        fills: None,
        client_clip: None,
        unready: 0,
    };
    let mut textures = Vec::new();
    for item in revision.scene().items() {
        if let koke_ui::Paint::Text(paint) = &item.paint {
            let at = place.text_origin(item.frame, paint);
            let run = UiTextRun {
                window: place.window,
                node: item.node,
                paint,
                room: item.frame.width() as f32,
                scale: place.scale,
                subpixel_x: at.subpixel_x,
            };
            if let Some(drawn) = painter.text(&run) {
                textures.extend(drawn.bands.into_iter().map(|(t, y, _)| (t, y, at)));
            }
        }
    }
    textures
}

/// The GPU's frame of `revision` at `place`, of `age`, into `target` (of `format`), with
/// `tracker`; read back by the env's second device.
#[allow(clippy::too_many_arguments)]
fn draw_gpu(
    vk: &mut VkRenderer,
    output: &mut OutputScene,
    target: &mut Dmabuf,
    tracker: &mut OutputDamageTracker,
    age: usize,
    rig: &mut Rig<VkTexture>,
    revision: &UiSceneRevision,
    place: &UiPlace,
    ids: &mut UiElementIds,
) {
    let mut no_images = NO_IMAGES;
    draw_gpu_with(
        vk,
        output,
        target,
        tracker,
        age,
        rig,
        Drawing {
            revision,
            motion: None,
            images: &mut no_images,
        },
        place,
        ids,
    );
}

/// What [`draw_gpu_with`] draws: a revision, with a motion's values and the images'
/// textures.
struct Drawing<'a> {
    revision: &'a UiSceneRevision,
    motion: Option<&'a dyn Animator>,
    images: &'a mut dyn FnMut(&[u8]) -> Option<UiImage<VkTexture>>,
}

/// [`draw_gpu`] of a [`Drawing`].
#[allow(clippy::too_many_arguments)]
fn draw_gpu_with(
    vk: &mut VkRenderer,
    output: &mut OutputScene,
    target: &mut Dmabuf,
    tracker: &mut OutputDamageTracker,
    age: usize,
    rig: &mut Rig<VkTexture>,
    Drawing {
        revision,
        motion,
        images,
    }: Drawing<'_>,
    place: &UiPlace,
    ids: &mut UiElementIds,
) {
    rig.cache.upload(vk, &mut UploadBudget::per_loop());
    let elements = {
        let mut painter = Painter {
            texts: &mut rig.cache,
            store: &*vk,
            images,
            icons: None,
            viewer: crate::app::ui::text_cache::TextViewer::Output(crate::input::OutputId(
                place.scale.wire().get(),
            )),
            aero: None,
            under: None,
            fills: None,
            client_clip: None,
            unready: 0,
        };
        revision_elements(revision, motion, place, &mut painter, ids)
    };
    let mut view = vk.view(output);
    let mut fb = view.bind(target).expect("bind the target");
    let result = tracker
        .render_output(&mut view, &mut fb, age, &elements, BACKGROUND)
        .expect("a frame");
    result.sync.wait().expect("the frame completes");
}

/// The CPU reference's frame of `revision` at `place`: the same elements recorded and
/// replayed.
fn draw_reference(revision: &UiSceneRevision, place: &UiPlace) -> Image8 {
    let mut rig: Rig<RecordingTexture> = Rig::new(TextCacheLimits::default());
    let mut store = ReferenceStore::default();
    prepare(&mut rig, &mut store, revision, place);
    let mut ids = UiElementIds::default();
    let elements = {
        let mut painter = Painter {
            texts: &mut rig.cache,
            store: &store,
            images: |_: &[u8]| -> Option<UiImage<RecordingTexture>> { None },
            icons: None,
            viewer: crate::app::ui::text_cache::TextViewer::Output(crate::input::OutputId(
                place.scale.wire().get(),
            )),
            aero: None,
            under: None,
            fills: None,
            client_clip: None,
            unready: 0,
        };
        revision_elements(revision, None, place, &mut painter, &mut ids)
    };
    let (w, h) = OUTPUT;
    let mut recording = std::mem::take(&mut store.renderer);
    let mut framebuffer = RecordingFramebuffer::new((w, h).into());
    let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
    tracker
        .render_output(&mut recording, &mut framebuffer, 0, &elements, BACKGROUND)
        .expect("the recording renderer does not fail");
    let frames: Vec<RecordedFrame> = recording.take_frames();
    let frame = frames.last().expect("a frame");
    let ops = replay(frame, TextureFilters::default(), |t| RefTexture {
        image: store.pixels[&t.id()].clone(),
    });
    let mut scene = RefFrame::new(w as u32, h as u32, koke_gpu::Fourcc::XRGB8888);
    for op in ops {
        scene.record(op);
    }
    scene.finish(&EncodeDamage::Full, None)
}

fn check(env: &GpuTestEnv, name: &str, expected: &Image8, actual: &Image8) -> Result<(), String> {
    compare(expected, actual, Tolerance::EDGED).map_err(|diff| {
        let dir = env.artifact_dir();
        for (what, img) in [("expected", expected), ("actual", actual)] {
            let _ = write_ppm(&dir.join(format!("{name}-{what}.ppm")), img);
        }
        format!("{name}: {diff:?}")
    })
}

const FIVE_SCALES: [u32; 5] = [120, 150, 180, 240, 360];

/// The title at five scales is what the CPU reference draws of the same elements, and it
/// is drawn (its ink differs from the bar).
#[test]
fn ui_titles_match_the_reference_at_five_scales() {
    let env = GpuTestEnv::new("ui_titles_match_the_reference_at_five_scales");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let (w, h) = OUTPUT;
    let mut failures = Vec::new();
    for wire in FIVE_SCALES {
        let parts = Parts::title("kokeWM terminal");
        let revision = revision(&parts);
        let place = place(wire);
        let mut rig: Rig<VkTexture> = Rig::new(TextCacheLimits::default());
        prepare(&mut rig, &mut vk, &revision, &place);
        let mut output = scene_of(&mut vk, w, h);
        let target_bo = buffer(&env, w as u32, h as u32, DrmFourcc::Xrgb8888);
        let mut target = linear_dmabuf(&target_bo, w, h, DrmFourcc::Xrgb8888);
        let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
        let mut ids = UiElementIds::default();
        draw_gpu(
            &mut vk,
            &mut output,
            &mut target,
            &mut tracker,
            0,
            &mut rig,
            &revision,
            &place,
            &mut ids,
        );
        let actual = read_image(&second, &target);
        let expected = draw_reference(&revision, &place);
        let bar = expected.rgba(9, 5);
        let inked = (0..expected.height)
            .flat_map(|y| (0..expected.width).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let p = expected.rgba(x, y);
                p != bar && p != expected.rgba(w as u32 - 1, h as u32 - 1)
            })
            .count();
        assert!(inked > 50, "scale {wire}: the title is drawn ({inked} px)");
        if let Err(e) = check(&env, &format!("title-{wire}"), &expected, &actual) {
            failures.push(e);
        }
        drop((output, target));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop(vk);
    env.finish();
}

/// The color and alpha table on an SDR output: the reference's pixels; the fills' centers are
/// their premultiplied blend-space values over the background (α = 0 leaves it).
#[test]
fn ui_colors_and_alphas_match_on_sdr_and_hdr() {
    let env = GpuTestEnv::new("ui_colors_and_alphas_match_on_sdr_and_hdr");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let (w, h) = OUTPUT;
    let swatches = vec![
        (Color(0x8040_C080), 1.0),
        (Color(0x8040_C080), 0.5),
        (Color(0xFF00_FF00), 1.0),
        (Color(0x20E0_40FF), 0.25),
    ];
    let parts = Parts {
        title: "Aa",
        ink: Color(0xFFC0_4080),
        bar: Color(0x3060_90C0),
        swatches: swatches.clone(),
        ..Parts::title("Aa")
    };
    let revision = revision(&parts);
    let place = place(120);
    let mut rig: Rig<VkTexture> = Rig::new(TextCacheLimits::default());
    prepare(&mut rig, &mut vk, &revision, &place);
    let centers: Vec<(u32, u32)> = (0..swatches.len() as u32)
        .map(|i| (8 + 24 * i + 12, 4 + 28 + 12))
        .collect();
    let blend = |(color, opacity): (Color, f32)| -> [f64; 3] {
        let p = crate::app::ui::paint::premultiplied(color, opacity, Color::WHITE);
        let bg = [BACKGROUND.r(), BACKGROUND.g(), BACKGROUND.b()];
        let rgb = [p.r(), p.g(), p.b()];
        [0, 1, 2].map(|i| f64::from(rgb[i] + bg[i] * (1.0 - p.a())))
    };

    // SDR, 8 bits: the whole frame against the reference, and the swatches' codes.
    let mut output = scene_of(&mut vk, w, h);
    let target_bo = buffer(&env, w as u32, h as u32, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&target_bo, w, h, DrmFourcc::Xrgb8888);
    let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
    let mut ids = UiElementIds::default();
    draw_gpu(
        &mut vk,
        &mut output,
        &mut target,
        &mut tracker,
        0,
        &mut rig,
        &revision,
        &place,
        &mut ids,
    );
    let actual = read_image(&second, &target);
    let expected = draw_reference(&revision, &place);
    check(&env, "colors-sdr", &expected, &actual).unwrap_or_else(|e| panic!("{e}"));
    let sdr = OutputColor::Sdr.encode_plan();
    for (swatch, &(x, y)) in swatches.iter().zip(&centers) {
        let want = sdr
            .apply(blend(*swatch))
            .map(|v| (v * 255.0).round() as i32);
        let got = actual.rgba(x, y);
        for c in 0..3 {
            assert!(
                (i32::from(got[c]) - want[c]).abs() <= 1,
                "SDR {swatch:?} at ({x}, {y}): {got:?}, not {want:?}"
            );
        }
    }
    drop((output, target));

    // HDR (PQ), 10 bits: the same blend-space values, encoded by the output.
    let mut output = scene_of(&mut vk, w, h);
    output.set_encode(&pq());
    let target_bo = buffer(&env, w as u32, h as u32, DrmFourcc::Xrgb2101010);
    let mut target = linear_dmabuf(&target_bo, w, h, DrmFourcc::Xrgb2101010);
    let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
    let mut ids = UiElementIds::default();
    draw_gpu(
        &mut vk,
        &mut output,
        &mut target,
        &mut tracker,
        0,
        &mut rig,
        &revision,
        &place,
        &mut ids,
    );
    let actual = Image10 {
        width: w as u32,
        height: h as u32,
        stride: w as u32 * 4,
        format: koke_gpu::Fourcc::XRGB2101010,
        bytes: read_back(&second, &target),
    };
    let plan = pq();
    for (swatch, &(x, y)) in swatches.iter().zip(&centers) {
        let want = plan
            .apply(blend(*swatch))
            .map(|v| (v * 1023.0).round() as i32);
        let got = actual.rgba(x, y);
        for c in 0..3 {
            assert!(
                (i32::from(got[c]) - want[c]).abs() <= 1,
                "HDR {swatch:?} at ({x}, {y}): {got:?}, not {want:?}"
            );
        }
    }
    drop((output, target, vk));
    env.finish();
}

/// A title of color glyphs (CBDT bitmaps: the bundled Noto Color Emoji subset's U+1F7E5 and
/// U+1F7E6, a red and a blue square) in a translucent chromatic color at an opacity (C-18;
/// ADR-031 decision 22): the frame is what the CPU reference draws (SDR), and the squares'
/// insides are the glyphs' own colors, not the text color's, at the color's α times the
/// opacity over the bar, worked by hand, on SDR and on PQ, at two scales.
#[test]
fn ui_text_alpha_colour_glyph() {
    let env = GpuTestEnv::new("ui_text_alpha_colour_glyph");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let (w, h) = OUTPUT;
    let (ink, opacity, bar) = (Color(0x40C0_40C0), 0.5_f32, Color(0x3060_90FF));
    let parts = Parts {
        ink,
        title_opacity: Some(opacity),
        bar,
        ..Parts::title("\u{1F7E5}\u{1F7E6}")
    };
    let revision = revision(&parts);
    // The squares' colors (their PNGs' insides, straight and opaque) at the text color's α
    // times the opacity, over the opaque bar, in the blend space.
    let drawn_at = f64::from(ink.rgba()[3]) / 255.0 * f64::from(opacity);
    let over_bar = |glyph: [u8; 3]| -> [f64; 3] {
        let under = bar.rgba();
        [0, 1, 2].map(|i| {
            (f64::from(glyph[i]) * drawn_at + f64::from(under[i]) * (1.0 - drawn_at)) / 255.0
        })
    };
    let squares = [
        ("red", over_bar([244, 67, 54])),
        ("blue", over_bar([25, 118, 210])),
    ];
    // The pixels of the bar (at `k` physical px a logical one) whose `codes` are within `by`
    // of `want`.
    let count = |codes: &dyn Fn(u32, u32) -> [u16; 3], k: u32, want: [i32; 3], by: i32| {
        (4 * k..32 * k)
            .flat_map(|y| (8 * k..168 * k).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let got = codes(x, y);
                (0..3).all(|c| (i32::from(got[c]) - want[c]).abs() <= by)
            })
            .count()
    };
    for wire in [120, 240] {
        let place = place(wire);
        let mut rig: Rig<VkTexture> = Rig::new(TextCacheLimits::default());
        prepare(&mut rig, &mut vk, &revision, &place);

        // SDR, 8 bits: the whole frame against the reference, and the squares' codes.
        let mut output = scene_of(&mut vk, w, h);
        let target_bo = buffer(&env, w as u32, h as u32, DrmFourcc::Xrgb8888);
        let mut target = linear_dmabuf(&target_bo, w, h, DrmFourcc::Xrgb8888);
        let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
        let mut ids = UiElementIds::default();
        draw_gpu(
            &mut vk,
            &mut output,
            &mut target,
            &mut tracker,
            0,
            &mut rig,
            &revision,
            &place,
            &mut ids,
        );
        let actual = read_image(&second, &target);
        let expected = draw_reference(&revision, &place);
        check(
            &env,
            &format!("colour-glyph-sdr-{wire}"),
            &expected,
            &actual,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let sdr = OutputColor::Sdr.encode_plan();
        let codes = |x, y| {
            let [r, g, b, _] = actual.rgba(x, y);
            [r, g, b].map(u16::from)
        };
        for (name, value) in squares {
            let want = sdr.apply(value).map(|v| (v * 255.0).round() as i32);
            let inside = count(&codes, wire / 120, want, 2);
            assert!(
                inside >= 30 * (wire as usize / 120).pow(2),
                "SDR {wire}: {inside} px of the {name} square at {want:?}"
            );
        }
        drop((output, target));

        // HDR (PQ), 10 bits: the same blend-space values, encoded by the output.
        let mut output = scene_of(&mut vk, w, h);
        output.set_encode(&pq());
        let target_bo = buffer(&env, w as u32, h as u32, DrmFourcc::Xrgb2101010);
        let mut target = linear_dmabuf(&target_bo, w, h, DrmFourcc::Xrgb2101010);
        let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
        let mut ids = UiElementIds::default();
        draw_gpu(
            &mut vk,
            &mut output,
            &mut target,
            &mut tracker,
            0,
            &mut rig,
            &revision,
            &place,
            &mut ids,
        );
        let actual = Image10 {
            width: w as u32,
            height: h as u32,
            stride: w as u32 * 4,
            format: koke_gpu::Fourcc::XRGB2101010,
            bytes: read_back(&second, &target),
        };
        let plan = pq();
        let codes = |x, y| {
            let [r, g, b, _] = actual.rgba(x, y);
            [r, g, b]
        };
        for (name, value) in squares {
            let want = plan.apply(value).map(|v| (v * 1023.0).round() as i32);
            let inside = count(&codes, wire / 120, want, 2);
            assert!(
                inside >= 30 * (wire as usize / 120).pow(2),
                "HDR {wire}: {inside} px of the {name} square at {want:?}"
            );
        }
        drop((output, target));
    }
    drop(vk);
    env.finish();
}

/// HDR10 with SDR white at 203 cd/m² (the effects' tests' output).
fn pq() -> EncodePlan {
    let nits = |v| Nits::new(v).expect("a luminance");
    OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: DisplayLuminance {
            peak: nits(1107.1),
            max_frame_average: nits(972.2),
            min: nits(0.1064),
        },
    }
    .encode_plan()
}

/// m6-plan 4.9's L3: ten device rebuilds. Each new renderer (on a new device) draws the
/// titles as the first did, from the CPU rasters (the worker is not asked again); the
/// earlier renderer's handles do not resolve in it; once an earlier device is destroyed, one
/// is left.
#[test]
fn ui_titles_survive_ten_device_rebuilds() {
    let env = GpuTestEnv::new("ui_titles_survive_ten_device_rebuilds");
    let second = env.second_device();
    let census = Census::default();
    let (w, h) = OUTPUT;
    let parts = Parts::title("kokeWM terminal");
    let revision = revision(&parts);
    let places = [place(120), place(180)];
    let mut rig: Rig<VkTexture> = Rig::new(TextCacheLimits::default());
    let mut device = own_device(&env, &census);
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
    let mut vk = VkRenderer::new(
        koke_render::Renderer::new(&device).expect("koke-render"),
        policy,
    );
    for place in &places {
        prepare(&mut rig, &mut vk, &revision, place);
    }
    let mut first: Vec<Image8> = Vec::new();
    for rebuild in 0..=10 {
        let mut shown = Vec::new();
        for (i, place) in places.iter().enumerate() {
            let mut output = scene_of(&mut vk, w, h);
            let target_bo = buffer(&env, w as u32, h as u32, DrmFourcc::Xrgb8888);
            let mut target = linear_dmabuf(&target_bo, w, h, DrmFourcc::Xrgb8888);
            let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
            let mut ids = UiElementIds::default();
            draw_gpu(
                &mut vk,
                &mut output,
                &mut target,
                &mut tracker,
                0,
                &mut rig,
                &revision,
                place,
                &mut ids,
            );
            let image = read_image(&second, &target);
            if let Some(before) = first.get(i) {
                check(&env, &format!("rebuild-{rebuild}-{i}"), before, &image)
                    .unwrap_or_else(|e| panic!("{e}"));
            }
            shown.push(image);
            drop((output, target));
        }
        if first.is_empty() {
            first = shown;
        }
        assert!(
            rig.cache.take_requests().is_empty(),
            "rebuild {rebuild}: unasked"
        );
        if rebuild == 10 {
            break;
        }
        // The rebuild: a new device and renderer; the earlier ones go once proven idle.
        let next_device = own_device(&env, &census);
        let next = VkRenderer::new(
            koke_render::Renderer::new(&next_device).expect("koke-render"),
            policy,
        );
        for place in &places {
            let earlier = texts(&mut rig, &vk, &revision, place);
            assert!(!earlier.is_empty());
            assert!(
                earlier.iter().all(|t| !next.holds_ui_texture(t)),
                "rebuild {rebuild}: an earlier handle resolves in the next renderer"
            );
            assert!(
                texts(&mut rig, &next, &revision, place).is_empty(),
                "rebuild {rebuild}: no earlier handle is handed out"
            );
        }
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
        device = next_device;
        vk = next;
        let done = rig
            .cache
            .upload(&mut vk, &mut UploadBudget::new(usize::MAX));
        assert!(
            done.stale > 0 && done.completed > 0,
            "rebuild {rebuild}: {done:?}"
        );
    }
    drop(vk);
    assert!(device.destroy().is_ok());
    env.finish();
}

/// m6-plan 4.12's L3: a smaller title drawn into the same buffer at its age (only the damage
/// redrawn) shows what a full frame of it shows: no old glyph is left.
#[test]
fn ui_a_smaller_title_leaves_no_old_glyph() {
    let env = GpuTestEnv::new("ui_a_smaller_title_leaves_no_old_glyph");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let (w, h) = OUTPUT;
    let place = place(150);
    let long = revision(&Parts::title("kokeWM terminal"));
    let short = revision(&Parts::title("ko"));
    let mut rig: Rig<VkTexture> = Rig::new(TextCacheLimits::default());
    prepare(&mut rig, &mut vk, &long, &place);
    prepare(&mut rig, &mut vk, &short, &place);
    let mut output = scene_of(&mut vk, w, h);
    let target_bo = buffer(&env, w as u32, h as u32, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&target_bo, w, h, DrmFourcc::Xrgb8888);
    let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
    let mut ids = UiElementIds::default();
    draw_gpu(
        &mut vk,
        &mut output,
        &mut target,
        &mut tracker,
        0,
        &mut rig,
        &long,
        &place,
        &mut ids,
    );
    let before = read_image(&second, &target);
    draw_gpu(
        &mut vk,
        &mut output,
        &mut target,
        &mut tracker,
        1,
        &mut rig,
        &short,
        &place,
        &mut ids,
    );
    let partial = read_image(&second, &target);
    assert_ne!(before.bytes, partial.bytes, "the title changed");
    let expected = draw_reference(&short, &place);
    check(&env, "smaller-title", &expected, &partial).unwrap_or_else(|e| panic!("{e}"));
    drop((output, target, vk));
    env.finish();
}

/// A color's channels in `0..=1`, premultiplied at `opacity` (worked here, not by the
/// paint's one path).
fn by_hand(color: Color, opacity: f64) -> [f64; 4] {
    let [r, g, b, a] = color.rgba().map(|c| f64::from(c) / 255.0);
    let a = a * opacity;
    [r * a, g * a, b * a, a]
}

/// `p` (premultiplied) over the opaque `under`.
fn over(p: [f64; 4], under: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| p[i] + under[i] * (1.0 - p[3]))
}

fn times(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [0, 1, 2, 3].map(|i| a[i] * b[i])
}

/// CP-M6-3 G3-1: translucent tints (a track's) on fills, a text and an image, on an SDR
/// output, are the values worked by hand: the tint premultiplied (its alpha multiplies every
/// channel) times the premultiplied paint, over what is under it.
#[test]
fn ui_translucent_tints_match_hand_values() {
    let env = GpuTestEnv::new("ui_translucent_tints_match_hand_values");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let (w, h) = OUTPUT;
    let tinted: [(Color, f32, Color); 3] = [
        (Color(0x8040_C080), 1.0, Color(0x8000_FF80)),
        (Color(0xFFFF_FFFF), 1.0, Color(0xFFFF_FF80)),
        (Color(0x20E0_40FF), 0.5, Color(0xFF80_40C0)),
    ];
    let (title_tint, image_tint) = (Color(0xFFFF_FF80), Color(0x80FF_80A0));
    let texel = [100_u8, 50, 150, 200];
    let key = b"a tinted image".to_vec();
    let parts = Parts {
        swatches: tinted.iter().map(|&(c, o, _)| (c, o)).collect(),
        image: Some(key.clone()),
        ..Parts::title("Aa")
    };
    let revision = revision(&parts);
    let place = place(120);
    let mut tints: Vec<(u32, Color)> = vec![(3, title_tint), (30, image_tint)];
    tints.extend(tinted.iter().zip(10..).map(|(&(_, _, t), id)| (id, t)));
    let tints = Tints(tints);
    let census = koke_resource::census::Census::default();
    let counted = census.track_bytes(
        crate::app::ui::paint::images::UI_IMAGE_TEXTURES,
        24 * 24 * 4,
    );
    let image = UiImage {
        texture: vk
            .upload_ui_texture(24, 24, &texel.repeat(24 * 24), counted)
            .expect("the image"),
        size: (24, 24),
    };
    let mut images = |k: &[u8]| (k == key.as_slice()).then(|| image.clone());
    let mut rig: Rig<VkTexture> = Rig::new(TextCacheLimits::default());
    prepare(&mut rig, &mut vk, &revision, &place);
    let mut output = scene_of(&mut vk, w, h);
    let target_bo = buffer(&env, w as u32, h as u32, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&target_bo, w, h, DrmFourcc::Xrgb8888);
    let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
    let mut ids = UiElementIds::default();
    draw_gpu_with(
        &mut vk,
        &mut output,
        &mut target,
        &mut tracker,
        0,
        &mut rig,
        Drawing {
            revision: &revision,
            motion: Some(&tints),
            images: &mut images,
        },
        &place,
        &mut ids,
    );
    let actual = read_image(&second, &target);
    let sdr = OutputColor::Sdr.encode_plan();
    let code = |v: [f64; 3]| sdr.apply(v).map(|c| (c * 255.0).round() as i32);
    let background = [0.25, 0.5, 0.75];
    let mut wrong = Vec::new();
    let mut check_at = |what: &str, (x, y): (u32, u32), want: [i32; 3], by: i32| {
        let got = actual.rgba(x, y);
        if (0..3).any(|c| (i32::from(got[c]) - want[c]).abs() > by) {
            wrong.push(format!("{what} at ({x}, {y}): {got:?}, not {want:?}"));
        }
    };
    let row = 4 + 28 + 12;
    for (i, &(color, opacity, tint)) in tinted.iter().enumerate() {
        let p = times(by_hand(color, f64::from(opacity)), by_hand(tint, 1.0));
        let at = (8 + 24 * i as u32 + 12, row);
        check_at(
            &format!("{color:?} under {tint:?}"),
            at,
            code(over(p, background)),
            1,
        );
    }
    let p = times(
        texel.map(|c| f64::from(c) / 255.0),
        by_hand(image_tint, 1.0),
    );
    let at = (8 + 24 * tinted.len() as u32 + 12, row);
    check_at("the image", at, code(over(p, background)), 1);

    // The title: each texel of its raster (the worker's, taken from the CPU reference's
    // store) times the tint, over the opaque bar.
    let mut reference: Rig<RecordingTexture> = Rig::new(TextCacheLimits::default());
    let mut store = ReferenceStore::default();
    prepare(&mut reference, &mut store, &revision, &place);
    let bar = by_hand(parts.bar, 1.0);
    let bar = [bar[0], bar[1], bar[2]];
    let mut inked = 0;
    for (texture, first, at) in text_bands(&mut reference, &store, &revision, &place) {
        let band = &store.pixels[&texture.id()];
        for y in 0..band.height {
            for x in 0..band.width {
                let t = band.rgba(x, y);
                let p = times(t.map(|c| f64::from(c) / 255.0), by_hand(title_tint, 1.0));
                inked += usize::from(t[3] > 128);
                let px = (at.x + x as i32) as u32;
                let py = (at.y + (first + y) as i32) as u32;
                check_at("the title", (px, py), code(over(p, bar)), 1);
            }
        }
    }
    assert!(inked > 10, "the title has ink ({inked} texels)");
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    drop((output, target, vk));
    env.finish();
}

/// CP-M6-3 G3-3 (4.12): a title's box that shrank, drawn before its own raster is up (the
/// worker not asked), shows the previous raster cut at the box: nothing of it past the
/// bar's right edge.
#[test]
fn ui_a_shrunk_title_box_draws_nothing_past_its_edge() {
    let env = GpuTestEnv::new("ui_a_shrunk_title_box_draws_nothing_past_its_edge");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let (w, h) = OUTPUT;
    let place = place(150);
    let wide = revision(&Parts::title("kokeWM terminal"));
    let narrow = revision(&Parts {
        width: 60,
        ..Parts::title("kokeWM terminal")
    });
    let mut rig: Rig<VkTexture> = Rig::new(TextCacheLimits::default());
    prepare(&mut rig, &mut vk, &wide, &place);
    let mut output = scene_of(&mut vk, w, h);
    let target_bo = buffer(&env, w as u32, h as u32, DrmFourcc::Xrgb8888);
    let mut target = linear_dmabuf(&target_bo, w, h, DrmFourcc::Xrgb8888);
    let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
    let mut ids = UiElementIds::default();
    draw_gpu(
        &mut vk,
        &mut output,
        &mut target,
        &mut tracker,
        0,
        &mut rig,
        &narrow,
        &place,
        &mut ids,
    );
    let actual = read_image(&second, &target);
    let sdr = OutputColor::Sdr.encode_plan();
    let clear = sdr
        .apply([0.25, 0.5, 0.75])
        .map(|c| (c * 255.0).round() as i32);
    let edge = (8.0 + 60.0 * 1.5_f64).ceil() as u32;
    let bar = actual.rgba(9, 5);
    let past: Vec<(u32, u32)> = (0..h as u32)
        .flat_map(|y| (edge..w as u32).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let got = actual.rgba(x, y);
            (0..3).any(|c| (i32::from(got[c]) - clear[c]).abs() > 1)
        })
        .collect();
    assert!(
        past.is_empty(),
        "{} px past the box's edge, the first {:?}",
        past.len(),
        past.first()
    );
    let inked = (4..4 + 42)
        .flat_map(|y| (8..edge).map(move |x| (x, y)))
        .filter(|&(x, y)| actual.rgba(x, y) != bar)
        .count();
    assert!(
        inked > 20,
        "the previous title is drawn in the box ({inked} px)"
    );
    drop((output, target, vk));
    env.finish();
}

/// m6-plan U4 and U5's L3 (J-4429): a bar turned by 12° and scaled by 1.25 about its center,
/// its box rounded (an SDF drawn under the map) and its title (the raster's planes mapped),
/// is what the CPU reference draws of the same elements at three scales; it is turned (its
/// frame differs from the still bar's) and its title is drawn (the frame differs from the
/// turned bar's without a title).
#[test]
fn ui_a_turned_and_scaled_bar_matches_the_reference() {
    let env = GpuTestEnv::new("ui_a_turned_and_scaled_bar_matches_the_reference");
    let second = env.second_device();
    let mut vk = renderer(&env);
    let (w, h) = OUTPUT;
    let mut failures = Vec::new();
    for wire in [120, 180, 240] {
        let turned = Parts {
            turn: Some((12.0, 1.25)),
            ..Parts::title("kokeWM terminal")
        };
        let revision = revision(&turned);
        let place = place(wire);
        let mut rig: Rig<VkTexture> = Rig::new(TextCacheLimits::default());
        prepare(&mut rig, &mut vk, &revision, &place);
        let mut output = scene_of(&mut vk, w, h);
        let target_bo = buffer(&env, w as u32, h as u32, DrmFourcc::Xrgb8888);
        let mut target = linear_dmabuf(&target_bo, w, h, DrmFourcc::Xrgb8888);
        let mut tracker = OutputDamageTracker::new((w, h), 1.0, Transform::Normal);
        let mut ids = UiElementIds::default();
        draw_gpu(
            &mut vk,
            &mut output,
            &mut target,
            &mut tracker,
            0,
            &mut rig,
            &revision,
            &place,
            &mut ids,
        );
        let actual = read_image(&second, &target);
        let expected = draw_reference(&revision, &place);
        let still = draw_reference(&revision_of_still(&turned), &place);
        assert!(expected != still, "scale {wire}: the bar is turned");
        // The title's ink: where the turned bar differs from the same bar without a title
        // (the turned bar's own edges are no ink).
        let bare = draw_reference(
            &self::revision(&Parts {
                title: "",
                ..turned.clone()
            }),
            &place,
        );
        let inked = (0..expected.height)
            .flat_map(|y| (0..expected.width).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let (p, q) = (expected.rgba(x, y), bare.rgba(x, y));
                (0..3).any(|c| p[c].abs_diff(q[c]) > 8)
            })
            .count();
        assert!(inked > 50, "scale {wire}: the title is drawn ({inked} px)");
        if let Err(e) = check(&env, &format!("turned-{wire}"), &expected, &actual) {
            failures.push(e);
        }
        drop((output, target));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop(vk);
    env.finish();
}

/// The revision of `parts` without its turn.
fn revision_of_still(parts: &Parts) -> UiSceneRevision {
    revision(&Parts {
        turn: None,
        ..parts.clone()
    })
}
