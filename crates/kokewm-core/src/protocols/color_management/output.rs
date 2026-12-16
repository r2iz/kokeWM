// SPDX-License-Identifier: GPL-3.0-or-later
//! An output's color object (m5b-plan 4.3; CM:630-700): its `get_image_description` is the
//! description the handler gives the output now, ready and telling its information; once the
//! output is gone (its wl_output names no output of the compositor), it fails `no_output`.
//! An object follows its output's description from `get_output` until it goes (destroyed,
//! or its client disconnected): when that changes, it is told `image_description_changed`,
//! and each `wl_output` of the objects told then gets one `wl_output.done`
//! ([`description_changed`], CM:652-660). An image description object keeps the record it
//! was made with.

use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, New, Resource,
};
use smithay::wayland::Dispatch2;
use wayland_protocols::wp::color_management::v1::server::{
    wp_color_management_output_v1::{self, WpColorManagementOutputV1},
    wp_image_description_v1::{Cause, WpImageDescriptionV1},
};

use super::ColorManagementHandler;
use super::description::{self, ImageDescriptionData, Outcome};

/// The data of an output's color object: the client's wl_output it was made for (the
/// client destroying it changes nothing: CM:639-642).
#[derive(Debug)]
pub(crate) struct ColorOutput {
    output: WlOutput,
}

/// `get_output`: makes `id` of `output`, which follows its output's description unless the
/// output is gone already (it is inert from the start).
pub(super) fn get_output<D>(
    state: &mut D,
    data_init: &mut DataInit<'_, D>,
    id: New<WpColorManagementOutputV1>,
    output: WlOutput,
) where
    D: ColorManagementHandler + Dispatch<WpColorManagementOutputV1, ColorOutput>,
{
    let object = data_init.init(
        id,
        ColorOutput {
            output: output.clone(),
        },
    );
    if state.output_description(&output).is_some() {
        state.follow_output_color(&output, &object);
    }
}

/// Tells `objects` (of one output) that its image description changed, then sends one
/// `wl_output.done` to each `wl_output` they were made of (CM:652-660). Dead objects and
/// `wl_output`s are passed over.
pub(crate) fn description_changed<'a>(
    objects: impl IntoIterator<Item = &'a WpColorManagementOutputV1>,
) {
    let mut outputs: Vec<WlOutput> = Vec::new();
    for object in objects {
        if !object.is_alive() {
            continue;
        }
        object.image_description_changed();
        let Some(data) = object.data::<ColorOutput>() else {
            continue;
        };
        if !outputs.contains(&data.output) {
            outputs.push(data.output.clone());
        }
    }
    for output in outputs {
        // wl_output.done is of version 2 and up.
        if output.is_alive() && output.version() >= 2 {
            output.done();
        }
    }
}

impl<D> Dispatch2<WpColorManagementOutputV1, D> for ColorOutput
where
    D: ColorManagementHandler + Dispatch<WpImageDescriptionV1, ImageDescriptionData<D::Record>>,
{
    fn request(
        &self,
        state: &mut D,
        client: &Client,
        resource: &WpColorManagementOutputV1,
        request: wp_color_management_output_v1::Request,
        handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            wp_color_management_output_v1::Request::GetImageDescription { image_description } => {
                let version = resource.version();
                description::make(
                    state,
                    client,
                    handle,
                    data_init,
                    image_description,
                    |state| match state.output_description(&self.output) {
                        Some(record) => Outcome::told(record, version),
                        None => Outcome::Failed(Cause::NoOutput, "the output is gone".to_owned()),
                    },
                );
            }
            wp_color_management_output_v1::Request::Destroy => {}
            _ => unreachable!("wp_color_management_output_v1 has no other request"),
        }
    }

    /// The object went (destroyed, or its client disconnected): it follows its output no
    /// more (CP-M5b-2 I3-02).
    fn destroyed(&self, state: &mut D, _client: ClientId, resource: &WpColorManagementOutputV1) {
        state.color_output_destroyed(resource);
    }
}
