// SPDX-License-Identifier: GPL-3.0-or-later
//! ext-foreign-toplevel-list as a [`TestClient`] uses it: a task bar or `grim -T` binds the
//! list and reads every mapped toplevel's identifier, title and app_id. The list is bound
//! only when asked ([`TestClient::bind_toplevel_list`]), since binding it is what starts the
//! events.

use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, QueueHandle, event_created_child};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_handle_v1::{
    self, ExtForeignToplevelHandleV1,
};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::ext_foreign_toplevel_list_v1::{
    self, ExtForeignToplevelListV1,
};

use super::{ClientError, Events, TestClient};

/// A toplevel as the list told it, as of its latest `done`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForeignToplevel {
    /// Its identifier.
    pub identifier: String,
    /// Its title.
    pub title: String,
    /// Its app_id.
    pub app_id: String,
    /// How many `done` events it got.
    pub dones: usize,
    /// It was closed.
    pub closed: bool,
}

/// The list's global, the bound list and what it told.
#[derive(Default)]
pub(super) struct ToplevelList {
    /// The registry and the name of the global, once announced.
    global: Option<(WlRegistry, u32)>,
    list: Option<ExtForeignToplevelListV1>,
    /// The list said it sends nothing more.
    finished: bool,
    /// Every handle the list made, with what it was told: as of the latest `done`, and
    /// since.
    handles: Vec<(ExtForeignToplevelHandleV1, ForeignToplevel, ForeignToplevel)>,
}

impl ToplevelList {
    /// The registry announced the list's global as `name`.
    pub(super) fn announced(&mut self, registry: &WlRegistry, name: u32) {
        self.global = Some((registry.clone(), name));
    }

    /// The handle the list made as `handle`.
    pub(super) fn handle_mut(
        &mut self,
        handle: &ExtForeignToplevelHandleV1,
    ) -> Option<&mut (ExtForeignToplevelHandleV1, ForeignToplevel, ForeignToplevel)> {
        self.handles.iter_mut().find(|(h, _, _)| h == handle)
    }
}

impl TestClient {
    /// Binds ext_foreign_toplevel_list_v1: the compositor then tells of every mapped
    /// toplevel ([`Self::foreign_toplevels`]).
    pub fn bind_toplevel_list(&mut self) -> Result<(), ClientError> {
        let (registry, name) = self
            .events
            .toplevel_list
            .global
            .clone()
            .ok_or(ClientError::MissingGlobal("ext_foreign_toplevel_list_v1"))?;
        let list = registry.bind(name, 1, &self.queue.handle(), ());
        self.events.toplevel_list.list = Some(list);
        Ok(())
    }

    /// Asks the list to stop (`stop`); it says when it did ([`Self::toplevel_list_finished`]).
    pub fn stop_toplevel_list(&mut self) {
        if let Some(list) = &self.events.toplevel_list.list {
            list.stop();
        }
    }

    /// Whether the list said it sends nothing more (`finished`).
    pub fn toplevel_list_finished(&self) -> bool {
        self.events.toplevel_list.finished
    }

    /// Every toplevel the list told of, in the order it told them, as of each one's latest
    /// `done` (closed ones too).
    pub fn foreign_toplevels(&self) -> Vec<ForeignToplevel> {
        self.events
            .toplevel_list
            .handles
            .iter()
            .map(|(_, done, _)| done.clone())
            .collect()
    }

    /// The handle of the `index`th toplevel the list told of (for a capture source).
    pub(super) fn foreign_handle(
        &self,
        index: usize,
    ) -> Result<ExtForeignToplevelHandleV1, ClientError> {
        self.events
            .toplevel_list
            .handles
            .get(index)
            .map(|(handle, _, _)| handle.clone())
            .ok_or(ClientError::UnknownToplevel)
    }
}

impl Dispatch<ExtForeignToplevelListV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &ExtForeignToplevelListV1,
        event: ext_foreign_toplevel_list_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } => {
                events.toplevel_list.handles.push((
                    toplevel,
                    ForeignToplevel::default(),
                    ForeignToplevel::default(),
                ));
            }
            ext_foreign_toplevel_list_v1::Event::Finished => {
                events.toplevel_list.finished = true;
            }
            _ => {}
        }
    }

    event_created_child!(Events, ExtForeignToplevelListV1, [
        ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for Events {
    fn event(
        events: &mut Self,
        handle: &ExtForeignToplevelHandleV1,
        event: ext_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some((_, done, pending)) = events.toplevel_list.handle_mut(handle) else {
            return;
        };
        match event {
            ext_foreign_toplevel_handle_v1::Event::Identifier { identifier } => {
                pending.identifier = identifier;
            }
            ext_foreign_toplevel_handle_v1::Event::Title { title } => pending.title = title,
            ext_foreign_toplevel_handle_v1::Event::AppId { app_id } => pending.app_id = app_id,
            ext_foreign_toplevel_handle_v1::Event::Done => {
                pending.dones += 1;
                *done = pending.clone();
            }
            ext_foreign_toplevel_handle_v1::Event::Closed => {
                pending.closed = true;
                done.closed = true;
                handle.destroy();
            }
            _ => {}
        }
    }
}
