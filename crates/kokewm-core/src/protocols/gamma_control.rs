// SPDX-License-Identifier: GPL-3.0-or-later
//! wlr-gamma-control-unstable-v1, version 1, as kokeWM serves it (ADR-046): Smithay has no
//! implementation. This module only speaks the protocol and keeps its objects' lifetimes: the
//! handler decides whether a client may control an output's gamma and for ramps of how many
//! steps, and takes the ramps the client sets.
//!
//! A control is live from the `gamma_size` it is told until it is told `failed` (never
//! granted, its output went, another reason of the handler's, or a ramp that cannot be read);
//! from then on it is inert: every request but `destroy` is ignored. The manager's `destroy`
//! leaves the controls it made alive (the XML). There is one version, so no event is gated on
//! it.

mod table;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use smithay::reexports::wayland_protocols_wlr::gamma_control::v1::server::zwlr_gamma_control_manager_v1::{
    self, ZwlrGammaControlManagerV1,
};
use smithay::reexports::wayland_protocols_wlr::gamma_control::v1::server::zwlr_gamma_control_v1::{
    self, ZwlrGammaControlV1,
};
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::wayland::{Dispatch2, GlobalDispatch2};

use crate::output::correction::GammaRamp;
use table::TableError;

/// The version of the global, the only one there is.
pub(crate) const VERSION: u32 = 1;

/// The most steps a ramp may have: far above any CRTC's (1024 on i915), so that what is read
/// of a client's file is bounded whatever the driver says.
pub(crate) const MAX_STEPS: u32 = 1 << 16;

/// Identifies one gamma control for as long as it lives (never reused).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct GammaControlId(u64);

/// A gamma control a client asked for (`zwlr_gamma_control_v1`).
#[derive(Clone, Debug)]
pub(crate) struct GammaControl {
    id: GammaControlId,
    resource: ZwlrGammaControlV1,
}

impl GammaControl {
    pub(crate) fn id(&self) -> GammaControlId {
        self.id
    }

    /// Tells the client the control is no longer valid (`failed`), once: it is inert from
    /// then on.
    pub(crate) fn failed(&self) {
        if let Some(data) = self.resource.data::<ControlData>() {
            data.fail(&self.resource);
        }
    }
}

/// What the compositor does with the gamma controls clients ask for.
pub(crate) trait GammaControlHandler {
    /// A client asked to control the gamma of `output` (its `wl_output`) with `control`: the
    /// steps of the ramps it may set (1 to [`MAX_STEPS`]), which it is told; or `None` if it
    /// may not, and it is told `failed`.
    fn grant_gamma_control(&mut self, control: &GammaControl, output: &WlOutput) -> Option<u32>;

    /// The client of the live control `id` set `ramp`, of the steps granted.
    fn gamma_ramp_set(&mut self, id: GammaControlId, ramp: GammaRamp);

    /// Control `id` no longer controls its output (destroyed, gone with its client, or told
    /// `failed` for a ramp that cannot be read): the output's own gamma is to come back. Told
    /// also of a control that was not granted, or failed before.
    fn gamma_control_gone(&mut self, id: GammaControlId);
}

/// Creates the `zwlr_gamma_control_manager_v1` global on `display`, for the clients that
/// `can_view` lets see it.
pub(crate) fn create_global<D>(
    display: &DisplayHandle,
    can_view: impl Fn(&Client) -> bool + Send + Sync + 'static,
) -> GlobalId
where
    D: GlobalDispatch<ZwlrGammaControlManagerV1, ManagerGlobal> + 'static,
{
    display.create_global::<D, ZwlrGammaControlManagerV1, _>(
        VERSION,
        ManagerGlobal {
            can_view: Box::new(can_view),
            next: Arc::default(),
        },
    )
}

/// The global's data: who may see it, and where the ids of the controls come from.
pub(crate) struct ManagerGlobal {
    can_view: Box<dyn Fn(&Client) -> bool + Send + Sync>,
    next: Arc<AtomicU64>,
}

/// A bound manager's data.
#[derive(Debug)]
pub(crate) struct Manager {
    next: Arc<AtomicU64>,
}

/// A gamma control's data.
#[derive(Debug)]
pub(crate) struct ControlData {
    id: GammaControlId,
    /// The steps of the ramps it sets; 0 while it is inert.
    steps: AtomicU32,
}

impl ControlData {
    /// Makes the control inert, telling the client `failed` unless it was told.
    fn fail(&self, resource: &ZwlrGammaControlV1) {
        if self.steps.swap(0, Ordering::Relaxed) != 0 && resource.is_alive() {
            resource.failed();
        }
    }
}

impl<D> GlobalDispatch2<ZwlrGammaControlManagerV1, D> for ManagerGlobal
where
    D: Dispatch<ZwlrGammaControlManagerV1, Manager> + 'static,
{
    fn bind(
        &self,
        _state: &mut D,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrGammaControlManagerV1>,
        data_init: &mut DataInit<'_, D>,
    ) {
        data_init.init(
            resource,
            Manager {
                next: self.next.clone(),
            },
        );
    }

    fn can_view(&self, client: &Client) -> bool {
        (self.can_view)(client)
    }
}

impl<D> Dispatch2<ZwlrGammaControlManagerV1, D> for Manager
where
    D: Dispatch<ZwlrGammaControlV1, ControlData> + GammaControlHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        _resource: &ZwlrGammaControlManagerV1,
        request: zwlr_gamma_control_manager_v1::Request,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            zwlr_gamma_control_manager_v1::Request::GetGammaControl { id, output } => {
                let key = GammaControlId(self.next.fetch_add(1, Ordering::Relaxed));
                let resource = data_init.init(
                    id,
                    ControlData {
                        id: key,
                        steps: AtomicU32::new(0),
                    },
                );
                let control = GammaControl { id: key, resource };
                let granted = state.grant_gamma_control(&control, &output);
                match (granted, control.resource.data::<ControlData>()) {
                    (Some(steps), Some(data)) => {
                        data.steps.store(steps, Ordering::Relaxed);
                        control.resource.gamma_size(steps);
                    }
                    _ => control.resource.failed(),
                }
            }
            zwlr_gamma_control_manager_v1::Request::Destroy => {}
            _ => unreachable!("zwlr_gamma_control_manager_v1 has no other request"),
        }
    }
}

impl<D> Dispatch2<ZwlrGammaControlV1, D> for ControlData
where
    D: GammaControlHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        resource: &ZwlrGammaControlV1,
        request: zwlr_gamma_control_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            zwlr_gamma_control_v1::Request::SetGamma { fd } => {
                let steps = self.steps.load(Ordering::Relaxed);
                if steps == 0 {
                    return;
                }
                match table::read(fd, steps) {
                    Ok(ramp) => state.gamma_ramp_set(self.id, ramp),
                    Err(e @ TableError::WrongSize { .. }) => {
                        resource
                            .post_error(zwlr_gamma_control_v1::Error::InvalidGamma, e.to_string());
                    }
                    Err(e) => {
                        tracing::warn!(%e, "a client's gamma table cannot be read");
                        self.fail(resource);
                        state.gamma_control_gone(self.id);
                    }
                }
            }
            zwlr_gamma_control_v1::Request::Destroy => {}
            _ => unreachable!("zwlr_gamma_control_v1 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, _resource: &ZwlrGammaControlV1) {
        state.gamma_control_gone(self.id);
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
