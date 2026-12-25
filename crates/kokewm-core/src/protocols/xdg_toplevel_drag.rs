// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-toplevel-drag-v1 as kokeWM serves it: a client makes a toplevel drag of a data source
//! and attaches a toplevel to it, which then goes with the pointer while the source is
//! dragged (a tab taken out of its window).
//!
//! This module speaks the protocol and keeps which toplevel is attached to which source; the
//! drag itself, and what moves with it, are the handler's. A source has one toplevel drag
//! ever (`invalid_source`), and a toplevel drag has one toplevel until that goes or unmaps
//! ([`ToplevelDrags::toplevel_unmapped`]; else `toplevel_attached`).
//!
//! What the protocol asks for beyond that and kokeWM does not enforce:
//!
//! - A toplevel drag let go during its source's drag ends the drag, not the client
//!   (`ongoing_drag`): Chromium 159 has a path that lets it go just before the source, as a
//!   window of the drag is destroyed, and would lose all its windows.
//! - One of a drag that never started or was denied goes without that error too: nothing would
//!   tell the client that such a drag ended.
//! - A toplevel drag made after `start_drag` works.
//! - A source with a toplevel drag that a client sets as the selection is a selection (Smithay
//!   does not say which source that is).

use std::collections::HashMap;

use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::utils::{Logical, Point};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::toplevel_drag::v1::server::{
    xdg_toplevel_drag_manager_v1::{self as manager, XdgToplevelDragManagerV1},
    xdg_toplevel_drag_v1::{self as drag, XdgToplevelDragV1},
};

/// What the compositor does for xdg-toplevel-drag.
pub(crate) trait ToplevelDragHandler {
    /// The toplevel drags the clients made.
    fn toplevel_drags(&mut self) -> &mut ToplevelDrags;

    /// The client let the toplevel drag of `source` go: a drag of it that goes on ends.
    fn toplevel_drag_let_go(&mut self, source: &WlDataSource);

    /// A toplevel was attached to a toplevel drag, or a toplevel drag went.
    fn attachment_changed(&mut self);
}

/// A toplevel attached to a toplevel drag.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Attached {
    pub(crate) toplevel: XdgToplevel,
    /// Where the pointer is to hold it, from its window geometry's top left corner: a hint of
    /// the client's, any numbers.
    pub(crate) offset: Point<i32, Logical>,
}

/// The toplevel drags the clients made, each with what is attached to it.
#[derive(Debug, Default)]
pub(crate) struct ToplevelDrags {
    /// By their source.
    drags: HashMap<ObjectId, ToplevelDrag>,
    /// At how many of them those whose source went are forgotten: noting one does not look
    /// through all of them each time.
    sweep_at: usize,
}

#[derive(Debug)]
struct ToplevelDrag {
    source: WlDataSource,
    attached: Option<Attached>,
}

impl ToplevelDrags {
    /// Whether a toplevel drag was made of `source`.
    pub(crate) fn has(&self, source: &WlDataSource) -> bool {
        self.of(source).is_some()
    }

    /// What is attached to the toplevel drag of `source`.
    pub(crate) fn attached(&self, source: &WlDataSource) -> Option<&Attached> {
        self.of(source)?.attached.as_ref()
    }

    /// `toplevel` was unmapped (or is about to go): it is attached to no drag any more.
    pub(crate) fn toplevel_unmapped(&mut self, toplevel: &XdgToplevel) {
        for drag in self.drags.values_mut() {
            drag.attached
                .take_if(|attached| attached.toplevel == *toplevel);
        }
    }

    #[cfg(all(test, feature = "testkit"))]
    pub(crate) fn len(&self) -> usize {
        self.drags.len()
    }

    /// Notes a toplevel drag of `source`. False if it has one, or had one.
    fn add(&mut self, source: &WlDataSource) -> bool {
        if self.has(source) {
            return false;
        }
        if self.drags.len() >= self.sweep_at {
            self.drags.retain(|_, drag| drag.source.is_alive());
            self.sweep_at = (2 * self.drags.len()).max(16);
        }
        let drag = ToplevelDrag {
            source: source.clone(),
            attached: None,
        };
        self.drags.insert(source.id(), drag);
        true
    }

    /// Attaches `attached` to the toplevel drag of `source`. False if one is attached.
    fn attach(&mut self, source: &WlDataSource, attached: Attached) -> bool {
        // None if the source went: there is nothing left to drag.
        let Some(drag) = self.drags.get_mut(&source.id()) else {
            return true;
        };
        if drag.attached.is_some() {
            return false;
        }
        drag.attached = Some(attached);
        true
    }

    /// The toplevel drag of `source` went. The source stays used while it lives.
    fn detach(&mut self, source: &WlDataSource) {
        if !source.is_alive() {
            self.drags.remove(&source.id());
        } else if let Some(drag) = self.drags.get_mut(&source.id()) {
            drag.attached = None;
        }
    }

    fn of(&self, source: &WlDataSource) -> Option<&ToplevelDrag> {
        self.drags.get(&source.id())
    }
}

/// The data of the global and of the bound managers.
#[derive(Debug)]
pub(crate) struct Manager;

/// A toplevel drag's object's data: the source it is of.
#[derive(Debug)]
pub(crate) struct DragOf(WlDataSource);

/// Creates the global on `display`, for every client.
pub(crate) fn create_global<D>(display: &DisplayHandle)
where
    D: GlobalDispatch<XdgToplevelDragManagerV1, Manager> + 'static,
{
    display.create_global::<D, XdgToplevelDragManagerV1, _>(1, Manager);
}

impl<D> GlobalDispatch2<XdgToplevelDragManagerV1, D> for Manager
where
    D: Dispatch<XdgToplevelDragManagerV1, Manager> + 'static,
{
    fn bind(
        &self,
        _state: &mut D,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<XdgToplevelDragManagerV1>,
        data_init: &mut DataInit<'_, D>,
    ) {
        data_init.init(resource, Manager);
    }
}

impl<D> Dispatch2<XdgToplevelDragManagerV1, D> for Manager
where
    D: Dispatch<XdgToplevelDragV1, DragOf> + ToplevelDragHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        resource: &XdgToplevelDragManagerV1,
        request: manager::Request,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            manager::Request::GetXdgToplevelDrag { id, data_source } => {
                if !state.toplevel_drags().add(&data_source) {
                    resource.post_error(
                        manager::Error::InvalidSource,
                        "the data source already has a toplevel drag",
                    );
                    return;
                }
                data_init.init(id, DragOf(data_source));
            }
            manager::Request::Destroy => {}
            _ => unreachable!(),
        }
    }
}

impl<D> Dispatch2<XdgToplevelDragV1, D> for DragOf
where
    D: ToplevelDragHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        resource: &XdgToplevelDragV1,
        request: drag::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        let Self(source) = self;
        match request {
            drag::Request::Attach {
                toplevel,
                x_offset,
                y_offset,
            } => {
                let attached = Attached {
                    toplevel,
                    offset: (x_offset, y_offset).into(),
                };
                if state.toplevel_drags().attach(source, attached) {
                    state.attachment_changed();
                } else {
                    resource.post_error(
                        drag::Error::ToplevelAttached,
                        "a toplevel is attached already",
                    );
                }
            }
            drag::Request::Destroy => state.toplevel_drag_let_go(source),
            _ => unreachable!(),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, _resource: &XdgToplevelDragV1) {
        let Self(source) = self;
        state.toplevel_drags().detach(source);
        state.attachment_changed();
    }
}
