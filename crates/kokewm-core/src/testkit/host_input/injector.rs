// SPDX-License-Identifier: GPL-3.0-or-later
//! The e2e input injector (m2-plan 4.11, 6.4; spike X1): a virtual pointer
//! (`zwlr_virtual_pointer_v1`) and a virtual keyboard (`zwp_virtual_keyboard_v1`) on the
//! headless host compositor the harness started, reached only through [`connect`]'s guard.
//!
//! The keyboard gets a `us` keymap as soon as it is created (a key before a keymap is a
//! protocol error), and the host is told the modifiers whenever a key changes them (sway
//! does not derive them from the keys). Pointer positions are the host layout's logical
//! coordinates, sent as absolute motions over the layout's size times 256; a mouse's
//! motion is a relative one. Every helper ends with a `wl_display.sync`: once it returns,
//! the host has handled what it sent.
//!
//! [`connect`]: super::connect

use std::fs::File;
use std::io::{self, Write as _};
use std::os::fd::AsFd as _;
use std::path::Path;
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec};
use rustix::fs::{MemfdFlags, memfd_create};
use rustix::time::{ClockId, clock_gettime};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{BindError, GlobalError, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_pointer::{Axis, AxisSource, ButtonState};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{
    ConnectError, Connection, Dispatch, DispatchError, EventQueue, QueueHandle, delegate_noop,
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

use super::keyboard::{KeymapError, UsKeyboard};
use super::{HostInputError, connect};

/// How long the host may take to answer a `wl_display.sync`.
const SYNC_TIMEOUT: Duration = Duration::from_secs(10);
/// `zwp_virtual_keyboard_v1.keymap`'s format: `wl_keyboard.keymap_format.xkb_v1`.
const XKB_V1: u32 = 1;
/// The evdev code of the left Shift.
const KEY_LEFTSHIFT: u32 = 42;
/// The evdev code of the left button.
const BTN_LEFT: u32 = 0x110;
/// How far a wheel step scrolls, in logical pixels (libinput's default).
const WHEEL_STEP: f64 = 15.0;
/// The positions a drag passes through after its start.
const DRAG_STEPS: u32 = 4;

/// Input could not be injected.
#[derive(Debug, thiserror::Error)]
pub enum InjectError {
    /// The guard refused the host.
    #[error(transparent)]
    Guard(#[from] HostInputError),
    /// The Wayland connection could not be set up.
    #[error("cannot set up the Wayland connection to the host")]
    Connect(#[from] ConnectError),
    /// The host's globals could not be listed.
    #[error("cannot list the host's globals")]
    Globals(#[from] GlobalError),
    /// The host lacks a global the injector needs.
    #[error("the host has no usable global the injector needs")]
    Bind(#[from] BindError),
    /// The connection failed, e.g. on a protocol error the host sent.
    #[error("the Wayland connection to the host failed")]
    Wayland(#[from] WaylandError),
    /// Dispatching the host's events failed.
    #[error("dispatching the host's events failed")]
    Dispatch(#[from] DispatchError),
    /// The host did not answer a `wl_display.sync` in time.
    #[error("the host did not answer within {0:?}")]
    Timeout(Duration),
    /// The keymap could not be compiled.
    #[error(transparent)]
    Keymap(#[from] KeymapError),
    /// The keymap's file could not be made.
    #[error("cannot make the keymap's file")]
    KeymapFile(#[source] io::Error),
    /// No key of the keymap types the character.
    #[error("no key of the us keymap types {0:?}")]
    Untypable(char),
    /// The device was removed ([`HostInjector::remove_keyboard`], say).
    #[error("the virtual {0} was removed")]
    NoDevice(&'static str),
}

/// A virtual pointer and keyboard on the harness's host compositor: see the module
/// documentation. Dropping it closes the connection, which removes the devices.
pub struct HostInjector {
    connection: Connection,
    queue: EventQueue<Replies>,
    replies: Replies,
    seat: WlSeat,
    pointer_manager: ZwlrVirtualPointerManagerV1,
    keyboard_manager: ZwpVirtualKeyboardManagerV1,
    pointer: Option<ZwlrVirtualPointerV1>,
    keyboard: Option<ZwpVirtualKeyboardV1>,
    us: UsKeyboard,
    /// The host layout's logical size.
    layout: (u32, u32),
    /// The time of the latest event, in milliseconds.
    time_ms: u32,
}

impl std::fmt::Debug for HostInjector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostInjector")
            .field("pointer", &self.pointer.is_some())
            .field("keyboard", &self.keyboard.is_some())
            .field("layout", &self.layout)
            .finish_non_exhaustive()
    }
}

/// The answers of the host the injector waits for.
#[derive(Debug, Default)]
struct Replies {
    syncs_sent: u64,
    syncs_done: u64,
}

impl HostInjector {
    /// Connects to the host listening on `socket` through the guard ([`connect`]: the host
    /// must be `host_pid`, with its socket in the harness's `runtime_dir`), creates the
    /// virtual pointer and keyboard on its seat, and hands the keyboard a `us` keymap.
    /// `layout` is the host layout's logical size, which pointer positions are in.
    ///
    /// [`connect`]: super::connect
    pub fn connect(
        socket: &Path,
        runtime_dir: &Path,
        host_pid: u32,
        layout: (u32, u32),
    ) -> Result<Self, InjectError> {
        let stream = connect(socket, runtime_dir, host_pid)?;
        let connection = Connection::from_socket(stream)?;
        let (globals, queue) = registry_queue_init::<Replies>(&connection)?;
        let qh = queue.handle();
        let seat = globals.bind(&qh, 1..=8, ())?;
        let pointer_manager = globals.bind(&qh, 1..=2, ())?;
        let keyboard_manager = globals.bind(&qh, 1..=1, ())?;
        let mut injector = Self {
            connection,
            queue,
            replies: Replies::default(),
            seat,
            pointer_manager,
            keyboard_manager,
            pointer: None,
            keyboard: None,
            us: UsKeyboard::new()?,
            layout,
            time_ms: 0,
        };
        injector.create_pointer();
        injector.create_keyboard()?;
        injector.sync()?;
        Ok(injector)
    }

    /// Creates the virtual keyboard again, with its keymap, after [`Self::remove_keyboard`]:
    /// a keyboard that comes late.
    pub fn add_keyboard(&mut self) -> Result<(), InjectError> {
        if self.keyboard.is_none() {
            self.create_keyboard()?;
        }
        self.sync()
    }

    /// Removes the virtual keyboard, with the keys it holds.
    pub fn remove_keyboard(&mut self) -> Result<(), InjectError> {
        if let Some(keyboard) = self.keyboard.take() {
            keyboard.destroy();
            self.us.reset();
        }
        self.sync()
    }

    /// Creates the virtual pointer again after [`Self::remove_pointer`].
    pub fn add_pointer(&mut self) -> Result<(), InjectError> {
        if self.pointer.is_none() {
            self.create_pointer();
        }
        self.sync()
    }

    /// Removes the virtual pointer.
    pub fn remove_pointer(&mut self) -> Result<(), InjectError> {
        if let Some(pointer) = self.pointer.take() {
            pointer.destroy();
        }
        self.sync()
    }

    /// Presses (or releases) the key of evdev code `key`, telling the host the modifiers
    /// if that changed them.
    pub fn key(&mut self, key: u32, pressed: bool) -> Result<(), InjectError> {
        self.send_key(key, pressed)?;
        self.sync()
    }

    /// Presses `keys` (evdev codes) in order, then releases them the other way round: a
    /// combination such as Super+Q.
    pub fn key_combo(&mut self, keys: &[u32]) -> Result<(), InjectError> {
        for &key in keys {
            self.send_key(key, true)?;
        }
        for &key in keys.iter().rev() {
            self.send_key(key, false)?;
        }
        self.sync()
    }

    /// Types `text` on the `us` layout, holding Shift for the characters that need it; a
    /// line break is Return.
    pub fn type_text(&mut self, text: &str) -> Result<(), InjectError> {
        for c in text.chars() {
            let (key, shift) = self.us.key_for(c).ok_or(InjectError::Untypable(c))?;
            if shift {
                self.send_key(KEY_LEFTSHIFT, true)?;
            }
            self.send_key(key, true)?;
            self.send_key(key, false)?;
            if shift {
                self.send_key(KEY_LEFTSHIFT, false)?;
            }
            // A character at a time, so that a long text never fills the socket's buffer
            // (the flush does not wait for room).
            self.sync()?;
        }
        Ok(())
    }

    /// Moves the pointer to (`x`, `y`) in the host layout's logical coordinates.
    pub fn pointer_at(&mut self, x: f64, y: f64) -> Result<(), InjectError> {
        self.send_motion(x, y)?;
        self.sync()
    }

    /// Moves the pointer by (`dx`, `dy`) logical pixels, as a mouse does: a relative motion,
    /// which the host also tells its clients' relative pointers.
    pub fn pointer_by(&mut self, dx: f64, dy: f64) -> Result<(), InjectError> {
        let time = self.next_time();
        let pointer = self.pointer()?;
        pointer.motion(time, dx, dy);
        pointer.frame();
        self.sync()
    }

    /// Presses (or releases) the pointer's `button` (an evdev code) where it is.
    pub fn button(&mut self, button: u32, pressed: bool) -> Result<(), InjectError> {
        self.send_button(button, pressed)?;
        self.sync()
    }

    /// Moves the pointer to (`x`, `y`) and clicks the left button there.
    pub fn click(&mut self, x: f64, y: f64) -> Result<(), InjectError> {
        self.send_motion(x, y)?;
        self.send_button(BTN_LEFT, true)?;
        self.send_button(BTN_LEFT, false)?;
        self.sync()
    }

    /// Presses `button` at `from`, moves the pointer to `to` in a few steps and releases
    /// it there.
    pub fn drag(
        &mut self,
        button: u32,
        from: (f64, f64),
        to: (f64, f64),
    ) -> Result<(), InjectError> {
        self.send_motion(from.0, from.1)?;
        self.send_button(button, true)?;
        self.sync()?;
        for step in 1..=DRAG_STEPS {
            let along = f64::from(step) / f64::from(DRAG_STEPS);
            let x = from.0 + (to.0 - from.0) * along;
            let y = from.1 + (to.1 - from.1) * along;
            self.send_motion(x, y)?;
            self.sync()?;
        }
        self.send_button(button, false)?;
        self.sync()
    }

    /// Turns the wheel by `steps` (down for positive ones) where the pointer is.
    pub fn wheel(&mut self, steps: i32) -> Result<(), InjectError> {
        let time = self.next_time();
        let pointer = self.pointer()?;
        pointer.axis_source(AxisSource::Wheel);
        pointer.axis_discrete(
            time,
            Axis::VerticalScroll,
            WHEEL_STEP * f64::from(steps),
            steps,
        );
        pointer.frame();
        self.sync()
    }

    /// Waits until the host has handled every request sent so far (`wl_display.sync`), for
    /// up to 10 s.
    pub fn sync(&mut self) -> Result<(), InjectError> {
        self.replies.syncs_sent += 1;
        let token = self.replies.syncs_sent;
        self.connection.display().sync(&self.queue.handle(), token);
        let deadline = monotonic_now() + SYNC_TIMEOUT;
        loop {
            self.queue.flush()?;
            self.queue.dispatch_pending(&mut self.replies)?;
            if self.replies.syncs_done >= token {
                return Ok(());
            }
            let left = deadline.saturating_sub(monotonic_now());
            if left.is_zero() {
                return Err(InjectError::Timeout(SYNC_TIMEOUT));
            }
            if let Some(guard) = self.queue.prepare_read() {
                if !readable(&guard.connection_fd(), left) {
                    continue;
                }
                match guard.read() {
                    Ok(_) => {}
                    Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }

    fn create_pointer(&mut self) {
        let qh = self.queue.handle();
        self.pointer = Some(
            self.pointer_manager
                .create_virtual_pointer(Some(&self.seat), &qh, ()),
        );
    }

    /// Creates the keyboard and hands it the keymap before anything else.
    fn create_keyboard(&mut self) -> Result<(), InjectError> {
        let qh = self.queue.handle();
        let keyboard = self
            .keyboard_manager
            .create_virtual_keyboard(&self.seat, &qh, ());
        let mut keymap = self.us.keymap_text().into_bytes();
        keymap.push(0);
        let file = keymap_file(&keymap).map_err(InjectError::KeymapFile)?;
        let size = u32::try_from(keymap.len()).expect("a keymap is smaller than 4 GiB");
        keyboard.keymap(XKB_V1, file.as_fd(), size);
        self.us.reset();
        self.keyboard = Some(keyboard);
        Ok(())
    }

    fn send_key(&mut self, key: u32, pressed: bool) -> Result<(), InjectError> {
        let time = self.next_time();
        let keyboard = self
            .keyboard
            .as_ref()
            .ok_or(InjectError::NoDevice("keyboard"))?;
        keyboard.key(time, key, u32::from(pressed));
        if let Some(mods) = self.us.key(key, pressed) {
            keyboard.modifiers(mods.depressed, mods.latched, mods.locked, mods.group);
        }
        Ok(())
    }

    fn send_motion(&mut self, x: f64, y: f64) -> Result<(), InjectError> {
        let time = self.next_time();
        let (w, h) = self.layout;
        let pointer = self.pointer()?;
        let fixed = |v: f64| (v * 256.0).round().max(0.0) as u32;
        pointer.motion_absolute(time, fixed(x), fixed(y), w * 256, h * 256);
        pointer.frame();
        Ok(())
    }

    fn send_button(&mut self, button: u32, pressed: bool) -> Result<(), InjectError> {
        let time = self.next_time();
        let state = if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        };
        let pointer = self.pointer()?;
        pointer.button(time, button, state);
        pointer.frame();
        Ok(())
    }

    fn pointer(&self) -> Result<&ZwlrVirtualPointerV1, InjectError> {
        self.pointer
            .as_ref()
            .ok_or(InjectError::NoDevice("pointer"))
    }

    /// A millisecond after the latest event.
    fn next_time(&mut self) -> u32 {
        self.time_ms += 1;
        self.time_ms
    }
}

/// A memfd holding `bytes`, for the host to map.
fn keymap_file(bytes: &[u8]) -> io::Result<File> {
    let fd = memfd_create("kokewm-testkit-keymap", MemfdFlags::CLOEXEC)?;
    let mut file = File::from(fd);
    file.write_all(bytes)?;
    Ok(file)
}

/// The monotonic clock, for the sync's deadline.
fn monotonic_now() -> Duration {
    let now = clock_gettime(ClockId::Monotonic);
    Duration::new(
        u64::try_from(now.tv_sec).unwrap_or(0),
        u32::try_from(now.tv_nsec).unwrap_or(0),
    )
}

/// Whether `fd` becomes readable within `timeout`.
fn readable(fd: &impl rustix::fd::AsFd, timeout: Duration) -> bool {
    let mut fds = [PollFd::new(fd, PollFlags::IN)];
    let timeout = Timespec {
        tv_sec: i64::try_from(timeout.as_secs()).unwrap_or(i64::MAX),
        tv_nsec: i64::from(timeout.subsec_nanos()),
    };
    rustix::event::poll(&mut fds, Some(&timeout)).unwrap_or(0) > 0
}

impl Dispatch<WlRegistry, GlobalListContents> for Replies {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WlCallback, u64> for Replies {
    fn event(
        replies: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        &token: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            replies.syncs_done = replies.syncs_done.max(token);
        }
    }
}

delegate_noop!(Replies: ignore WlSeat);
delegate_noop!(Replies: ignore ZwlrVirtualPointerManagerV1);
delegate_noop!(Replies: ignore ZwlrVirtualPointerV1);
delegate_noop!(Replies: ignore ZwpVirtualKeyboardManagerV1);
delegate_noop!(Replies: ignore ZwpVirtualKeyboardV1);
