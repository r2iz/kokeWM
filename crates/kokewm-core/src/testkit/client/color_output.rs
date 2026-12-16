// SPDX-License-Identifier: GPL-3.0-or-later
//! color-management-v1's outputs as a [`TestClient`] follows them (m5b-plan Q4): one log, in
//! order, of the color objects' `image_description_changed` and the bound outputs'
//! `wl_output.done`. The color objects themselves, their image descriptions and the
//! information are [`super::color`]'s.

use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::color_management::v1::client::wp_color_management_output_v1::{
    self, WpColorManagementOutputV1,
};

use super::color::ClientColorOutput;
use super::{ClientError, Events, TestClient};

/// What the outputs' color objects and the bound outputs said, in order.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OutputColorEvent {
    /// The color object's `image_description_changed`.
    Changed(ClientColorOutput),
    /// `wl_output.done` of the bound output of this index (in the order bound).
    Done(usize),
}

/// The log of the outputs' color changes.
#[derive(Default)]
pub(super) struct ColorOutputs {
    log: Vec<OutputColorEvent>,
}

impl ColorOutputs {
    /// The bound output of index `output` sent `wl_output.done`.
    pub(super) fn output_done(&mut self, output: usize) {
        self.log.push(OutputColorEvent::Done(output));
    }
}

/// The user data of a color output: its index.
pub(super) struct ColorOutputKey(pub(super) usize);

impl TestClient {
    /// The index (in the order bound) of the latest bound `wl_output` named `name`
    /// (`wl_output.name`): an output made anew (a modeset) is bound again, under its name.
    pub fn output_index(&self, name: &str) -> Result<usize, ClientError> {
        self.events
            .outputs
            .iter()
            .rposition(|b| b.name.as_deref() == Some(name))
            .ok_or(ClientError::UnknownOutput)
    }

    /// The color objects' `image_description_changed` and the bound outputs'
    /// `wl_output.done` since the last [`take_output_color_log`](Self::take_output_color_log),
    /// in order, kept.
    pub fn output_color_log(&self) -> &[OutputColorEvent] {
        &self.events.color_outputs.log
    }

    /// The color objects' `image_description_changed` and the bound outputs'
    /// `wl_output.done` since the last call, in order.
    pub fn take_output_color_log(&mut self) -> Vec<OutputColorEvent> {
        std::mem::take(&mut self.events.color_outputs.log)
    }
}

impl Dispatch<WpColorManagementOutputV1, ColorOutputKey> for Events {
    fn event(
        events: &mut Self,
        _object: &WpColorManagementOutputV1,
        event: wp_color_management_output_v1::Event,
        key: &ColorOutputKey,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_color_management_output_v1::Event::ImageDescriptionChanged = event {
            events
                .color_outputs
                .log
                .push(OutputColorEvent::Changed(ClientColorOutput(key.0)));
        }
    }
}
