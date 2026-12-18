// SPDX-License-Identifier: GPL-3.0-or-later
//! A fake host compositor: a Smithay (wayland-server) server on its own thread that
//! `HostConnection::from_stream` connects to. It follows a script and records every
//! request and commit of its one client.
//!
//! It behaves like wlroots where the nested backend depends on it:
//! - an ack of a serial that is not pending is fatal ("wrong configure serial"), and an ack
//!   discards the older pending configures;
//! - an accepted asynchronous `create` answers `created` with a new `wl_buffer`, a rejected
//!   one `failed`; a rejected `create_immed` is fatal (unless scripted to answer `failed`,
//!   as Hyprland does: [`HostScript::FailImmed`]);
//! - `wl_surface.enter` / `leave` go only to the `wl_output`s the client bound, and removing
//!   an output global sends no `leave` (like Wayfire); a `wl_output` bound at v4 is named
//!   ([`output_name`]); removing the seat global sends no `leave` either
//!   ([`HostScript::RemoveSeat`]);
//! - a frame done completes every callback of the committed state at once;
//! - like sway, a `wl_keyboard` or `wl_pointer` made while the window has that focus gets an
//!   `enter` at once, `wl_keyboard` gets a keymap first, and a wheel sends `axis_value120`
//!   to v8 pointers and `axis_discrete` to older ones; the leave of a focus is sent as often
//!   as it is scripted (sway sends it twice when a device goes);
//! - `wp_presentation` is in CLOCK_MONOTONIC unless configured otherwise, and each feedback
//!   is told once, when scripted: the oldest commit's, or the newest's for the scripts that
//!   say so.

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use calloop::channel::{self, Channel, Sender};
use calloop::generic::Generic;
use calloop::{EventLoop, Interest, LoopHandle, Mode, PostAction, RegistrationToken};
use rustix::fs::{MemfdFlags, memfd_create};
use smithay::reexports::wayland_server::backend::{ClientData, GlobalId};
use smithay::reexports::wayland_server::protocol::wl_buffer::{self, WlBuffer};
use smithay::reexports::wayland_server::protocol::wl_callback::WlCallback;
use smithay::reexports::wayland_server::protocol::wl_compositor::{self, WlCompositor};
use smithay::reexports::wayland_server::protocol::wl_keyboard::{self, WlKeyboard};
use smithay::reexports::wayland_server::protocol::wl_output::{self, WlOutput};
use smithay::reexports::wayland_server::protocol::wl_pointer::{self, WlPointer};
use smithay::reexports::wayland_server::protocol::wl_region::WlRegion;
use smithay::reexports::wayland_server::protocol::wl_seat::{self, WlSeat};
use smithay::reexports::wayland_server::protocol::wl_surface::{self, WlSurface};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, New, Resource,
};
use wayland_protocols::wp::fractional_scale::v1::server::wp_fractional_scale_manager_v1::{
    self, WpFractionalScaleManagerV1,
};
use wayland_protocols::wp::fractional_scale::v1::server::wp_fractional_scale_v1::WpFractionalScaleV1;
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::server::zwp_keyboard_shortcuts_inhibit_manager_v1::{
    self, ZwpKeyboardShortcutsInhibitManagerV1,
};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::server::zwp_keyboard_shortcuts_inhibitor_v1::ZwpKeyboardShortcutsInhibitorV1;
use wayland_protocols::wp::relative_pointer::zv1::server::zwp_relative_pointer_manager_v1::{
    self, ZwpRelativePointerManagerV1,
};
use wayland_protocols::wp::relative_pointer::zv1::server::zwp_relative_pointer_v1::ZwpRelativePointerV1;
use wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_buffer_params_v1::{
    self, ZwpLinuxBufferParamsV1,
};
use wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1::{
    self, ZwpLinuxDmabufFeedbackV1,
};
use wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_v1::{
    self, ZwpLinuxDmabufV1,
};
use wayland_protocols::wp::viewporter::server::wp_viewport::{self, WpViewport};
use wayland_protocols::wp::viewporter::server::wp_viewporter::{self, WpViewporter};
use wayland_protocols::wp::presentation_time::server::wp_presentation::{self, WpPresentation};
use wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::{
    self, WpPresentationFeedback,
};
use wayland_protocols::xdg::decoration::zv1::server::zxdg_decoration_manager_v1::{
    self, ZxdgDecorationManagerV1,
};
use wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::{
    self, ZxdgToplevelDecorationV1,
};
use wayland_protocols::xdg::shell::server::xdg_positioner::XdgPositioner;
use wayland_protocols::xdg::shell::server::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::server::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::server::xdg_wm_base::{self, XdgWmBase};

mod gestures;
use super::client::ReceivedGesture;
use gestures::GestureObjects;

/// The main device the fake host reports in its dmabuf feedback: 226:128
/// (`/dev/dri/renderD128`) as a Linux `dev_t`.
pub const FAKE_MAIN_DEVICE: u64 = (226 << 8) | 128;
/// The device of the fake host's other tranche: 226:129.
pub const FAKE_OTHER_DEVICE: u64 = (226 << 8) | 129;

/// The `wl_output.name` the fake host sends for the output tagged `tag`.
pub fn output_name(tag: u32) -> String {
    format!("FAKE-{tag}")
}

const DRM_FORMAT_XRGB8888: u32 = u32::from_le_bytes(*b"XR24");
const DRM_FORMAT_ARGB8888: u32 = u32::from_le_bytes(*b"AR24");
const DRM_FORMAT_ABGR8888: u32 = u32::from_le_bytes(*b"AB24");
const DRM_FORMAT_MOD_LINEAR: u64 = 0;
const DRM_FORMAT_MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;
const I915_FORMAT_MOD_X_TILED: u64 = 0x0100_0000_0000_0001;
const I915_FORMAT_MOD_4_TILED: u64 = 0x0100_0000_0000_0009;
const I915_FORMAT_MOD_4_TILED_DG2_RC_CCS: u64 = 0x0100_0000_0000_000a;
const I915_FORMAT_MOD_4_TILED_DG2_MC_CCS: u64 = 0x0100_0000_0000_000b;
const I915_FORMAT_MOD_4_TILED_DG2_RC_CCS_CC: u64 = 0x0100_0000_0000_000c;

/// What the fake host offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeHostConfig {
    /// Advertise `wp_fractional_scale_manager_v1`.
    pub fractional_scale: bool,
    /// Advertise `wp_viewporter`.
    pub viewporter: bool,
    /// Advertise `zxdg_decoration_manager_v1`.
    pub decoration: bool,
    /// The (fourcc, modifier) pairs of the main-device tranche.
    pub formats: Vec<(u32, u64)>,
    /// The pairs of a tranche that targets [`FAKE_OTHER_DEVICE`], sent before the
    /// main-device tranche.
    pub other_device_formats: Vec<(u32, u64)>,
    /// Advertise `wl_seat` at this version (none without).
    pub seat_version: Option<u32>,
    /// The seat has a pointer at start ([`HostScript::SeatCapabilities`] changes it).
    pub seat_pointer: bool,
    /// The seat has a keyboard at start.
    pub seat_keyboard: bool,
    /// Advertise `zwp_keyboard_shortcuts_inhibit_manager_v1`.
    pub shortcuts_inhibit: bool,
    /// Advertise `zwp_relative_pointer_manager_v1`.
    pub relative_pointer: bool,
    /// The version of `zwp_pointer_gestures_v1` to advertise, if any.
    pub gestures_version: Option<u32>,
    /// Advertise `wp_presentation` with this `clock_id` (1 is CLOCK_MONOTONIC, wlroots').
    pub presentation_clock: Option<u32>,
}

impl Default for FakeHostConfig {
    /// Every global (`wp_presentation` in CLOCK_MONOTONIC), and the XR24 / AR24 modifiers of
    /// this machine's Wayfire (LINEAR, X_TILED, 4_TILED, RC_CCS, MC_CCS, RC_CCS_CC) plus
    /// INVALID for the main device; AB24 LINEAR only for the other device. The seat is v9
    /// with a pointer and a keyboard.
    fn default() -> Self {
        let modifiers = [
            DRM_FORMAT_MOD_LINEAR,
            I915_FORMAT_MOD_X_TILED,
            I915_FORMAT_MOD_4_TILED,
            I915_FORMAT_MOD_4_TILED_DG2_RC_CCS,
            I915_FORMAT_MOD_4_TILED_DG2_MC_CCS,
            I915_FORMAT_MOD_4_TILED_DG2_RC_CCS_CC,
            DRM_FORMAT_MOD_INVALID,
        ];
        let formats = [DRM_FORMAT_XRGB8888, DRM_FORMAT_ARGB8888]
            .into_iter()
            .flat_map(|f| modifiers.map(|m| (f, m)))
            .collect();
        Self {
            fractional_scale: true,
            viewporter: true,
            decoration: true,
            formats,
            other_device_formats: vec![(DRM_FORMAT_ABGR8888, DRM_FORMAT_MOD_LINEAR)],
            seat_version: Some(9),
            seat_pointer: true,
            seat_keyboard: true,
            shortcuts_inhibit: true,
            relative_pointer: true,
            gestures_version: Some(3),
            presentation_clock: Some(1),
        }
    }
}

/// A step of the host's script. Outputs are named by tags: the host starts with output 0,
/// and [`HostScript::AddOutput`] adds more.
#[derive(Clone, Debug, PartialEq)]
pub enum HostScript {
    /// Sends a toplevel configure of this logical size (0 lets the client choose), then the
    /// `xdg_surface.configure` with a new serial.
    Configure {
        /// The width.
        width: i32,
        /// The height.
        height: i32,
    },
    /// Like [`HostScript::Configure`], with these `xdg_toplevel` states (wire values).
    ConfigureWithStates {
        /// The width.
        width: i32,
        /// The height.
        height: i32,
        /// The states, e.g. 4 for activated.
        states: Vec<u32>,
    },
    /// Sends `wp_fractional_scale_v1.preferred_scale` (scale × 120).
    PreferredScale(u32),
    /// Completes every frame callback of the committed state, all at once.
    FrameDone,
    /// Releases the buffer attached by the `nth` (0-based) commit.
    ReleaseCommitted(usize),
    /// Sends `xdg_toplevel.close`.
    Close,
    /// Fails asynchronous `create` requests with this modifier, and kills the client on a
    /// `create_immed` with it.
    RejectModifier(u64),
    /// Answers a `create_immed` with this modifier with `failed` and an invalid `wl_buffer`
    /// instead of a protocol error, as linux-dmabuf allows (and Hyprland does).
    FailImmed(u64),
    /// Sends `wl_surface.enter` for the output tagged so, to each `wl_output` the client
    /// bound for it (none if it bound none).
    Enter(u32),
    /// Sends `wl_surface.leave` for the output tagged so, like [`HostScript::Enter`].
    Leave(u32),
    /// Adds a `wl_output` global tagged so.
    AddOutput(u32),
    /// Removes the `wl_output` global tagged so, without sending leave (like Wayfire). The
    /// global stays bindable, like wlroots' delayed global destruction.
    RemoveOutput(u32),
    /// Sends `xdg_wm_base.ping`.
    Ping,
    /// Removes the `wl_seat` global, without sending leave (unlike wlroots). The global
    /// stays bindable, like [`HostScript::RemoveOutput`].
    RemoveSeat,
    /// Sets the seat's capabilities and sends them to each bound `wl_seat`.
    SeatCapabilities {
        /// The seat has a pointer.
        pointer: bool,
        /// The seat has a keyboard.
        keyboard: bool,
    },
    /// Gives the window the keyboard focus with these keys (evdev codes) held: `enter`,
    /// then `modifiers`, to each `wl_keyboard`; one made later gets them too.
    KeyboardEnter(Vec<u32>),
    /// Takes the keyboard focus away: `leave` for the window to each `wl_keyboard`, whether
    /// the window had the focus or not.
    KeyboardLeave,
    /// Sends `wl_keyboard.key` to each `wl_keyboard`.
    Key {
        /// The time in milliseconds.
        time: u32,
        /// The evdev code.
        key: u32,
        /// Pressed or released.
        pressed: bool,
    },
    /// Gives the window the pointer focus at this surface position: `enter` and `frame` to
    /// each `wl_pointer`; one made later gets them too.
    PointerEnter {
        /// The surface-local x.
        x: f64,
        /// The surface-local y.
        y: f64,
    },
    /// Takes the pointer focus away: `leave` and `frame` to each `wl_pointer`, whether the
    /// window had the focus or not.
    PointerLeave,
    /// A step of a pointer gesture on the window.
    Gesture {
        /// Host time in milliseconds.
        time: u32,
        /// The step in surface coordinates.
        step: ReceivedGesture,
    },
    /// One finger scroll frame, horizontal axis first.
    FingerScroll {
        /// Host time in milliseconds.
        time: u32,
        /// Logical pixels.
        value: [f64; 2],
        /// Physical motion opposes the reported motion.
        inverted: [bool; 2],
    },
    /// Sends `motion` and `frame` to each `wl_pointer`.
    Motion {
        /// The time in milliseconds.
        time: u32,
        /// The surface-local x.
        x: f64,
        /// The surface-local y.
        y: f64,
    },
    /// Sends `relative_motion` to each `zwp_relative_pointer_v1`, then `frame` to each
    /// `wl_pointer`, as sway does before its `motion`.
    RelativeMotion {
        /// The time in microseconds.
        time_us: u64,
        /// The accelerated motion, across.
        dx: f64,
        /// The accelerated motion, down.
        dy: f64,
        /// The device's motion, across.
        dx_unaccel: f64,
        /// The device's motion, down.
        dy_unaccel: f64,
    },
    /// Sends `button` and `frame` to each `wl_pointer`.
    Button {
        /// The time in milliseconds.
        time: u32,
        /// The evdev code.
        button: u32,
        /// Pressed or released.
        pressed: bool,
    },
    /// A wheel turned by these detents, as sway sends it to each `wl_pointer`: in one frame,
    /// `axis_source(wheel)`, then per turned axis `axis_value120` (v8) or `axis_discrete`
    /// (v5 to v7) and an `axis` of 15 per detent.
    Wheel {
        /// The time in milliseconds.
        time: u32,
        /// Detents on the horizontal axis.
        horizontal: i32,
        /// Detents on the vertical axis.
        vertical: i32,
    },
    /// Sends `presented` to the presentation feedback of the oldest commit not told yet.
    PresentFeedback {
        /// The time, in the presentation clock.
        time: Duration,
        /// The refresh in nanoseconds (0: unknown).
        refresh_ns: u32,
        /// The refresh counter.
        seq: u64,
        /// The `kind` flags.
        flags: u32,
    },
    /// Sends `presented` to the presentation feedback of the newest commit not told yet,
    /// before the older ones: as a host that stopped telling of the older commits.
    PresentNewestFeedback {
        /// The time, in the presentation clock.
        time: Duration,
        /// The refresh in nanoseconds (0: unknown).
        refresh_ns: u32,
        /// The refresh counter.
        seq: u64,
        /// The `kind` flags.
        flags: u32,
    },
    /// Sends `discarded` to the presentation feedback of the oldest commit not told yet.
    DiscardFeedback,
    /// Sends `discarded` to the presentation feedback of the newest commit not told yet,
    /// before the older ones: as a host does when a later commit superseded it before it
    /// was sampled, while an older commit it sampled waits for its flip.
    DiscardNewestFeedback,
    /// Stops reading the client until the host is dropped, like a host stopped in a
    /// debugger: the connection stays open, and nothing the client sends is answered.
    Stall,
}

/// One commit of the client's toplevel surface, as the host saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitRecord {
    /// The attached buffer (its protocol id), if any.
    pub buffer: Option<u32>,
    /// The `damage_buffer` rectangles (x, y, width, height).
    pub damage: Vec<(i32, i32, i32, i32)>,
    /// The viewport destination set since the previous commit.
    pub viewport_dst: Option<(i32, i32)>,
    /// The configure serial acked since the previous commit.
    pub acked_serial: Option<u32>,
    /// A frame callback was requested since the previous commit.
    pub frame_requested: bool,
}

/// A `wl_pointer.set_cursor` of the client, as the host saw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostCursorRequest {
    /// The serial is the one of the pointer's latest `enter`.
    pub at_enter: bool,
    /// Without a surface: the host's cursor is hidden over the client's surfaces.
    pub hidden: bool,
}

/// The running fake host. Dropping it stops the server thread, which closes the client's
/// connection.
#[derive(Debug)]
pub struct FakeWaylandHost {
    commands: Option<Sender<Command>>,
    thread: Option<JoinHandle<()>>,
}

impl FakeWaylandHost {
    /// Starts a host with [`FakeHostConfig::default`] and returns the client end of its
    /// connection.
    pub fn spawn() -> (Self, UnixStream) {
        Self::spawn_with(FakeHostConfig::default())
    }

    /// Starts a host offering `config` and returns the client end of its connection.
    ///
    /// # Panics
    /// If the socket pair or the server thread cannot be created.
    pub fn spawn_with(config: FakeHostConfig) -> (Self, UnixStream) {
        let (server_end, client_end) = UnixStream::pair().expect("a socket pair for the host");
        let (commands, channel) = channel::channel();
        let thread = std::thread::Builder::new()
            .name("fake-wl-host".into())
            .spawn(move || serve(server_end, config, channel))
            .expect("the fake host thread");
        let host = Self {
            commands: Some(commands),
            thread: Some(thread),
        };
        (host, client_end)
    }

    /// Runs a script step on the host thread; returns once its events are sent.
    pub fn script(&self, step: HostScript) {
        self.ask(|reply| Command::Script(step, reply));
    }

    /// The commits of the toplevel surface so far.
    pub fn commits(&self) -> Vec<CommitRecord> {
        self.ask(Command::Commits)
    }

    /// The client's requests so far, in order, as `interface.request`; global binds are
    /// `bind interface`.
    pub fn requests(&self) -> Vec<String> {
        self.ask(Command::Requests)
    }

    /// The decoration mode the client last set (`zxdg_toplevel_decoration_v1.set_mode`).
    pub fn decoration_mode(&self) -> Option<zxdg_toplevel_decoration_v1::Mode> {
        self.ask(Command::DecorationMode)
    }

    /// The version the client last bound `wl_seat` at.
    pub fn seat_version(&self) -> Option<u32> {
        self.ask(Command::SeatVersion)
    }

    /// The client's `wl_pointer.set_cursor` requests so far, in order.
    pub fn cursor_requests(&self) -> Vec<HostCursorRequest> {
        self.ask(Command::CursorRequests)
    }

    fn ask<T>(&self, command: impl FnOnce(mpsc::Sender<T>) -> Command) -> T {
        let (reply, answer) = mpsc::channel();
        self.commands
            .as_ref()
            .expect("the host runs until dropped")
            .send(command(reply))
            .expect("the fake host thread is alive");
        answer.recv().expect("the fake host thread answers")
    }
}

impl Drop for FakeWaylandHost {
    fn drop(&mut self) {
        drop(self.commands.take());
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
            && !std::thread::panicking()
        {
            panic!("the fake host thread panicked");
        }
    }
}

#[derive(Debug)]
enum Command {
    Script(HostScript, mpsc::Sender<()>),
    Commits(mpsc::Sender<Vec<CommitRecord>>),
    Requests(mpsc::Sender<Vec<String>>),
    DecorationMode(mpsc::Sender<Option<zxdg_toplevel_decoration_v1::Mode>>),
    SeatVersion(mpsc::Sender<Option<u32>>),
    CursorRequests(mpsc::Sender<Vec<HostCursorRequest>>),
}

struct Server {
    display: Display<Host>,
    host: Host,
    /// The loop's handle and its source of the client's requests, which a stall disables.
    handle: LoopHandle<'static, Server>,
    client_source: RegistrationToken,
    stopped: bool,
}

fn serve(stream: UnixStream, config: FakeHostConfig, commands: Channel<Command>) {
    let mut event_loop: EventLoop<'static, Server> =
        EventLoop::try_new().expect("the fake host event loop");
    let mut display: Display<Host> = Display::new().expect("the fake host display");
    let dh = display.handle();
    let mut host = Host::new(dh.clone(), config);
    host.advertise_globals();
    display
        .handle()
        .insert_client(stream, Arc::new(FakeClient))
        .expect("the client connection");
    let poll_fd = display
        .backend()
        .poll_fd()
        .try_clone_to_owned()
        .expect("a duplicate of the display's poll fd");

    let handle = event_loop.handle();
    let client_source = handle
        .insert_source(
            Generic::new(poll_fd, Interest::READ, Mode::Level),
            |_, _, server: &mut Server| {
                // A killed or disconnected client is not an error of the host.
                let _ = server.display.dispatch_clients(&mut server.host);
                Ok(PostAction::Continue)
            },
        )
        .expect("the display source");
    handle
        .insert_source(commands, |event, _, server: &mut Server| match event {
            channel::Event::Msg(command) => server.run(command),
            channel::Event::Closed => server.stopped = true,
        })
        .expect("the command source");

    let mut server = Server {
        display,
        host,
        handle,
        client_source,
        stopped: false,
    };
    while !server.stopped {
        event_loop
            .dispatch(None, &mut server)
            .expect("the fake host event loop");
        let _ = server.display.flush_clients();
    }
}

impl Server {
    fn run(&mut self, command: Command) {
        match command {
            Command::Script(HostScript::Stall, reply) => {
                self.handle
                    .disable(&self.client_source)
                    .expect("the client's source can be disabled");
                let _ = reply.send(());
            }
            Command::Script(step, reply) => {
                self.host.play(step);
                let _ = self.display.flush_clients();
                let _ = reply.send(());
            }
            Command::Commits(reply) => {
                let _ = reply.send(self.host.commits.clone());
            }
            Command::Requests(reply) => {
                let _ = reply.send(self.host.requests.clone());
            }
            Command::DecorationMode(reply) => {
                let _ = reply.send(self.host.decoration_mode);
            }
            Command::SeatVersion(reply) => {
                let _ = reply.send(self.host.seat.bound_version);
            }
            Command::CursorRequests(reply) => {
                let _ = reply.send(self.host.seat.cursor_requests.clone());
            }
        }
    }
}

struct FakeClient;

impl ClientData for FakeClient {}

/// The fake host's state (the `D` of its dispatch).
struct Host {
    dh: DisplayHandle,
    config: FakeHostConfig,
    rejected: Vec<u64>,
    failed_immed: Vec<u64>,
    requests: Vec<String>,
    commits: Vec<CommitRecord>,
    decoration_mode: Option<zxdg_toplevel_decoration_v1::Mode>,
    outputs: HashMap<u32, FakeOutput>,
    buffers: HashMap<u32, WlBuffer>,
    wm_base: Option<XdgWmBase>,
    window: Window,
    seat: FakeSeat,
    next_serial: u32,
}

/// The seat: its capabilities, the client's devices and the window's focus.
#[derive(Default)]
struct FakeSeat {
    pointer: bool,
    keyboard: bool,
    seats: Vec<WlSeat>,
    pointers: Vec<WlPointer>,
    relative_pointers: Vec<ZwpRelativePointerV1>,
    gestures: GestureObjects,
    keyboards: Vec<WlKeyboard>,
    /// The keys held while the window has the keyboard focus.
    keyboard_focus: Option<Vec<u32>>,
    /// Where the pointer is on the window while the window has the pointer focus.
    pointer_focus: Option<(f64, f64)>,
    /// The serial of the latest pointer `enter`.
    pointer_enter_serial: Option<u32>,
    cursor_requests: Vec<HostCursorRequest>,
    bound_version: Option<u32>,
    global: Option<GlobalId>,
}

impl FakeSeat {
    fn capabilities(&self) -> wl_seat::Capability {
        let mut caps = wl_seat::Capability::empty();
        caps.set(wl_seat::Capability::Pointer, self.pointer);
        caps.set(wl_seat::Capability::Keyboard, self.keyboard);
        caps
    }

    fn pointers(&self) -> impl Iterator<Item = &WlPointer> {
        self.pointers.iter().filter(|p| p.is_alive())
    }

    fn keyboards(&self) -> impl Iterator<Item = &WlKeyboard> {
        self.keyboards.iter().filter(|k| k.is_alive())
    }
}

/// Ends a pointer's frame (`wl_pointer.frame` is v5).
fn pointer_frame(pointer: &WlPointer) {
    if pointer.version() >= 5 {
        pointer.frame();
    }
}

struct FakeOutput {
    global: GlobalId,
    bound: Vec<WlOutput>,
}

/// The client's toplevel surface: the last surface given the xdg_surface role.
#[derive(Default)]
struct Window {
    surface: Option<WlSurface>,
    xdg_surface: Option<XdgSurface>,
    toplevel: Option<XdgToplevel>,
    fractional: Option<WpFractionalScaleV1>,
    pending: PendingCommit,
    committed_frames: Vec<WlCallback>,
    /// The presentation feedback of the commits made and not told yet, oldest first.
    committed_feedback: VecDeque<WpPresentationFeedback>,
    configures: Vec<u32>,
}

#[derive(Default)]
struct PendingCommit {
    buffer: Option<u32>,
    damage: Vec<(i32, i32, i32, i32)>,
    viewport_dst: Option<(i32, i32)>,
    acked_serial: Option<u32>,
    frames: Vec<WlCallback>,
    feedback: Vec<WpPresentationFeedback>,
}

impl Host {
    fn new(dh: DisplayHandle, config: FakeHostConfig) -> Self {
        Self {
            dh,
            rejected: Vec::new(),
            failed_immed: Vec::new(),
            requests: Vec::new(),
            commits: Vec::new(),
            decoration_mode: None,
            outputs: HashMap::new(),
            buffers: HashMap::new(),
            wm_base: None,
            window: Window::default(),
            seat: FakeSeat {
                pointer: config.seat_pointer,
                keyboard: config.seat_keyboard,
                ..FakeSeat::default()
            },
            next_serial: 1,
            config,
        }
    }

    fn advertise_globals(&mut self) {
        let dh = self.dh.clone();
        dh.create_global::<Self, WlCompositor, ()>(6, ());
        dh.create_global::<Self, XdgWmBase, ()>(6, ());
        dh.create_global::<Self, ZwpLinuxDmabufV1, ()>(5, ());
        if self.config.fractional_scale {
            dh.create_global::<Self, WpFractionalScaleManagerV1, ()>(1, ());
        }
        if self.config.viewporter {
            dh.create_global::<Self, WpViewporter, ()>(1, ());
        }
        if self.config.decoration {
            dh.create_global::<Self, ZxdgDecorationManagerV1, ()>(1, ());
        }
        if let Some(version) = self.config.seat_version {
            self.seat.global = Some(dh.create_global::<Self, WlSeat, ()>(version, ()));
        }
        if self.config.shortcuts_inhibit {
            dh.create_global::<Self, ZwpKeyboardShortcutsInhibitManagerV1, ()>(1, ());
        }
        if self.config.presentation_clock.is_some() {
            dh.create_global::<Self, WpPresentation, ()>(1, ());
        }
        if self.config.relative_pointer {
            dh.create_global::<Self, ZwpRelativePointerManagerV1, ()>(1, ());
        }
        if let Some(version) = self.config.gestures_version {
            gestures::advertise(&dh, version);
        }
        self.add_output(0);
    }

    fn serial(&mut self) -> u32 {
        let serial = self.next_serial;
        self.next_serial += 1;
        serial
    }

    fn log<R: Resource>(&mut self, opcode: u16) {
        let interface = R::interface();
        let request = interface
            .requests
            .get(usize::from(opcode))
            .map_or("?", |r| r.name);
        self.requests.push(format!("{}.{request}", interface.name));
    }

    fn play(&mut self, step: HostScript) {
        match step {
            HostScript::Configure { width, height } => self.configure(width, height, &[]),
            HostScript::ConfigureWithStates {
                width,
                height,
                states,
            } => self.configure(width, height, &states),
            HostScript::PreferredScale(scale) => {
                if let Some(fractional) = &self.window.fractional {
                    fractional.preferred_scale(scale);
                }
            }
            HostScript::PresentFeedback {
                time,
                refresh_ns,
                seq,
                flags,
            } => {
                if let Some(feedback) = self.window.committed_feedback.pop_front() {
                    presented(&feedback, time, refresh_ns, seq, flags);
                }
            }
            HostScript::PresentNewestFeedback {
                time,
                refresh_ns,
                seq,
                flags,
            } => {
                if let Some(feedback) = self.window.committed_feedback.pop_back() {
                    presented(&feedback, time, refresh_ns, seq, flags);
                }
            }
            HostScript::DiscardFeedback => {
                if let Some(feedback) = self.window.committed_feedback.pop_front() {
                    feedback.discarded();
                }
            }
            HostScript::DiscardNewestFeedback => {
                if let Some(feedback) = self.window.committed_feedback.pop_back() {
                    feedback.discarded();
                }
            }
            HostScript::Stall => unreachable!("the server stalls, not the protocol state"),
            HostScript::FrameDone => {
                for callback in self.window.committed_frames.drain(..) {
                    callback.done(0);
                }
            }
            HostScript::ReleaseCommitted(nth) => {
                let buffer = self.commits.get(nth).and_then(|c| c.buffer);
                if let Some(buffer) = buffer.and_then(|id| self.buffers.get(&id)) {
                    buffer.release();
                }
            }
            HostScript::Close => {
                if let Some(toplevel) = &self.window.toplevel {
                    toplevel.close();
                }
            }
            HostScript::RejectModifier(modifier) => self.rejected.push(modifier),
            HostScript::FailImmed(modifier) => self.failed_immed.push(modifier),
            HostScript::Enter(tag) => self.for_bound_output(tag, WlSurface::enter),
            HostScript::Leave(tag) => self.for_bound_output(tag, WlSurface::leave),
            HostScript::AddOutput(tag) => self.add_output(tag),
            HostScript::RemoveOutput(tag) => {
                // Like wlroots' wlr_global_destroy_safe: announce the removal but keep the
                // global bindable, so that a bind racing the removal is no protocol error.
                if let Some(output) = self.outputs.remove(&tag) {
                    self.dh.disable_global::<Self>(output.global);
                }
            }
            HostScript::Ping => {
                if let Some(wm_base) = self.wm_base.clone() {
                    wm_base.ping(self.serial());
                }
            }
            HostScript::RemoveSeat => {
                if let Some(global) = self.seat.global.take() {
                    self.dh.disable_global::<Self>(global);
                }
            }
            HostScript::SeatCapabilities { pointer, keyboard } => {
                self.seat.pointer = pointer;
                self.seat.keyboard = keyboard;
                let caps = self.seat.capabilities();
                for seat in self.seat.seats.iter().filter(|s| s.is_alive()) {
                    seat.capabilities(caps);
                }
            }
            HostScript::KeyboardEnter(keys) => {
                self.seat.keyboard_focus = Some(keys);
                let keyboards: Vec<WlKeyboard> = self.seat.keyboards().cloned().collect();
                for keyboard in &keyboards {
                    self.keyboard_enter(keyboard);
                }
            }
            HostScript::KeyboardLeave => {
                self.seat.keyboard_focus = None;
                let Some(surface) = self.window.surface.clone() else {
                    return;
                };
                let keyboards: Vec<WlKeyboard> = self.seat.keyboards().cloned().collect();
                for keyboard in &keyboards {
                    keyboard.leave(self.serial(), &surface);
                }
            }
            HostScript::Key { time, key, pressed } => {
                let state = if pressed {
                    wl_keyboard::KeyState::Pressed
                } else {
                    wl_keyboard::KeyState::Released
                };
                let keyboards: Vec<WlKeyboard> = self.seat.keyboards().cloned().collect();
                for keyboard in &keyboards {
                    keyboard.key(self.serial(), time, key, state);
                }
            }
            HostScript::Gesture { time, step } => {
                let serial = self.serial();
                if let Some(surface) = &self.window.surface {
                    self.seat.gestures.send(surface, serial, time, step);
                }
            }
            HostScript::FingerScroll {
                time,
                value,
                inverted,
            } => {
                use wl_pointer::Axis::{HorizontalScroll, VerticalScroll};
                use wl_pointer::AxisRelativeDirection::{Identical, Inverted};
                for pointer in self.seat.pointers() {
                    if pointer.version() >= 5 {
                        pointer.axis_source(wl_pointer::AxisSource::Finger);
                    }
                    for (i, axis) in [HorizontalScroll, VerticalScroll].into_iter().enumerate() {
                        if value[i] == 0.0 {
                            continue;
                        }
                        if pointer.version() >= 9 {
                            pointer.axis_relative_direction(
                                axis,
                                if inverted[i] { Inverted } else { Identical },
                            );
                        }
                        pointer.axis(time, axis, value[i]);
                    }
                    pointer_frame(pointer);
                }
            }
            HostScript::PointerEnter { x, y } => {
                self.seat.pointer_focus = Some((x, y));
                let pointers: Vec<WlPointer> = self.seat.pointers().cloned().collect();
                for pointer in &pointers {
                    self.pointer_enter(pointer);
                }
            }
            HostScript::PointerLeave => {
                self.seat.pointer_focus = None;
                let Some(surface) = self.window.surface.clone() else {
                    return;
                };
                let pointers: Vec<WlPointer> = self.seat.pointers().cloned().collect();
                for pointer in &pointers {
                    pointer.leave(self.serial(), &surface);
                    pointer_frame(pointer);
                }
            }
            HostScript::RelativeMotion {
                time_us,
                dx,
                dy,
                dx_unaccel,
                dy_unaccel,
            } => {
                let (hi, lo) = ((time_us >> 32) as u32, time_us as u32);
                for relative in self.seat.relative_pointers.iter().filter(|r| r.is_alive()) {
                    relative.relative_motion(hi, lo, dx, dy, dx_unaccel, dy_unaccel);
                }
                for pointer in self.seat.pointers() {
                    pointer_frame(pointer);
                }
            }
            HostScript::Motion { time, x, y } => {
                for pointer in self.seat.pointers() {
                    pointer.motion(time, x, y);
                    pointer_frame(pointer);
                }
            }
            HostScript::Button {
                time,
                button,
                pressed,
            } => {
                let state = if pressed {
                    wl_pointer::ButtonState::Pressed
                } else {
                    wl_pointer::ButtonState::Released
                };
                let pointers: Vec<WlPointer> = self.seat.pointers().cloned().collect();
                for pointer in &pointers {
                    pointer.button(self.serial(), time, button, state);
                    pointer_frame(pointer);
                }
            }
            HostScript::Wheel {
                time,
                horizontal,
                vertical,
            } => {
                let axes = [
                    (wl_pointer::Axis::HorizontalScroll, horizontal),
                    (wl_pointer::Axis::VerticalScroll, vertical),
                ];
                for pointer in self.seat.pointers() {
                    if pointer.version() >= 5 {
                        pointer.axis_source(wl_pointer::AxisSource::Wheel);
                    }
                    for (axis, detents) in axes.into_iter().filter(|(_, d)| *d != 0) {
                        if pointer.version() >= 8 {
                            pointer.axis_value120(axis, detents * 120);
                        } else if pointer.version() >= 5 {
                            pointer.axis_discrete(axis, detents);
                        }
                        pointer.axis(time, axis, f64::from(detents * 15));
                    }
                    pointer_frame(pointer);
                }
            }
        }
    }

    /// The window's keyboard focus reaches `keyboard`, if the window has it: `enter` with
    /// the held keys, then `modifiers` (none: kokeWM reads only the keys).
    fn keyboard_enter(&mut self, keyboard: &WlKeyboard) {
        let (Some(surface), Some(keys)) = (
            self.window.surface.clone(),
            self.seat.keyboard_focus.clone(),
        ) else {
            return;
        };
        let keys = keys.iter().flat_map(|k| k.to_ne_bytes()).collect();
        keyboard.enter(self.serial(), &surface, keys);
        keyboard.modifiers(self.serial(), 0, 0, 0, 0);
    }

    /// The window's pointer focus reaches `pointer`, if the window has it.
    fn pointer_enter(&mut self, pointer: &WlPointer) {
        let (Some(surface), Some((x, y))) = (self.window.surface.clone(), self.seat.pointer_focus)
        else {
            return;
        };
        let serial = self.serial();
        self.seat.pointer_enter_serial = Some(serial);
        pointer.enter(serial, &surface, x, y);
        pointer_frame(pointer);
    }

    fn configure(&mut self, width: i32, height: i32, states: &[u32]) {
        let (Some(xdg_surface), Some(toplevel)) = (&self.window.xdg_surface, &self.window.toplevel)
        else {
            return;
        };
        let serial = self.next_serial;
        self.next_serial += 1;
        let states = states.iter().flat_map(|s| s.to_ne_bytes()).collect();
        toplevel.configure(width, height, states);
        xdg_surface.configure(serial);
        self.window.configures.push(serial);
    }

    fn for_bound_output(&self, tag: u32, send: fn(&WlSurface, &WlOutput)) {
        let (Some(surface), Some(output)) = (&self.window.surface, self.outputs.get(&tag)) else {
            return;
        };
        for bound in output.bound.iter().filter(|o| o.is_alive()) {
            send(surface, bound);
        }
    }

    fn add_output(&mut self, tag: u32) {
        let global = self.dh.create_global::<Self, WlOutput, u32>(4, tag);
        self.outputs.insert(
            tag,
            FakeOutput {
                global,
                bound: Vec::new(),
            },
        );
    }

    /// wlroots' `xdg_surface_handle_ack_configure`: an unknown serial is fatal, and the
    /// acked serial discards every older pending configure.
    fn ack_configure(&mut self, xdg_surface: &XdgSurface, serial: u32) {
        let Some(at) = self.window.configures.iter().position(|&s| s == serial) else {
            xdg_surface.post_error(
                xdg_wm_base::Error::InvalidSurfaceState,
                format!("wrong configure serial: {serial}"),
            );
            return;
        };
        self.window.configures.drain(..=at);
        self.window.pending.acked_serial = Some(serial);
    }

    fn commit(&mut self, surface: &WlSurface) {
        if self.window.surface.as_ref() != Some(surface) {
            return;
        }
        let pending = std::mem::take(&mut self.window.pending);
        self.commits.push(CommitRecord {
            buffer: pending.buffer,
            damage: pending.damage,
            viewport_dst: pending.viewport_dst,
            acked_serial: pending.acked_serial,
            frame_requested: !pending.frames.is_empty(),
        });
        self.window.committed_frames.extend(pending.frames);
        self.window.committed_feedback.extend(pending.feedback);
    }

    /// Sends the table of the other-device pairs, then the main-device pairs, and a
    /// tranche for each.
    fn send_default_feedback(&self, feedback: &ZwpLinuxDmabufFeedbackV1) {
        let (other, main) = (&self.config.other_device_formats, &self.config.formats);
        let table: Vec<u8> = other
            .iter()
            .chain(main)
            .flat_map(|&(fourcc, modifier)| {
                let mut entry = [0u8; 16];
                entry[..4].copy_from_slice(&fourcc.to_ne_bytes());
                entry[8..].copy_from_slice(&modifier.to_ne_bytes());
                entry
            })
            .collect();
        let fd = memfd("fake-host-format-table", &table);
        let size = u32::try_from(table.len()).expect("a small format table");
        feedback.format_table(fd.as_fd(), size);
        feedback.main_device(FAKE_MAIN_DEVICE.to_ne_bytes().to_vec());
        let tranches = [
            (FAKE_OTHER_DEVICE, 0..other.len()),
            (FAKE_MAIN_DEVICE, other.len()..other.len() + main.len()),
        ];
        for (device, indices) in tranches.into_iter().filter(|(_, i)| !i.is_empty()) {
            let indices = indices
                .flat_map(|i| {
                    u16::try_from(i)
                        .expect("a small format table")
                        .to_ne_bytes()
                })
                .collect();
            feedback.tranche_target_device(device.to_ne_bytes().to_vec());
            feedback.tranche_flags(zwp_linux_dmabuf_feedback_v1::TrancheFlags::empty());
            feedback.tranche_formats(indices);
            feedback.tranche_done();
        }
        feedback.done();
    }
}

/// Sends `presented` with `time` (in the presentation clock), `refresh_ns`, `seq` and
/// `flags` to `feedback`.
fn presented(
    feedback: &WpPresentationFeedback,
    time: Duration,
    refresh_ns: u32,
    seq: u64,
    flags: u32,
) {
    let secs = time.as_secs();
    feedback.presented(
        (secs >> 32) as u32,
        secs as u32,
        time.subsec_nanos(),
        refresh_ns,
        (seq >> 32) as u32,
        seq as u32,
        wp_presentation_feedback::Kind::from_bits_truncate(flags),
    );
}

/// A memfd holding `contents`, as the host shares tables and keymaps.
fn memfd(name: &str, contents: &[u8]) -> OwnedFd {
    let fd = memfd_create(name, MemfdFlags::CLOEXEC).expect("a memfd");
    let mut file = File::from(fd);
    file.write_all(contents).expect("the memfd is written");
    OwnedFd::from(file)
}

/// The keymap the fake host sends: any text will do, kokeWM discards it.
const FAKE_KEYMAP: &[u8] = b"xkb_keymap { fake };\0";

/// The modifier of a `zwp_linux_buffer_params_v1`, from its `add` requests.
#[derive(Default)]
struct ParamsData {
    modifier: Mutex<Option<u64>>,
}

impl ParamsData {
    fn modifier(&self) -> Option<u64> {
        *self.modifier.lock().expect("params data lock")
    }
}

impl GlobalDispatch<WlCompositor, ()> for Host {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WlCompositor>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.requests.push("bind wl_compositor".into());
        data_init.init(resource, ());
    }
}

impl Dispatch<WlCompositor, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlCompositor,
        request: wl_compositor::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.log::<WlCompositor>(request.opcode());
        match request {
            wl_compositor::Request::CreateSurface { id } => {
                data_init.init(id, ());
            }
            wl_compositor::Request::CreateRegion { id } => {
                data_init.init(id, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<WlRegion, ()> for Host {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlRegion,
        _: <WlRegion as Resource>::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<WlSurface, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        surface: &WlSurface,
        request: wl_surface::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.log::<WlSurface>(request.opcode());
        let ours = state.window.surface.as_ref() == Some(surface);
        match request {
            wl_surface::Request::Attach { buffer, .. } if ours => {
                state.window.pending.buffer = buffer.map(|b| b.id().protocol_id());
            }
            wl_surface::Request::DamageBuffer {
                x,
                y,
                width,
                height,
            } if ours => state.window.pending.damage.push((x, y, width, height)),
            wl_surface::Request::Frame { callback } => {
                let callback = data_init.init(callback, ());
                if ours {
                    state.window.pending.frames.push(callback);
                }
            }
            wl_surface::Request::Commit => state.commit(surface),
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, ()> for Host {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WlCallback,
        _: <WlCallback as Resource>::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl GlobalDispatch<XdgWmBase, ()> for Host {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<XdgWmBase>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.requests.push("bind xdg_wm_base".into());
        state.wm_base = Some(data_init.init(resource, ()));
    }
}

impl Dispatch<XdgWmBase, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &XdgWmBase,
        request: xdg_wm_base::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.log::<XdgWmBase>(request.opcode());
        match request {
            xdg_wm_base::Request::GetXdgSurface { id, surface } => {
                state.window = Window {
                    xdg_surface: Some(data_init.init(id, ())),
                    surface: Some(surface),
                    fractional: state.window.fractional.take(),
                    ..Window::default()
                };
            }
            xdg_wm_base::Request::CreatePositioner { id } => {
                data_init.init(id, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<XdgPositioner, ()> for Host {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &XdgPositioner,
        _: <XdgPositioner as Resource>::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl Dispatch<XdgSurface, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        xdg_surface: &XdgSurface,
        request: xdg_surface::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.log::<XdgSurface>(request.opcode());
        match request {
            xdg_surface::Request::GetToplevel { id } => {
                state.window.toplevel = Some(data_init.init(id, ()));
            }
            xdg_surface::Request::AckConfigure { serial } => {
                state.ack_configure(xdg_surface, serial);
            }
            _ => {}
        }
    }
}

impl Dispatch<XdgToplevel, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &XdgToplevel,
        request: xdg_toplevel::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        state.log::<XdgToplevel>(request.opcode());
    }
}

impl GlobalDispatch<ZxdgDecorationManagerV1, ()> for Host {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<ZxdgDecorationManagerV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        state
            .requests
            .push("bind zxdg_decoration_manager_v1".into());
        data_init.init(resource, ());
    }
}

impl Dispatch<ZxdgDecorationManagerV1, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZxdgDecorationManagerV1,
        request: zxdg_decoration_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.log::<ZxdgDecorationManagerV1>(request.opcode());
        if let zxdg_decoration_manager_v1::Request::GetToplevelDecoration { id, .. } = request {
            data_init.init(id, ());
        }
    }
}

impl Dispatch<ZxdgToplevelDecorationV1, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        decoration: &ZxdgToplevelDecorationV1,
        request: zxdg_toplevel_decoration_v1::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        state.log::<ZxdgToplevelDecorationV1>(request.opcode());
        if let zxdg_toplevel_decoration_v1::Request::SetMode { mode } = request
            && let Ok(mode) = mode.into_result()
        {
            state.decoration_mode = Some(mode);
            decoration.configure(mode);
        }
    }
}

impl GlobalDispatch<ZwpLinuxDmabufV1, ()> for Host {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<ZwpLinuxDmabufV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.requests.push("bind zwp_linux_dmabuf_v1".into());
        data_init.init(resource, ());
    }
}

impl Dispatch<ZwpLinuxDmabufV1, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpLinuxDmabufV1,
        request: zwp_linux_dmabuf_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.log::<ZwpLinuxDmabufV1>(request.opcode());
        match request {
            zwp_linux_dmabuf_v1::Request::CreateParams { params_id } => {
                data_init.init(params_id, ParamsData::default());
            }
            zwp_linux_dmabuf_v1::Request::GetDefaultFeedback { id }
            | zwp_linux_dmabuf_v1::Request::GetSurfaceFeedback { id, .. } => {
                let feedback = data_init.init(id, ());
                state.send_default_feedback(&feedback);
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpLinuxDmabufFeedbackV1, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpLinuxDmabufFeedbackV1,
        request: zwp_linux_dmabuf_feedback_v1::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        state.log::<ZwpLinuxDmabufFeedbackV1>(request.opcode());
    }
}

impl Dispatch<ZwpLinuxBufferParamsV1, ParamsData> for Host {
    fn request(
        state: &mut Self,
        client: &Client,
        params: &ZwpLinuxBufferParamsV1,
        request: zwp_linux_buffer_params_v1::Request,
        data: &ParamsData,
        dh: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.log::<ZwpLinuxBufferParamsV1>(request.opcode());
        match request {
            zwp_linux_buffer_params_v1::Request::Add {
                modifier_hi,
                modifier_lo,
                ..
            } => {
                let modifier = (u64::from(modifier_hi) << 32) | u64::from(modifier_lo);
                *data.modifier.lock().expect("params data lock") = Some(modifier);
            }
            zwp_linux_buffer_params_v1::Request::Create { .. } => {
                if data.modifier().is_none_or(|m| state.rejected.contains(&m)) {
                    params.failed();
                    return;
                }
                let buffer = client
                    .create_resource::<WlBuffer, (), Self>(dh, 1, ())
                    .expect("a wl_buffer for the created event");
                params.created(&buffer);
                state.buffers.insert(buffer.id().protocol_id(), buffer);
            }
            zwp_linux_buffer_params_v1::Request::CreateImmed { buffer_id, .. } => {
                if data
                    .modifier()
                    .is_some_and(|m| state.failed_immed.contains(&m))
                {
                    data_init.init(buffer_id, ());
                    params.failed();
                    return;
                }
                if data.modifier().is_none_or(|m| state.rejected.contains(&m)) {
                    params.post_error(
                        zwp_linux_buffer_params_v1::Error::InvalidWlBuffer,
                        "importing the supplied dmabufs failed",
                    );
                    return;
                }
                let buffer = data_init.init(buffer_id, ());
                state.buffers.insert(buffer.id().protocol_id(), buffer);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlBuffer, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        buffer: &WlBuffer,
        request: wl_buffer::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        state.log::<WlBuffer>(request.opcode());
        state.buffers.remove(&buffer.id().protocol_id());
    }
}

impl GlobalDispatch<WpPresentation, ()> for Host {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WpPresentation>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.requests.push("bind wp_presentation".into());
        let presentation = data_init.init(resource, ());
        if let Some(clock) = state.config.presentation_clock {
            presentation.clock_id(clock);
        }
    }
}

impl Dispatch<WpPresentation, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WpPresentation,
        request: wp_presentation::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.log::<WpPresentation>(request.opcode());
        if let wp_presentation::Request::Feedback { surface, callback } = request {
            let feedback = data_init.init(callback, ());
            if state.window.surface.as_ref() == Some(&surface) {
                state.window.pending.feedback.push(feedback);
            }
        }
    }
}

impl Dispatch<WpPresentationFeedback, ()> for Host {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &WpPresentationFeedback,
        _: <WpPresentationFeedback as Resource>::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }
}

impl GlobalDispatch<WpViewporter, ()> for Host {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WpViewporter>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.requests.push("bind wp_viewporter".into());
        data_init.init(resource, ());
    }
}

impl Dispatch<WpViewporter, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WpViewporter,
        request: wp_viewporter::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.log::<WpViewporter>(request.opcode());
        if let wp_viewporter::Request::GetViewport { id, .. } = request {
            data_init.init(id, ());
        }
    }
}

impl Dispatch<WpViewport, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WpViewport,
        request: wp_viewport::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        state.log::<WpViewport>(request.opcode());
        if let wp_viewport::Request::SetDestination { width, height } = request {
            state.window.pending.viewport_dst = Some((width, height));
        }
    }
}

impl GlobalDispatch<WpFractionalScaleManagerV1, ()> for Host {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WpFractionalScaleManagerV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        state
            .requests
            .push("bind wp_fractional_scale_manager_v1".into());
        data_init.init(resource, ());
    }
}

impl Dispatch<WpFractionalScaleManagerV1, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WpFractionalScaleManagerV1,
        request: wp_fractional_scale_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.log::<WpFractionalScaleManagerV1>(request.opcode());
        if let wp_fractional_scale_manager_v1::Request::GetFractionalScale { id, .. } = request {
            state.window.fractional = Some(data_init.init(id, ()));
        }
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WpFractionalScaleV1,
        request: <WpFractionalScaleV1 as Resource>::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        state.log::<WpFractionalScaleV1>(request.opcode());
    }
}

impl GlobalDispatch<WlOutput, u32> for Host {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WlOutput>,
        tag: &u32,
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.requests.push("bind wl_output".into());
        let output = data_init.init(resource, ());
        if output.version() >= 4 {
            output.name(output_name(*tag));
            output.done();
        }
        if let Some(fake) = state.outputs.get_mut(tag) {
            fake.bound.push(output);
        }
    }
}

impl Dispatch<WlOutput, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlOutput,
        request: wl_output::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        state.log::<WlOutput>(request.opcode());
    }
}

impl GlobalDispatch<WlSeat, ()> for Host {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WlSeat>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.requests.push("bind wl_seat".into());
        let seat = data_init.init(resource, ());
        state.seat.bound_version = Some(seat.version());
        seat.capabilities(state.seat.capabilities());
        if seat.version() >= 2 {
            seat.name("seat0".into());
        }
        state.seat.seats.push(seat);
    }
}

impl Dispatch<WlSeat, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlSeat,
        request: wl_seat::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.log::<WlSeat>(request.opcode());
        match request {
            wl_seat::Request::GetPointer { id } => {
                let pointer = data_init.init(id, ());
                state.pointer_enter(&pointer);
                state.seat.pointers.push(pointer);
            }
            wl_seat::Request::GetKeyboard { id } => {
                let keyboard = data_init.init(id, ());
                let keymap = memfd("fake-host-keymap", FAKE_KEYMAP);
                let size = u32::try_from(FAKE_KEYMAP.len()).expect("a small keymap");
                keyboard.keymap(wl_keyboard::KeymapFormat::XkbV1, keymap.as_fd(), size);
                if keyboard.version() >= 4 {
                    keyboard.repeat_info(25, 600);
                }
                state.keyboard_enter(&keyboard);
                state.seat.keyboards.push(keyboard);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlPointer, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlPointer,
        request: wl_pointer::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        state.log::<WlPointer>(request.opcode());
        if let wl_pointer::Request::SetCursor {
            serial, surface, ..
        } = request
        {
            let seat = &mut state.seat;
            seat.cursor_requests.push(HostCursorRequest {
                at_enter: seat.pointer_enter_serial == Some(serial),
                hidden: surface.is_none(),
            });
        }
    }
}

impl Dispatch<WlKeyboard, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &WlKeyboard,
        request: wl_keyboard::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        state.log::<WlKeyboard>(request.opcode());
    }
}

impl GlobalDispatch<ZwpKeyboardShortcutsInhibitManagerV1, ()> for Host {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<ZwpKeyboardShortcutsInhibitManagerV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        state
            .requests
            .push("bind zwp_keyboard_shortcuts_inhibit_manager_v1".into());
        data_init.init(resource, ());
    }
}

impl Dispatch<ZwpKeyboardShortcutsInhibitManagerV1, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpKeyboardShortcutsInhibitManagerV1,
        request: zwp_keyboard_shortcuts_inhibit_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.log::<ZwpKeyboardShortcutsInhibitManagerV1>(request.opcode());
        if let zwp_keyboard_shortcuts_inhibit_manager_v1::Request::InhibitShortcuts { id, .. } =
            request
        {
            // Like Wayfire's plugin and sway: the inhibitor of the focused window is active.
            data_init.init(id, ()).active();
        }
    }
}

impl Dispatch<ZwpKeyboardShortcutsInhibitorV1, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpKeyboardShortcutsInhibitorV1,
        request: <ZwpKeyboardShortcutsInhibitorV1 as Resource>::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        state.log::<ZwpKeyboardShortcutsInhibitorV1>(request.opcode());
    }
}

impl GlobalDispatch<ZwpRelativePointerManagerV1, ()> for Host {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<ZwpRelativePointerManagerV1>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        state
            .requests
            .push("bind zwp_relative_pointer_manager_v1".into());
        data_init.init(resource, ());
    }
}

impl Dispatch<ZwpRelativePointerManagerV1, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpRelativePointerManagerV1,
        request: zwp_relative_pointer_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        state.log::<ZwpRelativePointerManagerV1>(request.opcode());
        if let zwp_relative_pointer_manager_v1::Request::GetRelativePointer { id, .. } = request {
            let relative = data_init.init(id, ());
            state.seat.relative_pointers.push(relative);
        }
    }
}

impl Dispatch<ZwpRelativePointerV1, ()> for Host {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpRelativePointerV1,
        request: <ZwpRelativePointerV1 as Resource>::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        state.log::<ZwpRelativePointerV1>(request.opcode());
    }
}
