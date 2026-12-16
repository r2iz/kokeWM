// SPDX-License-Identifier: GPL-3.0-or-later
//! Raw wayland-client protocol layer for the host toplevel: globals, dmabuf feedback, import
//! probing, the window objects, and translation of host events into `HostEvent`s.
//!
//! Dispatch never acks a configure (acks ride on commits, see `window`); the only immediate
//! reply is `xdg_wm_base.pong`.

use crate::formats::{FeedbackEvent, HostFormats};
use crate::gbm_alloc::GbmBuffer;
use std::collections::HashMap;
use std::os::fd::AsFd;
use std::time::Duration;
use wayland_client::protocol::{
    wl_buffer::{self, WlBuffer},
    wl_callback::{self, WlCallback},
    wl_compositor::WlCompositor,
    wl_output::{self, WlOutput},
    wl_registry::{self, WlRegistry},
    wl_surface::{self, WlSurface},
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, event_created_child,
};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_buffer_params_v1::{self, ZwpLinuxBufferParamsV1},
    zwp_linux_dmabuf_feedback_v1::{self, ZwpLinuxDmabufFeedbackV1},
    zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
};
use wayland_protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
    zxdg_toplevel_decoration_v1::{self, ZxdgToplevelDecorationV1},
};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};

#[derive(Debug)]
pub enum HostEvent {
    Configure {
        serial: u32,
        width: i32,
        height: i32,
        states: Vec<&'static str>,
    },
    PreferredScale(u32),
    Entered(String),
    Left(String),
    FrameDone(u64),
    Released(u64),
    CloseRequested,
}

#[derive(Debug)]
pub enum HostError {
    Connect(String),
    MissingGlobal(&'static str),
    Protocol(String),
    Feedback(String),
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HostError::Connect(e) => write!(f, "cannot connect to the host: {e}"),
            HostError::MissingGlobal(g) => write!(f, "host lacks required global {g}"),
            HostError::Protocol(e) => write!(f, "host protocol error: {e}"),
            HostError::Feedback(e) => write!(f, "bad dmabuf feedback: {e}"),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum BufferTag {
    Probe,
    Slot(u64),
}

#[derive(Default)]
pub struct HostState {
    globals: Vec<(u32, String, u32)>,
    live_outputs: bool,
    outputs: Vec<(u32, WlOutput)>,
    output_names: HashMap<u32, String>,
    entered: Vec<u32>,
    events: Vec<HostEvent>,
    toplevel: (i32, i32, Vec<&'static str>),
    feedback: Vec<FeedbackEvent>,
    feedback_table: Option<Vec<u8>>,
    probe: HashMap<usize, bool>,
    latest_frame: u64,
}

impl HostState {
    fn output_label(&self, name: u32) -> String {
        self.output_names
            .get(&name)
            .cloned()
            .unwrap_or_else(|| format!("output#{name}"))
    }

    fn bind_output(&mut self, reg: &WlRegistry, name: u32, version: u32, qh: &QueueHandle<Self>) {
        let o: WlOutput = reg.bind(name, version.min(4), qh, name);
        println!("host: bound wl_output global {name} v{}", version.min(4));
        self.outputs.push((name, o));
    }
}

pub struct Window {
    pub surface: WlSurface,
    xdg_surface: XdgSurface,
    toplevel: XdgToplevel,
    viewport: WpViewport,
    _fractional: WpFractionalScaleV1,
    _decoration: Option<ZxdgToplevelDecorationV1>,
}

pub struct Host {
    conn: Connection,
    queue: EventQueue<HostState>,
    qh: QueueHandle<HostState>,
    pub state: HostState,
    compositor: WlCompositor,
    wm_base: XdgWmBase,
    dmabuf: ZwpLinuxDmabufV1,
    fractional: WpFractionalScaleManagerV1,
    viewporter: WpViewporter,
    decoration: Option<ZxdgDecorationManagerV1>,
    frame_seq: u64,
}

impl Host {
    /// Connects via WAYLAND_DISPLAY, binds the required globals and every wl_output, and reads the
    /// default dmabuf feedback.
    pub fn connect() -> Result<Self, HostError> {
        let conn = Connection::connect_to_env().map_err(|e| HostError::Connect(e.to_string()))?;
        let mut queue = conn.new_event_queue();
        let qh = queue.handle();
        let reg = conn.display().get_registry(&qh, ());
        let mut state = HostState::default();
        queue
            .roundtrip(&mut state)
            .map_err(|e| HostError::Protocol(e.to_string()))?;
        let find = |iface: &'static str, min: u32| -> Result<(u32, u32), HostError> {
            state
                .globals
                .iter()
                .find(|g| g.1 == iface && g.2 >= min)
                .map(|g| (g.0, g.2))
                .ok_or(HostError::MissingGlobal(iface))
        };
        let (n, _) = find("wl_compositor", 4)?;
        let compositor: WlCompositor = reg.bind(n, 4, &qh, ());
        let (n, _) = find("xdg_wm_base", 1)?;
        let wm_base: XdgWmBase = reg.bind(n, 1, &qh, ());
        let (n, _) = find("zwp_linux_dmabuf_v1", 4)?;
        let dmabuf: ZwpLinuxDmabufV1 = reg.bind(n, 4, &qh, ());
        let (n, _) = find("wp_fractional_scale_manager_v1", 1)?;
        let fractional: WpFractionalScaleManagerV1 = reg.bind(n, 1, &qh, ());
        let (n, _) = find("wp_viewporter", 1)?;
        let viewporter: WpViewporter = reg.bind(n, 1, &qh, ());
        let decoration = find("zxdg_decoration_manager_v1", 1)
            .ok()
            .map(|(n, _)| reg.bind(n, 1, &qh, ()));
        let outputs: Vec<(u32, u32)> = state
            .globals
            .iter()
            .filter(|g| g.1 == "wl_output")
            .map(|g| (g.0, g.2))
            .collect();
        if outputs.is_empty() {
            return Err(HostError::MissingGlobal("wl_output"));
        }
        for (name, version) in outputs {
            state.bind_output(&reg, name, version, &qh);
        }
        state.live_outputs = true;
        let fb = dmabuf.get_default_feedback(&qh, ());
        for _ in 0..50 {
            queue
                .roundtrip(&mut state)
                .map_err(|e| HostError::Protocol(e.to_string()))?;
            if state.feedback.last() == Some(&FeedbackEvent::Done) {
                break;
            }
        }
        fb.destroy();
        Ok(Self {
            conn,
            queue,
            qh,
            state,
            compositor,
            wm_base,
            dmabuf,
            fractional,
            viewporter,
            decoration,
            frame_seq: 0,
        })
    }

    pub fn formats(&self) -> Result<HostFormats, HostError> {
        let table = self
            .state
            .feedback_table
            .as_deref()
            .ok_or(HostError::Feedback("no format table".into()))?;
        HostFormats::parse(table, &self.state.feedback)
            .map_err(|e| HostError::Feedback(format!("{e:?}")))
    }

    fn params(&self, b: &GbmBuffer, key: Option<usize>) -> ZwpLinuxBufferParamsV1 {
        let p = self.dmabuf.create_params(&self.qh, key);
        for (i, &(offset, stride)) in b.planes.iter().enumerate() {
            p.add(
                b.fd.as_fd(),
                i as u32,
                offset,
                stride,
                (b.modifier >> 32) as u32,
                b.modifier as u32,
            );
        }
        p
    }

    /// Asynchronous `create` + roundtrip per buffer; true where the host sent `created`.
    /// Buffers the host created are destroyed right away.
    pub fn probe(&mut self, bufs: &[&GbmBuffer]) -> Result<Vec<bool>, HostError> {
        self.state.probe.clear();
        let params: Vec<_> = bufs
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let p = self.params(b, Some(i));
                p.create(
                    b.width as i32,
                    b.height as i32,
                    b.fourcc,
                    zwp_linux_buffer_params_v1::Flags::empty(),
                );
                p
            })
            .collect();
        self.queue
            .roundtrip(&mut self.state)
            .map_err(|e| HostError::Protocol(e.to_string()))?;
        for p in params {
            p.destroy();
        }
        Ok((0..bufs.len())
            .map(|i| self.state.probe.get(&i) == Some(&true))
            .collect())
    }

    /// Imports a probed (fourcc, modifier) with `create_immed`.
    pub fn create_buffer(&self, b: &GbmBuffer, id: u64) -> WlBuffer {
        let p = self.params(b, None);
        let buf = p.create_immed(
            b.width as i32,
            b.height as i32,
            b.fourcc,
            zwp_linux_buffer_params_v1::Flags::empty(),
            &self.qh,
            BufferTag::Slot(id),
        );
        p.destroy();
        buf
    }

    /// Creates the toplevel and makes the initial bufferless commit.
    pub fn open_window(&mut self, title: &str, app_id: &str) -> Window {
        let surface = self.compositor.create_surface(&self.qh, ());
        let fractional = self.fractional.get_fractional_scale(&surface, &self.qh, ());
        let viewport = self.viewporter.get_viewport(&surface, &self.qh, ());
        let xdg_surface = self.wm_base.get_xdg_surface(&surface, &self.qh, ());
        let toplevel = xdg_surface.get_toplevel(&self.qh, ());
        toplevel.set_title(title.into());
        toplevel.set_app_id(app_id.into());
        let decoration = self.decoration.as_ref().map(|m| {
            let d = m.get_toplevel_decoration(&toplevel, &self.qh, ());
            d.set_mode(zxdg_toplevel_decoration_v1::Mode::ServerSide);
            d
        });
        surface.commit();
        Window {
            surface,
            xdg_surface,
            toplevel,
            viewport,
            _fractional: fractional,
            _decoration: decoration,
        }
    }

    pub fn set_title(&self, w: &Window, title: &str) {
        w.toplevel.set_title(title.into());
    }

    /// attach → damage_buffer → viewport destination → frame → ack (if any) → commit.
    /// Returns the frame-callback sequence number of this commit.
    pub fn commit_buffer(
        &mut self,
        w: &Window,
        buf: &WlBuffer,
        px: (u32, u32),
        dst: (i32, i32),
        ack: Option<u32>,
    ) -> u64 {
        w.surface.attach(Some(buf), 0, 0);
        w.surface.damage_buffer(0, 0, px.0 as i32, px.1 as i32);
        w.viewport.set_destination(dst.0, dst.1);
        self.frame_seq += 1;
        self.state.latest_frame = self.frame_seq;
        w.surface.frame(&self.qh, self.frame_seq);
        if let Some(s) = ack {
            w.xdg_surface.ack_configure(s);
        }
        w.surface.commit();
        self.frame_seq
    }

    /// Commit without a new buffer, carrying the ack of a state-only configure.
    pub fn commit_without_buffer(&mut self, w: &Window, ack: u32) {
        w.xdg_surface.ack_configure(ack);
        w.surface.commit();
    }

    /// Flushes, then waits up to `timeout` for host events and returns them.
    pub fn dispatch(&mut self, timeout: Duration) -> Result<Vec<HostEvent>, HostError> {
        let perr = |e: &dyn std::fmt::Display| HostError::Protocol(e.to_string());
        self.conn.flush().map_err(|e| perr(&e))?;
        self.queue
            .dispatch_pending(&mut self.state)
            .map_err(|e| perr(&e))?;
        if self.state.events.is_empty() {
            if let Some(guard) = self.queue.prepare_read() {
                let ready = {
                    let fd = guard.connection_fd();
                    let mut fds = [rustix::event::PollFd::new(
                        &fd,
                        rustix::event::PollFlags::IN,
                    )];
                    let ts = rustix::event::Timespec {
                        tv_sec: timeout.as_secs() as i64,
                        tv_nsec: timeout.subsec_nanos() as i64,
                    };
                    match rustix::event::poll(&mut fds, Some(&ts)) {
                        Ok(n) => n > 0,
                        Err(rustix::io::Errno::INTR) => false,
                        Err(e) => return Err(perr(&e)),
                    }
                };
                if ready {
                    guard.read().map_err(|e| perr(&e))?;
                }
            }
            self.queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| perr(&e))?;
        }
        Ok(std::mem::take(&mut self.state.events))
    }

    /// Whether the surface is on at least one bound wl_output.
    pub fn visible(&self) -> bool {
        !self.state.entered.is_empty()
    }

    pub fn roundtrip(&mut self) -> Result<(), HostError> {
        self.queue
            .roundtrip(&mut self.state)
            .map(|_| ())
            .map_err(|e| HostError::Protocol(e.to_string()))
    }
}

impl Dispatch<WlRegistry, ()> for HostState {
    fn event(
        s: &mut Self,
        reg: &WlRegistry,
        e: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match e {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => {
                if s.live_outputs && interface == "wl_output" {
                    s.bind_output(reg, name, version, qh);
                }
                s.globals.push((name, interface, version));
            }
            wl_registry::Event::GlobalRemove { name } => {
                s.globals.retain(|g| g.0 != name);
                if let Some(i) = s.outputs.iter().position(|o| o.0 == name) {
                    let (_, o) = s.outputs.remove(i);
                    if let Some(j) = s.entered.iter().position(|&n| n == name) {
                        s.entered.remove(j);
                        s.events.push(HostEvent::Left(s.output_label(name)));
                    }
                    if o.version() >= 3 {
                        o.release();
                    }
                    println!("host: wl_output global {name} removed");
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for HostState {
    fn event(
        s: &mut Self,
        _: &WlOutput,
        e: wl_output::Event,
        name: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name: n } = e {
            s.output_names.insert(*name, n);
        }
    }
}

impl Dispatch<WlSurface, ()> for HostState {
    fn event(
        s: &mut Self,
        _: &WlSurface,
        e: wl_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let name_of = |o: &WlOutput| o.data::<u32>().copied();
        match e {
            wl_surface::Event::Enter { output } => {
                if let Some(n) = name_of(&output) {
                    if !s.entered.contains(&n) {
                        s.entered.push(n);
                    }
                    s.events.push(HostEvent::Entered(s.output_label(n)));
                }
            }
            wl_surface::Event::Leave { output } => {
                if let Some(n) = name_of(&output) {
                    s.entered.retain(|&x| x != n);
                    s.events.push(HostEvent::Left(s.output_label(n)));
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, u64> for HostState {
    fn event(
        s: &mut Self,
        _: &WlCallback,
        e: wl_callback::Event,
        seq: &u64,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = e {
            if *seq == s.latest_frame {
                s.events.push(HostEvent::FrameDone(*seq));
            } else {
                println!(
                    "host: stale frame done seq={seq} (latest {}) ignored",
                    s.latest_frame
                );
            }
        }
    }
}

impl Dispatch<WlBuffer, BufferTag> for HostState {
    fn event(
        s: &mut Self,
        _: &WlBuffer,
        e: wl_buffer::Event,
        tag: &BufferTag,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let (wl_buffer::Event::Release, BufferTag::Slot(id)) = (e, tag) {
            s.events.push(HostEvent::Released(*id));
        }
    }
}

impl Dispatch<XdgWmBase, ()> for HostState {
    fn event(
        _: &mut Self,
        b: &XdgWmBase,
        e: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            b.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, ()> for HostState {
    fn event(
        s: &mut Self,
        _: &XdgSurface,
        e: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = e {
            let (width, height, ref states) = s.toplevel;
            s.events.push(HostEvent::Configure {
                serial,
                width,
                height,
                states: states.clone(),
            });
        }
    }
}

fn state_name(v: u32) -> &'static str {
    match v {
        1 => "maximized",
        2 => "fullscreen",
        3 => "resizing",
        4 => "activated",
        5 => "tiled_left",
        6 => "tiled_right",
        7 => "tiled_top",
        8 => "tiled_bottom",
        9 => "suspended",
        _ => "other",
    }
}

impl Dispatch<XdgToplevel, ()> for HostState {
    fn event(
        s: &mut Self,
        _: &XdgToplevel,
        e: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            xdg_toplevel::Event::Configure {
                width,
                height,
                states,
            } => {
                let st = states
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| state_name(u32::from_ne_bytes(*c)))
                    .collect();
                s.toplevel = (width, height, st);
            }
            xdg_toplevel::Event::Close => s.events.push(HostEvent::CloseRequested),
            _ => {}
        }
    }
}

impl Dispatch<ZwpLinuxDmabufFeedbackV1, ()> for HostState {
    fn event(
        s: &mut Self,
        _: &ZwpLinuxDmabufFeedbackV1,
        e: zwp_linux_dmabuf_feedback_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_linux_dmabuf_feedback_v1::Event as E;
        let dev = |d: &[u8]| {
            d.get(..8)
                .map(|b| u64::from_ne_bytes(b.try_into().unwrap()))
                .unwrap_or(0)
        };
        match e {
            E::FormatTable { fd, size } => {
                let mut table = vec![0u8; size as usize];
                // pread: the table fd's file description may be shared with other clients.
                let n = rustix::io::pread(&fd, &mut table, 0).unwrap_or(0);
                table.truncate(n);
                s.feedback_table = Some(table);
            }
            E::MainDevice { device } => s.feedback.push(FeedbackEvent::MainDevice(dev(&device))),
            E::TrancheTargetDevice { device } => {
                s.feedback.push(FeedbackEvent::TrancheTarget(dev(&device)))
            }
            E::TrancheFlags { flags } => {
                let f = match flags {
                    WEnum::Value(v) => v.bits(),
                    WEnum::Unknown(u) => u,
                };
                s.feedback.push(FeedbackEvent::TrancheFlags(f));
            }
            E::TrancheFormats { indices } => {
                let idx = indices
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_ne_bytes(*c))
                    .collect();
                s.feedback.push(FeedbackEvent::TrancheFormats(idx));
            }
            E::TrancheDone => s.feedback.push(FeedbackEvent::TrancheDone),
            E::Done => s.feedback.push(FeedbackEvent::Done),
            _ => {}
        }
    }
}

impl Dispatch<ZwpLinuxBufferParamsV1, Option<usize>> for HostState {
    fn event(
        s: &mut Self,
        _: &ZwpLinuxBufferParamsV1,
        e: zwp_linux_buffer_params_v1::Event,
        key: &Option<usize>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(k) = *key else { return };
        match e {
            zwp_linux_buffer_params_v1::Event::Created { buffer } => {
                s.probe.insert(k, true);
                buffer.destroy();
            }
            zwp_linux_buffer_params_v1::Event::Failed => {
                s.probe.insert(k, false);
            }
            _ => {}
        }
    }

    event_created_child!(HostState, ZwpLinuxBufferParamsV1, [
        zwp_linux_buffer_params_v1::EVT_CREATED_OPCODE => (WlBuffer, BufferTag::Probe),
    ]);
}

impl Dispatch<WpFractionalScaleV1, ()> for HostState {
    fn event(
        s: &mut Self,
        _: &WpFractionalScaleV1,
        e: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = e {
            s.events.push(HostEvent::PreferredScale(scale));
        }
    }
}

impl Dispatch<ZxdgToplevelDecorationV1, ()> for HostState {
    fn event(
        _: &mut Self,
        _: &ZxdgToplevelDecorationV1,
        e: zxdg_toplevel_decoration_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_toplevel_decoration_v1::Event::Configure { mode } = e {
            println!("host: decoration mode {mode:?}");
        }
    }
}

macro_rules! ignore_events {
    ($($t:ty),*) => {
        $(impl Dispatch<$t, ()> for HostState {
            fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        })*
    };
}
ignore_events!(
    WlCompositor,
    ZwpLinuxDmabufV1,
    WpFractionalScaleManagerV1,
    WpViewporter,
    WpViewport,
    ZxdgDecorationManagerV1
);
