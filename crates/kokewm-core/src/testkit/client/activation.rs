// SPDX-License-Identifier: GPL-3.0-or-later
//! xdg-activation as a [`TestClient`] uses it: it gets activation tokens (the way a launcher
//! or a client that opens a link does) and asks for its toplevels to be activated with a
//! token, its own or one another client passed it.

use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_token_v1::{
    self, XdgActivationTokenV1,
};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;

use super::{ClientError, ClientSurface, ClientToplevel, Events, TestClient};

/// An activation token a [`TestClient`] asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientToken(usize);

/// What a token is asked for with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TokenSpec {
    /// This surface asks for it (a toplevel's, or a layer surface's as a notification
    /// daemon's).
    pub surface: Option<ClientSurface>,
    /// The serial of the client's latest key or button press goes with it.
    pub serial: bool,
}

/// The activation objects of a client and the tokens it was given.
#[derive(Default)]
pub(super) struct Activation {
    pub(super) manager: Option<XdgActivationV1>,
    /// The tokens asked for, in order, with the string the compositor answered once it did.
    tokens: Vec<(XdgActivationTokenV1, Option<String>)>,
}

impl TestClient {
    /// Asks for an activation token as `spec` says; [`Self::activation_token`] has it once
    /// the compositor answered.
    pub fn request_activation_token(
        &mut self,
        spec: TokenSpec,
    ) -> Result<ClientToken, ClientError> {
        let token = self.begin_activation_token(spec)?;
        self.commit_activation_token(token)?;
        Ok(token)
    }

    /// Begins an activation token as `spec` says, without its commit
    /// ([`Self::commit_activation_token`] asks for it).
    pub fn begin_activation_token(&mut self, spec: TokenSpec) -> Result<ClientToken, ClientError> {
        let manager = self
            .events
            .activation
            .manager
            .clone()
            .ok_or(ClientError::MissingGlobal("xdg_activation_v1"))?;
        let key = self.events.activation.tokens.len();
        let token = manager.get_activation_token(&self.queue.handle(), key);
        if spec.serial {
            let serial = self
                .events
                .seat_devices
                .input_serial()
                .ok_or(ClientError::NoInputSerial)?;
            let seat = self
                .events
                .seat
                .clone()
                .ok_or(ClientError::MissingGlobal("wl_seat"))?;
            token.set_serial(serial, &seat);
        }
        if let Some(surface) = spec.surface {
            let surface = self.events.wl_surface(surface)?.clone();
            token.set_surface(&surface);
        }
        self.events.activation.tokens.push((token, None));
        Ok(ClientToken(key))
    }

    /// Commits `token`, begun with [`Self::begin_activation_token`]: the compositor answers
    /// it.
    pub fn commit_activation_token(&mut self, token: ClientToken) -> Result<(), ClientError> {
        let (token, _) = self
            .events
            .activation
            .tokens
            .get(token.0)
            .ok_or(ClientError::UnknownToken)?;
        token.commit();
        Ok(())
    }

    /// Asks for an activation token naming `serial` on the client's seat, a serial it may
    /// never have got (as a client that forges one does); [`Self::activation_token`] has it
    /// once the compositor answered.
    pub fn request_activation_token_naming(
        &mut self,
        serial: u32,
    ) -> Result<ClientToken, ClientError> {
        let manager = self
            .events
            .activation
            .manager
            .clone()
            .ok_or(ClientError::MissingGlobal("xdg_activation_v1"))?;
        let seat = self
            .events
            .seat
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_seat"))?;
        let key = self.events.activation.tokens.len();
        let token = manager.get_activation_token(&self.queue.handle(), key);
        token.set_serial(serial, &seat);
        token.commit();
        self.events.activation.tokens.push((token, None));
        Ok(ClientToken(key))
    }

    /// The string of `token`, once the compositor answered.
    pub fn activation_token(&self, token: ClientToken) -> Option<&str> {
        self.events.activation.tokens.get(token.0)?.1.as_deref()
    }

    /// Asks for `toplevel` to be activated with `token` (a string any client got).
    pub fn activate(&mut self, toplevel: ClientToplevel, token: &str) -> Result<(), ClientError> {
        let manager = self
            .events
            .activation
            .manager
            .clone()
            .ok_or(ClientError::MissingGlobal("xdg_activation_v1"))?;
        let surface = &self
            .events
            .toplevel(toplevel)
            .ok_or(ClientError::UnknownToplevel)?
            .surface;
        manager.activate(token.into(), surface);
        Ok(())
    }
}

impl Dispatch<XdgActivationTokenV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event
            && let Some((_, done)) = events.activation.tokens.get_mut(*key)
        {
            *done = Some(token);
        }
    }
}

delegate_noop!(Events: ignore XdgActivationV1);
