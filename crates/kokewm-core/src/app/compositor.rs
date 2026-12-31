// SPDX-License-Identifier: GPL-3.0-or-later
//! wl_compositor and wl_shm handling.

#[cfg(all(test, feature = "testkit"))]
mod damage_tests;
#[cfg(all(test, feature = "testkit"))]
mod depth_tests;
#[cfg(all(test, feature = "testkit"))]
mod shm_pool_tests;
#[cfg(all(test, feature = "testkit"))]
mod tests;
pub(super) mod tree_depth;

use koke_resource::census::Tracked;
use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource as _};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    CompositorClientState, CompositorHandler, CompositorState, with_states,
};
use smithay::wayland::shm::{ShmHandler, ShmState};

use self::tree_depth::{MAX_DEPTH, TooDeep};
use super::State;
use super::census_keys::SURFACES;
use super::client::{ClientProcess, ClientState};

/// Counts a surface for as long as its data map lives.
struct TrackedSurface(#[expect(dead_code, reason = "held only for its Drop")] Tracked);

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.globals.shell.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        client
            .get_data::<ClientState>()
            .expect("clients are only added through State::insert_client")
            .compositor()
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        let census = &self.census;
        with_states(surface, |states| {
            states
                .data_map
                .insert_if_missing_threadsafe(|| TrackedSurface(census.track(SURFACES)));
        });
        Self::sync_implicitly(surface);
        Self::follow_dmabuf_commits(surface);
        Self::follow_representation(surface);
        Self::pace_timed_commits(surface);
    }

    fn new_subsurface(&mut self, surface: &WlSurface, parent: &WlSurface) {
        if let Err(too_deep) = tree_depth::check_joined(surface, parent) {
            self.end_too_deep(surface, &too_deep);
            return;
        }
        self.subsurface_made(surface);
    }

    fn commit(&mut self, surface: &WlSurface) {
        // Before Smithay lets go of the buffer that a closing window shows.
        self.closing_commit(surface);
        self.rate_committed(surface);
        self.capture_contents_committed(surface);
        on_commit_buffer_handler::<Self>(surface);
        super::presentation::feedback_committed(surface);
        self.cursor_committed(surface);
        Self::decoration_committed(surface);
        self.window_committed(surface);
        self.layer_committed(surface);
        self.activation_committed(surface);
        self.popup_committed(surface);
        self.agent_view_committed(surface);
        self.input_popup_committed(surface);
        self.drag_icon_committed(surface);
        self.redraw_committed(surface);
        // Looked at once for all the commits a dispatch applies ([`Self::settle_pointer`]).
        self.mark_pointer_stale();
        #[cfg(all(test, feature = "testkit"))]
        super::frame_loop::count_applied(surface);
    }

    fn destroyed(&mut self, surface: &WlSurface) {
        self.forget_toplevel(surface);
        self.forget_lock_surface(surface);
        self.activation_surface_destroyed(surface);
        self.frame_callbacks.parent_destroyed(surface);
        self.redraw_destroyed();
    }
}

impl State {
    /// Ends the client whose new subsurface `surface` made a tree `too_deep` with
    /// `wl_display.error(no_memory)`, as kokeWM's other bounds that the protocol does not
    /// have end a client.
    fn end_too_deep(&self, surface: &WlSurface, too_deep: &TooDeep) {
        let Some(client) = surface.client() else {
            return;
        };
        let client = client.id();
        tracing::warn!(
            pid = %ClientProcess::pid_of(&client, &self.display)
                .map_or_else(|| "unknown".to_owned(), |pid| pid.to_string()),
            depth = too_deep.depth,
            limit = MAX_DEPTH,
            "a client is ended: past the depth of subsurface trees (no_memory)"
        );
        crate::protocols::no_memory::end_client(&self.display, &client, too_deep.to_string());
    }
}

impl BufferHandler for State {
    /// A dmabuf's imports are forgotten at once (Note 5 of the M6 notes).
    fn buffer_destroyed(&mut self, buffer: &WlBuffer) {
        self.dmabuf_destroyed(buffer);
    }
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.globals.present.shm
    }
}
