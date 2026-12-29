// SPDX-License-Identifier: GPL-3.0-or-later
//! O2's L3: declared modes drawn on the GPU (feature `gpu-tests`; run through
//! `scripts/check-gpu.sh`), read back by an independent device, each a mode built in the app's
//! model, held as a declared one and opened by kokeWM's open path (the render path evaluates
//! and draws it each frame): thumbnails through a perspective homography cut at their clip, faces in depth
//! order with their tints, and declared frames that reproduce today's cube (turned 30°) and
//! expo, compared with today's draw within its tolerance. The heavy effects' trial markers
//! are bypassed, as `--debug-no-trial-markers` does.

use std::time::Duration;

use koke_geom::{GlobalLogical, Homography, OutputPhysical, Point, Rect, Scale120, Size};
use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId as PolicyGroupId, PolicyOutputId,
};
use koke_render::EncodeDamage;
use koke_render::reference::{Image8, RefTexture, Tolerance};
use koke_time::{Clock as _, MonoTime};
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::utils::Transform;

use std::rc::Rc;

use koke_policy::contract::OverviewModeId;

use super::tests::modes::{Look, mode, mode_on, rect, template, unit_onto};
use crate::app::clock::MonotonicClock;
use crate::app::gpu_tests::assert_matches;
use crate::app::overview::declared::check::DeclaredMode;
use crate::app::overview::declared::mode::{Source, Template, View};
use crate::app::overview::open::Opening;
use crate::app::overview::{End, Mode};
use crate::app::policy::bridge::{Effect, policy_window};
use crate::elements::declared::NodePicture;
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::testkit::client::{ShmContents, TestClient};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::input_codes::{KEY_E, KEY_LEFTMETA};
use crate::testkit::recording::{RecordingFramebuffer, RecordingRenderer};
use crate::vk_smithay::frame_ops::{TextureFilters, replay};
use crate::vk_smithay::testing;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

// K3's: an overview's cards carry their windows' decorations (judgment-log 142).
mod cards;
// K4''s: a large card draws its window's own layer (judgment-log 142.6).
mod layers;
// K6's: a lifted window leaves its place to what is behind it, its card shows it (judgment-log
// 142.8).
mod lift;
// W-O's: a window lifted and flying to its tile (m8-plan 3.3).
mod send;

/// The clear color of the presenter.
const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);
/// Wayfire's `#1A1A1AFF`.
const BACKGROUND: u8 = 26;

fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

fn logical(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

/// Maps a white `w`x`h` window of `client` with its frame at `at`; its id.
fn white_at(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    (w, h): (i32, i32),
    at: (f64, f64),
) -> WindowId {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client.commit(toplevel).expect("the initial commit");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: w,
                height: h,
            },
        )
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
    let rest = Rect::new(Point::new(at.0, at.1), size).expect("a frame");
    gpu.fixture()
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rest)));
    gpu.fixture().roundtrip(client).expect("a roundtrip");
    id
}

/// Groups `1..=n` on the grid (`columns` a row), `windows` each given its group, the output
/// showing group 1.
fn grouped(gpu: &mut GpuFixture, n: u32, columns: u32, windows: &[(WindowId, u32)]) {
    let fixture = gpu.fixture();
    let output = PolicyOutputId(fixture.output_id().0);
    let mut commands = vec![Command::DeclareGroups(
        (0..n)
            .map(|i| GroupDecl {
                id: PolicyGroupId(i + 1),
                name: format!("{}", i + 1),
                output: None,
                cell: Some(GridCell {
                    column: i % columns,
                    row: i / columns,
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
    fixture.state_mut().apply_commands(commands, 2);
}

/// Opens `mode` on the fixture's output by kokeWM's open path, held as one of the declared
/// modes; the render path evaluates and draws it from then on.
fn open(gpu: &mut GpuFixture, mode: Rc<DeclaredMode>) {
    let output = gpu.fixture().output_id();
    let id = OverviewModeId(mode.id);
    let state = gpu.fixture().state_mut();
    state.hold_declared_overview(mode);
    assert!(
        state.open_declared_mode(id, output, Opening::default()),
        "the mode opens"
    );
}

/// The open mode closes (its closing: at once).
fn close(gpu: &mut GpuFixture) {
    gpu.fixture().state_mut().cancel_overview();
    assert!(gpu.fixture().state().overview_shown().is_none());
}

/// What the CPU reference draws for the fixture's scene on its output for `target`, every
/// client texture white (the windows here are white; thumbnails are not drawn by it).
fn reference(gpu: &mut GpuFixture, target: MonoTime) -> Image8 {
    let frame = gpu.frame();
    let id = gpu.fixture().output_id();
    let mut scene = gpu.fixture().state_mut().scene_at(id, target);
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
    reference.finish(&EncodeDamage::Full, None)
}

fn red(image: &Image8, p: Point<f64, OutputPhysical>) -> u8 {
    image.rgba(p.x() as u32, p.y() as u32)[0]
}

/// `p` moved `by` px toward `to`.
fn toward(
    p: Point<f64, OutputPhysical>,
    to: Point<f64, OutputPhysical>,
    by: f64,
) -> Point<f64, OutputPhysical> {
    let (dx, dy) = (to.x() - p.x(), to.y() - p.y());
    let d = dx.hypot(dy);
    Point::new(p.x() + dx / d * by, p.y() + dy / d * by)
}

/// O2's thumbnails through a perspective and a clip: two white windows of the group the output
/// shows, one half off the output's left edge, drawn by one GROUP node (the expo's path) whose
/// homography is a perspective. Just inside each corner of each window's part within the clip,
/// as the homography maps it, the output is white; just outside, the background: the window
/// half off the output shows its half on it alone (cut at the clip, not stretched), and the
/// perspective is the homography's (an affine map would miss the far corners).
#[test]
fn a_declared_modes_thumbnails_through_a_perspective_and_a_clip_on_the_gpu() {
    let mut gpu =
        GpuFixture::new("a_declared_modes_thumbnails_through_a_perspective_and_a_clip_on_the_gpu");
    gpu.fixture().bypass_trial_markers();
    gpu.set_output(640, 400, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let a = white_at(&mut gpu, &mut client, (160, 100), (-80.0, 40.0));
    let b = white_at(&mut gpu, &mut client, (160, 100), (360.0, 220.0));
    grouped(&mut gpu, 2, 2, &[(a, 1), (b, 1)]);
    assert!(gpu.present(), "the desktop");

    let output = rect(0.0, 0.0, 640.0, 400.0);
    let perspective = Homography::<OutputPhysical, OutputPhysical>::from_rows([
        [384.0, 0.0, 100.0],
        [0.0, 240.0, 60.0],
        [0.3, 0.0, 1.0],
    ]);
    open(
        &mut gpu,
        mode(
            Source::GroupGrid,
            vec![template(View::Group, false, 0)],
            &[Look::once(perspective)],
        ),
    );
    let target = after(MonotonicClock.now(), 20);
    assert!(gpu.present_at(target), "a frame");
    assert_eq!(gpu.thumbnails_kept(), 2);
    let image = gpu.read_output();
    let path = gpu.env().artifact_dir().join("declared-perspective.ppm");
    koke_render::reference::write_ppm(&path, &image)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));

    let id = gpu.fixture().output_id();
    let scene = gpu.fixture().state_mut().scene_at(id, target);
    let declared = scene.declared.as_ref().expect("the declared mode");
    let map = declared.nodes[0].map;
    assert!(!map.is_affine());
    let crate::elements::declared::NodeContent::Thumbnails { windows, .. } =
        &declared.nodes[0].content
    else {
        panic!("thumbnails");
    };
    assert_eq!(windows.len(), 2);
    for w in windows {
        let size = w.window.geometry().size;
        let rest = rect(w.loc.x(), w.loc.y(), f64::from(size.w), f64::from(size.h));
        let shows = rest.intersection(&output).expect("a part shows");
        let quad = map.project(shows).expect("in front").corners();
        let middle = map
            .map(Point::new(
                shows.left() + shows.width() / 2.0,
                shows.top() + shows.height() / 2.0,
            ))
            .expect("maps");
        assert_eq!(red(&image, middle), 255, "{:?}'s middle", w.loc);
        for corner in quad {
            let inside = toward(corner, middle, 3.0);
            let outside = toward(corner, middle, -3.0);
            assert!(red(&image, inside) > 200, "inside {inside:?}");
            assert_eq!(red(&image, outside), BACKGROUND, "outside {outside:?}");
        }
    }
    let cut = map
        .map(Point::new(-40.0, 90.0))
        .expect("the cut half's place");
    assert_eq!(
        red(&image, cut),
        BACKGROUND,
        "the half off the output is cut"
    );

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// O2's faces in depth order (the cube's path: live windows, black, a painter's algorithm):
/// group 1's face (a white window in its top-left quarter, black elsewhere) nearer than group
/// 2's (white all over, at brightness 0.5), overlapping it: where they overlap the nearer
/// face's black hides the farther; the farther shows grey (127–128) elsewhere; and the frame
/// is the CPU reference's.
#[test]
fn declared_faces_in_depth_order_with_their_tints_on_the_gpu() {
    let mut gpu = GpuFixture::new("declared_faces_in_depth_order_with_their_tints_on_the_gpu");
    gpu.fixture().bypass_trial_markers();
    gpu.set_output(640, 400, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let a = white_at(&mut gpu, &mut client, (320, 200), (0.0, 0.0));
    let b = white_at(&mut gpu, &mut client, (640, 400), (0.0, 0.0));
    grouped(&mut gpu, 2, 2, &[(a, 1), (b, 2)]);
    assert!(gpu.present(), "the desktop");

    let near = rect(50.0, 50.0, 300.0, 200.0);
    let far = rect(200.0, 100.0, 300.0, 200.0);
    open(
        &mut gpu,
        mode(
            Source::GroupRow,
            vec![template(View::Group, true, 0)],
            &[Look::each(vec![unit_onto(near), unit_onto(far)])
                .depths(vec![1.0, 2.0])
                .brightness(vec![1.0, 0.5])],
        ),
    );
    let target = after(MonotonicClock.now(), 20);
    assert!(gpu.present_at(target), "a frame");
    let image = gpu.read_output();
    let expected = reference(&mut gpu, target);
    assert_matches(
        &mut gpu,
        "declared-faces",
        &expected,
        &image,
        Tolerance::FILTERED,
    );

    let p = |x: f64, y: f64| Point::<f64, OutputPhysical>::new(x, y);
    assert_eq!(red(&image, p(100.0, 75.0)), 255, "group 1's window");
    assert_eq!(
        red(&image, p(300.0, 200.0)),
        0,
        "the nearer face's black over the farther"
    );
    let grey = red(&image, p(450.0, 280.0));
    assert!(
        (127..=128).contains(&grey),
        "the farther face at 0.5: {grey}"
    );
    assert_eq!(red(&image, p(10.0, 10.0)), BACKGROUND);

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// Groups 1–4 on the grid's first row, `windows` in them, the output showing group 1; the
/// heavy effects' trials bypassed (today's cube tests' `cube_groups`).
fn cube_groups(gpu: &mut GpuFixture, windows: &[(WindowId, u32)]) {
    grouped(gpu, 4, 4, windows);
    gpu.fixture().bypass_trial_markers();
}

/// Opens today's cube with Alt, Ctrl and the left button at the output's logical point `at`
/// and drags it `dx` logical pixels across (today's cube tests' `turn_cube`).
fn turn_cube(gpu: &mut GpuFixture, at: (f64, f64), dx: f64) {
    use crate::input::InputEvent;
    use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTALT, KEY_LEFTCTRL};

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
    fixture.state_mut().touch_cursor(true);
}

/// The template of a declared cube's faces: for each group of the row, its panels shown.
fn face_template() -> Template {
    Template {
        panels: true,
        ..template(View::Group, true, 0)
    }
}

/// m7-plan 7's O GPU row: today's cube turned 30° (m4-plan E12's L3) and a declared frame that
/// reproduces it (GROUP_ROW's faces at today's faces' maps, depths and lights, the faces not
/// seen turned away) draw the same within today's tolerance, at the scales 1 and 1.5.
#[test]
fn a_declared_cube_draws_as_todays_cube_on_the_gpu() {
    let mut gpu = GpuFixture::new("a_declared_cube_draws_as_todays_cube_on_the_gpu");
    let mut client = gpu.fixture().connect().expect("a client");
    let a = white_at(&mut gpu, &mut client, (64, 48), (150.0, 90.0));
    let b = white_at(&mut gpu, &mut client, (64, 48), (60.0, 40.0));

    for wire in [120, 180] {
        let scale = Scale120::from_wire(wire).expect("a scale");
        gpu.set_output(320, 240, scale);
        cube_groups(&mut gpu, &[(a, 1), (b, 2)]);
        turn_cube(&mut gpu, (160.0, 120.0), 30f64.to_radians() / 0.02);
        let output = gpu.fixture().output_id();
        assert!(
            gpu.fixture().state().overview_shown().is_some(),
            "{wire}: the cube shows"
        );
        let target = after(MonotonicClock.now(), 400);
        assert!(gpu.present_at(target), "{wire}: today's cube");
        let today = gpu.read_output();
        let scene = gpu.fixture().state_mut().scene_at(output, target);
        let cube = scene.cube.as_ref().expect("the cube");
        let size = gpu.frame().physical_size();
        let (w, h) = (f64::from(size.w()), f64::from(size.h()));
        let onto_output = unit_onto(rect(0.0, 0.0, w, h));
        let away = Homography::<OutputPhysical, OutputPhysical>::from_rows([
            [-w, 0.0, w],
            [0.0, h, 0.0],
            [0.0, 0.0, 1.0],
        ]);
        let n = 4;
        let mut transforms = vec![away; n];
        let mut depths = vec![10.0; n];
        let mut lights = vec![1.0; n];
        for (nearness, face) in cube.faces.iter().enumerate() {
            transforms[face.part] = onto_output.then(&face.map);
            depths[face.part] = nearness as f64;
            lights[face.part] = f64::from(face.brightness);
        }
        let background =
            u32::from_be_bytes(gpu.fixture().state().config().effects.cube.background.0);
        drop(scene);
        gpu.fixture().state_mut().end_overview(End::VtLeft);
        gpu.fixture()
            .button(crate::testkit::input_codes::BTN_LEFT, false);
        gpu.fixture()
            .inject(crate::input::InputEvent::KeyboardReset { held: Vec::new() });
        assert!(gpu.fixture().state().overview_shown().is_none());

        open(
            &mut gpu,
            mode_on(
                Source::GroupRow,
                vec![face_template()],
                &[Look::each(transforms).depths(depths).brightness(lights)],
                background,
            ),
        );
        assert!(gpu.present_at(target), "{wire}: the declared cube");
        let declared = gpu.read_output();
        let what = format!("declared-cube-30-{wire}");
        assert_matches(&mut gpu, &what, &today, &declared, Tolerance::FILTERED);
        let path = gpu.env().artifact_dir().join(format!("{what}.ppm"));
        koke_render::reference::write_ppm(&path, &declared)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        close(&mut gpu);
        assert!(gpu.present_at(after(target, 10)));
        assert!(
            gpu.fixture()
                .state()
                .declared_overview_hits(output)
                .is_none()
        );
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m7-plan 7's O GPU row: today's expo once it opened (m4-plan E9's L3: three white 320x200
/// windows of groups 1, 2 and 6 on a 640x400 output; Wayfire's 4x3 grid) and a declared frame
/// that reproduces it (GROUP_GRID's tiles at today's maps and lights, from thumbnails) draw the
/// same within today's tolerance. The declared frame's items are the three groups that show
/// windows (the empty tiles draw nothing either way).
#[test]
fn a_declared_expo_draws_as_todays_expo_on_the_gpu() {
    let mut gpu = GpuFixture::new("a_declared_expo_draws_as_todays_expo_on_the_gpu");
    gpu.fixture().bypass_trial_markers();
    gpu.set_output(640, 400, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let ids: Vec<WindowId> = (0..3)
        .map(|_| white_at(&mut gpu, &mut client, (320, 200), (0.0, 0.0)))
        .collect();
    for &id in &ids {
        gpu.fixture()
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, logical(0.0, 0.0, 320.0, 200.0))));
    }
    grouped(&mut gpu, 12, 4, &[(ids[0], 1), (ids[1], 2), (ids[2], 6)]);
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "the desktop");

    let start = MonotonicClock.now();
    gpu.fixture().key_combo(&[KEY_LEFTMETA, KEY_E]);
    // Past its opening (300 ms).
    let target = after(start, 400);
    assert!(gpu.present_at(target), "today's expo");
    let today = gpu.read_output();
    let output = gpu.fixture().output_id();
    let scene = gpu.fixture().state_mut().scene_at(output, target);
    let overview = scene.overview.as_ref().expect("the expo");
    // The tiles that show windows (groups 1, 2 and 6, items 0, 1 and 5 of the grid's 12): the
    // looks are theirs; the others draw nothing.
    let full = rect(0.0, 0.0, 640.0, 400.0);
    let shown = [0usize, 1, 5];
    let mut transforms = vec![unit_onto(full); shown.len()];
    let mut lights = vec![1.0; shown.len()];
    for m in &overview.windows {
        let at = (ids.iter().enumerate())
            .find(|(_, id)| {
                gpu.fixture()
                    .state()
                    .windows()
                    .get(**id)
                    .is_some_and(|r| *r.window() == m.window)
            })
            .map(|(at, _)| at)
            .expect("one of the windows");
        transforms[at] = Homography::from_rows([
            [m.scale * 640.0, 0.0, m.offset.x()],
            [0.0, m.scale * 400.0, m.offset.y()],
            [0.0, 0.0, 1.0],
        ]);
        lights[at] = f64::from(m.tint[0]);
    }
    assert_eq!(overview.windows.len(), 3);
    drop(scene);
    gpu.fixture().state_mut().end_overview(End::VtLeft);
    assert!(gpu.fixture().state().overview_shown().is_none());

    open(
        &mut gpu,
        mode(
            Source::GroupGrid,
            vec![template(View::Group, true, 0)],
            &[Look::each(transforms).brightness(lights).at(shown.to_vec())],
        ),
    );
    assert!(gpu.present_at(target), "the declared expo");
    assert_eq!(gpu.thumbnails_kept(), 3);
    let declared = gpu.read_output();
    assert_matches(
        &mut gpu,
        "declared-expo",
        &today,
        &declared,
        Tolerance::FILTERED,
    );

    close(&mut gpu);
    assert!(gpu.present_at(after(target, 10)));
    assert_eq!(gpu.thumbnails_kept(), 0, "let go once the mode closed");

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// The sample's batch (KO's `overview-sample`, as a host of the fourth stage declares it), its
/// mode 4 drawing a node for each window (the sample's has one of no item, which gives fx no
/// window to emphasize) and no background (the SDK's default, opaque black, would hide the
/// windows in place).
fn sample_batch() -> Vec<Command> {
    let mut batch = vec![Command::ResetDeclarations];
    for mut declare in crate::app::overview::modes::sample::modes() {
        if declare.id.0 == 4 {
            let body = declare.body.as_mut().expect("a body");
            body.nodes[0].for_each = true;
            body.background = 0;
        }
        batch.push(Command::DeclareOverview(Box::new(declare)));
    }
    batch
}

/// The fixture's output's pixel's red at `(x, y)`.
fn red_at(image: &Image8, x: f64, y: f64) -> u8 {
    red(image, Point::new(x, y))
}

/// O2 and O3 joined, on the GPU: KO's sample's four modes (one per source kind) declared at
/// the fourth stage, each opened by its binding and drawn by the render path over white
/// windows `a` (group 1, 160x100 at (40, 40)) and `b` (group 2, at (400, 240)) on a 640x400
/// output, then closed by its closing kind:
///
/// | Mode | Opened by | Drawn | Closed |
/// |---|---|---|---|
/// | 1, a group grid | Super+E | a quarter-wide tile per group from thumbnails: `a` in group 1's (chosen, whole), `b` in group 2's at the item value's 0.6, on the background | Escape: after its motion |
/// | 2, a group row | Alt+Ctrl and the left button | faces on the cube's path, nearest first, as the CPU reference draws them | `close`: after its motion |
/// | 3, the output's windows | Alt+Tab (its Tab steps) | a card per window from its window's own layer (K4': a 200-px card of a 160-px window, 1.25 of it, at least `LAYER_FROM`), no thumbnail, the chosen one whole | letting Alt go: the choice, after its motion |
/// | 4, the windows in place (`b` moved to group 1 first) | Alt+Escape | fx's windows in place: both at 0.5 (its frame's 1 − 0.5·OPEN), none whole in front (K6 of judgment-log 142, J-10808) | letting Alt go: at once |
///
/// The thumbnails are let go once each mode closed.
#[test]
fn the_sample_s_four_modes_open_draw_and_close_on_the_gpu() {
    use crate::testkit::input_codes::{BTN_LEFT, KEY_ESC, KEY_LEFTALT, KEY_LEFTCTRL, KEY_TAB};

    let mut gpu = GpuFixture::new("the_sample_s_four_modes_open_draw_and_close_on_the_gpu");
    gpu.fixture().bypass_trial_markers();
    gpu.set_output(640, 400, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let a = white_at(&mut gpu, &mut client, (160, 100), (40.0, 40.0));
    let b = white_at(&mut gpu, &mut client, (160, 100), (400.0, 240.0));
    grouped(&mut gpu, 4, 4, &[(a, 1), (b, 2)]);
    gpu.fixture().state_mut().apply_commands(sample_batch(), 4);
    assert!(gpu.present(), "the desktop");
    let output = gpu.fixture().output_id();
    let shown = |gpu: &mut GpuFixture| gpu.fixture().state().overview_shown();

    // Mode 1.
    gpu.fixture().key_combo(&[KEY_LEFTMETA, KEY_E]);
    assert_eq!(shown(&mut gpu), Some((Mode::Declared(1), output)));
    let t = after(MonotonicClock.now(), 3000);
    assert!(gpu.present_at(t), "the grid");
    assert_eq!(gpu.thumbnails_kept(), 2);
    let image = gpu.read_output();
    let path = gpu.env().artifact_dir().join("sample-grid.ppm");
    koke_render::reference::write_ppm(&path, &image)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(red_at(&image, 30.0, 90.0) > 240, "a in group 1's tile");
    let dimmed = red_at(&image, 280.0, 290.0);
    assert!((145..=160).contains(&dimmed), "b at 0.6: {dimmed}");
    assert_eq!(red_at(&image, 600.0, 20.0), BACKGROUND, "the background");
    gpu.fixture().key_combo(&[KEY_ESC]);
    assert!(gpu.present_at(after(MonotonicClock.now(), 6000)));
    assert_eq!(shown(&mut gpu), None, "closed after its motion");
    assert!(gpu.present_at(after(MonotonicClock.now(), 6010)));
    assert_eq!(gpu.thumbnails_kept(), 0, "let go once it closed");

    // Mode 2.
    gpu.fixture().pointer_at(320.0, 200.0);
    gpu.fixture().key(KEY_LEFTALT, true);
    gpu.fixture().key(KEY_LEFTCTRL, true);
    gpu.fixture().button(BTN_LEFT, true);
    assert_eq!(shown(&mut gpu), Some((Mode::Declared(2), output)));
    // The CPU reference draws no cursor.
    gpu.fixture().state_mut().touch_cursor(true);
    let t = after(MonotonicClock.now(), 1000);
    assert!(gpu.present_at(t), "the row");
    let image = gpu.read_output();
    let expected = reference(&mut gpu, t);
    assert_matches(
        &mut gpu,
        "sample-row",
        &expected,
        &image,
        Tolerance::FILTERED,
    );
    gpu.fixture().state_mut().cancel_overview();
    gpu.fixture().button(BTN_LEFT, false);
    gpu.fixture().key(KEY_LEFTCTRL, false);
    gpu.fixture().key(KEY_LEFTALT, false);
    assert!(gpu.present_at(after(MonotonicClock.now(), 6000)));
    assert_eq!(shown(&mut gpu), None, "closed after its motion");

    // Mode 3.
    gpu.fixture().key(KEY_LEFTALT, true);
    gpu.fixture().key_combo(&[KEY_TAB]);
    assert_eq!(shown(&mut gpu), Some((Mode::Declared(3), output)));
    // Its CHOICE_MOTION and item values are springs: at rest well after a second.
    let t = after(MonotonicClock.now(), 8000);
    let scene = gpu.present_prepared_at(t);
    let kinds: Vec<&str> = (layers::pictures(&scene).iter())
        .map(|picture| match picture {
            Some(NodePicture::Layer(_)) => "layer",
            Some(NodePicture::Thumbnail(_)) => "thumbnail",
            None => "none",
        })
        .collect();
    drop(scene);
    assert_eq!(
        kinds,
        ["layer", "layer"],
        "the cards, at 1.25 of their windows, draw their windows' layers (K4'); thumbnails \
         kept: {}",
        gpu.thumbnails_kept()
    );
    assert_eq!(gpu.thumbnails_kept(), 0, "no thumbnail copied (K4')");
    let image = gpu.read_output();
    let path = gpu.env().artifact_dir().join("sample-cards.ppm");
    koke_render::reference::write_ppm(&path, &image)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(red_at(&image, 320.0, 200.0) > 240, "the chosen card, whole");
    // The other card is a place before or after the chosen one, by the items' order.
    let other = red_at(&image, 100.0, 200.0).max(red_at(&image, 540.0, 200.0));
    assert!(
        (100..250).contains(&other),
        "the other card at 0.7: {other}"
    );
    gpu.fixture().key(KEY_LEFTALT, false);
    assert!(gpu.present_at(after(MonotonicClock.now(), 16000)));
    assert_eq!(shown(&mut gpu), None, "closed after its motion");
    assert!(gpu.present_at(after(MonotonicClock.now(), 16010)));
    // Mode 3 kept no thumbnail (K4'): its cards' layers are let go as
    // `cards::decorated_cards_let_go_of_their_layers_with_the_last_mode_on_the_gpu` checks.
    assert_eq!(gpu.thumbnails_kept(), 0, "let go once it closed");

    // Mode 4, with both windows shown (the cards' choice may have shown group 2).
    gpu.fixture().state_mut().apply_commands(
        vec![
            Command::SetGroup {
                id: policy_window(b),
                group: Some(PolicyGroupId(1)),
            },
            Command::ActivateGroup {
                output: PolicyOutputId(output.0),
                group: PolicyGroupId(1),
                transition: None,
            },
        ],
        4,
    );
    // The pointer back on the output (it left it for the row's reference): the chain opens a
    // mode on the output under the pointer, else the focused window's.
    gpu.fixture().pointer_at(320.0, 380.0);
    gpu.fixture().key(KEY_LEFTALT, true);
    gpu.fixture().key_combo(&[KEY_ESC]);
    assert_eq!(shown(&mut gpu), Some((Mode::Declared(4), output)));
    assert!(gpu.present_at(after(MonotonicClock.now(), 20)), "in place");
    let in_place = (gpu.fixture().state().fx.in_place().cloned()).expect("windows in place");
    assert_eq!(in_place.front, None, "none whole in front");
    assert_eq!(in_place.alphas.len(), 2, "both dimmed: {in_place:?}");
    assert!(
        (in_place.alphas.values()).all(|alpha| (alpha - 0.5).abs() < 1e-6),
        "both at 0.5: {in_place:?}"
    );
    let image = gpu.read_output();
    let places = [(120.0, 90.0), (480.0, 290.0)];
    for (x, y) in places {
        let half = red_at(&image, x, y);
        assert!(
            (100..=160).contains(&half),
            "the window at ({x}, {y}) at 0.5: {half}"
        );
    }
    gpu.fixture().key(KEY_LEFTALT, false);
    assert_eq!(shown(&mut gpu), None, "closed at once");
    assert!(gpu.present_at(after(MonotonicClock.now(), 40)));
    let image = gpu.read_output();
    for (x, y) in places {
        assert!(red_at(&image, x, y) > 240, "({x}, {y}) as it was");
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}
