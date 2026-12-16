// SPDX-License-Identifier: GPL-3.0-or-later
//! The clients that hold the most live dmabuf wl_buffers, as the log names them (judgment-log
//! 135, F2, F3): each by its pid, its live buffers by release state, its commits queued with
//! a dmabuf, how many of its unreleased and queued dmabufs its orphaned subsurfaces' trees
//! hold (shown or queued by a surface whose wl_subsurface the client destroyed and whose
//! wl_surface it kept: the client's to let go of, not a release kokeWM withholds;
//! judgment-log 135.7), the plane fds and bytes kokeWM keeps for them, the most buffers on
//! one plane file, and how many of a sample its client let go of. Counts and pids only, never
//! a title or a client's name (m2-plan 3.40). A line of its own follows each census line:
//!
//! `dmabuf holders top=pid:1234,live:40,never:0,unreleased:3,released_idle:37,queued:0,
//! orphan_held:0,fds:80,bytes:248832000,per_bo_max:1,freed:12/40`

use std::fmt;

use std::sync::PoisonError;

use smithay::backend::renderer::utils::RendererSurfaceStateUserData;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{BufferAssignment, SurfaceAttributes, SurfaceData, with_states};
use smithay::wayland::dmabuf::get_dmabuf;

use super::buffers::{Freed, Holder};
use crate::app::State;
use crate::app::client::ClientProcess;
use crate::app::frame_callbacks::is_orphan;
use crate::app::windows::root_surface;

/// How many of the clients holding the most a line names.
const TOP: usize = 3;

/// One client's line: `pid:P,live:N,…,freed:k/m` (`pid:unknown` for a pid that cannot be
/// read).
pub(crate) struct HolderLine {
    pid: Option<u32>,
    holder: Holder,
    queued: u64,
    orphan_held: u64,
    freed: Freed,
}

impl fmt::Display for HolderLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.pid {
            Some(pid) => write!(f, "pid:{pid}")?,
            None => f.write_str("pid:unknown")?,
        }
        let h = &self.holder;
        write!(
            f,
            ",live:{},never:{},unreleased:{},released_idle:{},queued:{},orphan_held:{},fds:{},\
             bytes:{},per_bo_max:{},freed:{}/{}",
            h.live,
            h.never_attached,
            h.attached_unreleased,
            h.released_idle,
            self.queued,
            self.orphan_held,
            h.fds,
            h.bytes,
            h.per_bo_max,
            self.freed.freed,
            self.freed.sampled,
        )
    }
}

/// The clients that hold the most live dmabuf wl_buffers, the most first: their lines
/// joined by `;`, `none` without one.
pub(crate) struct TopHolders(Vec<HolderLine>);

impl fmt::Display for TopHolders {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("none");
        }
        for (i, line) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(";")?;
            }
            write!(f, "{line}")?;
        }
        Ok(())
    }
}

impl State {
    /// The clients that hold the most live dmabuf wl_buffers.
    pub(crate) fn top_dmabuf_holders(&self) -> TopHolders {
        TopHolders(
            self.dmabuf_buffers
                .holders(TOP)
                .into_iter()
                .map(|holder| self.dmabuf_holder_line(holder))
                .collect(),
        )
    }

    /// The line of `holder`.
    pub(crate) fn dmabuf_holder_line(&self, holder: Holder) -> HolderLine {
        let pid = holder
            .client
            .as_ref()
            .and_then(|id| ClientProcess::pid_of(id, &self.display));
        let held = holder
            .client
            .as_ref()
            .map_or_else(SurfaceHeld::default, |id| self.dmabufs_surfaces_hold(id));
        let freed = self.dmabuf_buffers.freed(&holder.client);
        HolderLine {
            pid,
            holder,
            queued: held.queued,
            orphan_held: held.orphan_held,
            freed,
        }
    }

    /// Logs the clients that hold the most live dmabuf wl_buffers (after each census line).
    pub(crate) fn log_dmabuf_holders(&self) {
        tracing::info!(top = %self.top_dmabuf_holders(), "dmabuf holders");
    }

    /// What the surfaces of `client` hold of its dmabufs: its states committed with one and
    /// not applied yet (held by a blocker, such as a fence wait, or waiting for a
    /// synchronized subsurface's parent), and the dmabufs its orphans' trees show or queue. A
    /// walk of its objects, for the log lines only.
    fn dmabufs_surfaces_hold(&self, client: &ClientId) -> SurfaceHeld {
        let mut objects = Vec::new();
        let walked = self
            .display
            .backend_handle()
            .with_all_objects_for(client.clone(), |id| objects.push(id));
        if walked.is_err() {
            return SurfaceHeld::default();
        }
        let mut held = SurfaceHeld::default();
        for surface in objects
            .into_iter()
            .filter_map(|id| WlSurface::from_id(&self.display, id).ok())
            .filter(Resource::is_alive)
        {
            let orphaned = is_orphan(&root_surface(&surface));
            let (queued, shown) = with_states(&surface, |states| {
                let attributes = states.cached_state.get::<SurfaceAttributes>();
                let queued = attributes.queued().filter(|state| {
                    matches!(&state.buffer, Some(BufferAssignment::NewBuffer(buffer))
                        if get_dmabuf(buffer).is_ok())
                });
                let queued = u64::try_from(queued.count()).unwrap_or(u64::MAX);
                let shown = orphaned && shows_a_dmabuf(states);
                (queued, shown)
            });
            held.queued = held.queued.saturating_add(queued);
            if orphaned {
                held.orphan_held = held
                    .orphan_held
                    .saturating_add(queued)
                    .saturating_add(u64::from(shown));
            }
        }
        held
    }
}

/// What a client's surfaces hold of its dmabufs ([`State::dmabufs_surfaces_hold`]).
#[derive(Debug, Default)]
struct SurfaceHeld {
    /// States committed with a dmabuf and not applied yet.
    queued: u64,
    /// The dmabufs its orphans' trees show, and their queued states'.
    orphan_held: u64,
}

/// Whether the surface of `states` shows a dmabuf (the renderer state's buffer).
fn shows_a_dmabuf(states: &SurfaceData) -> bool {
    states
        .data_map
        .get::<RendererSurfaceStateUserData>()
        .is_some_and(|data| {
            data.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .buffer()
                .is_some_and(|buffer| get_dmabuf(buffer).is_ok())
        })
}
