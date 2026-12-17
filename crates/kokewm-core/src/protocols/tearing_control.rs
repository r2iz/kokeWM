// SPDX-License-Identifier: GPL-3.0-or-later
//! tearing-control-v1. Ownership follows the object, presentation follows the commit.

use std::sync::atomic::{AtomicBool, Ordering};

use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum, Weak,
    backend::{ClientId, GlobalId},
    protocol::wl_surface::WlSurface,
};
use smithay::wayland::{
    Dispatch2, GlobalDispatch2,
    compositor::{
        BufferAssignment, Cacheable, SurfaceAttributes, add_pre_commit_hook, with_states,
    },
};
use wayland_protocols::wp::tearing_control::v1::server::{
    wp_tearing_control_manager_v1::{self as manager, WpTearingControlManagerV1},
    wp_tearing_control_v1::{self as control, PresentationHint, WpTearingControlV1},
};

#[derive(Clone, Copy, Default)]
struct Hint {
    asynchronous: bool,
    buffer_async: bool,
}

impl Cacheable for Hint {
    fn commit(&mut self, _: &DisplayHandle) -> Self {
        *self
    }
    fn merge_into(self, into: &mut Self, _: &DisplayHandle) {
        *into = self;
    }
}

/// Whether the surface's last applied commit permits tearing. Defaults to vsync.
pub(crate) fn wants_async(surface: &WlSurface) -> bool {
    with_states(surface, |states| {
        states.cached_state.get::<Hint>().current().asynchronous
    })
}

/// Whether the applied buffer was committed with permission that has not been revoked.
pub(crate) fn buffer_wants_async(surface: &WlSurface) -> bool {
    with_states(surface, |states| {
        states.cached_state.get::<Hint>().current().buffer_async
    })
}

// Snapshot before synchronized or blocked commits can merge a later hint into this buffer.
fn snapshot_buffer(surface: &WlSurface) {
    with_states(surface, |states| {
        let mut hints = states.cached_state.get::<Hint>();
        let hint = hints.pending();
        hint.buffer_async = hint.asynchronous
            && match states
                .cached_state
                .get::<SurfaceAttributes>()
                .pending()
                .buffer
            {
                Some(BufferAssignment::NewBuffer(_)) => true,
                Some(BufferAssignment::Removed) => false,
                None => hint.buffer_async,
            };
    });
}

#[derive(Default)]
struct Associated(AtomicBool);

pub(crate) struct Manager;
pub(crate) struct Control(Weak<WlSurface>);

pub(crate) fn create_global<D: GlobalDispatch<WpTearingControlManagerV1, Manager> + 'static>(
    display: &DisplayHandle,
) -> GlobalId {
    display.create_global::<D, WpTearingControlManagerV1, _>(1, Manager)
}

impl<D: Dispatch<WpTearingControlManagerV1, Manager> + 'static>
    GlobalDispatch2<WpTearingControlManagerV1, D> for Manager
{
    fn bind(
        &self,
        _: &mut D,
        _: &DisplayHandle,
        _: &Client,
        resource: New<WpTearingControlManagerV1>,
        init: &mut DataInit<'_, D>,
    ) {
        init.init(resource, Manager);
    }
}

impl<D: Dispatch<WpTearingControlV1, Control> + 'static> Dispatch2<WpTearingControlManagerV1, D>
    for Manager
{
    fn request(
        &self,
        _: &mut D,
        _: &Client,
        resource: &WpTearingControlManagerV1,
        request: manager::Request,
        _: &DisplayHandle,
        init: &mut DataInit<'_, D>,
    ) {
        match request {
            manager::Request::GetTearingControl { id, surface } => {
                let (first, taken) = with_states(&surface, |states| {
                    let mut first = false;
                    let taken = states
                        .data_map
                        .get_or_insert_threadsafe(|| {
                            first = true;
                            Associated::default()
                        })
                        .0
                        .swap(true, Ordering::Relaxed);
                    (first, taken)
                });
                if taken {
                    resource.post_error(
                        manager::Error::TearingControlExists,
                        "the surface already has a tearing control",
                    );
                    return;
                }
                if first {
                    add_pre_commit_hook::<D, _>(&surface, |_, _, s| snapshot_buffer(s));
                }
                init.init(id, Control(surface.downgrade()));
            }
            manager::Request::Destroy => {}
            _ => unreachable!(),
        }
    }
}

impl<D: 'static> Dispatch2<WpTearingControlV1, D> for Control {
    fn request(
        &self,
        _: &mut D,
        _: &Client,
        _: &WpTearingControlV1,
        request: control::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, D>,
    ) {
        if let control::Request::SetPresentationHint { hint } = request
            && let Ok(surface) = self.0.upgrade()
        {
            with_states(&surface, |states| {
                states.cached_state.get::<Hint>().pending().asynchronous =
                    matches!(hint, WEnum::Value(PresentationHint::Async));
            });
        }
    }

    fn destroyed(&self, _: &mut D, _: ClientId, _: &WpTearingControlV1) {
        if let Ok(surface) = self.0.upgrade() {
            with_states(&surface, |states| {
                states
                    .data_map
                    .get_or_insert_threadsafe(Associated::default)
                    .0
                    .store(false, Ordering::Relaxed);
                states.cached_state.get::<Hint>().pending().asynchronous = false;
            });
        }
    }
}
