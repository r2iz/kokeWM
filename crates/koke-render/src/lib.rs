// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns the composition operations of one output into GPU work: a persistent FP16 scene
//! buffer per output, encoded into the output's scanout or host buffer with the output's
//! encode plan (koke-color). A frame may capture parts of its scene into the output's
//! [`Backdrops`] and draw them back ([`ops::DrawOp::Backdrop`]), and composites its cursor in
//! a tile of the scene that the encode reads instead ([`FrameRecorder::draw_cursor`]); it is
//! still one submission. The same submission may encode the scene into captures' targets
//! too ([`FrameRecorder::finish_with`]), and a submission without a frame encodes the scene
//! as it is ([`Renderer::encode_scene`]; ADR-010).
//!
//! A decoration's Aero paints (M6, ADR-031 decision 38) are operations too: gradients and
//! images in a rounded rectangle, blend modes, and glasses, the scene under them blurred by
//! a chain of halved images that each output's [`Backdrops`] keep with the blurs of its
//! glasses for reuse ([`FrameRecorder::glass`]).
//!
//! The scene lies in [`Framebuffer`](koke_geom::Framebuffer) orientation; the output
//! transform is applied once per [`ops::DrawOp`] by the caller.
#![warn(missing_docs)]

#[cfg(any(test, feature = "s7-hang", feature = "gpu-tests"))]
pub mod hang;
pub mod history;
pub mod ops;
#[cfg(any(test, feature = "testing"))]
pub mod reference;

mod backdrop;
mod blur;
mod correction;
mod cursor;
mod encode;
mod frame;
mod mask_images;
mod offscreen;
mod pass_times;
mod plan;
mod pool;
mod post;
mod renderer;
mod scene;
mod texture;
mod upload;
mod user_budget;
mod user_fill;
mod user_lookup;
mod user_pipelines;
mod validated_spirv;
mod ycbcr;
mod ycbcr_check;

pub use backdrop::{BLUR_BYTES, BackdropKey, Backdrops, GlassStats};
pub use correction::ScanoutLut;
pub use encode::{CaptureImage, CursorDraw, EncodeDest, EncodeTarget, Encoded};
pub use frame::{EncodeDamage, FrameRecorder};
pub use offscreen::OffscreenDraw;
pub use pass_times::{FrameTimes, PassTimes};
pub use pool::{OffscreenKind, OffscreenStats, OffscreenUse};
pub use post::Warp;
pub use renderer::{RenderError, Renderer};
pub use scene::{RenderTarget, SceneBuffer};
pub use texture::{ShmFormat, Texture};
pub use user_budget::{UserBudget, UserBudgetLimits, UserShaderCost, UserVerdict};
pub use user_fill::{STATE_VERSION, UserFillDraw};
pub use user_lookup::{MAX_USER_DRAWS, UserDrawKey, UserPipeline, UserPipelineLookup};
#[cfg(any(test, feature = "testing"))]
pub use user_pipelines::{AfterBuild, AfterSend};
pub use user_pipelines::{
    BuildFailed, Finished, MAX_PENDING, Requested, UserPipelineKey, UserPipelines,
};
pub use validated_spirv::{UserVertex, ValidatedSpirv};
