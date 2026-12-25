// SPDX-License-Identifier: GPL-3.0-or-later
//! ext-background-effect-v1. A surface has one effect object at a time, whose region is asked
//! of the surface at once and applied by its next commit.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, Weak,
};
use smithay::wayland::compositor::with_states;
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use wayland_protocols::ext::background_effect::v1::server::ext_background_effect_manager_v1::{
    self as manager, ExtBackgroundEffectManagerV1,
};
use wayland_protocols::ext::background_effect::v1::server::ext_background_effect_surface_v1::{
    self as effect, ExtBackgroundEffectSurfaceV1,
};

use super::region::CopiedRegion;
use super::{Asked, BackgroundEffectHandler};

/// The global's data, and each bound manager's.
pub(crate) struct Manager;

/// The effect object of a surface.
pub(crate) struct Effect(Weak<WlSurface>);

/// Whether a surface has an effect object now.
#[derive(Default)]
struct Associated(AtomicBool);

pub(super) fn create_global<D>(display: &DisplayHandle) -> GlobalId
where
    D: GlobalDispatch<ExtBackgroundEffectManagerV1, Manager> + 'static,
{
    display.create_global::<D, ExtBackgroundEffectManagerV1, _>(1, Manager)
}

impl<D> GlobalDispatch2<ExtBackgroundEffectManagerV1, D> for Manager
where
    D: Dispatch<ExtBackgroundEffectManagerV1, Manager> + BackgroundEffectHandler + 'static,
{
    fn bind(
        &self,
        state: &mut D,
        _: &DisplayHandle,
        _: &Client,
        resource: New<ExtBackgroundEffectManagerV1>,
        init: &mut DataInit<'_, D>,
    ) {
        let manager = init.init(resource, Manager);
        let effects = state.background_effects();
        manager.capabilities(effects.capabilities());
        effects.managers.insert(manager.id(), manager);
    }
}

impl<D> Dispatch2<ExtBackgroundEffectManagerV1, D> for Manager
where
    D: Dispatch<ExtBackgroundEffectSurfaceV1, Effect> + BackgroundEffectHandler + 'static,
{
    fn request(
        &self,
        _: &mut D,
        _: &Client,
        resource: &ExtBackgroundEffectManagerV1,
        request: manager::Request,
        _: &DisplayHandle,
        init: &mut DataInit<'_, D>,
    ) {
        match request {
            manager::Request::GetBackgroundEffect { id, surface } => {
                let taken = with_states(&surface, |states| {
                    states
                        .data_map
                        .get_or_insert_threadsafe(Associated::default)
                        .0
                        .swap(true, Ordering::Relaxed)
                });
                if taken {
                    resource.post_error(
                        manager::Error::BackgroundEffectExists,
                        "the surface already has a background effect",
                    );
                    return;
                }
                init.init(id, Effect(surface.downgrade()));
            }
            manager::Request::Destroy => {}
            _ => unreachable!(),
        }
    }

    fn destroyed(&self, state: &mut D, _: ClientId, resource: &ExtBackgroundEffectManagerV1) {
        state.background_effects().managers.remove(&resource.id());
    }
}

impl<D: BackgroundEffectHandler + 'static> Dispatch2<ExtBackgroundEffectSurfaceV1, D> for Effect {
    fn request(
        &self,
        state: &mut D,
        _: &Client,
        resource: &ExtBackgroundEffectSurfaceV1,
        request: effect::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, D>,
    ) {
        match request {
            effect::Request::SetBlurRegion { region } => {
                let Ok(surface) = self.0.upgrade() else {
                    resource.post_error(
                        effect::Error::SurfaceDestroyed,
                        "the surface of the background effect was destroyed",
                    );
                    return;
                };
                let effects = state.background_effects();
                let region = region.map(|region| effects.copy(&region));
                effects.asked |= region.as_ref().is_some_and(|r| r.has_operations());
                ask(&surface, region);
            }
            effect::Request::Destroy => {}
            _ => unreachable!(),
        }
    }

    fn destroyed(&self, _: &mut D, _: ClientId, _: &ExtBackgroundEffectSurfaceV1) {
        if let Ok(surface) = self.0.upgrade() {
            with_states(&surface, |states| {
                states
                    .data_map
                    .get_or_insert_threadsafe(Associated::default)
                    .0
                    .store(false, Ordering::Relaxed);
            });
            ask(&surface, None);
        }
    }
}

/// `surface`'s next commit applies `region`.
fn ask(surface: &WlSurface, region: Option<Arc<CopiedRegion>>) {
    with_states(surface, |states| {
        states.cached_state.get::<Asked>().pending().ext = region;
    });
}
