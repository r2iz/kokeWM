// SPDX-License-Identifier: GPL-3.0-or-later
//! A client that emulates input: a relative pointer, an absolute one with a region for each
//! output, and a keyboard with the seat's keymap. What it does comes out framed, only from a
//! device it said it emulates, and never twice down or up; what a device holds goes up with
//! the device (its outputs or keymap changed), and what the client holds with its connection
//! is the caller's to let go.
//!
//! EI has no negative coordinates: the regions are moved so that the layout begins at 0, and
//! what comes back is moved the other way.

use std::collections::HashSet;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use koke_geom::{GlobalLogical, Point};
use reis::eis::button::ButtonState;
use reis::eis::device::DeviceType;
use reis::eis::handshake::ContextType;
use reis::eis::keyboard::KeyState;
use reis::enumflags2::BitFlags;
use reis::request::{Connection, Device, DeviceCapability, EisRequest, Seat};

use super::link::{Link, Step, Synced, interface};
use super::{Desk, EiGone, EiKeymap, Kinds, Region, SEAT, Scroll};

/// The last evdev code there is (Linux's `KEY_MAX`).
const LAST_CODE: u32 = 0x2ff;
/// The version of `ei_device` that has a region's mapping id.
const MAPPING_ID_SINCE: u32 = 2;

/// What a client did, framed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum EiInput {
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
    MotionAbsolute(Point<f64, GlobalLogical>),
    Scroll(Scroll),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Role {
    Pointer,
    Absolute,
    Keyboard,
}

impl Role {
    const ALL: [Self; 3] = [Self::Pointer, Self::Absolute, Self::Keyboard];

    fn name(self) -> &'static str {
        match self {
            Self::Pointer => "kokeWM virtual pointer",
            Self::Absolute => "kokeWM virtual absolute pointer",
            Self::Keyboard => "kokeWM virtual keyboard",
        }
    }

    /// The capabilities the device has; it is there while the client binds the first.
    fn capabilities(self) -> &'static [DeviceCapability] {
        use DeviceCapability::{Button, Keyboard, Pointer, PointerAbsolute, Scroll};
        match self {
            Self::Pointer => &[Pointer, Button, Scroll],
            Self::Absolute => &[PointerAbsolute, Button, Scroll],
            Self::Keyboard => &[Keyboard],
        }
    }
}

struct Offered {
    role: Role,
    device: Device,
    capabilities: BitFlags<DeviceCapability>,
    emulating: bool,
    /// The keys or buttons it holds down.
    down: HashSet<u32>,
    scroll: Option<Scroll>,
}

/// A connection whose client emulates input.
pub(crate) struct EiSender {
    link: Link,
    kinds: Kinds,
    desk: Desk,
    seat: Option<Seat>,
    bound: BitFlags<DeviceCapability>,
    devices: Vec<Offered>,
    /// The syncs to answer once what the client did is done.
    synced: Vec<Synced>,
}

impl EiSender {
    /// A connection that offers devices of `kinds` for `desk`, and the client's end of it.
    ///
    /// # Errors
    /// The socket cannot be made.
    pub(crate) fn open(kinds: Kinds, desk: Desk) -> std::io::Result<(Self, OwnedFd)> {
        let (link, client) = Link::open(ContextType::Sender)?;
        let sender = Self {
            link,
            kinds,
            desk,
            seat: None,
            bound: BitFlags::empty(),
            devices: Vec::new(),
            synced: Vec::new(),
        };
        Ok((sender, client))
    }

    /// Takes in what the client sent: what it did is added to `did`, in order. A client that
    /// waits until it is done hears so at the next [`Self::follow`], after what came of it.
    ///
    /// # Errors
    /// The connection is over; `did` has what came before.
    pub(crate) fn read(&mut self, did: &mut Vec<EiInput>) -> Result<(), EiGone> {
        let mut steps = Vec::new();
        let read = self.link.read(&mut steps);
        for step in steps {
            match step {
                Step::Up(connection) => self.seat = Some(self.offer_seat(&connection)),
                Step::Request(request) => self.request(request, did)?,
                Step::Sync(synced) => self.synced.push(synced),
            }
        }
        read?;
        self.link.flush().map(drop)
    }

    /// Follows the desktop to `desk`: a device whose outputs or keymap changed goes, and a new
    /// one comes. What the old ones held is let go in `did`.
    ///
    /// # Errors
    /// The connection is over.
    pub(crate) fn follow(&mut self, desk: Desk, did: &mut Vec<EiInput>) -> Result<(), EiGone> {
        if self.desk != desk {
            self.change_desk(desk, did);
        } else if self.synced.is_empty() && !self.link.is_behind() {
            return Ok(());
        }
        self.synced.drain(..).for_each(Synced::answer);
        self.link.flush().map(drop)
    }

    /// Whether the client may not have been sent all it was told: [`EiSender::follow`] goes on.
    pub(crate) fn is_behind(&self) -> bool {
        self.link.is_behind()
    }

    fn change_desk(&mut self, desk: Desk, did: &mut Vec<EiInput>) {
        let moved = self.desk.regions != desk.regions;
        let rekeyed = self.desk.keymap != desk.keymap;
        let modified = self.desk.modifiers != desk.modifiers;
        self.desk = desk;
        if moved {
            self.withdraw(Role::Absolute, did);
        }
        if rekeyed {
            self.withdraw(Role::Keyboard, did);
        } else if modified {
            self.tell_modifiers();
        }
        self.offer_devices();
    }

    fn offer_seat(&self, connection: &Connection) -> Seat {
        let mut offered = BitFlags::empty();
        for role in Role::ALL.into_iter().filter(|role| self.allows(*role)) {
            for &capability in role.capabilities() {
                if connection.has_interface(interface(capability)) {
                    offered |= capability;
                }
            }
        }
        connection.add_seat(Some(SEAT), offered)
    }

    fn allows(&self, role: Role) -> bool {
        match role {
            Role::Pointer | Role::Absolute => self.kinds.pointer,
            Role::Keyboard => self.kinds.keyboard,
        }
    }

    fn request(&mut self, request: EisRequest, did: &mut Vec<EiInput>) -> Result<(), EiGone> {
        match request {
            EisRequest::Bind(bind) => self.bind(bind.capabilities, did)?,
            EisRequest::RequestDevice(more) => self.bind(self.bound | more.capabilities, did)?,
            EisRequest::DeviceClosed(closed) => {
                if let Some(role) = self.offered(&closed.device).map(|offered| offered.role) {
                    self.withdraw(role, did);
                    // It comes back when the client binds again, or asks for it.
                    self.bound.remove(role.capabilities()[0]);
                }
            }
            EisRequest::DeviceStartEmulating(start) => {
                if let Some(offered) = self.offered(&start.device) {
                    offered.emulating = true;
                }
            }
            EisRequest::DeviceStopEmulating(stop) => {
                // What it holds stays down: some clients emulate for one press at a time.
                if let Some(offered) = self.offered(&stop.device) {
                    offered.emulating = false;
                }
            }
            other => self.input(&other, did),
        }
        Ok(())
    }

    /// The client wants devices for `capabilities`, and for no others.
    fn bind(
        &mut self,
        capabilities: BitFlags<DeviceCapability>,
        did: &mut Vec<EiInput>,
    ) -> Result<(), EiGone> {
        self.bound = capabilities;
        // One that has other capabilities now is another device.
        for role in Role::ALL {
            let wanted = self.capabilities(role);
            let mut devices = self.devices.iter();
            if devices.any(|o| o.role == role && o.capabilities != wanted) {
                self.withdraw(role, did);
            }
        }
        self.offer_devices();
        // The devices of the next one would have a keymap's descriptor each.
        self.link.flush_all()
    }

    fn input(&mut self, request: &EisRequest, did: &mut Vec<EiInput>) {
        let Some(device) = request.device() else {
            return;
        };
        let regions = std::mem::take(&mut self.desk.regions);
        if let Some(offered) = self.offered(device).filter(|offered| offered.emulating) {
            offered.input(request, &regions, did);
        }
        self.desk.regions = regions;
    }

    fn offered(&mut self, device: &Device) -> Option<&mut Offered> {
        self.devices.iter_mut().find(|o| o.device == *device)
    }

    /// What the device of `role` can do for the client, which binds the first of it if any.
    fn capabilities(&self, role: Role) -> BitFlags<DeviceCapability> {
        let capabilities = role.capabilities();
        if !self.bound.contains(capabilities[0]) {
            return BitFlags::empty();
        }
        let bound = capabilities.iter().copied();
        bound.filter(|c| self.bound.contains(*c)).collect()
    }

    /// Makes the devices the client binds and does not have.
    fn offer_devices(&mut self) {
        let Some(seat) = self.seat.clone() else {
            return;
        };
        for role in Role::ALL {
            let there = self.devices.iter().any(|offered| offered.role == role);
            let capabilities = self.capabilities(role);
            if there || !self.allows(role) || capabilities.is_empty() {
                continue;
            }
            let (name, kind) = (Some(role.name()), DeviceType::Virtual);
            let device = match role {
                Role::Pointer => seat.add_device(name, kind, capabilities, |_| {}),
                Role::Absolute if self.desk.regions.is_empty() => continue,
                Role::Absolute => {
                    seat.add_device(name, kind, capabilities, |device| self.tell_regions(device))
                }
                Role::Keyboard => {
                    let keymap = self.desk.keymap.as_ref();
                    let Some(keymap) = keymap.and_then(EiKeymap::for_a_client) else {
                        continue;
                    };
                    let keyboard =
                        seat.add_device(name, kind, capabilities, |device| keymap.tell(device));
                    self.link.keymap_told(&keyboard);
                    keyboard
                }
            };
            device.resumed();
            self.devices.push(Offered {
                role,
                device,
                capabilities,
                emulating: false,
                down: HashSet::new(),
                scroll: None,
            });
            if role == Role::Keyboard {
                self.tell_modifiers();
            }
        }
    }

    /// Says where the new absolute pointer `device` may be, before it is done.
    fn tell_regions(&self, device: &Device) {
        let (left, top) = origin(&self.desk.regions);
        let version = self
            .link
            .connection()
            .and_then(|c| c.interface_version("ei_device"));
        for region in &self.desk.regions {
            if version >= Some(MAPPING_ID_SINCE) {
                device.device().region_mapping_id(&region.mapping_id);
            }
            let area = region.area;
            device.device().region(
                (area.left() - left).unsigned_abs(),
                (area.top() - top).unsigned_abs(),
                area.width().unsigned_abs(),
                area.height().unsigned_abs(),
                region.scale as f32,
            );
        }
    }

    fn tell_modifiers(&self) {
        let keyboard = self.devices.iter().find(|o| o.role == Role::Keyboard);
        if let (Some(keyboard), Some(connection)) = (keyboard, self.link.connection()) {
            self.desk.modifiers.tell(connection, &keyboard.device);
        }
    }

    /// Takes the device of `role` away, letting go what it holds.
    fn withdraw(&mut self, role: Role, did: &mut Vec<EiInput>) {
        let Some(at) = self.devices.iter().position(|o| o.role == role) else {
            return;
        };
        let offered = self.devices.remove(at);
        did.extend(offered.down.iter().map(|&code| match role {
            Role::Keyboard => EiInput::Key {
                code,
                pressed: false,
            },
            Role::Pointer | Role::Absolute => EiInput::Button {
                code,
                pressed: false,
            },
        }));
        offered.device.remove();
    }
}

impl AsFd for EiSender {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.link.as_fd()
    }
}

impl Offered {
    fn input(&mut self, request: &EisRequest, regions: &[Region], did: &mut Vec<EiInput>) {
        match request {
            EisRequest::KeyboardKey(key) => {
                let pressed = key.state == KeyState::Press;
                if self.changes(key.key, pressed) {
                    let code = key.key;
                    did.push(EiInput::Key { code, pressed });
                }
            }
            EisRequest::Button(button) => {
                let pressed = button.state == ButtonState::Press;
                if self.changes(button.button, pressed) {
                    let code = button.button;
                    did.push(EiInput::Button { code, pressed });
                }
            }
            EisRequest::PointerMotion(motion) => {
                let (dx, dy) = (f64::from(motion.dx), f64::from(motion.dy));
                if dx.is_finite() && dy.is_finite() {
                    did.push(EiInput::Motion { dx, dy });
                }
            }
            EisRequest::PointerMotionAbsolute(motion) => {
                let (left, top) = origin(regions);
                let at = Point::new(
                    f64::from(motion.dx_absolute) + f64::from(left),
                    f64::from(motion.dy_absolute) + f64::from(top),
                );
                // EI leaves a point outside every region without effect.
                if regions.iter().any(|r| r.area.to_f64().contains_point(at)) {
                    did.push(EiInput::MotionAbsolute(at));
                }
            }
            EisRequest::ScrollDelta(delta) => {
                let by = [f64::from(delta.dx), f64::from(delta.dy)];
                if by.iter().all(|v| v.is_finite()) {
                    let smooth = &mut self.scroll.get_or_insert_default().smooth;
                    *smooth = [smooth[0] + by[0], smooth[1] + by[1]];
                }
            }
            EisRequest::ScrollDiscrete(discrete) => {
                let v120 = &mut self.scroll.get_or_insert_default().v120;
                v120[0] = v120[0].saturating_add(discrete.discrete_dx);
                v120[1] = v120[1].saturating_add(discrete.discrete_dy);
            }
            EisRequest::ScrollStop(stop) => self.stop_scroll([stop.x, stop.y]),
            EisRequest::ScrollCancel(stop) => self.stop_scroll([stop.x, stop.y]),
            EisRequest::Frame(_) => did.extend(self.scroll.take().map(EiInput::Scroll)),
            _ => {}
        }
    }

    /// Whether `code` going down or up is a change; one that no device has never is.
    fn changes(&mut self, code: u32, pressed: bool) -> bool {
        if code > LAST_CODE {
            false
        } else if pressed {
            self.down.insert(code)
        } else {
            self.down.remove(&code)
        }
    }

    fn stop_scroll(&mut self, axes: [bool; 2]) {
        let stop = &mut self.scroll.get_or_insert_default().stop;
        *stop = [stop[0] || axes[0], stop[1] || axes[1]];
    }
}

/// The top left corner of the layout of `regions`.
fn origin(regions: &[Region]) -> (i32, i32) {
    let least = |edge: fn(&Region) -> i32| regions.iter().map(edge).min().unwrap_or(0);
    (least(|r| r.area.left()), least(|r| r.area.top()))
}
