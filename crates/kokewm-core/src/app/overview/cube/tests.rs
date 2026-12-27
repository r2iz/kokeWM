// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: Wayfire's cube (m4-plan E12) against the headless fixture: Alt,
//! Ctrl and the left button open it on the output under the pointer, the groups of the row
//! on its faces; the drag turns it, the wheel moves it back; the release turns it to the
//! nearest face and asks the policy to show that face's group (no slide under the cube);
//! Escape turns it back; it opens only through its trial and with groups on a row; a device
//! loss ends it; its frames prove its trial. On the product path (O4's stage 3: the default
//! package's declared cube, `Cube.cs`, through its pointer entry); today's Rust cube stays as
//! the parity tool's reference (`parity::cube_tests`).

mod bent;

use std::time::Duration;

use koke_geom::{OutputPhysical, Point, Rect};
use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId as PolicyGroupId, PolicyOutputId, PolicyWindowId,
};
use koke_time::{Clock as _, MonoTime};

use crate::app::clock::MonotonicClock;
use crate::app::overview::End;
use crate::app::overview::product_tests::{CUBE, background, faces, product, shows_a_mode};
use crate::app::policy::bridge::Effect;
use crate::app::presentation::{FrameId, Redraw};
use crate::app::trial::{TrialPlace, Trials};
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::{OutputElement, SceneSnapshot};
use crate::input::{AxisFrame, AxisSource, InputEvent, OutputId};
use crate::testkit::client::{SeatEvent, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_ESC, KEY_LEFTALT, KEY_LEFTCTRL};
use crate::testkit::recording::RecordingRenderer;
use crate::wm::WindowId;
use crate::wm::groups::GroupId;
use crate::wm::ops::WmOp;

fn policy_window(id: WindowId) -> PolicyWindowId {
    let (index, generation) = id.parts();
    PolicyWindowId { index, generation }
}

fn later(ms: u64) -> MonoTime {
    MonotonicClock
        .now()
        .checked_add(Duration::from_millis(ms))
        .expect("a time")
}

/// The fixture's output with groups 1–4 on the grid's first row (cells (0, 0) to (3, 0)),
/// showing group 1; window `a` of group 1 and `b` of group 2, both at (100, 100); the heavy
/// effects' trials bypassed.
struct Cubed {
    fixture: Fixture,
    client: TestClient,
    output: OutputId,
    a: WindowId,
    b: WindowId,
}

impl Cubed {
    fn new() -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: true,
            build: None,
        }));
        Self::grouped(fixture, true)
    }

    fn grouped(mut fixture: Fixture, groups: bool) -> Self {
        product(&mut fixture);
        Self::with_row(fixture, groups)
    }

    fn with_row(mut fixture: Fixture, groups: bool) -> Self {
        let mut client = fixture.connect().expect("a client");
        fixture.map_toplevel(&mut client).expect("a toplevel");
        fixture.map_toplevel(&mut client).expect("a toplevel");
        let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
        let [a, b] = ids[..] else {
            panic!("two windows");
        };
        for id in [a, b] {
            let size = fixture.state().windows().rect(id).expect("placed").size();
            let rect = Rect::new(Point::new(100.0, 100.0), size).expect("a rect");
            fixture
                .state_mut()
                .apply_effect(Effect::Wm(WmOp::Place(id, rect)));
        }
        let output = fixture.output_id();
        if groups {
            let declared = (1..=4)
                .map(|n| GroupDecl {
                    id: PolicyGroupId(n),
                    name: format!("{n}"),
                    output: None,
                    cell: Some(GridCell {
                        column: n - 1,
                        row: 0,
                    }),
                })
                .collect();
            fixture.state_mut().apply_commands(
                vec![
                    Command::DeclareGroups(declared),
                    Command::SetGroup {
                        id: policy_window(a),
                        group: Some(PolicyGroupId(1)),
                    },
                    Command::SetGroup {
                        id: policy_window(b),
                        group: Some(PolicyGroupId(2)),
                    },
                    Command::ActivateGroup {
                        output: PolicyOutputId(output.0),
                        group: PolicyGroupId(1),
                        transition: None,
                    },
                ],
                2,
            );
        }
        fixture.roundtrip(&mut client).expect("a roundtrip");
        Self {
            fixture,
            client,
            output,
            a,
            b,
        }
    }

    /// Alt, Ctrl and the left button down at (400, 300).
    fn press(&mut self) {
        self.fixture.pointer_at(400.0, 300.0);
        self.fixture.key(KEY_LEFTALT, true);
        self.fixture.key(KEY_LEFTCTRL, true);
        self.fixture.button(BTN_LEFT, true);
    }

    /// The left button, Ctrl and Alt up.
    fn release(&mut self) {
        self.fixture.button(BTN_LEFT, false);
        self.fixture.key(KEY_LEFTCTRL, false);
        self.fixture.key(KEY_LEFTALT, false);
    }

    fn scene(&mut self, target: MonoTime) -> SceneSnapshot {
        self.fixture.state_mut().scene_at(self.output, target)
    }

    fn shown_group(&self) -> Option<GroupId> {
        self.fixture.state().windows().shown_group(self.output)
    }

    fn window_of(&self, id: WindowId) -> smithay::desktop::Window {
        self.fixture
            .state()
            .windows()
            .get(id)
            .expect("a window")
            .window()
            .clone()
    }

    /// The faces of `scene`'s cube, nearest first, each with the windows it shows.
    fn faces(&self, scene: &SceneSnapshot) -> Vec<Vec<WindowId>> {
        faces(self.fixture.state(), scene)
            .into_iter()
            .map(|face| face.windows)
            .collect()
    }

    /// Draws a submitted frame of the output for `target`: whether it asks for another.
    fn asks_for_more(&mut self, target: MonoTime) -> bool {
        let state = self.fixture.state_mut();
        let _ = state.scene_at(self.output, target);
        state.take_redraw();
        let frame = FrameId(target.since_origin().as_nanos() as u64);
        state.output_redrawn(self.output, Redraw::Submitted(frame));
        state.take_redraw().animating.contains(&self.output)
    }
}

#[test]
fn pad_cube_follows_absolute_motion_and_snaps_to_the_requested_page() {
    use crate::app::clock::pinned::Pin;
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_8};

    let mut c = Cubed::new();
    c.fixture.pointer_at(400.0, 300.0);
    let pin = Pin::at(MonotonicClock.now());
    assert!(c.fixture.state_mut().begin_pad_cube());
    assert_eq!(c.fixture.state().overview_shown(), Some((CUBE, c.output)));
    assert!(!c.fixture.state_mut().begin_pad_cube());
    c.fixture.state_mut().update_pad_cube(-0.5, 0.3, 0.5);
    c.fixture.state_mut().update_pad_cube(1.0, 0.0, 0.0);
    pin.set(later(400));
    let front = c.scene(later(0));
    assert_eq!(c.faces(&front), [vec![c.b]]);
    assert_eq!(c.shown_group(), Some(GroupId(1)));

    c.fixture.state_mut().update_pad_cube(0.25, 0.2, 0.4);
    c.fixture.pointer_by(-60.0, 40.0);
    wheel(&mut c.fixture, 1);
    c.fixture.button(BTN_LEFT, true);
    c.fixture.button(BTN_LEFT, false);
    let state = c.fixture.state();
    let pose = state
        .open_declared(c.output)
        .expect("cube")
        .state_at(later(400));
    assert_eq!(pose.drag_x, -FRAC_PI_8);
    assert_eq!(pose.drag_y, -0.2);
    assert_eq!(pose.wheel, 0.4);
    assert_eq!(c.shown_group(), Some(GroupId(1)));

    c.fixture.state_mut().end_pad_cube(Some(1));
    c.fixture.state_mut().end_pad_cube(Some(-1));
    assert_eq!(c.shown_group(), Some(GroupId(2)));
    let open = c.fixture.state().open_declared(c.output).expect("snapping");
    assert_eq!(open.state_at(later(0)).drag_x, pose.drag_x);
    let middle = open.state_at(later(150)).drag_x;
    assert!(-FRAC_PI_2 < middle && middle < pose.drag_x);
    assert_eq!(open.state_at(later(400)).drag_x, -FRAC_PI_2);
    assert!(c.asks_for_more(later(100)));
    let closing = c.scene(later(150));
    assert!(shows_a_mode(&closing));
    assert!(closing.windows.iter().all(|w| w.visual.is_none()));
    assert!(!shows_a_mode(&c.scene(later(900))));
    assert!(!c.fixture.state().overview_owns_pointer());
}

#[test]
fn pad_cube_wraps_in_both_directions_from_the_group_at_begin() {
    let mut c = Cubed::new();
    c.fixture.pointer_at(400.0, 300.0);
    for (target, group) in [(-1, 4), (2, 2), (-5, 1), (0, 1)] {
        assert!(c.fixture.state_mut().begin_pad_cube());
        c.fixture
            .state_mut()
            .update_pad_cube(f64::from(target), 0.0, 0.0);
        c.fixture.state_mut().end_pad_cube(Some(target));
        assert_eq!(c.shown_group(), Some(GroupId(group)));
        assert!(!shows_a_mode(&c.scene(later(900))));
    }
}

#[test]
fn pad_cube_cancel_escape_and_interruption_ignore_late_events() {
    let mut c = Cubed::new();
    c.fixture.pointer_at(400.0, 300.0);
    for escape in [false, true] {
        assert!(c.fixture.state_mut().begin_pad_cube());
        c.fixture.state_mut().update_pad_cube(-1.0, 0.1, -0.2);
        if escape {
            c.fixture.key_combo(&[KEY_ESC]);
        } else {
            c.fixture.state_mut().end_pad_cube(None);
        }
        c.fixture.state_mut().update_pad_cube(1.0, 0.0, 0.0);
        c.fixture.state_mut().end_pad_cube(Some(1));
        assert!(!shows_a_mode(&c.scene(later(900))));
        assert_eq!(c.shown_group(), Some(GroupId(1)));
    }
    assert!(c.fixture.state_mut().begin_pad_cube());
    c.fixture.state_mut().effects_device_lost();
    assert_eq!(c.fixture.state().overview_shown(), None);
    c.press();
    c.fixture.state_mut().update_pad_cube(1.0, 0.0, 0.0);
    c.fixture.state_mut().end_pad_cube(Some(1));
    assert_eq!(c.shown_group(), Some(GroupId(1)));
    c.fixture.pointer_by(-60.0, 0.0);
    c.release();
    assert_eq!(c.shown_group(), Some(GroupId(2)));
}

#[test]
fn pad_cube_requires_a_row_and_an_admitted_mode() {
    let mut c = Cubed::grouped(Fixture::new().expect("a fixture"), true);
    c.fixture.pointer_at(400.0, 300.0);
    assert!(!c.fixture.state_mut().begin_pad_cube(), "no trial");
    assert_eq!(c.fixture.state().overview_shown(), None);

    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    let mut c = Cubed::grouped(fixture, false);
    c.fixture.pointer_at(400.0, 300.0);
    assert!(!c.fixture.state_mut().begin_pad_cube(), "no row");
    assert_eq!(c.fixture.state().overview_shown(), None);
}

#[test]
fn pad_cube_uses_the_rust_cube_only_when_built_ins_stand_in() {
    use crate::app::declared_copy::source::BuiltIns;

    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    let mut c = Cubed::with_row(fixture, true);
    c.fixture.pointer_at(400.0, 300.0);
    assert!(c.fixture.state_mut().begin_pad_cube());
    c.fixture.state_mut().update_pad_cube(1.0, 0.0, 0.0);
    let front = c.scene(later(400));
    assert_eq!(c.faces(&front), [vec![c.b]]);
    c.fixture.state_mut().end_pad_cube(Some(-1));
    assert_eq!(c.shown_group(), Some(GroupId(4)));
    assert!(!shows_a_mode(&c.scene(later(900))));
    c.fixture.state_mut().set_built_ins(BuiltIns::Retired);
    assert!(!c.fixture.state_mut().begin_pad_cube());
}

/// m4-plan E12: Alt, Ctrl and the left button over an output open the cube there: it owns
/// the input (the client gets no press), and once open shows the group shown, moved back,
/// over its background; nothing behind it is drawn. Dragging left turns it, bringing the
/// face of the group right of it (group 2, its window `b`) in from the right, nearer than
/// nothing else but the face shown; the turned frames ask for no more, an opening does.
#[test]
fn alt_ctrl_and_the_left_button_open_the_cube_with_the_groups_on_its_faces() {
    let mut c = Cubed::new();
    c.client.take_seat_events();
    c.press();
    assert_eq!(c.fixture.state().overview_shown(), Some((CUBE, c.output)));
    assert!(c.fixture.state().overview_owns_keyboard());
    assert!(c.asks_for_more(later(100)), "the opening moves");

    let opened = c.scene(later(400));
    assert_eq!(c.faces(&opened), [vec![c.a]]);
    assert_eq!(
        background(&opened),
        Some([26.0 / 255.0, 26.0 / 255.0, 26.0 / 255.0, 1.0])
    );
    let frame = c.fixture.state().output_frame(c.output).expect("a frame");
    let mut recording = RecordingRenderer::new();
    let elements = output_elements(&mut recording, &opened, &frame, &mut OverlayCache::new())
        .expect("the elements");
    assert!(elements.unplaced.is_empty(), "{:?}", elements.unplaced);
    assert!(
        elements
            .elements
            .iter()
            .any(|e| matches!(e, OutputElement::Plane(_))),
        "the window's surface on its face"
    );
    assert!(
        !elements
            .elements
            .iter()
            .any(|e| matches!(e, OutputElement::Surface(_))),
        "no plain surface: nothing behind the cube"
    );
    assert!(matches!(
        elements.elements.last(),
        Some(OutputElement::Solid(_))
    ));
    assert!(!c.asks_for_more(later(400)), "open and still");

    c.fixture.pointer_by(-30.0, 0.0);
    let turned = c.scene(later(450));
    assert_eq!(c.faces(&turned), [vec![c.a], vec![c.b]]);

    c.fixture.roundtrip(&mut c.client).expect("a roundtrip");
    assert!(
        !c.client
            .seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::Button { .. })),
        "{:?}",
        c.client.seat_events()
    );
}

#[test]
fn moving_faces_project_each_windows_own_turn_before_the_face() {
    let mut c = Cubed::new();
    c.fixture.state_mut().fx_mut().set_rotation(c.a, 0.45);
    let tilt = crate::fx::Tilt::default().rotated(2.25, -0.3);
    c.fixture.state_mut().fx_mut().set_tilt(c.a, tilt);
    c.press();
    c.scene(later(400));
    c.fixture.pointer_by(-30.0, 0.0);
    let scene = c.scene(later(450));
    let state = c.fixture.state();
    let faces = faces(state, &scene);
    assert_eq!(faces.len(), 2);
    let frame = state.output_frame(c.output).unwrap();
    let placed = output_elements(
        &mut RecordingRenderer::new(),
        &scene,
        &frame,
        &mut OverlayCache::new(),
    )
    .unwrap();
    let planes: Vec<_> = placed
        .elements
        .iter()
        .filter_map(|e| match e {
            OutputElement::Plane(p) => Some(p.effect().transform),
            _ => None,
        })
        .collect();
    assert_eq!(planes.len(), 2);
    let point = Point::new(112.0, 121.0);
    let turned = state.window_projection(c.a).unwrap().map(point).unwrap();
    let expected = faces[0]
        .map
        .map(Point::new(turned.x(), turned.y()))
        .unwrap();
    let drawn = planes[0].map(Point::new(point.x(), point.y())).unwrap();
    assert!((drawn.x() - expected.x()).hypot(drawn.y() - expected.y()) < 1e-6);
    assert_eq!(planes[1], faces[1].map);
}

/// The black of a flat face ends where the face does, its edge smoothed once: smoothed by the
/// face's clip as well, two faces that meet would let twice as much of the background through.
#[test]
fn the_black_of_a_flat_face_is_cut_once() {
    let mut c = Cubed::new();
    c.press();
    c.scene(later(400));
    c.fixture.pointer_by(-30.0, 0.0);
    let scene = c.scene(later(450));
    let faces = faces(c.fixture.state(), &scene);
    let frame = c.fixture.state().output_frame(c.output).expect("a frame");
    let placed = output_elements(
        &mut RecordingRenderer::new(),
        &scene,
        &frame,
        &mut OverlayCache::new(),
    )
    .expect("the elements");
    let blacks: Vec<_> = (placed.elements.iter())
        .filter_map(|e| match e {
            OutputElement::Shape(shape) => Some(shape.place()),
            _ => None,
        })
        .collect();
    assert_eq!(blacks.len(), 2, "one for each face");
    for (black, face) in blacks.iter().zip(&faces) {
        assert_eq!((black.map, black.clip), (face.map, None));
    }
}

/// m4-plan E12: let go, the cube turns to the face nearest the front (a drag of 60 pixels
/// left is 1.2 radians: group 2's) and comes forward over 350 ms; the policy (FloatingPolicy
/// here) is asked to show that group with the cause CUBE, and allows it: the output shows
/// group 2 at once, under the cube, without a slide. Once closed, the cube is gone and the
/// clients have the input again.
#[test]
fn the_release_turns_to_the_nearest_face_and_shows_its_group() {
    let mut c = Cubed::new();
    c.press();
    let _ = c.scene(later(400));
    c.fixture.pointer_by(-60.0, 0.0);
    c.release();
    assert_eq!(c.shown_group(), Some(GroupId(2)), "the policy allowed it");
    let closing = c.scene(later(150));
    assert!(shows_a_mode(&closing), "it closes");
    assert!(
        closing.windows.iter().all(|w| w.visual.is_none()),
        "no slide under the cube"
    );
    assert!(c.fixture.state().overview_owns_keyboard());
    let closed = c.scene(later(900));
    assert!(!shows_a_mode(&closed));
    assert_eq!(c.fixture.state().overview_shown(), None);
    assert!(!c.fixture.state().overview_owns_keyboard());
    let b = c.window_of(c.b);
    assert!(
        closed
            .windows
            .iter()
            .any(|w| w.window == b && w.visual.is_none()),
        "b as it is"
    );
}

/// m4-plan E12: Escape turns the cube back to the group shown and closes it; nothing is
/// asked, and the output still shows group 1.
#[test]
fn escape_turns_the_cube_back() {
    let mut c = Cubed::new();
    c.press();
    c.fixture.pointer_by(-60.0, 0.0);
    c.fixture.key(KEY_ESC, true);
    c.fixture.key(KEY_ESC, false);
    let closing = c.scene(later(100));
    assert!(shows_a_mode(&closing));
    c.release();
    let closed = c.scene(later(1000));
    assert!(!shows_a_mode(&closed));
    assert_eq!(c.shown_group(), Some(GroupId(1)));
    assert_eq!(c.fixture.state().overview_shown(), None);
}

/// One wheel click per `clicks` (negative: up).
fn wheel(fixture: &mut Fixture, clicks: i32) {
    for _ in 0..clicks.abs() {
        fixture.inject(InputEvent::PointerAxis(AxisFrame {
            source: AxisSource::Wheel,
            relative_direction: [smithay::backend::input::AxisRelativeDirection::Identical; 2],
            value: [0.0, 15.0 * f64::from(clicks.signum())],
            v120: [0, 120 * clicks.signum()],
            stop: [false, false],
            time_us: 5_000,
        }));
    }
}

/// The bounds of the image of the output on the face shown (window `a`'s) in `scene`.
fn front_bounds(
    state: &crate::app::State,
    a: WindowId,
    scene: &SceneSnapshot,
    output: Rect<f64, OutputPhysical>,
) -> Rect<f64, OutputPhysical> {
    let face = faces(state, scene)
        .into_iter()
        .find(|f| f.windows == [a])
        .expect("the face shown");
    face.map.project(output).expect("projects").bounds()
}

/// m4-plan E12: the wheel down moves the open cube back (smaller), up brings it forward;
/// the clients get none of it.
#[test]
fn the_wheel_moves_the_cube_back_and_forward() {
    let mut c = Cubed::new();
    c.client.take_seat_events();
    c.press();
    let frame = c.fixture.state().output_frame(c.output).expect("a frame");
    let size = Rect::from_size(frame.physical_size()).to_f64();
    let scene = c.scene(later(400));
    let open = front_bounds(c.fixture.state(), c.a, &scene, size);
    wheel(&mut c.fixture, 3);
    let scene = c.scene(later(410));
    let back = front_bounds(c.fixture.state(), c.a, &scene, size);
    assert!(back.width() < open.width(), "{back:?} {open:?}");
    wheel(&mut c.fixture, -6);
    let scene = c.scene(later(420));
    let forward = front_bounds(c.fixture.state(), c.a, &scene, size);
    assert!(forward.width() > open.width(), "{forward:?} {open:?}");
    c.fixture.roundtrip(&mut c.client).expect("a roundtrip");
    assert!(
        !c.client
            .seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::Axis { .. })),
        "{:?}",
        c.client.seat_events()
    );
}

/// m4-plan E12 (ADR-027 decision 13): without its trial (a session without a state
/// directory) the cube does not open, and the press is swallowed; without groups on a row
/// it does not open either, and the press is the window's.
#[test]
fn the_cube_opens_only_through_its_trial_and_with_groups() {
    let fixture = Fixture::new().expect("a fixture");
    let mut c = Cubed::grouped(fixture, true);
    c.client.take_seat_events();
    c.fixture.pointer_at(120.0, 120.0);
    c.fixture.key(KEY_LEFTALT, true);
    c.fixture.key(KEY_LEFTCTRL, true);
    c.fixture.button(BTN_LEFT, true);
    assert_eq!(c.fixture.state().overview_shown(), None, "no trial");
    c.release();
    c.fixture.roundtrip(&mut c.client).expect("a roundtrip");
    assert!(
        !c.client
            .seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::Button { .. })),
        "the press and its release are swallowed: {:?}",
        c.client.seat_events()
    );

    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().start_effects(Trials::open(TrialPlace {
        state: None,
        bypass: true,
        build: None,
    }));
    let mut c = Cubed::grouped(fixture, false);
    c.client.take_seat_events();
    c.fixture.pointer_at(120.0, 120.0);
    c.fixture.key(KEY_LEFTALT, true);
    c.fixture.key(KEY_LEFTCTRL, true);
    c.fixture.button(BTN_LEFT, true);
    assert_eq!(c.fixture.state().overview_shown(), None, "no groups");
    c.fixture.roundtrip(&mut c.client).expect("a roundtrip");
    assert!(
        c.client
            .seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::Button { .. })),
        "the window has the press: {:?}",
        c.client.seat_events()
    );
}

/// m4-plan E12's L2 (ADR-027 decision 9): a device loss ends the cube at once; the next
/// frame draws the desktop.
#[test]
fn a_device_loss_ends_the_cube() {
    let mut c = Cubed::new();
    c.press();
    assert!(shows_a_mode(&c.scene(later(400))));
    c.fixture.state_mut().effects_device_lost();
    assert_eq!(c.fixture.state().overview_shown(), None);
    assert!(!shows_a_mode(&c.scene(later(450))));
}

/// m4-plan E12 (ADR-027 decision 13; J-1210): with the session's trial markers the cube
/// writes its marker as it opens; the submission of a frame that drew it uses it, and proves
/// it once it settles, even after the cube ended.
#[test]
fn the_cubes_frames_prove_its_trial() {
    use koke_render::{FrameTimes, PassTimes};
    use koke_resource::retire::GpuPoint;

    use crate::app::effects::Effect as Heavy;
    use crate::app::frame_times::SettledWork;
    use crate::app::trial::{BuildId, PROVEN_AFTER, TrialState};

    let dir = tempfile::tempdir().expect("a directory");
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().start_effects(Trials::open(TrialPlace {
        state: Some(dir.path()),
        bypass: false,
        build: BuildId::of("a1b2c3d4e5f6-000000000000-111111111111", || {
            Err(std::io::ErrorKind::NotFound.into())
        }),
    }));
    let mut c = Cubed::grouped(fixture, true);
    c.press();
    let state_of = |c: &Cubed| {
        c.fixture
            .state()
            .effects()
            .status()
            .iter()
            .find(|s| s.effect == Heavy::Cube)
            .map(|s| s.trial)
            .expect("the cube's status")
    };
    assert_eq!(state_of(&c), TrialState::Trying);
    assert!(shows_a_mode(&c.scene(later(400))));
    c.fixture
        .state_mut()
        .effects_submitted(c.output, GpuPoint::new(1), &[]);
    c.fixture.state_mut().end_overview(End::VtLeft);
    assert!(!shows_a_mode(&c.scene(later(450))));
    let frame = SettledWork {
        point: GpuPoint::new(1),
        t_render: later(400),
        times: FrameTimes::Measured(PassTimes::default()),
    };
    c.fixture
        .state_mut()
        .effects_frames_settled(c.output, &[frame]);
    let proven_at = later(400)
        .checked_add(PROVEN_AFTER)
        .and_then(|t| t.checked_add(Duration::from_secs(1)))
        .expect("a time");
    c.fixture
        .state_mut()
        .effects_completed(GpuPoint::new(1), proven_at);
    assert_eq!(state_of(&c), TrialState::Proven);
}

/// CP-M4-R1 S2-2: the budget that sends the cube back while it shows ends it at once
/// (`End::EffectWithdrawn`): nothing is asked of the policy, the clients have their input
/// back, and the next scene draws no cube.
#[test]
fn the_cube_sent_back_while_it_shows_ends_at_once() {
    use koke_render::{FrameTimes, PassTimes};
    use koke_resource::retire::GpuPoint;

    use crate::app::effects::{Effect as Heavy, PassKind};
    use crate::app::frame_times::SettledWork;

    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    let mut c = Cubed::grouped(fixture, true);
    c.press();
    assert!(shows_a_mode(&c.scene(later(400))));
    let shown = c.shown_group();

    let state = c.fixture.state_mut();
    for n in 1000..1024 {
        state.effect_pass_used(c.output, PassKind::Layer, Heavy::Cube);
        state.effects_submitted(c.output, GpuPoint::new(n), &[]);
        state.effects_frames_settled(
            c.output,
            &[SettledWork {
                point: GpuPoint::new(n),
                t_render: later((n - 1000) * 16),
                times: FrameTimes::Measured(PassTimes {
                    layer: Some(Duration::from_millis(5)),
                    ..PassTimes::default()
                }),
            }],
        );
    }

    assert!(c.fixture.state().effects().is_withdrawn(Heavy::Cube));
    assert_eq!(
        c.fixture.state().overview_shown(),
        None,
        "the cube ends at once"
    );
    assert!(!c.fixture.state().overview_owns_keyboard());
    assert!(!shows_a_mode(&c.scene(later(2000))));
    assert_eq!(c.shown_group(), shown, "nothing was asked");
}
