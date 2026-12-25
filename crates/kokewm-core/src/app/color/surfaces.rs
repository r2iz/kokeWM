// SPDX-License-Identifier: GPL-3.0-or-later
//! What a surface's color is to the compositor (m5b-plan 4.2; ADR-029 decisions 17–19 and
//! 28): the plan made from what its latest commit applied, and the feedback objects told
//! when its preferred description changes.
//!
//! A [`SurfaceColorPlan`] is made after each commit a surface applies (once it has had a
//! color-management object, a color representation or a YCbCr buffer), from the
//! (description, representation, buffer format) the commit left current: past every
//! blocker, with a synchronized subsurface's parent. The same again keeps the plan; another
//! one makes a new plan with the next [`SurfaceColorRevision`] (what moves with it:
//! `revision`). A surface without a plan is untagged. The format never refuses a description
//! (CP-M5b-1, J-2544).
//! Each plan has its decode (koke-color's `SurfaceDecode`, K4's: how the buffer's values read
//! into the blend space, in its color representation), made once with the plan; the elements
//! draw the surface with it ([`PlannedColors`], W1), a YCbCr buffer's only through it. A
//! state koke-color has no decode for (a format it does not know, or values that do not fit
//! it) is drawn untagged. The scanout eligibility is W5's.
//!
//! The feedback objects are kept by surface with the identity of the preferred description
//! last told (or current when the first came); [`Surfaces::told`] says whom to tell when it
//! is another.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use koke_color::ycbcr::CodeDepth;
use koke_color::{
    BufferFormat as DecodeFormat, ImageDescription, ScanoutEligibility, SurfaceColorState,
    SurfaceDecode,
};
use koke_resource::census::{Census, Tracked};

use smithay::backend::allocator::{Buffer as _, Fourcc, Modifier};
use smithay::backend::renderer::utils::{
    RendererSurfaceStateUserData, with_renderer_surface_state,
};
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Resource, Weak};
use smithay::wayland::compositor::{BufferAssignment, SurfaceAttributes, SurfaceData, with_states};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::shm::{shm_format_to_fourcc, with_buffer_contents};
use smithay::wayland::single_pixel_buffer::get_single_pixel_buffer;
use wayland_protocols::wp::color_management::v1::server::wp_color_management_surface_feedback_v1::WpColorManagementSurfaceFeedbackV1;

use super::descriptions::DescriptionRef;
use super::representation;
use super::revision::SurfaceColorRevision;
use super::scanout::scanout_eligibility;
use crate::app::census_keys::COLOR_SURFACE_PLANS;
use crate::elements::color::{SurfaceColor, SurfaceColors};
use crate::protocols::color_management::{DescriptionRecord as _, applied_description};
use crate::protocols::color_representation::{ColorRepresentation, PixelFamily};

/// The format of a surface's buffer: its fourcc, and its modifier if it is a dmabuf.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct BufferFormat {
    pub(crate) fourcc: Fourcc,
    pub(crate) modifier: Option<Modifier>,
}

/// What a surface's applied commit says of its color (ADR-029 decision 28's plan, before
/// its scanout eligibility is derived from it), and its decode.
#[derive(Clone, Debug)]
pub(crate) struct SurfaceColorPlan {
    /// The image description its content is in; `None`: unset, the blend space's identity.
    pub(crate) description: Option<DescriptionRef>,
    /// How its buffer's channels are read (color-representation-v1).
    pub(crate) representation: ColorRepresentation,
    /// The format of the buffer it shows; `None` without one.
    pub(crate) format: Option<BufferFormat>,
    pub(crate) revision: SurfaceColorRevision,
    /// How its buffer's values read into the blend space; `None`: as they are (untagged,
    /// or no buffer of a format koke-color knows).
    pub(crate) decode: Option<SurfaceDecode>,
}

impl SurfaceColorPlan {
    /// Whether the plan is of `description`, `representation` and `format`.
    fn is_of(
        &self,
        description: Option<&DescriptionRef>,
        representation: ColorRepresentation,
        format: Option<BufferFormat>,
    ) -> bool {
        self.description.as_ref().map(DescriptionRef::wide_identity)
            == description.map(DescriptionRef::wide_identity)
            && self.representation == representation
            && self.format == format
    }
}

/// A surface's plan, in its data map from its first plan on, counted in the census
/// ([`COLOR_SURFACE_PLANS`]) until the surface goes.
#[derive(Debug)]
struct PlanSlot {
    plan: Mutex<Option<SurfaceColorPlan>>,
    _tracked: Tracked,
}

impl PlanSlot {
    fn plan(&self) -> MutexGuard<'_, Option<SurfaceColorPlan>> {
        self.plan.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The plan of `surface`, if it has one (`None`: untagged).
#[cfg(test)]
pub(crate) fn surface_color_plan(surface: &WlSurface) -> Option<SurfaceColorPlan> {
    with_states(surface, |states| {
        states.data_map.get::<PlanSlot>()?.plan().clone()
    })
}

/// The colors the elements draw the surfaces in: each surface's decode of its plan, under
/// its revision's id (m5b-plan 4.2 step 3).
#[derive(Debug, Default)]
pub(crate) struct PlannedColors;

impl SurfaceColors for PlannedColors {
    fn color(&self, surface: &WlSurface) -> Option<SurfaceColor> {
        with_states(surface, |states| {
            let slot = states.data_map.get::<PlanSlot>()?;
            let plan = slot.plan();
            let plan = plan.as_ref()?;
            Some(SurfaceColor {
                decode: plan.decode?,
                id: plan.revision.element_id().clone(),
            })
        })
    }
}

/// The revision of the plan of the surface of `states`, if it has one.
pub(super) fn revision_in(states: &SurfaceData) -> Option<u64> {
    let slot = states.data_map.get::<PlanSlot>()?;
    let plan = slot.plan();
    plan.as_ref().map(|plan| plan.revision.get())
}

/// The plan of the surface of `states`, if it has one.
pub(super) fn plan_in(states: &SurfaceData) -> Option<SurfaceColorPlan> {
    states.data_map.get::<PlanSlot>()?.plan().clone()
}

/// What the color of a surface is now, as `kokectl debug surfaces` tells it (m5b-plan 7.1
/// s10-mpv, 7.2 s10-yuv).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SurfaceColorReport {
    /// The image description of its plan; `None`: untagged.
    pub(crate) description: Option<ImageDescription>,
    /// Its current color-representation metadata.
    pub(crate) representation: koke_color::Representation,
    /// The format of the buffer it shows, if kokeWM knows it.
    pub(crate) format: Option<BufferFormat>,
    /// Whether its plan decodes its buffer's values (false: drawn as they are).
    pub(crate) decoded: bool,
    /// Color eligibility on 8-bit SDR, independent of the output's current mode.
    pub(crate) scanout: Option<ScanoutEligibility>,
}

/// The color of the surface of `states` now: its plan's, if it has one, with the buffer it
/// shows and its baseline 8-bit SDR color eligibility.
pub(super) fn report_in(states: &SurfaceData) -> SurfaceColorReport {
    let plan = plan_in(states);
    let format = shown_format_in(states);
    // Its own statement: the cached state's guard is gone before the eligibility takes it.
    let representation = states
        .cached_state
        .get::<ColorRepresentation>()
        .current()
        .decoded();
    SurfaceColorReport {
        description: plan
            .as_ref()
            .and_then(|plan| plan.description.as_ref())
            .map(|record| *record.description()),
        representation,
        format,
        decoded: plan.as_ref().is_some_and(|plan| plan.decode.is_some()),
        scanout: format.map(|format| scanout_eligibility(states, format.fourcc)),
    }
}

/// The format of the buffer the surface of `states` shows, if kokeWM knows it.
pub(super) fn shown_format_in(states: &SurfaceData) -> Option<BufferFormat> {
    let state = states.data_map.get::<RendererSurfaceStateUserData>()?;
    let state = state.lock().unwrap_or_else(PoisonError::into_inner);
    state.buffer().and_then(|buffer| format_of(buffer))
}

/// `surface` applied a commit: its plan follows what the commit left current, counted in
/// `census` from the first. True if it is a new plan.
pub(crate) fn plan_commit(surface: &WlSurface, census: &Census) -> bool {
    let description = applied_description::<DescriptionRef>(surface);
    let representation = representation::applied(surface);
    let format = committed_format(surface);
    with_states(surface, |states| {
        states.data_map.insert_if_missing_threadsafe(|| PlanSlot {
            plan: Mutex::new(None),
            _tracked: census.track(COLOR_SURFACE_PLANS),
        });
        let slot = states.data_map.get::<PlanSlot>().expect("just inserted");
        let mut plan = slot.plan();
        if plan
            .as_ref()
            .is_some_and(|plan| plan.is_of(description.as_ref(), representation, format))
        {
            return false;
        }
        let revision = plan
            .as_ref()
            .map_or_else(SurfaceColorRevision::first, |p| p.revision.next());
        let decode = decode_of(description.as_ref(), representation, format);
        *plan = Some(SurfaceColorPlan {
            description,
            representation,
            format,
            revision,
            decode,
        });
        true
    })
}

/// The decode of content in `description` (`None`: untagged) read as `representation`
/// says in a buffer of `format` (ADR-029 decisions 9, 13 and 28); `None` without a buffer of
/// a format koke-color knows (nothing to decode, or an import refused), or if koke-color
/// refuses the state (values that do not fit it: a commit the `pixel_format` error ended the
/// client with, or primaries with no matrix to BT.709: logged).
fn decode_of(
    description: Option<&DescriptionRef>,
    representation: ColorRepresentation,
    format: Option<BufferFormat>,
) -> Option<SurfaceDecode> {
    let format = decode_format(format?.fourcc)?;
    let state = SurfaceColorState {
        description: description.map(|d| *d.description()),
        representation: representation.decoded(),
        format,
    };
    SurfaceDecode::from_state(&state)
        .inspect_err(|e| tracing::debug!(%e, "a surface's color has no decode; drawn untagged"))
        .ok()
}

/// What the values of a buffer of `fourcc` are to the decode; `None` for a format no
/// client buffer of kokeWM has.
fn decode_format(fourcc: Fourcc) -> Option<DecodeFormat> {
    Some(match fourcc {
        Fourcc::Argb8888
        | Fourcc::Xrgb8888
        | Fourcc::Abgr8888
        | Fourcc::Xbgr8888
        | Fourcc::Rgba8888
        | Fourcc::Rgbx8888
        | Fourcc::Bgra8888
        | Fourcc::Bgrx8888 => DecodeFormat::Unorm8Rgb,
        Fourcc::Argb2101010 | Fourcc::Xrgb2101010 | Fourcc::Abgr2101010 | Fourcc::Xbgr2101010 => {
            DecodeFormat::Unorm10Rgb
        }
        Fourcc::Abgr16161616f | Fourcc::Xbgr16161616f => DecodeFormat::Float16Rgb,
        Fourcc::Nv12 => DecodeFormat::Ycbcr420(CodeDepth::Bits8),
        Fourcc::P010 => DecodeFormat::Ycbcr420(CodeDepth::Bits10),
        _ => return None,
    })
}

/// `surface` applied a commit without a color-management object: it is planned as
/// [`plan_commit`] plans it if it has a plan already, a color representation or a YCbCr
/// buffer (which is drawn only through its decode); otherwise it stays untagged. True if it
/// is a new plan.
pub(crate) fn plan_represented_commit(surface: &WlSurface, census: &Census) -> bool {
    let planned = || {
        with_states(surface, |states| {
            states.data_map.get::<PlanSlot>().is_some()
        })
    };
    let represented = || !representation::applied(surface).is_unset();
    let ycbcr = || {
        committed_format(surface)
            .is_some_and(|format| PixelFamily::of(format.fourcc) != PixelFamily::Rgb)
    };
    (planned() || represented() || ycbcr()) && plan_commit(surface, census)
}

/// What a commit did to a surface's buffer.
enum Attached {
    New(WlBuffer),
    Removed,
    Kept,
}

/// The format of the buffer `surface` shows after the commit it is applying: the one it
/// attached, none after a null attach, else the one it showed (Smithay hands the attached
/// buffer to the renderer's state after the post-commit hooks).
fn committed_format(surface: &WlSurface) -> Option<BufferFormat> {
    let attached = with_states(surface, |states| {
        match &states
            .cached_state
            .get::<SurfaceAttributes>()
            .current()
            .buffer
        {
            Some(BufferAssignment::NewBuffer(buffer)) => Attached::New(buffer.clone()),
            Some(BufferAssignment::Removed) => Attached::Removed,
            None => Attached::Kept,
        }
    });
    match attached {
        Attached::New(buffer) => format_of(&buffer),
        Attached::Removed => None,
        Attached::Kept => with_renderer_surface_state(surface, |state| {
            state.buffer().and_then(|buffer| format_of(buffer))
        })
        .flatten(),
    }
}

/// The format of `buffer`, if kokeWM knows it. A single-pixel buffer's color is UNORM RGB, as
/// far as a decode cares what 8-bit RGB's values are.
fn format_of(buffer: &WlBuffer) -> Option<BufferFormat> {
    if let Ok(dmabuf) = get_dmabuf(buffer) {
        let format = dmabuf.format();
        return Some(BufferFormat {
            fourcc: format.code,
            modifier: Some(format.modifier),
        });
    }
    let fourcc = if get_single_pixel_buffer(buffer).is_ok() {
        Fourcc::Argb8888
    } else {
        with_buffer_contents(buffer, |_, _, data| shm_format_to_fourcc(data.format))
            .ok()
            .flatten()?
    };
    Some(BufferFormat {
        fourcc,
        modifier: None,
    })
}

/// A surface with feedback objects.
#[derive(Debug)]
struct Followed {
    surface: Weak<WlSurface>,
    feedbacks: Vec<WpColorManagementSurfaceFeedbackV1>,
    /// The identity of the preferred description last told, or current when the first
    /// feedback came.
    told: u64,
}

/// The surfaces' feedback objects.
#[derive(Debug, Default)]
pub(crate) struct Surfaces {
    followed: HashMap<ObjectId, Followed>,
}

impl Surfaces {
    /// Whether any surface currently has feedback objects.
    pub(crate) fn is_empty(&self) -> bool {
        self.followed.is_empty()
    }

    /// `feedback` of `surface` was made while `preferred` is its preferred description.
    pub(crate) fn feedback_created(
        &mut self,
        surface: &WlSurface,
        feedback: &WpColorManagementSurfaceFeedbackV1,
        preferred: &DescriptionRef,
    ) {
        self.followed
            .entry(surface.id())
            .or_insert_with(|| Followed {
                surface: surface.downgrade(),
                feedbacks: Vec::new(),
                told: preferred.wide_identity(),
            })
            .feedbacks
            .push(feedback.clone());
    }

    /// `feedback` went.
    pub(crate) fn feedback_destroyed(&mut self, feedback: &WpColorManagementSurfaceFeedbackV1) {
        for followed in self.followed.values_mut() {
            followed.feedbacks.retain(|f| f != feedback);
        }
        self.followed
            .retain(|_, followed| !followed.feedbacks.is_empty());
    }

    /// The surfaces with feedback objects; the gone ones are forgotten.
    pub(crate) fn followed(&mut self) -> Vec<WlSurface> {
        self.followed
            .retain(|_, followed| followed.surface.upgrade().is_ok());
        self.followed
            .values()
            .filter_map(|followed| followed.surface.upgrade().ok())
            .collect()
    }

    /// `surface`'s preferred description is `preferred`: the feedback objects to tell, if
    /// it is not the one last told.
    pub(crate) fn told(
        &mut self,
        surface: &WlSurface,
        preferred: &DescriptionRef,
    ) -> Vec<WpColorManagementSurfaceFeedbackV1> {
        let Some(followed) = self.followed.get_mut(&surface.id()) else {
            return Vec::new();
        };
        if followed.told == preferred.wide_identity() {
            return Vec::new();
        }
        followed.told = preferred.wide_identity();
        followed.feedbacks.clone()
    }
}
