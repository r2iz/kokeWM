// SPDX-License-Identifier: GPL-3.0-or-later
//! Support for GPU tests: the test device, GBM test buffers, buffers the device exports,
//! fd counts, an independent second device, the machine-wide GPU slot lock, and the SPIR-V
//! contract check.
//!
//! Every GPU test creates its device through [`GpuTestEnv`], which holds a [`GpuSlot`]
//! for the whole test.

mod buffers;
mod env;
mod fd;
mod loss;
mod second;
mod shader;
mod slot;
mod timestamps;

pub use buffers::{GbmUsage, TestBuffer, TestBuffers};
pub use env::{FENCE_WAIT, GpuBaseline, GpuTestEnv};
pub use fd::FdHistogram;
pub use loss::{
    LossStage, SimulatedIdleWait, fail_dmabuf_memory_query, inject_loss_at,
    inject_loss_at_submission, loss_armed, replace_latest_fence, simulate_idle_wait,
};
pub use second::{PendingRead, SecondDevice};
pub use shader::{ShaderStage, check_shader, check_shader_pair, committed_shader};
pub use slot::GpuSlot;
pub use timestamps::write_timestamps;

use crate::device::export;
use crate::{ExportedDmabuf, FormatTable, Fourcc, GpuDevice, Modifier, ModifierInfo};

/// Picks a renderable modifier for `fourcc` on `device`: `LINEAR` when renderable, else the
/// first modifier in `device.formats().render_modifiers(fourcc)`.
///
/// # Panics
/// If the device cannot render into `fourcc` with any modifier.
pub fn render_modifier(device: &GpuDevice, fourcc: Fourcc) -> Modifier {
    let mods = device.formats().render_modifiers(fourcc);
    if mods.iter().any(|m| m.modifier == Modifier::LINEAR) {
        return Modifier::LINEAR;
    }
    mods.first()
        .unwrap_or_else(|| panic!("no renderable modifier for {fourcc:?}"))
        .modifier
}

/// Adds `info` to the sampled modifiers of `format` in `table`, the format table of a fake
/// device.
pub fn add_sample(table: &mut FormatTable, format: Fourcc, info: ModifierInfo) {
    table.add_sample(format, info);
}

/// A dmabuf of `format` with exactly `modifier` and `planes` memory planes, of `extent`
/// (width, height), allocated and exported by `device` (GBM cannot allocate NV12 or P010 on
/// iris, m5b Y0a).
///
/// # Panics
/// If the device cannot export it (a zero side included).
pub fn export_dmabuf(
    device: &GpuDevice,
    format: Fourcc,
    modifier: Modifier,
    planes: u32,
    extent: (u32, u32),
) -> ExportedDmabuf {
    export::export(&device.0, format, modifier, planes, extent)
        .unwrap_or_else(|e| panic!("exporting {format:?} {modifier:?} {extent:?}: {e}"))
}

/// Makes every later build of `builder`'s device run `hook` inside, after it counts as
/// running and before it calls Vulkan (a build that "has started"; CX2-5's loss tests).
pub fn hook_builds(builder: &crate::PipelineBuilder, hook: std::sync::Arc<dyn Fn() + Send + Sync>) {
    builder
        .0
        .hooks
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .in_build = Some(hook);
}

/// Makes the destruction of `builder`'s device wait at most `deadline` for its builds.
pub fn set_build_drain_deadline(builder: &crate::PipelineBuilder, deadline: std::time::Duration) {
    builder
        .0
        .hooks
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .drain_deadline = Some(deadline);
}
