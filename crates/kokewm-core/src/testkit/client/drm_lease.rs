// SPDX-License-Identifier: GPL-3.0-or-later
//! drm-lease-v1 as a [`TestClient`] uses it, as SteamVR's compositor and Mesa's Vulkan WSI
//! do: every lease device global bound as it is announced, what the devices and their
//! connectors told in one list, and the leases asked for.

use std::os::fd::OwnedFd;

use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, Proxy as _, QueueHandle, event_created_child};
use wayland_protocols::wp::drm_lease::v1::client::wp_drm_lease_connector_v1::{
    self, WpDrmLeaseConnectorV1,
};
use wayland_protocols::wp::drm_lease::v1::client::wp_drm_lease_device_v1::{
    self, WpDrmLeaseDeviceV1,
};
use wayland_protocols::wp::drm_lease::v1::client::wp_drm_lease_request_v1::{
    self, WpDrmLeaseRequestV1,
};
use wayland_protocols::wp::drm_lease::v1::client::wp_drm_lease_v1::{self, WpDrmLeaseV1};

use super::{ClientError, Events, TestClient};

/// A connector a [`TestClient`] was offered, in the order the offers came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClientLeaseConnector(pub(crate) usize);

/// A lease a [`TestClient`] asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClientLease(usize);

/// What the lease devices and their connectors told, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LeaseTold {
    /// `drm_fd`.
    Fd,
    /// A connector with its name, description and id (its `done` came).
    Offered(ClientLeaseConnector, String, String, u32),
    /// `withdrawn` of a connector.
    Withdrawn(ClientLeaseConnector),
    /// `done` of a device.
    Done,
    /// `released` of a device.
    Released,
}

/// What a lease was told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LeaseAnswer {
    /// `lease_fd`.
    Granted,
    /// `finished`.
    Finished,
}

#[derive(Default)]
struct Connector {
    proxy: Option<WpDrmLeaseConnectorV1>,
    name: String,
    description: String,
    id: u32,
}

struct Lease {
    proxy: WpDrmLeaseV1,
    fd: Option<OwnedFd>,
    told: Vec<LeaseAnswer>,
}

/// The lease devices, connectors and leases of a client.
#[derive(Default)]
pub(super) struct LeaseObjects {
    devices: Vec<WpDrmLeaseDeviceV1>,
    connectors: Vec<Connector>,
    leases: Vec<Lease>,
    told: Vec<LeaseTold>,
}

impl LeaseObjects {
    pub(super) fn bind(&mut self, registry: &WlRegistry, name: u32, qh: &QueueHandle<Events>) {
        self.devices.push(registry.bind(name, 1, qh, ()));
    }
}

impl TestClient {
    /// What the lease devices and connectors told since the last take.
    pub(crate) fn take_lease_told(&mut self) -> Vec<LeaseTold> {
        std::mem::take(&mut self.events.leases.told)
    }

    /// How many connectors it was offered so far, withdrawn ones too.
    pub(crate) fn lease_offers(&self) -> usize {
        self.events.leases.connectors.len()
    }

    /// A lease request made of the device bound last, with `connectors` requested and not
    /// submitted.
    pub(crate) fn lease_request(
        &mut self,
        connectors: &[ClientLeaseConnector],
    ) -> Result<WpDrmLeaseRequestV1, ClientError> {
        let leases = &self.events.leases;
        let device = leases
            .devices
            .last()
            .ok_or(ClientError::MissingGlobal("wp_drm_lease_device_v1"))?;
        let request = device.create_lease_request(&self.queue.handle(), ());
        for connector in connectors {
            if let Some(proxy) = &leases.connectors[connector.0].proxy {
                request.request_connector(proxy);
            }
        }
        Ok(request)
    }

    /// Submits `request`.
    pub(crate) fn submit_lease(&mut self, request: WpDrmLeaseRequestV1) -> ClientLease {
        let key = self.events.leases.leases.len();
        let proxy = request.submit(&self.queue.handle(), key);
        self.events.leases.leases.push(Lease {
            proxy,
            fd: None,
            told: Vec::new(),
        });
        ClientLease(key)
    }

    /// Asks for a lease of `connectors`.
    pub(crate) fn ask_lease(
        &mut self,
        connectors: &[ClientLeaseConnector],
    ) -> Result<ClientLease, ClientError> {
        let request = self.lease_request(connectors)?;
        Ok(self.submit_lease(request))
    }

    /// What `lease` was told so far.
    pub(crate) fn lease_answers(&self, lease: ClientLease) -> &[LeaseAnswer] {
        &self.events.leases.leases[lease.0].told
    }

    /// The fd `lease` was given, once.
    pub(crate) fn take_lease_fd(&mut self, lease: ClientLease) -> Option<OwnedFd> {
        self.events.leases.leases[lease.0].fd.take()
    }

    /// Destroys `lease` (its fd stays open if the client took it).
    pub(crate) fn destroy_lease(&mut self, lease: ClientLease) {
        self.events.leases.leases[lease.0].proxy.destroy();
    }

    /// Destroys the object of `connector`.
    pub(crate) fn destroy_lease_connector(&mut self, connector: ClientLeaseConnector) {
        if let Some(proxy) = self.events.leases.connectors[connector.0].proxy.take() {
            proxy.destroy();
        }
    }

    /// Asks for the release of the lease device bound last.
    pub(crate) fn release_lease_device(&mut self) {
        if let Some(device) = self.events.leases.devices.pop() {
            device.release();
        }
    }
}

impl Dispatch<WpDrmLeaseDeviceV1, ()> for Events {
    fn event(
        events: &mut Self,
        _device: &WpDrmLeaseDeviceV1,
        event: wp_drm_lease_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let told = match event {
            wp_drm_lease_device_v1::Event::DrmFd { .. } => LeaseTold::Fd,
            wp_drm_lease_device_v1::Event::Done => LeaseTold::Done,
            wp_drm_lease_device_v1::Event::Released => LeaseTold::Released,
            wp_drm_lease_device_v1::Event::Connector { id } => {
                events.leases.connectors.push(Connector {
                    proxy: Some(id),
                    ..Connector::default()
                });
                return;
            }
            _ => return,
        };
        events.leases.told.push(told);
    }

    event_created_child!(Events, WpDrmLeaseDeviceV1, [
        wp_drm_lease_device_v1::EVT_CONNECTOR_OPCODE => (WpDrmLeaseConnectorV1, ()),
    ]);
}

impl Dispatch<WpDrmLeaseConnectorV1, ()> for Events {
    fn event(
        events: &mut Self,
        proxy: &WpDrmLeaseConnectorV1,
        event: wp_drm_lease_connector_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let leases = &mut events.leases;
        // A destroyed connector's events are not told.
        let Some(at) = leases
            .connectors
            .iter()
            .position(|c| c.proxy.as_ref().is_some_and(|p| p.id() == proxy.id()))
        else {
            return;
        };
        let connector = &mut leases.connectors[at];
        let key = ClientLeaseConnector(at);
        match event {
            wp_drm_lease_connector_v1::Event::Name { name } => connector.name = name,
            wp_drm_lease_connector_v1::Event::Description { description } => {
                connector.description = description;
            }
            wp_drm_lease_connector_v1::Event::ConnectorId { connector_id } => {
                connector.id = connector_id;
            }
            wp_drm_lease_connector_v1::Event::Done => leases.told.push(LeaseTold::Offered(
                key,
                connector.name.clone(),
                connector.description.clone(),
                connector.id,
            )),
            wp_drm_lease_connector_v1::Event::Withdrawn => {
                leases.told.push(LeaseTold::Withdrawn(key));
            }
            _ => {}
        }
    }
}

impl Dispatch<WpDrmLeaseRequestV1, ()> for Events {
    fn event(
        _: &mut Self,
        _: &WpDrmLeaseRequestV1,
        _: wp_drm_lease_request_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpDrmLeaseV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &WpDrmLeaseV1,
        event: wp_drm_lease_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let lease = &mut events.leases.leases[*key];
        match event {
            wp_drm_lease_v1::Event::LeaseFd { leased_fd } => {
                lease.fd = Some(leased_fd);
                lease.told.push(LeaseAnswer::Granted);
            }
            wp_drm_lease_v1::Event::Finished => lease.told.push(LeaseAnswer::Finished),
            _ => {}
        }
    }
}
