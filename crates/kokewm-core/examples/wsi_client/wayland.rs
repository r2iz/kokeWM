// SPDX-License-Identifier: GPL-3.0-or-later
//! The client's window: an xdg toplevel on `WAYLAND_DISPLAY`, configured and acked before
//! Vulkan draws to it, over libwayland (wayland-client's `system` backend), whose display
//! and surface Mesa's WSI takes.

use std::cell::RefCell;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr::NonNull;

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};

/// libwayland's display and the window's surface, for `vkCreateWaylandSurfaceKHR`. They
/// borrow the [`Window`], which keeps both alive.
#[derive(Clone, Copy)]
pub(crate) struct WaylandHandles<'w> {
    pub(crate) display: NonNull<c_void>,
    pub(crate) surface: NonNull<c_void>,
    _window: PhantomData<&'w Window>,
}

#[derive(Default)]
struct State {
    configured: bool,
    closed: bool,
}

/// A toplevel window of the compositor at `WAYLAND_DISPLAY`. Its events are handled through
/// a shared reference: Vulkan's surface borrows the window while the client still answers
/// the compositor's pings.
pub(crate) struct Window {
    connection: Connection,
    events: RefCell<(EventQueue<State>, State)>,
    surface: WlSurface,
    _xdg_surface: XdgSurface,
    _toplevel: XdgToplevel,
}

impl Window {
    /// Connects, maps a toplevel titled `title` without a buffer and acks its first
    /// configure.
    pub(crate) fn open(title: &str) -> Result<Self, String> {
        let connection =
            Connection::connect_to_env().map_err(|e| format!("cannot connect: {e}"))?;
        let (globals, mut queue) =
            registry_queue_init::<State>(&connection).map_err(|e| format!("the registry: {e}"))?;
        let qh = queue.handle();
        let compositor: WlCompositor = globals
            .bind(&qh, 4..=6, ())
            .map_err(|e| format!("wl_compositor: {e}"))?;
        let wm_base: XdgWmBase = globals
            .bind(&qh, 1..=6, ())
            .map_err(|e| format!("xdg_wm_base: {e}"))?;
        let surface = compositor.create_surface(&qh, ());
        let xdg_surface = wm_base.get_xdg_surface(&surface, &qh, ());
        let toplevel = xdg_surface.get_toplevel(&qh, ());
        toplevel.set_title(title.to_owned());
        surface.commit();
        let mut state = State::default();
        while !state.configured {
            queue
                .blocking_dispatch(&mut state)
                .map_err(|e| format!("waiting for the configure: {e}"))?;
        }
        Ok(Self {
            connection,
            events: RefCell::new((queue, state)),
            surface,
            _xdg_surface: xdg_surface,
            _toplevel: toplevel,
        })
    }

    /// The handles Vulkan's surface is made from.
    pub(crate) fn handles(&self) -> Result<WaylandHandles<'_>, String> {
        let display = NonNull::new(self.connection.backend().display_ptr().cast())
            .ok_or("libwayland has no display")?;
        let surface =
            NonNull::new(self.surface.id().as_ptr().cast()).ok_or("the surface is gone")?;
        Ok(WaylandHandles {
            display,
            surface,
            _window: PhantomData,
        })
    }

    /// Sends what is queued and handles what came for the window (xdg_wm_base's pings),
    /// without blocking.
    pub(crate) fn dispatch(&self) -> Result<(), String> {
        self.connection
            .flush()
            .map_err(|e| format!("the connection: {e}"))?;
        let (queue, state) = &mut *self.events.borrow_mut();
        if let Some(guard) = queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(wayland_client::backend::WaylandError::Io(e))
                    if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(format!("the connection: {e}")),
            }
        }
        queue
            .dispatch_pending(state)
            .map_err(|e| format!("the connection: {e}"))?;
        if state.closed {
            return Err("the compositor closed the window".into());
        }
        Ok(())
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ignore WlCompositor);
delegate_noop!(State: ignore WlSurface);

impl Dispatch<XdgWmBase, ()> for State {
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

impl Dispatch<XdgSurface, ()> for State {
    fn event(
        state: &mut Self,
        xdg_surface: &XdgSurface,
        event: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            xdg_surface.ack_configure(serial);
            state.configured = true;
        }
    }
}

impl Dispatch<XdgToplevel, ()> for State {
    fn event(
        state: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Close = event {
            state.closed = true;
        }
    }
}
