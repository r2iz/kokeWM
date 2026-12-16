// SPDX-License-Identifier: GPL-3.0-or-later
//! The `wp_image_description_v1` objects (m5b-plan 4.3; m5b-tables 1.3–1.5, 2.2, 2.3): each
//! is ready with a record of the ledger, or failed, as the request that makes it is
//! handled, so a client never holds one that is neither. Ready, it tells its record's
//! identity with the events of its version (`ready` and 32 bits at version 1, `ready2` and
//! 64 from 2). It never changes. Only the descriptions of an output and the preferred ones
//! tell their information (`get_information`, CM:684, :846); a failed one is `not_ready`.
//! Every object holds a reservation of its client's budget until it goes.

use koke_color::{ImageDescription, Primaries, Tf};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, New, Resource,
};
use smithay::wayland::Dispatch2;
use wayland_protocols::wp::color_management::v1::server::{
    wp_color_management_surface_feedback_v1::WpColorManagementSurfaceFeedbackV1,
    wp_image_description_info_v1::{self, WpImageDescriptionInfoV1},
    wp_image_description_v1::{self, Cause, WpImageDescriptionV1},
};

use super::advertisement::IdentityEvents;
use super::wire::{wire_primaries, wire_tf};
use super::{ColorManagementHandler, DescriptionRecord, Reservation, Spend, no_memory};

/// The data of an image description object.
#[derive(Debug)]
pub(crate) struct ImageDescriptionData<R> {
    /// The record it refers to; `None` if it failed.
    record: Option<R>,
    /// It allows `get_information`.
    information: bool,
    _reservation: Reservation,
}

impl<R> ImageDescriptionData<R> {
    /// The record of the object, if it is ready.
    pub(super) fn ready_record(&self) -> Option<&R> {
        self.record.as_ref()
    }
}

/// What a request makes of an image description.
pub(super) enum Outcome<R> {
    /// It is ready with the record; it tells its information if `information`.
    Ready { record: R, information: bool },
    /// It failed, with the cause and a message for people.
    Failed(Cause, String),
}

impl<R: DescriptionRecord> Outcome<R> {
    /// `description` entered in `state`'s ledger for `client`, telling its information if
    /// `information`; `operating_system` if the ledger is full.
    pub(super) fn record<D: ColorManagementHandler<Record = R>>(
        state: &mut D,
        client: &Client,
        description: ImageDescription,
        information: bool,
    ) -> Self {
        match state.record_description(&client.id(), description) {
            Ok(record) => Self::Ready {
                record,
                information,
            },
            Err(full) => Self::Failed(Cause::OperatingSystem, full.to_string()),
        }
    }

    /// An output's or a preferred description, `record`, for an object of `version`
    /// (CM:690-694, :854-858): ready and telling its information, unless the version's
    /// events cannot tell it (`low_version`).
    pub(super) fn told(record: R, version: u32) -> Self {
        if version >= needed_version(record.description()) {
            Self::Ready {
                record,
                information: true,
            }
        } else {
            Self::Failed(
                Cause::LowVersion,
                "the interface's version cannot tell this image description".to_owned(),
            )
        }
    }
}

/// The version whose events can tell `description`: compound_power_2_4 is from 2.
fn needed_version(description: &ImageDescription) -> u32 {
    match description.tf() {
        Tf::CompoundPower24 => 2,
        Tf::Gamma22 | Tf::Srgb | Tf::Bt1886 | Tf::ExtLinear | Tf::St2084Pq => 1,
    }
}

/// Makes the image description `id` of `client`, if its budget has room (else ends it with
/// `no_memory`): what `outcome` gives, told at once.
pub(super) fn make<D>(
    state: &mut D,
    client: &Client,
    handle: &DisplayHandle,
    data_init: &mut DataInit<'_, D>,
    id: New<WpImageDescriptionV1>,
    outcome: impl FnOnce(&mut D) -> Outcome<D::Record>,
) where
    D: ColorManagementHandler + Dispatch<WpImageDescriptionV1, ImageDescriptionData<D::Record>>,
{
    let Some(reservation) = state.reserve_color(&client.id(), Spend::Description) else {
        no_memory(client, handle, "image descriptions");
        return;
    };
    match outcome(state) {
        Outcome::Ready {
            record,
            information,
        } => {
            let description = data_init.init(
                id,
                ImageDescriptionData {
                    record: Some(record.clone()),
                    information,
                    _reservation: reservation,
                },
            );
            match IdentityEvents::of(description.version()) {
                IdentityEvents::Narrow => description.ready(state.narrow_identity(&record)),
                IdentityEvents::Wide => {
                    let (hi, lo) = halves(record.wide_identity());
                    description.ready2(hi, lo);
                }
            }
        }
        Outcome::Failed(cause, message) => {
            let description = data_init.init(
                id,
                ImageDescriptionData {
                    record: None,
                    information: false,
                    _reservation: reservation,
                },
            );
            description.failed(cause, message);
        }
    }
}

/// The high and low halves of a 64-bit identity.
fn halves(identity: u64) -> (u32, u32) {
    ((identity >> 32) as u32, identity as u32)
}

/// Tells `feedback` that its surface's preferred description is `record` now, with the
/// event of its version.
pub(crate) fn tell_preferred_changed<D: ColorManagementHandler>(
    state: &mut D,
    feedback: &WpColorManagementSurfaceFeedbackV1,
    record: &D::Record,
) {
    match IdentityEvents::of(feedback.version()) {
        IdentityEvents::Narrow => feedback.preferred_changed(state.narrow_identity(record)),
        IdentityEvents::Wide => {
            let (hi, lo) = halves(record.wide_identity());
            feedback.preferred_changed2(hi, lo);
        }
    }
}

/// The data of an information object: it has no request.
#[derive(Debug)]
pub(crate) struct Information;

impl<D> Dispatch2<WpImageDescriptionInfoV1, D> for Information {
    fn request(
        &self,
        _state: &mut D,
        _client: &Client,
        _resource: &WpImageDescriptionInfoV1,
        _request: wp_image_description_info_v1::Request,
        _handle: &DisplayHandle,
        _data_init: &mut DataInit<'_, D>,
    ) {
    }
}

/// An xy × 1M, as the wire carries it.
fn micro(v: f64) -> i32 {
    (v * 1e6).round() as i32
}

/// The xy of `primaries` × 1M: red, green, blue, white.
fn wire_xy(primaries: &Primaries) -> [i32; 8] {
    let [r, g, b, w] = [
        primaries.red(),
        primaries.green(),
        primaries.blue(),
        primaries.white(),
    ];
    [r[0], r[1], g[0], g[1], b[0], b[1], w[0], w[1]].map(micro)
}

/// A minimum luminance × 10000, as the wire carries it.
fn ten_thousandths(nits: f64) -> u32 {
    (nits * 1e4).round() as u32
}

/// A luminance in whole cd/m², as the wire carries it.
fn whole(nits: f64) -> u32 {
    nits.round() as u32
}

/// Tells `info` the parameters of `description` once each (CM:1552-1562; the target volume
/// is the mastering one when set, the primary one otherwise: CM:1290, :1349-1351). Its
/// `done` follows after the request that made it ([`end_information`]): the event destroys
/// the object, which wayland-backend still gives its data as the request returns.
fn send_information(info: &WpImageDescriptionInfoV1, description: &ImageDescription) {
    let [r_x, r_y, g_x, g_y, b_x, b_y, w_x, w_y] = wire_xy(&description.primaries());
    info.primaries(r_x, r_y, g_x, g_y, b_x, b_y, w_x, w_y);
    if let Some(name) = description.named_primaries() {
        info.primaries_named(wire_primaries(name));
    }
    info.tf_named(wire_tf(description.tf()));
    let luminance = description.luminance();
    info.luminances(
        ten_thousandths(luminance.black().get()),
        whole(luminance.unit().get()),
        whole(luminance.reference_white().get()),
    );
    let target = description
        .mastering_primaries()
        .unwrap_or(description.primaries());
    let [r_x, r_y, g_x, g_y, b_x, b_y, w_x, w_y] = wire_xy(&target);
    info.target_primaries(r_x, r_y, g_x, g_y, b_x, b_y, w_x, w_y);
    let (min, max) = description
        .mastering_luminance()
        .map_or((luminance.black(), luminance.unit()), |m| {
            (m.min(), m.max())
        });
    info.target_luminance(ten_thousandths(min.get()), whole(max.get()));
    if let Some(max_cll) = description.max_cll() {
        info.target_max_cll(whole(max_cll.get()));
    }
    if let Some(max_fall) = description.max_fall() {
        info.target_max_fall(whole(max_fall.get()));
    }
}

/// Ends `info`, told its parameters: `done`, which destroys it.
pub(crate) fn end_information(info: &WpImageDescriptionInfoV1) {
    info.done();
}

impl<D, R> Dispatch2<WpImageDescriptionV1, D> for ImageDescriptionData<R>
where
    R: DescriptionRecord,
    D: ColorManagementHandler<Record = R> + Dispatch<WpImageDescriptionInfoV1, Information>,
{
    fn request(
        &self,
        state: &mut D,
        _client: &Client,
        resource: &WpImageDescriptionV1,
        request: wp_image_description_v1::Request,
        _handle: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        match request {
            wp_image_description_v1::Request::GetInformation { information } => {
                let Some(record) = &self.record else {
                    resource.post_error(
                        wp_image_description_v1::Error::NotReady,
                        "the image description is not ready",
                    );
                    return;
                };
                if !self.information {
                    resource.post_error(
                        wp_image_description_v1::Error::NoInformation,
                        "the request that made the image description does not allow it",
                    );
                    return;
                }
                let info = data_init.init(information, Information);
                send_information(&info, record.description());
                state.information_told(info);
            }
            wp_image_description_v1::Request::Destroy => {}
            _ => unreachable!("wp_image_description_v1 has no other request"),
        }
    }
}
