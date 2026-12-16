// SPDX-License-Identifier: GPL-3.0-or-later
//! The fds kokeWM holds for a client's objects other than its live dmabuf wl_buffers
//! (judgment-log 145, C6-2): Smithay keeps a wl_shm pool's fd while the pool or a wl_buffer
//! made of it lives, the planes added to a `zwp_linux_buffer_params_v1` until the params make
//! their buffer or go, an imported syncobj timeline's fd, a security context's listening and
//! close fds until its commit (Smithay then hands them to the listener's source, or closes
//! them), and the fds of the buffers a surface holds after the client destroyed their
//! wl_buffers (its pool's fd, or its dmabuf's planes): the one the renderer state shows, the
//! one attached and not committed, and those committed and not applied yet. A client's count
//! is read from its live objects: one fd for each wl_shm pool, shm wl_buffer and timeline,
//! four (Smithay's `MAX_PLANES`) for each dmabuf params, two for each security context, and
//! each destroyed wl_buffer its surfaces hold once with its own fds. It is an upper bound:
//! kokeWM sees neither which pool a buffer is of nor how many planes a params holds (none
//! once it made its buffer; clients destroy their params then), nor a security context's
//! commit (a live context counts its 2 fds before or after it).
//! A destroyed timeline that a surface's sync points still hold is not counted: Smithay
//! keeps some of those points out of sight. Nor is a destroyed wl_buffer an image-copy frame
//! waiting for its source to change still holds (`app::capture`; a connection's sessions have
//! no bound). The fd pressure's shed counts a client's count with its dmabufs' plane fds, and
//! a client whose count passes the budget is ended (`app::fd_pressure`). The bound is a
//! connection's: one program may open many.
//!
//! `objects=pid:1234,shm_pools:2,shm_buffers:3,dmabuf_params:0,timelines:0,security_contexts:0,destroyed_buffer_fds:1,fds:6`

use std::collections::HashSet;
use std::fmt;

use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{DisplayHandle, Resource};
use smithay::wayland::compositor::{BufferAssignment, SurfaceAttributes, with_states};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::shm::ShmBufferUserData;

use super::client::ClientProcess;

/// The fds a client's objects may make kokeWM hold (judgment-log 145, C6-2): 8192, 1.6 % of
/// the 524288 hard limit kokeWM raises its soft one to; a toolkit holds a few pools and
/// buffers for each of its windows, and the count may be twice the fds (a pool and its one
/// buffer).
pub(crate) const BUDGET: u64 = 8192;
/// The planes a dmabuf params holds at most (Smithay's `MAX_PLANES`).
const PARAMS_FDS: u64 = 4;
/// A security context's listening fd and close fd, which it holds until its commit: counted
/// while it lives, before or after its commit (an upper estimate: kokeWM does not see the
/// commit).
const SECURITY_CONTEXT_FDS: u64 = 2;

/// A client's live objects that hold fds of kokeWM's.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ObjectFds {
    pub(crate) shm_pools: u64,
    pub(crate) shm_buffers: u64,
    pub(crate) dmabuf_params: u64,
    pub(crate) timelines: u64,
    pub(crate) security_contexts: u64,
    /// The fds of the buffers its surfaces hold whose wl_buffers it destroyed.
    pub(crate) destroyed_buffer_fds: u64,
}

impl ObjectFds {
    /// The most fds of kokeWM's they hold.
    pub(crate) fn fds(self) -> u64 {
        self.shm_pools
            .saturating_add(self.shm_buffers)
            .saturating_add(self.dmabuf_params.saturating_mul(PARAMS_FDS))
            .saturating_add(self.timelines)
            .saturating_add(self.security_contexts.saturating_mul(SECURITY_CONTEXT_FDS))
            .saturating_add(self.destroyed_buffer_fds)
    }

    /// Those of `client` on `display` (a walk of its objects); `None` for a client gone.
    pub(crate) fn of(client: &ClientId, display: &DisplayHandle) -> Option<Self> {
        let mut held = Self::default();
        let (mut buffers, mut surfaces) = (Vec::new(), Vec::new());
        display
            .backend_handle()
            .with_all_objects_for(client.clone(), |id| match id.interface().name {
                "wl_shm_pool" => held.shm_pools += 1,
                "zwp_linux_buffer_params_v1" => held.dmabuf_params += 1,
                "wp_linux_drm_syncobj_timeline_v1" => held.timelines += 1,
                "wp_security_context_v1" => held.security_contexts += 1,
                "wl_buffer" => buffers.push(id),
                "wl_surface" => surfaces.push(id),
                _ => {}
            })
            .ok()?;
        let shm_buffers = buffers
            .into_iter()
            .filter_map(|id| WlBuffer::from_id(display, id).ok())
            .filter(|buffer| buffer.data::<ShmBufferUserData>().is_some())
            .count();
        held.shm_buffers = u64::try_from(shm_buffers).unwrap_or(u64::MAX);
        let mut destroyed = HashSet::new();
        for surface in surfaces
            .into_iter()
            .filter_map(|id| WlSurface::from_id(display, id).ok())
        {
            for buffer in held_buffers(&surface) {
                if !buffer.is_alive() && destroyed.insert(buffer.id()) {
                    held.destroyed_buffer_fds =
                        held.destroyed_buffer_fds.saturating_add(fds_of(&buffer));
                }
            }
        }
        Some(held)
    }

    /// The line of `client`'s, named by its pid.
    pub(crate) fn line(self, client: &ClientId, display: &DisplayHandle) -> ObjectFdsLine {
        ObjectFdsLine {
            pid: ClientProcess::pid_of(client, display),
            objects: self,
        }
    }
}

/// The wl_buffers `surface` holds: the one its renderer state shows, and those its states
/// assign: the pending one (attached and not committed), those committed and not applied yet
/// (behind a blocker, or a synchronized subsurface's parent), and the current one (until the
/// commit handler takes it).
fn held_buffers(surface: &WlSurface) -> Vec<WlBuffer> {
    let mut buffers: Vec<WlBuffer> =
        with_renderer_surface_state(surface, |s| s.buffer().map(|shown| WlBuffer::clone(shown)))
            .flatten()
            .into_iter()
            .collect();
    let assigned = |state: &SurfaceAttributes| match &state.buffer {
        Some(BufferAssignment::NewBuffer(buffer)) => Some(buffer.clone()),
        _ => None,
    };
    with_states(surface, |states| {
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        buffers.extend(attributes.queued().filter_map(assigned));
        buffers.extend(assigned(attributes.pending()));
        buffers.extend(assigned(attributes.current()));
    });
    buffers
}

/// The fds of kokeWM's that `buffer` holds: its pool's one for an shm buffer, its planes for a
/// dmabuf, none for another kind.
fn fds_of(buffer: &WlBuffer) -> u64 {
    if buffer.data::<ShmBufferUserData>().is_some() {
        1
    } else {
        get_dmabuf(buffer).map_or(0, |dmabuf| {
            u64::try_from(dmabuf.num_planes()).unwrap_or(u64::MAX)
        })
    }
}

/// Every client's on `display` that holds any.
pub(crate) fn survey(display: &DisplayHandle) -> Vec<(ClientId, ObjectFds)> {
    let mut clients = Vec::new();
    display
        .backend_handle()
        .with_all_clients(|client| clients.push(client));
    clients
        .into_iter()
        .filter_map(|client| {
            let held = ObjectFds::of(&client, display)?;
            (held.fds() > 0).then_some((client, held))
        })
        .collect()
}

/// One client's line: `pid:P,shm_pools:…,fds:N` (`pid:unknown` for a pid that cannot be
/// read).
pub(crate) struct ObjectFdsLine {
    pid: Option<u32>,
    objects: ObjectFds,
}

impl fmt::Display for ObjectFdsLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.pid {
            Some(pid) => write!(f, "pid:{pid}")?,
            None => f.write_str("pid:unknown")?,
        }
        let o = self.objects;
        write!(
            f,
            ",shm_pools:{},shm_buffers:{},dmabuf_params:{},timelines:{},security_contexts:{},\
             destroyed_buffer_fds:{},fds:{}",
            o.shm_pools,
            o.shm_buffers,
            o.dmabuf_params,
            o.timelines,
            o.security_contexts,
            o.destroyed_buffer_fds,
            o.fds()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::ObjectFds;

    /// A params counts as its most planes, a security context as its two fds; a pool, a
    /// buffer and a timeline as one each; a destroyed buffer held as its own fds.
    #[test]
    fn the_count_is_the_most_fds_the_objects_hold() {
        let objects = ObjectFds {
            shm_pools: 2,
            shm_buffers: 3,
            dmabuf_params: 5,
            timelines: 7,
            security_contexts: 11,
            destroyed_buffer_fds: 13,
        };
        assert_eq!(objects.fds(), 2 + 3 + 4 * 5 + 7 + 2 * 11 + 13);
        assert_eq!(ObjectFds::default().fds(), 0);
    }
}
