// SPDX-License-Identifier: GPL-3.0-or-later
//! The primary selection (zwp_primary_selection_device_manager_v1) as a [`TestClient`]
//! sees it: what it selects, and the selection it is offered while it has the keyboard.

use std::fs::File;
use std::io::Write as _;
use std::os::fd::{AsFd, OwnedFd};

use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop, event_created_child};
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1;
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_device_v1::{
    self, ZwpPrimarySelectionDeviceV1,
};
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_offer_v1::{
    self, ZwpPrimarySelectionOfferV1,
};
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_source_v1::{
    self, ZwpPrimarySelectionSourceV1,
};

use super::{ClientError, Events, TestClient};

/// The primary selection objects of a client and what they received.
#[derive(Default)]
pub(super) struct PrimarySelection {
    pub(super) manager: Option<ZwpPrimarySelectionDeviceManagerV1>,
    device: Option<ZwpPrimarySelectionDeviceV1>,
    /// The offers received and their mime types.
    offers: Vec<(ZwpPrimarySelectionOfferV1, Vec<String>)>,
    /// The offer of the primary selection, if one is.
    selection: Option<ZwpPrimarySelectionOfferV1>,
    /// The client's own sources and the bytes they send.
    sources: Vec<(ZwpPrimarySelectionSourceV1, Vec<u8>)>,
}

impl TestClient {
    /// Gets the seat's primary selection device.
    pub fn create_primary_selection_device(&mut self) -> Result<(), ClientError> {
        let manager = self
            .events
            .primary
            .manager
            .clone()
            .ok_or(ClientError::MissingGlobal(
                "zwp_primary_selection_device_manager_v1",
            ))?;
        let seat = self
            .events
            .seat
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_seat"))?;
        let device = manager.get_device(&seat, &self.queue.handle(), ());
        self.events.primary.device = Some(device);
        Ok(())
    }

    /// Selects `data` in `mime_type`, as the client whose surface has the keyboard does when
    /// text is selected with the pointer.
    pub fn set_primary_selection(
        &mut self,
        mime_type: &str,
        data: &[u8],
    ) -> Result<(), ClientError> {
        let primary = &self.events.primary;
        let (Some(manager), Some(device)) = (primary.manager.clone(), primary.device.clone())
        else {
            return Err(ClientError::MissingGlobal("a primary selection device"));
        };
        let source = manager.create_source(&self.queue.handle(), ());
        source.offer(mime_type.into());
        let serial = self.events.seat_devices.enter_serial().unwrap_or(0);
        device.set_selection(Some(&source), serial);
        self.events.primary.sources.push((source, data.to_vec()));
        Ok(())
    }

    /// The mime types of the primary selection, if the client was offered one.
    pub fn primary_selection_mime_types(&self) -> Option<&[String]> {
        let primary = &self.events.primary;
        let selection = primary.selection.as_ref()?;
        primary
            .offers
            .iter()
            .find(|(offer, _)| offer == selection)
            .map(|(_, types)| types.as_slice())
    }

    /// Asks for the primary selection in `mime_type`: its owner writes it into the returned
    /// pipe (non-blocking) and closes it once the fixture pumps both clients.
    pub fn receive_primary_selection(&mut self, mime_type: &str) -> Result<OwnedFd, ClientError> {
        let offer = self
            .events
            .primary
            .selection
            .clone()
            .ok_or(ClientError::MissingGlobal("a primary selection"))?;
        let (read, write) = rustix::pipe::pipe_with(
            rustix::pipe::PipeFlags::CLOEXEC | rustix::pipe::PipeFlags::NONBLOCK,
        )
        .map_err(|e| ClientError::Buffer(e.into()))?;
        offer.receive(mime_type.into(), write.as_fd());
        Ok(read)
    }
}

impl Dispatch<ZwpPrimarySelectionDeviceV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &ZwpPrimarySelectionDeviceV1,
        event: zwp_primary_selection_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let primary = &mut events.primary;
        match event {
            zwp_primary_selection_device_v1::Event::DataOffer { offer } => {
                primary.offers.push((offer, Vec::new()));
            }
            zwp_primary_selection_device_v1::Event::Selection { id } => {
                if let Some(old) = primary.selection.take() {
                    primary.offers.retain(|(offer, _)| *offer != old);
                    old.destroy();
                }
                primary.selection = id;
            }
            _ => {}
        }
    }

    event_created_child!(Events, ZwpPrimarySelectionDeviceV1, [
        zwp_primary_selection_device_v1::EVT_DATA_OFFER_OPCODE => (ZwpPrimarySelectionOfferV1, ()),
    ]);
}

impl Dispatch<ZwpPrimarySelectionOfferV1, ()> for Events {
    fn event(
        events: &mut Self,
        offer: &ZwpPrimarySelectionOfferV1,
        event: zwp_primary_selection_offer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_primary_selection_offer_v1::Event::Offer { mime_type } = event
            && let Some((_, types)) = events.primary.offers.iter_mut().find(|(o, _)| o == offer)
        {
            types.push(mime_type);
        }
    }
}

impl Dispatch<ZwpPrimarySelectionSourceV1, ()> for Events {
    fn event(
        events: &mut Self,
        source: &ZwpPrimarySelectionSourceV1,
        event: zwp_primary_selection_source_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let sources = &mut events.primary.sources;
        match event {
            zwp_primary_selection_source_v1::Event::Send { fd, .. } => {
                if let Some((_, data)) = sources.iter().find(|(s, _)| s == source) {
                    File::from(fd)
                        .write_all(data)
                        .expect("the receiver's pipe takes the selection");
                }
            }
            zwp_primary_selection_source_v1::Event::Cancelled => {
                sources.retain(|(s, _)| s != source);
                source.destroy();
            }
            _ => {}
        }
    }
}

delegate_noop!(Events: ignore ZwpPrimarySelectionDeviceManagerV1);
