// SPDX-License-Identifier: GPL-3.0-or-later
//! One tool of a drawing tablet: where it is, what it touches, and what the client that has
//! it gets (zwp_tablet_tool_v2).
//!
//! The client's proximity is not the tool's own: it begins when the tool comes over a surface
//! of a client that takes tools, with every axis the tool has, and ends when the tool leaves
//! that surface or kokeWM takes the tool for the pointer.

use std::collections::BTreeSet;

use koke_geom::{GlobalLogical, Point};
use smithay::backend::input::{ButtonState, InputTime};
use smithay::input::pointer::CursorImageStatus;
use smithay::input::tablet::tool::{
    AxisFrame, ButtonEvent, DownEvent, MotionEvent, ProximityInEvent, ProximityOutEvent,
    TabletToolHandle, UpEvent,
};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{SERIAL_COUNTER, Serial};

use crate::app::State;
use crate::app::input::mapping::Laid;
use crate::geom_bridge::global_point_f64_to_smithay;
use crate::input::DeviceId;
use crate::input::tablet::{Contact, ToolAxes};
use crate::wm::Desk;

/// Where a client's surface has its (0, 0), with the surface.
pub(super) type Place = (WlSurface, Point<f64, GlobalLogical>);

/// A tool kokeWM met, which the clients know until the last tablet it was used on goes.
pub(super) struct Tool {
    pub(super) handle: TabletToolHandle<State>,
    pub(super) used_on: BTreeSet<DeviceId>,
    /// While it is near a tablet.
    pub(super) near: Option<Near>,
}

/// A tool near a tablet, or on it.
pub(super) struct Near {
    pub(super) tablet: DeviceId,
    /// Where it is on the desktop, once it was somewhere.
    pub(super) at: Option<Point<f64, GlobalLogical>>,
    /// The desk of that place.
    pub(super) desk: Desk,
    pub(super) axes: ToolAxes,
    /// Where the tablet is on the desktop: it stays there while the tool touches something.
    pub(super) laid: Option<Laid>,
    /// What it touches or holds down, in order.
    pub(super) down: Vec<Down>,
    /// The pointer has the grab that stands for the tool's press (`super::grab`).
    pub(super) stands: bool,
    /// The surface it touched is gone: until it touches nothing, it is nobody's, and does not
    /// move the pointer.
    pub(super) lost: bool,
    /// The client's surface it is on, if the client gets the tool itself.
    pub(super) client: Option<ClientSide>,
}

/// Something a tool touches or holds down, with the pointer button it holds for it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct Down {
    pub(super) contact: Contact,
    pub(super) button: Option<u32>,
}

/// What the client that has a tool was told, and what it asked for.
pub(super) struct ClientSide {
    pub(super) surface: WlSurface,
    at: Point<f64, GlobalLogical>,
    origin: Point<f64, GlobalLogical>,
    axes: ToolAxes,
    /// The tool's cursor: the default one until the client sets it.
    pub(super) image: CursorImageStatus,
}

impl Near {
    pub(super) fn new(tablet: DeviceId) -> Self {
        Self {
            tablet,
            at: None,
            desk: Desk::Monitors,
            axes: ToolAxes::default(),
            laid: None,
            down: Vec::new(),
            stands: false,
            lost: false,
            client: None,
        }
    }

    /// The surface of the client that has the tool itself.
    pub(super) fn surface(&self) -> Option<&WlSurface> {
        self.client.as_ref().map(|client| &client.surface)
    }

    /// Gives the tool, which is at `at`, to the client of `place`'s surface.
    pub(super) fn enter(&mut self, (surface, origin): Place, at: Point<f64, GlobalLogical>) {
        self.client = Some(ClientSide {
            surface,
            at,
            origin,
            axes: self.axes,
            image: CursorImageStatus::default_named(),
        });
    }
}

/// A surface and its origin, as Smithay takes them.
pub(super) type Focus = (
    WlSurface,
    smithay::utils::Point<f64, smithay::utils::Logical>,
);

impl ClientSide {
    pub(super) fn focus(&self) -> Focus {
        (
            self.surface.clone(),
            global_point_f64_to_smithay(self.origin),
        )
    }

    pub(super) fn origin(&self) -> Point<f64, GlobalLogical> {
        self.origin
    }

    /// Takes in where the tool and the surface are now: whether the client is told.
    pub(super) fn moves(
        &mut self,
        at: Point<f64, GlobalLogical>,
        origin: Point<f64, GlobalLogical>,
    ) -> bool {
        let moved = self.at != at || self.origin != origin;
        (self.at, self.origin) = (at, origin);
        moved
    }

    /// Takes in the tool's axes: those the client is told of, if any.
    pub(super) fn changes(&mut self, axes: ToolAxes) -> Option<ToolAxes> {
        let news = axes.since(&self.axes);
        self.axes = axes;
        (!news.is_empty()).then_some(news)
    }

    /// The tip went up: Smithay tells the client that it presses nothing.
    pub(super) fn lifted(&mut self) {
        self.axes.pressure = self.axes.pressure.map(|_| 0.0);
    }

    /// The tool comes over the surface, with every axis it has.
    pub(super) fn entering(&self, time_us: u64) -> ProximityInEvent {
        ProximityInEvent {
            location: global_point_f64_to_smithay(self.at),
            axis: Some(axis_frame(self.axes)),
            serial: SERIAL_COUNTER.next_serial(),
            time: InputTime::from_micros(time_us),
        }
    }

    pub(super) fn moving(&self, time_us: u64) -> MotionEvent {
        MotionEvent {
            location: global_point_f64_to_smithay(self.at),
            serial: SERIAL_COUNTER.next_serial(),
            time: InputTime::from_micros(time_us),
        }
    }
}

/// `axes` as Smithay sends them.
pub(super) fn axis_frame(axes: ToolAxes) -> AxisFrame {
    AxisFrame {
        pressure: axes.pressure,
        distance: axes.distance,
        tilt: axes.tilt.map(|[x, y]| (x, y)),
        rotation: axes.rotation,
        slider: axes.slider,
        wheel: None,
    }
}

/// Tells the client that has `tool` that it touches `contact` (as `serial`), or that it no
/// longer does.
pub(super) fn send_contact(
    state: &mut State,
    tool: &TabletToolHandle<State>,
    contact: Contact,
    pressed: bool,
    serial: Serial,
    time_us: u64,
) {
    let time = InputTime::from_micros(time_us);
    match contact {
        Contact::Tip if pressed => tool.down(state, &DownEvent { serial, time }),
        Contact::Tip => tool.up(state, &UpEvent { serial, time }),
        Contact::Button(button) => {
            let event = ButtonEvent {
                serial,
                button,
                state: if pressed {
                    ButtonState::Pressed
                } else {
                    ButtonState::Released
                },
                time,
            };
            tool.button(state, &event);
        }
    }
}

/// Takes `tool` from the client that has it: what it holds down goes up there.
pub(super) fn send_leave(state: &mut State, tool: &TabletToolHandle<State>, time_us: u64) {
    let time = InputTime::from_micros(time_us);
    let event = ProximityOutEvent {
        serial: SERIAL_COUNTER.next_serial(),
        time,
    };
    tool.proximity_out(state, &event);
    tool.frame(state, time);
}
