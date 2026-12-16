// SPDX-License-Identifier: GPL-3.0-or-later
//! Y0c (m5b-plan 4.7, throwaway): a wp_color_manager_v1 global that only advertises. It is
//! created when `KOKEWM_Y0C_CM` names a file; each bind reads the file again and sends the
//! listed intents, features, named transfer functions and named primaries, then `done`.
//! Every object a client creates through it is inert: its requests are dropped and it sends
//! nothing (no image description becomes ready).
//!
//! The file: one line each, `version N` (read once, at the global's creation), `intents`,
//! `features`, `tf` and `primaries`, each followed by the protocol's numeric values.

use smithay::reexports::wayland_server::{Client, DataInit, Dispatch, DisplayHandle, New, Resource};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use wayland_protocols::wp::color_management::v1::server::{
    wp_color_management_output_v1::{self, WpColorManagementOutputV1},
    wp_color_management_surface_feedback_v1::{self, WpColorManagementSurfaceFeedbackV1},
    wp_color_management_surface_v1::{self, WpColorManagementSurfaceV1},
    wp_color_manager_v1::{self, WpColorManagerV1},
    wp_image_description_creator_icc_v1::{self, WpImageDescriptionCreatorIccV1},
    wp_image_description_creator_params_v1::{self, WpImageDescriptionCreatorParamsV1},
    wp_image_description_info_v1::WpImageDescriptionInfoV1,
    wp_image_description_v1::{self, WpImageDescriptionV1},
};

/// The global's data: the file to read at each bind.
#[derive(Debug)]
pub(crate) struct Y0cGlobal {
    path: std::path::PathBuf,
}

/// The data of every object of the fake manager.
#[derive(Debug, Default)]
pub(crate) struct Inert;

#[derive(Debug, Default)]
struct Advert {
    version: u32,
    intents: Vec<u32>,
    features: Vec<u32>,
    tf: Vec<u32>,
    primaries: Vec<u32>,
}

fn read(path: &std::path::Path) -> Advert {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut advert = Advert {
        version: 1,
        ..Advert::default()
    };
    for line in text.lines() {
        let mut words = line.split_whitespace();
        let Some(key) = words.next() else { continue };
        let values: Vec<u32> = words.filter_map(|w| w.parse().ok()).collect();
        match key {
            "version" => advert.version = values.first().copied().unwrap_or(1),
            "intents" => advert.intents = values,
            "features" => advert.features = values,
            "tf" => advert.tf = values,
            "primaries" => advert.primaries = values,
            _ => {}
        }
    }
    advert
}

/// Creates the global if `KOKEWM_Y0C_CM` names a file.
pub(crate) fn create_global_from_env<D>(display: &DisplayHandle)
where
    D: smithay::reexports::wayland_server::GlobalDispatch<WpColorManagerV1, Y0cGlobal> + 'static,
{
    let Some(path) = std::env::var_os("KOKEWM_Y0C_CM") else {
        return;
    };
    let path = std::path::PathBuf::from(path);
    let version = read(&path).version.clamp(1, 3);
    tracing::warn!(?path, version, "Y0c: the fake wp_color_manager_v1 advertises");
    let _ = display.create_global::<D, WpColorManagerV1, _>(version, Y0cGlobal { path });
}

impl<D> GlobalDispatch2<WpColorManagerV1, D> for Y0cGlobal
where
    D: Dispatch<WpColorManagerV1, Inert> + 'static,
{
    fn bind(
        &self,
        _state: &mut D,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<WpColorManagerV1>,
        data_init: &mut DataInit<'_, D>,
    ) {
        let manager = data_init.init(resource, Inert);
        let advert = read(&self.path);
        tracing::warn!(?advert, version = manager.version(), "Y0c: a client bound the manager");
        for v in advert.intents {
            manager.supported_intent(wp_color_manager_v1::RenderIntent::try_from(v).expect("intent"));
        }
        for v in advert.features {
            manager.supported_feature(wp_color_manager_v1::Feature::try_from(v).expect("feature"));
        }
        for v in advert.tf {
            manager.supported_tf_named(
                wp_color_manager_v1::TransferFunction::try_from(v).expect("tf"),
            );
        }
        for v in advert.primaries {
            manager.supported_primaries_named(
                wp_color_manager_v1::Primaries::try_from(v).expect("primaries"),
            );
        }
        manager.done();
    }
}

impl<D> Dispatch2<WpColorManagerV1, D> for Inert
where
    D: Dispatch<WpColorManagementOutputV1, Inert>
        + Dispatch<WpColorManagementSurfaceV1, Inert>
        + Dispatch<WpColorManagementSurfaceFeedbackV1, Inert>
        + Dispatch<WpImageDescriptionCreatorIccV1, Inert>
        + Dispatch<WpImageDescriptionCreatorParamsV1, Inert>
        + Dispatch<WpImageDescriptionV1, Inert>
        + 'static,
{
    fn request(
        &self,
        _state: &mut D,
        _client: &Client,
        _resource: &WpColorManagerV1,
        request: wp_color_manager_v1::Request,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        tracing::warn!(?request, "Y0c: manager request");
        match request {
            wp_color_manager_v1::Request::GetOutput { id, .. } => {
                data_init.init(id, Inert);
            }
            wp_color_manager_v1::Request::GetSurface { id, .. } => {
                data_init.init(id, Inert);
            }
            wp_color_manager_v1::Request::GetSurfaceFeedback { id, .. } => {
                data_init.init(id, Inert);
            }
            wp_color_manager_v1::Request::CreateIccCreator { obj } => {
                data_init.init(obj, Inert);
            }
            wp_color_manager_v1::Request::CreateParametricCreator { obj } => {
                data_init.init(obj, Inert);
            }
            wp_color_manager_v1::Request::CreateWindowsScrgb { image_description } => {
                data_init.init(image_description, Inert);
            }
            wp_color_manager_v1::Request::GetImageDescription {
                image_description, ..
            } => {
                data_init.init(image_description, Inert);
            }
            wp_color_manager_v1::Request::CreateWindowsBt2100 {
                image_description, ..
            } => {
                data_init.init(image_description, Inert);
            }
            _ => {}
        }
    }
}

macro_rules! inert_leaf {
    ($iface:ty, $req:ty, $($bound:tt)*) => {
        impl<D> Dispatch2<$iface, D> for Inert
        where
            D: $($bound)* 'static,
        {
            fn request(
                &self,
                _state: &mut D,
                _client: &Client,
                _resource: &$iface,
                request: $req,
                _handle: &DisplayHandle,
                data_init: &mut DataInit<'_, D>,
            ) {
                tracing::warn!(?request, "Y0c: request");
                request.init_children(data_init);
            }
        }
    };
}

trait Children<D> {
    fn init_children(self, data_init: &mut DataInit<'_, D>);
}

impl<D> Children<D> for wp_color_management_output_v1::Request
where
    D: Dispatch<WpImageDescriptionV1, Inert> + 'static,
{
    fn init_children(self, data_init: &mut DataInit<'_, D>) {
        if let Self::GetImageDescription { image_description } = self {
            data_init.init(image_description, Inert);
        }
    }
}

impl<D> Children<D> for wp_color_management_surface_v1::Request {
    fn init_children(self, _data_init: &mut DataInit<'_, D>) {}
}

impl<D> Children<D> for wp_color_management_surface_feedback_v1::Request
where
    D: Dispatch<WpImageDescriptionV1, Inert> + 'static,
{
    fn init_children(self, data_init: &mut DataInit<'_, D>) {
        match self {
            Self::GetPreferred { image_description }
            | Self::GetPreferredParametric { image_description } => {
                data_init.init(image_description, Inert);
            }
            _ => {}
        }
    }
}

impl<D> Children<D> for wp_image_description_creator_icc_v1::Request
where
    D: Dispatch<WpImageDescriptionV1, Inert> + 'static,
{
    fn init_children(self, data_init: &mut DataInit<'_, D>) {
        if let Self::Create { image_description } = self {
            data_init.init(image_description, Inert);
        }
    }
}

impl<D> Children<D> for wp_image_description_creator_params_v1::Request
where
    D: Dispatch<WpImageDescriptionV1, Inert> + 'static,
{
    fn init_children(self, data_init: &mut DataInit<'_, D>) {
        if let Self::Create { image_description } = self {
            data_init.init(image_description, Inert);
        }
    }
}

impl<D> Children<D> for wp_image_description_v1::Request
where
    D: Dispatch<WpImageDescriptionInfoV1, Inert> + 'static,
{
    fn init_children(self, data_init: &mut DataInit<'_, D>) {
        if let Self::GetInformation { information } = self {
            data_init.init(information, Inert);
        }
    }
}

inert_leaf!(WpColorManagementOutputV1, wp_color_management_output_v1::Request, Dispatch<WpImageDescriptionV1, Inert> +);
inert_leaf!(WpColorManagementSurfaceV1, wp_color_management_surface_v1::Request,);
inert_leaf!(
    WpColorManagementSurfaceFeedbackV1,
    wp_color_management_surface_feedback_v1::Request,
    Dispatch<WpImageDescriptionV1, Inert> +
);
inert_leaf!(WpImageDescriptionCreatorIccV1, wp_image_description_creator_icc_v1::Request, Dispatch<WpImageDescriptionV1, Inert> +);
inert_leaf!(
    WpImageDescriptionCreatorParamsV1,
    wp_image_description_creator_params_v1::Request,
    Dispatch<WpImageDescriptionV1, Inert> +
);
inert_leaf!(WpImageDescriptionV1, wp_image_description_v1::Request, Dispatch<WpImageDescriptionInfoV1, Inert> +);

impl<D> Dispatch2<WpImageDescriptionInfoV1, D> for Inert
where
    D: 'static,
{
    fn request(
        &self,
        _state: &mut D,
        _client: &Client,
        _resource: &WpImageDescriptionInfoV1,
        _request: wayland_protocols::wp::color_management::v1::server::wp_image_description_info_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
    }
}
