// SPDX-License-Identifier: GPL-3.0-or-later
//! The drawing tablets a [`TestClient`] is told of and what their tools do on its surfaces
//! (zwp_tablet_v2), once it takes them ([`TestClient::take_tablets`]): a client that does
//! not gets the pointer in their stead.

use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, event_created_child};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_manager_v2::ZwpTabletManagerV2;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_pad_v2::ZwpTabletPadV2;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_seat_v2::{self, ZwpTabletSeatV2};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_tool_v2::{
    self, ButtonState, ZwpTabletToolV2,
};
pub use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_tool_v2::{
    Capability as ToolCapability, Type as ToolType,
};
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_v2::{self, ZwpTabletV2};

use super::{ClientError, ClientSurface, Events, ShmContents, TestClient};

/// A tool the client was told of: its number, in that order.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientTool(pub usize);

/// A tablet the client was told of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToldTablet {
    /// Its name.
    pub name: String,
    /// Its vendor and product.
    pub id: Option<(u32, u32)>,
    /// Its device.
    pub path: Option<String>,
    /// It was said to be gone.
    pub removed: bool,
}

/// A tool the client was told of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToldTool {
    /// Its type.
    pub kind: Option<ToolType>,
    /// Its serial (0: it has none).
    pub serial: Option<u64>,
    /// The axes it said it has.
    pub capabilities: Vec<ToolCapability>,
    /// It was said to be gone.
    pub removed: bool,
}

/// What a tool did on the client's surfaces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToolSaid {
    /// It came over a surface (`None`: one the client no longer has), of the tablet of this
    /// number.
    ProximityIn(Option<ClientSurface>, usize),
    /// It left the surface.
    ProximityOut,
    /// The tip touches.
    Down,
    /// The tip no longer touches.
    Up,
    /// It is there on the surface.
    Motion(f64, f64),
    /// 0 to 65535.
    Pressure(u32),
    /// 0 to 65535.
    Distance(u32),
    /// In degrees.
    Tilt(f64, f64),
    /// In degrees.
    Rotation(f64),
    /// -65535 to 65535.
    Slider(i32),
    /// Degrees and clicks.
    Wheel(f64, i32),
    /// A button (an evdev code) was pressed or released.
    Button(u32, bool),
    /// What it said up to now is one event.
    Frame,
}

/// What a client holds of the tablets.
#[derive(Default)]
pub(super) struct ClientTablets {
    pub(super) manager: Option<ZwpTabletManagerV2>,
    seat: Option<ZwpTabletSeatV2>,
    tablets: Vec<(ZwpTabletV2, ToldTablet)>,
    tools: Vec<HeldTool>,
    pads: usize,
    said: Vec<(ClientTool, ToolSaid)>,
}

struct HeldTool {
    proxy: ZwpTabletToolV2,
    told: ToldTool,
    /// The serial of its latest proximity, which its cursor is set with.
    proximity_serial: Option<u32>,
}

impl TestClient {
    /// Takes the tablets of the client's seat: their tools go to it from now on.
    pub fn take_tablets(&mut self) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let missing = |what| ClientError::MissingGlobal(what);
        let seat = self.events.seat.clone().ok_or(missing("wl_seat"))?;
        let tablets = &mut self.events.tablets;
        let manager = (tablets.manager.as_ref()).ok_or(missing("zwp_tablet_manager_v2"))?;
        tablets.seat = Some(manager.get_tablet_seat(&seat, &qh, ()));
        Ok(())
    }

    /// Lets go of every tool: they are other clients' from then on.
    pub fn drop_tools(&mut self) {
        for tool in &self.events.tablets.tools {
            tool.proxy.destroy();
        }
    }

    /// The tablets the client was told of, those gone included.
    pub fn tablets(&self) -> Vec<ToldTablet> {
        let tablets = self.events.tablets.tablets.iter();
        tablets.map(|(_, told)| told.clone()).collect()
    }

    /// The tools the client was told of, those gone included.
    pub fn tools(&self) -> Vec<ToldTool> {
        let tools = self.events.tablets.tools.iter();
        tools.map(|tool| tool.told.clone()).collect()
    }

    /// How many pads the client was told of.
    pub fn pads(&self) -> usize {
        self.events.tablets.pads
    }

    /// Takes what the tools did so far, in order.
    pub fn take_tool_events(&mut self) -> Vec<(ClientTool, ToolSaid)> {
        std::mem::take(&mut self.events.tablets.said)
    }

    /// Shows `shape` as the cursor of `tool` (cursor-shape-v1's device of the tool).
    pub fn set_tool_cursor_shape(
        &mut self,
        tool: ClientTool,
        shape: Shape,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let (proxy, serial) = self.events.tablets.entered(tool)?;
        let device = self.events.cursor.shape_device_of(&proxy, &qh)?;
        device.set_shape(serial, shape);
        device.destroy();
        Ok(())
    }

    /// Shows a white `size` surface of the client as the cursor of `tool`.
    pub fn set_tool_cursor_surface(
        &mut self,
        tool: ClientTool,
        size: (i32, i32),
        hotspot: (i32, i32),
    ) -> Result<(), ClientError> {
        let (proxy, serial) = self.events.tablets.entered(tool)?;
        let contents = ShmContents::White {
            width: size.0,
            height: size.1,
        };
        let surface = self.make_cursor_surface(contents)?;
        proxy.set_cursor(serial, Some(surface.wl_surface()), hotspot.0, hotspot.1);
        self.keep_cursor_surface(surface);
        Ok(())
    }

    /// Asks for the client's cursor surface again as the cursor of `tool`, with `hotspot`.
    pub fn set_tool_cursor_hotspot(
        &mut self,
        tool: ClientTool,
        hotspot: (i32, i32),
    ) -> Result<(), ClientError> {
        let (proxy, serial) = self.events.tablets.entered(tool)?;
        let surface = self.events.cursor.wl_surface();
        let surface = surface.ok_or(ClientError::UnknownBuffer)?;
        proxy.set_cursor(serial, Some(surface), hotspot.0, hotspot.1);
        Ok(())
    }

    /// Hides the cursor of `tool`.
    pub fn hide_tool_cursor(&mut self, tool: ClientTool) -> Result<(), ClientError> {
        let (proxy, serial) = self.events.tablets.entered(tool)?;
        proxy.set_cursor(serial, None, 0, 0);
        Ok(())
    }
}

impl ClientTablets {
    fn entered(&self, tool: ClientTool) -> Result<(ZwpTabletToolV2, u32), ClientError> {
        let tool = self.tools.get(tool.0);
        tool.and_then(|tool| Some((tool.proxy.clone(), tool.proximity_serial?)))
            .ok_or(ClientError::MissingGlobal("a tool over a surface"))
    }
}

impl Dispatch<ZwpTabletSeatV2, ()> for Events {
    fn event(
        events: &mut Self,
        _: &ZwpTabletSeatV2,
        event: zwp_tablet_seat_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let tablets = &mut events.tablets;
        match event {
            zwp_tablet_seat_v2::Event::TabletAdded { id } => {
                tablets.tablets.push((id, ToldTablet::default()));
            }
            zwp_tablet_seat_v2::Event::ToolAdded { id } => tablets.tools.push(HeldTool {
                proxy: id,
                told: ToldTool::default(),
                proximity_serial: None,
            }),
            zwp_tablet_seat_v2::Event::PadAdded { .. } => tablets.pads += 1,
            _ => {}
        }
    }

    event_created_child!(Events, ZwpTabletSeatV2, [
        zwp_tablet_seat_v2::EVT_TABLET_ADDED_OPCODE => (ZwpTabletV2, ()),
        zwp_tablet_seat_v2::EVT_TOOL_ADDED_OPCODE => (ZwpTabletToolV2, ()),
        zwp_tablet_seat_v2::EVT_PAD_ADDED_OPCODE => (ZwpTabletPadV2, ()),
    ]);
}

impl Dispatch<ZwpTabletV2, ()> for Events {
    fn event(
        events: &mut Self,
        tablet: &ZwpTabletV2,
        event: zwp_tablet_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut tablets = events.tablets.tablets.iter_mut();
        let Some((_, told)) = tablets.find(|(proxy, _)| proxy == tablet) else {
            return;
        };
        match event {
            zwp_tablet_v2::Event::Name { name } => told.name = name,
            zwp_tablet_v2::Event::Id { vid, pid } => told.id = Some((vid, pid)),
            zwp_tablet_v2::Event::Path { path } => told.path = Some(path),
            zwp_tablet_v2::Event::Removed => told.removed = true,
            _ => {}
        }
    }
}

impl Dispatch<ZwpTabletToolV2, ()> for Events {
    fn event(
        events: &mut Self,
        proxy: &ZwpTabletToolV2,
        event: zwp_tablet_tool_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_tablet_tool_v2::Event;

        let Some(i) = (events.tablets.tools.iter()).position(|tool| tool.proxy == *proxy) else {
            return;
        };
        let double = |hi: u32, lo: u32| (u64::from(hi) << 32) | u64::from(lo);
        let said = match event {
            Event::ProximityIn {
                serial,
                tablet,
                surface,
            } => {
                let on = events.surface_of(&surface);
                let tablets = &mut events.tablets;
                tablets.tools[i].proximity_serial = Some(serial);
                let mut known = tablets.tablets.iter();
                let tablet = known.position(|(proxy, _)| *proxy == tablet);
                ToolSaid::ProximityIn(on, tablet.unwrap_or(usize::MAX))
            }
            Event::ProximityOut => ToolSaid::ProximityOut,
            Event::Down { serial } => {
                events.seat_devices.pressed_by_tool(serial);
                ToolSaid::Down
            }
            Event::Up => ToolSaid::Up,
            Event::Motion { x, y } => ToolSaid::Motion(x, y),
            Event::Pressure { pressure } => ToolSaid::Pressure(pressure),
            Event::Distance { distance } => ToolSaid::Distance(distance),
            Event::Tilt { tilt_x, tilt_y } => ToolSaid::Tilt(tilt_x, tilt_y),
            Event::Rotation { degrees } => ToolSaid::Rotation(degrees),
            Event::Slider { position } => ToolSaid::Slider(position),
            Event::Wheel { degrees, clicks } => ToolSaid::Wheel(degrees, clicks),
            Event::Button {
                serial,
                button,
                state,
            } => {
                let pressed = state == WEnum::Value(ButtonState::Pressed);
                if pressed {
                    events.seat_devices.pressed_by_tool(serial);
                }
                ToolSaid::Button(button, pressed)
            }
            Event::Frame { .. } => ToolSaid::Frame,
            event => {
                let told = &mut events.tablets.tools[i].told;
                match event {
                    Event::Type { tool_type } => told.kind = tool_type.into_result().ok(),
                    Event::HardwareSerial {
                        hardware_serial_hi,
                        hardware_serial_lo,
                    } => told.serial = Some(double(hardware_serial_hi, hardware_serial_lo)),
                    Event::Capability { capability } => {
                        told.capabilities.extend(capability.into_result());
                    }
                    Event::Removed => told.removed = true,
                    _ => {}
                }
                return;
            }
        };
        events.tablets.said.push((ClientTool(i), said));
    }
}

wayland_client::delegate_noop!(Events: ignore ZwpTabletManagerV2);
wayland_client::delegate_noop!(Events: ignore ZwpTabletPadV2);
