// SPDX-License-Identifier: GPL-3.0-or-later
//! Spike X1 (M2 plan, stage 0): a virtual input injector and a receiver window for a
//! private headless sway. It connects only to an absolute socket path whose listener is
//! the given host pid (SO_PEERCRED), never through WAYLAND_DISPLAY.
//!
//!   x1-probe inject --socket PATH --host-pid PID STEP...
//!   x1-probe window --socket PATH --host-pid PID --keymaps DIR --ready FILE --until FILE
//!
//! Steps: seat | vp | vk=KEYMAP | keymap=KEYMAP | move=X,Y,XEXT,YEXT | rel=DX,DY |
//! btn=CODE,1|0 | click=CODE | key=CODE | down=CODE | up=CODE | mods=D,LA,LO,G |
//! axis=VALUE | sleep=MS | wait=FILE | touch=FILE | drop-vk | drop-vp | vk0 (no keymap) |
//! vk2=KEYMAP | key2=CODE (a second virtual keyboard)

use std::fs;
use std::io::Write as _;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec};
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
    wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1, zwp_virtual_keyboard_v1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1, zwlr_virtual_pointer_v1,
};

const WAIT_LIMIT: Duration = Duration::from_secs(30);

struct State {
    t0: Instant,
    caps: Option<u32>,
    /// The receiver creates wl_pointer / wl_keyboard as the capabilities come and go.
    receiver: bool,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    keymap_dir: Option<PathBuf>,
    keymaps: u32,
    pending_size: (i32, i32),
    buffer_size: (i32, i32),
    configured: bool,
}

impl State {
    fn new(receiver: bool) -> Self {
        Self {
            t0: Instant::now(),
            caps: None,
            receiver,
            pointer: None,
            keyboard: None,
            keymap_dir: None,
            keymaps: 0,
            pending_size: (0, 0),
            buffer_size: (0, 0),
            configured: false,
        }
    }

    fn log(&self, line: impl AsRef<str>) {
        let ms = self.t0.elapsed().as_millis();
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "X1 +{ms:>6}ms {}", line.as_ref());
        let _ = out.flush();
    }

    fn millis(&self) -> u32 {
        self.t0.elapsed().as_millis() as u32
    }
}

fn connect(socket: &Path, host_pid: u32) -> Connection {
    assert!(socket.is_absolute(), "{} is not absolute", socket.display());
    let resolved = socket.canonicalize().expect("the socket resolves");
    assert!(
        !resolved.starts_with("/run/user"),
        "{} is a desktop runtime directory's",
        resolved.display()
    );
    let stream = UnixStream::connect(&resolved).expect("the socket connects");
    let peer = rustix::net::sockopt::socket_peercred(&stream).expect("SO_PEERCRED");
    let served_by = peer.pid.as_raw_nonzero().get().unsigned_abs();
    assert_eq!(served_by, host_pid, "the socket is served by a foreign process");
    Connection::from_socket(stream).expect("a Wayland connection")
}

/// Flushes, then waits up to `timeout` for events and dispatches them.
fn pump(queue: &mut EventQueue<State>, state: &mut State, timeout: Duration) {
    queue.flush().expect("flush");
    queue.dispatch_pending(state).expect("dispatch");
    if let Some(guard) = queue.prepare_read() {
        let ready = {
            let fd = guard.connection_fd();
            let mut fds = [PollFd::new(&fd, PollFlags::IN)];
            let ts = Timespec {
                tv_sec: timeout.as_secs() as _,
                tv_nsec: timeout.subsec_nanos() as _,
            };
            rustix::event::poll(&mut fds, Some(&ts)).unwrap_or(0) > 0
        };
        if ready {
            guard.read().expect("read events");
        }
    }
    queue.dispatch_pending(state).expect("dispatch");
}

fn pump_for(queue: &mut EventQueue<State>, state: &mut State, span: Duration) {
    let end = Instant::now() + span;
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        pump(queue, state, left.min(Duration::from_millis(20)));
    }
}

fn wait_for_file(queue: &mut EventQueue<State>, state: &mut State, path: &Path) {
    let end = Instant::now() + WAIT_LIMIT;
    while !path.exists() {
        assert!(Instant::now() < end, "{} never appeared", path.display());
        pump(queue, state, Duration::from_millis(20));
    }
}

fn memfd_with(name: &str, bytes: &[u8]) -> OwnedFd {
    let fd = rustix::fs::memfd_create(name, rustix::fs::MemfdFlags::CLOEXEC).expect("memfd");
    let mut file = fs::File::from(fd);
    file.write_all(bytes).expect("memfd write");
    file.into()
}

fn bind<I, U>(globals: &GlobalList, qh: &QueueHandle<State>, max: u32, udata: U) -> I
where
    I: wayland_client::Proxy + 'static,
    U: Send + Sync + 'static,
    State: Dispatch<I, U>,
{
    globals
        .bind::<I, State, U>(qh, 1..=max, udata)
        .unwrap_or_else(|e| panic!("cannot bind {}: {e}", I::interface().name))
}

fn nums(arg: &str) -> Vec<i64> {
    arg.split(',')
        .map(|n| n.trim().parse().unwrap_or_else(|_| panic!("bad number in {arg}")))
        .collect()
}

fn read_keymap(path: &str) -> Vec<u8> {
    let mut bytes = fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    bytes.push(0);
    bytes
}

fn inject(socket: &Path, host_pid: u32, steps: &[String]) {
    let conn = connect(socket, host_pid);
    let (globals, mut queue) = registry_queue_init::<State>(&conn).expect("registry");
    let qh = queue.handle();
    let mut state = State::new(false);
    for g in globals.contents().clone_list() {
        if g.interface.contains("virtual") || g.interface == "wl_seat" {
            state.log(format!("global {} v{}", g.interface, g.version));
        }
    }
    let seat: wl_seat::WlSeat = bind(&globals, &qh, 8, ());
    let vp_manager: zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 =
        bind(&globals, &qh, 2, ());
    let vk_manager: zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1 =
        bind(&globals, &qh, 1, ());
    queue.roundtrip(&mut state).expect("roundtrip");

    let mut vp: Option<zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1> = None;
    let mut vk: Option<zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1> = None;
    let mut second: Option<zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1> = None;
    for step in steps {
        let (op, arg) = step.split_once('=').unwrap_or((step.as_str(), ""));
        state.log(format!("step {step}"));
        let time = state.millis();
        match op {
            "seat" => state.log(format!("seat caps {:?}", state.caps)),
            "vp" => vp = Some(vp_manager.create_virtual_pointer(Some(&seat), &qh, ())),
            "vk" => {
                let keyboard = vk_manager.create_virtual_keyboard(&seat, &qh, ());
                let keymap = read_keymap(arg);
                let fd = memfd_with("x1-keymap", &keymap);
                keyboard.keymap(1, fd.as_fd(), keymap.len() as u32);
                vk = Some(keyboard);
            }
            "vk0" => vk = Some(vk_manager.create_virtual_keyboard(&seat, &qh, ())),
            "vk2" => {
                let keyboard = vk_manager.create_virtual_keyboard(&seat, &qh, ());
                let keymap = read_keymap(arg);
                let fd = memfd_with("x1-keymap", &keymap);
                keyboard.keymap(1, fd.as_fd(), keymap.len() as u32);
                second = Some(keyboard);
            }
            "key2" => {
                let code = nums(arg)[0] as u32;
                let k = second.as_ref().expect("a second vk");
                k.key(time, code, 1);
                k.key(time + 1, code, 0);
            }
            "keymap" => {
                let keymap = read_keymap(arg);
                let fd = memfd_with("x1-keymap", &keymap);
                vk.as_ref().expect("vk").keymap(1, fd.as_fd(), keymap.len() as u32);
            }
            "move" => {
                let n = nums(arg);
                let p = vp.as_ref().expect("vp");
                p.motion_absolute(time, n[0] as u32, n[1] as u32, n[2] as u32, n[3] as u32);
                p.frame();
            }
            "rel" => {
                let n = nums(arg);
                let p = vp.as_ref().expect("vp");
                p.motion(time, n[0] as f64, n[1] as f64);
                p.frame();
            }
            "btn" => {
                let n = nums(arg);
                let p = vp.as_ref().expect("vp");
                let pressed = if n[1] != 0 {
                    wl_pointer::ButtonState::Pressed
                } else {
                    wl_pointer::ButtonState::Released
                };
                p.button(time, n[0] as u32, pressed);
                p.frame();
            }
            "click" => {
                let code = nums(arg)[0] as u32;
                let p = vp.as_ref().expect("vp");
                p.button(time, code, wl_pointer::ButtonState::Pressed);
                p.frame();
                p.button(time + 1, code, wl_pointer::ButtonState::Released);
                p.frame();
            }
            "axis" => {
                let value = nums(arg)[0] as f64;
                let p = vp.as_ref().expect("vp");
                p.axis_source(wl_pointer::AxisSource::Wheel);
                p.axis_discrete(time, wl_pointer::Axis::VerticalScroll, value * 15.0, value as i32);
                p.frame();
            }
            "key" | "down" | "up" => {
                let code = nums(arg)[0] as u32;
                let k = vk.as_ref().expect("vk");
                if op != "up" {
                    k.key(time, code, 1);
                }
                if op != "down" {
                    k.key(time + 1, code, 0);
                }
            }
            "mods" => {
                let n = nums(arg);
                let k = vk.as_ref().expect("vk");
                k.modifiers(n[0] as u32, n[1] as u32, n[2] as u32, n[3] as u32);
            }
            "sleep" => pump_for(&mut queue, &mut state, Duration::from_millis(nums(arg)[0] as u64)),
            "wait" => wait_for_file(&mut queue, &mut state, Path::new(arg)),
            "touch" => fs::write(arg, b"").expect("touch"),
            "drop-vk" => vk.take().expect("vk").destroy(),
            "drop-vp" => vp.take().expect("vp").destroy(),
            _ => panic!("unknown step {step}"),
        }
        if let Err(e) = queue.roundtrip(&mut state) {
            state.log(format!("roundtrip failed: {e} ({:?})", conn.protocol_error()));
            std::process::exit(3);
        }
    }
    state.log("inject done");
}

struct Window {
    surface: wl_surface::WlSurface,
    shm: wl_shm::WlShm,
}

fn attach_buffer(window: &Window, qh: &QueueHandle<State>, (w, h): (i32, i32)) {
    let stride = w * 4;
    let pixels: Vec<u8> = [0x99u8, 0x66, 0x33, 0xff].repeat((w * h) as usize);
    let fd = memfd_with("x1-buffer", &pixels);
    let pool = window.shm.create_pool(fd.as_fd(), stride * h, qh, ());
    let buffer = pool.create_buffer(0, w, h, stride, wl_shm::Format::Xrgb8888, qh, ());
    pool.destroy();
    window.surface.attach(Some(&buffer), 0, 0);
    window.surface.damage_buffer(0, 0, w, h);
}

fn window(socket: &Path, host_pid: u32, keymaps: PathBuf, ready: PathBuf, until: PathBuf) {
    let conn = connect(socket, host_pid);
    let (globals, mut queue) = registry_queue_init::<State>(&conn).expect("registry");
    let qh = queue.handle();
    let mut state = State::new(true);
    state.keymap_dir = Some(keymaps);
    let compositor: wl_compositor::WlCompositor = bind(&globals, &qh, 4, ());
    let shm: wl_shm::WlShm = bind(&globals, &qh, 1, ());
    let wm_base: xdg_wm_base::XdgWmBase = bind(&globals, &qh, 1, ());
    let _seat: wl_seat::WlSeat = bind(&globals, &qh, 8, ());
    let surface = compositor.create_surface(&qh, ());
    let xdg = wm_base.get_xdg_surface(&surface, &qh, ());
    let toplevel = xdg.get_toplevel(&qh, ());
    toplevel.set_title("x1-receiver".into());
    toplevel.set_app_id("x1-receiver".into());
    surface.commit();
    let window = Window { surface, shm };

    let end = Instant::now() + Duration::from_secs(120);
    let mut announced = false;
    while !until.exists() && Instant::now() < end {
        pump(&mut queue, &mut state, Duration::from_millis(20));
        if state.configured {
            state.configured = false;
            let size = match state.pending_size {
                (w, h) if w > 0 && h > 0 => (w, h),
                _ => (400, 300),
            };
            if size != state.buffer_size {
                attach_buffer(&window, &qh, size);
                state.buffer_size = size;
                state.log(format!("buffer {}x{}", size.0, size.1));
            }
            window.surface.commit();
            if !announced {
                queue.roundtrip(&mut state).expect("roundtrip");
                fs::write(&ready, b"").expect("ready file");
                state.log("mapped");
                announced = true;
            }
        }
    }
    state.log("window done");
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_seat::Event::Capabilities { capabilities } => {
                let caps = match capabilities {
                    WEnum::Value(c) => c.bits(),
                    WEnum::Unknown(u) => u,
                };
                state.log(format!("wl_seat.capabilities {caps} ({capabilities:?})"));
                state.caps = Some(caps);
                if !state.receiver {
                    return;
                }
                let has_pointer = caps & wl_seat::Capability::Pointer.bits() != 0;
                let has_keyboard = caps & wl_seat::Capability::Keyboard.bits() != 0;
                if has_pointer && state.pointer.is_none() {
                    state.pointer = Some(seat.get_pointer(qh, ()));
                    state.log("get_pointer");
                } else if !has_pointer && let Some(p) = state.pointer.take() {
                    p.release();
                    state.log("pointer released");
                }
                if has_keyboard && state.keyboard.is_none() {
                    state.keyboard = Some(seat.get_keyboard(qh, ()));
                    state.log("get_keyboard");
                } else if !has_keyboard && let Some(k) = state.keyboard.take() {
                    k.release();
                    state.log("keyboard released");
                }
            }
            wl_seat::Event::Name { name } => state.log(format!("wl_seat.name {name}")),
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let line = match event {
            wl_pointer::Event::Enter {
                serial,
                surface_x,
                surface_y,
                ..
            } => format!("wl_pointer.enter serial={serial} x={surface_x} y={surface_y}"),
            wl_pointer::Event::Leave { serial, .. } => format!("wl_pointer.leave serial={serial}"),
            other => format!("wl_pointer.{other:?}"),
        };
        state.log(line);
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for State {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let line = match event {
            wl_keyboard::Event::Keymap { format, fd, size } => {
                state.keymaps += 1;
                let mut bytes = vec![0u8; size as usize];
                let read = rustix::io::pread(&fd, &mut bytes, 0).expect("pread keymap");
                bytes.truncate(read);
                while bytes.last() == Some(&0) {
                    bytes.pop();
                }
                let dir = state.keymap_dir.as_ref().expect("a keymap directory");
                let path = dir.join(format!("received-{}.xkb", state.keymaps));
                fs::write(&path, &bytes).expect("keymap dump");
                format!(
                    "wl_keyboard.keymap format={format:?} size={size} -> {}",
                    path.display()
                )
            }
            wl_keyboard::Event::Enter { serial, keys, .. } => {
                let keys: Vec<u32> = keys
                    .chunks_exact(4)
                    .map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]))
                    .collect();
                format!("wl_keyboard.enter serial={serial} keys={keys:?}")
            }
            wl_keyboard::Event::Leave { serial, .. } => {
                format!("wl_keyboard.leave serial={serial}")
            }
            other => format!("wl_keyboard.{other:?}"),
        };
        state.log(line);
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for State {
    fn event(
        _: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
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

impl Dispatch<xdg_surface::XdgSurface, ()> for State {
    fn event(
        state: &mut Self,
        xdg: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg.ack_configure(serial);
            state.configured = true;
        }
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for State {
    fn event(
        state: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Configure { width, height, states } = event {
            state.pending_size = (width, height);
            let states: Vec<u32> = states
                .chunks_exact(4)
                .map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            state.log(format!("xdg_toplevel.configure {width}x{height} states={states:?}"));
        }
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);
delegate_noop!(State: ignore zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1);
delegate_noop!(State: ignore zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1);
delegate_noop!(State: ignore zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1);
delegate_noop!(State: ignore zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let role = args.first().expect("a role: inject or window").clone();
    let mut socket = None;
    let mut host_pid = None;
    let mut keymaps = None;
    let mut ready = None;
    let mut until = None;
    let mut steps = Vec::new();
    let mut it = args.into_iter().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--socket" => socket = it.next().map(PathBuf::from),
            "--host-pid" => host_pid = it.next().and_then(|p| p.parse().ok()),
            "--keymaps" => keymaps = it.next().map(PathBuf::from),
            "--ready" => ready = it.next().map(PathBuf::from),
            "--until" => until = it.next().map(PathBuf::from),
            _ => steps.push(arg),
        }
    }
    let socket = socket.expect("--socket");
    let host_pid = host_pid.expect("--host-pid");
    match role.as_str() {
        "inject" => inject(&socket, host_pid, &steps),
        "window" => window(
            &socket,
            host_pid,
            keymaps.expect("--keymaps"),
            ready.expect("--ready"),
            until.expect("--until"),
        ),
        _ => panic!("unknown role {role}"),
    }
}
