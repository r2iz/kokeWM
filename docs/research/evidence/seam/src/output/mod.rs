// SPDX-License-Identifier: GPL-3.0-or-later
//! kokewm-core `output/mod.rs`, with the frozen seam files included as they are.

pub(crate) mod drm;
pub(crate) mod nested;
#[path = "../../../../crates/kokewm-core/src/output/presenter.rs"]
pub(crate) mod presenter;
pub(crate) mod render_state;
#[path = "../../../../crates/kokewm-core/src/output/view.rs"]
pub(crate) mod view;

pub(crate) use presenter::{OutputPresenter, PresentError, PresentOutcome, PresentRenderer};
pub(crate) use render_state::{FrameOutcome, InvalidateReason, OutputRenderState};
pub(crate) use view::{OutputSceneOps, OutputViewSource};
