// SPDX-License-Identifier: GPL-3.0-or-later
//! The clipboard as a clipboard manager sees it (ext-data-control-v1, which wl-clipboard
//! and so cliphist use): the selection whoever set it, without the keyboard, and a
//! selection of its own.

use std::fs::File;
use std::io::Write as _;
use std::os::fd::{AsFd, OwnedFd};

use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop, event_created_child};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_device_v1::{
    self, ExtDataControlDeviceV1,
};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_manager_v1::ExtDataControlManagerV1;
use wayland_protocols::ext::data_control::v1::client::ext_data_control_offer_v1::{
    self, ExtDataControlOfferV1,
};
use wayland_protocols::ext::data_control::v1::client::ext_data_control_source_v1::{
    self, ExtDataControlSourceV1,
};

use super::{ClientError, Events, TestClient};

/// What a [`TestClient`]'s data control device was told of the clipboard's selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ControlledSelection {
    /// A selection, offered in these mime types.
    Offered(Vec<String>),
    /// No selection: none was set, or its owner went.
    Empty,
}

/// The data control objects of a client and what they received.
#[derive(Default)]
pub(super) struct DataControl {
    pub(super) manager: Option<ExtDataControlManagerV1>,
    device: Option<ExtDataControlDeviceV1>,
    /// The offers received and their mime types.
    offers: Vec<(ExtDataControlOfferV1, Vec<String>)>,
    /// The offer of the selection (`None`: no selection), once told.
    selection: Option<Option<ExtDataControlOfferV1>>,
    /// Every selection the device was told of, in order.
    told: Vec<ControlledSelection>,
    /// The client's own sources and the bytes they send.
    sources: Vec<(ExtDataControlSourceV1, Vec<u8>)>,
}

impl TestClient {
    /// Gets the seat's data control device, as a clipboard manager does at start-up.
    pub fn create_data_control_device(&mut self) -> Result<(), ClientError> {
        let manager = self
            .events
            .data_control
            .manager
            .clone()
            .ok_or(ClientError::MissingGlobal("ext_data_control_manager_v1"))?;
        let seat = self
            .events
            .seat
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_seat"))?;
        let device = manager.get_data_device(&seat, &self.queue.handle(), ());
        self.events.data_control.device = Some(device);
        Ok(())
    }

    /// Every selection the data control device was told of, in order.
    pub fn controlled_selections(&self) -> &[ControlledSelection] {
        &self.events.data_control.told
    }

    /// Asks for the selection the data control device was told of last, in `mime_type`:
    /// its owner writes it into the returned pipe (non-blocking) and closes it once the
    /// fixture pumps both clients.
    pub fn receive_controlled_selection(
        &mut self,
        mime_type: &str,
    ) -> Result<OwnedFd, ClientError> {
        let offer = self
            .events
            .data_control
            .selection
            .clone()
            .flatten()
            .ok_or(ClientError::MissingGlobal("a selection"))?;
        let (read, write) = rustix::pipe::pipe_with(
            rustix::pipe::PipeFlags::CLOEXEC | rustix::pipe::PipeFlags::NONBLOCK,
        )
        .map_err(|e| ClientError::Buffer(e.into()))?;
        offer.receive(mime_type.into(), write.as_fd());
        Ok(read)
    }

    /// Sets `data` as the clipboard's selection in `mime_type`, as a clipboard manager
    /// does to keep a selection whose owner went (`cliphist decode | wl-copy`).
    pub fn set_controlled_selection(
        &mut self,
        mime_type: &str,
        data: &[u8],
    ) -> Result<(), ClientError> {
        let control = &self.events.data_control;
        let (Some(manager), Some(device)) = (control.manager.clone(), control.device.clone())
        else {
            return Err(ClientError::MissingGlobal("an ext_data_control_device_v1"));
        };
        let source = manager.create_data_source(&self.queue.handle(), ());
        source.offer(mime_type.into());
        device.set_selection(Some(&source));
        self.events
            .data_control
            .sources
            .push((source, data.to_vec()));
        Ok(())
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let control = &mut events.data_control;
        match event {
            ext_data_control_device_v1::Event::DataOffer { id } => {
                control.offers.push((id, Vec::new()));
            }
            ext_data_control_device_v1::Event::Selection { id } => {
                if let Some(Some(old)) = control.selection.take() {
                    control.offers.retain(|(offer, _)| *offer != old);
                    old.destroy();
                }
                let told = match &id {
                    Some(offer) => ControlledSelection::Offered(
                        control
                            .offers
                            .iter()
                            .find(|(o, _)| o == offer)
                            .map(|(_, types)| types.clone())
                            .unwrap_or_default(),
                    ),
                    None => ControlledSelection::Empty,
                };
                control.told.push(told);
                control.selection = Some(id);
            }
            ext_data_control_device_v1::Event::PrimarySelection { id: Some(offer) } => {
                control.offers.retain(|(o, _)| *o != offer);
                offer.destroy();
            }
            _ => {}
        }
    }

    event_created_child!(Events, ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ExtDataControlOfferV1, ()> for Events {
    fn event(
        events: &mut Self,
        offer: &ExtDataControlOfferV1,
        event: ext_data_control_offer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_data_control_offer_v1::Event::Offer { mime_type } = event
            && let Some((_, types)) = events
                .data_control
                .offers
                .iter_mut()
                .find(|(o, _)| o == offer)
        {
            types.push(mime_type);
        }
    }
}

impl Dispatch<ExtDataControlSourceV1, ()> for Events {
    fn event(
        events: &mut Self,
        source: &ExtDataControlSourceV1,
        event: ext_data_control_source_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let sources = &mut events.data_control.sources;
        match event {
            ext_data_control_source_v1::Event::Send { fd, .. } => {
                if let Some((_, data)) = sources.iter().find(|(s, _)| s == source) {
                    File::from(fd)
                        .write_all(data)
                        .expect("the receiver's pipe takes the selection");
                }
            }
            ext_data_control_source_v1::Event::Cancelled => {
                sources.retain(|(s, _)| s != source);
                source.destroy();
            }
            _ => {}
        }
    }
}

delegate_noop!(Events: ignore ExtDataControlManagerV1);
