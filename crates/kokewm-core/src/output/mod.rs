// SPDX-License-Identifier: GPL-3.0-or-later
//! Presents the frames of one output on its display target, and holds the output's
//! render state.

pub(crate) mod capture;
pub(crate) mod color_switch;
pub(crate) mod configure;
pub(crate) mod correction;
pub(crate) mod drm;
pub(crate) mod headless;
pub(crate) mod hotplug;
pub(crate) mod nested;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the cursor's facts and the overlay candidates come with m5a-plan C1 and D5"
    )
)]
pub(crate) mod planes;
pub(crate) mod presenter;
pub(crate) mod render_state;
pub(crate) mod scanout_planes;
pub(crate) mod view;
pub(crate) mod vrr;

pub(crate) use presenter::{
    FrameId, FrameIds, OutputPresenter, PresentError, PresentOutcome, PresentRenderer,
    PresentedFrame,
};
pub(crate) use render_state::{InvalidateReason, OutputColorEpoch, OutputRenderState};
pub(crate) use scanout_planes::{
    CursorOutcome, ElementOutcome, NotTakenAt, PlaneFlags, PlaneOutcome, PrimaryOutcome,
    RenderingFallback, ScannedOut,
};
pub(crate) use view::{EncodePlan, OutputSceneOps, OutputViewSource};
