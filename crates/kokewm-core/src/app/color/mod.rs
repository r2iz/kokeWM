// SPDX-License-Identifier: GPL-3.0-or-later
//! What color-management-v1's descriptions mean to kokeWM (m5b-plan 4.1–4.3; ADR-029
//! decisions 15, 17–19, 34, 36): the ledger of records and the clients' budgets
//! ([`descriptions`]), the outputs' colors and the descriptions they are advertised with
//! ([`outputs`]), each surface's preferred description and the plan of its applied color
//! ([`surfaces`]), what is drawn again when a surface's or an output's color moves
//! ([`revision`]), what a window shows beyond SDR white for its captures ([`HdrContent`]),
//! whether a surface's buffer may bypass composition ([`scanout`]), and the color of the
//! toplevels' surfaces as `kokectl debug surfaces` tells it ([`report`]).
//! `protocols::color_management` speaks the protocol and asks this module
//! through [`ColorManagementHandler`].
//!
//! A surface's preferred description is its main output's: the output that paces its frame
//! callbacks (`app::frame_callbacks`), or, without one, the description kokeWM gives an
//! output it has not described. An output's description is the one of its presented color
//! ([`State::output_color_presented`], m5b-plan 4.3: the backend tells it once a frame of
//! the color was shown, and an output starts with SDR on sRGB's primaries); a record of the
//! same ledger as the clients' descriptions, so that one description has one identity.
//! Without one it is m5b-tables 1.4's SDR row. Each loop iteration, before
//! the clients are flushed, the feedback objects of the surfaces whose preferred
//! description changed are told, once ([`State::tell_preferred_changes`]): what changes and
//! changes back within an iteration is not told.

mod descriptions;
mod hdr_content;
pub(crate) mod outputs;
pub(crate) mod report;
mod representation;
pub(crate) mod revision;
mod scanout;
mod surfaces;

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::rc::Rc;

use koke_color::{ImageDescription, OutputColor, ParametricParams, Primaries};
use koke_resource::census::Census;
use smithay::output::Output;
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use wayland_protocols::wp::color_management::v1::server::wp_color_management_output_v1::WpColorManagementOutputV1;
use wayland_protocols::wp::color_management::v1::server::wp_color_management_surface_feedback_v1::WpColorManagementSurfaceFeedbackV1;
use wayland_protocols::wp::color_management::v1::server::wp_image_description_info_v1::WpImageDescriptionInfoV1;

pub(crate) use descriptions::Limits;
use descriptions::{Budgets, DescriptionRef, Descriptions};
pub(crate) use hdr_content::HdrContent;
use outputs::OutputColors;
pub(crate) use scanout::{scanout_eligibility, scanout_eligibility_for};
pub(crate) use surfaces::PlannedColors;
#[cfg(test)]
pub(crate) use surfaces::{SurfaceColorPlan, surface_color_plan};
use surfaces::{Surfaces, plan_commit};

use super::State;
use super::client::{ClientProcess, ClientWarning, first_warning_of};
use crate::elements::color::{SceneColor, SurfaceColors};
use crate::input::OutputId;
use crate::protocols::color_management::{
    ColorManagementHandler, DescriptionRecord, LedgerFull, Reservation, Spend, end_information,
    tell_preferred_changed,
};

/// The ledger, the budgets, the outputs' descriptions and their followers, and the surfaces'
/// feedback.
#[derive(Debug)]
pub(crate) struct ColorState {
    descriptions: Descriptions,
    budgets: Budgets,
    surfaces: Surfaces,
    outputs: OutputColors,
    /// The description of an output kokeWM has not described.
    undescribed: DescriptionRef,
    /// The information objects told their parameters, to be ended.
    told_information: Vec<WpImageDescriptionInfoV1>,
}

impl ColorState {
    /// The color state with ADR-029 decision 15's budgets, counted in `census`.
    pub(crate) fn new(census: &Census) -> Self {
        Self::with_limits(census, Limits::DEFAULT)
    }

    /// The color state with `limits`.
    pub(crate) fn with_limits(census: &Census, limits: Limits) -> Self {
        let mut descriptions = Descriptions::new(census, limits.records);
        let undescribed = descriptions
            .insert(undescribed_output())
            .expect("an empty ledger has room");
        Self {
            descriptions,
            budgets: Budgets::new(census, limits.objects, limits.creators),
            surfaces: Surfaces::default(),
            outputs: OutputColors::default(),
            undescribed,
            told_information: Vec::new(),
        }
    }

    /// Output `output`'s screen shows `description` now: it is the output's description
    /// from now on, a record of the ledger that the limit of the clients' records does not
    /// refuse. Its color objects are told it changed (`image_description_changed`, then one
    /// `wl_output.done` per `wl_output`) unless it is the description it has; the surfaces on
    /// it are told at the end of the loop iteration if their preferred description changes.
    pub(crate) fn output_presented(&mut self, output: OutputId, description: ImageDescription) {
        if self
            .outputs
            .record(output)
            .map(DescriptionRecord::description)
            == Some(&description)
        {
            return;
        }
        let record = self.descriptions.insert_own(description);
        self.outputs.presented(output, record);
    }

    /// Output `output` is gone: its color objects are inert from now on.
    pub(crate) fn output_gone(&mut self, output: OutputId) {
        self.outputs.remove(output);
    }

    /// The description output `output` is advertised with, if it has one.
    pub(crate) fn advertised_description(&self, output: OutputId) -> Option<ImageDescription> {
        self.outputs
            .record(output)
            .map(|record| *record.description())
    }

    /// The description of `output` now.
    fn output_description(&self, output: OutputId) -> DescriptionRef {
        self.outputs
            .record(output)
            .unwrap_or(&self.undescribed)
            .clone()
    }
}

/// The colors of the surfaces' plans ([`PlannedColors`]): what the scenes, the windows' raw
/// layers and the snapshots' seeds draw the surfaces in (m5b-plan 4.2).
pub(crate) fn planned_surface_colors() -> Rc<dyn SurfaceColors> {
    Rc::new(PlannedColors)
}

/// The surfaces' plans' colors on an SDR output (the decodes, which no output changes, and
/// the curve of the widest adaptation).
pub(crate) fn planned_colors() -> SceneColor {
    SceneColor {
        surfaces: Some(planned_surface_colors()),
        ..SceneColor::default()
    }
}

/// m5b-tables 1.4's SDR row, for an output kokeWM has not described: gamma22 on sRGB's
/// primaries, from 0.2 cd/m² to the reference white, which is also the maximum (an
/// inference of m5b-plan 4.3), and the target volume the same (no EDID chromaticities
/// read: BT.709's).
fn undescribed_output() -> ImageDescription {
    outputs::output_description(&OutputColor::Sdr, Primaries::BT709)
}

impl State {
    /// The id of `output`, a client's wl_output, if it names an output kokeWM shows.
    fn color_output_id(&self, output: &WlOutput) -> Option<OutputId> {
        let output = Output::from_resource(output)?;
        self.outputs
            .iter()
            .find_map(|(id, entry)| (entry.output == output).then_some(id))
    }

    /// The main output of `surface`: the output that paces it, if kokeWM still shows it.
    fn main_output(&self, surface: &WlSurface) -> Option<OutputId> {
        Self::primary_output(surface).filter(|&id| self.outputs.get(id).is_some())
    }

    /// The description `surface` prefers now: its main output's.
    fn preferred_of(&self, surface: &WlSurface) -> DescriptionRef {
        match self.main_output(surface) {
            Some(output) => self.color.output_description(output),
            None => self.color.undescribed.clone(),
        }
    }

    /// Ends the information objects told their parameters, and tells the feedback objects
    /// of each surface whose preferred description is another than the one they were last
    /// told (ADR-029 decision 19). Every loop iteration calls it before the clients are
    /// flushed (`State::refresh_published`).
    pub(super) fn tell_preferred_changes(&mut self) {
        if !self.color.told_information.is_empty() {
            for info in std::mem::take(&mut self.color.told_information) {
                end_information(&info);
            }
        }
        if self.color.surfaces.is_empty() {
            return;
        }
        for surface in self.color.surfaces.followed() {
            let preferred = self.preferred_of(&surface);
            for feedback in self.color.surfaces.told(&surface, &preferred) {
                tell_preferred_changed(self, &feedback, &preferred);
            }
        }
    }
}

impl ColorManagementHandler for State {
    type Record = DescriptionRef;

    /// Reserves, and warns once for its connection of a client whose unfinished creators
    /// reach [`descriptions::CREATORS_WARNED`] (J-10283; judgment-log 145, the user's Q3): by
    /// its client id and pid, with the counts. The pid is read from the client's socket as
    /// its budget is made (J-10302).
    fn reserve_color(&mut self, client: &ClientId, spend: Spend) -> Option<Reservation> {
        let display = &self.display;
        let reservation = self
            .color
            .budgets
            .reserve(client, spend, || ClientProcess::pid_of(client, display))?;
        if spend == Spend::Creator
            && let Some(many) = self.color.budgets.many_creators(client)
            && first_warning_of(client, display, ClientWarning::ManyColorCreators)
        {
            tracing::warn!(
                ?client,
                pid = %many.pid.map_or_else(|| "unknown".to_owned(), |pid| pid.to_string()),
                creators = many.held,
                budget = many.budget,
                "color: a client holds many unfinished image description creators; \
                 only their create or the client's going gives them back"
            );
        }
        Some(reservation)
    }

    fn creator_left_unfinished(&mut self, client: &ClientId, set: &ParametricParams) {
        self.color.budgets.left_unfinished(client, set);
    }

    fn record_description(
        &mut self,
        client: &ClientId,
        description: ImageDescription,
    ) -> Result<DescriptionRef, LedgerFull> {
        let recorded = self.color.descriptions.insert(description);
        if recorded.is_err() && self.color.budgets.first_full(client) {
            tracing::warn!(
                ?client,
                live = self.color.descriptions.live(),
                rejected = self.color.descriptions.rejected(),
                "color: the image description ledger is full; descriptions fail \
                 (operating_system)"
            );
        }
        recorded
    }

    fn narrow_identity(&mut self, record: &DescriptionRef) -> u32 {
        self.color.descriptions.narrow_identity(record)
    }

    fn output_description(&mut self, output: &WlOutput) -> Option<DescriptionRef> {
        let id = self.color_output_id(output)?;
        Some(self.color.output_description(id))
    }

    fn follow_output_color(&mut self, output: &WlOutput, object: &WpColorManagementOutputV1) {
        if let Some(id) = self.color_output_id(output) {
            self.color.outputs.follow(id, object);
        }
    }

    fn color_output_destroyed(&mut self, object: &WpColorManagementOutputV1) {
        self.color.outputs.unfollow(object);
    }

    fn preferred_description(&mut self, surface: &WlSurface) -> DescriptionRef {
        self.preferred_of(surface)
    }

    fn color_feedback_created(
        &mut self,
        surface: &WlSurface,
        feedback: &WpColorManagementSurfaceFeedbackV1,
    ) {
        let preferred = self.preferred_of(surface);
        self.color
            .surfaces
            .feedback_created(surface, feedback, &preferred);
    }

    fn color_feedback_destroyed(&mut self, feedback: &WpColorManagementSurfaceFeedbackV1) {
        self.color.surfaces.feedback_destroyed(feedback);
    }

    fn color_committed(&mut self, surface: &WlSurface) {
        plan_commit(surface, &self.census);
    }

    fn information_told(&mut self, info: WpImageDescriptionInfoV1) {
        self.color.told_information.push(info);
    }
}

impl State {
    /// The focused, frontmost fullscreen owner showing a committed HDR root buffer.
    pub(crate) fn fullscreen_hdr_owner(&self, id: OutputId) -> Option<crate::wm::WindowId> {
        let output = self.outputs.get(id)?;
        let owner = self.windows.focus()?;
        if !output.powered
            || !output.lit
            || self.session_locked()
            || self
                .overview_shown()
                .is_some_and(|(_, output)| output == id)
            || self.windows.output_of(owner) != Some(id)
            || self
                .front_fullscreen(&output.frame.logical_rect().to_f64())
                .first()
                != Some(&owner)
        {
            return None;
        }
        let root = self.windows.get(owner)?.window().toplevel()?.wl_surface();
        let plan = smithay::wayland::compositor::with_states(root, surfaces::plan_in)?;
        (plan.decode?.headroom() > 1.0).then_some(owner)
    }
}
