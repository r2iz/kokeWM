// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 (m6-plan U9's row; feature `gpu-tests`, through `scripts/check-gpu.sh`): a window's UI
//! decoration bends with the window on the GPU, against the CPU reference of the same bend
//! (`koke_render::reference`, the mesh of the frame drawn from a stand-in of the layer: the
//! white client inside the red frame): a flung window's wobble, and a minimizing window's
//! squeeze a quarter and halfway in. Once the wobble rests, the decoration is drawn where it
//! lies by the direct path again and the bent layer goes at the next maintenance.

use std::time::Duration;

use koke_anim::Curve;
use koke_render::reference::{Image8, RefTexture, Tolerance};
use koke_time::Clock as _;
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::{Color32F, ImportMem as _};
use smithay::utils::{Physical, Rectangle, Transform};

use super::testing::{INSETS, Untimed, after, fling_on, fling_start, framed, rect, ssd};
use crate::app::clock::MonotonicClock;
use crate::app::gpu_tests::assert_matches;
use crate::app::policy::bridge::Effect;
use crate::app::ui::paint::decorations::UiShows;
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::{SceneSnapshot, SceneWindowLayer};
use crate::fx::{EffectKind, EffectParams, TransitionChoice, TransitionSpec};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::recording::{RecordingFramebuffer, RecordingRenderer};
use crate::vk_smithay::frame_ops::{TextureFilters, replay};
use crate::vk_smithay::testing;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The white window's client area.
const CLIENT: (i32, i32) = (64, 48);
/// The frame's color, opaque.
const RED: [u8; 4] = [255, 0, 0, 255];
const WHITE: [u8; 4] = [255; 4];

/// The decorated box: the client inside [`INSETS`].
fn frame_size() -> (i32, i32) {
    (
        CLIENT.0 + INSETS.left as i32 + INSETS.right as i32,
        CLIENT.1 + INSETS.top as i32 + INSETS.bottom as i32,
    )
}

/// The decorated box in the window's surface tree's space (the frame has no shadow: the bent
/// layer covers it, and what its shapes' edges reach past it).
fn frame_rect() -> Rectangle<i32, Physical> {
    Rectangle::new(
        (-(INSETS.left as i32), -(INSETS.top as i32)).into(),
        frame_size().into(),
    )
}

/// What the bent layer shows: the white client inside the red frame.
fn layer_pixel(x: u32, y: u32) -> [u8; 4] {
    let (l, t) = (INSETS.left, INSETS.top);
    let inside = (l..l + CLIENT.0 as u32).contains(&x) && (t..t + CLIENT.1 as u32).contains(&y);
    if inside { WHITE } else { RED }
}

/// A white window kokeWM decorates, its UI decoration the red frame, its frame resting at
/// `at` (the decorated box's corner); its id.
fn decorated_window(gpu: &mut GpuFixture, at: (f64, f64)) -> WindowId {
    let mut client = gpu.fixture().connect().expect("a client");
    let (_toplevel, id) = ssd(gpu.fixture(), &mut client, CLIENT);
    std::mem::forget(client);
    let red = koke_ui::Color(u32::from_be_bytes(RED));
    let revision = framed((CLIENT.0 as u32, CLIENT.1 as u32), red, None);
    gpu.fixture()
        .state_mut()
        .ui_paint
        .published(id, Some(UiShows::Decoration(revision)));
    let (w, h) = frame_size();
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(
            id,
            rect(at.0, at.1, f64::from(w), f64::from(h)),
        )));
    id
}

#[test]
fn a_rounded_cube_client_keeps_its_popup_outside_the_client_mask() {
    use crate::elements::scene::{SceneCover, SceneCube, SceneFace};
    use crate::testkit::client::{PopupParent, PopupSpec, ShmContents};
    let mut gpu = GpuFixture::new("a_rounded_cube_client_keeps_its_popup_outside_the_client_mask");
    let mut client = gpu.fixture().connect().unwrap();
    let (top, id) = ssd(gpu.fixture(), &mut client, CLIENT);
    let popup = client
        .create_popup(PopupParent::Toplevel(top), PopupSpec::at((60, 44), (8, 8)))
        .unwrap();
    client.commit_popup(popup).unwrap();
    gpu.fixture().roundtrip(&mut client).unwrap();
    client.set_alpha_multiplier(popup, u32::MAX / 2).unwrap();
    client
        .ack_popup_and_attach(
            popup,
            ShmContents::White {
                width: 8,
                height: 8,
            },
        )
        .unwrap();
    gpu.fixture().roundtrip(&mut client).unwrap();
    let revision = super::testing::framed_looking(
        (CLIENT.0 as u32, CLIENT.1 as u32),
        koke_ui::Style {
            corner_radius: Some(12.0),
            ..koke_ui::Style::default()
        },
        None,
    );
    gpu.fixture()
        .state_mut()
        .ui_paint
        .published(id, Some(UiShows::Decoration(revision)));
    let scene = gpu.prepared_scene_with(MonotonicClock.now(), |scene| {
        let mut windows = std::mem::take(&mut scene.windows);
        windows[0].loc = koke_geom::Point::new(20.0, 20.0);
        scene.cube = Some(SceneCube {
            background: SceneCover {
                id: Id::new(),
                color: Color32F::BLACK,
            },
            faces: vec![SceneFace {
                part: 0,
                map: koke_geom::Homography::identity(),
                fold: None,
                brightness: 1.0,
                fill: Id::new(),
                windows,
            }],
        });
    });
    let face = &scene.cube.as_ref().unwrap().faces[0];
    assert_eq!(face.windows[0].client_radii().0[2], 9.0);
    assert!(
        face.windows[0].layer.is_some(),
        "the face got a masked composite"
    );
    assert!(gpu.present_scene_in_full(&scene));
    let screen = gpu.read_output();
    assert!(screen.rgba(86, 69)[0] > 40, "popup outside the client");
    assert_eq!(screen.rgba(20, 67), [0, 0, 0, 255], "the uncovered corner");
    drop((scene, client));
    gpu.finish();
}

/// The CPU reference of `scene` (the one the GPU drew) with its one window bent as one image
/// of what its bent layer shows: the window's raw-layer slot given a stand-in of the bent
/// layer (its rectangle and its image's size, the frame's pixels [`layer_pixel`] where the
/// frame lies in it, transparent around them) and its decoration taken out, so that the
/// reference's mesh bends the stand-in as the GPU's bends the bent layer. Without a bent layer
/// (the red run) the stand-in covers the frame.
fn bent_reference(gpu: &mut GpuFixture, mut scene: SceneSnapshot) -> Image8 {
    use smithay::backend::renderer::Texture as _;
    let frame = gpu.frame();
    let mut recording = RecordingRenderer::new();
    let bent = scene.windows[0]
        .decoration
        .as_ref()
        .map(|d| &d.ui)
        .and_then(|ui| ui.bent.as_ref())
        .and_then(|layer| {
            let t = layer
                .texture
                .downcast_ref::<crate::vk_smithay::texture::VkTexture>()?;
            Some((layer.rect, (t.width() as i32, t.height() as i32)))
        });
    let (rect, (w, h)) = bent.unwrap_or((frame_rect(), frame_size()));
    let pixels = vec![0; usize::try_from(w * h * 4).expect("a size")];
    let stand_in = recording
        .import_memory(&pixels, DrmFourcc::Argb8888, (w, h).into(), false)
        .expect("a stand-in of the layer");
    let window = &mut scene.windows[0];
    window.decoration = None;
    window.layer = Some(SceneWindowLayer {
        id: Id::new(),
        texture: std::rc::Rc::new(stand_in),
        rect,
        scale: frame.scale(),
        revision: 1,
    });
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
    let mut reference = testing::ref_frame(size.w() as u32, size.h() as u32, DrmFourcc::Xrgb8888);
    // The frame's corner in the layer's pixels.
    let (fx, fy) = (
        frame_rect().loc.x - rect.loc.x,
        frame_rect().loc.y - rect.loc.y,
    );
    let (fw, fh) = frame_size();
    for op in replay(recorded, TextureFilters::default(), |texture| {
        let size = texture.size();
        let layer = (size.w, size.h) == (w, h);
        RefTexture {
            image: testing::image(size.w as u32, size.h as u32, DrmFourcc::Argb8888, |x, y| {
                let (x, y) = (x as i32 - fx, y as i32 - fy);
                let in_frame = (0..fw).contains(&x) && (0..fh).contains(&y);
                match (layer, in_frame) {
                    (true, true) => layer_pixel(x as u32, y as u32),
                    (true, false) => [0; 4],
                    (false, _) => WHITE,
                }
            }),
        }
    }) {
        reference.record(op);
    }
    reference.finish(&koke_render::EncodeDamage::Full, None)
}

/// Whether `bent` (a bent layer's rectangle) covers the frame and what its shapes' edges
/// reach past it (a pixel each side at most).
fn covers_the_frame(bent: Option<Rectangle<i32, Physical>>) -> bool {
    let frame = frame_rect();
    bent.is_some_and(|b| {
        b.contains_rect(frame)
            && b.loc.x >= frame.loc.x - 1
            && b.loc.y >= frame.loc.y - 1
            && b.loc.x + b.size.w <= frame.loc.x + frame.size.w + 1
            && b.loc.y + b.size.h <= frame.loc.y + frame.size.h + 1
    })
}

/// The pixels of `image` that are the frame's red (the decoration).
fn red_pixels(image: &Image8) -> usize {
    (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .filter(|&(x, y)| image.rgba(x, y)[..3] == RED[..3])
        .count()
}

/// Whether the scene's one window was given its bent layer, covering the frame.
fn bent_layer_of(scene: &SceneSnapshot) -> Option<Rectangle<i32, Physical>> {
    scene.windows[0]
        .decoration
        .as_ref()?
        .ui
        .bent
        .as_ref()
        .map(|layer| layer.rect)
}

/// m6-plan U9: a white 64x48 window in its red UI frame, flung 40 px right and 20 px down in
/// 20 ms, wobbles with its frame bent with it: the GPU's frames are the CPU reference's bend
/// of the window and its frame as one image (a frame mapped onto the box of the mesh's
/// corners, M4's path, is not), and as many red pixels; it comes to rest as the white window
/// in its frame drawn where it lies, and the bent layer goes at the next maintenance.
#[test]
fn a_flung_window_bends_its_ui_decoration_with_it_on_the_gpu() {
    let reference = crate::fx::SimulationChoice::BuiltIn(koke_anim::WobblyParams::WAYFIRE);
    flung_window_bends(
        "a_flung_window_bends_its_ui_decoration_with_it_on_the_gpu",
        &reference,
    );
}

/// S4 (m7-plan 6's S4 row): the same fling on the default package's Wobbly as kokeWM runs a
/// declared simulation (the wire fixture `simulation-default`, `koke_anim::IrSimulation`):
/// the decoration bends with the window as on the reference.
#[test]
fn a_window_flung_on_the_declared_wobbly_bends_its_ui_decoration_with_it_on_the_gpu() {
    let declared = crate::fx::SimulationChoice::Declared(
        crate::app::effects::simulations::default_wobbly::fx_wobbly(1),
    );
    flung_window_bends(
        "a_window_flung_on_the_declared_wobbly_bends_its_ui_decoration_with_it_on_the_gpu",
        &declared,
    );
}

/// The fling of [`a_flung_window_bends_its_ui_decoration_with_it_on_the_gpu`] on `choice`.
fn flung_window_bends(name: &str, choice: &crate::fx::SimulationChoice) {
    let mut gpu = GpuFixture::new(name);
    gpu.set_output(200, 160, koke_geom::Scale120::ONE);
    let (w, h) = frame_size();
    let (from, to) = (
        rect(20.0, 20.0, f64::from(w), f64::from(h)),
        rect(60.0, 40.0, f64::from(w), f64::from(h)),
    );
    let id = decorated_window(&mut gpu, (from.left(), from.top()));
    assert!(gpu.present(), "the window as it is");
    gpu.read_output();
    let start = fling_start();
    // The declared Wobbly reads config.toml's springs by their paths, as a session does, and
    // its steps are not timed: a debug build's catch-up of the frames 30 and 60 ms apart is
    // past the simulations' share, which would rest it (a release build's is not: J-6507).
    gpu.fixture().state_mut().declared_config_applied();
    gpu.fixture()
        .state_mut()
        .fx_mut()
        .set_cpu_meter(std::rc::Rc::new(Untimed));
    fling_on(gpu.fixture(), id, from, to, start, true, choice);

    for ms in [30, 60, 120] {
        let scene = gpu.present_prepared_at(after(start, ms));
        let actual = gpu.read_output();
        let bent = bent_layer_of(&scene);
        let expected = bent_reference(&mut gpu, scene);
        assert_matches(
            &mut gpu,
            &format!("bent-wobbly-{ms}"),
            &expected,
            &actual,
            Tolerance::EDGED,
        );
        let (want, got) = (red_pixels(&expected), red_pixels(&actual));
        assert!(
            got.abs_diff(want) <= want / 20,
            "{ms} ms: {got} red pixels, the reference {want}"
        );
        assert!(
            covers_the_frame(bent),
            "{ms} ms: bent as its bent layer over the frame: {bent:?}"
        );
    }

    let output = gpu.fixture().output_id();
    let mut target = after(start, 120);
    while gpu.fixture().state_mut().fx_mut().needs_frame(output) {
        target = after(target, 16);
        gpu.present_at(target);
        gpu.read_output();
        assert!(target < after(start, 3300), "it rests within 3 s");
    }
    target = after(target, 16);
    let scene = gpu.prepared_scene_at(target);
    assert!(scene.windows[0].visual.is_none(), "at rest");
    assert_eq!(bent_layer_of(&scene), None, "the direct path");
    gpu.present_at(target);
    let actual = gpu.read_output();
    let (x0, y0) = (to.left() as u32, to.top() as u32);
    for (x, y) in [(1, 1), (w as u32 - 2, 10), (1, h as u32 - 2)] {
        assert_eq!(actual.rgba(x0 + x, y0 + y), RED, "the frame at ({x}, {y})");
    }
    assert_eq!(actual.rgba(x0 + 30, y0 + 50), WHITE, "the window");
    assert_eq!(
        actual.rgba(x0 - 1, y0 + 30)[..3],
        [0, 0, 0],
        "nothing left of it"
    );
    gpu.forget_window_layers();
    assert_eq!(gpu.window_layers(), 0, "the bent layer went");

    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m6-plan U9: the same window minimized into the middle of the output's bottom edge
/// (Wayfire's squeezimize, 500 ms sigmoid) squeezes with its frame: at t = ¼ and ½ the GPU's
/// frames are the CPU reference's squeeze of the window and its frame as one image.
#[test]
fn a_minimizing_window_squeezes_its_ui_decoration_with_it_on_the_gpu() {
    minimizing_window_squeezes(
        "a_minimizing_window_squeezes_its_ui_decoration_with_it_on_the_gpu",
        false,
    );
}

/// The same squeeze on the product path (E4; J-6280's both paths): the default package's
/// effect standing for squeezimize, chosen as the app chooses it, squeezes the window with its
/// frame as the built-in does.
#[test]
fn a_minimizing_window_squeezes_its_ui_decoration_on_the_declared_path_on_the_gpu() {
    minimizing_window_squeezes(
        "a_minimizing_window_squeezes_its_ui_decoration_on_the_declared_path_on_the_gpu",
        true,
    );
}

/// The squeeze of [`a_minimizing_window_squeezes_its_ui_decoration_with_it_on_the_gpu`], by
/// the built-in or (`declared`) by the default package's effect standing for it.
fn minimizing_window_squeezes(name: &str, declared: bool) {
    use crate::app::effects::declared::default_package;
    use crate::fx::Trigger;

    let mut gpu = GpuFixture::new(name);
    gpu.set_output(200, 160, koke_geom::Scale120::ONE);
    let id = decorated_window(&mut gpu, (20.0, 10.0));
    assert!(gpu.present(), "the window as it is");
    gpu.read_output();
    let start = MonotonicClock.now();
    let spec = TransitionSpec {
        effect: EffectKind::Squeezimize,
        duration: Duration::from_millis(500),
        curve: Curve::wf_sigmoid(),
        params: Some(EffectParams::Squeezimize {
            target: Some(rect(100.0, 160.0, 0.0, 0.0)),
        }),
    };
    let squeeze = if declared {
        let state = gpu.fixture().state_mut();
        state.hold_the_default_package();
        let choice = default_package::choice(state, id, Trigger::Minimize, false, &spec);
        assert!(
            matches!(choice, TransitionChoice::Declared(_)),
            "{choice:?}"
        );
        choice
    } else {
        TransitionChoice::Animate(spec)
    };
    // fx is driven past the gate here: the squeeze is drawn only while the gate lets
    // squeezimize run (CX5-3), so its trial is bypassed.
    gpu.fixture().state_mut().bypass_trial_markers();
    gpu.fixture().state_mut().fx_mut().hide(id, &squeeze, start);
    assert_eq!(
        gpu.fixture().state().fx().declared_transitions(),
        usize::from(declared),
        "on its path"
    );

    for (ms, what) in [(125, "t025"), (250, "t05")] {
        let scene = gpu.present_prepared_at(after(start, ms));
        let actual = gpu.read_output();
        let bent = bent_layer_of(&scene);
        let expected = bent_reference(&mut gpu, scene);
        assert_matches(
            &mut gpu,
            &format!(
                "bent-squeezimize-{}{what}",
                if declared { "declared-" } else { "" }
            ),
            &expected,
            &actual,
            Tolerance::EDGED,
        );
        let (want, got) = (red_pixels(&expected), red_pixels(&actual));
        assert!(
            got.abs_diff(want) <= want / 20,
            "{what}: {got} red pixels, the reference {want}"
        );
        assert!(
            covers_the_frame(bent),
            "{what}: squeezed as its bent layer over the frame: {bent:?}"
        );
    }

    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}
