// SPDX-License-Identifier: GPL-3.0-or-later
//! Owns the Vulkan device and the GPU objects that use it, and guarantees that every
//! object outlives all submissions that use it.
//!
//! The public API is safe and exposes no ash, Vulkan or gpu-allocator types. Implicit
//! Vulkan contracts are checked at run time and reported as [`ContractError`].
//!
//! `unsafe` is denied at the crate root and allowed only on the declarations of the
//! modules that call Vulkan or the kernel (ADR-014). The pure modules (`format`, `mip`,
//! `barrier`, `submit_plan`, `spirv_iface`, `error`, `timing`, `ranges`, `staging_pool`,
//! `upload_layout`, `testing`) never use it.
#![deny(unsafe_code)]
#![deny(
    unsafe_op_in_unsafe_fn,
    clippy::undocumented_unsafe_blocks,
    clippy::multiple_unsafe_ops_per_block
)]
#![warn(missing_docs)]

#[allow(unsafe_code)]
mod device;
#[allow(unsafe_code)]
mod diagnostics;
#[allow(unsafe_code)]
mod dmabuf;
#[allow(unsafe_code)]
mod image;
#[allow(unsafe_code)]
mod memory;
#[allow(unsafe_code)]
mod pipeline;
#[allow(unsafe_code)]
mod submit;
#[allow(unsafe_code)]
mod sync;

mod barrier;
mod error;
mod format;
mod mip;
mod ranges;
pub mod spirv_bounds;
mod spirv_iface;
mod staging_pool;
mod submit_plan;
mod timing;
mod upload_layout;

#[cfg(feature = "testing")]
pub mod testing;

pub use device::{
    CapabilityTable, CheckOutcome, ClientFormat, DeviceEpoch, DeviceId, DeviceInfo, DeviceOptions,
    DrmNodeId, ExportError, ExportedDmabuf, GpuDevice, Maintained, QuiesceOutcome, Validation,
};
pub use diagnostics::{Diagnostics, Severity, ValidationMessage};
pub use dmabuf::sync::{pending_users, write_fence_pending};
pub use dmabuf::{DmabufDesc, DmabufPlane, ForeignImage, ForeignUsage};
pub use error::{
    ContractError, GpuError, ImportError, ImportFault, OpenError, ShaderContractError, SubmitError,
    SyncError, Unsuitable,
};
pub use format::{FormatTable, Fourcc, Modifier, ModifierInfo, PlaneViews, SamplePath};
pub use image::{Image, ImageDesc, ImageFormat, ImageUsage};
pub use memory::{HeapBudget, MemoryCategory, MemoryReport, census_keys};
pub use pipeline::build::{BuildError, BuiltPipeline, CacheIdentity, PipelineBuilder};
pub use pipeline::{Blend, Geometry, Pipeline, PipelineDesc, ShaderCode};
pub use submit::{
    Filter, HostReadback, Input, Load, PxRect, RenderPass, StagedUpload, Submission, Target,
    Textures, UploadStaging,
};
pub use sync::{RenderFence, SyncFile};
pub use timing::{Section, SubmissionTimes};
pub use upload_layout::{StagingRow, StagingRows};
