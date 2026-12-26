// SPDX-License-Identifier: GPL-3.0-or-later
//! wlr-gamma-control as a [`TestClient`] uses it, as gammastep and wlsunset do: a gamma
//! control of an output named by its `wl_output.name`, what it is told, and `set_gamma` with
//! a table in a memfd or with any file.

use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::FileExt as _;

use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1;
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_v1::{
    self, ZwlrGammaControlV1,
};

use super::{ClientError, Events, TestClient};

/// A gamma control created by a [`TestClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientGammaControl(usize);

/// An event of a gamma control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GammaEvent {
    /// `gamma_size`, with the steps of each channel.
    Size(u32),
    /// `failed`.
    Failed,
}

/// The gamma control manager and the controls of a client.
#[derive(Default)]
pub(super) struct GammaControls {
    pub(super) manager: Option<ZwlrGammaControlManagerV1>,
    /// Each control (`None` once destroyed) and its events.
    controls: Vec<(Option<ZwlrGammaControlV1>, Vec<GammaEvent>)>,
}

impl TestClient {
    /// Asks for the gamma control of the output named `name` (`wl_output.name`; the one
    /// bound last of that name).
    pub fn gamma_control(&mut self, name: &str) -> Result<ClientGammaControl, ClientError> {
        let manager = self
            .events
            .gamma_controls
            .manager
            .clone()
            .ok_or(ClientError::MissingGlobal("zwlr_gamma_control_manager_v1"))?;
        let output = self.events.output_named(name)?;
        let key = self.events.gamma_controls.controls.len();
        let control = manager.get_gamma_control(&output, &self.queue.handle(), key);
        self.events
            .gamma_controls
            .controls
            .push((Some(control), Vec::new()));
        Ok(ClientGammaControl(key))
    }

    /// Sets the gamma of `control` to `table` (red's steps, then green's, then blue's) in a
    /// file of its size.
    ///
    /// # Panics
    /// If the file cannot be made.
    pub fn set_gamma(&mut self, control: ClientGammaControl, table: &[u16]) {
        let bytes: Vec<u8> = table.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let file = memfd_create("kokewm-testkit-gamma", MemfdFlags::CLOEXEC)
            .map(File::from)
            .expect("a memfd");
        file.write_all_at(&bytes, 0).expect("the table is written");
        self.set_gamma_file(control, file.as_fd());
    }

    /// Sends `set_gamma` of `control` with `file` as it is.
    pub fn set_gamma_file(&mut self, control: ClientGammaControl, file: BorrowedFd<'_>) {
        if let Some((Some(proxy), _)) = self.events.gamma_controls.controls.get(control.0) {
            proxy.set_gamma(file);
        }
    }

    /// The events `control` received, in order.
    pub fn gamma_events(&self, control: ClientGammaControl) -> Vec<GammaEvent> {
        self.events
            .gamma_controls
            .controls
            .get(control.0)
            .map_or_else(Vec::new, |(_, events)| events.clone())
    }

    /// Destroys `control`.
    pub fn destroy_gamma_control(&mut self, control: ClientGammaControl) {
        if let Some((proxy, _)) = self.events.gamma_controls.controls.get_mut(control.0)
            && let Some(proxy) = proxy.take()
        {
            proxy.destroy();
        }
    }

    /// Destroys the gamma control manager (the controls it made stay).
    pub fn destroy_gamma_control_manager(&mut self) {
        if let Some(manager) = self.events.gamma_controls.manager.take() {
            manager.destroy();
        }
    }
}

impl Dispatch<ZwlrGammaControlV1, usize> for Events {
    fn event(
        events: &mut Self,
        _control: &ZwlrGammaControlV1,
        event: zwlr_gamma_control_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let event = match event {
            zwlr_gamma_control_v1::Event::GammaSize { size } => GammaEvent::Size(size),
            zwlr_gamma_control_v1::Event::Failed => GammaEvent::Failed,
            _ => return,
        };
        if let Some((_, received)) = events.gamma_controls.controls.get_mut(*key) {
            received.push(event);
        }
    }
}

delegate_noop!(Events: ignore ZwlrGammaControlManagerV1);
