// SPDX-License-Identifier: GPL-3.0-or-later
//! A client that receives input: a relative pointer and a keyboard with the seat's keymap,
//! which send it what the user does between [`EiReceiver::start`] and [`EiReceiver::stop`].
//!
//! Nothing waits for the client: what its socket does not take is kept for the next
//! [`EiReceiver::flush`], and the caller ends a capture whose client stays behind.

use std::collections::BTreeSet;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use reis::eis;
use reis::eis::button::ButtonState;
use reis::eis::device::DeviceType;
use reis::eis::handshake::ContextType;
use reis::eis::keyboard::KeyState;
use reis::enumflags2::BitFlags;
use reis::request::{Connection, Device, DeviceCapability, EisRequest, Seat};

use super::link::{Link, Step, interface};
use super::{EiGone, EiKeymap, Kinds, Modifiers, SEAT, Scroll};

/// What the user does while captured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Captured {
    /// A key, by its evdev code.
    Key {
        code: u32,
        pressed: bool,
    },
    /// A button, by its evdev code.
    Button {
        code: u32,
        pressed: bool,
    },
    /// By this much, in logical pixels.
    Motion {
        dx: f64,
        dy: f64,
    },
    Scroll(Scroll),
}

struct Offered {
    device: Device,
    capabilities: BitFlags<DeviceCapability>,
    /// The keys or buttons the client was told are down.
    down: BTreeSet<u32>,
    /// The axes on which it was not told that a smooth scroll ended.
    scrolls: [bool; 2],
}

/// A connection whose client receives input.
pub(crate) struct EiReceiver {
    link: Link,
    kinds: Kinds,
    keymap: Option<EiKeymap>,
    modifiers: Modifiers,
    seat: Option<Seat>,
    bound: BitFlags<DeviceCapability>,
    pointer: Option<Offered>,
    keyboard: Option<Offered>,
    /// The number of the capture that goes on.
    sequence: Option<u32>,
    /// When the user last did something in it.
    time: u64,
}

impl EiReceiver {
    /// A connection that offers devices of `kinds`, the keyboard with `keymap`, and the
    /// client's end of it.
    ///
    /// # Errors
    /// The socket cannot be made.
    pub(crate) fn open(kinds: Kinds, keymap: Option<EiKeymap>) -> std::io::Result<(Self, OwnedFd)> {
        let (link, client) = Link::open(ContextType::Receiver)?;
        let receiver = Self {
            link,
            kinds,
            keymap,
            modifiers: Modifiers::default(),
            seat: None,
            bound: BitFlags::empty(),
            pointer: None,
            keyboard: None,
            sequence: None,
            time: 0,
        };
        Ok((receiver, client))
    }

    /// Takes in what the client sent: its handshake, and which devices it wants. Answers as
    /// [`Self::flush`].
    ///
    /// # Errors
    /// The connection is over.
    pub(crate) fn read(&mut self) -> Result<bool, EiGone> {
        let mut steps = Vec::new();
        let read = self.link.read(&mut steps);
        for step in steps {
            match step {
                Step::Up(connection) => self.seat = Some(self.offer_seat(&connection)),
                Step::Request(request) => self.request(&request)?,
                Step::Sync(synced) => synced.answer(),
            }
        }
        read?;
        self.flush()
    }

    /// Whether the client has a device it can receive input from.
    pub(crate) fn listens(&self) -> bool {
        self.pointer.is_some() || self.keyboard.is_some()
    }

    /// The keyboard has `keymap` from now on: another one replaces it. Answers as
    /// [`Self::flush`].
    ///
    /// # Errors
    /// The connection is over.
    pub(crate) fn follow(&mut self, keymap: Option<EiKeymap>) -> Result<bool, EiGone> {
        if self.keymap == keymap {
            return Ok(true);
        }
        self.keymap = keymap;
        withdraw(&mut self.keyboard, self.time);
        self.offer_devices();
        self.flush()
    }

    /// The input is the client's from now on, as capture number `sequence`.
    pub(crate) fn start(&mut self, sequence: u32) {
        self.sequence = Some(sequence);
        self.modifiers = Modifiers::default();
        for offered in self.pointer.iter().chain(&self.keyboard) {
            offered.device.start_emulating(sequence);
        }
        self.tell_modifiers();
    }

    /// The input is not the client's any more: what is down goes up first, and what scrolls
    /// stops, at `time` (microseconds of the monotonic clock).
    pub(crate) fn stop(&mut self, time: u64) {
        for offered in self.keyboard.iter_mut().chain(&mut self.pointer) {
            offered.let_go(time);
        }
        self.modifiers(Modifiers::default());
        self.sequence = None;
        for offered in self.pointer.iter().chain(&self.keyboard) {
            offered.device.stop_emulating();
        }
    }

    /// Tells the client what the user did, at `time`: a frame of the device it is of. Nothing
    /// is told between captures, or of a device the client did not ask for.
    pub(crate) fn send(&mut self, input: Captured, time: u64) {
        if self.sequence.is_none() {
            return;
        }
        self.time = time;
        let to = match input {
            Captured::Key { .. } => &mut self.keyboard,
            Captured::Button { .. } | Captured::Motion { .. } | Captured::Scroll(_) => {
                &mut self.pointer
            }
        };
        if let Some(offered) = to
            && offered.send(input)
        {
            offered.device.frame(time);
        }
    }

    /// The modifiers are as `modifiers` says.
    pub(crate) fn modifiers(&mut self, modifiers: Modifiers) {
        if self.sequence.is_some() && self.modifiers != modifiers {
            self.modifiers = modifiers;
            self.tell_modifiers();
        }
    }

    /// Sends what was told; false while the client's socket is full.
    ///
    /// # Errors
    /// The connection is over.
    pub(crate) fn flush(&mut self) -> Result<bool, EiGone> {
        self.link.flush()
    }

    fn offer_seat(&self, connection: &Connection) -> Seat {
        let mut offered = BitFlags::empty();
        let pointer = POINTER.iter().filter(|_| self.kinds.pointer);
        let keyboard = KEYBOARD.iter().filter(|_| self.kinds.keyboard);
        for &capability in pointer.chain(keyboard) {
            if connection.has_interface(interface(capability)) {
                offered |= capability;
            }
        }
        connection.add_seat(Some(SEAT), offered)
    }

    fn request(&mut self, request: &EisRequest) -> Result<(), EiGone> {
        match request {
            EisRequest::Bind(bind) => self.bind(bind.capabilities)?,
            EisRequest::RequestDevice(more) => self.bind(self.bound | more.capabilities)?,
            EisRequest::DeviceClosed(closed) => {
                for (offered, capability) in [
                    (&mut self.pointer, DeviceCapability::Pointer),
                    (&mut self.keyboard, DeviceCapability::Keyboard),
                ] {
                    if offered.as_ref().is_some_and(|o| o.device == closed.device) {
                        withdraw(offered, self.time);
                        // It comes back when the client binds again, or asks for it.
                        self.bound.remove(capability);
                    }
                }
            }
            // A receiver has nothing else to ask for.
            _ => {}
        }
        Ok(())
    }

    /// The client wants devices for `capabilities`, and for no others.
    fn bind(&mut self, capabilities: BitFlags<DeviceCapability>) -> Result<(), EiGone> {
        self.bound = capabilities;
        // One that has other capabilities now is another device.
        for (offered, wanted) in [
            (&mut self.pointer, among(capabilities, &POINTER)),
            (&mut self.keyboard, among(capabilities, &KEYBOARD)),
        ] {
            if offered.as_ref().is_some_and(|o| o.capabilities != wanted) {
                withdraw(offered, self.time);
            }
        }
        self.offer_devices();
        // The keyboard of the next one would have a keymap's descriptor of its own.
        self.link.flush_all()
    }

    /// Makes the devices the client binds and does not have.
    fn offer_devices(&mut self) {
        let Some(seat) = self.seat.clone() else {
            return;
        };
        let pointer = among(self.bound, &POINTER);
        if self.kinds.pointer && !pointer.is_empty() && self.pointer.is_none() {
            let name = "kokeWM captured pointer";
            self.pointer = Some(self.offer(&seat, name, pointer, |_| {}));
        }
        let keyboard = among(self.bound, &KEYBOARD);
        if self.kinds.keyboard
            && !keyboard.is_empty()
            && self.keyboard.is_none()
            && let Some(keymap) = self.keymap.as_ref().and_then(EiKeymap::for_a_client)
        {
            let name = "kokeWM captured keyboard";
            let keyboard = self.offer(&seat, name, keyboard, |device| keymap.tell(device));
            self.link.keymap_told(&keyboard.device);
            self.keyboard = Some(keyboard);
            self.tell_modifiers();
        }
    }

    /// A new device, which `describe` says more of before it is done.
    fn offer(
        &self,
        seat: &Seat,
        name: &str,
        capabilities: BitFlags<DeviceCapability>,
        describe: impl FnOnce(&Device),
    ) -> Offered {
        let device = seat.add_device(Some(name), DeviceType::Virtual, capabilities, describe);
        device.resumed();
        if let Some(sequence) = self.sequence {
            device.start_emulating(sequence);
        }
        Offered {
            device,
            capabilities,
            down: BTreeSet::new(),
            scrolls: [false; 2],
        }
    }

    fn tell_modifiers(&self) {
        if let (Some(keyboard), Some(connection)) = (&self.keyboard, self.link.connection()) {
            self.modifiers.tell(connection, &keyboard.device);
        }
    }
}

const POINTER: [DeviceCapability; 3] = [
    DeviceCapability::Pointer,
    DeviceCapability::Button,
    DeviceCapability::Scroll,
];
const KEYBOARD: [DeviceCapability; 1] = [DeviceCapability::Keyboard];

/// What a device with `all` can do for a client that binds `bound`: nothing without the first.
fn among(
    bound: BitFlags<DeviceCapability>,
    all: &[DeviceCapability],
) -> BitFlags<DeviceCapability> {
    if !bound.contains(all[0]) {
        return BitFlags::empty();
    }
    all.iter().copied().filter(|c| bound.contains(*c)).collect()
}

fn withdraw(offered: &mut Option<Offered>, time: u64) {
    if let Some(mut offered) = offered.take() {
        offered.let_go(time);
        offered.device.remove();
    }
}

impl AsFd for EiReceiver {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.link.as_fd()
    }
}

impl Offered {
    /// What is down goes up, and what scrolls stops.
    fn let_go(&mut self, time: u64) {
        let keyboard = self.capabilities.contains(DeviceCapability::Keyboard);
        let pressed = false;
        let ups = self.down.clone().into_iter().map(|code| {
            if keyboard {
                Captured::Key { code, pressed }
            } else {
                Captured::Button { code, pressed }
            }
        });
        let ended = Captured::Scroll(Scroll {
            stop: self.scrolls,
            ..Scroll::default()
        });
        for input in ups.chain([ended]) {
            if self.send(input) {
                self.device.frame(time);
            }
        }
    }

    /// Tells of `input` without its frame; false when the device has no way to say it, or a
    /// key or button already was as it says.
    fn send(&mut self, input: Captured) -> bool {
        let mut changes = |code, pressed| {
            if pressed {
                self.down.insert(code)
            } else {
                self.down.remove(&code)
            }
        };
        match input {
            Captured::Key { code, pressed } => {
                let Some(keyboard) = self.device.interface::<eis::Keyboard>() else {
                    return false;
                };
                let state = if pressed {
                    KeyState::Press
                } else {
                    KeyState::Released
                };
                let changes = changes(code, pressed);
                if changes {
                    keyboard.key(code, state);
                }
                changes
            }
            Captured::Button { code, pressed } => {
                let Some(button) = self.device.interface::<eis::Button>() else {
                    return false;
                };
                let state = if pressed {
                    ButtonState::Press
                } else {
                    ButtonState::Released
                };
                let changes = changes(code, pressed);
                if changes {
                    button.button(code, state);
                }
                changes
            }
            Captured::Motion { dx, dy } => {
                let pointer = self.device.interface::<eis::Pointer>();
                if let Some(pointer) = &pointer {
                    pointer.motion_relative(dx as f32, dy as f32);
                }
                pointer.is_some()
            }
            Captured::Scroll(scroll) => {
                let Some(on) = self.device.interface::<eis::Scroll>() else {
                    return false;
                };
                // Of one scroll EI says the wheel's steps or the smooth way, never both.
                if scroll.v120 != [0; 2] {
                    on.scroll_discrete(scroll.v120[0], scroll.v120[1]);
                } else if scroll.smooth != [0.0; 2] {
                    on.scroll(scroll.smooth[0] as f32, scroll.smooth[1] as f32);
                    self.scrolls = [0, 1].map(|n| self.scrolls[n] || scroll.smooth[n] != 0.0);
                }
                self.scrolls = [0, 1].map(|n| self.scrolls[n] && !scroll.stop[n]);
                if scroll.stop != [false; 2] {
                    on.scroll_stop(scroll.stop[0].into(), scroll.stop[1].into(), 0);
                }
                scroll != Scroll::default()
            }
        }
    }
}
