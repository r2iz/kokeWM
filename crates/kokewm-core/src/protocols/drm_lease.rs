// SPDX-License-Identifier: GPL-3.0-or-later
//! drm-lease-v1 (staging), version 1, as kokeWM serves it (ADR-044): the connectors a client
//! may drive itself, a wired VR headset's. This module only speaks the protocol and keeps its
//! objects' lifetimes. The compositor tells it the connectors on offer
//! ([`DrmLeases::offer`]), opens the device for the clients that bound it
//! ([`DrmLeases::greet`]), and answers the leases asked for ([`DrmLeases::take_asks`]) with
//! [`DrmLeases::grant`] or [`DrmLeases::finish`]; it learns of the leases their clients gave
//! up from [`DrmLeases::take_ended`].
//!
//! Smithay's implementation answers a request where it is dispatched, from a DRM device it
//! owns, and ends the client that requests a connector withdrawn meanwhile (`wrong_device`).
//!
//! There is one DRM device, so a connector is never of another one and `wrong_device` is not
//! posted: a connector told by one binding of the global may be requested through another. A
//! request with a connector withdrawn since is refused (`finished`), as the protocol asks.
//! There is one version, so no event is gated on it.

use std::collections::BTreeMap;
use std::io;
use std::os::fd::{AsFd as _, OwnedFd};
use std::sync::Mutex;

use smithay::reexports::wayland_protocols::wp::drm_lease::v1::server::wp_drm_lease_connector_v1::{
    self, WpDrmLeaseConnectorV1,
};
use smithay::reexports::wayland_protocols::wp::drm_lease::v1::server::wp_drm_lease_device_v1::{
    self, WpDrmLeaseDeviceV1,
};
use smithay::reexports::wayland_protocols::wp::drm_lease::v1::server::wp_drm_lease_request_v1::{
    self, WpDrmLeaseRequestV1,
};
use smithay::reexports::wayland_protocols::wp::drm_lease::v1::server::wp_drm_lease_v1::{
    self, WpDrmLeaseV1,
};
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::wayland::{Dispatch2, GlobalDispatch2};

/// The version of the global, the only one there is.
pub(crate) const VERSION: u32 = 1;

/// A connector clients may lease.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Offer {
    /// The DRM object id.
    pub(crate) connector: u32,
    pub(crate) name: String,
    /// What a client may show the user.
    pub(crate) description: String,
}

/// Identifies one lease a client asked for, for as long as the compositor runs.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct LeaseId(u64);

/// A lease a client asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LeaseAsk {
    pub(crate) id: LeaseId,
    /// The connectors (DRM object ids), each once, at least one; all were on offer when the
    /// client asked.
    pub(crate) connectors: Vec<u32>,
}

/// One time a connector was on offer: offered again after a lease, it is another.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct OfferSerial(u64);

/// The lease device's global, what is on offer, and the clients' objects.
#[derive(Debug, Default)]
pub(crate) struct DrmLeases {
    global: Option<GlobalId>,
    offers: Vec<(OfferSerial, Offer)>,
    devices: Vec<Device>,
    /// The connectors of the devices their clients released, which live on: they are still to
    /// be withdrawn.
    left: Vec<Told>,
    asks: Vec<LeaseAsk>,
    /// The leases neither finished nor destroyed.
    leases: BTreeMap<LeaseId, WpDrmLeaseV1>,
    ended: Vec<LeaseId>,
    next: u64,
}

/// A client's binding of the global.
#[derive(Debug)]
struct Device {
    resource: WpDrmLeaseDeviceV1,
    /// The connectors it was told and that are not withdrawn; `None` until it got the
    /// device's fd, before which it is told nothing.
    told: Option<Vec<Told>>,
}

/// A client's connector object, and the offer it stands for.
type Told = (OfferSerial, WpDrmLeaseConnectorV1);

/// The compositor's state, which holds the leases' objects.
pub(crate) trait DrmLeaseHandler {
    fn drm_leases(&mut self) -> &mut DrmLeases;
}

impl DrmLeases {
    /// Lists the global on `display` to the clients that `can_view` lets see it, if it is not
    /// listed yet.
    pub(crate) fn list<D>(
        &mut self,
        display: &DisplayHandle,
        can_view: impl Fn(&Client) -> bool + Send + Sync + 'static,
    ) where
        D: GlobalDispatch<WpDrmLeaseDeviceV1, DeviceGlobal> + 'static,
    {
        self.global.get_or_insert_with(|| {
            display.create_global::<D, WpDrmLeaseDeviceV1, _>(
                VERSION,
                DeviceGlobal {
                    can_view: Box::new(can_view),
                },
            )
        });
    }

    /// Lists the global no longer. It is to be destroyed (`DisplayHandle::remove_global`)
    /// once the clients can no longer be binding it. The clients that bound it are told what
    /// is on offer all the same.
    pub(crate) fn unlist<D: 'static>(&mut self, display: &DisplayHandle) -> Option<GlobalId> {
        let global = self.global.take()?;
        display.disable_global::<D>(global.clone());
        Some(global)
    }

    pub(crate) fn is_listed(&self) -> bool {
        self.global.is_some()
    }

    /// Whether a client waits for an answer, or gave a lease up.
    pub(crate) fn has_work(&self) -> bool {
        self.has_ungreeted() || !self.asks.is_empty() || !self.ended.is_empty()
    }

    /// Whether a client that bound the global waits for the device's fd.
    pub(crate) fn has_ungreeted(&self) -> bool {
        self.devices.iter().any(|device| device.told.is_none())
    }

    /// Sends each client that bound the global since the last time an fd of the device from
    /// `open` and the connectors on offer. On an error the clients left are to be greeted
    /// later.
    pub(crate) fn greet<D>(
        &mut self,
        display: &DisplayHandle,
        mut open: impl FnMut() -> io::Result<OwnedFd>,
    ) -> io::Result<()>
    where
        D: Dispatch<WpDrmLeaseConnectorV1, ConnectorData> + 'static,
    {
        for device in self.devices.iter_mut().filter(|d| d.told.is_none()) {
            let fd = open()?;
            device.resource.drm_fd(fd.as_fd());
            device.told = Some(Vec::new());
            device.tell_offers::<D>(display, &self.offers);
            device.resource.done();
        }
        Ok(())
    }

    /// `offers` are the connectors on offer from now on: the clients are told those that are
    /// no longer (or that show another monitor) withdrawn, and the new ones.
    pub(crate) fn offer<D>(&mut self, display: &DisplayHandle, offers: Vec<Offer>)
    where
        D: Dispatch<WpDrmLeaseConnectorV1, ConnectorData> + 'static,
    {
        if self.offers.iter().map(|(_, offer)| offer).eq(&offers) {
            return;
        }
        let mut was = std::mem::take(&mut self.offers);
        for offer in offers {
            let serial = match was.iter().position(|(_, o)| *o == offer) {
                Some(at) => was.swap_remove(at).0,
                None => OfferSerial(self.next_number()),
            };
            self.offers.push((serial, offer));
        }
        withdraw_all_but(&self.offers, &mut self.left);
        for device in &mut self.devices {
            let withdrew = device
                .told
                .as_mut()
                .is_some_and(|told| withdraw_all_but(&self.offers, told));
            if device.tell_offers::<D>(display, &self.offers) || withdrew {
                device.resource.done();
            }
        }
    }

    /// The leases asked for since the last take, each to be answered with [`Self::grant`] or
    /// [`Self::finish`].
    pub(crate) fn take_asks(&mut self) -> Vec<LeaseAsk> {
        std::mem::take(&mut self.asks)
    }

    /// Gives the client of lease `id` the leased device, `fd`.
    pub(crate) fn grant(&mut self, id: LeaseId, fd: OwnedFd) {
        if let Some(lease) = self.leases.get(&id) {
            lease.lease_fd(fd.as_fd());
        }
    }

    /// Tells the client of lease `id` that it is refused or was revoked, once.
    pub(crate) fn finish(&mut self, id: LeaseId) {
        if let Some(lease) = self.leases.remove(&id) {
            lease.finished();
        }
    }

    /// The leases their clients destroyed (or left with) since the last take.
    pub(crate) fn take_ended(&mut self) -> Vec<LeaseId> {
        std::mem::take(&mut self.ended)
    }

    fn next_number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// A client asked for a lease of the connectors of the offers `wanted` as `lease`.
    fn asked(&mut self, id: LeaseId, lease: WpDrmLeaseV1, wanted: &[OfferSerial]) {
        self.leases.insert(id, lease);
        let on_offer: Option<Vec<u32>> = wanted
            .iter()
            .map(|serial| {
                let (_, offer) = self.offers.iter().find(|(s, _)| s == serial)?;
                Some(offer.connector)
            })
            .collect();
        match on_offer {
            Some(connectors) => self.asks.push(LeaseAsk { id, connectors }),
            None => {
                tracing::warn!("a DRM lease is refused: a connector of it was withdrawn");
                self.finish(id);
            }
        }
    }

    /// The client of `device` released it: it is told nothing more but that the connectors it
    /// keeps are withdrawn.
    fn released(&mut self, device: &WpDrmLeaseDeviceV1) {
        let released = self.devices.extract_if(.., |d| d.resource == *device);
        self.left
            .extend(released.filter_map(|device| device.told).flatten());
        self.left.retain(|(_, connector)| connector.is_alive());
    }

    fn lease_gone(&mut self, id: LeaseId) {
        if self.leases.remove(&id).is_none() {
            return;
        }
        let asks = self.asks.len();
        self.asks.retain(|ask| ask.id != id);
        if self.asks.len() == asks {
            self.ended.push(id);
        }
    }
}

impl Device {
    /// Tells the client the connectors of `offers` it was not told. Whether there was one.
    fn tell_offers<D>(&mut self, display: &DisplayHandle, offers: &[(OfferSerial, Offer)]) -> bool
    where
        D: Dispatch<WpDrmLeaseConnectorV1, ConnectorData> + 'static,
    {
        let (Some(told), Some(client)) = (&mut self.told, self.resource.client()) else {
            return false;
        };
        let known = told.len();
        for (serial, offer) in offers {
            if told.iter().any(|(told, _)| told == serial) {
                continue;
            }
            let Ok(connector) = client.create_resource::<WpDrmLeaseConnectorV1, _, D>(
                display,
                self.resource.version(),
                ConnectorData(*serial),
            ) else {
                break;
            };
            self.resource.connector(&connector);
            connector.name(offer.name.clone());
            connector.description(offer.description.clone());
            connector.connector_id(offer.connector);
            connector.done();
            told.push((*serial, connector));
        }
        told.len() > known
    }
}

/// Withdraws the connectors of `told` that are not of `offers`. Whether there was one.
fn withdraw_all_but(offers: &[(OfferSerial, Offer)], told: &mut Vec<Told>) -> bool {
    let known = told.len();
    told.retain(|(serial, connector)| {
        let stays = offers.iter().any(|(s, _)| s == serial);
        if !stays && connector.is_alive() {
            connector.withdrawn();
        }
        stays
    });
    told.len() < known
}

/// The global's data: who may see it.
pub(crate) struct DeviceGlobal {
    can_view: Box<dyn Fn(&Client) -> bool + Send + Sync>,
}

/// A binding's data.
#[derive(Debug)]
pub(crate) struct DeviceData;

/// A connector object's data: the offer it stands for.
#[derive(Debug)]
pub(crate) struct ConnectorData(OfferSerial);

/// A lease request's data: the connectors requested so far.
#[derive(Debug, Default)]
pub(crate) struct RequestData(Mutex<Vec<OfferSerial>>);

/// A lease object's data.
#[derive(Debug)]
pub(crate) struct LeaseData(LeaseId);

impl<D> GlobalDispatch2<WpDrmLeaseDeviceV1, D> for DeviceGlobal
where
    D: Dispatch<WpDrmLeaseDeviceV1, DeviceData> + DrmLeaseHandler + 'static,
{
    fn bind(
        &self,
        state: &mut D,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<WpDrmLeaseDeviceV1>,
        data_init: &mut DataInit<'_, D>,
    ) {
        let resource = data_init.init(resource, DeviceData);
        state.drm_leases().devices.push(Device {
            resource,
            told: None,
        });
    }

    fn can_view(&self, client: &Client) -> bool {
        (self.can_view)(client)
    }
}

impl<D> Dispatch2<WpDrmLeaseDeviceV1, D> for DeviceData
where
    D: Dispatch<WpDrmLeaseRequestV1, RequestData> + DrmLeaseHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        resource: &WpDrmLeaseDeviceV1,
        request: wp_drm_lease_device_v1::Request,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            wp_drm_lease_device_v1::Request::CreateLeaseRequest { id } => {
                data_init.init(id, RequestData::default());
            }
            wp_drm_lease_device_v1::Request::Release => {
                state.drm_leases().released(resource);
                // Destroys the object.
                resource.released();
            }
            _ => unreachable!("wp_drm_lease_device_v1 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, resource: &WpDrmLeaseDeviceV1) {
        state
            .drm_leases()
            .devices
            .retain(|device| device.resource != *resource);
    }
}

impl<D> Dispatch2<WpDrmLeaseConnectorV1, D> for ConnectorData
where
    D: 'static,
{
    fn request(
        &self,
        _state: &mut D,
        _client: &Client,
        _resource: &WpDrmLeaseConnectorV1,
        request: wp_drm_lease_connector_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            wp_drm_lease_connector_v1::Request::Destroy => {}
            _ => unreachable!("wp_drm_lease_connector_v1 has no other request"),
        }
    }
}

impl<D> Dispatch2<WpDrmLeaseRequestV1, D> for RequestData
where
    D: Dispatch<WpDrmLeaseV1, LeaseData> + DrmLeaseHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        resource: &WpDrmLeaseRequestV1,
        request: wp_drm_lease_request_v1::Request,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        let mut wanted = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match request {
            wp_drm_lease_request_v1::Request::RequestConnector { connector } => {
                let Some(&ConnectorData(serial)) = connector.data::<ConnectorData>() else {
                    return;
                };
                if wanted.contains(&serial) {
                    resource.post_error(
                        wp_drm_lease_request_v1::Error::DuplicateConnector,
                        "the connector was requested already",
                    );
                    return;
                }
                wanted.push(serial);
            }
            wp_drm_lease_request_v1::Request::Submit { id } => {
                let leases = state.drm_leases();
                let key = LeaseId(leases.next_number());
                let lease = data_init.init(id, LeaseData(key));
                if wanted.is_empty() {
                    resource.post_error(
                        wp_drm_lease_request_v1::Error::EmptyLease,
                        "no connector was requested",
                    );
                    return;
                }
                leases.asked(key, lease, &wanted);
            }
            _ => unreachable!("wp_drm_lease_request_v1 has no other request"),
        }
    }
}

impl<D> Dispatch2<WpDrmLeaseV1, D> for LeaseData
where
    D: DrmLeaseHandler + 'static,
{
    fn request(
        &self,
        _state: &mut D,
        _client: &Client,
        _resource: &WpDrmLeaseV1,
        request: wp_drm_lease_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            // `destroyed` gives the lease up.
            wp_drm_lease_v1::Request::Destroy => {}
            _ => unreachable!("wp_drm_lease_v1 has no other request"),
        }
    }

    fn destroyed(&self, state: &mut D, _client: ClientId, _resource: &WpDrmLeaseV1) {
        state.drm_leases().lease_gone(self.0);
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
