// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-system-bell-v1: a client rings the bell, for one of its surfaces or for none. What a
//! ring does, and how often, is the handler's, which is told whose ring it is (Smithay's own
//! module does not say).

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, backend::GlobalId,
};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use wayland_protocols::xdg::system_bell::v1::server::xdg_system_bell_v1::{
    Request, XdgSystemBellV1,
};

pub(crate) trait SystemBellHandler {
    /// `client` rang the bell, for `surface` if it named one (of any role, or of none).
    fn bell_rung(&mut self, client: &Client, surface: Option<WlSurface>);
}

pub(crate) struct Bell;

pub(crate) fn create_global<D: GlobalDispatch<XdgSystemBellV1, Bell> + 'static>(
    display: &DisplayHandle,
) -> GlobalId {
    display.create_global::<D, XdgSystemBellV1, _>(1, Bell)
}

impl<D: Dispatch<XdgSystemBellV1, Bell> + 'static> GlobalDispatch2<XdgSystemBellV1, D> for Bell {
    fn bind(
        &self,
        _: &mut D,
        _: &DisplayHandle,
        _: &Client,
        resource: New<XdgSystemBellV1>,
        init: &mut DataInit<'_, D>,
    ) {
        init.init(resource, Bell);
    }
}

impl<D: SystemBellHandler + 'static> Dispatch2<XdgSystemBellV1, D> for Bell {
    fn request(
        &self,
        state: &mut D,
        client: &Client,
        _: &XdgSystemBellV1,
        request: Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, D>,
    ) {
        match request {
            Request::Ring { surface } => state.bell_rung(client, surface),
            Request::Destroy => {}
            _ => unreachable!(),
        }
    }
}
