// SPDX-License-Identifier: GPL-3.0-or-later
//! The alpha a [`TestClient`] multiplies its surfaces' pixels by (wp_alpha_modifier_v1):
//! the compositor draws them at it, and an XRGB buffer at an alpha under 1 covers nothing
//! (the glass under the window, `elements::scene::PlacedSurface`).

use wayland_client::delegate_noop;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_protocols::wp::alpha_modifier::v1::client::wp_alpha_modifier_surface_v1::WpAlphaModifierSurfaceV1;
use wayland_protocols::wp::alpha_modifier::v1::client::wp_alpha_modifier_v1::WpAlphaModifierV1;

use super::{ClientError, ClientSurface, Events, TestClient};

/// The client's alpha-modifier manager and the alpha-modifier object of each surface it set.
#[derive(Default)]
pub(super) struct AlphaModifiers {
    pub(super) manager: Option<WpAlphaModifierV1>,
    /// By surface.
    objects: Vec<(WlSurface, WpAlphaModifierSurfaceV1)>,
}

impl TestClient {
    /// Multiplies `surface`'s alpha by `factor` (of `u32::MAX`; applied on its next commit),
    /// making its alpha-modifier object the first time.
    pub fn set_alpha_multiplier(
        &mut self,
        surface: impl Into<ClientSurface>,
        factor: u32,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let surface = self.events.wl_surface(surface.into())?.clone();
        let modifiers = &mut self.events.alpha_modifiers;
        let object = match modifiers.objects.iter().find(|(s, _)| *s == surface) {
            Some((_, object)) => object.clone(),
            None => {
                let manager = modifiers
                    .manager
                    .as_ref()
                    .ok_or(ClientError::MissingGlobal("wp_alpha_modifier_v1"))?;
                let object = manager.get_surface(&surface, &qh, ());
                modifiers.objects.push((surface, object.clone()));
                object
            }
        };
        object.set_multiplier(factor);
        Ok(())
    }
}

delegate_noop!(Events: ignore WpAlphaModifierV1);
delegate_noop!(Events: ignore WpAlphaModifierSurfaceV1);
