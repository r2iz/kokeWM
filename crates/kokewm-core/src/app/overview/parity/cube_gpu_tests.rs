// SPDX-License-Identifier: GPL-3.0-or-later
//! O4's stage 2 (CUBE), L3 (feature `gpu-tests`; run through `scripts/check-gpu.sh`): today's
//! cube L3 (m4-plan E12: turned 30°, the reference's pixels and the probes) and the fast
//! switcher's (m4-plan E14: the window chosen whole, the others at 0.7) run again on the
//! default package's modes, `overview-default` declared at the fourth stage in a test session
//! (not the product's path), each drawn by the render path, against the CPU reference and
//! today's mode's own frame within today's tolerances. The heavy effects' trial markers are
//! bypassed, as `--debug-no-trial-markers` does.

use std::time::Duration;

use koke_geom::{Point, Rect, Scale120};
use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId as PolicyGroupId, OverviewEntry, OverviewOpener,
    PolicyOutputId,
};
use koke_render::EncodeDamage;
use koke_render::reference::{Image8, RefTexture, Tolerance};
use koke_time::{Clock as _, MonoTime};
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::{Color32F, ImportMem as _};
use smithay::utils::Transform;

use crate::app::clock::MonotonicClock;
use crate::app::gpu_tests::assert_matches;
use crate::app::overview::modes::sample::default_modes;
use crate::app::overview::{End, Mode};
use crate::app::policy::bridge::{Effect, policy_window};
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::input::InputEvent;
use crate::testkit::client::{ShmContents, TestClient};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_ESC, KEY_LEFTALT, KEY_LEFTCTRL};
use crate::testkit::recording::{RecordingFramebuffer, RecordingRenderer};
use crate::vk_smithay::frame_ops::{TextureFilters, replay};
use crate::vk_smithay::testing;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The clear color of the presenter.
const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);

fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// The CPU reference of the output's frame of `target` (today's L3's: the scene's elements
/// recorded and replayed by the reference rasterizer).
fn reference(gpu: &mut GpuFixture, target: MonoTime) -> Image8 {
    reference_under(gpu, target, None)
}

/// As [`reference`], the scene's sky, if it has one, of `sky`'s pixels.
pub(in crate::app::overview) fn reference_under(
    gpu: &mut GpuFixture,
    target: MonoTime,
    sky: Option<&Image8>,
) -> Image8 {
    let frame = gpu.frame();
    let id = gpu.fixture().output_id();
    let mut scene = gpu.fixture().state_mut().scene_at(id, target);
    crate::app::ui::paint::testing::attach_recorded(gpu.fixture().state_mut(), id, &mut scene);
    let mut recording = RecordingRenderer::new();
    let recorded_sky = recording
        .import_memory(&[0; 4], DrmFourcc::Abgr8888, (1, 1).into(), false)
        .expect("a texture");
    if let Some(sky) = &mut scene.sky {
        sky.texture = std::rc::Rc::new(recorded_sky.clone());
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
        .render_output(&mut recording, &mut framebuffer, 0, &placed.elements, CLEAR)
        .expect("the recording renderer does not fail");
    let recorded = recording.frames().last().expect("a recorded frame");
    let (w, h) = (size.w() as u32, size.h() as u32);
    let mut reference = testing::ref_frame(w, h, DrmFourcc::Xrgb8888);
    for op in replay(recorded, TextureFilters::default(), |texture| RefTexture {
        image: match sky {
            Some(sky) if *texture == recorded_sky => sky.clone(),
            _ => testing::image(512, 512, DrmFourcc::Argb8888, |_, _| [255; 4]),
        },
    }) {
        reference.record(op);
    }
    reference.finish(&EncodeDamage::Full, None)
}

/// Maps a white `width`x`height` window of `client` (decorated by kokeWM if `decorated`) with
/// its frame at `at`; its id.
fn white_at(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    (width, height): (i32, i32),
    decorated: bool,
    at: (f64, f64),
) -> WindowId {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    if decorated {
        client
            .decorate(
                toplevel,
                Some(crate::testkit::client::DecorationMode::Server),
            )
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
    let size = gpu
        .fixture()
        .state()
        .windows()
        .rect(id)
        .expect("placed")
        .size();
    let rect = Rect::new(Point::new(at.0, at.1), size).expect("a frame");
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    id
}

/// Groups 1–4 on the grid's first row, `windows` in them, the output showing group 1; the
/// heavy effects' trials bypassed (today's cube L3's `cube_groups`).
pub(in crate::app::overview) fn cube_groups(gpu: &mut GpuFixture, windows: &[(WindowId, u32)]) {
    let output = PolicyOutputId(gpu.fixture().output_id().0);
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
        output,
        group: PolicyGroupId(1),
        transition: None,
    });
    gpu.fixture().state_mut().apply_commands(commands, 2);
    gpu.fixture().bypass_trial_markers();
}

/// The default package's modes declared at the fourth stage, as its host declares them; the
/// id of the one whose entry `is` picks.
pub(in crate::app::overview) fn declare_defaults(
    gpu: &mut GpuFixture,
    is: impl Fn(&OverviewEntry) -> bool,
) -> u32 {
    let modes = default_modes();
    let id = (modes.iter())
        .find(|m| {
            m.body
                .as_ref()
                .and_then(|b| b.entry.as_ref())
                .is_some_and(&is)
        })
        .expect("the mode")
        .id
        .0;
    let mut batch = vec![Command::ResetDeclarations];
    batch.extend(
        modes
            .into_iter()
            .map(|m| Command::DeclareOverview(Box::new(m))),
    );
    gpu.fixture().state_mut().apply_commands(batch, 4);
    id
}

/// The default package's modes forgotten (today's modes are the keys' again).
pub(in crate::app::overview) fn forget_defaults(gpu: &mut GpuFixture) {
    gpu.fixture()
        .state_mut()
        .apply_commands(vec![Command::ResetDeclarations], 4);
}

/// Alt, Ctrl and the left button at the output's logical point `at`, then a drag of `dx`
/// logical px across (the button stays down); the pointer then leaves (no cursor in the
/// frames: the reference draws none).
pub(in crate::app::overview) fn turn_cube(gpu: &mut GpuFixture, at: (f64, f64), dx: f64) {
    let fixture = gpu.fixture();
    let output = fixture.output_id();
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
    fixture.inject(InputEvent::PointerLeft);
}

/// The mode ends at once and the input goes back up (no mode owns it then).
pub(in crate::app::overview) fn end_and_let_go(gpu: &mut GpuFixture) {
    gpu.fixture().state_mut().end_overview(End::VtLeft);
    gpu.fixture().button(BTN_LEFT, false);
    gpu.fixture()
        .inject(InputEvent::KeyboardReset { held: Vec::new() });
    assert!(gpu.fixture().state().overview_shown().is_none());
}

fn red(image: &Image8, x: f64, y: f64) -> u8 {
    image.rgba(x as u32, y as u32)[0]
}

/// m4-plan E12's L3 (6.2: the cube at 30°) on the default package's cube: a white
/// 64x48 window of group 1 and a plain one of group 2, the cube opened by Alt+Ctrl and the
/// left button and turned 30° to the right (26.18 logical px at 0.02), at the scales 1 and
/// 1.5: the CPU reference's pixels (each face in perspective, cut off at its edges, darkened by
/// its light, over #1A1A1A) and today's cube's own frame at the same pose, both within today's
/// tolerance; the probes of today's L3 (the window of the face shown darkened but lit, the
/// face of group 4 coming in from the left black, the background in the corner). A device
/// rebuild ends it, as today's.
#[test]
fn the_default_cube_turned_30_degrees_on_the_gpu() {
    cube_at_30_degrees("the_default_cube_turned_30_degrees_on_the_gpu", false);
}

#[test]
fn the_default_cube_keeps_server_decorations_on_both_paths() {
    cube_at_30_degrees(
        "the_default_cube_keeps_server_decorations_on_both_paths",
        true,
    );
}

fn cube_at_30_degrees(name: &str, decorated: bool) {
    let mut gpu = GpuFixture::new(name);
    let mut client = gpu.fixture().connect().expect("a client");
    let a = white_at(&mut gpu, &mut client, (64, 48), decorated, (150.0, 90.0));
    let b = white_at(&mut gpu, &mut client, (64, 48), false, (60.0, 40.0));

    for wire in [120, 180] {
        let scale = Scale120::from_wire(wire).expect("a scale");
        gpu.set_output(320, 240, scale);
        cube_groups(&mut gpu, &[(a, 1), (b, 2)]);
        let output = gpu.fixture().output_id();
        let dx = 30f64.to_radians() / 0.02;

        turn_cube(&mut gpu, (160.0, 120.0), dx);
        assert_eq!(
            gpu.fixture().state().overview_shown(),
            Some((Mode::Cube, output)),
            "{wire}: today's cube"
        );
        let target = after(MonotonicClock.now(), 400);
        assert!(gpu.present_at(target), "{wire}: today's cube");
        let today = gpu.read_output();
        let scene = gpu.fixture().state_mut().scene_at(output, target);
        let cube = scene.cube.as_ref().expect("today's cube");
        let k = scale.as_f64();
        let lit = cube.faces[0]
            .map
            .map(Point::new(182.0 * k, 125.0 * k))
            .expect("maps");
        let title = cube.faces[0]
            .map
            .map(Point::new(160.0 * k, 104.0 * k))
            .expect("maps");
        let above = cube.faces[0]
            .map
            .map(Point::new(160.0 * k, 60.0 * k))
            .expect("maps");
        let left = cube.faces[1]
            .map
            .map(Point::new(300.0 * k, 120.0 * k))
            .expect("maps");
        drop(scene);
        end_and_let_go(&mut gpu);

        let id = declare_defaults(&mut gpu, |e| matches!(e.kind, OverviewOpener::Pointer(_)));
        turn_cube(&mut gpu, (160.0, 120.0), dx);
        assert_eq!(
            gpu.fixture().state().overview_shown(),
            Some((Mode::Declared(id), output)),
            "{wire}: the default package's cube"
        );
        let target = after(MonotonicClock.now(), 400);
        assert!(gpu.present_at(target), "{wire}: the default package's cube");
        let declared = gpu.read_output();
        let what = format!("default-cube-30-{wire}");
        if decorated {
            for image in [&today, &declared] {
                let bar = red(image, title.x(), title.y());
                let face = red(image, above.x(), above.y());
                assert!(
                    bar > face.saturating_add(8) && bar < red(image, lit.x(), lit.y()),
                    "{what}: title bar {bar} over face {face}"
                );
            }
        } else {
            let expected = reference(&mut gpu, target);
            assert_matches(&mut gpu, &what, &expected, &declared, Tolerance::FILTERED);
        }
        assert_matches(
            &mut gpu,
            &format!("{what}-against-today"),
            &today,
            &declared,
            Tolerance::FILTERED,
        );
        let path = gpu.env().artifact_dir().join(format!("{what}.ppm"));
        koke_render::reference::write_ppm(&path, &declared)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let scene = gpu.fixture().state_mut().scene_at(output, target);
        let faces = scene
            .declared
            .as_ref()
            .expect("the declared cube")
            .nodes
            .len();
        assert_eq!(
            faces, 2,
            "{what}: the face shown, and group 4's from the left"
        );
        drop(scene);
        let shown = red(&declared, lit.x(), lit.y());
        assert!(
            shown > 128 && shown < 255,
            "{what}: the window, lit at 30°: {shown}"
        );
        assert_eq!(
            red(&declared, left.x(), left.y()),
            0,
            "{what}: group 4's face is black"
        );
        assert_eq!(red(&declared, 1.0, 1.0), 26, "{what}: the background");

        gpu.fixture().state_mut().effects_device_lost();
        assert!(gpu.fixture().state().overview_shown().is_none());
        gpu.fixture().button(BTN_LEFT, false);
        gpu.fixture()
            .inject(InputEvent::KeyboardReset { held: Vec::new() });
        forget_defaults(&mut gpu);
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m4-plan E14's L3 (the fast switcher's 0.7) on the default package's fast switcher: two
/// white 64x48 windows on black, Alt+Escape over the output at the scales 1 and 1.5: the
/// window chosen (the one after the focused one, as today's) whole and the other at 0.7 of
/// its white, as the CPU reference has it and as today's fast switcher draws it, within
/// today's tolerance (`EDGED`, the opacity L3's); letting Alt go closes it at once.
#[test]
fn the_default_fast_switcher_on_the_gpu() {
    let mut gpu = GpuFixture::new("the_default_fast_switcher_on_the_gpu");
    gpu.fixture().bypass_trial_markers();
    let mut client = gpu.fixture().connect().expect("a client");
    let a = white_at(&mut gpu, &mut client, (64, 48), false, (20.0, 20.0));
    let b = white_at(&mut gpu, &mut client, (64, 48), false, (150.0, 100.0));

    for wire in [120, 180] {
        let scale = Scale120::from_wire(wire).expect("a scale");
        gpu.set_output(320, 240, scale);
        let output = gpu.fixture().output_id();
        let k = scale.as_f64();
        let open = |gpu: &mut GpuFixture| {
            gpu.fixture().pointer_at(200.0, 150.0);
            gpu.fixture().inject(InputEvent::PointerLeft);
            gpu.fixture().key(KEY_LEFTALT, true);
            gpu.fixture().key_combo(&[KEY_ESC]);
        };

        open(&mut gpu);
        assert_eq!(
            gpu.fixture().state().overview_shown(),
            Some((Mode::FastSwitcher, output)),
            "{wire}: today's fast switcher"
        );
        let now = MonotonicClock.now();
        assert!(gpu.present_at(now), "{wire}: today's fast switcher");
        let today = gpu.read_output();
        let today_in_place =
            (gpu.fixture().state().fx.in_place().cloned()).expect("today's windows in place");
        let chosen = today_in_place.front.expect("today's chosen window");
        // Ended without its choice: the focus stays for the default package's run.
        gpu.fixture().state_mut().end_overview(End::VtLeft);
        gpu.fixture().key(KEY_LEFTALT, false);
        assert!(gpu.fixture().state().overview_shown().is_none());
        assert!(gpu.present(), "{wire}: the windows as they are");

        let id = declare_defaults(&mut gpu, |e| {
            e.config_action.as_deref() == Some("fast-switcher")
        });
        open(&mut gpu);
        assert_eq!(
            gpu.fixture().state().overview_shown(),
            Some((Mode::Declared(id), output)),
            "{wire}: the default package's fast switcher"
        );
        let now = MonotonicClock.now();
        assert!(gpu.present_at(now), "{wire}: the default package's");
        let declared = gpu.read_output();
        let in_place = (gpu.fixture().state().fx.in_place().cloned()).expect("windows in place");
        assert_eq!(in_place, today_in_place);
        let expected = reference(&mut gpu, now);
        let what = format!("default-fast-switcher-{wire}");
        assert_matches(&mut gpu, &what, &expected, &declared, Tolerance::EDGED);
        assert_matches(
            &mut gpu,
            &format!("{what}-against-today"),
            &today,
            &declared,
            Tolerance::EDGED,
        );
        let (whole, dim) = if chosen == a {
            ((52.0, 44.0), (182.0, 124.0))
        } else {
            assert_eq!(chosen, b);
            ((182.0, 124.0), (52.0, 44.0))
        };
        assert_eq!(red(&declared, whole.0 * k, whole.1 * k), 255, "{what}");
        let dimmed = red(&declared, dim.0 * k, dim.1 * k);
        assert!(
            dimmed.abs_diff(179) <= 1,
            "{what}: the other at 0.7: {dimmed}"
        );
        gpu.fixture().key(KEY_LEFTALT, false);
        assert!(
            gpu.fixture().state().overview_shown().is_none(),
            "closed at once"
        );
        // Its windows in place went with the mode (the close gives input back and clears them,
        // J-6993);
        // the frame after it draws the windows as they are.
        assert!(gpu.present(), "{wire}: the windows as they are again");
        assert!(gpu.fixture().state().fx.in_place().is_none());
        // Its choice moved the focus: back to `b` for the next scale's run.
        gpu.fixture()
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Focus(Some(b))));
        forget_defaults(&mut gpu);
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// The default package's cube opened (Alt+Ctrl and the left button at the output's middle)
/// and turned 30°, on the fixture's 320x240 output at scale 1; its id.
fn open_default_cube(gpu: &mut GpuFixture) -> u32 {
    let id = declare_defaults(gpu, |e| matches!(e.kind, OverviewOpener::Pointer(_)));
    turn_cube(gpu, (160.0, 120.0), 30f64.to_radians() / 0.02);
    let output = gpu.fixture().output_id();
    assert_eq!(
        gpu.fixture().state().overview_shown(),
        Some((Mode::Declared(id), output)),
        "the default package's cube shows"
    );
    id
}

/// J-2930's L3 (today's `a_curved_window_of_two_surfaces_on_the_cube_is_drawn_from_its_layer`)
/// on the default package's cube: a PQ window with an untagged subsurface on the face shown
/// takes its raw layer (the runtime attaches it for a declared face as for today's) and is
/// drawn from it: the face shows the window, lit.
#[test]
fn a_curved_window_on_the_default_cube_is_drawn_from_its_layer() {
    use crate::testkit::client::ParamsRequest;
    use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
        Primaries, TransferFunction,
    };

    let mut gpu = GpuFixture::new("a_curved_window_on_the_default_cube_is_drawn_from_its_layer");
    let mut client = gpu.fixture().connect().expect("a client");
    let manager = client.bind_color_manager(2).expect("a manager");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.commit(toplevel).expect("the initial commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: 64,
                height: 48,
            },
        )
        .expect("mapped");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let a = gpu.fixture().state().windows().focus().expect("the window");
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
    let size = (gpu.fixture().state().windows().rect(a))
        .expect("placed")
        .size();
    let at = Rect::new(Point::new(150.0, 90.0), size).expect("a frame");
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(a, at)));
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");

    gpu.set_output(320, 240, Scale120::ONE);
    cube_groups(&mut gpu, &[(a, 1)]);
    open_default_cube(&mut gpu);
    let target = after(MonotonicClock.now(), 400);
    let scene = gpu.present_prepared_at(target);
    let node = (scene.declared.as_ref())
        .and_then(|d| {
            d.nodes.iter().find(|n| {
                matches!(&n.content, crate::elements::declared::NodeContent::Face { windows, .. }
                    if !windows.is_empty())
            })
        })
        .expect("the face shown");
    let crate::elements::declared::NodeContent::Face { windows, .. } = &node.content else {
        unreachable!("a face");
    };
    assert!(
        windows[0].layer.is_some(),
        "the face's window takes its layer"
    );
    assert_eq!(gpu.window_layers(), 1, "one layer, the window's");
    let actual = gpu.read_output();
    let middle = node.map.map(Point::new(182.0, 114.0)).expect("maps");
    let lit = red(&actual, middle.x(), middle.y());
    assert!(lit > 128, "the window shows, lit at 30°: {lit}");

    gpu.fixture().state_mut().effects_device_lost();
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// J-3062's L3 (today's `a_ycbcr_panel_on_the_cube_is_drawn_from_its_layer`) on the default
/// package's cube, whose faces show the panels (`panels = true`, J-6755): an NV12 background
/// panel on the face shown takes its raw layer and is drawn from it, decoded: the face shows
/// the panel's gray, lit.
#[test]
fn a_ycbcr_panel_on_the_default_cube_is_drawn_from_its_layer() {
    use koke_color::ycbcr::CodeDepth;
    use smithay::backend::allocator::{Fourcc, Modifier};
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

    use crate::elements::scene::SceneLayer;
    use crate::testkit::client::{DmabufCreate, DmabufSpec, DmabufSpecPlane, LayerSpec};
    use crate::vk_smithay::testing::export_ycbcr;

    let mut gpu = GpuFixture::with_checked_client_formats(
        "a_ycbcr_panel_on_the_default_cube_is_drawn_from_its_layer",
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
    gpu.settle();
    gpu.fixture()
        .pump_until(&mut [&mut client], |f, _| {
            f.census().count(crate::app::census_keys::FENCE_WAITS) == 0
        })
        .expect("the commit applies once the device's fill signals");

    cube_groups(&mut gpu, &[]);
    open_default_cube(&mut gpu);
    let target = after(MonotonicClock.now(), 400);
    let scene = gpu.present_prepared_at(target);
    let shown = (scene.layers.iter())
        .find(|shown| shown.layer == SceneLayer::Background)
        .expect("the panel");
    assert!(shown.raw_layer.is_some(), "the panel takes its layer");
    assert_eq!(gpu.window_layers(), 1, "one layer, the panel's");
    let actual = gpu.read_output();
    let declared = scene.declared.as_ref().expect("the default package's cube");
    // The face shown is the nearest: drawn first.
    let middle = declared.nodes[0]
        .map
        .map(Point::new(160.0, 120.0))
        .expect("maps");
    let lit = red(&actual, middle.x(), middle.y());
    assert!(lit > 100, "the panel shows, lit at 30°: {lit}");

    gpu.fixture().state_mut().effects_device_lost();
    drop(client);
    drop(export);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}
