// SPDX-License-Identifier: GPL-3.0-or-later
//! color-representation-v1 as a [`TestClient`] uses it (m5b-plan Q5): the manager is bound
//! only when asked ([`TestClient::bind_color_representation`]), and what it offers is kept in
//! order. The setters take numbers too, so that a test without the protocol's enum types
//! (the e2e's) can send them; they go out as they are.

use std::os::fd::RawFd;

use wayland_client::backend::ObjectId;
use wayland_client::backend::protocol::{Argument, Message};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::color_representation::v1::client::{
    wp_color_representation_manager_v1::{self, WpColorRepresentationManagerV1},
    wp_color_representation_surface_v1::WpColorRepresentationSurfaceV1,
};

use super::{ClientError, ClientSurface, Events, TestClient};

/// A `wp_color_representation_manager_v1` a [`TestClient`] bound.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientRepresentationManager(usize);

/// A `wp_color_representation_surface_v1` a [`TestClient`] made.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ClientRepresentation(usize);

/// One event of a manager, with its values' numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepresentationOffer {
    /// `supported_alpha_mode`.
    AlphaMode(u32),
    /// `supported_coefficients_and_ranges`.
    CoefficientsAndRange(u32, u32),
    /// `done`.
    Done,
}

/// The manager's global, the bound managers with what they were told, and the surfaces'
/// objects.
#[derive(Default)]
pub(super) struct RepresentationObjects {
    global: Option<(WlRegistry, u32, u32)>,
    managers: Vec<(WpColorRepresentationManagerV1, Vec<RepresentationOffer>)>,
    surfaces: Vec<WpColorRepresentationSurfaceV1>,
}

impl RepresentationObjects {
    /// The registry announced the manager's global as `name`, at `version`.
    pub(super) fn announced(&mut self, registry: &WlRegistry, name: u32, version: u32) {
        self.global = Some((registry.clone(), name, version));
    }

    fn surface(
        &self,
        object: ClientRepresentation,
    ) -> Result<&WpColorRepresentationSurfaceV1, ClientError> {
        self.surfaces
            .get(object.0)
            .ok_or(ClientError::MissingGlobal(
                "wp_color_representation_surface_v1",
            ))
    }
}

/// The user data of a manager: its index.
struct ManagerKey(usize);

/// The opcodes of the setters of `wp_color_representation_surface_v1` (CR:356-417).
const SET_ALPHA_MODE: u16 = 1;
const SET_COEFFICIENTS_AND_RANGE: u16 = 2;
const SET_CHROMA_LOCATION: u16 = 3;

/// Sends request `opcode` of `proxy` with `args` as they are, whatever the enums allow.
fn send_raw(proxy: &impl Proxy, opcode: u16, args: Vec<Argument<ObjectId, RawFd>>) {
    let message = Message {
        sender_id: proxy.id(),
        opcode,
        args: args.into(),
    };
    if let Some(backend) = proxy.backend().upgrade() {
        // An error here is a dead connection, which the next round trip reports.
        let _ = backend.send_request(message, None, None);
    }
}

impl TestClient {
    /// The version of the manager's global, if the compositor announced it.
    pub fn color_representation_global_version(&self) -> Option<u32> {
        self.events
            .representation
            .global
            .as_ref()
            .map(|&(_, _, v)| v)
    }

    /// Binds `wp_color_representation_manager_v1` at `version`.
    pub fn bind_color_representation(
        &mut self,
        version: u32,
    ) -> Result<ClientRepresentationManager, ClientError> {
        let (registry, name, _) =
            self.events
                .representation
                .global
                .clone()
                .ok_or(ClientError::MissingGlobal(
                    "wp_color_representation_manager_v1",
                ))?;
        let key = self.events.representation.managers.len();
        let manager = registry.bind(name, version, &self.queue.handle(), ManagerKey(key));
        self.events
            .representation
            .managers
            .push((manager, Vec::new()));
        Ok(ClientRepresentationManager(key))
    }

    /// What `manager` was told so far, in order.
    pub fn representation_offers(
        &self,
        manager: ClientRepresentationManager,
    ) -> &[RepresentationOffer] {
        self.events
            .representation
            .managers
            .get(manager.0)
            .map_or(&[], |(_, offers)| offers)
    }

    /// Asks `manager` for `surface`'s object (`get_surface`).
    pub fn get_representation(
        &mut self,
        manager: ClientRepresentationManager,
        surface: impl Into<ClientSurface>,
    ) -> Result<ClientRepresentation, ClientError> {
        let qh = self.queue.handle();
        let surface = self.events.wl_surface(surface.into())?.clone();
        let (manager, _) = self.events.representation.managers.get(manager.0).ok_or(
            ClientError::MissingGlobal("wp_color_representation_manager_v1"),
        )?;
        let object = manager.get_surface(&surface, &qh, ());
        let surfaces = &mut self.events.representation.surfaces;
        surfaces.push(object);
        Ok(ClientRepresentation(surfaces.len() - 1))
    }

    /// `set_alpha_mode` of `mode` (a value of the enum, or any number).
    pub fn set_alpha_mode(
        &mut self,
        object: ClientRepresentation,
        mode: impl Into<u32>,
    ) -> Result<(), ClientError> {
        let object = self.events.representation.surface(object)?;
        send_raw(object, SET_ALPHA_MODE, vec![Argument::Uint(mode.into())]);
        Ok(())
    }

    /// `set_coefficients_and_range` of `coefficients` and `range` (values of the enums, or
    /// any numbers).
    pub fn set_coefficients_and_range(
        &mut self,
        object: ClientRepresentation,
        coefficients: impl Into<u32>,
        range: impl Into<u32>,
    ) -> Result<(), ClientError> {
        let object = self.events.representation.surface(object)?;
        send_raw(
            object,
            SET_COEFFICIENTS_AND_RANGE,
            vec![
                Argument::Uint(coefficients.into()),
                Argument::Uint(range.into()),
            ],
        );
        Ok(())
    }

    /// `set_chroma_location` of `location` (a value of the enum, or any number).
    pub fn set_chroma_location(
        &mut self,
        object: ClientRepresentation,
        location: impl Into<u32>,
    ) -> Result<(), ClientError> {
        let object = self.events.representation.surface(object)?;
        send_raw(
            object,
            SET_CHROMA_LOCATION,
            vec![Argument::Uint(location.into())],
        );
        Ok(())
    }

    /// Destroys `object`.
    pub fn destroy_representation(
        &mut self,
        object: ClientRepresentation,
    ) -> Result<(), ClientError> {
        self.events.representation.surface(object)?.destroy();
        Ok(())
    }
}

/// The number of an enum value as the compositor sent it.
fn number<T: Into<u32>>(value: WEnum<T>) -> u32 {
    match value {
        WEnum::Value(v) => v.into(),
        WEnum::Unknown(v) => v,
    }
}

impl Dispatch<WpColorRepresentationManagerV1, ManagerKey> for Events {
    fn event(
        events: &mut Self,
        _manager: &WpColorRepresentationManagerV1,
        event: wp_color_representation_manager_v1::Event,
        key: &ManagerKey,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wp_color_representation_manager_v1::Event;

        let offer = match event {
            Event::SupportedAlphaMode { alpha_mode } => {
                RepresentationOffer::AlphaMode(number(alpha_mode))
            }
            Event::SupportedCoefficientsAndRanges {
                coefficients,
                range,
            } => RepresentationOffer::CoefficientsAndRange(number(coefficients), number(range)),
            Event::Done => RepresentationOffer::Done,
            _ => return,
        };
        if let Some((_, offers)) = events.representation.managers.get_mut(key.0) {
            offers.push(offer);
        }
    }
}

delegate_noop!(Events: ignore WpColorRepresentationSurfaceV1);
