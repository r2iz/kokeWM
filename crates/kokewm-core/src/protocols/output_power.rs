// SPDX-License-Identifier: GPL-3.0-or-later
//! wlr-output-power-management-unstable-v1, version 1, as kokeWM serves it (m6-plan 3.24,
//! 4.4a; ADR-030 decision 24): Smithay has no implementation. This module only speaks the
//! protocol and keeps its objects' lifetimes: it hands each power control a client asks for,
//! and each power mode a client sets, to the handler, which decides what the outputs' power
//! becomes and when to tell ([`OutputPower::mode`], [`OutputPower::failed`]).
//!
//! A control is live until it is told `failed` (its output went, its head was disabled, or
//! the backend cannot power outputs at all); from then on it is inert: every request but
//! `destroy` is ignored, a nonexistent mode included. The manager's `destroy` leaves the
//! controls it made alive (the XML). There is one version, so no event is gated on it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use smithay::reexports::wayland_protocols_wlr::output_power_management::v1::server::zwlr_output_power_manager_v1::{
    self, ZwlrOutputPowerManagerV1,
};
use smithay::reexports::wayland_protocols_wlr::output_power_management::v1::server::zwlr_output_power_v1::{
    self, ZwlrOutputPowerV1,
};
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, WEnum,
};
use smithay::wayland::{Dispatch2, GlobalDispatch2};

use crate::output::configure::Power;

/// The version of the global, the only one there is.
pub(crate) const VERSION: u32 = 1;

/// Identifies one power control for as long as it lives (never reused).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct OutputPowerId(u64);

/// A power control a client asked for (`zwlr_output_power_v1`).
#[derive(Clone, Debug)]
pub(crate) struct OutputPower {
    id: OutputPowerId,
    resource: ZwlrOutputPowerV1,
}

impl OutputPower {
    pub(crate) fn id(&self) -> OutputPowerId {
        self.id
    }

    /// Tells the client its output's power mode (`mode`), unless the control is inert.
    pub(crate) fn mode(&self, power: Power) {
        if self.is_inert() || !self.resource.is_alive() {
            return;
        }
        self.resource.mode(match power {
            Power::On => zwlr_output_power_v1::Mode::On,
            Power::Off => zwlr_output_power_v1::Mode::Off,
        });
    }

    /// Tells the client the control is no longer valid (`failed`), once: it is inert from
    /// then on.
    pub(crate) fn failed(&self) {
        let Some(data) = self.resource.data::<PowerData>() else {
            return;
        };
        if data.inert.swap(true, Ordering::Relaxed) || !self.resource.is_alive() {
            return;
        }
        self.resource.failed();
    }

    fn is_inert(&self) -> bool {
        self.resource
            .data::<PowerData>()
            .is_none_or(|data| data.inert.load(Ordering::Relaxed))
    }
}

/// What the compositor does with the power controls clients ask for.
pub(crate) trait OutputPowerHandler {
    /// A client asked for the power control `power` of `output` (its `wl_output`): the
    /// handler tells it the mode, or that it failed.
    fn new_output_power(&mut self, power: OutputPower, output: &WlOutput);

    /// The client of the live control `id` asked its output's power to be `power`.
    fn output_power_set(&mut self, id: OutputPowerId, power: Power);

    /// Control `id` is gone (destroyed, or with its client).
    fn output_power_gone(&mut self, id: OutputPowerId);
}

/// Creates the `zwlr_output_power_manager_v1` global on `display`, for the clients that
/// `can_view` lets see it.
pub(crate) fn create_global<D>(
    display: &DisplayHandle,
    can_view: impl Fn(&Client) -> bool + Send + Sync + 'static,
) -> GlobalId
where
    D: GlobalDispatch<ZwlrOutputPowerManagerV1, ManagerGlobal> + 'static,
{
    display.create_global::<D, ZwlrOutputPowerManagerV1, _>(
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

/// A power control's data.
#[derive(Debug)]
pub(crate) struct PowerData {
    id: OutputPowerId,
    /// Told `failed`: every request but `destroy` is ignored.
    inert: AtomicBool,
}

impl<D> GlobalDispatch2<ZwlrOutputPowerManagerV1, D> for ManagerGlobal
where
    D: Dispatch<ZwlrOutputPowerManagerV1, Manager> + 'static,
{
    fn bind(
        &self,
        _state: &mut D,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrOutputPowerManagerV1>,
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

impl<D> Dispatch2<ZwlrOutputPowerManagerV1, D> for Manager
where
    D: Dispatch<ZwlrOutputPowerV1, PowerData> + OutputPowerHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        _resource: &ZwlrOutputPowerManagerV1,
        request: zwlr_output_power_manager_v1::Request,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            zwlr_output_power_manager_v1::Request::GetOutputPower { id, output } => {
                let key = OutputPowerId(self.next.fetch_add(1, Ordering::Relaxed));
                let resource = data_init.init(
                    id,
                    PowerData {
                        id: key,
                        inert: AtomicBool::new(false),
                    },
                );
                state.new_output_power(OutputPower { id: key, resource }, &output);
            }
            zwlr_output_power_manager_v1::Request::Destroy => {}
            _ => unreachable!("zwlr_output_power_manager_v1 has no other request"),
        }
    }
}

impl<D> Dispatch2<ZwlrOutputPowerV1, D> for PowerData
where
    D: OutputPowerHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        resource: &ZwlrOutputPowerV1,
        request: zwlr_output_power_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            zwlr_output_power_v1::Request::SetMode { mode } => {
                if self.inert.load(Ordering::Relaxed) {
                    return;
                }
                let power = match mode {
                    WEnum::Value(zwlr_output_power_v1::Mode::On) => Power::On,
                    WEnum::Value(zwlr_output_power_v1::Mode::Off) => Power::Off,
                    WEnum::Value(_) | WEnum::Unknown(_) => {
                        resource.post_error(
                            zwlr_output_power_v1::Error::InvalidMode,
                            "no such power mode",
                        );
                        return;
                    }
                };
                state.output_power_set(self.id, power);
            }
            zwlr_output_power_v1::Request::Destroy => {}
            _ => unreachable!("zwlr_output_power_v1 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, _resource: &ZwlrOutputPowerV1) {
        state.output_power_gone(self.id);
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
