// SPDX-License-Identifier: GPL-3.0-or-later
//! The blur a [`TestClient`] asks for behind its surfaces, by ext-background-effect-v1 and by
//! KDE's blur protocol. Nothing is bound until a test asks: a test may bind several ext
//! managers ([`TestClient::bind_background_effects`]), and [`TestClient::set_blur_region`] and
//! [`TestClient::kde_blur`] bind what they need. Everything a surface is asked applies with its
//! next commit.

use wayland_client::protocol::wl_region::WlRegion;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy as _, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::{
    self, ExtBackgroundEffectManagerV1,
};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1;
use wayland_protocols_plasma::blur::client::org_kde_kwin_blur::OrgKdeKwinBlur;
use wayland_protocols_plasma::blur::client::org_kde_kwin_blur_manager::OrgKdeKwinBlurManager;

use super::{ClientError, ClientSurface, Events, TestClient};

const EXT: &str = "ext_background_effect_manager_v1";
const KDE: &str = "org_kde_kwin_blur_manager";

/// A rectangle of a region: x, y, width and height, surface-local.
pub type BlurRect = (i32, i32, i32, i32);

/// One `ext_background_effect_manager_v1` the client bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientBackgroundEffects(usize);

/// One `ext_background_effect_surface_v1` the client made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientBackgroundEffect(usize);

/// One `org_kde_kwin_blur` the client made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientKdeBlur(usize);

/// The globals announced last, and the objects made.
#[derive(Default)]
pub(super) struct BackgroundEffects {
    ext_global: Option<(WlRegistry, u32)>,
    kde_global: Option<(WlRegistry, u32)>,
    /// Each ext manager and the capabilities it was told, in order.
    managers: Vec<(ExtBackgroundEffectManagerV1, Vec<u32>)>,
    kde_manager: Option<OrgKdeKwinBlurManager>,
    effects: Vec<(WlSurface, ExtBackgroundEffectSurfaceV1)>,
    blurs: Vec<(WlSurface, OrgKdeKwinBlur)>,
}

impl BackgroundEffects {
    /// The registry announced `interface` as `name`.
    pub(super) fn announced(&mut self, registry: &WlRegistry, interface: &str, name: u32) {
        let global = Some((registry.clone(), name));
        match interface {
            EXT => self.ext_global = global,
            KDE => self.kde_global = global,
            _ => {}
        }
    }
}

impl TestClient {
    /// Binds ext_background_effect_manager_v1 (again, if bound before: another manager).
    pub fn bind_background_effects(&mut self) -> Result<ClientBackgroundEffects, ClientError> {
        let qh = self.queue.handle();
        let effects = &mut self.events.background_effects;
        let (registry, name) = effects
            .ext_global
            .as_ref()
            .ok_or(ClientError::MissingGlobal(EXT))?;
        let key = effects.managers.len();
        let manager = registry.bind(*name, 1, &qh, key);
        effects.managers.push((manager, Vec::new()));
        Ok(ClientBackgroundEffects(key))
    }

    /// The flags of every `capabilities` event `manager` got, in order.
    pub fn blur_capabilities(&self, manager: ClientBackgroundEffects) -> &[u32] {
        &self.events.background_effects.managers[manager.0].1
    }

    /// Destroys `manager`; its effects stay.
    pub fn destroy_background_effects(&mut self, manager: ClientBackgroundEffects) {
        self.events.background_effects.managers[manager.0]
            .0
            .destroy();
    }

    /// Makes `surface` a new effect object of `manager`.
    pub fn background_effect(
        &mut self,
        manager: ClientBackgroundEffects,
        surface: impl Into<ClientSurface>,
    ) -> Result<ClientBackgroundEffect, ClientError> {
        let qh = self.queue.handle();
        let surface = self.events.wl_surface(surface.into())?.clone();
        let effects = &mut self.events.background_effects;
        let manager = &effects.managers[manager.0].0;
        let effect = manager.get_background_effect(&surface, &qh, ());
        effects.effects.push((surface, effect));
        Ok(ClientBackgroundEffect(effects.effects.len() - 1))
    }

    /// Asks `effect` for a blur of `rects` (`None`: a NULL region).
    pub fn set_effect_blur(
        &mut self,
        effect: ClientBackgroundEffect,
        rects: Option<&[BlurRect]>,
    ) -> Result<(), ClientError> {
        let region = self.blur_wl_region(rects)?;
        let (_, effect) = &self.events.background_effects.effects[effect.0];
        effect.set_blur_region(region.as_ref());
        if let Some(region) = region {
            // The compositor is to have copied it.
            region.add(0, 0, 10_000, 10_000);
            region.destroy();
        }
        Ok(())
    }

    /// Destroys `effect`.
    pub fn destroy_background_effect(&mut self, effect: ClientBackgroundEffect) {
        self.events.background_effects.effects[effect.0].1.destroy();
    }

    /// Asks ext-background-effect for a blur of `rects` behind `surface` (`None`: a NULL
    /// region), with the surface's latest effect object, or one it makes the first time.
    pub fn set_blur_region(
        &mut self,
        surface: impl Into<ClientSurface>,
        rects: Option<&[BlurRect]>,
    ) -> Result<(), ClientError> {
        let surface = surface.into();
        let wl_surface = self.events.wl_surface(surface)?;
        let effects = &self.events.background_effects;
        let made = (effects.effects.iter()).rposition(|(s, e)| s == wl_surface && e.is_alive());
        let effect = match made {
            Some(n) => ClientBackgroundEffect(n),
            None => {
                let manager = match effects.managers.iter().rposition(|(m, _)| m.is_alive()) {
                    Some(n) => ClientBackgroundEffects(n),
                    None => self.bind_background_effects()?,
                };
                self.background_effect(manager, surface)?
            }
        };
        self.set_effect_blur(effect, rects)
    }

    /// Makes `surface` a new org_kde_kwin_blur, binding the manager the first time.
    pub fn kde_blur_object(
        &mut self,
        surface: impl Into<ClientSurface>,
    ) -> Result<ClientKdeBlur, ClientError> {
        let qh = self.queue.handle();
        let surface = self.events.wl_surface(surface.into())?.clone();
        let blur = self.kde_blur_manager()?.create(&surface, &qh, ());
        let blurs = &mut self.events.background_effects.blurs;
        blurs.push((surface, blur));
        Ok(ClientKdeBlur(blurs.len() - 1))
    }

    /// Gives `blur` the region `rects` (`None`: a NULL region), which its `commit` latches.
    pub fn set_kde_blur_region(
        &mut self,
        blur: ClientKdeBlur,
        rects: Option<&[BlurRect]>,
    ) -> Result<(), ClientError> {
        let region = self.blur_wl_region(rects)?;
        let (_, blur) = &self.events.background_effects.blurs[blur.0];
        blur.set_region(region.as_ref());
        if let Some(region) = region {
            // The compositor is to have copied it.
            region.add(0, 0, 10_000, 10_000);
            region.destroy();
        }
        Ok(())
    }

    /// `org_kde_kwin_blur.commit`.
    pub fn commit_kde_blur(&mut self, blur: ClientKdeBlur) {
        self.events.background_effects.blurs[blur.0].1.commit();
    }

    /// `org_kde_kwin_blur.release`.
    pub fn release_kde_blur(&mut self, blur: ClientKdeBlur) {
        self.events.background_effects.blurs[blur.0].1.release();
    }

    /// Asks KDE's protocol for a blur of `rects` behind `surface` (`None`: a NULL region, the
    /// whole surface), with a new object, as toolkits do.
    pub fn kde_blur(
        &mut self,
        surface: impl Into<ClientSurface>,
        rects: Option<&[BlurRect]>,
    ) -> Result<ClientKdeBlur, ClientError> {
        let blur = self.kde_blur_object(surface)?;
        self.set_kde_blur_region(blur, rects)?;
        self.commit_kde_blur(blur);
        Ok(blur)
    }

    /// `org_kde_kwin_blur_manager.unset` of `surface`.
    pub fn kde_unset_blur(&mut self, surface: impl Into<ClientSurface>) -> Result<(), ClientError> {
        let surface = self.events.wl_surface(surface.into())?.clone();
        self.kde_blur_manager()?.unset(&surface);
        Ok(())
    }

    /// KDE's manager, bound the first time to the global announced last.
    pub fn bind_kde_blur(&mut self) -> Result<(), ClientError> {
        self.kde_blur_manager().map(drop)
    }

    fn kde_blur_manager(&mut self) -> Result<OrgKdeKwinBlurManager, ClientError> {
        let qh = self.queue.handle();
        let effects = &mut self.events.background_effects;
        if effects.kde_manager.is_none() {
            let (registry, name) = effects
                .kde_global
                .as_ref()
                .ok_or(ClientError::MissingGlobal(KDE))?;
            effects.kde_manager = Some(registry.bind(*name, 1, &qh, ()));
        }
        effects
            .kde_manager
            .clone()
            .ok_or(ClientError::MissingGlobal(KDE))
    }

    fn blur_wl_region(&self, rects: Option<&[BlurRect]>) -> Result<Option<WlRegion>, ClientError> {
        let Some(rects) = rects else {
            return Ok(None);
        };
        let region = self
            .events
            .compositor()?
            .create_region(&self.queue.handle(), ());
        for &(x, y, w, h) in rects {
            region.add(x, y, w, h);
        }
        Ok(Some(region))
    }
}

impl Dispatch<ExtBackgroundEffectManagerV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &ExtBackgroundEffectManagerV1,
        event: ext_background_effect_manager_v1::Event,
        manager: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_background_effect_manager_v1::Event::Capabilities { flags } = event {
            let flags = match flags {
                WEnum::Value(flags) => flags.bits(),
                WEnum::Unknown(flags) => flags,
            };
            events.background_effects.managers[*manager].1.push(flags);
        }
    }
}

delegate_noop!(Events: ignore ExtBackgroundEffectSurfaceV1);
delegate_noop!(Events: ignore OrgKdeKwinBlurManager);
delegate_noop!(Events: ignore OrgKdeKwinBlur);
