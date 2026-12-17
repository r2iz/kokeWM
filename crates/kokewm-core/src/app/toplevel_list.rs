// SPDX-License-Identifier: GPL-3.0-or-later
//! The toplevel list other programs read (m3-plan T1, ADR-010 decision 16): `wm::export`'s
//! list, brought up to date with the window manager once per loop iteration
//! ([`State::refresh_published`]), told on ext-foreign-toplevel-list to the clients that
//! hold the toplevel_list cap, and named the same way by `kokectl debug toplevels`.
//!
//! A toplevel's identifier is `GENERATION.ID`: the launch's generation (8 hex digits, from
//! the monotonic clock when kokeWM starts: [`launch_generation`]) and its [`ExportId`] in
//! decimal, so that an identifier kept from an earlier launch (by a script's `kokectl debug
//! toplevels`) names no window of this one, but for a chance of about 2^-32 that two launches
//! share a generation. What kokeWM logs of the list is ids and counts, never titles (m3-plan 3.51).

#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::collections::BTreeMap;

use koke_time::MonoTime;

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::wayland::foreign_toplevel_list::{
    ForeignToplevelHandle, ForeignToplevelListHandler, ForeignToplevelListState,
};

use super::State;
use super::client::ClientCaps;
use crate::wm::WindowId;
use crate::wm::export::{Export, ExportId, ToplevelChange, ToplevelInfo};

/// The toplevel list and its protocol objects.
pub(crate) struct ToplevelList {
    export: Export,
    protocol: ForeignToplevelListState,
    /// The protocol's handle of each listed toplevel.
    handles: BTreeMap<ExportId, ForeignToplevelHandle>,
    /// This launch's generation, the first part of every identifier.
    generation: u32,
    /// `(windows.generation(), outputs.generation())` as last published.
    last_published: Option<(u64, u64)>,
}

impl ToplevelList {
    /// The empty list of the launch of `generation` ([`launch_generation`]), and its global
    /// on `display` for the clients that hold the toplevel_list cap.
    pub(crate) fn new(display: &DisplayHandle, generation: u32) -> Self {
        Self {
            export: Export::default(),
            protocol: ForeignToplevelListState::new_with_filter::<State>(
                display,
                ClientCaps::filter(ClientCaps::TOPLEVEL_LIST),
            ),
            handles: BTreeMap::new(),
            generation,
            last_published: None,
        }
    }

    /// The toplevels, in the order they mapped.
    pub(crate) fn list(&self) -> &[ToplevelInfo] {
        self.export.list()
    }

    /// The window of toplevel `id`, while it is mapped.
    pub(crate) fn window(&self, id: ExportId) -> Option<WindowId> {
        self.export.window(id)
    }

    /// The toplevel of window `window`, while it is mapped.
    pub(crate) fn id_of(&self, window: WindowId) -> Option<ExportId> {
        self.export.id_of(window)
    }

    /// The identifier of toplevel `id`: what ext-foreign-toplevel-list and `kokectl debug
    /// toplevels` name it by (at most 29 printable ASCII bytes).
    pub(crate) fn identifier(&self, id: ExportId) -> String {
        format!("{:08x}.{}", self.generation, id.get())
    }

    /// Tells the list's clients of `changes`.
    fn tell(&mut self, changes: Vec<ToplevelChange>) {
        for change in changes {
            match change {
                ToplevelChange::Added(info) => {
                    let handle = self.protocol.new_toplevel_with_identifier::<State>(
                        info.title,
                        info.app_id,
                        self.identifier(info.id),
                    );
                    handle.user_data().insert_if_missing(|| info.id);
                    self.handles.insert(info.id, handle);
                }
                ToplevelChange::Changed(info) => {
                    let Some(handle) = self.handles.get(&info.id) else {
                        continue;
                    };
                    // The list tells the title and the app_id only; a change of the state
                    // alone sends nothing.
                    if handle.title() != info.title || handle.app_id() != info.app_id {
                        handle.send_title(&info.title);
                        handle.send_app_id(&info.app_id);
                        handle.send_done();
                    }
                }
                ToplevelChange::Removed(id) => {
                    if let Some(handle) = self.handles.remove(&id) {
                        self.protocol.remove_toplevel(&handle);
                    }
                }
            }
        }
    }
}

/// The generation of a launch that starts at `start`: the low 32 bits of its nanoseconds,
/// which differ from one launch to the next but for a chance of about 2^-32 (they wrap
/// every 4.29 s).
pub(crate) fn launch_generation(start: MonoTime) -> u32 {
    u32::try_from(start.since_origin().as_nanos() % (1 << 32)).expect("below 2^32")
}

impl State {
    /// The toplevel list other programs read.
    pub(crate) fn toplevel_list(&self) -> &ToplevelList {
        &self.toplevel_list
    }

    /// Brings the toplevel list up to the window manager's windows and tells the list's
    /// clients what changed.
    pub(super) fn publish_toplevels(&mut self) {
        let key = (self.windows.generation(), self.outputs.generation());
        if self.toplevel_list.last_published == Some(key) {
            return;
        }
        self.toplevel_list.last_published = Some(key);
        let world = self.windows.world();
        let outputs: BTreeMap<WindowId, _> = world
            .windows
            .iter()
            .map(|w| (w.id, self.window_outputs(w.id)))
            .collect();
        let changes = self
            .toplevel_list
            .export
            .update(&world, |id| outputs.get(&id).cloned().unwrap_or_default());
        if changes.is_empty() {
            return;
        }
        tracing::debug!(
            changes = changes.len(),
            toplevels = self.toplevel_list.list().len(),
            "toplevel list changed"
        );
        self.tell_taskbars(&changes);
        self.toplevel_list.tell(changes);
        self.portal_windows_changed();
    }
}

impl ForeignToplevelListHandler for State {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.toplevel_list.protocol
    }
}
