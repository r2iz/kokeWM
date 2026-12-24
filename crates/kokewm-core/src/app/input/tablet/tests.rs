// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing tablets against the headless fixture (ADR-043): a hand puts tools on tablets that
//! are not there, and the clients tell what they got.

mod emulation;
mod grabs;
mod native;
mod odd;
mod places;

use koke_geom::{Point, Rect, Transform};
use smithay::backend::input::{TabletToolCapabilities, TabletToolDescriptor, TabletToolType};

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

/// Plugs tablet `id` in, `name`d, with `info`.
fn plug(f: &mut Fixture, id: DeviceId, name: &str, info: TabletInfo) {
    f.inject(InputEvent::DeviceAdded(DeviceInfo {
        id,
        name: name.into(),
        keyboard: false,
        pointer: false,
        touchpad: false,
        tablet: Some(info),
    }));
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
    plug(&mut f, TABLET, "a tablet", TabletInfo::default());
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
    plug(&mut f, TABLET, "a tablet", TabletInfo::default());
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
