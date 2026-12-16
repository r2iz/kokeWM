// SPDX-License-Identifier: GPL-3.0-or-later
//! color-representation-v1 as kokeWM serves it (m5b-plan 4.8, m5b-tables 2.5 and 2.6;
//! ADR-029 decisions 13 and 21): a client says how its buffers' channels are to be read —
//! the alpha mode, the YCbCr matrix and range, the chroma location of 4:2:0. Smithay has no
//! implementation.
//!
//! The manager tells what it offers as it is bound ([`advertisement`]). A surface's object
//! sets its [`ColorRepresentation`], double-buffered by `wl_surface.commit` (Smithay's
//! cached state; the renderer reads the current one). The setters' errors are raised here:
//! a value not offered (`alpha_mode`, `coefficients`), a chroma location outside the enum
//! (`chroma_location`), any setter once the surface is gone (`inert`), and a second object
//! for a surface (the manager's `surface_exists`). Destroying the object unsets every value
//! at the next commit. The commit's check of the values against what the surface will show
//! (`pixel_format`) is [`verify_commit`], which the compositor calls before a commit applies:
//! only it knows the pixel format of the surface's buffer. There is no handler trait: no
//! request needs the compositor to decide anything (ADR-029 decision 13's note).

mod advertisement;
mod representation;

use std::sync::Mutex;

use koke_color::ycbcr::{ChromaLocation, YcbcrModel};
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource, Weak,
};
use smithay::wayland::compositor::{self, SurfaceData};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use wayland_protocols::wp::color_representation::v1::server::{
    wp_color_representation_manager_v1::{self, WpColorRepresentationManagerV1},
    wp_color_representation_surface_v1::{self, WpColorRepresentationSurfaceV1},
};

use advertisement::VERSION;
pub(crate) use representation::{AlphaMode, ColorRepresentation, Incompatibility, PixelFamily};

/// Creates the `wp_color_representation_manager_v1` global on `display`, for every client:
/// it hands out no privileged information.
pub(crate) fn create_global<D>(display: &DisplayHandle) -> GlobalId
where
    D: GlobalDispatch<WpColorRepresentationManagerV1, ManagerGlobal> + 'static,
{
    display.create_global::<D, WpColorRepresentationManagerV1, _>(VERSION, ManagerGlobal)
}

/// The data of the global.
#[derive(Debug)]
pub(crate) struct ManagerGlobal;

/// The data of a bound manager.
#[derive(Debug)]
pub(crate) struct Manager;

/// The data of a surface's object: its surface, which may be gone (the object is inert then).
#[derive(Debug)]
pub(crate) struct SurfaceObject {
    surface: Weak<WlSurface>,
}

/// What one setter sets.
enum Setting {
    AlphaMode(AlphaMode),
    Ycbcr(YcbcrModel),
    ChromaLocation(ChromaLocation),
}

impl Setting {
    fn apply(self, representation: &mut ColorRepresentation) {
        match self {
            Self::AlphaMode(mode) => representation.alpha_mode = Some(mode),
            Self::Ycbcr(model) => representation.ycbcr = Some(model),
            Self::ChromaLocation(location) => representation.chroma_location = Some(location),
        }
    }
}

/// In a surface's data: its live object, if it has one.
#[derive(Debug, Default)]
struct Slot(Mutex<Option<Weak<WpColorRepresentationSurfaceV1>>>);

impl Slot {
    /// The live object of the surface whose data is `states`.
    fn object(states: &SurfaceData) -> Option<WpColorRepresentationSurfaceV1> {
        let slot = states.data_map.get_or_insert_threadsafe(Slot::default);
        let object = slot.0.lock().unwrap_or_else(|e| e.into_inner());
        object.as_ref().and_then(|object| object.upgrade().ok())
    }

    /// Makes `object` the surface's, or none.
    fn set(states: &SurfaceData, object: Option<&WpColorRepresentationSurfaceV1>) {
        let slot = states.data_map.get_or_insert_threadsafe(Slot::default);
        *slot.0.lock().unwrap_or_else(|e| e.into_inner()) = object.map(Resource::downgrade);
    }
}

impl<D> GlobalDispatch2<WpColorRepresentationManagerV1, D> for ManagerGlobal
where
    D: Dispatch<WpColorRepresentationManagerV1, Manager> + 'static,
{
    fn bind(
        &self,
        _state: &mut D,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<WpColorRepresentationManagerV1>,
        data_init: &mut DataInit<'_, D>,
    ) {
        let manager = data_init.init(resource, Manager);
        advertisement::send(&manager);
    }
}

impl<D> Dispatch2<WpColorRepresentationManagerV1, D> for Manager
where
    D: Dispatch<WpColorRepresentationSurfaceV1, SurfaceObject> + 'static,
{
    fn request(
        &self,
        _state: &mut D,
        _client: &Client,
        resource: &WpColorRepresentationManagerV1,
        request: wp_color_representation_manager_v1::Request,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            wp_color_representation_manager_v1::Request::GetSurface { id, surface } => {
                if compositor::with_states(&surface, Slot::object).is_some() {
                    resource.post_error(
                        wp_color_representation_manager_v1::Error::SurfaceExists,
                        "the surface has a color representation object already",
                    );
                    return;
                }
                let object = data_init.init(
                    id,
                    SurfaceObject {
                        surface: surface.downgrade(),
                    },
                );
                compositor::with_states(&surface, |states| Slot::set(states, Some(&object)));
            }
            wp_color_representation_manager_v1::Request::Destroy => {}
            _ => unreachable!("wp_color_representation_manager_v1 has no other request"),
        }
    }
}

impl<D> Dispatch2<WpColorRepresentationSurfaceV1, D> for SurfaceObject
where
    D: 'static,
{
    fn request(
        &self,
        _state: &mut D,
        _client: &Client,
        resource: &WpColorRepresentationSurfaceV1,
        request: wp_color_representation_surface_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        use wp_color_representation_surface_v1::{Error, Request};

        if matches!(request, Request::Destroy) {
            return;
        }
        let Ok(surface) = self.surface.upgrade() else {
            resource.post_error(Error::Inert, "the surface is gone");
            return;
        };
        let setting = match request {
            Request::SetAlphaMode { alpha_mode } => advertisement::alpha_mode(alpha_mode)
                .map(Setting::AlphaMode)
                .ok_or((Error::AlphaMode, "the alpha mode is not supported")),
            Request::SetCoefficientsAndRange {
                coefficients,
                range,
            } => advertisement::coefficients_and_range(coefficients, range)
                .map(Setting::Ycbcr)
                .ok_or((
                    Error::Coefficients,
                    "the coefficients and range are not supported",
                )),
            Request::SetChromaLocation { chroma_location } => {
                advertisement::chroma_location(chroma_location)
                    .map(Setting::ChromaLocation)
                    .ok_or((Error::ChromaLocation, "the chroma location is not valid"))
            }
            _ => unreachable!("wp_color_representation_surface_v1 has no other request"),
        };
        match setting {
            Ok(setting) => compositor::with_states(&surface, |states| {
                setting.apply(states.cached_state.get::<ColorRepresentation>().pending());
            }),
            Err((error, message)) => resource.post_error(error, message),
        }
    }

    fn destroyed(
        &self,
        _state: &mut D,
        _client: ClientId,
        _resource: &WpColorRepresentationSurfaceV1,
    ) {
        // Unsetting is double-buffered (CR:152-160): the next commit shows no metadata.
        if let Ok(surface) = self.surface.upgrade() {
            compositor::with_states(&surface, |states| {
                Slot::set(states, None);
                *states.cached_state.get::<ColorRepresentation>().pending() =
                    ColorRepresentation::default();
            });
        }
    }
}

/// The commit's `pixel_format` check (CR:387-394, :419-424): before a commit of `surface`
/// applies, `contents` is the family of the pixel format of what it will show — the buffer
/// the commit attaches, else the one it shows already — and none when it will show nothing
/// (a null attach, or none yet; m5b-tables 2.5's contents): then nothing is checked. Values
/// that do not fit end the client with the error on the surface's object; the error is
/// returned too.
pub(crate) fn verify_commit(
    surface: &WlSurface,
    contents: Option<PixelFamily>,
) -> Result<(), Incompatibility> {
    let Some(family) = contents else {
        return Ok(());
    };
    let (object, pending) = compositor::with_states(surface, |states| {
        let pending = *states.cached_state.get::<ColorRepresentation>().pending();
        (Slot::object(states), pending)
    });
    let fits = pending.fits(family);
    if let (Err(why), Some(object)) = (fits, object) {
        object.post_error(
            wp_color_representation_surface_v1::Error::PixelFormat,
            why.to_string(),
        );
    }
    fits
}

#[cfg(test)]
mod tests;
