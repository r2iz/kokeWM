// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing tablets against the headless fixture (ADR-043): a hand puts tools on tablets that
//! are not there, and the clients tell what they got.

mod emulation;
mod grabs;
mod interleaved;
mod native;
mod odd;
mod pinned;
mod places;

use koke_geom::{GlobalLogical, Point, Rect, Transform};
use smithay::backend::input::{TabletToolCapabilities, TabletToolDescriptor, TabletToolType};

use crate::app::agent::{Decision, Scope};
use crate::app::policy::bridge::Effect;
use crate::input::tablet::{TabletInfo, ToolAction, ToolAxes, ToolEvent};
use crate::input::{DeviceId, DeviceInfo, InputEvent};
use crate::testkit::client::{ClientTool, ClientToplevel, SeatEvent, TestClient, ToolSaid};
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The tablet most tests have.
const TABLET: DeviceId = DeviceId(7);
/// The fixture's one output.
const SCREEN: (f64, f64) = (1280.0, 800.0);

/// Tablet `id`, `name`d.
fn tablet(id: DeviceId, name: &str) -> DeviceInfo {
    DeviceInfo {
        tablet: Some(TabletInfo::default()),
        ..DeviceInfo::new(id, name)
    }
}

/// Tablet `id`, which may have a picture under it.
fn pen_display(id: DeviceId, display: bool) -> DeviceInfo {
    DeviceInfo {
        tablet: Some(TabletInfo {
            display,
            syspath: None,
        }),
        ..DeviceInfo::new(id, "a pen display")
    }
}

fn plug(f: &mut Fixture, tablet: DeviceInfo) {
    f.inject(InputEvent::DeviceAdded(tablet));
}

fn unplug(f: &mut Fixture, id: DeviceId) {
    f.inject(InputEvent::DeviceRemoved(id));
}

/// A tool of `kind` with serial `serial`, which has every axis.
fn tool(kind: TabletToolType, serial: u64) -> TabletToolDescriptor {
    TabletToolDescriptor {
        tool_type: kind,
        hardware_serial: serial,
        hardware_id_wacom: 0x802,
        capabilities: TabletToolCapabilities::all(),
    }
}

/// A hand with a tool at a tablet that spans the fixture's one output.
struct Hand {
    tablet: DeviceId,
    tool: TabletToolDescriptor,
    /// Where the tool is on the tablet.
    at: [f64; 2],
    delta: [f64; 2],
    axes: ToolAxes,
    wheel: (f64, i32),
    time_us: u64,
}

impl Hand {
    fn new(tablet: DeviceId, tool: TabletToolDescriptor) -> Self {
        Self {
            tablet,
            tool,
            at: [0.5, 0.5],
            delta: [0.0, 0.0],
            axes: ToolAxes {
                pressure: Some(0.0),
                distance: Some(0.5),
                tilt: Some([0.0, 0.0]),
                rotation: Some(0.0),
                slider: Some(0.0),
            },
            wheel: (0.0, 0),
            time_us: 1_000_000,
        }
    }

    /// A pen at [`TABLET`].
    fn pen() -> Self {
        Self::new(TABLET, tool(TabletToolType::Pen, 0xabcd_0000_1234))
    }

    fn does(&mut self, f: &mut Fixture, action: ToolAction) {
        self.time_us += 1_000;
        f.inject(InputEvent::Tablet(Box::new(ToolEvent {
            tablet: self.tablet,
            tool: self.tool.clone(),
            action,
            at: self.at,
            delta: std::mem::take(&mut self.delta),
            axes: self.axes,
            wheel: std::mem::take(&mut self.wheel),
            time_us: self.time_us,
        })));
    }

    /// Points at (`x`, `y`) of the output, without an event.
    fn aims(&mut self, x: f64, y: f64) -> &mut Self {
        self.at = [x / SCREEN.0, y / SCREEN.1];
        self
    }

    /// Comes near the tablet at (`x`, `y`) of the output.
    fn comes(&mut self, f: &mut Fixture, x: f64, y: f64) {
        self.aims(x, y).does(f, ToolAction::ProximityIn);
    }

    fn goes(&mut self, f: &mut Fixture) {
        self.does(f, ToolAction::ProximityOut);
    }

    fn moves(&mut self, f: &mut Fixture, x: f64, y: f64) {
        self.aims(x, y).does(f, ToolAction::Axis);
    }

    fn tip(&mut self, f: &mut Fixture, down: bool) {
        self.axes.pressure = self.axes.pressure.map(|_| if down { 0.5 } else { 0.0 });
        self.does(f, ToolAction::Tip(down));
    }

    fn button(&mut self, f: &mut Fixture, button: u32, down: bool) {
        self.does(f, ToolAction::Button(button, down));
    }
}

/// A fixture with a tablet, and a client that takes tablets with one window (64x48) at the
/// origin; what they were told so far is taken.
fn with_tablet() -> (Fixture, TestClient, ClientToplevel) {
    let mut f = Fixture::new().expect("a fixture");
    plug(&mut f, tablet(TABLET, "a tablet"));
    let mut client = f.connect().expect("a client");
    client.take_tablets().expect("the tablets");
    let window = f.map_toplevel(&mut client).expect("a window");
    f.roundtrip(&mut client).expect("a roundtrip");
    told(&mut f, &mut client);
    (f, client, window)
}

/// Like [`with_tablet`], with a client that takes no tablet.
fn without_support() -> (Fixture, TestClient, ClientToplevel) {
    let mut f = Fixture::new().expect("a fixture");
    plug(&mut f, tablet(TABLET, "a tablet"));
    let mut client = f.connect().expect("a client");
    let window = f.map_toplevel(&mut client).expect("a window");
    f.roundtrip(&mut client).expect("a roundtrip");
    told(&mut f, &mut client);
    (f, client, window)
}

/// Takes what the client was told since: what its tools did (of a client's only tool), and
/// the pointer's events.
fn told(f: &mut Fixture, client: &mut TestClient) -> (Vec<ToolSaid>, Vec<SeatEvent>) {
    f.roundtrip(client).expect("a roundtrip");
    let said = client.take_tool_events();
    let pointer = client.take_seat_events();
    let pointer = pointer.into_iter().filter(|event| {
        !matches!(
            event,
            SeatEvent::KeyboardEnter { .. }
                | SeatEvent::KeyboardLeave { .. }
                | SeatEvent::Key { .. }
                | SeatEvent::Modifiers { .. }
        )
    });
    (
        said.into_iter().map(|(_, said)| said).collect(),
        pointer.collect(),
    )
}

/// Moves window `id` to (`x`, `y`) at once, without its client's answer.
fn place_window(f: &mut Fixture, id: WindowId, x: f64, y: f64) {
    let size = f.state().windows.rect(id).expect("a window").size();
    let rect = Rect::new(Point::new(x, y), size).expect("a rectangle");
    f.state_mut().reassign(vec![WmOp::Place(id, rect)]);
}

fn focus(f: &mut Fixture, id: WindowId) {
    f.state_mut()
        .apply_effect(Effect::Wm(WmOp::Focus(Some(id))));
}

/// Nothing is held and no tool touches anything.
fn assert_at_rest(f: &Fixture) {
    let state = f.state();
    assert!(state.input.buttons().is_empty());
    assert!(!state.input.tablets.touches());
    assert!(!state.seat.pointer.is_grabbed());
}

/// A lock's client that takes tablets has locked the session, and its surface shows.
fn lock(f: &mut Fixture) -> TestClient {
    let mut locker = f.connect().expect("a lock client");
    locker.take_tablets().expect("the tablets");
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

fn show_controls(f: &mut Fixture) {
    let id = f.output_id();
    let state = f.state_mut();
    assert!(!state.agent_panels(id).is_empty());
    let frame = crate::output::FrameId(state.agent_revision());
    state.agent_submitted(id, frame);
    state.agent_shown(id, frame);
}

/// An agent has `scope` of the desktop: its connection.
fn delegate(f: &mut Fixture, scope: Scope) -> u64 {
    let peer = f.state_mut().agent_connect(200).expect("an agent");
    f.state_mut().agent_propose(peer, scope).expect("asked");
    show_controls(f);
    let revision = f.state().agent_revision();
    f.state_mut().agent_decide(revision, Decision::Allow);
    show_controls(f);
    peer
}

/// The first point of a grid over the output that `is` holds for.
fn find(is: impl Fn(Point<f64, GlobalLogical>) -> bool) -> Point<f64, GlobalLogical> {
    let points = (0..200).flat_map(|y| (0..320).map(move |x| (x, y)));
    points
        .map(|(x, y)| Point::new(f64::from(x) * 4.0 + 1.0, f64::from(y) * 4.0 + 1.0))
        .find(|&at| is(at))
        .expect("such a point")
}

/// The button of an agent's panel that takes back what it has.
fn take_back(f: &Fixture) -> Point<f64, GlobalLogical> {
    find(|at| (f.state().agent_button_at(at)).is_some_and(|(_, d)| matches!(d, Decision::Take(_))))
}

/// The windows, in the order they were made if none has gone (its place is used again).
fn window_ids(f: &Fixture) -> Vec<WindowId> {
    let mut ids: Vec<_> = f.state().windows().iter().map(|(id, _)| id).collect();
    ids.sort();
    ids
}

/// An output's frame of `w`x`h` pixels at scale `scale`/120, turned by `turn`, at `x`.
fn frame(x: i32, (w, h): (i32, i32), scale: u32, turn: Transform) -> koke_geom::OutputFrame {
    let size = koke_geom::Size::new(w, h).expect("a mode");
    let scale = koke_geom::Scale120::from_wire(scale).expect("a scale");
    koke_geom::OutputFrame::new(Point::new(x, 0), size, scale, turn).expect("a frame")
}

const FIRST: ClientTool = ClientTool(0);
