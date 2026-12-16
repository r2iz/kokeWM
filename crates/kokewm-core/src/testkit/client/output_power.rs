// SPDX-License-Identifier: GPL-3.0-or-later
//! wlr-output-power-management as a [`TestClient`] uses it, as swayidle and wlopm do: a
//! power control of an output named by its `wl_output.name`, the modes it is told, and
//! `set_mode` with any value (the protocol's two, or one it does not have).

use std::os::fd::RawFd;

use wayland_client::backend::ObjectId;
use wayland_client::backend::protocol::{Argument, Message};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols_wlr::output_power_management::v1::client::zwlr_output_power_manager_v1::ZwlrOutputPowerManagerV1;
use wayland_protocols_wlr::output_power_management::v1::client::zwlr_output_power_v1::{
    self, ZwlrOutputPowerV1,
};

use super::{ClientError, Events, TestClient};

/// The value of `zwlr_output_power_v1.mode.off`.
pub const POWER_OFF: u32 = 0;
/// The value of `zwlr_output_power_v1.mode.on`.
pub const POWER_ON: u32 = 1;
/// The opcode of `zwlr_output_power_v1.set_mode`.
const SET_MODE: u16 = 0;

/// A power control created by a [`TestClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientOutputPower(usize);

/// An event of a power control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputPowerEvent {
    /// `mode`, with the mode's value ([`POWER_ON`], [`POWER_OFF`]).
    Mode(u32),
    /// `failed`.
    Failed,
}

/// The power manager and the controls of a client.
#[derive(Default)]
pub(super) struct OutputPowers {
    pub(super) manager: Option<ZwlrOutputPowerManagerV1>,
    /// Each control (`None` once destroyed) and its events.
    controls: Vec<(Option<ZwlrOutputPowerV1>, Vec<OutputPowerEvent>)>,
}

impl TestClient {
    /// Asks for the power control of the output named `name` (`wl_output.name`; the one
    /// bound last of that name).
    pub fn output_power(&mut self, name: &str) -> Result<ClientOutputPower, ClientError> {
        let manager = self
            .events
            .output_powers
            .manager
            .clone()
            .ok_or(ClientError::MissingGlobal("zwlr_output_power_manager_v1"))?;
        let output = self.events.output_named(name)?;
        let key = self.events.output_powers.controls.len();
        let control = manager.get_output_power(&output, &self.queue.handle(), key);
        self.events
            .output_powers
            .controls
            .push((Some(control), Vec::new()));
        Ok(ClientOutputPower(key))
    }

    /// The names of the bound wl_outputs (`wl_output.name`), in the order they were bound.
    pub fn output_names(&self) -> Vec<String> {
        self.events
            .outputs
            .iter()
            .filter_map(|bound| bound.name.clone())
            .collect()
    }

    /// Sends `set_mode` of `control` with `mode` as it is: [`POWER_OFF`], [`POWER_ON`], or
    /// a value the protocol does not have.
    pub fn set_output_power_mode(&mut self, control: ClientOutputPower, mode: u32) {
        let Some((Some(proxy), _)) = self.events.output_powers.controls.get(control.0) else {
            return;
        };
        let message: Message<ObjectId, RawFd> = Message {
            sender_id: proxy.id(),
            opcode: SET_MODE,
            args: vec![Argument::Uint(mode)].into(),
        };
        if let Some(backend) = proxy.backend().upgrade() {
            // An error here is a dead connection, which the next round trip reports.
            let _ = backend.send_request(message, None, None);
        }
    }

    /// The events `control` received, in order.
    pub fn output_power_events(&self, control: ClientOutputPower) -> Vec<OutputPowerEvent> {
        self.events
            .output_powers
            .controls
            .get(control.0)
            .map_or_else(Vec::new, |(_, events)| events.clone())
    }

    /// Destroys `control`.
    pub fn destroy_output_power(&mut self, control: ClientOutputPower) {
        if let Some((proxy, _)) = self.events.output_powers.controls.get_mut(control.0)
            && let Some(proxy) = proxy.take()
        {
            proxy.destroy();
        }
    }

    /// Destroys the power manager (the controls it made stay).
    pub fn destroy_output_power_manager(&mut self) {
        if let Some(manager) = self.events.output_powers.manager.take() {
            manager.destroy();
        }
    }
}

impl Dispatch<ZwlrOutputPowerV1, usize> for Events {
    fn event(
        events: &mut Self,
        _control: &ZwlrOutputPowerV1,
        event: zwlr_output_power_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            zwlr_output_power_v1::Event::Mode { mode } => OutputPowerEvent::Mode(match mode {
                WEnum::Value(mode) => mode.into(),
                WEnum::Unknown(value) => value,
            }),
            zwlr_output_power_v1::Event::Failed => OutputPowerEvent::Failed,
            _ => return,
        };
        if let Some((_, received)) = events.output_powers.controls.get_mut(*key) {
            received.push(event);
        }
    }
}

delegate_noop!(Events: ignore ZwlrOutputPowerManagerV1);
