// SPDX-License-Identifier: GPL-3.0-or-later
//! KDE's blur protocol (blur.xml), which toolkits spoke before ext-background-effect-v1. A
//! client makes a new blur object for each change; the surface's newest one is the one that
//! counts, from the surface's next commit on.
//!
//! An object without a region, or with an empty one, asks for the whole surface. So does one
//! just made: `commit` is needed only for its region (`set_region` alone is not yet asked of
//! the surface). A region too complex asks for nothing.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, Weak,
};
use smithay::wayland::compositor::with_states;
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use wayland_protocols_plasma::blur::server::org_kde_kwin_blur::{self as blur, OrgKdeKwinBlur};
use wayland_protocols_plasma::blur::server::org_kde_kwin_blur_manager::{
    self as manager, OrgKdeKwinBlurManager,
};

use super::region::CopiedRegion;
use super::{Asked, BackgroundEffectHandler};

/// The global's data, and each bound manager's.
pub(crate) struct Manager;

/// A blur object of a surface.
pub(crate) struct Blur {
    surface: Weak<WlSurface>,
    /// Which of the surface's objects it is.
    number: u32,
    /// What its next `commit` asks of the surface; empty: the whole of it.
    region: Mutex<Arc<CopiedRegion>>,
}

/// How many blur objects a surface was given: the newest one's number.
#[derive(Default)]
struct Newest(AtomicU32);

pub(super) fn create_global<D>(display: &DisplayHandle) -> GlobalId
where
    D: GlobalDispatch<OrgKdeKwinBlurManager, Manager> + 'static,
{
    display.create_global::<D, OrgKdeKwinBlurManager, _>(1, Manager)
}

impl<D> GlobalDispatch2<OrgKdeKwinBlurManager, D> for Manager
where
    D: Dispatch<OrgKdeKwinBlurManager, Manager> + 'static,
{
    fn bind(
        &self,
        _: &mut D,
        _: &DisplayHandle,
        _: &Client,
        resource: New<OrgKdeKwinBlurManager>,
        init: &mut DataInit<'_, D>,
    ) {
        init.init(resource, Manager);
    }
}

impl<D> Dispatch2<OrgKdeKwinBlurManager, D> for Manager
where
    D: Dispatch<OrgKdeKwinBlur, Blur> + BackgroundEffectHandler + 'static,
{
    fn request(
        &self,
        state: &mut D,
        _: &Client,
        _: &OrgKdeKwinBlurManager,
        request: manager::Request,
        _: &DisplayHandle,
        init: &mut DataInit<'_, D>,
    ) {
        match request {
            manager::Request::Create { id, surface } => {
                let number = with_states(&surface, |states| {
                    let newest = states.data_map.get_or_insert_threadsafe(Newest::default);
                    newest.0.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
                });
                let blur = Blur {
                    surface: surface.downgrade(),
                    number,
                    region: Mutex::default(),
                };
                init.init(id, blur);
                state.background_effects().asked = true;
                ask(&surface, Some(Arc::default()));
            }
            manager::Request::Unset { surface } => ask(&surface, None),
            _ => unreachable!(),
        }
    }
}

impl<D: BackgroundEffectHandler + 'static> Dispatch2<OrgKdeKwinBlur, D> for Blur {
    fn request(
        &self,
        state: &mut D,
        _: &Client,
        _: &OrgKdeKwinBlur,
        request: blur::Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, D>,
    ) {
        match request {
            blur::Request::SetRegion { region } => {
                let region = region.map(|region| state.background_effects().copy(&region));
                let region = region.unwrap_or_default();
                *self.region.lock().unwrap_or_else(PoisonError::into_inner) = region;
            }
            blur::Request::Commit => {
                let region = self.region.lock().unwrap_or_else(PoisonError::into_inner);
                self.ask(Some(region.clone()));
            }
            blur::Request::Release => {}
            _ => unreachable!(),
        }
    }

    fn destroyed(&self, _: &mut D, _: ClientId, _: &OrgKdeKwinBlur) {
        self.ask(None);
    }
}

impl Blur {
    /// Asks its surface for `region` if it is the surface's newest object.
    fn ask(&self, region: Option<Arc<CopiedRegion>>) {
        let Ok(surface) = self.surface.upgrade() else {
            return;
        };
        let newest = with_states(&surface, |states| {
            let newest = states.data_map.get::<Newest>();
            newest.is_some_and(|newest| newest.0.load(Ordering::Relaxed) == self.number)
        });
        if newest {
            ask(&surface, region);
        }
    }
}

/// `surface`'s next commit applies `region`.
fn ask(surface: &WlSurface, region: Option<Arc<CopiedRegion>>) {
    with_states(surface, |states| {
        states.cached_state.get::<Asked>().pending().kde = region;
    });
}
