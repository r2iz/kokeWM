// SPDX-License-Identifier: GPL-3.0-or-later
//! M1a stage 0: type check of the whole output seam (docs/design/m1a-plan.md, 段階 0 の
//! 「継ぎ目の型検査」).
//!
//! The frozen definitions are the real kokewm-core files, included with `#[path]`:
//! - `output/presenter.rs` (OutputPresenter, PresentRenderer, PresentOutcome, PresentError)
//! - `output/view.rs` (OutputViewSource, OutputSceneOps)
//! - `backend/` (HostSurface, HostEvent, HostError, CommitPlan, BufferlessCommit, ...)
//! - `vk_smithay/` (the real per-output view `OutputRenderer<'a>` and its Smithay impls)
//! - `testkit/{recording,fake_scene,fake_host,memfd}.rs`, `elements/effect.rs`
//!
//! This crate adds only what later stages write, so that the seam is checked with bodies:
//! 1. `output/render_state.rs`: the generic `OutputRenderState::present` (V::View<'_> →
//!    elements::scene → presenter.present).
//! 2. `output/drm.rs`: the DRM presenter calling `DrmCompositor::render_frame` and boxing the
//!    error into `PresentError::Render`.
//! 3. `output/nested/`: the nested presenter from `bind` to
//!    `OutputDamageTracker::render_output`, and its buffer chain.
//! 4. `elements/scene.rs`: `surface_elements` (`Window::render_elements`).
//! 5. `testkit/recording_view.rs`: the stage-1 extension of the recording view (Bind, Import*,
//!    RecordingFence, PresentRenderer, OutputViewSource<FakeOutputScene>).
//! `instantiate.rs` instantiates all three bodies with both views, as fn pointers so that a
//! `cargo build` also monomorphizes them.
#![allow(dead_code, unused_variables, unused_imports)]

#[path = "../../../crates/kokewm-core/src/backend/mod.rs"]
mod backend;
mod elements;
mod instantiate;
mod output;
mod testkit;
#[path = "../../../crates/kokewm-core/src/vk_smithay/mod.rs"]
mod vk_smithay;

fn main() {
    if std::env::args().count() > 1_000 {
        println!("{}", instantiate::monomorphized());
    }
}
