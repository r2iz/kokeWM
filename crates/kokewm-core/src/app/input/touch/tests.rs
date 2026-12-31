// SPDX-License-Identifier: GPL-3.0-or-later
//! Touch screens against the headless fixture (ADR-050): fingers come down on screens that
//! are not there, and the clients tell what they got.

mod ends;
mod gestures;
mod interleaved;
mod manages;
mod meant;
mod mouse;
mod native;
mod palm;
mod pinned;
mod places;
mod screens;

use std::time::Duration;

use koke_geom::{OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_policy::contract::{Command, GridCell, GroupDecl, GroupId, PolicyOutputId};
use koke_time::Clock as _;
use smithay::reexports::wayland_server::protocol::wl_seat::Capability;

use crate::app::clock::MonotonicClock;
use crate::app::policy::bridge::policy_window;
use crate::app::shell::heads::served::outputs_snapshot;
use crate::input::touch::{FingerAction, FingerChange, TouchFrame};
use crate::input::{DeviceId, DeviceInfo, InputEvent};
use crate::testkit::client::{ClientSurface, ClientToplevel, SeatEvent, TestClient, TouchSaid};
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The touch screen most tests have.
const PANEL: DeviceId = DeviceId(5);
/// The fixture's one output.
const SCREEN: (f64, f64) = (1280.0, 800.0);

fn touch_screen(id: DeviceId, name: &str) -> DeviceInfo {
    DeviceInfo {
        touch: true,
        ..DeviceInfo::new(id, name)
    }
}

fn plug(f: &mut Fixture, screen: DeviceInfo) {
    f.inject(InputEvent::DeviceAdded(screen));
}

fn unplug(f: &mut Fixture, id: DeviceId) {
    f.inject(InputEvent::DeviceRemoved(id));
}

/// The monitors connected are those of the outputs, as the loop of a backend tells.
fn connect_monitors(f: &mut Fixture) {
    let now = outputs_snapshot(&f.state().outputs);
    f.state_mut().heads_are(now, None);
}

/// A hand at a touch screen that spans the fixture's one output.
struct Hand {
    screen: DeviceId,
    time_us: u64,
}

fn at(x: f64, y: f64) -> [f64; 2] {
    [x / SCREEN.0, y / SCREEN.1]
}

impl Hand {
    fn new(screen: DeviceId) -> Self {
        Self {
            screen,
            time_us: 1_000_000,
        }
    }

    /// What the fingers do in one frame.
    fn does(&mut self, f: &mut Fixture, changes: &[(i32, FingerAction)]) {
        self.time_us += 1_000;
        let change = |&(slot, action)| FingerChange { slot, action };
        f.inject(InputEvent::Touch(TouchFrame {
            screen: self.screen,
            changes: changes.iter().map(change).collect(),
            time_us: self.time_us,
        }));
    }

    /// The finger in `slot` comes down at (`x`, `y`) of the output.
    fn down(&mut self, f: &mut Fixture, slot: i32, x: f64, y: f64) {
        self.does(f, &[(slot, FingerAction::Down(at(x, y)))]);
    }

    fn moves(&mut self, f: &mut Fixture, slot: i32, x: f64, y: f64) {
        self.does(f, &[(slot, FingerAction::Motion(at(x, y)))]);
    }

    fn up(&mut self, f: &mut Fixture, slot: i32) {
        self.does(f, &[(slot, FingerAction::Up)]);
    }
}

/// A client that takes the fingers, with one window (64x48) at the origin.
fn aware(f: &mut Fixture) -> (TestClient, ClientToplevel) {
    let mut client = f.connect().expect("a client");
    f.roundtrip(&mut client).expect("a roundtrip");
    client.take_touch().expect("the fingers");
    let window = f.map_toplevel(&mut client).expect("a window");
    told(f, &mut client);
    (client, window)
}

/// A fixture with a touch screen, and a client that takes the fingers with one window (64x48)
/// at the origin; what it was told so far is taken.
fn with_panel() -> (Fixture, TestClient, ClientToplevel) {
    let mut f = Fixture::new().expect("a fixture");
    connect_monitors(&mut f);
    plug(&mut f, touch_screen(PANEL, "a panel"));
    let (client, window) = aware(&mut f);
    (f, client, window)
}

/// Takes what the client was told since: of the fingers, and of the pointer.
fn told(f: &mut Fixture, client: &mut TestClient) -> (Vec<TouchSaid>, Vec<SeatEvent>) {
    f.roundtrip(client).expect("a roundtrip");
    let pointer = client.take_seat_events().into_iter().filter(|event| {
        !matches!(
            event,
            SeatEvent::KeyboardEnter { .. }
                | SeatEvent::KeyboardLeave { .. }
                | SeatEvent::Key { .. }
                | SeatEvent::Modifiers { .. }
        )
    });
    let pointer = pointer.collect();
    (client.take_touch_events(), pointer)
}

fn fingers(f: &mut Fixture, client: &mut TestClient) -> Vec<TouchSaid> {
    told(f, client).0
}

fn on(window: ClientToplevel) -> Option<ClientSurface> {
    Some(ClientSurface::Toplevel(window))
}

/// Moves window `id` to (`x`, `y`) at once, without its client's answer.
fn place_window(f: &mut Fixture, id: WindowId, x: f64, y: f64) {
    let size = f.state().windows.rect(id).expect("a window").size();
    let rect = Rect::new(Point::new(x, y), size).expect("a rectangle");
    f.state_mut().reassign(vec![WmOp::Place(id, rect)]);
}

/// The windows, in the order they were made if none has gone (its place is used again).
fn window_ids(f: &Fixture) -> Vec<WindowId> {
    let mut ids: Vec<_> = f.state().windows().iter().map(|(id, _)| id).collect();
    ids.sort();
    ids
}

/// An output of `size` at the origin, at `scale`/120 and turned.
fn frame((w, h): (i32, i32), scale: u32, turn: Transform) -> OutputFrame {
    let size = Size::new(w, h).expect("a mode");
    let scale = Scale120::from_wire(scale).expect("a scale");
    OutputFrame::new(Point::new(0, 0), size, scale, turn).expect("a frame")
}

/// Whether the seat says it has fingers.
fn offers_touch(f: &mut Fixture, client: &mut TestClient) -> bool {
    f.roundtrip(client).expect("a roundtrip");
    let capabilities = client.seat_capabilities().expect("a seat");
    capabilities & u32::from(Capability::Touch) != 0
}

/// Nothing is left of any finger.
fn assert_at_rest(f: &Fixture) {
    let state = f.state();
    assert!(!state.input.touches.touches());
    assert!(!state.input.touches.hold_pointer());
    assert!(state.input.gesture.is_none());
    assert!(state.input.buttons().is_empty());
    assert!(state.input.button_sources.is_empty());
    assert!(!state.seat.pointer.is_grabbed());
    let touch = state.seat.seat.get_touch();
    assert!(touch.is_none_or(|touch| !touch.is_grabbed()));
}

/// A lock's client that takes the fingers has locked the session, and its surface shows.
fn lock(f: &mut Fixture) -> TestClient {
    let mut locker = f.connect().expect("a lock client");
    f.roundtrip(&mut locker).expect("a roundtrip");
    locker.take_touch().expect("the fingers");
    locker.lock_session().expect("a lock");
    f.roundtrip(&mut locker).expect("a roundtrip");
    let surface = locker.lock_surface("fixture-1").expect("a lock surface");
    f.roundtrip(&mut locker).expect("a roundtrip");
    locker.ack_lock_surface_and_attach(surface).expect("drawn");
    f.roundtrip(&mut locker).expect("a roundtrip");
    assert!(f.state().session_locked());
    locker
}

fn unlock(f: &mut Fixture, locker: &mut TestClient) {
    let output = f.output_id();
    assert!(f.state_mut().scene_lock(output).is_some());
    f.state_mut().lock_frame_shown(output);
    f.roundtrip(locker).expect("a roundtrip");
    locker.unlock_session().expect("unlocked");
    f.roundtrip(locker).expect("a roundtrip");
    assert!(!f.state().session_locked());
}

/// A frame long after now: whatever opens is open.
fn settles(f: &mut Fixture) {
    let later = MonotonicClock.now().checked_add(Duration::from_secs(1));
    let output = f.output_id();
    f.state_mut().scene_at(output, later.expect("a time"));
}

/// Two workspaces side by side, the first with every window.
fn workspaces(f: &mut Fixture) {
    f.bypass_trial_markers();
    let grid = (0..2).map(|column| GroupDecl {
        id: GroupId(column + 1),
        name: format!("{column}"),
        output: None,
        cell: Some(GridCell { column, row: 0 }),
    });
    let output = PolicyOutputId(f.output_id().0);
    let mut commands = vec![Command::DeclareGroups(grid.collect())];
    commands.extend(window_ids(f).into_iter().map(|id| Command::SetGroup {
        id: policy_window(id),
        group: Some(GroupId(1)),
    }));
    commands.push(Command::ActivateGroup {
        output,
        group: GroupId(1),
        transition: None,
    });
    f.state_mut().apply_commands(commands, 2);
}
