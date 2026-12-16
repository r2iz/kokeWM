// SPDX-License-Identifier: GPL-3.0-or-later
//! The SPIR-V interface contract of `create_pipeline`, checked without a device, so that
//! other crates can test the shaders they ship.

use crate::error::ShaderContractError;
use crate::pipeline::{ShaderCode, committed_test_shader};
use crate::spirv_iface;

/// A shader stage.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ShaderStage {
    /// A vertex shader.
    Vertex,
    /// A fragment shader.
    Fragment,
}

/// Checks one stage of a SPIR-V module against the contract that `create_pipeline`
/// enforces.
pub fn check_shader(words: &[u32], stage: ShaderStage) -> Result<(), ShaderContractError> {
    let stage = match stage {
        ShaderStage::Vertex => spirv_iface::ShaderStage::Vertex,
        ShaderStage::Fragment => spirv_iface::ShaderStage::Fragment,
    };
    spirv_iface::check(words, stage).map(|_| ())
}

/// Checks that the outputs of a vertex stage match the inputs of a fragment stage by
/// location and type.
pub fn check_shader_pair(vertex: &[u32], fragment: &[u32]) -> Result<(), ShaderContractError> {
    spirv_iface::check_pair(vertex, fragment)
}

/// koke-gpu's committed test SPIR-V (`shaders/spv`, validated by `shaders/compile.sh`, and
/// G0's `measure/` by `shaders/measure/user_cost.sh`, G4's `user/` by `shaders/user/gen.sh`),
/// by path relative to that directory, for
/// example `quad.vert.spv` or `contract/set1.frag.spv`.
///
/// # Panics
/// If no committed module has that name.
pub fn committed_shader(name: &str) -> ShaderCode<'static> {
    committed_test_shader(name).unwrap_or_else(|| panic!("{name} is not a committed shader"))
}
