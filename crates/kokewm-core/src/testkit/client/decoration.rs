// SPDX-License-Identifier: GPL-3.0-or-later
//! Decorations as a [`TestClient`] negotiates them: xdg-decoration's toplevel decorations
//! and KDE's server decorations, the modes it asks for and the modes the compositor sends.

use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::ZxdgDecorationManagerV1;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::{
    self, ZxdgToplevelDecorationV1,
};
use wayland_protocols_misc::server_decoration::client::org_kde_kwin_server_decoration::{
    self, OrgKdeKwinServerDecoration,
};
use wayland_protocols_misc::server_decoration::client::org_kde_kwin_server_decoration_manager::{
    self, OrgKdeKwinServerDecorationManager,
};

use super::{ClientError, ClientToplevel, Events, TestClient};

/// A mode of xdg-decoration: who draws a toplevel's decorations.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DecorationMode {
    /// The client.
    Client,
    /// The compositor.
    Server,
}

/// A mode of KDE's server decorations.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum KdeDecorationMode {
    /// No decoration at all.
    None,
    /// The client draws it.
    Client,
    /// The compositor draws it.
    Server,
}

/// The decoration objects of a client and what they received.
#[derive(Default)]
pub(super) struct Decorations {
    pub(super) xdg_manager: Option<ZxdgDecorationManagerV1>,
    pub(super) kde_manager: Option<OrgKdeKwinServerDecorationManager>,
    /// The latest `default_mode` of the KDE manager.
    kde_default: Option<KdeDecorationMode>,
    /// The xdg toplevel decorations by toplevel, with the modes configured on each.
    xdg: Vec<(
        ClientToplevel,
        ZxdgToplevelDecorationV1,
        Vec<DecorationMode>,
    )>,
    /// The KDE decorations by toplevel, with the modes sent on each.
    kde: Vec<(
        ClientToplevel,
        OrgKdeKwinServerDecoration,
        Vec<KdeDecorationMode>,
    )>,
}

impl Decorations {
    /// Destroys the xdg decoration of `toplevel` (which goes before its toplevel), and
    /// forgets it. Returns whether it had one.
    pub(super) fn destroy_xdg(&mut self, toplevel: ClientToplevel) -> bool {
        let before = self.xdg.len();
        self.xdg.retain(|(t, decoration, _)| {
            let keep = *t != toplevel;
            if !keep {
                decoration.destroy();
            }
            keep
        });
        self.xdg.len() < before
    }

    /// Releases the KDE decoration of `toplevel` (whose surface goes, say), and forgets it.
    /// Returns whether it had one.
    pub(super) fn release_kde(&mut self, toplevel: ClientToplevel) -> bool {
        let before = self.kde.len();
        self.kde.retain(|(t, decoration, _)| {
            let keep = *t != toplevel;
            if !keep {
                decoration.release();
            }
            keep
        });
        self.kde.len() < before
    }
}

impl TestClient {
    /// Gets the xdg-decoration toplevel decoration of `toplevel` and asks for `wish` (none:
    /// states no preference). The protocol wants it before the toplevel's first buffer.
    pub fn decorate(
        &mut self,
        toplevel: ClientToplevel,
        wish: Option<DecorationMode>,
    ) -> Result<(), ClientError> {
        let manager = self
            .events
            .decorations
            .xdg_manager
            .clone()
            .ok_or(ClientError::MissingGlobal("zxdg_decoration_manager_v1"))?;
        let xdg_toplevel = self.xdg_toplevel(toplevel)?.clone();
        let decoration =
            manager.get_toplevel_decoration(&xdg_toplevel, &self.queue.handle(), toplevel);
        self.events
            .decorations
            .xdg
            .push((toplevel, decoration, Vec::new()));
        self.set_decoration_wish(toplevel, wish)
    }

    /// Asks for `wish` on the xdg decoration of `toplevel` (none: `unset_mode`).
    pub fn set_decoration_wish(
        &mut self,
        toplevel: ClientToplevel,
        wish: Option<DecorationMode>,
    ) -> Result<(), ClientError> {
        let (_, decoration, _) = self
            .events
            .decorations
            .xdg
            .iter()
            .find(|(t, ..)| *t == toplevel)
            .ok_or(ClientError::UnknownToplevel)?;
        match wish {
            Some(DecorationMode::Client) => {
                decoration.set_mode(zxdg_toplevel_decoration_v1::Mode::ClientSide);
            }
            Some(DecorationMode::Server) => {
                decoration.set_mode(zxdg_toplevel_decoration_v1::Mode::ServerSide);
            }
            None => decoration.unset_mode(),
        }
        Ok(())
    }

    /// Destroys the xdg decoration of `toplevel` and keeps the toplevel; its modes are
    /// forgotten.
    pub fn destroy_decoration(&mut self, toplevel: ClientToplevel) -> Result<(), ClientError> {
        if self.events.decorations.destroy_xdg(toplevel) {
            Ok(())
        } else {
            Err(ClientError::UnknownToplevel)
        }
    }

    /// Destroys the xdg_toplevel of `toplevel` while its xdg decoration lives on, which
    /// xdg-decoration forbids (`orphaned`).
    pub fn orphan_decoration(&mut self, toplevel: ClientToplevel) -> Result<(), ClientError> {
        self.xdg_toplevel(toplevel)?.destroy();
        Ok(())
    }

    /// The modes configured on the xdg decoration of `toplevel`, in order.
    pub fn decoration_modes(&self, toplevel: ClientToplevel) -> Vec<DecorationMode> {
        self.events
            .decorations
            .xdg
            .iter()
            .find(|(t, ..)| *t == toplevel)
            .map_or_else(Vec::new, |(.., modes)| modes.clone())
    }

    /// Creates the KDE server decoration of `toplevel`'s surface and asks for `request` if
    /// given.
    pub fn kde_decorate(
        &mut self,
        toplevel: ClientToplevel,
        request: Option<KdeDecorationMode>,
    ) -> Result<(), ClientError> {
        let manager =
            self.events
                .decorations
                .kde_manager
                .clone()
                .ok_or(ClientError::MissingGlobal(
                    "org_kde_kwin_server_decoration_manager",
                ))?;
        let surface = self
            .events
            .toplevel(toplevel)
            .ok_or(ClientError::UnknownToplevel)?
            .surface
            .clone();
        let decoration = manager.create(&surface, &self.queue.handle(), toplevel);
        self.events
            .decorations
            .kde
            .push((toplevel, decoration, Vec::new()));
        match request {
            Some(mode) => self.kde_request(toplevel, mode),
            None => Ok(()),
        }
    }

    /// Asks for `mode` on the KDE decoration of `toplevel`.
    pub fn kde_request(
        &mut self,
        toplevel: ClientToplevel,
        mode: KdeDecorationMode,
    ) -> Result<(), ClientError> {
        let decoration = self.kde_decoration(toplevel)?;
        decoration.request_mode(match mode {
            KdeDecorationMode::None => org_kde_kwin_server_decoration::Mode::None,
            KdeDecorationMode::Client => org_kde_kwin_server_decoration::Mode::Client,
            KdeDecorationMode::Server => org_kde_kwin_server_decoration::Mode::Server,
        });
        Ok(())
    }

    /// Releases the KDE decoration of `toplevel`; its modes are forgotten.
    pub fn kde_release(&mut self, toplevel: ClientToplevel) -> Result<(), ClientError> {
        if self.events.decorations.release_kde(toplevel) {
            Ok(())
        } else {
            Err(ClientError::UnknownToplevel)
        }
    }

    /// The modes sent on the KDE decoration of `toplevel`, in order.
    pub fn kde_modes(&self, toplevel: ClientToplevel) -> Vec<KdeDecorationMode> {
        self.events
            .decorations
            .kde
            .iter()
            .find(|(t, ..)| *t == toplevel)
            .map_or_else(Vec::new, |(.., modes)| modes.clone())
    }

    /// The latest default mode of the KDE manager.
    pub fn kde_default_mode(&self) -> Option<KdeDecorationMode> {
        self.events.decorations.kde_default
    }

    fn kde_decoration(
        &self,
        toplevel: ClientToplevel,
    ) -> Result<&OrgKdeKwinServerDecoration, ClientError> {
        self.events
            .decorations
            .kde
            .iter()
            .find(|(t, ..)| *t == toplevel)
            .map(|(_, decoration, _)| decoration)
            .ok_or(ClientError::UnknownToplevel)
    }
}

fn kde_mode(mode: WEnum<org_kde_kwin_server_decoration::Mode>) -> Option<KdeDecorationMode> {
    match mode {
        WEnum::Value(org_kde_kwin_server_decoration::Mode::None) => Some(KdeDecorationMode::None),
        WEnum::Value(org_kde_kwin_server_decoration::Mode::Client) => {
            Some(KdeDecorationMode::Client)
        }
        WEnum::Value(org_kde_kwin_server_decoration::Mode::Server) => {
            Some(KdeDecorationMode::Server)
        }
        _ => None,
    }
}

impl Dispatch<ZxdgToplevelDecorationV1, ClientToplevel> for Events {
    fn event(
        events: &mut Self,
        _: &ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        toplevel: &ClientToplevel,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let zxdg_toplevel_decoration_v1::Event::Configure { mode } = event else {
            return;
        };
        let mode = match mode {
            WEnum::Value(zxdg_toplevel_decoration_v1::Mode::ClientSide) => DecorationMode::Client,
            WEnum::Value(zxdg_toplevel_decoration_v1::Mode::ServerSide) => DecorationMode::Server,
            _ => return,
        };
        if let Some((.., modes)) = events
            .decorations
            .xdg
            .iter_mut()
            .find(|(t, ..)| t == toplevel)
        {
            modes.push(mode);
        }
    }
}

impl Dispatch<OrgKdeKwinServerDecorationManager, ()> for Events {
    fn event(
        events: &mut Self,
        _: &OrgKdeKwinServerDecorationManager,
        event: org_kde_kwin_server_decoration_manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let org_kde_kwin_server_decoration_manager::Event::DefaultMode { mode } = event {
            let mode = match mode {
                WEnum::Value(org_kde_kwin_server_decoration_manager::Mode::None) => {
                    KdeDecorationMode::None
                }
                WEnum::Value(org_kde_kwin_server_decoration_manager::Mode::Client) => {
                    KdeDecorationMode::Client
                }
                WEnum::Value(org_kde_kwin_server_decoration_manager::Mode::Server) => {
                    KdeDecorationMode::Server
                }
                _ => return,
            };
            events.decorations.kde_default = Some(mode);
        }
    }
}

impl Dispatch<OrgKdeKwinServerDecoration, ClientToplevel> for Events {
    fn event(
        events: &mut Self,
        _: &OrgKdeKwinServerDecoration,
        event: org_kde_kwin_server_decoration::Event,
        toplevel: &ClientToplevel,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let org_kde_kwin_server_decoration::Event::Mode { mode } = event else {
            return;
        };
        if let (Some(mode), Some((.., modes))) = (
            kde_mode(mode),
            events
                .decorations
                .kde
                .iter_mut()
                .find(|(t, ..)| t == toplevel),
        ) {
            modes.push(mode);
        }
    }
}

delegate_noop!(Events: ignore ZxdgDecorationManagerV1);
