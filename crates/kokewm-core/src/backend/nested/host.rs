// SPDX-License-Identifier: GPL-3.0-or-later
//! The protocol layer of the nested backend: wayland-client 0.31, wayland-protocols 0.32 and
//! calloop-wayland-source 0.4.
//!
//! Dispatch translates events into [`HostEvent`]s and queues them; it never acks a
//! configure. The exception is `xdg_wm_base.ping`, answered with a pong at once.
//!
//! Beyond the translation, dispatch keeps three facts the host does not state directly:
//! - every `wl_output` is bound (wlroots sends `wl_surface.enter` only for bound outputs);
//! - an entered output whose global is removed produces a synthesized `Left` (Wayfire sends
//!   no leave when an output goes away);
//! - only the done of the latest commit's frame callback becomes `FrameDone` (the host
//!   completes all current callbacks at once, so stacked commits would report twice).
//!
//! A buffer the host answers `failed` for (its `create_immed` registration; wlroots kills
//! the client instead) loses the host as a protocol error does ([`insert_host_source`]):
//! the registration's params live as long as the buffer, so that the answer is heard.
//!
//! The host seat's input goes its own way: `wl_pointer` and `wl_keyboard` events go to
//! [`HostInput`], which queues them as kokeWM's `InputEvent`s for the app
//! ([`HostState::drain_input`]). The pointer (including optional relative pointer and
//! gesture objects) and the keyboard follow the seat's capabilities,
//! kokeWM's window asks the host not to take its shortcuts, and the host's cursor is hidden
//! over the window at each pointer `enter` (kokeWM draws its own). A seat whose global the
//! host removes is released, its devices first, as when it loses them; no other seat is
//! bound then.
//!
//! The host's presentation feedback of kokeWM's buffer commits goes its own way too: when
//! the host's presentation clock is CLOCK_MONOTONIC (kokeWM's), each buffer commit asks for
//! it, and what the host tells is queued with the commit's number
//! ([`HostState::drain_presentation`]).
//!
//! The host's facts are logged: at debug what arrives a few times a second at most
//! (configures, scales, output changes, stale frame dones), at trace what arrives every frame.

mod gestures;

use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use calloop::{
    EventSource, LoopHandle, Poll, PostAction, Readiness, RegistrationToken, Token, TokenFactory,
};
use calloop_wayland_source::WaylandSource;
use koke_geom::Scale120;
use smithay::backend::input::AxisRelativeDirection;
use rustix::event::{PollFd, PollFlags};
use rustix::io::Errno;
use rustix::time::{
    Itimerspec, TimerfdClockId, TimerfdFlags, TimerfdTimerFlags, Timespec, timerfd_create,
    timerfd_settime,
};
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Allocator, Buffer, Fourcc, Modifier};
use wayland_client::backend::WaylandError;
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_keyboard::{self, WlKeyboard};
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_pointer::{self, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, WlSeat};
use wayland_client::protocol::wl_surface::{self, WlSurface};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{
    self, WpFractionalScaleV1,
};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1;
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::client::zwp_keyboard_shortcuts_inhibitor_v1::{
    self, ZwpKeyboardShortcutsInhibitorV1,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_buffer_params_v1::{
    self, ZwpLinuxBufferParamsV1,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_feedback_v1::{
    self, ZwpLinuxDmabufFeedbackV1,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1;
use wayland_protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gestures_v1::ZwpPointerGesturesV1;
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1;
use wayland_protocols::wp::relative_pointer::zv1::client::zwp_relative_pointer_v1::{
    self, ZwpRelativePointerV1,
};
use wayland_protocols::wp::presentation_time::client::wp_presentation::{self, WpPresentation};
use wayland_protocols::wp::presentation_time::client::wp_presentation_feedback::{
    self, WpPresentationFeedback,
};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::ZxdgDecorationManagerV1;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::{
    self, ZxdgToplevelDecorationV1,
};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};

use super::formats::{FeedbackEvent, HostFormatTable};
use super::host_input::{HostInput, PointerSpace, ScrollAxis};
use super::probe::{ProbeKey, ProbeLedger};
use super::{
    HostBufferId, HostCommit, HostError, HostEvent, HostOutputKey, HostPresentation, HostSurface,
    NestedWindowConfig,
};
use crate::input::binding::ModKey;
use crate::input::{AxisSource, InputEvent};

/// The highest `wl_output` version bound (v4 adds the output name; nothing newer is used).
const WL_OUTPUT_VERSION: u32 = 4;
/// v9 adds `axis_relative_direction` to the high-resolution scroll events of v8.
const WL_SEAT_VERSION: u32 = 9;
/// The size of each probe buffer.
const PROBE_EDGE: u32 = 64;
/// Roundtrips allowed for the default dmabuf feedback to reach `done`.
const FEEDBACK_ROUNDTRIPS: usize = 8;
/// How long the start-up waits for the host's answers, as the TTY mode waits for its seat.
const HOST_ANSWER_WAIT: Duration = Duration::from_secs(5);
/// The clock kokeWM's times are in: the host's presentation feedback is asked for only when
/// its presentation clock is this one.
const CLOCK_MONOTONIC: u32 = rustix::time::ClockId::Monotonic as u32;

/// What the host offers.
#[derive(Debug)]
pub(crate) struct HostCaps {
    /// The default dmabuf feedback.
    pub(crate) formats: HostFormatTable,
    /// The pairs accepted by [`HostConnection::probe_imports`].
    pub(crate) accepted: FormatSet,
    /// The host has xdg-decoration.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "decorations (M6) choose between the host's and kokeWM's own"
        )
    )]
    pub(crate) ssd: bool,
    /// What `Mod` stands for (m2-plan 3.6): Super when kokeWM's window can ask the host
    /// not to take its shortcuts, otherwise Alt.
    pub(crate) mod_key: ModKey,
    /// The host tells when kokeWM's buffer commits show, in CLOCK_MONOTONIC
    /// ([`HostState::drain_presentation`]).
    pub(crate) presentation: bool,
}

/// The connection to the host: the connection, its event queue and the queue's state.
#[derive(Debug)]
pub(crate) struct HostConnection {
    conn: Connection,
    queue: EventQueue<HostState>,
    state: HostState,
    globals: HostGlobals,
    caps: HostCaps,
    /// How long a start-up roundtrip waits for the host's answer.
    answer_wait: Duration,
}

/// The host globals kokeWM binds besides `wl_output`.
#[derive(Debug)]
struct HostGlobals {
    compositor: WlCompositor,
    wm_base: XdgWmBase,
    dmabuf: ZwpLinuxDmabufV1,
    fractional: WpFractionalScaleManagerV1,
    viewporter: WpViewporter,
    decoration: Option<ZxdgDecorationManagerV1>,
    /// The first seat the host advertised; kokeWM has one seat.
    seat: Option<BoundSeat>,
    shortcuts: Option<ZwpKeyboardShortcutsInhibitManagerV1>,
    /// Gives the seat's pointer a relative pointer (`HostState::follow_capabilities`).
    relative_pointer: Option<ZwpRelativePointerManagerV1>,
    gestures: Option<ZwpPointerGesturesV1>,
    presentation: Option<WpPresentation>,
}

impl HostGlobals {
    /// Binds the globals of "ホストに求めるもの" from the advertised list.
    fn bind(
        advertised: &[Advertised],
        registry: &WlRegistry,
        qh: &QueueHandle<HostState>,
    ) -> Result<Self, HostError> {
        let find = |interface: &'static str, min: u32, max: u32| {
            advertised
                .iter()
                .find(|g| g.interface == interface && g.version >= min)
                .map(|g| (g.name, g.version.min(max)))
        };
        let require = |interface: &'static str, min: u32, max: u32| {
            find(interface, min, max).ok_or(HostError::MissingGlobal(interface))
        };
        let (name, version) = require("wl_compositor", 4, 4)?;
        let compositor = registry.bind(name, version, qh, ());
        let (name, version) = require("xdg_wm_base", 1, 1)?;
        let wm_base = registry.bind(name, version, qh, ());
        let (name, version) = require("zwp_linux_dmabuf_v1", 4, 4)?;
        let dmabuf = registry.bind(name, version, qh, ());
        let (name, version) = require("wp_fractional_scale_manager_v1", 1, 1)?;
        let fractional = registry.bind(name, version, qh, ());
        let (name, version) = require("wp_viewporter", 1, 1)?;
        let viewporter = registry.bind(name, version, qh, ());
        let decoration = find("zxdg_decoration_manager_v1", 1, 1)
            .map(|(name, version)| registry.bind(name, version, qh, ()));
        let seat = find("wl_seat", 1, WL_SEAT_VERSION).map(|(name, version)| BoundSeat {
            name,
            proxy: registry.bind(name, version, qh, ()),
        });
        let shortcuts = find("zwp_keyboard_shortcuts_inhibit_manager_v1", 1, 1)
            .map(|(name, version)| registry.bind(name, version, qh, ()));
        let relative_pointer = find("zwp_relative_pointer_manager_v1", 1, 1)
            .map(|(name, version)| registry.bind(name, version, qh, ()));
        let gestures = find("zwp_pointer_gestures_v1", 1, 3)
            .map(|(name, version)| registry.bind(name, version, qh, ()));
        let presentation = find("wp_presentation", 1, 1)
            .map(|(name, version)| registry.bind(name, version, qh, ()));
        Ok(Self {
            compositor,
            wm_base,
            dmabuf,
            fractional,
            viewporter,
            decoration,
            seat,
            shortcuts,
            relative_pointer,
            gestures,
            presentation,
        })
    }

    /// What `Mod` stands for with these globals.
    fn mod_key(&self) -> ModKey {
        if self.seat.is_some() && self.shortcuts.is_some() {
            ModKey::Super
        } else {
            ModKey::Alt
        }
    }
}

impl HostConnection {
    /// Binds the globals and reads the default dmabuf feedback with blocking roundtrips
    /// (start-up only), all answered within `answer_wait` or
    /// [`HostError::Unanswered`]. A missing required global is
    /// [`HostError::MissingGlobal`].
    pub(crate) fn from_connection(
        conn: Connection,
        answer_wait: Duration,
    ) -> Result<Self, HostError> {
        let deadline = AnswerDeadline::start(answer_wait)?;
        let mut queue = conn.new_event_queue();
        let qh = queue.handle();
        let registry = conn.display().get_registry(&qh, ());
        let mut state = HostState::default();
        roundtrip_within(&conn, &mut queue, &mut state, &deadline)?;
        let globals = HostGlobals::bind(&state.advertised, &registry, &qh)?;
        state.relative_manager = globals.relative_pointer.clone();
        state.gesture_manager = globals.gestures.clone();
        state.seat = globals.seat.clone();
        if state.outputs.is_empty() {
            return Err(HostError::MissingGlobal("wl_output"));
        }

        let feedback = globals.dmabuf.get_default_feedback(&qh, ());
        for _ in 0..FEEDBACK_ROUNDTRIPS {
            roundtrip_within(&conn, &mut queue, &mut state, &deadline)?;
            if state.feedback.is_done() {
                break;
            }
        }
        feedback.destroy();
        flush(&conn)?;
        let formats = state.feedback.take_table()?;

        let caps = HostCaps {
            formats,
            accepted: FormatSet::default(),
            ssd: globals.decoration.is_some(),
            mod_key: globals.mod_key(),
            presentation: globals.presentation.is_some()
                && state.presentation_clock == Some(CLOCK_MONOTONIC),
        };
        if globals.presentation.is_some() && !caps.presentation {
            tracing::debug!(
                clock = ?state.presentation_clock,
                "the host's presentation clock is not CLOCK_MONOTONIC; its feedback is not used"
            );
        }
        Ok(Self {
            conn,
            queue,
            state,
            globals,
            caps,
            answer_wait,
        })
    }

    /// Connects over `s` (tests, with `FakeWaylandHost`).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only tests connect to FakeWaylandHost")
    )]
    pub(crate) fn from_stream(s: UnixStream) -> Result<Self, HostError> {
        Self::from_stream_within(s, HOST_ANSWER_WAIT)
    }

    /// Connects over `s` (tests), waiting `answer_wait` for each start-up answer.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only tests connect to FakeWaylandHost")
    )]
    pub(crate) fn from_stream_within(
        s: UnixStream,
        answer_wait: Duration,
    ) -> Result<Self, HostError> {
        let conn = Connection::from_socket(s).map_err(|e| HostError::Io(io::Error::other(e)))?;
        Self::from_connection(conn, answer_wait)
    }

    /// Connects to the host named by the environment.
    pub(crate) fn connect_to_env() -> Result<Self, HostError> {
        let conn = Connection::connect_to_env()
            .map_err(|e| HostError::Io(io::Error::new(io::ErrorKind::NotConnected, e)))?;
        Self::from_connection(conn, HOST_ANSWER_WAIT)
    }

    /// What the host offers.
    pub(crate) fn caps(&self) -> &HostCaps {
        &self.caps
    }

    /// Allocates a 64x64 buffer per candidate and checks with asynchronous `create`
    /// requests and a roundtrip which pairs the host accepts (start-up only; the host
    /// answers within the connection's wait, or [`HostError::Unanswered`]). Flags are 0.
    /// Buffers and params created by accepted requests are destroyed afterwards.
    ///
    /// A candidate the allocator cannot make with exactly its modifier is not sent and so
    /// not accepted (Smithay's GBM allocator may fall back to an implicit modifier).
    pub(crate) fn probe_imports<A: Allocator<Buffer = Dmabuf>>(
        &mut self,
        alloc: &mut A,
        candidates: &[(Fourcc, Modifier)],
    ) -> Result<(), HostError> {
        let qh = self.queue.handle();
        let mut ledger = ProbeLedger::new(candidates);
        let mut sent = Vec::with_capacity(candidates.len());
        for (index, &(fourcc, modifier)) in candidates.iter().enumerate() {
            let buffer = match alloc.create_buffer(PROBE_EDGE, PROBE_EDGE, fourcc, &[modifier]) {
                Ok(b) if b.format().modifier == modifier => b,
                Ok(b) => {
                    tracing::debug!(%fourcc, ?modifier, got = ?b.format().modifier,
                        "probe buffer has another modifier; not probed");
                    continue;
                }
                Err(e) => {
                    tracing::debug!(%fourcc, ?modifier, error = %e,
                        "cannot allocate a probe buffer; not probed");
                    continue;
                }
            };
            let key = ProbeKey(u32::try_from(index).expect("few probe candidates"));
            let params = self
                .globals
                .dmabuf
                .create_params(&qh, ParamsPurpose::Probe(key));
            add_planes(&params, &buffer);
            let size = buffer.size();
            params.create(
                size.w,
                size.h,
                fourcc as u32,
                zwp_linux_buffer_params_v1::Flags::empty(),
            );
            ledger.sent(key, (fourcc, modifier));
            sent.push((params, buffer));
        }

        self.state.probe = Some(ledger);
        let answered = AnswerDeadline::start(self.answer_wait).and_then(|deadline| {
            roundtrip_within(&self.conn, &mut self.queue, &mut self.state, &deadline)
        });
        let ledger = self
            .state
            .probe
            .take()
            .expect("the probe ledger stays until here");
        for buffer in self.state.probe_buffers.drain(..) {
            buffer.destroy();
        }
        for (params, _buffer) in sent {
            params.destroy();
        }
        answered?;
        flush(&self.conn)?;
        self.caps.accepted = ledger.finish();
        Ok(())
    }

    /// Opens the toplevel window, up to its first commit without a buffer.
    pub(crate) fn open_window(
        &mut self,
        cfg: &NestedWindowConfig,
    ) -> Result<WaylandHostWindow, HostError> {
        let qh = self.queue.handle();
        let g = &self.globals;
        let surface = g.compositor.create_surface(&qh, ());
        let fractional = g.fractional.get_fractional_scale(&surface, &qh, ());
        let viewport = g.viewporter.get_viewport(&surface, &qh, ());
        let xdg_surface = g.wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title(cfg.title.clone());
        toplevel.set_app_id(cfg.app_id.clone());
        let decoration = g.decoration.as_ref().filter(|_| cfg.request_ssd).map(|m| {
            let d = m.get_toplevel_decoration(&toplevel, &qh, ());
            d.set_mode(zxdg_toplevel_decoration_v1::Mode::ServerSide);
            d
        });
        let shortcuts_inhibitor = g
            .shortcuts
            .as_ref()
            .zip(g.seat.as_ref())
            .map(|(m, seat)| m.inhibit_shortcuts(&surface, &seat.proxy, &qh, ()));
        surface.commit();
        flush(&self.conn)?;
        Ok(WaylandHostWindow {
            qh,
            surface,
            xdg_surface,
            toplevel,
            decoration,
            shortcuts_inhibitor,
            viewport,
            fractional,
            dmabuf: g.dmabuf.clone(),
            presentation: g.presentation.clone().filter(|_| self.caps.presentation),
            accepted: self.caps.accepted.clone(),
            buffers: HashMap::new(),
            next_buffer: 0,
            commits: CommitSequence::default(),
        })
    }

    /// Splits the connection into an event source for calloop and the queue's state.
    /// Events already translated stay in the state; [`insert_host_source`] reports them.
    pub(crate) fn into_event_source(self) -> (HostEventSource, HostState) {
        let source = HostEventSource {
            inner: WaylandSource::new(self.conn, self.queue),
            wake_token: None,
            failure: None,
        };
        (source, self.state)
    }
}

/// Flushes the queued requests; a full socket is not an error (the loop flushes again).
fn flush(conn: &Connection) -> Result<(), HostError> {
    match conn.flush() {
        Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => Ok(()),
        other => Ok(other?),
    }
}

/// When the host's start-up answers are due: `limit` after [`AnswerDeadline::start`], on
/// a timerfd (CLOCK_MONOTONIC) that the wait polls beside the connection.
#[derive(Debug)]
struct AnswerDeadline {
    timer: OwnedFd,
    limit: Duration,
}

impl AnswerDeadline {
    fn start(limit: Duration) -> Result<Self, HostError> {
        let timer = timerfd_create(TimerfdClockId::Monotonic, TimerfdFlags::CLOEXEC)
            .map_err(io::Error::from)?;
        // A zero time would disarm the timer instead of expiring it at once.
        let due =
            Timespec::try_from(limit.max(Duration::from_nanos(1))).map_err(io::Error::other)?;
        let once = Itimerspec {
            it_interval: Timespec::default(),
            it_value: due,
        };
        timerfd_settime(&timer, TimerfdTimerFlags::empty(), &once).map_err(io::Error::from)?;
        Ok(Self { timer, limit })
    }
}

/// The `done` of the `wl_display.sync` that [`roundtrip_within`] waits for.
#[derive(Debug)]
struct SyncDone(Arc<AtomicBool>);

/// A roundtrip that gives up at `deadline`: sends `wl_display.sync` and dispatches the
/// host's events into `state` until its `done`, or [`HostError::Unanswered`].
/// `EventQueue::roundtrip` would wait for as long as the host takes, and at the start-up
/// nothing reads the signals that would end kokewm yet (`app::entry` blocks them).
fn roundtrip_within(
    conn: &Connection,
    queue: &mut EventQueue<HostState>,
    state: &mut HostState,
    deadline: &AnswerDeadline,
) -> Result<(), HostError> {
    let done = Arc::new(AtomicBool::new(false));
    conn.display()
        .sync(&queue.handle(), SyncDone(Arc::clone(&done)));
    let mut expired = false;
    loop {
        queue.dispatch_pending(state)?;
        if done.load(Ordering::Relaxed) {
            return Ok(());
        }
        if expired {
            return Err(HostError::Unanswered(deadline.limit));
        }
        flush(conn)?;
        // Events already read and not dispatched yet come first.
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let readable = {
            let connection = guard.connection_fd();
            let mut fds = [
                PollFd::new(&connection, PollFlags::IN | PollFlags::ERR),
                PollFd::new(&deadline.timer, PollFlags::IN),
            ];
            match rustix::event::poll(&mut fds, None) {
                Ok(_) => {}
                Err(Errno::INTR) => continue,
                Err(e) => return Err(io::Error::from(e).into()),
            }
            expired = !fds[1].revents().is_empty();
            !fds[0].revents().is_empty()
        };
        if readable {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

/// Adds the planes of `buffer` to `params`, with its modifier.
fn add_planes(params: &ZwpLinuxBufferParamsV1, buffer: &Dmabuf) {
    let modifier = u64::from(buffer.format().modifier);
    let planes = buffer.handles().zip(buffer.offsets()).zip(buffer.strides());
    for (index, ((fd, offset), stride)) in planes.enumerate() {
        let index = u32::try_from(index).expect("at most four planes");
        params.add(
            fd,
            index,
            offset,
            stride,
            (modifier >> 32) as u32,
            modifier as u32,
        );
    }
}

/// A global from the registry.
#[derive(Debug)]
struct Advertised {
    name: u32,
    interface: String,
    version: u32,
}

/// The default dmabuf feedback as it arrives.
#[derive(Debug, Default)]
struct FeedbackRecord {
    events: Vec<FeedbackEvent>,
    table: Option<Vec<u8>>,
    error: Option<io::Error>,
}

impl FeedbackRecord {
    fn is_done(&self) -> bool {
        self.events.last() == Some(&FeedbackEvent::Done)
    }

    fn fail(&mut self, e: io::Error) {
        self.error.get_or_insert(e);
    }

    /// The parsed table. A missing, unreadable or malformed feedback is invalid data.
    fn take_table(&mut self) -> Result<HostFormatTable, HostError> {
        let invalid =
            |what: String| HostError::Io(io::Error::new(io::ErrorKind::InvalidData, what));
        if let Some(e) = self.error.take() {
            return Err(invalid(format!("unreadable dmabuf feedback: {e}")));
        }
        if !self.is_done() {
            return Err(invalid("the host's dmabuf feedback never completed".into()));
        }
        let table = self
            .table
            .take()
            .ok_or_else(|| invalid("the host sent no dmabuf format table".into()))?;
        HostFormatTable::parse(&table, &self.events)
            .map_err(|e| invalid(format!("malformed dmabuf feedback: {e}")))
    }
}

/// The state of the host event queue. Holds the translated events until drained.
#[derive(Debug, Default)]
pub(crate) struct HostState {
    events: Vec<HostEvent>,
    advertised: Vec<Advertised>,
    outputs: Vec<BoundOutput>,
    entered: Vec<HostOutputKey>,
    toplevel_size: (i32, i32),
    toplevel_states: ToplevelStates,
    feedback: FeedbackRecord,
    probe: Option<ProbeLedger>,
    probe_buffers: Vec<WlBuffer>,
    /// What made the host unusable, until taken ([`HostState::take_failure`]).
    failure: Option<HostError>,
    /// The seat, until its global is removed.
    seat: Option<BoundSeat>,
    /// The seat's pointer and keyboard, while it has them.
    pointer: Option<WlPointer>,
    keyboard: Option<WlKeyboard>,
    /// The host's relative pointer manager, if it has one, and the pointer's relative
    /// pointer.
    relative_manager: Option<ZwpRelativePointerManagerV1>,
    relative_pointer: Option<ZwpRelativePointerV1>,
    gesture_manager: Option<ZwpPointerGesturesV1>,
    gestures: Option<gestures::PointerGestures>,
    input: HostInput,
    /// The `clock_id` of the host's `wp_presentation`.
    presentation_clock: Option<u32>,
    /// What the host told of kokeWM's buffer commits, until drained.
    presented: Vec<HostPresentation>,
}

/// The bound host `wl_seat`, with its registry name.
#[derive(Clone, Debug)]
struct BoundSeat {
    name: u32,
    proxy: WlSeat,
}

/// A bound host `wl_output`, with the name it reported (v4).
#[derive(Debug)]
struct BoundOutput {
    key: HostOutputKey,
    proxy: WlOutput,
    name: Option<String>,
}

impl BoundOutput {
    /// The name for the log: `?` until the host names the output.
    fn log_name(&self) -> &str {
        self.name.as_deref().unwrap_or("?")
    }
}

impl HostState {
    /// Takes the queued events.
    pub(crate) fn drain_events(&mut self) -> std::vec::Drain<'_, HostEvent> {
        self.events.drain(..)
    }

    /// Takes what the host told of kokeWM's buffer commits.
    pub(crate) fn drain_presentation(&mut self) -> std::vec::Drain<'_, HostPresentation> {
        self.presented.drain(..)
    }

    /// Takes the queued input: the one way the host seat's input reaches the app.
    pub(crate) fn drain_input(&mut self) -> std::vec::Drain<'_, InputEvent> {
        self.input.drain()
    }

    /// What made the host unusable since the last call, if anything: a buffer it failed to
    /// import.
    fn take_failure(&mut self) -> Option<HostError> {
        self.failure.take()
    }

    /// Where pointer positions go from now on: the app sets it once its output exists and
    /// again whenever the host geometry or the output scale changes.
    pub(crate) fn set_pointer_space(&mut self, space: PointerSpace) {
        self.input.set_pointer_space(space);
    }

    /// Makes and drops the pointer and the keyboard as the seat's capabilities change. A
    /// device that goes while it is on kokeWM's window leaves it first.
    fn follow_capabilities(
        &mut self,
        seat: &WlSeat,
        caps: wl_seat::Capability,
        qh: &QueueHandle<Self>,
    ) {
        match (&self.pointer, caps.contains(wl_seat::Capability::Pointer)) {
            (None, true) => {
                tracing::debug!("the host seat has a pointer");
                let pointer = seat.get_pointer(qh, ());
                self.relative_pointer = self
                    .relative_manager
                    .as_ref()
                    .map(|manager| manager.get_relative_pointer(&pointer, qh, ()));
                self.gestures = self
                    .gesture_manager
                    .as_ref()
                    .map(|manager| gestures::PointerGestures::new(manager, &pointer, qh));
                self.pointer = Some(pointer);
            }
            (Some(pointer), false) => {
                tracing::debug!("the host seat lost its pointer");
                if let Some(relative) = self.relative_pointer.take() {
                    relative.destroy();
                }
                if let Some(gestures) = self.gestures.take() {
                    gestures.destroy();
                }
                if pointer.version() >= 3 {
                    pointer.release();
                }
                self.pointer = None;
                self.input.pointer_left();
            }
            _ => {}
        }
        match (&self.keyboard, caps.contains(wl_seat::Capability::Keyboard)) {
            (None, true) => {
                tracing::debug!("the host seat has a keyboard");
                self.keyboard = Some(seat.get_keyboard(qh, ()));
            }
            (Some(keyboard), false) => {
                tracing::debug!("the host seat lost its keyboard");
                if keyboard.version() >= 3 {
                    keyboard.release();
                }
                self.keyboard = None;
                self.input.keyboard_left();
            }
            _ => {}
        }
    }

    fn bind_output(
        &mut self,
        registry: &WlRegistry,
        name: u32,
        version: u32,
        qh: &QueueHandle<Self>,
    ) {
        let key = HostOutputKey(name);
        let proxy = registry.bind(name, version.min(WL_OUTPUT_VERSION), qh, key);
        self.outputs.push(BoundOutput {
            key,
            proxy,
            name: None,
        });
    }

    /// The name of the output `key` for the log.
    fn output_name(&self, key: HostOutputKey) -> &str {
        self.outputs
            .iter()
            .find(|o| o.key == key)
            .map_or("?", BoundOutput::log_name)
    }

    /// The seat global `name`, if it is the bound seat's, is gone: its devices leave
    /// kokeWM's window (a host need not send leave first) and are released, then the seat.
    fn remove_seat(&mut self, name: u32, qh: &QueueHandle<Self>) {
        let Some(seat) = self.seat.take_if(|seat| seat.name == name) else {
            return;
        };
        tracing::warn!("the host removed its seat: no more input comes from the host");
        self.follow_capabilities(&seat.proxy, wl_seat::Capability::empty(), qh);
        if seat.proxy.version() >= 5 {
            seat.proxy.release();
        }
    }

    /// The output global `name` is gone: forget its proxy, and leave it if entered.
    fn remove_output(&mut self, name: u32) {
        let key = HostOutputKey(name);
        let Some(at) = self.outputs.iter().position(|o| o.key == key) else {
            return;
        };
        let output = self.outputs.remove(at);
        let name = output.log_name();
        tracing::debug!(output = key.0, name, "a host output was removed");
        if output.proxy.version() >= 3 {
            output.proxy.release();
        }
        if let Some(at) = self.entered.iter().position(|k| *k == key) {
            self.entered.remove(at);
            tracing::debug!(
                output = key.0,
                name,
                global_removed = true,
                "left a host output"
            );
            self.events.push(HostEvent::Left { output: key });
        }
    }
}

/// The user data of a `zwp_linux_buffer_params_v1`.
#[derive(Copy, Clone, Debug)]
enum ParamsPurpose {
    /// An asynchronous `create` of the start-up probe.
    Probe(ProbeKey),
    /// A `create_immed` of [`HostSurface::register_buffer`], for this buffer.
    Register(HostBufferId),
}

/// The user data of a `wl_buffer` the host created for an accepted probe.
#[derive(Debug)]
struct ProbeBuffer;

/// Numbers the surface commits, so that only the latest commit's frame callback counts.
#[derive(Debug, Default)]
struct CommitSequence {
    latest: Arc<AtomicU64>,
}

impl CommitSequence {
    /// The frame callback user data of the next commit, which becomes the latest.
    fn next(&self) -> FrameTicket {
        let seq = self.latest.fetch_add(1, Ordering::Relaxed) + 1;
        FrameTicket {
            seq,
            latest: self.reader(),
        }
    }

    /// A reader of the latest commit's number.
    fn reader(&self) -> LatestCommit {
        LatestCommit(Arc::clone(&self.latest))
    }
}

/// Reads the number of a [`WaylandHostWindow`]'s latest commit, also once the window has
/// moved on (into the presenter): the `commit=N` of the host's frame done log lines. The
/// commits that ask for a frame (with a buffer or without) count from 1; the window's first
/// commit, which asks for none, does not.
#[derive(Clone, Debug)]
pub(crate) struct LatestCommit(Arc<AtomicU64>);

impl LatestCommit {
    /// The latest commit's number; 0 before the first.
    pub(crate) fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// The user data of a frame callback: its commit and the window's latest commit.
#[derive(Debug)]
struct FrameTicket {
    seq: u64,
    latest: LatestCommit,
}

impl FrameTicket {
    fn latest(&self) -> u64 {
        self.latest.get()
    }

    fn is_latest(&self) -> bool {
        self.seq == self.latest()
    }
}

/// The user data of a presentation feedback: its commit's number.
#[derive(Debug)]
struct PresentationTicket(u64);

/// The states of an `xdg_toplevel.configure`, shown by their protocol names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ToplevelStates(Vec<u32>);

impl ToplevelStates {
    /// The names of the states by wire value, from 1 (xdg-shell v7).
    const NAMES: [&'static str; 13] = [
        "maximized",
        "fullscreen",
        "resizing",
        "activated",
        "tiled_left",
        "tiled_right",
        "tiled_top",
        "tiled_bottom",
        "suspended",
        "constrained_left",
        "constrained_right",
        "constrained_top",
        "constrained_bottom",
    ];

    /// Decodes the wire array of native-endian `u32`s; a trailing partial value is dropped.
    fn from_wire(bytes: &[u8]) -> Self {
        Self(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_ne_bytes(*c))
                .collect(),
        )
    }
}

impl fmt::Display for ToplevelStates {
    /// `[maximized, activated]`; a state without a known name as its number.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[")?;
        for (i, &state) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            let name = usize::try_from(state)
                .ok()
                .and_then(|s| s.checked_sub(1))
                .and_then(|index| Self::NAMES.get(index));
            match name {
                Some(name) => f.write_str(name)?,
                None => write!(f, "{state}")?,
            }
        }
        f.write_str("]")
    }
}

/// The host toplevel window: surface, xdg surface and toplevel, decoration, shortcuts
/// inhibitor, viewport and fractional scale. Dropping it destroys them and every registered
/// buffer.
#[derive(Debug)]
pub(crate) struct WaylandHostWindow {
    qh: QueueHandle<HostState>,
    surface: WlSurface,
    xdg_surface: XdgSurface,
    toplevel: XdgToplevel,
    decoration: Option<ZxdgToplevelDecorationV1>,
    shortcuts_inhibitor: Option<ZwpKeyboardShortcutsInhibitorV1>,
    viewport: WpViewport,
    fractional: WpFractionalScaleV1,
    dmabuf: ZwpLinuxDmabufV1,
    /// Asks for the feedback of each buffer commit, when the host's clock is kokeWM's.
    presentation: Option<WpPresentation>,
    accepted: FormatSet,
    buffers: HashMap<HostBufferId, RegisteredBuffer>,
    next_buffer: u32,
    commits: CommitSequence,
}

/// A buffer registered with the host, and the params of its registration, which live as
/// long as it does: the host's `failed` for a destroyed params never reaches kokeWM
/// (wayland-client drops the events of a destroyed object).
#[derive(Debug)]
struct RegisteredBuffer {
    buffer: WlBuffer,
    params: ZwpLinuxBufferParamsV1,
}

impl RegisteredBuffer {
    fn destroy(self) {
        self.buffer.destroy();
        self.params.destroy();
    }
}

impl WaylandHostWindow {
    /// A reader of the number of this window's latest commit.
    pub(crate) fn latest_commit(&self) -> LatestCommit {
        self.commits.reader()
    }
}

impl HostSurface for WaylandHostWindow {
    fn register_buffer(&mut self, buf: &Dmabuf) -> Result<HostBufferId, HostError> {
        let format = buf.format();
        if !self.accepted.contains(&format) {
            return Err(HostError::UnprobedFormat);
        }
        let id = HostBufferId(self.next_buffer);
        self.next_buffer = self.next_buffer.wrapping_add(1);
        let params = self
            .dmabuf
            .create_params(&self.qh, ParamsPurpose::Register(id));
        add_planes(&params, buf);
        let size = buf.size();
        let buffer = params.create_immed(
            size.w,
            size.h,
            format.code as u32,
            zwp_linux_buffer_params_v1::Flags::empty(),
            &self.qh,
            id,
        );
        self.buffers.insert(id, RegisteredBuffer { buffer, params });
        Ok(id)
    }

    fn unregister_buffer(&mut self, id: HostBufferId) {
        if let Some(registered) = self.buffers.remove(&id) {
            registered.destroy();
        }
    }

    fn commit_buffer(&mut self, id: HostBufferId, c: &HostCommit<'_>) -> Result<(), HostError> {
        let buffer = &self
            .buffers
            .get(&id)
            .ok_or(HostError::UnknownBuffer(id))?
            .buffer;
        let ticket = self.commits.next();
        if let Some(presentation) = &self.presentation {
            presentation.feedback(&self.surface, &self.qh, PresentationTicket(ticket.seq));
        }
        self.surface.attach(Some(buffer), 0, 0);
        for r in c.damage {
            self.surface
                .damage_buffer(r.loc.x, r.loc.y, r.size.w, r.size.h);
        }
        let dst = c.plan.viewport_dst;
        self.viewport.set_destination(dst.w(), dst.h());
        self.surface.frame(&self.qh, ticket);
        if let Some(serial) = c.plan.ack {
            self.xdg_surface.ack_configure(serial);
        }
        self.surface.commit();
        Ok(())
    }

    fn commit_without_buffer(&mut self, ack: Option<u32>) -> Result<(), HostError> {
        self.surface.frame(&self.qh, self.commits.next());
        if let Some(serial) = ack {
            self.xdg_surface.ack_configure(serial);
        }
        self.surface.commit();
        Ok(())
    }
}

impl Drop for WaylandHostWindow {
    fn drop(&mut self) {
        for (_, registered) in self.buffers.drain() {
            registered.destroy();
        }
        if let Some(decoration) = &self.decoration {
            decoration.destroy();
        }
        if let Some(inhibitor) = &self.shortcuts_inhibitor {
            inhibitor.destroy();
        }
        self.toplevel.destroy();
        self.xdg_surface.destroy();
        self.viewport.destroy();
        self.fractional.destroy();
        self.surface.destroy();
    }
}

/// What woke the host source.
#[derive(Debug)]
pub(crate) enum HostWake {
    /// Events may be pending in the queue.
    Ready,
    /// Reading from or writing to the host failed, or the host posted a protocol error;
    /// the source is removed.
    Lost(HostError),
}

/// The host connection as a calloop event source. Unlike a bare `WaylandSource`, a
/// connection failure or a protocol error from the host reaches the callback once (as
/// [`HostWake::Lost`]) and removes the source, instead of failing the whole event loop.
///
/// `WaylandSource` itself never reports a protocol error: it drops it when reading and
/// flushing, and the dead socket then stays readable, so the loop would spin.
#[derive(Debug)]
pub(crate) struct HostEventSource {
    inner: WaylandSource<HostState>,
    wake_token: Option<Token>,
    failure: Option<HostError>,
}

/// The loss of the host, from calloop's error.
fn lost(e: calloop::Error) -> HostError {
    match e {
        calloop::Error::IoError(e) => HostError::Lost(WaylandError::Io(e)),
        other => HostError::Lost(WaylandError::Io(io::Error::other(other))),
    }
}

impl HostEventSource {
    /// The protocol error the host posted, if any; the connection is then unusable.
    fn protocol_error(&self) -> Option<HostError> {
        let e = self.inner.connection().protocol_error()?;
        Some(HostError::Lost(WaylandError::Protocol(e)))
    }
}

impl EventSource for HostEventSource {
    type Event = HostWake;
    type Metadata = EventQueue<HostState>;
    /// `false` when the connection is unusable and the source should go.
    type Ret = bool;
    type Error = calloop::Error;

    const NEEDS_EXTRA_LIFECYCLE_EVENTS: bool = true;

    fn process_events<F>(
        &mut self,
        readiness: Readiness,
        token: Token,
        mut callback: F,
    ) -> Result<PostAction, Self::Error>
    where
        F: FnMut(HostWake, &mut EventQueue<HostState>) -> bool,
    {
        if let Some(e) = self.failure.take() {
            callback(HostWake::Lost(e), self.inner.queue());
            return Ok(PostAction::Remove);
        }
        if Some(token) == self.wake_token {
            return Ok(PostAction::Continue);
        }
        let mut alive = true;
        let result = self.inner.process_events(readiness, token, |(), queue| {
            alive = callback(HostWake::Ready, queue);
            Ok(0)
        });
        let failure = match result {
            Err(e) => lost(e),
            Ok(action) => match self.protocol_error() {
                Some(e) => e,
                None if alive => return Ok(action),
                None => return Ok(PostAction::Remove),
            },
        };
        if alive {
            callback(HostWake::Lost(failure), self.inner.queue());
        }
        Ok(PostAction::Remove)
    }

    fn register(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.wake_token = Some(factory.token());
        self.inner.register(poll, factory)
    }

    fn reregister(&mut self, poll: &mut Poll, factory: &mut TokenFactory) -> calloop::Result<()> {
        self.wake_token = Some(factory.token());
        self.inner.reregister(poll, factory)
    }

    fn unregister(&mut self, poll: &mut Poll) -> calloop::Result<()> {
        self.inner.unregister(poll)
    }

    fn before_sleep(&mut self) -> calloop::Result<Option<(Readiness, Token)>> {
        let failure = match self.protocol_error() {
            Some(e) => e,
            None => match self.inner.before_sleep() {
                Err(e) => lost(e),
                Ok(wake) => return Ok(wake),
            },
        };
        self.failure = Some(failure);
        Ok(self.wake_token.map(|t| (Readiness::EMPTY, t)))
    }

    fn before_handle_events(&mut self, events: calloop::EventIterator<'_>) {
        self.inner.before_handle_events(events);
    }
}

/// Inserts the host source into the loop. Its callback dispatches pending events into
/// `get(app)`, then calls `after(app, ..)`; dispatch errors, protocol errors from the host,
/// a buffer the host failed to import ([`HostError::ImportFailed`]) and disconnection are
/// passed to `after` as errors, once, and remove the source.
///
/// Events translated before insertion are passed on too: the first idle of the loop calls
/// `after(app, Ok(()))` when `get(app)` holds events.
pub(crate) fn insert_host_source<A: 'static>(
    src: HostEventSource,
    h: &LoopHandle<'static, A>,
    get: fn(&mut A) -> &mut HostState,
    after: fn(&mut A, Result<(), HostError>),
) -> Result<RegistrationToken, HostError> {
    let token = h
        .insert_source(src, move |wake, queue, app| match wake {
            HostWake::Ready => match queue.dispatch_pending(get(app)) {
                Ok(_) => match get(app).take_failure() {
                    None => {
                        after(app, Ok(()));
                        true
                    }
                    Some(e) => {
                        after(app, Err(e));
                        false
                    }
                },
                Err(e) => {
                    after(app, Err(HostError::Protocol(e)));
                    false
                }
            },
            HostWake::Lost(e) => {
                after(app, Err(e));
                false
            }
        })
        .map_err(|e| match e.error {
            calloop::Error::IoError(e) => HostError::Io(e),
            other => HostError::Io(io::Error::other(other)),
        })?;
    h.insert_idle(move |app| {
        let host = get(app);
        if !host.events.is_empty() || host.input.has_pending() || !host.presented.is_empty() {
            after(app, Ok(()));
        }
    });
    Ok(token)
}

impl Dispatch<WlRegistry, ()> for HostState {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => {
                if interface == WlOutput::interface().name {
                    state.bind_output(registry, name, version, qh);
                }
                state.advertised.push(Advertised {
                    name,
                    interface,
                    version,
                });
            }
            wl_registry::Event::GlobalRemove { name } => {
                state.advertised.retain(|g| g.name != name);
                state.remove_output(name);
                state.remove_seat(name, qh);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, HostOutputKey> for HostState {
    fn event(
        state: &mut Self,
        _: &WlOutput,
        event: wl_output::Event,
        key: &HostOutputKey,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = event {
            tracing::debug!(output = key.0, %name, "host output named");
            if let Some(output) = state.outputs.iter_mut().find(|o| o.key == *key) {
                output.name = Some(name);
            }
        }
    }
}

impl Dispatch<WlSurface, ()> for HostState {
    fn event(
        state: &mut Self,
        _: &WlSurface,
        event: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_surface::Event::Enter { output } => {
                let Some(&key) = output.data::<HostOutputKey>() else {
                    return;
                };
                if !state.entered.contains(&key) {
                    state.entered.push(key);
                    let name = state.output_name(key);
                    tracing::debug!(output = key.0, name, "entered a host output");
                    state.events.push(HostEvent::Entered { output: key });
                }
            }
            wl_surface::Event::Leave { output } => {
                let Some(&key) = output.data::<HostOutputKey>() else {
                    return;
                };
                if let Some(at) = state.entered.iter().position(|k| *k == key) {
                    state.entered.remove(at);
                    let name = state.output_name(key);
                    tracing::debug!(
                        output = key.0,
                        name,
                        global_removed = false,
                        "left a host output"
                    );
                    state.events.push(HostEvent::Left { output: key });
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, SyncDone> for HostState {
    fn event(
        _: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        done: &SyncDone,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            done.0.store(true, Ordering::Relaxed);
        }
    }
}

impl Dispatch<WlCallback, FrameTicket> for HostState {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        ticket: &FrameTicket,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            if ticket.is_latest() {
                tracing::trace!(commit = ticket.seq, "host frame done");
                state.events.push(HostEvent::FrameDone);
            } else {
                tracing::debug!(
                    commit = ticket.seq,
                    latest = ticket.latest(),
                    "dropped a stale host frame done"
                );
            }
        }
    }
}

impl Dispatch<WpPresentation, ()> for HostState {
    fn event(
        state: &mut Self,
        _: &WpPresentation,
        event: wp_presentation::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_presentation::Event::ClockId { clk_id } = event {
            state.presentation_clock = Some(clk_id);
        }
    }
}

impl Dispatch<WpPresentationFeedback, PresentationTicket> for HostState {
    fn event(
        state: &mut Self,
        _: &WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        ticket: &PresentationTicket,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let told = match event {
            wp_presentation_feedback::Event::Presented {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
                refresh,
                seq_hi,
                seq_lo,
                flags,
            } => HostPresentation::Presented {
                commit: ticket.0,
                // A host's nanoseconds past a second are not the protocol's: no carry.
                time: Duration::new(
                    (u64::from(tv_sec_hi) << 32) | u64::from(tv_sec_lo),
                    tv_nsec.min(999_999_999),
                ),
                refresh: Duration::from_nanos(refresh.into()),
                seq: (u64::from(seq_hi) << 32) | u64::from(seq_lo),
                flags: match flags {
                    WEnum::Value(kind) => kind.bits(),
                    WEnum::Unknown(bits) => bits,
                },
            },
            wp_presentation_feedback::Event::Discarded => {
                HostPresentation::Discarded { commit: ticket.0 }
            }
            _ => return,
        };
        tracing::trace!(commit = ticket.0, ?told, "host presentation feedback");
        state.presented.push(told);
    }
}

impl Dispatch<WlBuffer, HostBufferId> for HostState {
    fn event(
        state: &mut Self,
        _: &WlBuffer,
        event: wl_buffer::Event,
        id: &HostBufferId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            tracing::trace!(buffer = id.0, "host released a buffer");
            state.events.push(HostEvent::Released(*id));
        }
    }
}

impl Dispatch<WlBuffer, ProbeBuffer> for HostState {
    fn event(
        _: &mut Self,
        _: &WlBuffer,
        _: wl_buffer::Event,
        _: &ProbeBuffer,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgWmBase, ()> for HostState {
    fn event(
        _: &mut Self,
        wm_base: &XdgWmBase,
        event: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, ()> for HostState {
    fn event(
        state: &mut Self,
        _: &XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            let (width, height) = state.toplevel_size;
            tracing::debug!(
                serial,
                width,
                height,
                states = %state.toplevel_states,
                "host configure"
            );
            state.events.push(HostEvent::Configure {
                serial,
                width,
                height,
            });
        }
    }
}

impl Dispatch<XdgToplevel, ()> for HostState {
    fn event(
        state: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => {
                state.toplevel_size = (width, height);
                state.toplevel_states = ToplevelStates::from_wire(&states);
            }
            xdg_toplevel::Event::Close => state.events.push(HostEvent::CloseRequested),
            _ => {}
        }
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for HostState {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            match Scale120::from_wire(scale) {
                Ok(scale) => {
                    tracing::debug!(scale = scale.as_f64(), "host preferred scale");
                    state.events.push(HostEvent::PreferredScale(scale));
                }
                Err(e) => tracing::warn!(scale, error = %e, "ignoring the host's preferred scale"),
            }
        }
    }
}

impl Dispatch<ZwpLinuxDmabufFeedbackV1, ()> for HostState {
    fn event(
        state: &mut Self,
        _: &ZwpLinuxDmabufFeedbackV1,
        event: zwp_linux_dmabuf_feedback_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_linux_dmabuf_feedback_v1::Event;
        let feedback = &mut state.feedback;
        let device = |bytes: Vec<u8>| {
            <[u8; 8]>::try_from(bytes.as_slice())
                .map(u64::from_ne_bytes)
                .map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("a dev_t of {} bytes", bytes.len()),
                    )
                })
        };
        match event {
            Event::FormatTable { fd, size } => match read_format_table(fd, size) {
                Ok(table) => feedback.table = Some(table),
                Err(e) => feedback.fail(e),
            },
            Event::MainDevice { device: d } => match device(d) {
                Ok(d) => feedback.events.push(FeedbackEvent::MainDevice(d)),
                Err(e) => feedback.fail(e),
            },
            Event::TrancheTargetDevice { device: d } => match device(d) {
                Ok(d) => feedback.events.push(FeedbackEvent::TrancheTarget(d)),
                Err(e) => feedback.fail(e),
            },
            Event::TrancheFlags { flags } => {
                let bits = match flags {
                    WEnum::Value(f) => f.bits(),
                    WEnum::Unknown(bits) => bits,
                };
                feedback.events.push(FeedbackEvent::TrancheFlags(bits));
            }
            Event::TrancheFormats { indices } => {
                let indices = indices
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_ne_bytes(*c))
                    .collect();
                feedback.events.push(FeedbackEvent::TrancheFormats(indices));
            }
            Event::TrancheDone => feedback.events.push(FeedbackEvent::TrancheDone),
            Event::Done => feedback.events.push(FeedbackEvent::Done),
            _ => {}
        }
    }
}

/// Reads the format table with `pread` (the fd's file offset may be shared with other
/// clients of the host), as far as the tranches' u16 indices reach.
fn read_format_table(fd: OwnedFd, size: u32) -> io::Result<Vec<u8>> {
    let len = usize::try_from(size).map_err(io::Error::other)?;
    let mut table = vec![0; len.min(HostFormatTable::REACHABLE_BYTES)];
    File::from(fd).read_exact_at(&mut table, 0)?;
    Ok(table)
}

impl Dispatch<ZwpLinuxBufferParamsV1, ParamsPurpose> for HostState {
    fn event(
        state: &mut Self,
        _: &ZwpLinuxBufferParamsV1,
        event: zwp_linux_buffer_params_v1::Event,
        purpose: &ParamsPurpose,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match (event, *purpose) {
            (zwp_linux_buffer_params_v1::Event::Created { buffer }, ParamsPurpose::Probe(key)) => {
                if let Some(ledger) = &mut state.probe {
                    ledger.created(key);
                }
                state.probe_buffers.push(buffer);
            }
            (zwp_linux_buffer_params_v1::Event::Created { buffer }, ParamsPurpose::Register(_)) => {
                buffer.destroy();
            }
            (zwp_linux_buffer_params_v1::Event::Failed, ParamsPurpose::Probe(key)) => {
                if let Some(ledger) = &mut state.probe {
                    ledger.failed(key);
                }
            }
            (zwp_linux_buffer_params_v1::Event::Failed, ParamsPurpose::Register(id)) => {
                tracing::error!(buffer = id.0, "the host failed to import a buffer");
                state.failure.get_or_insert(HostError::ImportFailed(id));
            }
            _ => {}
        }
    }

    event_created_child!(HostState, ZwpLinuxBufferParamsV1, [
        zwp_linux_buffer_params_v1::EVT_CREATED_OPCODE => (WlBuffer, ProbeBuffer),
    ]);
}

impl Dispatch<WlSeat, ()> for HostState {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if !state
            .seat
            .as_ref()
            .is_some_and(|bound| bound.proxy == *seat)
        {
            return;
        }
        if let wl_seat::Event::Capabilities { capabilities } = event {
            let caps = match capabilities {
                WEnum::Value(caps) => caps,
                WEnum::Unknown(bits) => wl_seat::Capability::from_bits_truncate(bits),
            };
            state.follow_capabilities(seat, caps, qh);
        }
    }
}

/// The axis of a host scroll event; none for an axis this version of the protocol lacks.
fn scroll_axis(axis: WEnum<wl_pointer::Axis>) -> Option<ScrollAxis> {
    match axis {
        WEnum::Value(wl_pointer::Axis::HorizontalScroll) => Some(ScrollAxis::Horizontal),
        WEnum::Value(wl_pointer::Axis::VerticalScroll) => Some(ScrollAxis::Vertical),
        _ => None,
    }
}

impl Dispatch<WlPointer, ()> for HostState {
    fn event(
        state: &mut Self,
        pointer: &WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // A pointer dropped without `release` (before v3) may still send events.
        if state.pointer.as_ref() != Some(pointer) {
            return;
        }
        let input = &mut state.input;
        match event {
            wl_pointer::Event::Enter {
                serial,
                surface_x,
                surface_y,
                ..
            } => {
                tracing::debug!("the host pointer entered the window");
                // kokeWM draws its own cursor in the window (`app::cursor`).
                pointer.set_cursor(serial, None, 0, 0);
                input.pointer_entered(surface_x, surface_y);
            }
            wl_pointer::Event::Leave { .. } => {
                tracing::debug!("the host pointer left the window");
                input.pointer_left();
            }
            wl_pointer::Event::Motion {
                time,
                surface_x,
                surface_y,
            } => input.motion(time, surface_x, surface_y),
            wl_pointer::Event::Button {
                time,
                button,
                state: WEnum::Value(pressed),
                ..
            } => input.button(time, button, pressed == wl_pointer::ButtonState::Pressed),
            wl_pointer::Event::Axis { time, axis, value } => {
                if let Some(axis) = scroll_axis(axis) {
                    input.axis(time, axis, value);
                }
                if pointer.version() < 5 {
                    // No frames before v5: each axis event is a scroll of its own.
                    input.frame();
                }
            }
            wl_pointer::Event::Frame => input.frame(),
            wl_pointer::Event::AxisSource {
                axis_source: WEnum::Value(source),
            } => {
                let source = match source {
                    wl_pointer::AxisSource::Wheel => AxisSource::Wheel,
                    wl_pointer::AxisSource::Finger => AxisSource::Finger,
                    wl_pointer::AxisSource::WheelTilt => AxisSource::WheelTilt,
                    _ => AxisSource::Continuous,
                };
                input.axis_source(source);
            }
            wl_pointer::Event::AxisRelativeDirection {
                axis,
                direction: WEnum::Value(direction),
            } => {
                let direction = match direction {
                    wl_pointer::AxisRelativeDirection::Identical => {
                        AxisRelativeDirection::Identical
                    }
                    wl_pointer::AxisRelativeDirection::Inverted => AxisRelativeDirection::Inverted,
                    _ => return,
                };
                if let Some(axis) = scroll_axis(axis) {
                    input.axis_direction(axis, direction);
                }
            }
            wl_pointer::Event::AxisStop { time, axis } => {
                if let Some(axis) = scroll_axis(axis) {
                    input.axis_stop(time, axis);
                }
            }
            wl_pointer::Event::AxisDiscrete { axis, discrete } => {
                if let Some(axis) = scroll_axis(axis) {
                    input.axis_v120(axis, discrete.saturating_mul(120));
                }
            }
            wl_pointer::Event::AxisValue120 { axis, value120 } => {
                if let Some(axis) = scroll_axis(axis) {
                    input.axis_v120(axis, value120);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpRelativePointerV1, ()> for HostState {
    fn event(
        state: &mut Self,
        relative: &ZwpRelativePointerV1,
        event: zwp_relative_pointer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.relative_pointer.as_ref() != Some(relative) {
            return;
        }
        if let zwp_relative_pointer_v1::Event::RelativeMotion {
            utime_hi,
            utime_lo,
            dx,
            dy,
            dx_unaccel,
            dy_unaccel,
        } = event
        {
            let time_us = (u64::from(utime_hi) << 32) | u64::from(utime_lo);
            state
                .input
                .relative_motion(time_us, dx, dy, dx_unaccel, dy_unaccel);
        }
    }
}

impl Dispatch<WlKeyboard, ()> for HostState {
    fn event(
        state: &mut Self,
        keyboard: &WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // A keyboard dropped without `release` (before v3) may still send events.
        if state.keyboard.as_ref() != Some(keyboard) {
            return;
        }
        let input = &mut state.input;
        // The keymap's fd is closed unread and the modifiers and repeat information are
        // ignored: kokeWM reads the raw codes with its own xkb configuration (m2-plan 4.10).
        match event {
            wl_keyboard::Event::Enter { keys, .. } => {
                let keys: Vec<u32> = keys
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|k| u32::from_ne_bytes(*k))
                    .collect();
                tracing::debug!(held = keys.len(), "the host keyboard entered the window");
                input.keyboard_entered(&keys);
            }
            wl_keyboard::Event::Leave { .. } => {
                tracing::debug!("the host keyboard left the window");
                input.keyboard_left();
            }
            wl_keyboard::Event::Key {
                time,
                key,
                state: WEnum::Value(pressed),
                ..
            } => match pressed {
                wl_keyboard::KeyState::Pressed => input.key(time, key, true),
                wl_keyboard::KeyState::Released => input.key(time, key, false),
                // Repeats (v10) are kokeWM's own; the seat is bound at v8.
                _ => {}
            },
            _ => {}
        }
    }
}

impl Dispatch<ZwpKeyboardShortcutsInhibitorV1, ()> for HostState {
    fn event(
        _: &mut Self,
        _: &ZwpKeyboardShortcutsInhibitorV1,
        event: zwp_keyboard_shortcuts_inhibitor_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_keyboard_shortcuts_inhibitor_v1::Event::Active => {
                tracing::debug!("the host leaves its shortcuts to the window");
            }
            zwp_keyboard_shortcuts_inhibitor_v1::Event::Inactive => {
                tracing::debug!("the host takes its shortcuts again");
            }
            _ => {}
        }
    }
}

delegate_noop!(HostState: ignore WlCompositor);
delegate_noop!(HostState: ignore ZwpKeyboardShortcutsInhibitManagerV1);
delegate_noop!(HostState: ignore ZwpRelativePointerManagerV1);
delegate_noop!(HostState: ignore ZwpPointerGesturesV1);
delegate_noop!(HostState: ignore ZwpLinuxDmabufV1);
delegate_noop!(HostState: ignore WpFractionalScaleManagerV1);
delegate_noop!(HostState: ignore WpViewporter);
delegate_noop!(HostState: ignore WpViewport);
delegate_noop!(HostState: ignore ZxdgDecorationManagerV1);
delegate_noop!(HostState: ignore ZxdgToplevelDecorationV1);

#[cfg(test)]
impl HostConnection {
    /// Sends the queued requests, dispatches the host's replies, and has the host process
    /// the requests those replies caused (binds, pongs) too.
    fn roundtrip(&mut self) -> Result<(), HostError> {
        self.queue.roundtrip(&mut self.state)?;
        self.queue.roundtrip(&mut self.state)?;
        Ok(())
    }

    /// The registry names of the bound host outputs.
    fn bound_outputs(&self) -> Vec<HostOutputKey> {
        self.state.outputs.iter().map(|o| o.key).collect()
    }
}

#[cfg(test)]
mod input_tests;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use calloop::EventLoop;
    use koke_geom::{OutputLogical, Scale120, Size};
    use smithay::backend::allocator::{Allocator, Format, Fourcc, Modifier};
    use smithay::utils::Rectangle;
    use tracing::Level;
    use wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1;

    use super::{HostConnection, HostState, WaylandHostWindow, insert_host_source};
    use crate::backend::nested::window::CommitPlan;
    use crate::backend::nested::{
        HostBufferId, HostCommit, HostError, HostEvent, HostOutputKey, HostPresentation,
        HostSurface, NestedWindowConfig,
    };
    use crate::drm_modifiers::{I915_4_TILED, I915_4_TILED_DG2_RC_CCS};
    use crate::testkit::fake_wl_host::{
        CommitRecord, FAKE_MAIN_DEVICE, FakeHostConfig, FakeWaylandHost, HostScript, output_name,
    };
    use crate::testkit::log_capture::{CapturedLog, capture};
    use crate::testkit::memfd::MemfdAllocator;

    fn connect() -> (FakeWaylandHost, HostConnection) {
        let (host, stream) = FakeWaylandHost::spawn();
        let conn = HostConnection::from_stream(stream).expect("the fake host has every global");
        (host, conn)
    }

    fn window_config() -> NestedWindowConfig {
        NestedWindowConfig {
            title: "kokeWM nested".into(),
            app_id: "kokewm-nested".into(),
            initial: Size::new(1280, 800).expect("a valid size"),
            request_ssd: true,
        }
    }

    fn open(conn: &mut HostConnection) -> WaylandHostWindow {
        let window = conn
            .open_window(&window_config())
            .expect("the window opens");
        conn.roundtrip().expect("roundtrip");
        window
    }

    fn drain(conn: &mut HostConnection) -> Vec<HostEvent> {
        conn.state.drain_events().collect()
    }

    /// A roundtrip, and what it logged.
    fn logged_roundtrip(conn: &mut HostConnection) -> CapturedLog {
        capture(|| conn.roundtrip().expect("roundtrip")).1
    }

    fn count(requests: &[String], name: &str) -> usize {
        requests.iter().filter(|r| *r == name).count()
    }

    fn configure(host: &FakeWaylandHost, conn: &mut HostConnection, w: i32, h: i32) -> u32 {
        host.script(HostScript::Configure {
            width: w,
            height: h,
        });
        conn.roundtrip().expect("roundtrip");
        match drain(conn).as_slice() {
            [HostEvent::Configure { serial, .. }] => *serial,
            other => panic!("expected one configure, got {other:?}"),
        }
    }

    fn logical(w: i32, h: i32) -> Size<i32, OutputLogical> {
        Size::new(w, h).expect("a valid size")
    }

    fn probe(conn: &mut HostConnection, pairs: &[(Fourcc, Modifier)]) {
        conn.probe_imports(&mut MemfdAllocator::new(), pairs)
            .expect("the probe runs");
    }

    fn buffer(modifier: Modifier) -> smithay::backend::allocator::dmabuf::Dmabuf {
        MemfdAllocator::new()
            .create_buffer(64, 64, Fourcc::Xrgb8888, &[modifier])
            .expect("a memfd buffer")
    }

    #[test]
    fn connect_reports_caps_and_feedback() {
        let (host, mut conn) = connect();
        conn.roundtrip().expect("roundtrip");

        let caps = conn.caps();
        assert_eq!(caps.formats.main_device(), FAKE_MAIN_DEVICE);
        let linear = Format {
            code: Fourcc::Xrgb8888,
            modifier: Modifier::Linear,
        };
        assert!(caps.formats.formats().contains(&linear));
        let other_device = Format {
            code: Fourcc::Abgr8888,
            modifier: Modifier::Linear,
        };
        assert!(
            !caps.formats.formats().contains(&other_device),
            "the tranche of another device is not the host's"
        );
        assert!(
            !caps
                .formats
                .formats()
                .iter()
                .any(|f| f.modifier == Modifier::Invalid)
        );
        assert!(caps.ssd);
        assert!(caps.accepted.iter().next().is_none(), "nothing probed yet");
        let requests = host.requests();
        assert_eq!(count(&requests, "bind wl_output"), 1);
        assert_eq!(
            count(&requests, "zwp_linux_dmabuf_v1.get_default_feedback"),
            1
        );
        assert_eq!(count(&requests, "zwp_linux_dmabuf_feedback_v1.destroy"), 1);
    }

    #[test]
    fn missing_fractional_scale_or_viewporter_is_missing_global() {
        for (config, missing) in [
            (
                FakeHostConfig {
                    fractional_scale: false,
                    ..FakeHostConfig::default()
                },
                "wp_fractional_scale_manager_v1",
            ),
            (
                FakeHostConfig {
                    viewporter: false,
                    ..FakeHostConfig::default()
                },
                "wp_viewporter",
            ),
        ] {
            let (_host, stream) = FakeWaylandHost::spawn_with(config);
            match HostConnection::from_stream(stream) {
                Err(HostError::MissingGlobal(name)) => assert_eq!(name, missing),
                other => panic!("expected MissingGlobal({missing}), got {other:?}"),
            }
        }

        let (_host, stream) = FakeWaylandHost::spawn_with(FakeHostConfig {
            decoration: false,
            ..FakeHostConfig::default()
        });
        let conn = HostConnection::from_stream(stream).expect("decoration is optional");
        assert!(!conn.caps().ssd);
    }

    #[test]
    fn open_window_requests_ssd_viewport_and_fractional() {
        let (host, mut conn) = connect();
        let _window = open(&mut conn);

        let requests = host.requests();
        for name in [
            "wl_compositor.create_surface",
            "wp_fractional_scale_manager_v1.get_fractional_scale",
            "wp_viewporter.get_viewport",
            "xdg_wm_base.get_xdg_surface",
            "xdg_surface.get_toplevel",
            "xdg_toplevel.set_title",
            "xdg_toplevel.set_app_id",
            "zxdg_decoration_manager_v1.get_toplevel_decoration",
            "zxdg_toplevel_decoration_v1.set_mode",
        ] {
            assert_eq!(count(&requests, name), 1, "{name} in {requests:?}");
        }
        assert_eq!(
            host.decoration_mode(),
            Some(zxdg_toplevel_decoration_v1::Mode::ServerSide)
        );
        assert_eq!(
            host.commits(),
            [CommitRecord {
                buffer: None,
                damage: vec![],
                viewport_dst: None,
                acked_serial: None,
                frame_requested: false,
            }],
            "the first commit carries no buffer"
        );
    }

    #[test]
    fn configure_and_preferred_scale_become_host_events() {
        let (host, mut conn) = connect();
        let _window = open(&mut conn);

        host.script(HostScript::Configure {
            width: 800,
            height: 600,
        });
        host.script(HostScript::PreferredScale(180));
        conn.roundtrip().expect("roundtrip");

        let events = drain(&mut conn);
        let [
            HostEvent::Configure {
                width: 800,
                height: 600,
                ..
            },
            HostEvent::PreferredScale(scale),
        ] = events.as_slice()
        else {
            panic!("unexpected events {events:?}");
        };
        assert_eq!(*scale, Scale120::from_wire(180).expect("a valid scale"));
    }

    #[test]
    fn configure_is_logged_with_serial_size_and_states() {
        let (host, mut conn) = connect();
        let _window = open(&mut conn);

        host.script(HostScript::ConfigureWithStates {
            width: 800,
            height: 600,
            states: vec![1, 4, 99],
        });
        let events = logged_roundtrip(&mut conn);

        let serial = match drain(&mut conn).as_slice() {
            [HostEvent::Configure { serial, .. }] => *serial,
            other => panic!("expected one configure, got {other:?}"),
        };
        let [configure] = events.lines("host configure")[..] else {
            panic!("one configure line: {events:?}");
        };
        assert_eq!(configure.level, Level::DEBUG);
        assert_eq!(configure.field("serial"), Some(serial.to_string().as_str()));
        assert_eq!(configure.field("width"), Some("800"));
        assert_eq!(configure.field("height"), Some("600"));
        assert_eq!(
            configure.field("states"),
            Some("[maximized, activated, 99]")
        );
    }

    #[test]
    fn preferred_scale_is_logged_once_accepted() {
        let (host, mut conn) = connect();
        let _window = open(&mut conn);

        host.script(HostScript::PreferredScale(180));
        host.script(HostScript::PreferredScale(0));
        let events = logged_roundtrip(&mut conn);

        let [scale] = events.lines("host preferred scale")[..] else {
            panic!("only the valid scale is logged as preferred: {events:?}");
        };
        assert_eq!(scale.level, Level::DEBUG);
        assert_eq!(scale.field("scale"), Some("1.5"));
    }

    #[test]
    fn dispatch_never_acks_by_itself() {
        let (host, mut conn) = connect();
        let _window = open(&mut conn);

        configure(&host, &mut conn, 800, 600);
        configure(&host, &mut conn, 0, 0);
        host.script(HostScript::Ping);
        conn.roundtrip().expect("roundtrip");

        let requests = host.requests();
        assert_eq!(count(&requests, "xdg_surface.ack_configure"), 0);
        assert_eq!(count(&requests, "xdg_wm_base.pong"), 1);
        assert_eq!(host.commits().len(), 1, "only the initial commit");
    }

    #[test]
    fn ping_is_ponged_without_host_event() {
        let (host, mut conn) = connect();

        host.script(HostScript::Ping);
        conn.roundtrip().expect("roundtrip");

        assert_eq!(count(&host.requests(), "xdg_wm_base.pong"), 1);
        assert_eq!(drain(&mut conn), []);
    }

    #[test]
    fn enter_requires_bound_output() {
        let (host, mut conn) = connect();
        let _window = open(&mut conn);
        let [output] = conn.bound_outputs()[..] else {
            panic!("one bound output expected");
        };

        host.script(HostScript::Enter(0));
        host.script(HostScript::Leave(0));
        conn.roundtrip().expect("roundtrip");

        let requests = host.requests();
        let position = |name: &str| {
            requests
                .iter()
                .position(|r| r == name)
                .unwrap_or_else(|| panic!("{name} missing from {requests:?}"))
        };
        let (bind, surface) = (
            position("bind wl_output"),
            position("wl_compositor.create_surface"),
        );
        assert!(bind < surface, "bound at connect: {requests:?}");
        assert_eq!(
            drain(&mut conn),
            [HostEvent::Entered { output }, HostEvent::Left { output }]
        );
    }

    #[test]
    fn enter_and_leave_are_logged_with_the_output_name() {
        let (host, mut conn) = connect();
        let _window = open(&mut conn);
        let [output] = conn.bound_outputs()[..] else {
            panic!("one bound output expected");
        };

        host.script(HostScript::Enter(0));
        host.script(HostScript::Leave(0));
        let events = logged_roundtrip(&mut conn);

        let registry_name = output.0.to_string();
        for message in ["entered a host output", "left a host output"] {
            let [line] = events.lines(message)[..] else {
                panic!("one {message:?} line: {events:?}");
            };
            assert_eq!(line.level, Level::DEBUG);
            assert_eq!(line.field("output"), Some(registry_name.as_str()));
            assert_eq!(line.field("name"), Some(output_name(0).as_str()));
        }
    }

    #[test]
    fn later_output_global_is_bound() {
        let (host, mut conn) = connect();
        let _window = open(&mut conn);
        let first = conn.bound_outputs();

        host.script(HostScript::AddOutput(1));
        conn.roundtrip().expect("roundtrip");
        let later: Vec<HostOutputKey> = conn
            .bound_outputs()
            .into_iter()
            .filter(|o| !first.contains(o))
            .collect();
        let [output] = later[..] else {
            panic!("the later output must be bound: {later:?}");
        };
        host.script(HostScript::Enter(1));
        conn.roundtrip().expect("roundtrip");

        assert_eq!(count(&host.requests(), "bind wl_output"), 2);
        assert_eq!(drain(&mut conn), [HostEvent::Entered { output }]);
    }

    #[test]
    fn output_global_remove_synthesizes_leave() {
        let (host, mut conn) = connect();
        let _window = open(&mut conn);
        let [output] = conn.bound_outputs()[..] else {
            panic!("one bound output expected");
        };
        host.script(HostScript::AddOutput(1));
        host.script(HostScript::Enter(0));
        conn.roundtrip().expect("roundtrip");
        drain(&mut conn);

        host.script(HostScript::RemoveOutput(1));
        host.script(HostScript::RemoveOutput(0));
        conn.roundtrip().expect("roundtrip");

        assert_eq!(
            drain(&mut conn),
            [HostEvent::Left { output }],
            "only the entered output leaves"
        );
        assert_eq!(conn.bound_outputs(), []);
        assert_eq!(count(&host.requests(), "wl_output.release"), 2);
    }

    #[test]
    fn a_leave_synthesized_by_output_removal_is_logged_with_the_name() {
        let (host, mut conn) = connect();
        let _window = open(&mut conn);
        host.script(HostScript::AddOutput(1));
        host.script(HostScript::Enter(0));
        conn.roundtrip().expect("roundtrip");

        host.script(HostScript::RemoveOutput(1));
        host.script(HostScript::RemoveOutput(0));
        let events = logged_roundtrip(&mut conn);

        let removed: Vec<Option<&str>> = events
            .lines("a host output was removed")
            .iter()
            .map(|e| e.field("name"))
            .collect();
        assert_eq!(
            removed,
            [Some(output_name(1).as_str()), Some(output_name(0).as_str())]
        );
        let [left] = events.lines("left a host output")[..] else {
            panic!("only the entered output leaves: {events:?}");
        };
        assert_eq!(left.field("name"), Some(output_name(0).as_str()));
        assert_eq!(left.field("global_removed"), Some("true"));
    }

    #[test]
    fn stale_frame_callback_is_ignored() {
        let (host, mut conn) = connect();
        probe(&mut conn, &[(Fourcc::Xrgb8888, Modifier::Linear)]);
        let mut window = open(&mut conn);
        let serial = configure(&host, &mut conn, 800, 600);
        let id = window
            .register_buffer(&buffer(Modifier::Linear))
            .expect("a probed buffer");
        let damage = [Rectangle::from_size((64, 64).into())];
        for ack in [Some(serial), None] {
            let plan = CommitPlan {
                ack,
                viewport_dst: logical(800, 600),
            };
            window
                .commit_buffer(
                    id,
                    &HostCommit {
                        damage: &damage,
                        plan,
                    },
                )
                .expect("commit");
        }

        conn.roundtrip().expect("roundtrip");
        host.script(HostScript::FrameDone);
        conn.roundtrip().expect("roundtrip");
        assert_eq!(drain(&mut conn), [HostEvent::FrameDone]);

        // The done of a commit is in flight when a newer commit is made.
        let commit = |window: &mut WaylandHostWindow| {
            let plan = CommitPlan {
                ack: None,
                viewport_dst: logical(800, 600),
            };
            let c = HostCommit {
                damage: &damage,
                plan,
            };
            window.commit_buffer(id, &c).expect("commit");
        };
        commit(&mut window);
        conn.roundtrip().expect("roundtrip");
        host.script(HostScript::FrameDone);
        commit(&mut window);
        let events = logged_roundtrip(&mut conn);
        assert_eq!(drain(&mut conn), [], "the in-flight done is stale");
        let [stale] = events.lines("dropped a stale host frame done")[..] else {
            panic!("the stale done is logged: {events:?}");
        };
        assert_eq!(stale.level, Level::DEBUG);

        host.script(HostScript::FrameDone);
        let events = logged_roundtrip(&mut conn);
        assert_eq!(drain(&mut conn), [HostEvent::FrameDone]);
        let [done] = events.lines("host frame done")[..] else {
            panic!("the done is logged: {events:?}");
        };
        assert_eq!(done.level, Level::TRACE, "one per frame");
        assert!(events.lines("dropped a stale host frame done").is_empty());
    }

    /// The latest commit's number is the one the host's frame done is logged with, whether
    /// the commit carried a buffer or not; a commit that fails is not counted.
    #[test]
    fn the_latest_commit_is_numbered_as_frame_dones_are_logged() {
        let (host, mut conn) = connect();
        probe(&mut conn, &[(Fourcc::Xrgb8888, Modifier::Linear)]);
        let mut window = open(&mut conn);
        let latest = window.latest_commit();
        assert_eq!(latest.get(), 0, "the window's first commit is not counted");

        let serial = configure(&host, &mut conn, 800, 600);
        window.commit_without_buffer(Some(serial)).expect("commit");
        assert_eq!(latest.get(), 1);
        let id = window
            .register_buffer(&buffer(Modifier::Linear))
            .expect("a probed buffer");
        let damage = [Rectangle::from_size((64, 64).into())];
        let commit = HostCommit {
            damage: &damage,
            plan: CommitPlan {
                ack: None,
                viewport_dst: logical(800, 600),
            },
        };
        window.commit_buffer(id, &commit).expect("commit");
        let unknown = window
            .commit_buffer(HostBufferId(u32::MAX), &commit)
            .expect_err("not registered");
        assert!(
            matches!(unknown, HostError::UnknownBuffer(HostBufferId(u32::MAX))),
            "{unknown}"
        );
        assert_eq!(latest.get(), 2, "the failed commit is not counted");

        conn.roundtrip().expect("roundtrip");
        host.script(HostScript::FrameDone);
        let events = logged_roundtrip(&mut conn);
        let [done] = events.lines("host frame done")[..] else {
            panic!("the done is logged: {events:?}");
        };
        assert_eq!(done.field("commit"), Some("2"));
    }

    #[test]
    fn release_names_the_registered_buffer() {
        let (host, mut conn) = connect();
        probe(&mut conn, &[(Fourcc::Xrgb8888, Modifier::Linear)]);
        let mut window = open(&mut conn);
        let serial = configure(&host, &mut conn, 64, 64);
        let first = window
            .register_buffer(&buffer(Modifier::Linear))
            .expect("registered");
        let second = window
            .register_buffer(&buffer(Modifier::Linear))
            .expect("registered");
        let damage = [Rectangle::from_size((64, 64).into())];
        for (id, ack) in [(first, Some(serial)), (second, None)] {
            let plan = CommitPlan {
                ack,
                viewport_dst: logical(64, 64),
            };
            window
                .commit_buffer(
                    id,
                    &HostCommit {
                        damage: &damage,
                        plan,
                    },
                )
                .expect("commit");
        }
        conn.roundtrip().expect("roundtrip");

        host.script(HostScript::ReleaseCommitted(2));
        host.script(HostScript::ReleaseCommitted(1));
        let events = logged_roundtrip(&mut conn);

        assert_ne!(first, second);
        assert_eq!(
            drain(&mut conn),
            [HostEvent::Released(second), HostEvent::Released(first)]
        );
        let released: Vec<(Level, Option<&str>)> = events
            .lines("host released a buffer")
            .iter()
            .map(|e| (e.level, e.field("buffer")))
            .collect();
        assert_eq!(
            released,
            [
                (Level::TRACE, Some(second.0.to_string().as_str())),
                (Level::TRACE, Some(first.0.to_string().as_str())),
            ],
            "one per frame"
        );
    }

    #[test]
    fn accepted_async_create_buffer_is_destroyed() {
        let (host, mut conn) = connect();

        probe(
            &mut conn,
            &[
                (Fourcc::Xrgb8888, Modifier::Linear),
                (Fourcc::Argb8888, Modifier::Linear),
            ],
        );
        conn.roundtrip().expect("roundtrip");

        let requests = host.requests();
        assert_eq!(count(&requests, "zwp_linux_buffer_params_v1.create"), 2);
        assert_eq!(count(&requests, "zwp_linux_buffer_params_v1.destroy"), 2);
        assert_eq!(count(&requests, "wl_buffer.destroy"), 2);
        let accepted: Vec<Format> = conn.caps().accepted.iter().copied().collect();
        assert_eq!(accepted.len(), 2, "{accepted:?}");
    }

    #[test]
    fn rejected_async_create_never_reaches_create_immed() {
        let (host, mut conn) = connect();
        host.script(HostScript::RejectModifier(u64::from(I915_4_TILED)));

        probe(
            &mut conn,
            &[
                (Fourcc::Xrgb8888, Modifier::Linear),
                (Fourcc::Xrgb8888, I915_4_TILED),
            ],
        );
        let mut window = open(&mut conn);
        let rejected = window.register_buffer(&buffer(I915_4_TILED));
        let accepted = window.register_buffer(&buffer(Modifier::Linear));
        conn.roundtrip().expect("the host did not kill the client");

        assert!(
            matches!(rejected, Err(HostError::UnprobedFormat)),
            "{rejected:?}"
        );
        assert!(accepted.is_ok(), "{accepted:?}");
        let requests = host.requests();
        assert_eq!(count(&requests, "zwp_linux_buffer_params_v1.create"), 2);
        assert_eq!(
            count(&requests, "zwp_linux_buffer_params_v1.create_immed"),
            1
        );
        assert_eq!(
            count(&requests, "wl_buffer.destroy"),
            1,
            "the accepted probe"
        );
    }

    #[test]
    fn unprobed_modifier_register_fails() {
        let (host, mut conn) = connect();
        probe(&mut conn, &[(Fourcc::Xrgb8888, Modifier::Linear)]);
        let mut window = open(&mut conn);

        let result = window.register_buffer(&buffer(I915_4_TILED_DG2_RC_CCS));
        conn.roundtrip().expect("roundtrip");

        assert!(
            matches!(result, Err(HostError::UnprobedFormat)),
            "{result:?}"
        );
        let requests = host.requests();
        assert_eq!(
            count(&requests, "zwp_linux_dmabuf_v1.create_params"),
            1,
            "the probe only"
        );
        assert_eq!(
            count(&requests, "zwp_linux_buffer_params_v1.create_immed"),
            0
        );
    }

    #[test]
    fn commit_request_order_is_attach_damage_viewport_frame_ack_commit() {
        let (host, mut conn) = connect();
        probe(&mut conn, &[(Fourcc::Xrgb8888, Modifier::Linear)]);
        let mut window = open(&mut conn);
        let serial = configure(&host, &mut conn, 800, 600);
        let id = window
            .register_buffer(&buffer(Modifier::Linear))
            .expect("registered");
        let damage = [
            Rectangle::new((1, 2).into(), (3, 4).into()),
            Rectangle::new((10, 20).into(), (30, 40).into()),
        ];
        let plan = CommitPlan {
            ack: Some(serial),
            viewport_dst: logical(800, 600),
        };

        window
            .commit_buffer(
                id,
                &HostCommit {
                    damage: &damage,
                    plan,
                },
            )
            .expect("commit");
        conn.roundtrip().expect("the ack is of a pending serial");

        let requests = host.requests();
        let tail: Vec<&str> = requests
            .iter()
            .rev()
            .take(7)
            .rev()
            .map(String::as_str)
            .collect();
        assert_eq!(
            tail,
            [
                "wl_surface.attach",
                "wl_surface.damage_buffer",
                "wl_surface.damage_buffer",
                "wp_viewport.set_destination",
                "wl_surface.frame",
                "xdg_surface.ack_configure",
                "wl_surface.commit",
            ]
        );
        let commits = host.commits();
        let last = commits.last().expect("a commit");
        assert!(last.buffer.is_some());
        assert_eq!(last.damage, [(1, 2, 3, 4), (10, 20, 30, 40)]);
        assert_eq!(last.viewport_dst, Some((800, 600)));
        assert_eq!(last.acked_serial, Some(serial));
        assert!(last.frame_requested);
    }

    #[test]
    fn bufferless_commit_carries_state_only_ack() {
        let (host, mut conn) = connect();
        let mut window = open(&mut conn);
        let serial = configure(&host, &mut conn, 800, 600);

        window.commit_without_buffer(Some(serial)).expect("commit");
        window.commit_without_buffer(None).expect("commit");
        conn.roundtrip().expect("the ack is of a pending serial");

        let requests = host.requests();
        let tail: Vec<&str> = requests
            .iter()
            .rev()
            .take(5)
            .rev()
            .map(String::as_str)
            .collect();
        assert_eq!(
            tail,
            [
                "wl_surface.frame",
                "xdg_surface.ack_configure",
                "wl_surface.commit",
                "wl_surface.frame",
                "wl_surface.commit",
            ]
        );
        let commits = host.commits();
        let [.., acked, plain] = commits.as_slice() else {
            panic!("two bufferless commits expected: {commits:?}");
        };
        let bufferless = |acked_serial| CommitRecord {
            buffer: None,
            damage: vec![],
            viewport_dst: None,
            acked_serial,
            frame_requested: true,
        };
        assert_eq!(*acked, bufferless(Some(serial)));
        assert_eq!(*plain, bufferless(None));
    }

    #[test]
    fn acking_an_unknown_serial_is_fatal_like_wlroots() {
        let (host, mut conn) = connect();
        let mut window = open(&mut conn);
        let serial = configure(&host, &mut conn, 800, 600);

        window
            .commit_without_buffer(Some(serial + 100))
            .expect("sent");

        assert!(conn.roundtrip().is_err(), "the fake host kills the client");
    }

    #[test]
    fn unregister_sends_one_destroy() {
        let (host, mut conn) = connect();
        probe(&mut conn, &[(Fourcc::Xrgb8888, Modifier::Linear)]);
        let mut window = open(&mut conn);
        let id = window
            .register_buffer(&buffer(Modifier::Linear))
            .expect("registered");
        conn.roundtrip().expect("roundtrip");
        let before = count(&host.requests(), "wl_buffer.destroy");

        window.unregister_buffer(id);
        window.unregister_buffer(id);
        conn.roundtrip().expect("roundtrip");

        assert_eq!(count(&host.requests(), "wl_buffer.destroy"), before + 1);
    }

    struct App {
        host: HostState,
        events: Vec<HostEvent>,
        results: Vec<Result<(), String>>,
    }

    impl App {
        fn host(&mut self) -> &mut HostState {
            &mut self.host
        }

        fn after(&mut self, result: Result<(), HostError>) {
            self.events.extend(self.host.drain_events());
            self.results.push(result.map_err(|e| e.to_string()));
        }
    }

    fn app_loop(conn: HostConnection) -> (EventLoop<'static, App>, App) {
        let (source, host) = conn.into_event_source();
        let event_loop = EventLoop::try_new().expect("an event loop");
        insert_host_source(source, &event_loop.handle(), App::host, App::after)
            .expect("the host source");
        let app = App {
            host,
            events: Vec::new(),
            results: Vec::new(),
        };
        (event_loop, app)
    }

    fn pump_until(event_loop: &mut EventLoop<'static, App>, app: &mut App, done: fn(&App) -> bool) {
        for _ in 0..50 {
            if done(app) {
                return;
            }
            event_loop
                .dispatch(Some(Duration::from_millis(100)), app)
                .expect("the loop dispatches");
        }
        assert!(
            done(app),
            "timed out: events {:?}, results {:?}",
            app.events,
            app.results
        );
    }

    #[test]
    fn insert_host_source_dispatches_into_substate() {
        let (host, mut conn) = connect();
        let _window = open(&mut conn);
        let (mut event_loop, mut app) = app_loop(conn);

        host.script(HostScript::Configure {
            width: 640,
            height: 480,
        });
        pump_until(&mut event_loop, &mut app, |app| !app.events.is_empty());

        assert!(
            matches!(
                app.events[..],
                [HostEvent::Configure {
                    width: 640,
                    height: 480,
                    ..
                }]
            ),
            "{:?}",
            app.events
        );
        assert!(app.results.iter().all(Result::is_ok), "{:?}", app.results);
    }

    #[test]
    fn close_and_disconnect_become_events() {
        let (host, mut conn) = connect();
        let _window = open(&mut conn);
        let (mut event_loop, mut app) = app_loop(conn);

        host.script(HostScript::Close);
        pump_until(&mut event_loop, &mut app, |app| !app.events.is_empty());
        drop(host);
        pump_until(&mut event_loop, &mut app, |app| {
            app.results.iter().any(Result::is_err)
        });

        assert_eq!(app.events, [HostEvent::CloseRequested]);
        assert_eq!(
            app.results.iter().filter(|r| r.is_err()).count(),
            1,
            "the loss is reported once: {:?}",
            app.results
        );
    }

    #[test]
    fn protocol_error_becomes_lost_once() {
        let (host, mut conn) = connect();
        let mut window = open(&mut conn);
        let serial = configure(&host, &mut conn, 800, 600);
        let (mut event_loop, mut app) = app_loop(conn);

        window
            .commit_without_buffer(Some(serial + 100))
            .expect("sent");
        pump_until(&mut event_loop, &mut app, |app| {
            app.results.iter().any(Result::is_err)
        });
        for _ in 0..5 {
            event_loop
                .dispatch(Some(Duration::from_millis(10)), &mut app)
                .expect("the loop dispatches");
        }

        let errors: Vec<&String> = app
            .results
            .iter()
            .filter_map(|r| r.as_ref().err())
            .collect();
        let [error] = errors[..] else {
            panic!("the protocol error is reported once: {:?}", app.results);
        };
        assert!(error.contains("wrong configure serial"), "{error}");
    }

    /// A host may answer a `create_immed` with `failed` instead of a protocol error
    /// (linux-dmabuf allows both; Hyprland does so): kokeWM keeps the params to hear it, and
    /// the host is lost, as it is when a wlroots host kills the client (B10-10).
    #[test]
    fn failed_create_immed_is_host_loss() {
        let (host, mut conn) = connect();
        probe(&mut conn, &[(Fourcc::Xrgb8888, Modifier::Linear)]);
        host.script(HostScript::FailImmed(u64::from(Modifier::Linear)));
        let mut window = open(&mut conn);
        let id = window
            .register_buffer(&buffer(Modifier::Linear))
            .expect("a probed pair is sent");
        let (mut event_loop, mut app) = app_loop(conn);

        pump_until(&mut event_loop, &mut app, |app| {
            app.results.iter().any(Result::is_err)
        });

        let errors: Vec<&String> = app
            .results
            .iter()
            .filter_map(|r| r.as_ref().err())
            .collect();
        assert_eq!(errors, [&HostError::ImportFailed(id).to_string()]);
        assert_eq!(
            count(&host.requests(), "zwp_linux_buffer_params_v1.destroy"),
            1,
            "the probe's params only: the registration's live on"
        );
    }

    #[test]
    fn events_translated_before_insertion_reach_after() {
        let (host, mut conn) = connect();
        let _window = open(&mut conn);
        host.script(HostScript::Configure {
            width: 640,
            height: 480,
        });
        conn.roundtrip().expect("roundtrip");
        let (mut event_loop, mut app) = app_loop(conn);

        event_loop
            .dispatch(Some(Duration::ZERO), &mut app)
            .expect("the loop dispatches");

        assert!(
            matches!(
                app.events[..],
                [HostEvent::Configure {
                    width: 640,
                    height: 480,
                    ..
                }]
            ),
            "{:?}",
            app.events
        );
        assert_eq!(app.results, [Ok(())]);
    }

    /// Commits a registered buffer with `window`, acking `serial`; returns the commit's
    /// number.
    fn commit_a_buffer(window: &mut WaylandHostWindow, serial: Option<u32>) -> u64 {
        let id = window
            .register_buffer(&buffer(Modifier::Linear))
            .expect("registered");
        let plan = CommitPlan {
            ack: serial,
            viewport_dst: logical(800, 600),
        };
        window
            .commit_buffer(id, &HostCommit { damage: &[], plan })
            .expect("commit");
        window.latest_commit().get()
    }

    /// F2: a host whose presentation clock is CLOCK_MONOTONIC is asked for the feedback of
    /// each buffer commit (before the commit's other requests), and what it tells comes out
    /// apart from the host events, with the commit's number; commits without a buffer ask
    /// for none.
    #[test]
    fn the_hosts_presentation_feedback_of_each_buffer_commit_comes_with_its_number() {
        let (host, mut conn) = connect();
        assert!(
            conn.caps().presentation,
            "the fake host's clock is monotonic"
        );
        probe(&mut conn, &[(Fourcc::Xrgb8888, Modifier::Linear)]);
        let mut window = open(&mut conn);
        let serial = configure(&host, &mut conn, 800, 600);

        let first = commit_a_buffer(&mut window, Some(serial));
        window.commit_without_buffer(None).expect("commit");
        let second = commit_a_buffer(&mut window, None);
        conn.roundtrip().expect("roundtrip");
        let requests = host.requests();
        assert_eq!(count(&requests, "wp_presentation.feedback"), 2);
        let feedback_at = requests
            .iter()
            .position(|r| r == "wp_presentation.feedback")
            .expect("a feedback request");
        assert_eq!(
            requests[feedback_at + 1],
            "wl_surface.attach",
            "{requests:?}"
        );

        let time = Duration::new(5, 250);
        host.script(HostScript::PresentFeedback {
            time,
            refresh_ns: 16_666_666,
            seq: (7 << 32) | 9,
            flags: 0b1111,
        });
        host.script(HostScript::DiscardFeedback);
        conn.roundtrip().expect("roundtrip");

        assert_eq!(
            conn.state.drain_presentation().collect::<Vec<_>>(),
            [
                HostPresentation::Presented {
                    commit: first,
                    time,
                    refresh: Duration::from_nanos(16_666_666),
                    seq: (7 << 32) | 9,
                    flags: 0b1111,
                },
                HostPresentation::Discarded { commit: second },
            ]
        );
        assert_eq!(drain(&mut conn), [], "no host events");
    }

    /// F2: a host whose presentation clock is not kokeWM's, or that has no wp_presentation,
    /// is not asked for feedback.
    #[test]
    fn a_host_without_a_monotonic_presentation_clock_is_not_asked_for_feedback() {
        for presentation_clock in [Some(0), None] {
            let (host, stream) = FakeWaylandHost::spawn_with(FakeHostConfig {
                presentation_clock,
                ..FakeHostConfig::default()
            });
            let mut conn = HostConnection::from_stream(stream).expect("the fake host");
            assert!(!conn.caps().presentation, "{presentation_clock:?}");
            probe(&mut conn, &[(Fourcc::Xrgb8888, Modifier::Linear)]);
            let mut window = open(&mut conn);
            let serial = configure(&host, &mut conn, 800, 600);
            commit_a_buffer(&mut window, Some(serial));
            conn.roundtrip().expect("roundtrip");
            assert_eq!(
                count(&host.requests(), "wp_presentation.feedback"),
                0,
                "{presentation_clock:?}"
            );
        }
    }

    /// The tranches index the format table with u16s: what lies beyond 65536 entries of 16
    /// bytes is never read, however large the size the host gives.
    #[test]
    fn a_format_table_is_read_only_as_far_as_u16_indices_reach() {
        use std::os::unix::fs::FileExt as _;

        let reachable = (usize::from(u16::MAX) + 1) * 16;
        let size: u32 = 2 << 20;
        let fd =
            rustix::fs::memfd_create("table", rustix::fs::MemfdFlags::CLOEXEC).expect("a memfd");
        let file = std::fs::File::from(fd);
        file.set_len(u64::from(size)).expect("a sparse table");
        let entry: [u8; 16] = std::array::from_fn(|i| u8::try_from(i).unwrap() + 1);
        file.write_all_at(&entry, 0).unwrap();

        let table = super::read_format_table(file.into(), size).expect("the table is read");

        assert_eq!(table.len(), reachable);
        assert_eq!(table[..16], entry);
    }

    /// A short limit for the tests of hosts that never answer.
    const SHORT: Duration = Duration::from_millis(100);

    /// A host that took the connection but never answers (a stopped one, say) ends the
    /// start-up at the limit: until the event loop runs, nothing reads the signals that
    /// would end kokewm.
    #[test]
    fn a_host_that_never_answers_ends_the_start_up_at_the_limit() {
        let (silent, stream) = std::os::unix::net::UnixStream::pair().expect("a socket pair");
        let (tx, rx) = std::sync::mpsc::channel();
        let start = std::thread::spawn(move || {
            let connected = HostConnection::from_stream_within(stream, SHORT);
            let _ = tx.send(connected.err());
        });

        let ended = rx.recv_timeout(Duration::from_secs(5));

        drop(silent);
        start.join().expect("the start-up does not panic");
        assert!(
            matches!(ended, Ok(Some(HostError::Unanswered(limit))) if limit == SHORT),
            "{ended:?}"
        );
    }

    /// The probe's roundtrip has the same limit, and it still cleans up after itself.
    #[test]
    fn a_probe_the_host_never_answers_ends_at_the_limit() {
        let (host, mut conn) = connect();
        conn.answer_wait = SHORT;
        host.script(HostScript::Stall);
        // A probe that waited on regardless would hang the test: the host goes after 5 s
        // at the latest, which loses the connection instead.
        let (probed, watched) = std::sync::mpsc::channel::<()>();
        let watchdog = std::thread::spawn(move || {
            let _ = watched.recv_timeout(Duration::from_secs(5));
            drop(host);
        });

        let probe = conn.probe_imports(
            &mut MemfdAllocator::new(),
            &[(Fourcc::Xrgb8888, Modifier::Linear)],
        );

        drop(probed);
        watchdog.join().expect("the host stops");
        assert!(
            matches!(probe, Err(HostError::Unanswered(limit)) if limit == SHORT),
            "{probe:?}"
        );
        assert!(conn.state.probe.is_none());
        assert!(conn.state.probe_buffers.is_empty());
    }
}
