// SPDX-License-Identifier: GPL-3.0-or-later
//! A test client of the EI sockets (`crate::ei`, ADR-042), on the caller's own thread: it
//! binds everything it is offered, keeps the devices it has and the events it was sent, and
//! never waits ([`EiClient::pump`] takes in what is there).

use std::cell::Cell;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::rc::Rc;

use reis::ei;
use reis::ei::button::ButtonState;
use reis::ei::handshake::ContextType;
use reis::ei::keyboard::KeyState;
use reis::event::{Connection, Device, DeviceCapability, EiEvent, EiEventConverter, Seat};
use reis::handshake::EiHandshaker;
use reis::{PendingRequestResult, enumflags2::BitFlags};
use rustix::net::{Shutdown, shutdown};

/// A client of one EI socket.
pub struct EiClient {
    context: ei::Context,
    phase: Phase,
    open: bool,
    events: Vec<EiEvent>,
    seat: Option<Seat>,
    /// The same, to give it back.
    raw_seat: Option<ei::Seat>,
    devices: Vec<Device>,
    sequence: u32,
    /// How many of the client's syncs were answered.
    answered: Rc<Cell<usize>>,
    /// How many of `events` there were at each of the last answers.
    answers: Vec<usize>,
}

enum Phase {
    Handshake(EiHandshaker<'static>),
    Up(Box<EiEventConverter>),
}

/// An event of a receiver, in short.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Received {
    /// The devices begin to send, with this sequence number.
    Start(u32),
    /// They stop.
    Stop,
    /// A key, by its evdev code.
    Key(u32, bool),
    /// A button, by its evdev code.
    Button(u32, bool),
    /// The pointer moved by this much.
    Motion(f32, f32),
    /// A smooth scroll.
    Scroll(f32, f32),
    /// Steps of a wheel, in 120ths.
    Discrete(i32, i32),
    /// The scroll ended on these axes.
    ScrollStop(bool, bool),
}

impl EiClient {
    /// A client that emulates input on `socket`.
    pub fn sender(socket: OwnedFd) -> Self {
        Self::new(socket, ContextType::Sender)
    }

    /// A client that receives input on `socket`.
    pub fn receiver(socket: OwnedFd) -> Self {
        Self::new(socket, ContextType::Receiver)
    }

    fn new(socket: OwnedFd, direction: ContextType) -> Self {
        let context = ei::Context::new(UnixStream::from(socket)).expect("an EI socket");
        let handshaker = EiHandshaker::new("kokewm test client", direction);
        Self {
            context,
            phase: Phase::Handshake(handshaker),
            open: true,
            events: Vec::new(),
            seat: None,
            raw_seat: None,
            devices: Vec::new(),
            sequence: 0,
            answered: Rc::default(),
            answers: Vec::new(),
        }
    }

    /// Takes in what the server sent, answering its handshake and binding its seat; false
    /// once the server closed the socket.
    pub fn pump(&mut self) -> bool {
        match self.context.read() {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => self.open = false,
            Err(e) => panic!("reading the EI socket: {e}"),
        }
        while let Some(pending) = self.context.pending_event() {
            let PendingRequestResult::Request(event) = pending else {
                panic!("a message the client cannot read: {pending:?}");
            };
            match &mut self.phase {
                Phase::Handshake(handshaker) => {
                    if let Some(done) = handshaker.handle_event(event).expect("the handshake") {
                        let converter = EiEventConverter::new(&self.context, done);
                        self.phase = Phase::Up(Box::new(converter));
                    }
                }
                Phase::Up(converter) => {
                    if let ei::Event::Connection(_, ei::connection::Event::Seat { seat }) = &event {
                        self.raw_seat = Some(seat.clone());
                    }
                    converter.handle_event(event).expect("an EI event");
                }
            }
            while let Phase::Up(converter) = &mut self.phase
                && let Some(event) = converter.next_event()
            {
                self.follow(&event);
                self.events.push(event);
            }
            if self.answered.take() > 0 {
                self.answers.push(self.events.len());
            }
        }
        let _ = self.context.flush();
        self.open
    }

    fn follow(&mut self, event: &EiEvent) {
        match event {
            EiEvent::SeatAdded(added) => {
                added.seat.bind_capabilities(BitFlags::all());
                self.seat = Some(added.seat.clone());
            }
            EiEvent::DeviceAdded(added) => self.devices.push(added.device.clone()),
            EiEvent::DeviceRemoved(removed) => self.devices.retain(|d| *d != removed.device),
            _ => {}
        }
    }

    /// The events so far; they are taken, and the answers' places among them.
    pub fn take_events(&mut self) -> Vec<EiEvent> {
        self.answers.clear();
        std::mem::take(&mut self.events)
    }

    /// What a receiver was sent so far, in short; it is taken with the other events.
    pub fn take_received(&mut self) -> Vec<Received> {
        let short = |event: EiEvent| {
            Some(match event {
                EiEvent::DeviceStartEmulating(e) => Received::Start(e.sequence),
                EiEvent::DeviceStopEmulating(_) => Received::Stop,
                EiEvent::KeyboardKey(e) => Received::Key(e.key, e.state == KeyState::Press),
                EiEvent::Button(e) => Received::Button(e.button, e.state == ButtonState::Press),
                EiEvent::PointerMotion(e) => Received::Motion(e.dx, e.dy),
                EiEvent::ScrollDelta(e) => Received::Scroll(e.dx, e.dy),
                EiEvent::ScrollDiscrete(e) => Received::Discrete(e.discrete_dx, e.discrete_dy),
                EiEvent::ScrollStop(e) => Received::ScrollStop(e.x, e.y),
                _ => return None,
            })
        };
        self.take_events().into_iter().filter_map(short).collect()
    }

    /// The devices the client has now.
    pub fn devices(&self) -> &[Device] {
        &self.devices
    }

    /// The device with `capability`, whose first one names it.
    pub fn device(&self, capability: DeviceCapability) -> Option<&Device> {
        self.devices.iter().find(|d| d.has_capability(capability))
    }

    fn connection(&self) -> &Connection {
        match &self.phase {
            Phase::Up(converter) => converter.connection(),
            Phase::Handshake(_) => panic!("the handshake is not done"),
        }
    }

    /// Says that the device with `capability` emulates from now on.
    pub fn start(&mut self, capability: DeviceCapability) {
        self.sequence += 1;
        let device = self.device(capability).expect("the device");
        device
            .device()
            .start_emulating(self.connection().serial(), self.sequence);
        self.flush();
    }

    /// Says that it does not any more.
    pub fn stop(&mut self, capability: DeviceCapability) {
        let device = self.device(capability).expect("the device");
        device.device().stop_emulating(self.connection().serial());
        self.flush();
    }

    /// Closes the device with `capability`.
    pub fn close(&mut self, capability: DeviceCapability) {
        self.device(capability)
            .expect("the device")
            .device()
            .release();
        self.flush();
    }

    /// Asks the server for an answer to all that was sent so far ([`EiClient::answers`]).
    pub fn sync(&mut self) {
        let callback = self.connection().connection().sync(1);
        let answered = self.answered.clone();
        if let Phase::Up(converter) = &mut self.phase {
            converter.add_callback_handler(callback, move |_| answered.set(answered.get() + 1));
        }
        self.flush();
    }

    /// The answers since the events were taken: how many events came before each.
    pub fn answers(&self) -> &[usize] {
        &self.answers
    }

    /// Asks the server `n` times for an answer, reading none.
    pub fn ask_again(&self, n: usize) {
        for _ in 0..n {
            self.connection().connection().sync(1);
        }
        self.flush();
    }

    /// Binds these capabilities, and no others.
    pub fn bind(&self, capabilities: BitFlags<DeviceCapability>) {
        self.seat
            .as_ref()
            .expect("the seat")
            .bind_capabilities(capabilities);
        self.flush();
    }

    /// Asks for a device with these capabilities.
    pub fn request_device(&self, capabilities: BitFlags<DeviceCapability>) {
        let seat = self.raw_seat.as_ref().expect("the seat");
        seat.request_device(capabilities.bits());
        self.flush();
    }

    /// Gives the seat back.
    pub fn release_seat(&self) {
        self.raw_seat.as_ref().expect("the seat").release();
        self.flush();
    }

    /// Binds nothing and then everything of the seat again, `n` times.
    pub fn bind_again(&self, n: usize) {
        let seat = self.seat.as_ref().expect("the seat");
        for _ in 0..n {
            seat.bind_capabilities(BitFlags::empty());
            seat.bind_capabilities(BitFlags::all());
        }
        self.flush();
    }

    /// Says that the client goes.
    pub fn leave(&self) {
        self.connection().connection().disconnect();
        self.flush();
    }

    /// Presses or releases the key of this evdev code, in a frame of its own.
    pub fn key(&mut self, code: u32, pressed: bool) {
        let state = if pressed {
            KeyState::Press
        } else {
            KeyState::Released
        };
        self.framed(DeviceCapability::Keyboard, |device| {
            device
                .interface::<ei::Keyboard>()
                .expect("a keyboard")
                .key(code, state);
        });
    }

    /// Presses and releases the key of this evdev code `n` times, sent at once.
    pub fn tap(&mut self, code: u32, n: usize) {
        let device = self
            .device(DeviceCapability::Keyboard)
            .expect("the keyboard");
        let keyboard = device.interface::<ei::Keyboard>().expect("a keyboard");
        for _ in 0..n {
            for state in [KeyState::Press, KeyState::Released] {
                keyboard.key(code, state);
                device.device().frame(self.connection().serial(), 0);
            }
        }
        self.flush();
    }

    /// Presses or releases a button of the device with `capability`.
    pub fn button(&mut self, capability: DeviceCapability, code: u32, pressed: bool) {
        let state = if pressed {
            ButtonState::Press
        } else {
            ButtonState::Released
        };
        self.framed(capability, |device| {
            device
                .interface::<ei::Button>()
                .expect("buttons")
                .button(code, state);
        });
    }

    /// Moves the relative pointer.
    pub fn motion(&mut self, dx: f32, dy: f32) {
        self.framed(DeviceCapability::Pointer, |device| {
            let pointer = device.interface::<ei::Pointer>().expect("a pointer");
            pointer.motion_relative(dx, dy);
        });
    }

    /// Moves the absolute pointer to a point of EI's own coordinates.
    pub fn motion_absolute(&mut self, x: f32, y: f32) {
        self.framed(DeviceCapability::PointerAbsolute, |device| {
            let pointer = device.interface::<ei::PointerAbsolute>();
            pointer.expect("an absolute pointer").motion_absolute(x, y);
        });
    }

    /// Does `what` with the scroll of the relative pointer, in one frame.
    pub fn scroll(&mut self, what: impl FnOnce(&ei::Scroll)) {
        self.framed(DeviceCapability::Pointer, |device| {
            what(&device.interface::<ei::Scroll>().expect("a scroll"));
        });
    }

    /// Does `what` with the device with `capability`, without a frame.
    pub fn unframed(&self, capability: DeviceCapability, what: impl FnOnce(&Device)) {
        what(self.device(capability).expect("the device"));
        self.flush();
    }

    fn framed(&self, capability: DeviceCapability, what: impl FnOnce(&Device)) {
        let device = self.device(capability).expect("the device");
        what(device);
        device.device().frame(self.connection().serial(), 0);
        self.flush();
    }

    fn flush(&self) {
        self.context.flush().expect("the server reads");
    }
}

impl Drop for EiClient {
    /// The server sees the end at once: a process that another test starts may have a copy of
    /// the socket for a moment.
    fn drop(&mut self) {
        let _ = shutdown(&self.context, Shutdown::Both);
    }
}
