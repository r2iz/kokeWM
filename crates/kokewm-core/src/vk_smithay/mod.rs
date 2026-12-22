// SPDX-License-Identifier: GPL-3.0-or-later
//! The only adapter that shows koke-render as Smithay's renderer traits.
//!
//! Smithay's traits are implemented on the per-output view [`OutputRenderer`] and the layer
//! view (`renderer::layers`) only; [`VkRenderer`] has inherent methods only (ADR-003 and its
//! M4 addendum, 1). This is also the only module that
//! uses koke-gpu's format types.

pub(crate) mod cache;
pub(crate) mod coverage;
pub(crate) mod error;
pub(crate) mod fence;
pub(crate) mod formats;
pub(crate) mod frame;
pub(crate) mod frame_ops;
pub(crate) mod layer_store;
pub(crate) mod renderer;
#[cfg(test)]
pub(crate) mod scanout_picture;
pub(crate) mod scene;
#[cfg(feature = "gpu-tests")]
pub(crate) mod testing;
pub(crate) mod texture;
pub(crate) mod texture_table;
pub(crate) mod view;
#[cfg(feature = "testkit")]
pub(crate) mod ycbcr_export;

#[cfg(test)]
mod contract_tests;
#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;

pub(crate) use error::VkSmithayError;
pub(crate) use formats::{
    ModifierPolicy, client_check_verdict, client_format_candidates, settled_by_session,
};
pub(crate) use renderer::VkRenderer;
pub(crate) use scene::OutputScene;
