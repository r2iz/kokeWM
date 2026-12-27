// SPDX-License-Identifier: GPL-3.0-or-later
//! W-O's L3 (m8-plan 3.3's rows: the lifted frame, the end of a flight, a device loss while
//! lifted; feature `gpu-tests`, run through `scripts/check-gpu.sh`): KO's sample's group grid
//! with a drop on its tile, declared at the fifth stage, opened by Super+E and drawn by the
//! render path over a white 320x200 window of group 1 on a 640x400 output, read back by an
//! independent device. The probes stay up and to the left of the pointer (the cursor is drawn
//! down and to its right). The test acts only once the clock is past the grid's frame (drawn
//! for a time ahead, at rest), as input comes after the frames on an output: an input moves the
//! mode's values on from its own time (J-6964), and one from before that frame would start them
//! again from where they were then.

use koke_geom::{OutputPhysical, Point, Scale120};
use koke_policy::contract::{
    Command, OverviewAction, OverviewInput, OverviewSend, OverviewSendTarget, OverviewSendWindow,
    OverviewTrigger,
};
use koke_time::Clock as _;

use super::{BACKGROUND, after, grouped, red, white_at};
use crate::app::clock::MonotonicClock;
use crate::app::overview::Mode;
use crate::app::overview::declared::mode::ItemId;
use crate::app::overview::declared::scene::Node;
use crate::testkit::client::TestClient;
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_E, KEY_LEFTMETA};
use crate::wm::WindowId;
use crate::wm::groups::GroupId;

/// The sample's group grid (mode 1) at the fifth stage, with a drop on its tile that sends the
/// window dragged into the group under the pointer.
fn batch() -> Vec<Command> {
    let mut batch = vec![Command::ResetDeclarations];
    for mut declare in crate::app::overview::modes::sample::modes() {
        if declare.id.0 != 1 {
            continue;
        }
        let body = declare.body.as_mut().expect("a body");
        body.inputs.push(OverviewInput {
            on: OverviewTrigger::Drop(0),
            action: Some(OverviewAction::SendWindow(OverviewSend {
                window: Some(OverviewSendWindow::Dragged),
                to: Some(OverviewSendTarget::UnderPointer),
                follow: false,
            })),
        });
        batch.push(Command::DeclareOverview(Box::new(declare)));
    }
    batch
}

/// A white 320x200 window `a` at (40, 40) in group 1 of four on a row, the expo declared and
/// opened, drawn at rest, and the clock past that frame.
fn expo_over(gpu: &mut GpuFixture) -> (TestClient, WindowId) {
    gpu.fixture().bypass_trial_markers();
    gpu.set_output(640, 400, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let a = white_at(gpu, &mut client, (320, 200), (40.0, 40.0));
    grouped(gpu, 4, 4, &[(a, 1)]);
    gpu.fixture().state_mut().apply_commands(batch(), 5);
    assert!(gpu.present(), "the desktop");
    gpu.fixture().pointer_at(320.0, 380.0);
    gpu.fixture().key_combo(&[KEY_LEFTMETA, KEY_E]);
    let output = gpu.fixture().output_id();
    assert_eq!(
        gpu.fixture().state().overview_shown(),
        Some((Mode::Declared(1), output))
    );
    let rest = after(MonotonicClock.now(), 3000);
    assert!(gpu.present_at(rest), "the grid");
    std::thread::sleep(rest.saturating_duration_since(MonotonicClock.now()));
    (client, a)
}

/// Group `group`'s tile in the frame evaluated last.
fn tile(gpu: &mut GpuFixture, group: u32) -> Node {
    let output = gpu.fixture().output_id();
    let open = (gpu.fixture().state()).open_declared(output).expect("open");
    (open.frame.as_ref().expect("a frame").draws().iter())
        .find(|n| {
            n.item
                .is_some_and(|(_, item)| item == ItemId::Group(GroupId(group)))
        })
        .expect("the group's tile")
        .clone()
}

/// Where group `group`'s tile draws the output's point (`x`, `y`) in the frame evaluated last.
fn on_tile(gpu: &mut GpuFixture, group: u32, x: f64, y: f64) -> Point<f64, OutputPhysical> {
    (tile(gpu, group).map.map(Point::new(x, y))).expect("drawn")
}

/// The red that group `group`'s tile in the frame evaluated last gives a white window (its
/// tint's brightness).
fn white_in_tile(gpu: &mut GpuFixture, group: u32) -> u8 {
    (255.0 * tile(gpu, group).tint.brightness).round() as u8
}

/// The pointer presses at `from` and carries the window there by `by` (past the lift's
/// distance).
fn lift(gpu: &mut GpuFixture, from: Point<f64, OutputPhysical>, by: (f64, f64)) {
    gpu.fixture().pointer_at(from.x(), from.y());
    gpu.fixture().button(BTN_LEFT, true);
    gpu.fixture()
        .pointer_at(from.x() + by.0 / 2.0, from.y() + by.1 / 2.0);
    gpu.fixture().pointer_at(from.x() + by.0, from.y() + by.1);
}

/// m8-plan 3.3's lifted frame: the window held near its bottom right and carried 120 px across
/// and 60 down shows whole there (its top left just inside, in its tile's light: the pointer
/// chose the second tile on its way, so the first and the window it carries are dimmed,
/// J-8668) and no more in its tile (the background where its top left was).
#[test]
fn a_lifted_window_s_frame_on_the_gpu() {
    let mut gpu = GpuFixture::new("a_lifted_window_s_frame_on_the_gpu");
    let (client, _a) = expo_over(&mut gpu);
    let corner = on_tile(&mut gpu, 1, 48.0, 48.0);
    let held = on_tile(&mut gpu, 1, 340.0, 220.0);
    lift(&mut gpu, held, (120.0, 60.0));
    assert!(gpu.present_at(after(MonotonicClock.now(), 3000)), "lifted");
    let image = gpu.read_output();
    let path = gpu.env().artifact_dir().join("lifted.ppm");
    koke_render::reference::write_ppm(&path, &image)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let moved = Point::new(corner.x() + 120.0, corner.y() + 60.0);
    let light = white_in_tile(&mut gpu, 1);
    assert!(
        light.abs_diff(BACKGROUND) > 100,
        "a light apart from the background"
    );
    assert!(
        red(&image, moved).abs_diff(light) <= 1,
        "carried, whole: {moved:?} is {}, its tile's light {light}",
        red(&image, moved)
    );
    assert_eq!(red(&image, corner), BACKGROUND, "out of its tile");

    gpu.fixture().button(BTN_LEFT, false);
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

#[test]
fn expo_lifts_a_turned_window_by_its_visible_edge() {
    let mut gpu = GpuFixture::new("expo_lifts_a_turned_window_by_its_visible_edge");
    let (client, a) = expo_over(&mut gpu);
    gpu.fixture()
        .state_mut()
        .fx_mut()
        .set_rotation(a, std::f64::consts::FRAC_PI_2);
    assert!(gpu.present(), "turned");
    // The quarter turn extends the window down to y=300 and moves its left edge to x=100.
    let held = on_tile(&mut gpu, 1, 200.0, 276.0);
    let inside = on_tile(&mut gpu, 1, 160.0, 268.0);
    let outside = on_tile(&mut gpu, 1, 64.0, 140.0);
    let image = gpu.read_output();
    assert!(red(&image, inside).abs_diff(white_in_tile(&mut gpu, 1)) <= 1);
    assert_eq!(red(&image, outside), BACKGROUND);
    lift(&mut gpu, held, (120.0, 60.0));
    assert!(gpu.present_at(after(MonotonicClock.now(), 3000)), "lifted");
    let image = gpu.read_output();
    let moved = Point::new(inside.x() + 120.0, inside.y() + 60.0);
    assert!(red(&image, moved).abs_diff(white_in_tile(&mut gpu, 1)) <= 1);
    assert_eq!(red(&image, inside), BACKGROUND);
    gpu.fixture().button(BTN_LEFT, false);
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m8-plan 3.3's end of a flight: the window dropped at the third tile's bottom right (where
/// it is kept inside the output, 10 px up and to the left of where it was let go) flies to its
/// place there; once it landed the output asks for no frame, the window shows in the third tile
/// at that place (its top left just inside, white), and its old place in the first is the
/// background. The sample's hover choice may ask for frames while the window flies, so the L2
/// pins that the flight asks for them and that a landed flight leaves the mode's flights
/// (`a_dropped_window_flies_to_its_tile_and_frames_stop_once_it_landed`, a still expo: J-8670).
#[test]
fn the_end_of_a_flight_on_the_gpu() {
    let mut gpu = GpuFixture::new("the_end_of_a_flight_on_the_gpu");
    let (client, a) = expo_over(&mut gpu);
    let output = gpu.fixture().output_id();
    let corner = on_tile(&mut gpu, 1, 48.0, 48.0);
    let held = on_tile(&mut gpu, 1, 340.0, 220.0);
    let to = on_tile(&mut gpu, 3, 630.0, 390.0);
    lift(&mut gpu, held, (to.x() - held.x(), to.y() - held.y()));
    gpu.fixture().button(BTN_LEFT, false);
    assert_eq!(
        gpu.fixture().state().windows().group(a),
        Some(GroupId(3)),
        "sent"
    );
    assert!(gpu.present_at(after(MonotonicClock.now(), 16)), "in flight");
    assert!(gpu.fixture().state().output_animating(output), "it flies");
    assert!(gpu.present_at(after(MonotonicClock.now(), 3000)), "landed");
    assert!(!gpu.fixture().state().output_animating(output), "at rest");
    let image = gpu.read_output();
    let path = gpu.env().artifact_dir().join("landed.ppm");
    koke_render::reference::write_ppm(&path, &image)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let rest = gpu.fixture().state().windows().rect(a).expect("placed");
    assert_eq!((rest.left(), rest.top()), (320.0, 200.0), "kept inside");
    let landed = on_tile(&mut gpu, 3, 328.0, 208.0);
    assert!(red(&image, landed) > 240, "in the third tile: {landed:?}");
    assert_eq!(red(&image, corner), BACKGROUND, "gone from the first");

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// m8-plan 3.3's device rebuild: a device loss while a window is lifted ends the mode at once
/// (`End::Rebuilt`) and sends nothing; the next frame is the desktop, the window where it was.
#[test]
fn a_device_loss_while_lifted_sends_nothing_on_the_gpu() {
    let mut gpu = GpuFixture::new("a_device_loss_while_lifted_sends_nothing_on_the_gpu");
    let (client, a) = expo_over(&mut gpu);
    let held = on_tile(&mut gpu, 1, 340.0, 220.0);
    let to = on_tile(&mut gpu, 3, 340.0, 220.0);
    lift(&mut gpu, held, (to.x() - held.x(), to.y() - held.y()));
    assert!(gpu.present_at(after(MonotonicClock.now(), 3000)), "lifted");
    gpu.fixture().state_mut().effects_device_lost();
    assert!(gpu.fixture().state().overview_shown().is_none(), "ended");
    gpu.fixture().button(BTN_LEFT, false);
    assert_eq!(
        gpu.fixture().state().windows().group(a),
        Some(GroupId(1)),
        "nothing sent"
    );
    assert!(
        gpu.present_at(after(MonotonicClock.now(), 3010)),
        "the desktop"
    );
    let image = gpu.read_output();
    assert!(
        red(&image, Point::new(60.0, 60.0)) > 240,
        "the window where it was"
    );

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}
