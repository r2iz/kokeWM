// SPDX-License-Identifier: GPL-3.0-or-later
//! A surface's color object and its feedback (m5b-plan 4.2; m5b-tables 2.2): the image
//! description a surface is set to is double-buffered state of the wl_surface (Smithay's
//! cache), so it applies with the commit Smithay applies, past every blocker and with a
//! synchronized subsurface's parent; the set copies the description's record, so destroying
//! the description object after it changes nothing (CM:768-770), and destroying the color
//! object unsets it for the next commit (CM:716-717). Once a surface has had a color
//! object, each commit it applies is told to the handler (`color_committed`).
//!
//! A feedback object asks for the surface's preferred description; the handler tells it
//! when that changes (`preferred_changed`, `preferred_changed2`). Both objects are inert
//! once their wl_surface is gone.

use std::sync::atomic::{AtomicBool, Ordering};

use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, New, Resource, WEnum, Weak,
};
use smithay::wayland::Dispatch2;
use smithay::wayland::compositor::{Cacheable, add_post_commit_hook, with_states};
use wayland_protocols::wp::color_management::v1::server::{
    wp_color_management_surface_feedback_v1::{self, WpColorManagementSurfaceFeedbackV1},
    wp_color_management_surface_v1::{self, WpColorManagementSurfaceV1},
    wp_color_manager_v1::{self, WpColorManagerV1},
    wp_image_description_v1::WpImageDescriptionV1,
};

use super::advertisement::Advertisement;
use super::description::{self, ImageDescriptionData, Outcome};
use super::{ColorManagementHandler, ColorSupport};

/// The image description a surface is set to (`None`: unset), double-buffered.
struct SurfaceDescription<R>(Option<R>);

impl<R> Default for SurfaceDescription<R> {
    fn default() -> Self {
        Self(None)
    }
}

impl<R: Clone + Send + 'static> Cacheable for SurfaceDescription<R> {
    fn commit(&mut self, _dh: &DisplayHandle) -> Self {
        Self(self.0.clone())
    }

    fn merge_into(self, into: &mut Self, _dh: &DisplayHandle) {
        *into = self;
    }
}

/// In a wl_surface's data map: whether it has a color object now, and whether its commits
/// are told to the handler (from its first color object on).
#[derive(Default)]
struct ColorSlot {
    exists: AtomicBool,
    followed: AtomicBool,
}

/// The description `surface` applied with its latest commit, if it is set to one: what the
/// compositor shows its content as. `None` also for a surface that never had a color object.
pub(crate) fn applied_description<R: Clone + Send + 'static>(surface: &WlSurface) -> Option<R> {
    with_states(surface, |states| {
        states
            .cached_state
            .get::<SurfaceDescription<R>>()
            .current()
            .0
            .clone()
    })
}

/// Sets `surface`'s pending description to `description`.
fn set_pending<R: Clone + Send + 'static>(surface: &WlSurface, description: Option<R>) {
    with_states(surface, |states| {
        states
            .cached_state
            .get::<SurfaceDescription<R>>()
            .pending()
            .0 = description;
    });
}

/// The data of a surface's color object.
#[derive(Debug)]
pub(crate) struct ColorSurface {
    surface: Weak<WlSurface>,
    support: ColorSupport,
}

/// The data of a surface's feedback object.
#[derive(Debug)]
pub(crate) struct Feedback {
    surface: Weak<WlSurface>,
}

/// Makes `id`, the color object of `surface`, unless it has one: `surface_exists`. From
/// the first one on, the surface's commits are told to `state`.
pub(super) fn get_surface<D>(
    _state: &mut D,
    manager: &WpColorManagerV1,
    id: New<WpColorManagementSurfaceV1>,
    surface: &WlSurface,
    support: ColorSupport,
    data_init: &mut DataInit<'_, D>,
) where
    D: ColorManagementHandler + Dispatch<WpColorManagementSurfaceV1, ColorSurface>,
{
    let follow = with_states(surface, |states| {
        states
            .data_map
            .insert_if_missing_threadsafe(ColorSlot::default);
        let slot = states.data_map.get::<ColorSlot>().expect("just inserted");
        if slot.exists.swap(true, Ordering::Relaxed) {
            return None;
        }
        Some(!slot.followed.swap(true, Ordering::Relaxed))
    });
    let Some(follow) = follow else {
        manager.post_error(
            wp_color_manager_v1::Error::SurfaceExists,
            "the surface has a color management surface",
        );
        return;
    };
    if follow {
        add_post_commit_hook::<D, _>(surface, |state, _, surface| state.color_committed(surface));
    }
    data_init.init(
        id,
        ColorSurface {
            surface: surface.downgrade(),
            support,
        },
    );
}

/// Makes `id`, a feedback object of `surface`, and tells `state`.
pub(super) fn get_feedback<D>(
    state: &mut D,
    id: New<WpColorManagementSurfaceFeedbackV1>,
    surface: &WlSurface,
    data_init: &mut DataInit<'_, D>,
) where
    D: ColorManagementHandler + Dispatch<WpColorManagementSurfaceFeedbackV1, Feedback>,
{
    let feedback = data_init.init(
        id,
        Feedback {
            surface: surface.downgrade(),
        },
    );
    state.color_feedback_created(surface, &feedback);
}

impl<D> Dispatch2<WpColorManagementSurfaceV1, D> for ColorSurface
where
    D: ColorManagementHandler,
{
    fn request(
        &self,
        _state: &mut D,
        _client: &Client,
        resource: &WpColorManagementSurfaceV1,
        request: wp_color_management_surface_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
        use wp_color_management_surface_v1::{Error, Request};
        if matches!(request, Request::Destroy) {
            return;
        }
        let Ok(surface) = self.surface.upgrade() else {
            resource.post_error(Error::Inert, "the wl_surface is gone");
            return;
        };
        match request {
            Request::SetImageDescription {
                image_description,
                render_intent,
            } => {
                let Some(record) = ready_record::<D>(&image_description) else {
                    resource.post_error(
                        Error::ImageDescription,
                        "the image description is not ready",
                    );
                    return;
                };
                let offers = Advertisement::new(self.support, resource.version());
                if !matches!(render_intent, WEnum::Value(intent) if offers.offers_intent(intent)) {
                    resource.post_error(
                        Error::RenderIntent,
                        format!("the render intent {render_intent:?} is not offered"),
                    );
                    return;
                }
                set_pending(&surface, Some(record));
            }
            Request::UnsetImageDescription => set_pending::<D::Record>(&surface, None),
            _ => unreachable!("wp_color_management_surface_v1 has no other request"),
        }
    }

    fn destroyed(&self, _state: &mut D, _client: ClientId, _resource: &WpColorManagementSurfaceV1) {
        let Ok(surface) = self.surface.upgrade() else {
            return;
        };
        set_pending::<D::Record>(&surface, None);
        with_states(&surface, |states| {
            if let Some(slot) = states.data_map.get::<ColorSlot>() {
                slot.exists.store(false, Ordering::Relaxed);
            }
        });
    }
}

/// The record of `description`, if it is ready.
fn ready_record<D: ColorManagementHandler>(
    description: &WpImageDescriptionV1,
) -> Option<D::Record> {
    description
        .data::<ImageDescriptionData<D::Record>>()?
        .ready_record()
        .cloned()
}

impl<D> Dispatch2<WpColorManagementSurfaceFeedbackV1, D> for Feedback
where
    D: ColorManagementHandler + Dispatch<WpImageDescriptionV1, ImageDescriptionData<D::Record>>,
{
    fn request(
        &self,
        state: &mut D,
        client: &Client,
        resource: &WpColorManagementSurfaceFeedbackV1,
        request: wp_color_management_surface_feedback_v1::Request,
        handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        use wp_color_management_surface_feedback_v1::{Error, Request};
        let image_description = match request {
            // kokeWM's descriptions are all parametric: both requests are one.
            Request::GetPreferred { image_description }
            | Request::GetPreferredParametric { image_description } => image_description,
            Request::Destroy => return,
            _ => unreachable!("wp_color_management_surface_feedback_v1 has no other request"),
        };
        let Ok(surface) = self.surface.upgrade() else {
            resource.post_error(Error::Inert, "the wl_surface is gone");
            return;
        };
        let version = resource.version();
        description::make(
            state,
            client,
            handle,
            data_init,
            image_description,
            |state| Outcome::told(state.preferred_description(&surface), version),
        );
    }

    fn destroyed(
        &self,
        state: &mut D,
        _client: ClientId,
        resource: &WpColorManagementSurfaceFeedbackV1,
    ) {
        state.color_feedback_destroyed(resource);
    }
}
