// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-output as a [`TestClient`] uses it, as a panel or a screenshot tool does: the
//! `zxdg_output_v1` of an output named by its `wl_output.name`, and the events it is told.

use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_manager_v1::ZxdgOutputManagerV1;
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_v1::{self, ZxdgOutputV1};

use super::{ClientError, Events, TestClient};

/// An xdg_output created by a [`TestClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientXdgOutput(usize);

/// An event of an xdg_output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XdgOutputEvent {
    LogicalPosition(i32, i32),
    LogicalSize(i32, i32),
    Name(String),
    Description(String),
    Done,
}

/// The xdg_output manager and the xdg_outputs of a client.
#[derive(Default)]
pub(super) struct XdgOutputs {
    pub(super) manager: Option<ZxdgOutputManagerV1>,
    /// Each xdg_output and its events.
    outputs: Vec<(ZxdgOutputV1, Vec<XdgOutputEvent>)>,
}

impl TestClient {
    /// Asks for the xdg_output of the output named `name` (`wl_output.name`; the one bound
    /// last of that name), whether or not its global is still there.
    pub fn xdg_output(&mut self, name: &str) -> Result<ClientXdgOutput, ClientError> {
        let manager = self
            .events
            .xdg_outputs
            .manager
            .clone()
            .ok_or(ClientError::MissingGlobal("zxdg_output_manager_v1"))?;
        let output = self.events.output_named(name)?;
        let key = self.events.xdg_outputs.outputs.len();
        let xdg_output = manager.get_xdg_output(&output, &self.queue.handle(), key);
        self.events
            .xdg_outputs
            .outputs
            .push((xdg_output, Vec::new()));
        Ok(ClientXdgOutput(key))
    }

    /// The events `output` received, in order.
    pub fn xdg_output_events(&self, output: ClientXdgOutput) -> Vec<XdgOutputEvent> {
        self.events
            .xdg_outputs
            .outputs
            .get(output.0)
            .map_or_else(Vec::new, |(_, events)| events.clone())
    }
}

impl Dispatch<ZxdgOutputV1, usize> for Events {
    fn event(
        events: &mut Self,
        _output: &ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => {
                XdgOutputEvent::LogicalPosition(x, y)
            }
            zxdg_output_v1::Event::LogicalSize { width, height } => {
                XdgOutputEvent::LogicalSize(width, height)
            }
            zxdg_output_v1::Event::Name { name } => XdgOutputEvent::Name(name),
            zxdg_output_v1::Event::Description { description } => {
                XdgOutputEvent::Description(description)
            }
            zxdg_output_v1::Event::Done => XdgOutputEvent::Done,
            _ => return,
        };
        if let Some((_, received)) = events.xdg_outputs.outputs.get_mut(*key) {
            received.push(event);
        }
    }
}

delegate_noop!(Events: ignore ZxdgOutputManagerV1);
