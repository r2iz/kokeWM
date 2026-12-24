// SPDX-License-Identifier: GPL-3.0-or-later
//! The seat as a [`TestClient`] sees it: its keyboard and pointer, which it gets as soon as
//! the seat has them (as foot and GTK do), every event they send, and the clipboard and
//! drag and drop (`dnd`) of wl_data_device.

use std::fs::File;
use std::io::Write as _;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;

use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::protocol::wl_touch::{self, WlTouch};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, event_created_child};

use super::{ClientError, ClientSurface, ClientToplevel, Events, TestClient};

mod dnd;

pub use dnd::{DragEvent, SourceEvent};

/// An event of the seat's keyboard or pointer, as a [`TestClient`] received it. Surfaces
/// are named by the client's toplevel (`None`: a surface that is no toplevel of it).
#[derive(Clone, Debug, PartialEq)]
pub enum SeatEvent {
    /// The keyboard entered `surface` with `keys` (evdev codes) held.
    KeyboardEnter {
        /// The surface.
        surface: Option<ClientToplevel>,
        /// The held keys.
        keys: Vec<u32>,
    },
    /// The keyboard left `surface`.
    KeyboardLeave {
        /// The surface.
        surface: Option<ClientToplevel>,
    },
    /// A key (an evdev code) was pressed or released.
    Key {
        /// The key.
        key: u32,
        /// Pressed, or released.
        pressed: bool,
    },
    /// The modifiers changed; `depressed` is the mask of the held ones.
    Modifiers {
        /// The held modifiers.
        depressed: u32,
    },
    /// The pointer entered `surface` at (`x`, `y`) in its coordinates.
    PointerEnter {
        /// The surface.
        surface: Option<ClientToplevel>,
        /// Where, across.
        x: f64,
        /// Where, down.
        y: f64,
    },
    /// The pointer left `surface`.
    PointerLeave {
        /// The surface.
        surface: Option<ClientToplevel>,
    },
    /// The pointer moved to (`x`, `y`) on the surface it is on.
    Motion {
        /// Where, across.
        x: f64,
        /// Where, down.
        y: f64,
    },
    /// A button (an evdev code) was pressed or released.
    Button {
        /// The button.
        button: u32,
        /// Pressed, or released.
        pressed: bool,
    },
    /// The scroll device for this frame.
    AxisSource(wl_pointer::AxisSource),
    /// Whole wheel steps.
    AxisDiscrete(wl_pointer::Axis, i32),
    /// High-resolution wheel steps, in units of 1/120 of a detent.
    AxisValue120(wl_pointer::Axis, i32),
    /// Physical direction relative to this axis's reported motion.
    AxisRelativeDirection(wl_pointer::Axis, wl_pointer::AxisRelativeDirection),
    /// End of a continuous scroll.
    AxisStop(wl_pointer::Axis),
    /// A scroll of `value` on the vertical (or the horizontal) axis.
    Axis {
        /// The horizontal axis.
        horizontal: bool,
        /// How far, in logical pixels.
        value: f64,
    },
}

/// What the pointer said up to one `wl_pointer.frame`, which a client takes as one event.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointerFrame {
    /// Its events, in order.
    pub events: Vec<SeatEvent>,
    /// The time of each scroll and stop among them, in milliseconds.
    pub axis_times: Vec<u32>,
}

/// Which of the wl_seats a [`TestClient`] takes, and whose devices, as toolkits differ in it.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SeatChoice {
    /// The first one alone (Chromium; GTK with a seat announced after its start).
    #[default]
    First,
    /// Every one, each with its own keyboard and pointer (foot, Qt 6).
    Each,
    /// Every one, with one keyboard and one pointer for all, which it lets go when any seat
    /// has none. Its requests name the newest (Firefox, SDL 2).
    Shared,
    /// The newest alone (wtype).
    Newest,
}

/// What a client holds of the seat.
#[derive(Default)]
pub(super) struct SeatDevices {
    choice: SeatChoice,
    /// The devices of the seats after the first ([`SeatChoice::Each`]).
    later: Vec<(WlSeat, Option<WlKeyboard>, Option<WlPointer>)>,
    keyboard: Option<WlKeyboard>,
    pointer: Option<WlPointer>,
    /// The wl_touch of [`TestClient::get_touch_regardless`].
    touch: Option<WlTouch>,
    /// The serial of the latest keyboard enter, which a selection is set with.
    enter_serial: Option<u32>,
    /// The serial of the latest pointer enter, which a cursor is set with.
    pointer_enter_serial: Option<u32>,
    /// The serial of the latest key or button press, which a popup grabs with.
    input_serial: Option<u32>,
    /// The surface the keyboard is on.
    keyboard_on: Option<WlSurface>,
    /// The surface the pointer is on.
    pointer_on: Option<WlSurface>,
    /// The serial of the latest button press, which a drag, a move or a resize is asked
    /// with.
    pub(super) button_serial: Option<u32>,
    events: Vec<SeatEvent>,
    /// The pointer's events again, by their frames, and those no frame closed yet.
    frames: Vec<PointerFrame>,
    unframed: PointerFrame,
    /// How many keys (`wl_keyboard.key`) came in all, whatever was taken of `events`.
    pub(super) keys_received: usize,
    /// The text of every keymap received, in order.
    keymaps: Vec<String>,
    /// Every repeat rate (Hz) and delay (ms) received, in order.
    repeat_infos: Vec<(i32, i32)>,
    data_device: Option<WlDataDevice>,
    /// The offers received and their mime types.
    offers: Vec<(WlDataOffer, Vec<String>)>,
    /// The offer of the selection, if one is.
    selection: Option<WlDataOffer>,
    /// The client's own sources (of the selection and of drags) and the bytes they send.
    sources: Vec<(WlDataSource, Vec<u8>)>,
    drags: dnd::Drags,
}

impl TestClient {
    /// Takes the seats by `choice`. To be called before the globals are announced.
    pub fn choose_seats(&mut self, choice: SeatChoice) {
        self.events.seat_devices.choice = choice;
    }

    /// Asks the seat for a wl_touch whatever its capabilities say, as no well-behaved
    /// client does (they follow the capabilities, like this client's keyboard and pointer).
    pub fn get_touch_regardless(&mut self) -> Result<(), ClientError> {
        let seat = self
            .events
            .seat
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_seat"))?;
        self.events.seat_devices.touch = Some(seat.get_touch(&self.queue.handle(), ()));
        Ok(())
    }

    /// The events of the seat's keyboard and pointer received so far, in order.
    pub fn seat_events(&self) -> &[SeatEvent] {
        &self.events.seat_devices.events
    }

    /// Takes the events of [`Self::seat_events`], leaving none.
    pub fn take_seat_events(&mut self) -> Vec<SeatEvent> {
        std::mem::take(&mut self.events.seat_devices.events)
    }

    /// Takes the frames of the pointer's events received so far, in order. A wl_pointer before
    /// version 5 has none.
    pub fn take_pointer_frames(&mut self) -> Vec<PointerFrame> {
        std::mem::take(&mut self.events.seat_devices.frames)
    }

    /// The keys (evdev codes) pressed and released on this client's surfaces, in order.
    pub fn keys(&self) -> Vec<(u32, bool)> {
        self.seat_events()
            .iter()
            .filter_map(|e| match *e {
                SeatEvent::Key { key, pressed } => Some((key, pressed)),
                _ => None,
            })
            .collect()
    }

    /// How many keys (`wl_keyboard.key`, presses and releases) the client received in all;
    /// [`Self::take_seat_events`] does not reset it.
    pub fn keys_received(&self) -> usize {
        self.events.seat_devices.keys_received
    }

    /// The client's surface the keyboard is on, if one is.
    pub fn keyboard_focus(&self) -> Option<ClientSurface> {
        let surface = self.events.seat_devices.keyboard_on.as_ref()?;
        self.events.surface_of(surface)
    }

    /// The client's surface the pointer is on, if one is.
    pub fn pointer_focus(&self) -> Option<ClientSurface> {
        let surface = self.events.seat_devices.pointer_on.as_ref()?;
        self.events.surface_of(surface)
    }

    /// Where the pointer is: the toplevel of the latest enter (`None` for a surface that is
    /// no toplevel of this client) and the latest position on it, or `None` after a leave or
    /// before any enter.
    pub fn pointer_position(&self) -> Option<(Option<ClientToplevel>, (f64, f64))> {
        let mut at = None;
        for event in self.seat_events().iter().rev() {
            match *event {
                SeatEvent::Motion { x, y } => {
                    at.get_or_insert((x, y));
                }
                SeatEvent::PointerEnter { surface, x, y } => {
                    return Some((surface, at.unwrap_or((x, y))));
                }
                SeatEvent::PointerLeave { .. } => return None,
                _ => {}
            }
        }
        None
    }

    /// The text of every keymap the keyboard received, in order.
    pub fn keymaps(&self) -> &[String] {
        &self.events.seat_devices.keymaps
    }

    /// Every key repeat the keyboard was told, as (rate in Hz, delay in ms), in order.
    pub fn repeat_infos(&self) -> &[(i32, i32)] {
        &self.events.seat_devices.repeat_infos
    }

    /// Offers `data` as the clipboard's selection in `mime_type`, as the client whose
    /// surface has the keyboard does on a copy. The data device must exist
    /// ([`Self::create_data_device`]).
    pub fn set_selection(&mut self, mime_type: &str, data: &[u8]) -> Result<(), ClientError> {
        let devices = &mut self.events.seat_devices;
        let device = devices
            .data_device
            .clone()
            .ok_or(ClientError::MissingGlobal("a wl_data_device"))?;
        let manager = self
            .events
            .data_device_manager
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_data_device_manager"))?;
        let source = manager.create_data_source(&self.queue.handle(), ());
        source.offer(mime_type.into());
        let serial = self.events.seat_devices.enter_serial.unwrap_or(0);
        device.set_selection(Some(&source), serial);
        self.events
            .seat_devices
            .sources
            .push((source, data.to_vec()));
        Ok(())
    }

    /// The mime types of the clipboard's selection, if the client was offered one.
    pub fn selection_mime_types(&self) -> Option<&[String]> {
        let devices = &self.events.seat_devices;
        let selection = devices.selection.as_ref()?;
        devices
            .offers
            .iter()
            .find(|(offer, _)| offer == selection)
            .map(|(_, types)| types.as_slice())
    }

    /// Asks for the selection in `mime_type`: its owner writes it into the returned pipe
    /// (non-blocking) and closes it once the fixture pumps both clients.
    pub fn receive_selection(&mut self, mime_type: &str) -> Result<OwnedFd, ClientError> {
        let devices = &self.events.seat_devices;
        let offer = devices
            .selection
            .clone()
            .ok_or(ClientError::MissingGlobal("a selection"))?;
        let (read, write) = rustix::pipe::pipe_with(
            rustix::pipe::PipeFlags::CLOEXEC | rustix::pipe::PipeFlags::NONBLOCK,
        )
        .map_err(|e| ClientError::Buffer(e.into()))?;
        offer.receive(mime_type.into(), std::os::fd::AsFd::as_fd(&write));
        Ok(read)
    }
}

impl SeatDevices {
    /// The pointer, once the seat has one.
    pub(super) fn pointer(&self) -> Option<&WlPointer> {
        self.pointer.as_ref()
    }

    /// The pointer, and the serial of its latest enter (a cursor is set with it).
    pub(super) fn pointer_entered(&self) -> Option<(&WlPointer, u32)> {
        Some((self.pointer.as_ref()?, self.pointer_enter_serial?))
    }

    /// The serial of the latest key or button press.
    pub(super) fn input_serial(&self) -> Option<u32> {
        self.input_serial
    }

    /// A tablet's tool was pressed as `serial`: a popup grabs with it, and a drag, a move or
    /// a resize is asked with it.
    pub(super) fn pressed_by_tool(&mut self, serial: u32) {
        self.input_serial = Some(serial);
        self.button_serial = Some(serial);
    }

    /// The serial of the latest keyboard enter, which a selection is set with.
    pub(super) fn enter_serial(&self) -> Option<u32> {
        self.enter_serial
    }
}

impl Events {
    /// Whether the client takes a wl_seat announced now.
    pub(super) fn takes_seat(&self) -> bool {
        self.seat.is_none() || self.seat_devices.choice != SeatChoice::First
    }

    pub(super) fn seat_bound(&mut self, seat: WlSeat) {
        let devices = &mut self.seat_devices;
        match devices.choice {
            SeatChoice::Each if self.seat.is_some() => {
                devices.later.push((seat, None, None));
                return;
            }
            SeatChoice::Newest => {
                if let Some(keyboard) = devices.keyboard.take() {
                    keyboard.release();
                }
                if let Some(pointer) = devices.pointer.take() {
                    pointer.release();
                }
            }
            _ => {}
        }
        self.seat = Some(seat);
    }

    /// Gets the keyboard and the pointer once the seat has them, and lets them go when it
    /// loses them.
    fn follow_capabilities(&mut self, seat: &WlSeat, capabilities: u32, qh: &QueueHandle<Self>) {
        let devices = &mut self.seat_devices;
        if devices.choice == SeatChoice::Newest && self.seat.as_ref() != Some(seat) {
            return;
        }
        let (keyboard, pointer) = match devices.later.iter_mut().find(|(s, ..)| s == seat) {
            Some((_, keyboard, pointer)) => (keyboard, pointer),
            None => (&mut devices.keyboard, &mut devices.pointer),
        };
        let has = |capability: wl_seat::Capability| capabilities & capability.bits() != 0;
        match (has(wl_seat::Capability::Keyboard), &*keyboard) {
            (true, None) => *keyboard = Some(seat.get_keyboard(qh, ())),
            (false, Some(held)) => {
                held.release();
                *keyboard = None;
            }
            _ => {}
        }
        match (has(wl_seat::Capability::Pointer), &*pointer) {
            (true, None) => *pointer = Some(seat.get_pointer(qh, ())),
            (false, Some(held)) => {
                held.release();
                *pointer = None;
            }
            _ => {}
        }
    }

    /// The toplevel whose surface `surface` is.
    pub(super) fn toplevel_of(&self, surface: &WlSurface) -> Option<ClientToplevel> {
        self.toplevels
            .iter()
            .position(|t| t.as_ref().is_some_and(|t| t.surface == *surface))
            .map(ClientToplevel)
    }

    /// Keeps the data device the client got, for its selection.
    pub(super) fn keep_data_device(&mut self, device: WlDataDevice) {
        self.seat_devices.data_device = Some(device);
    }
}

impl Dispatch<WlSeat, ()> for Events {
    fn event(
        events: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities } = event {
            let bits = match capabilities {
                WEnum::Value(c) => c.bits(),
                WEnum::Unknown(bits) => bits,
            };
            events.seat_capabilities = Some(bits);
            events.follow_capabilities(seat, bits, qh);
        }
    }
}

impl Dispatch<WlTouch, ()> for Events {
    fn event(
        _: &mut Self,
        _: &WlTouch,
        _: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlKeyboard, ()> for Events {
    fn event(
        events: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            wl_keyboard::Event::Keymap { fd, size, .. } => {
                events.seat_devices.keymaps.push(read_keymap(fd, size));
                return;
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                events.seat_devices.repeat_infos.push((rate, delay));
                return;
            }
            wl_keyboard::Event::Enter {
                serial,
                surface,
                keys,
            } => {
                events.seat_devices.enter_serial = Some(serial);
                events.seat_devices.keyboard_on = Some(surface.clone());
                SeatEvent::KeyboardEnter {
                    surface: events.toplevel_of(&surface),
                    keys: keys
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|k| u32::from_ne_bytes(*k))
                        .collect(),
                }
            }
            wl_keyboard::Event::Leave { surface, .. } => {
                if events.seat_devices.keyboard_on.as_ref() == Some(&surface) {
                    events.seat_devices.keyboard_on = None;
                }
                SeatEvent::KeyboardLeave {
                    surface: events.toplevel_of(&surface),
                }
            }
            wl_keyboard::Event::Key {
                serial, key, state, ..
            } => {
                let pressed = state == WEnum::Value(wl_keyboard::KeyState::Pressed);
                if pressed {
                    events.seat_devices.input_serial = Some(serial);
                }
                events.seat_devices.keys_received += 1;
                SeatEvent::Key { key, pressed }
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed: depressed,
                ..
            } => SeatEvent::Modifiers { depressed },
            _ => return,
        };
        events.seat_devices.events.push(event);
    }
}

impl Dispatch<WlPointer, ()> for Events {
    fn event(
        events: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let unframed = &mut events.seat_devices.unframed;
        match event {
            wl_pointer::Event::Frame => {
                let frame = std::mem::take(unframed);
                events.seat_devices.frames.push(frame);
                return;
            }
            wl_pointer::Event::Axis { time, .. } | wl_pointer::Event::AxisStop { time, .. } => {
                unframed.axis_times.push(time);
            }
            _ => {}
        }
        let event = match event {
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                events.seat_devices.pointer_enter_serial = Some(serial);
                events.seat_devices.pointer_on = Some(surface.clone());
                SeatEvent::PointerEnter {
                    surface: events.toplevel_of(&surface),
                    x: surface_x,
                    y: surface_y,
                }
            }
            wl_pointer::Event::Leave { surface, .. } => {
                if events.seat_devices.pointer_on.as_ref() == Some(&surface) {
                    events.seat_devices.pointer_on = None;
                }
                SeatEvent::PointerLeave {
                    surface: events.toplevel_of(&surface),
                }
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => SeatEvent::Motion {
                x: surface_x,
                y: surface_y,
            },
            wl_pointer::Event::Button {
                serial,
                button,
                state,
                ..
            } => {
                let pressed = state == WEnum::Value(wl_pointer::ButtonState::Pressed);
                if pressed {
                    events.seat_devices.input_serial = Some(serial);
                    events.seat_devices.button_serial = Some(serial);
                }
                SeatEvent::Button { button, pressed }
            }
            wl_pointer::Event::AxisSource {
                axis_source: WEnum::Value(source),
            } => SeatEvent::AxisSource(source),
            wl_pointer::Event::AxisDiscrete {
                axis: WEnum::Value(axis),
                discrete,
            } => SeatEvent::AxisDiscrete(axis, discrete),
            wl_pointer::Event::AxisValue120 {
                axis: WEnum::Value(axis),
                value120,
            } => SeatEvent::AxisValue120(axis, value120),
            wl_pointer::Event::AxisRelativeDirection {
                axis: WEnum::Value(axis),
                direction: WEnum::Value(direction),
            } => SeatEvent::AxisRelativeDirection(axis, direction),
            wl_pointer::Event::AxisStop {
                axis: WEnum::Value(axis),
                ..
            } => SeatEvent::AxisStop(axis),
            wl_pointer::Event::Axis { axis, value, .. } => SeatEvent::Axis {
                horizontal: axis == WEnum::Value(wl_pointer::Axis::HorizontalScroll),
                value,
            },
            _ => return,
        };
        events.seat_devices.unframed.events.push(event.clone());
        events.seat_devices.events.push(event);
    }
}

impl Dispatch<WlDataDevice, ()> for Events {
    fn event(
        events: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let devices = &mut events.seat_devices;
        match event {
            wl_data_device::Event::DataOffer { id } => devices.offers.push((id, Vec::new())),
            wl_data_device::Event::Selection { id } => {
                if let Some(old) = devices.selection.take() {
                    devices.offers.retain(|(offer, _)| *offer != old);
                    old.destroy();
                }
                devices.selection = id;
            }
            event => events.follow_drag(event),
        }
    }

    event_created_child!(Events, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlDataOffer, ()> for Events {
    fn event(
        events: &mut Self,
        offer: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event
            && let Some((_, types)) = events
                .seat_devices
                .offers
                .iter_mut()
                .find(|(o, _)| o == offer)
        {
            types.push(mime_type);
        }
    }
}

impl Dispatch<WlDataSource, ()> for Events {
    fn event(
        events: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        events.follow_drag_source(source, &event);
        let sources = &mut events.seat_devices.sources;
        match event {
            wl_data_source::Event::Send { fd, .. } => {
                if let Some((_, data)) = sources.iter().find(|(s, _)| s == source) {
                    File::from(fd)
                        .write_all(data)
                        .expect("the receiver's pipe takes the selection");
                }
            }
            wl_data_source::Event::Cancelled => {
                sources.retain(|(s, _)| s != source);
                source.destroy();
            }
            _ => {}
        }
    }
}

/// The text of a keymap the compositor sent (without its terminating NUL).
pub(super) fn read_keymap(fd: OwnedFd, size: u32) -> String {
    let mut bytes = vec![0; size as usize];
    File::from(fd)
        .read_exact_at(&mut bytes, 0)
        .expect("the compositor sent a readable keymap");
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    String::from_utf8(bytes).expect("a keymap is text")
}
