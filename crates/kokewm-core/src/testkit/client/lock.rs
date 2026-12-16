// SPDX-License-Identifier: GPL-3.0-or-later
//! The session lock as a [`TestClient`] takes it (ext-session-lock-v1): one lock, a lock
//! surface per output, the sizes they are configured with, and whether the compositor said
//! `locked` or `finished`.

use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_surface_v1::{
    self, ExtSessionLockSurfaceV1,
};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_v1::{
    self, ExtSessionLockV1,
};

use super::{ClientBuffer, ClientError, Events, ShmBuffer, ShmContents, TestClient, commit_buffer};

/// A lock surface created by a [`TestClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientLockSurface(usize);

/// The lock objects of a client and what they received.
#[derive(Default)]
pub(super) struct LockObjects {
    pub(super) manager: Option<ExtSessionLockManagerV1>,
    lock: Option<ExtSessionLockV1>,
    locked: bool,
    finished: bool,
    surfaces: Vec<LockSurface>,
}

struct LockSurface {
    surface: WlSurface,
    role: ExtSessionLockSurfaceV1,
    /// The serial of the latest configure not acknowledged yet.
    configure: Option<u32>,
    /// The size of every configure received, in order.
    sizes: Vec<(u32, u32)>,
    buffer: Option<ShmBuffer>,
    /// The frame callbacks answered.
    frames_done: usize,
}

/// The user data of a lock surface's frame callback: the surface's key.
struct LockFrame(usize);

impl LockObjects {
    /// The lock surface whose wl_surface is `surface`.
    pub(super) fn surface_of(&self, surface: &WlSurface) -> Option<ClientLockSurface> {
        self.surfaces
            .iter()
            .position(|s| s.surface == *surface)
            .map(ClientLockSurface)
    }

    /// The wl_surface of lock surface `surface`.
    pub(super) fn wl_surface(&self, surface: ClientLockSurface) -> Option<&WlSurface> {
        self.surfaces.get(surface.0).map(|s| &s.surface)
    }
}

impl TestClient {
    /// Asks the compositor to lock the session (`ext_session_lock_manager_v1.lock`).
    pub fn lock_session(&mut self) -> Result<(), ClientError> {
        let manager = self
            .events
            .lock
            .manager
            .clone()
            .ok_or(ClientError::MissingGlobal("ext_session_lock_manager_v1"))?;
        let lock = manager.lock(&self.queue.handle(), ());
        let objects = &mut self.events.lock;
        objects.lock = Some(lock);
        objects.locked = false;
        objects.finished = false;
        Ok(())
    }

    /// Creates the lock surface of the output named `output` (`wl_output.name`; the latest
    /// one bound under that name: an output made anew, as after a mode change, keeps it),
    /// which the compositor configures.
    pub fn lock_surface(&mut self, output: &str) -> Result<ClientLockSurface, ClientError> {
        let qh = self.queue.handle();
        let compositor = self.events.compositor()?;
        let lock = self
            .events
            .lock
            .lock
            .clone()
            .ok_or(ClientError::NoSessionLock)?;
        let bound = self
            .events
            .outputs
            .iter()
            .rev()
            .find(|b| b.name.as_deref() == Some(output))
            .ok_or(ClientError::MissingGlobal("wl_output"))?
            .output
            .clone();
        let key = self.events.lock.surfaces.len();
        let surface = compositor.create_surface(&qh, ());
        let role = lock.get_lock_surface(&surface, &bound, &qh, key);
        self.events.lock.surfaces.push(LockSurface {
            surface,
            role,
            configure: None,
            sizes: Vec::new(),
            frames_done: 0,
            buffer: None,
        });
        Ok(ClientLockSurface(key))
    }

    /// The size every configure of `surface` asked for, in order.
    pub fn lock_surface_sizes(&self, surface: ClientLockSurface) -> Vec<(u32, u32)> {
        self.events
            .lock
            .surfaces
            .get(surface.0)
            .map_or_else(Vec::new, |s| s.sizes.clone())
    }

    /// Acknowledges the latest configure of `surface`, then commits a white buffer of the
    /// size it asked for.
    pub fn ack_lock_surface_and_attach(
        &mut self,
        surface: ClientLockSurface,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let shm = self.events.shm()?;
        let id = self.events.next_shm_id();
        let s = self
            .events
            .lock
            .surfaces
            .get_mut(surface.0)
            .ok_or(ClientError::UnknownLockSurface)?;
        let serial = s.configure.take().ok_or(ClientError::NotConfigured)?;
        let (width, height) = *s.sizes.last().ok_or(ClientError::NotConfigured)?;
        let size = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
        let buffer = ShmBuffer::new(
            &shm,
            &qh,
            ShmContents::White {
                width: size(width),
                height: size(height),
            },
            id,
        )?;
        s.role.ack_configure(serial);
        commit_buffer(&s.surface, &buffer.buffer);
        if let Some(old) = s.buffer.replace(buffer) {
            old.destroy();
        }
        Ok(())
    }

    /// Acknowledges the latest configure of `surface` if one waits, then attaches the
    /// created dmabuf `buffer` and commits (a lock surface the planes may scan out).
    pub fn attach_lock_surface_buffer(
        &mut self,
        surface: ClientLockSurface,
        buffer: ClientBuffer,
    ) -> Result<(), ClientError> {
        let wl_buffer = self.events.attached_dmabuf(buffer)?;
        let s = self
            .events
            .lock
            .surfaces
            .get_mut(surface.0)
            .ok_or(ClientError::UnknownLockSurface)?;
        if let Some(serial) = s.configure.take() {
            s.role.ack_configure(serial);
        }
        commit_buffer(&s.surface, &wl_buffer);
        Ok(())
    }

    /// Requests a frame callback on `surface` and commits (nothing else changes).
    pub fn request_lock_frame(&mut self, surface: ClientLockSurface) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let s = self
            .events
            .lock
            .surfaces
            .get(surface.0)
            .ok_or(ClientError::UnknownLockSurface)?;
        s.surface.frame(&qh, LockFrame(surface.0));
        s.surface.commit();
        Ok(())
    }

    /// How many frame callbacks of `surface` the compositor answered.
    pub fn lock_frames_done(&self, surface: ClientLockSurface) -> usize {
        self.events
            .lock
            .surfaces
            .get(surface.0)
            .map_or(0, |s| s.frames_done)
    }

    /// Whether the compositor said the session is locked (`locked`) to the latest lock (the
    /// events of an earlier lock are ignored).
    pub fn is_locked(&self) -> bool {
        self.events.lock.locked
    }

    /// Whether the compositor gave up on the latest lock (`finished`).
    pub fn is_lock_finished(&self) -> bool {
        self.events.lock.finished
    }

    /// Unlocks the session and destroys the lock (`unlock_and_destroy`).
    pub fn unlock_session(&mut self) -> Result<(), ClientError> {
        let lock = self
            .events
            .lock
            .lock
            .take()
            .ok_or(ClientError::NoSessionLock)?;
        lock.unlock_and_destroy();
        Ok(())
    }

    /// Destroys lock surface `surface`, its role and then its wl_surface, as a lock client
    /// does when its output goes.
    pub fn destroy_lock_surface(&mut self, surface: ClientLockSurface) -> Result<(), ClientError> {
        let s = self
            .events
            .lock
            .surfaces
            .get(surface.0)
            .ok_or(ClientError::UnknownLockSurface)?;
        s.role.destroy();
        s.surface.destroy();
        Ok(())
    }

    /// Destroys the lock without unlocking (`destroy`): giving it up before it holds.
    pub fn destroy_lock(&mut self) -> Result<(), ClientError> {
        let lock = self
            .events
            .lock
            .lock
            .take()
            .ok_or(ClientError::NoSessionLock)?;
        lock.destroy();
        Ok(())
    }
}

impl Dispatch<ExtSessionLockV1, ()> for Events {
    fn event(
        events: &mut Self,
        lock: &ExtSessionLockV1,
        event: ext_session_lock_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if events.lock.lock.as_ref() != Some(lock) {
            return;
        }
        match event {
            ext_session_lock_v1::Event::Locked => events.lock.locked = true,
            ext_session_lock_v1::Event::Finished => events.lock.finished = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtSessionLockSurfaceV1, usize> for Events {
    fn event(
        events: &mut Self,
        _role: &ExtSessionLockSurfaceV1,
        event: ext_session_lock_surface_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let ext_session_lock_surface_v1::Event::Configure {
            serial,
            width,
            height,
        } = event
        else {
            return;
        };
        if let Some(s) = events.lock.surfaces.get_mut(*key) {
            s.configure = Some(serial);
            s.sizes.push((width, height));
        }
    }
}

impl Dispatch<WlCallback, LockFrame> for Events {
    fn event(
        events: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        frame: &LockFrame,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event
            && let Some(s) = events.lock.surfaces.get_mut(frame.0)
        {
            s.frames_done += 1;
        }
    }
}

delegate_noop!(Events: ignore ExtSessionLockManagerV1);
