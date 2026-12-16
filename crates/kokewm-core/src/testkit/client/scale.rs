// SPDX-License-Identifier: GPL-3.0-or-later
//! The scale and transform a [`TestClient`] is told to draw its surfaces at: the preferred
//! scale of wp_fractional_scale_v1 (in 120ths) and wl_surface v6's preferred buffer scale and
//! transform, as last received and as they stood at a toplevel's first configure; and the
//! viewports (wp_viewporter) of its toplevels.

use wayland_client::protocol::wl_output::Transform;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{
    self, WpFractionalScaleV1,
};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

use super::{ClientError, ClientSubsurface, ClientSurface, ClientToplevel, Events, TestClient};

/// What a surface was told to draw at. `None` for what it was not told: the protocols'
/// defaults are no fractional scale, buffer scale 1 and the normal transform.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreferredScales {
    /// `wp_fractional_scale_v1.preferred_scale`, in 120ths.
    pub fractional: Option<u32>,
    /// `wl_surface.preferred_buffer_scale`.
    pub buffer_scale: Option<i32>,
    /// `wl_surface.preferred_buffer_transform`.
    pub buffer_transform: Option<Transform>,
}

/// The client's scale globals, and what each of its surfaces was told.
#[derive(Default)]
pub(super) struct ClientScales {
    fractional_manager: Option<WpFractionalScaleManagerV1>,
    viewporter: Option<WpViewporter>,
    surfaces: Vec<SurfaceScales>,
    /// How many scale and transform events came, for all surfaces.
    received: usize,
}

struct SurfaceScales {
    surface: WlSurface,
    told: PreferredScales,
    /// What it had been told when its first configure came.
    at_first_configure: Option<PreferredScales>,
    fractional: Option<WpFractionalScaleV1>,
    viewport: Option<WpViewport>,
}

impl ClientScales {
    /// Keeps the fractional scale manager the client bound.
    pub(super) fn bound_fractional_manager(&mut self, manager: WpFractionalScaleManagerV1) {
        self.fractional_manager = Some(manager);
    }

    /// Keeps the viewporter the client bound.
    pub(super) fn bound_viewporter(&mut self, viewporter: WpViewporter) {
        self.viewporter = Some(viewporter);
    }

    /// `surface` was told to draw at buffer scale `factor`.
    pub(super) fn told_buffer_scale(&mut self, surface: &WlSurface, factor: i32) {
        self.received += 1;
        self.of_mut(surface).told.buffer_scale = Some(factor);
    }

    /// `surface` was told to draw with `transform`.
    pub(super) fn told_buffer_transform(&mut self, surface: &WlSurface, transform: Transform) {
        self.received += 1;
        self.of_mut(surface).told.buffer_transform = Some(transform);
    }

    /// The toplevel or popup of `surface` received a configure: the first one keeps what the
    /// surface had been told by then.
    pub(super) fn configured(&mut self, surface: &WlSurface) {
        let scales = self.of_mut(surface);
        scales.at_first_configure.get_or_insert(scales.told);
    }

    /// What `surface` had been told when its first configure came.
    pub(super) fn told_at_first_configure(&self, surface: &WlSurface) -> Option<PreferredScales> {
        self.of(surface)?.at_first_configure
    }

    /// Gets the wp_fractional_scale_v1 of `surface`.
    pub(super) fn create_fractional(
        &mut self,
        surface: &WlSurface,
        qh: &QueueHandle<Events>,
    ) -> Result<(), ClientError> {
        let manager = self
            .fractional_manager
            .clone()
            .ok_or(ClientError::MissingGlobal("wp_fractional_scale_manager_v1"))?;
        let fractional = manager.get_fractional_scale(surface, qh, surface.clone());
        self.of_mut(surface).fractional = Some(fractional);
        Ok(())
    }

    /// What `surface` was told.
    pub(super) fn told(&self, surface: &WlSurface) -> PreferredScales {
        self.of(surface)
            .map_or_else(PreferredScales::default, |s| s.told)
    }

    fn of(&self, surface: &WlSurface) -> Option<&SurfaceScales> {
        self.surfaces.iter().find(|s| s.surface == *surface)
    }

    fn of_mut(&mut self, surface: &WlSurface) -> &mut SurfaceScales {
        let index = match self.surfaces.iter().position(|s| s.surface == *surface) {
            Some(index) => index,
            None => {
                self.surfaces.push(SurfaceScales {
                    surface: surface.clone(),
                    told: PreferredScales::default(),
                    at_first_configure: None,
                    fractional: None,
                    viewport: None,
                });
                self.surfaces.len() - 1
            }
        };
        &mut self.surfaces[index]
    }
}

impl TestClient {
    /// Gets the wp_fractional_scale_v1 of `surface`, whose preferred scale
    /// [`Self::preferred_scales`] (and its kin for the other surfaces) shows.
    pub fn create_fractional_scale(
        &mut self,
        surface: impl Into<ClientSurface>,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let surface = self.events.wl_surface(surface.into())?.clone();
        self.events.scales.create_fractional(&surface, &qh)
    }

    /// Sets the viewport of `surface` (a toplevel's, or another of the client's surfaces;
    /// creating it the first time): the part of the buffer shown, `[x, y, width, height]` in
    /// buffer coordinates (`None` unsets it), and the surface size it is shown at (`None`
    /// unsets it). It applies with the next commit.
    pub fn set_viewport(
        &mut self,
        surface: impl Into<ClientSurface>,
        source: Option<[f64; 4]>,
        destination: Option<(i32, i32)>,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let surface = self.events.wl_surface(surface.into())?.clone();
        let scales = &mut self.events.scales;
        let viewporter = scales
            .viewporter
            .clone()
            .ok_or(ClientError::MissingGlobal("wp_viewporter"))?;
        let viewport = scales
            .of_mut(&surface)
            .viewport
            .get_or_insert_with(|| viewporter.get_viewport(&surface, &qh, ()));
        let [x, y, w, h] = source.unwrap_or([-1.0; 4]);
        viewport.set_source(x, y, w, h);
        let (w, h) = destination.unwrap_or((-1, -1));
        viewport.set_destination(w, h);
        Ok(())
    }

    /// What `toplevel`'s surface was told to draw at.
    pub fn preferred_scales(&self, toplevel: ClientToplevel) -> PreferredScales {
        self.events
            .toplevel(toplevel)
            .map_or_else(PreferredScales::default, |t| {
                self.events.scales.told(&t.surface)
            })
    }

    /// What `toplevel`'s surface had been told to draw at when its first configure came;
    /// `None` before that configure.
    pub fn preferred_scales_at_first_configure(
        &self,
        toplevel: ClientToplevel,
    ) -> Option<PreferredScales> {
        let surface = &self.events.toplevel(toplevel)?.surface;
        self.events.scales.of(surface)?.at_first_configure
    }

    /// What `subsurface` was told to draw at.
    pub fn subsurface_preferred_scales(&self, subsurface: ClientSubsurface) -> PreferredScales {
        self.events
            .subsurfaces
            .get(subsurface.0)
            .map_or_else(PreferredScales::default, |s| {
                self.events.scales.told(&s.surface)
            })
    }

    /// How many preferred scales and transforms (wp_fractional_scale_v1's, and
    /// wl_surface's buffer scale and transform) the client received, for all its surfaces.
    pub fn scale_events(&self) -> usize {
        self.events.scales.received
    }
}

impl Dispatch<WpFractionalScaleV1, WlSurface> for Events {
    fn event(
        events: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        surface: &WlSurface,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            events.scales.received += 1;
            events.scales.of_mut(surface).told.fractional = Some(scale);
        }
    }
}

delegate_noop!(Events: ignore WpFractionalScaleManagerV1);
delegate_noop!(Events: ignore WpViewporter);
delegate_noop!(Events: ignore WpViewport);
