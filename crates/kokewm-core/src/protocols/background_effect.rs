// SPDX-License-Identifier: GPL-3.0-or-later
//! The blur clients ask for behind their surfaces, by ext-background-effect-v1 (`ext`) and by
//! KDE's blur protocol (`kde`). Each surface keeps what it was asked by each protocol,
//! double-buffered with its commits; [`blur_region`] reads the applied one. A request copies
//! its region, and the first read of an applied copy makes it into disjoint rectangles
//! (`region`); one too complex for that is refused, and nothing is blurred for it.
//!
//! Smithay's own ext-background-effect is not used: it tells the capabilities at the bind
//! alone, and [`BackgroundEffects::set_enabled`] changes them at run time.

mod ext;
mod kde;
mod region;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;

use smithay::reexports::wayland_server::backend::{GlobalId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_region::WlRegion;
use smithay::reexports::wayland_server::{DisplayHandle, GlobalDispatch};
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::compositor::{Cacheable, SurfaceData, get_region_attributes};
use wayland_protocols::ext::background_effect::v1::server::ext_background_effect_manager_v1::{
    Capability, ExtBackgroundEffectManagerV1,
};
use wayland_protocols_plasma::blur::server::org_kde_kwin_blur_manager::OrgKdeKwinBlurManager;

use region::{CopiedRegion, TooComplex};

/// The blur a client asked for behind its surface.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum BlurRegion {
    /// The whole surface (KDE's protocol: no region, or an empty one).
    Whole,
    /// These surface-local rectangles: at least one, disjoint, none empty. They may reach past
    /// the surface.
    Rects(Arc<[Rectangle<i32, Logical>]>),
}

/// The region each protocol asked of a surface. An empty one asks for nothing by ext, and for
/// the whole surface by KDE's protocol; for a refused one nothing is blurred.
#[derive(Clone, Debug, Default)]
struct Asked {
    ext: Option<Arc<CopiedRegion>>,
    kde: Option<Arc<CopiedRegion>>,
}

impl Cacheable for Asked {
    fn commit(&mut self, _: &DisplayHandle) -> Self {
        self.clone()
    }

    fn merge_into(self, into: &mut Self, _: &DisplayHandle) {
        *into = self;
    }
}

/// The blur region of the surface's applied commit; `None`: no blur asked. Where both
/// protocols ask, ext-background-effect's is the one.
pub(crate) fn blur_region(states: &SurfaceData) -> Option<BlurRegion> {
    if !states.cached_state.has::<Asked>() {
        return None;
    }
    let mut cached = states.cached_state.get::<Asked>();
    let asked = cached.current();
    if let Some(region) = &asked.ext {
        match region.rects() {
            Ok(rects) if rects.is_empty() => {}
            Ok(rects) => return Some(BlurRegion::Rects(rects)),
            Err(TooComplex) => return None,
        }
    }
    match asked.kde.as_ref()?.rects() {
        Ok(rects) if rects.is_empty() => Some(BlurRegion::Whole),
        Ok(rects) => Some(BlurRegion::Rects(rects)),
        Err(TooComplex) => None,
    }
}

/// Whether [`blur_region`] may find a region. It makes no rectangles: a client gives any number
/// of its surfaces a costly region.
pub(crate) fn asks_for_blur(states: &SurfaceData) -> bool {
    if !states.cached_state.has::<Asked>() {
        return false;
    }
    let mut cached = states.cached_state.get::<Asked>();
    let asked = cached.current();
    asked.kde.is_some() || asked.ext.as_ref().is_some_and(|r| r.has_operations())
}

/// What the protocols' requests reach.
pub(crate) trait BackgroundEffectHandler {
    fn background_effects(&mut self) -> &mut BackgroundEffects;
}

/// The two protocols' globals and the clients' ext managers, which are told when the blur is
/// switched on or off. The surfaces' regions are followed while it is off too, so that
/// switching it on shows them.
pub(crate) struct BackgroundEffects {
    enabled: bool,
    /// The ext managers clients hold.
    managers: HashMap<ObjectId, ExtBackgroundEffectManagerV1>,
    /// KDE's global: there while the blur is on, since its protocol has no event that says so.
    kde: Option<GlobalId>,
    /// KDE's global withdrawn last. A client may have asked to bind it before it was told, so
    /// it goes only when the next one is withdrawn.
    withdrawn: Option<GlobalId>,
    asked: bool,
    refusal_told: bool,
}

impl BackgroundEffects {
    /// Creates the globals on `display`: ext's always, KDE's while `enabled`.
    pub(crate) fn new<D>(display: &DisplayHandle, enabled: bool) -> Self
    where
        D: GlobalDispatch<ExtBackgroundEffectManagerV1, ext::Manager>
            + GlobalDispatch<OrgKdeKwinBlurManager, kde::Manager>
            + 'static,
    {
        ext::create_global::<D>(display);
        Self {
            enabled,
            managers: HashMap::new(),
            kde: enabled.then(|| kde::create_global::<D>(display)),
            withdrawn: None,
            asked: false,
            refusal_told: false,
        }
    }

    /// Switches the blur on or off: every ext manager is told the capabilities, and KDE's
    /// global is announced or withdrawn. Whether that changed anything.
    pub(crate) fn set_enabled<D>(&mut self, display: &DisplayHandle, enabled: bool) -> bool
    where
        D: GlobalDispatch<OrgKdeKwinBlurManager, kde::Manager> + 'static,
    {
        if std::mem::replace(&mut self.enabled, enabled) == enabled {
            return false;
        }
        for manager in self.managers.values() {
            manager.capabilities(self.capabilities());
        }
        if enabled {
            self.kde = Some(kde::create_global::<D>(display));
        } else if let Some(global) = self.kde.take() {
            display.disable_global::<D>(global.clone());
            if let Some(earlier) = self.withdrawn.replace(global) {
                display.remove_global::<D>(earlier);
            }
        }
        true
    }

    /// Whether a client ever asked for a blur in this session.
    pub(crate) fn asked(&self) -> bool {
        self.asked
    }

    fn capabilities(&self) -> Capability {
        if self.enabled {
            Capability::Blur
        } else {
            Capability::empty()
        }
    }

    /// `region` as it is now. The log is told of one refused for its operations.
    fn copy(&mut self, region: &WlRegion) -> Arc<CopiedRegion> {
        let copied = CopiedRegion::new(get_region_attributes(region)).unwrap_or_else(|error| {
            if std::mem::replace(&mut self.refusal_told, true) {
                tracing::debug!(%error, "a client's blur region is refused: nothing is blurred");
            } else {
                tracing::warn!(%error, "a client's blur region is refused: nothing is blurred");
            }
            CopiedRegion::refused()
        });
        Arc::new(copied)
    }
}
