// SPDX-License-Identifier: GPL-3.0-or-later
//! color-management-v1 as kokeWM serves it (m5b-plan 4.1–4.4; ADR-029 decisions 13–19 and
//! 20): a client learns what the compositor can show, describes what its surfaces hold, and
//! asks what a surface's output would rather have. Smithay has no implementation.
//!
//! The global `wp_color_manager_v1` is offered at version 3 to every client, sandboxed ones
//! too: it hands out no privileged information. A manager is told on bind what its version
//! is offered ([`advertisement`]: the XML decides which values a version may be offered,
//! kokeWM's [`ColorSupport`] which of those it can show). A request that needs a feature
//! the manager was not offered is the `unsupported_feature` error; a request newer than the
//! manager's version never reaches here (wayland-backend refuses it with
//! `wl_display.invalid_method`).
//!
//! This module speaks the protocol: the wire's values to koke-color's ([`wire`]), the
//! parametric creator's checks and errors (`creator`), the image description objects'
//! `ready` or `failed` and their information (`description`), a surface's double-buffered
//! description and its feedback (`surface`), and an output's description and its changes
//! (`output`: `image_description_changed`, then one `wl_output.done`, through
//! [`description_changed`]). What the descriptions mean to the compositor is the
//! [`ColorManagementHandler`]'s: the ledger of records and their identities, the budgets of
//! each client, the descriptions of the outputs and the objects that follow them, a
//! surface's preferred description and what follows a surface's applied description.

mod advertisement;
mod creator;
mod description;
mod output;
mod surface;
mod wire;

use std::any::Any;

use koke_color::{ImageDescription, ParametricParams};
use smithay::reexports::wayland_server::backend::{ClientId, GlobalId};
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::wayland::{Dispatch2, GlobalDispatch2};
use wayland_protocols::wp::color_management::v1::server::{
    wp_color_management_output_v1::WpColorManagementOutputV1,
    wp_color_management_surface_feedback_v1::WpColorManagementSurfaceFeedbackV1,
    wp_color_management_surface_v1::WpColorManagementSurfaceV1,
    wp_color_manager_v1::{self, Feature, WpColorManagerV1},
    wp_image_description_creator_params_v1::WpImageDescriptionCreatorParamsV1,
    wp_image_description_info_v1::WpImageDescriptionInfoV1,
    wp_image_description_v1::{Cause, WpImageDescriptionV1},
};

pub(crate) use advertisement::ColorSupport;
use advertisement::{Advertisement, VERSION};
use creator::ParamsCreator;
pub(crate) use description::{ImageDescriptionData, end_information, tell_preferred_changed};
use description::{Information, Outcome};
use output::ColorOutput;
pub(crate) use output::description_changed;
pub(crate) use surface::applied_description;
use surface::{ColorSurface, Feedback};

/// A record of the compositor's image-description ledger: what a ready description refers
/// to (CM:1517-1525).
pub(crate) trait DescriptionRecord: Clone + Send + Sync + 'static {
    /// The description the record holds.
    fn description(&self) -> &ImageDescription;

    /// The record's 64-bit identity (`ready2`, `preferred_changed2`): not 0, never used
    /// for another record.
    fn wide_identity(&self) -> u64;
}

/// What a request spends of its client's budget (ADR-029 decision 15).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Spend {
    /// An image description object, ready or failed.
    Description,
    /// A parametric creator, until its `create` or its client's going (there is no destroy).
    Creator,
}

/// What a client's object holds of its budget, given back when the object goes.
pub(crate) struct Reservation(
    #[expect(dead_code, reason = "held for its Drop")] Box<dyn Any + Send + Sync>,
);

impl Reservation {
    /// A reservation that gives back what `held` holds when it drops.
    pub(crate) fn new(held: impl Any + Send + Sync) -> Self {
        Self(Box::new(held))
    }
}

impl std::fmt::Debug for Reservation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Reservation")
    }
}

/// The ledger holds as many records as it may: a new one fails `operating_system`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the ledger of image descriptions is full")]
pub(crate) struct LedgerFull;

/// What the compositor does for color-management-v1.
pub(crate) trait ColorManagementHandler: Sized + 'static {
    /// A record of the compositor's ledger.
    type Record: DescriptionRecord;

    /// Reserves `spend` of `client`'s budget for an object about to be made; `None` when
    /// the budget is spent (the client is then ended with `no_memory`).
    fn reserve_color(&mut self, client: &ClientId, spend: Spend) -> Option<Reservation>;

    /// A parametric creator of `client` went without its `create`, having set `set`: its
    /// client went (the interface has no destroy; `create` is its destructor).
    fn creator_left_unfinished(&mut self, client: &ClientId, set: &ParametricParams);

    /// The record of `description` for `client`: a live record of an equal description, or
    /// a new one; [`LedgerFull`] when no new one fits.
    fn record_description(
        &mut self,
        client: &ClientId,
        description: ImageDescription,
    ) -> Result<Self::Record, LedgerFull>;

    /// The 32-bit identity of `record` (`ready`, `preferred_changed`), given it the first
    /// time a version-1 object is told of it.
    fn narrow_identity(&mut self, record: &Self::Record) -> u32;

    /// The record of `output`'s description now; `None` if the output is gone.
    fn output_description(&mut self, output: &WlOutput) -> Option<Self::Record>;

    /// `object`, made of `output` (a client's `wl_output`), is to be told from now on when
    /// that output's description changes ([`description_changed`]). Not called for an
    /// object whose output is gone already (it is inert).
    fn follow_output_color(&mut self, output: &WlOutput, object: &WpColorManagementOutputV1);

    /// `object` went (destroyed, or its client disconnected): it is told nothing more.
    fn color_output_destroyed(&mut self, object: &WpColorManagementOutputV1);

    /// The record of `surface`'s preferred description now.
    fn preferred_description(&mut self, surface: &WlSurface) -> Self::Record;

    /// `feedback` of `surface` was made: it is to be told when the preferred description
    /// changes.
    fn color_feedback_created(
        &mut self,
        surface: &WlSurface,
        feedback: &WpColorManagementSurfaceFeedbackV1,
    );

    /// `feedback` went.
    fn color_feedback_destroyed(&mut self, feedback: &WpColorManagementSurfaceFeedbackV1);

    /// `surface`, which has had a color object, applied a commit: its description is
    /// [`applied_description`]'s now.
    fn color_committed(&mut self, surface: &WlSurface);

    /// `info` was told its description's parameters: it is to be ended
    /// ([`end_information`]) once the request that made it has returned.
    fn information_told(&mut self, info: WpImageDescriptionInfoV1);
}

/// Creates the `wp_color_manager_v1` global on `display`, for every client, offering what
/// `support` allows.
pub(crate) fn create_global<D>(display: &DisplayHandle, support: ColorSupport) -> GlobalId
where
    D: GlobalDispatch<WpColorManagerV1, ManagerGlobal> + 'static,
{
    display.create_global::<D, WpColorManagerV1, _>(VERSION, ManagerGlobal { support })
}

/// The data of the global.
#[derive(Debug)]
pub(crate) struct ManagerGlobal {
    support: ColorSupport,
}

/// The data of a bound manager.
#[derive(Debug)]
pub(crate) struct Manager {
    support: ColorSupport,
}

impl Manager {
    /// What `manager` (this data's object) was offered.
    fn advertisement(&self, manager: &WpColorManagerV1) -> Advertisement {
        Advertisement::new(self.support, manager.version())
    }
}

impl<D> GlobalDispatch2<WpColorManagerV1, D> for ManagerGlobal
where
    D: Dispatch<WpColorManagerV1, Manager> + 'static,
{
    fn bind(
        &self,
        _state: &mut D,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<WpColorManagerV1>,
        data_init: &mut DataInit<'_, D>,
    ) {
        let manager = data_init.init(
            resource,
            Manager {
                support: self.support,
            },
        );
        Advertisement::new(self.support, manager.version()).send(&manager);
    }
}

/// The feature `request` needs the manager to have been offered, if any.
fn needed_feature(request: &wp_color_manager_v1::Request) -> Option<Feature> {
    match request {
        wp_color_manager_v1::Request::CreateIccCreator { .. } => Some(Feature::IccV2V4),
        wp_color_manager_v1::Request::CreateParametricCreator { .. } => Some(Feature::Parametric),
        wp_color_manager_v1::Request::CreateWindowsScrgb { .. } => Some(Feature::WindowsScrgb),
        wp_color_manager_v1::Request::CreateWindowsBt2100 { .. } => Some(Feature::WindowsBt2100),
        _ => None,
    }
}

/// Ends `client` with `wl_display.error(no_memory)`: a request would make an object beyond
/// its budget (ADR-029 decision 15). The last resort: WARN.
fn no_memory(client: &Client, handle: &DisplayHandle, what: &str) {
    let message = format!("too many {what}");
    tracing::warn!(client = ?client.id(), "color: {message}; the client is ended (no_memory)");
    crate::protocols::no_memory::end_client(handle, &client.id(), message);
}

impl<D> Dispatch2<WpColorManagerV1, D> for Manager
where
    D: ColorManagementHandler
        + Dispatch<WpColorManagementOutputV1, ColorOutput>
        + Dispatch<WpColorManagementSurfaceV1, ColorSurface>
        + Dispatch<WpColorManagementSurfaceFeedbackV1, Feedback>
        + Dispatch<WpImageDescriptionCreatorParamsV1, ParamsCreator>
        + Dispatch<WpImageDescriptionV1, ImageDescriptionData<D::Record>>
        + Dispatch<WpImageDescriptionInfoV1, Information>,
{
    fn request(
        &self,
        state: &mut D,
        client: &Client,
        resource: &WpColorManagerV1,
        request: wp_color_manager_v1::Request,
        handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        if let Some(feature) = needed_feature(&request)
            && !self.advertisement(resource).offers_feature(feature)
        {
            resource.post_error(
                wp_color_manager_v1::Error::UnsupportedFeature,
                format!("the feature {feature:?} is not supported"),
            );
            return;
        }
        match request {
            wp_color_manager_v1::Request::GetOutput { id, output } => {
                output::get_output(state, data_init, id, output);
            }
            wp_color_manager_v1::Request::GetSurface { id, surface } => {
                surface::get_surface(state, resource, id, &surface, self.support, data_init);
            }
            wp_color_manager_v1::Request::GetSurfaceFeedback { id, surface } => {
                surface::get_feedback(state, id, &surface, data_init);
            }
            wp_color_manager_v1::Request::CreateParametricCreator { obj } => {
                let Some(reservation) = state.reserve_color(&client.id(), Spend::Creator) else {
                    no_memory(client, handle, "image description creators");
                    return;
                };
                data_init.init(obj, ParamsCreator::new(self.support, reservation));
            }
            wp_color_manager_v1::Request::CreateWindowsScrgb { image_description } => {
                description::make(
                    state,
                    client,
                    handle,
                    data_init,
                    image_description,
                    |state| {
                        Outcome::record(state, client, ImageDescription::windows_scrgb(), false)
                    },
                );
            }
            wp_color_manager_v1::Request::CreateWindowsBt2100 { image_description } => {
                description::make(
                    state,
                    client,
                    handle,
                    data_init,
                    image_description,
                    |state| {
                        Outcome::record(state, client, ImageDescription::windows_bt2100(), false)
                    },
                );
            }
            // No protocol kokeWM serves makes a reference (m5b-tables 1.3).
            wp_color_manager_v1::Request::GetImageDescription {
                image_description, ..
            } => {
                description::make(state, client, handle, data_init, image_description, |_| {
                    Outcome::Failed(Cause::Unsupported, "no reference is known".to_owned())
                });
            }
            // kokeWM serves no ICC profile (ADR-029 decision 14): it offers no icc_v2_v4.
            wp_color_manager_v1::Request::CreateIccCreator { .. } => resource.post_error(
                wp_color_manager_v1::Error::UnsupportedFeature,
                "ICC profiles are not supported",
            ),
            wp_color_manager_v1::Request::Destroy => {}
            _ => unreachable!("wp_color_manager_v1 has no other request"),
        }
    }
}
