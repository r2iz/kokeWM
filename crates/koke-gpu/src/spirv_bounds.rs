// SPDX-License-Identifier: GPL-3.0-or-later
//! The bounds of a user's fragment shader (m7-plan 4.7). Pure.
//!
//! A user's shader is checked in two passes around the tools: [`pre`] holds only what the
//! normalizing `spirv-opt` passes (R2S) cannot change (size, version, capabilities,
//! extensions, imports, execution modes, specialization, entry point), and [`post`] holds
//! the rest on R2S's output after `spirv-val`: no loop, back edge or call left, the
//! weighted instruction count, the samples, the id bound and the interface against the
//! built-in vertex stage. The pass that never sees the tools' verdict (the parent's
//! re-check of a child's words) runs [`post`] too, which repeats [`pre`]'s rules. The
//! checks never panic on malformed input.

use std::collections::HashSet;

use thiserror::Error;

use crate::error::ShaderContractError;
use crate::spirv_iface;

/// The most words a shader may have, before and after R2S (960 KiB).
pub const MAX_WORDS: usize = 960 * 1024 / 4;
/// The most instructions R2S's output may hold, counted with [`ExpandingWeight`]s.
pub const MAX_INSTRUCTIONS: u32 = 4_096;
/// The most image samples, fetches and gathers R2S's output may hold.
pub const MAX_SAMPLES: u32 = 16;
/// The highest id bound R2S's output may declare (R2S compacts the ids).
pub const MAX_ID_BOUND: u32 = 65_536;

/// Why a shader is out of its bounds; the variants name the reasons kokeWM reports.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum BoundsError {
    /// Its form: the header, a capability, extension, import or execution mode, a
    /// specialization, the entry point, or a type walk past its caps.
    #[error("form: {0}")]
    Form(&'static str),
    /// A loop, a branch back or a call is left.
    #[error("loop: {0}")]
    Loop(&'static str),
    /// More than a limit allows.
    #[error("limit: {value} {what}, more than {max}")]
    Limit {
        /// What was counted.
        what: &'static str,
        /// How many.
        value: u64,
        /// The most allowed.
        max: u64,
    },
    /// Its push block, bindings, input or output do not match the kind's interface.
    #[error("interface: {0}")]
    Interface(&'static str),
}

/// A capability a user's shader may declare.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Capability {
    /// Matrix types.
    Matrix,
    /// Shaders.
    Shader,
    /// `textureSize` and the other image queries.
    ImageQuery,
    /// `discard` as glslang writes it for Vulkan 1.3 (`OpDemoteToHelperInvocation`).
    DemoteToHelperInvocation,
}

/// A device feature a capability needs enabled (VUID-VkShaderModuleCreateInfo-pCode-08740).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DeviceFeature {
    /// `VkPhysicalDeviceVulkan13Features::shaderDemoteToHelperInvocation` (required by
    /// Vulkan 1.3, so no query is needed).
    ShaderDemoteToHelperInvocation,
}

impl Capability {
    /// Every capability of the table.
    pub const ALL: [Self; 4] = [
        Self::Matrix,
        Self::Shader,
        Self::ImageQuery,
        Self::DemoteToHelperInvocation,
    ];

    /// Its SPIR-V operand.
    pub const fn word(self) -> u32 {
        match self {
            Self::Matrix => 0,
            Self::Shader => 1,
            Self::ImageQuery => 50,
            Self::DemoteToHelperInvocation => 5379,
        }
    }

    /// The device feature it needs, if any: the device that builds the shader's pipelines
    /// enables it.
    pub const fn device_feature(self) -> Option<DeviceFeature> {
        match self {
            Self::DemoteToHelperInvocation => Some(DeviceFeature::ShaderDemoteToHelperInvocation),
            Self::Matrix | Self::Shader | Self::ImageQuery => None,
        }
    }

    fn from_word(word: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.word() == word)
    }
}

/// What a check allows beyond the base table.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Allowance {
    /// `discard`: the capability `DemoteToHelperInvocation` and the extension
    /// `SPV_EXT_demote_to_helper_invocation`.
    pub demote: bool,
}

/// The interface a shader's kind gives it.
#[derive(Copy, Clone, Debug)]
pub struct Interface<'a> {
    /// The built-in vertex stage the shader is drawn with (`check_pair`).
    pub vertex: &'a [u32],
    /// Whether binding 0 (the window's image) is there to sample.
    pub window_image: bool,
}

/// What the post checks found in a shader within its bounds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    /// Its instructions, weighted.
    pub instructions: u32,
    /// Its samples, fetches and gathers.
    pub samples: u32,
    /// Its id bound.
    pub id_bound: u32,
    /// The bytes of its push block.
    pub push_bytes: u32,
    /// Whether it samples binding 0 and binding 1.
    pub samples_bindings: [bool; 2],
    /// The device features its capabilities need.
    pub features: Vec<DeviceFeature>,
}

/// Instructions that drivers expand into many, and what each counts as (m7-plan 4.7,
/// J-5507). Only `MatrixInverse` is measured (P0-3: 800 inverses of a mat4, 3,295
/// instructions, took 18.4 s and 1.39 GB to compile cold on anv; 100 took 0.65 s): at 16,
/// at most about 215 inverses fit the 4,096 (about 2 s cold by P0-3's growth). The others
/// are weighed so that G0's GPU time envelope stays an upper estimate of what J-7205 measured
/// on the A770 (`Determinant` 1.25, matrix × matrix 1.27, matrix × vector 1.64 times the
/// envelope at their earlier weights 4, 8 and 2; J-7355).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExpandingWeight {
    /// GLSL.std.450 `MatrixInverse`.
    MatrixInverse,
    /// GLSL.std.450 `Determinant`.
    Determinant,
    /// `OpMatrixTimesMatrix`.
    MatrixTimesMatrix,
    /// `OpOuterProduct`.
    OuterProduct,
    /// `OpMatrixTimesVector` and `OpVectorTimesMatrix`.
    MatrixTimesVector,
}

impl ExpandingWeight {
    /// What one such instruction counts as.
    pub const fn weight(self) -> u32 {
        match self {
            Self::MatrixInverse => 16,
            Self::Determinant => 6,
            Self::MatrixTimesMatrix => 12,
            Self::OuterProduct => 4,
            Self::MatrixTimesVector => 4,
        }
    }
}

/// The pre checks: what R2S cannot change. Everything else waits for R2S and `spirv-val`.
pub fn pre(words: &[u32], allowance: Allowance) -> Result<(), BoundsError> {
    Module::parse(words)?.check_form(allowance, Stage::Pre)
}

/// The post checks on R2S's output (which `spirv-val` accepted): [`pre`]'s rules without
/// the non-semantic imports R2S strips, then no loop, back edge or call, the weighted
/// instructions, the samples, the id bound and the interface against `interface`.
pub fn post(
    words: &[u32],
    allowance: Allowance,
    interface: &Interface<'_>,
) -> Result<Checked, BoundsError> {
    let module = Module::parse(words)?;
    module.check_form(allowance, Stage::Post)?;
    limit(
        "id bound",
        u64::from(module.id_bound),
        u64::from(MAX_ID_BOUND),
    )?;
    module.check_flow()?;
    let counts = module.count();
    limit(
        "instructions",
        u64::from(counts.instructions),
        u64::from(MAX_INSTRUCTIONS),
    )?;
    limit("samples", u64::from(counts.samples), u64::from(MAX_SAMPLES))?;
    let extra = if allowance.demote {
        &[Capability::DemoteToHelperInvocation.word()][..]
    } else {
        &[]
    };
    let found =
        spirv_iface::check_pair_with(interface.vertex, words, extra).map_err(|e| match e {
            ShaderContractError::Malformed(what) => BoundsError::Form(what),
            ShaderContractError::Interface(what) => BoundsError::Interface(what),
        })?;
    if found.samples[0] && !interface.window_image {
        return Err(BoundsError::Interface(
            "binding 0 (the window's image) is not this kind's",
        ));
    }
    let mut features: Vec<DeviceFeature> = module
        .capabilities
        .iter()
        .filter_map(|&c| Capability::from_word(c)?.device_feature())
        .collect();
    features.dedup();
    Ok(Checked {
        instructions: counts.instructions,
        samples: counts.samples,
        id_bound: module.id_bound,
        push_bytes: found.push_bytes,
        samples_bindings: found.samples,
        features,
    })
}

/// A module's weighted instructions and samples.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) instructions: u32,
    pub(crate) samples: u32,
}

/// The weighted instructions and samples of `words`.
#[cfg(test)]
pub(crate) fn count(words: &[u32]) -> Result<Counts, BoundsError> {
    Ok(Module::parse(words)?.count())
}

fn limit(what: &'static str, value: u64, max: u64) -> Result<(), BoundsError> {
    if value > max {
        return Err(BoundsError::Limit { what, value, max });
    }
    Ok(())
}

/// Which pass checks the form.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Stage {
    Pre,
    Post,
}

const MAGIC: u32 = 0x0723_0203;
const HEADER_WORDS: usize = 5;
/// SPIR-V 1.6, the newest Vulkan 1.3 takes.
const MAX_VERSION: u32 = 0x0001_0600;
const EXECUTION_MODEL_FRAGMENT: u32 = 4;
const ORIGIN_UPPER_LEFT: u32 = 7;
const DECORATION_SPEC_ID: u32 = 1;
const GLSL_STD_450: &[u8] = b"GLSL.std.450";
const NON_SEMANTIC: &[u8] = b"NonSemantic.";
const NON_SEMANTIC_INFO: &[u8] = b"SPV_KHR_non_semantic_info";
const DEMOTE_EXTENSION: &[u8] = b"SPV_EXT_demote_to_helper_invocation";
const GLSL_DETERMINANT: u32 = 33;
const GLSL_MATRIX_INVERSE: u32 = 34;

mod op {
    pub(super) const EXTENSION: u16 = 10;
    pub(super) const EXT_INST_IMPORT: u16 = 11;
    pub(super) const EXT_INST: u16 = 12;
    pub(super) const ENTRY_POINT: u16 = 15;
    pub(super) const EXECUTION_MODE: u16 = 16;
    pub(super) const CAPABILITY: u16 = 17;
    pub(super) const SPEC_CONSTANT_TRUE: u16 = 48;
    pub(super) const SPEC_CONSTANT_OP: u16 = 52;
    pub(super) const FUNCTION: u16 = 54;
    pub(super) const FUNCTION_END: u16 = 56;
    pub(super) const FUNCTION_CALL: u16 = 57;
    pub(super) const DECORATE: u16 = 71;
    pub(super) const VECTOR_TIMES_MATRIX: u16 = 144;
    pub(super) const MATRIX_TIMES_VECTOR: u16 = 145;
    pub(super) const MATRIX_TIMES_MATRIX: u16 = 146;
    pub(super) const OUTER_PRODUCT: u16 = 147;
    pub(super) const IMAGE_SAMPLE_IMPLICIT_LOD: u16 = 87;
    pub(super) const IMAGE_DREF_GATHER: u16 = 97;
    pub(super) const LOOP_MERGE: u16 = 246;
    pub(super) const LABEL: u16 = 248;
    pub(super) const BRANCH: u16 = 249;
    pub(super) const BRANCH_CONDITIONAL: u16 = 250;
    pub(super) const SWITCH: u16 = 251;
    pub(super) const IMAGE_SPARSE_SAMPLE_IMPLICIT_LOD: u16 = 305;
    pub(super) const IMAGE_SPARSE_DREF_GATHER: u16 = 315;
    pub(super) const EXECUTION_MODE_ID: u16 = 331;
}

/// One instruction: its opcode and the words after the first.
struct Instruction<'a> {
    opcode: u16,
    operands: &'a [u32],
}

/// A module's header fields and its instructions.
struct Module<'a> {
    version: u32,
    id_bound: u32,
    instructions: Vec<Instruction<'a>>,
    capabilities: Vec<u32>,
}

fn form(what: &'static str) -> BoundsError {
    BoundsError::Form(what)
}

impl<'a> Module<'a> {
    fn parse(words: &'a [u32]) -> Result<Self, BoundsError> {
        if words.len() > MAX_WORDS {
            return Err(form("more than 960 KiB of words"));
        }
        if words.len() <= HEADER_WORDS {
            return Err(form("no instructions after the header"));
        }
        if words[0] != MAGIC {
            return Err(form("not SPIR-V (bad magic number)"));
        }
        let mut instructions = Vec::new();
        let mut capabilities = Vec::new();
        let mut at = HEADER_WORDS;
        while at < words.len() {
            let count = (words[at] >> 16) as usize;
            let opcode = (words[at] & 0xffff) as u16;
            if count == 0 {
                return Err(form("an instruction of zero words"));
            }
            let operands = words
                .get(at + 1..at + count)
                .ok_or(form("an instruction runs past the end"))?;
            if opcode == op::CAPABILITY {
                capabilities.push(*operands.first().ok_or(form("a bare OpCapability"))?);
            }
            instructions.push(Instruction { opcode, operands });
            at += count;
        }
        Ok(Self {
            version: words[1],
            id_bound: words[3],
            instructions,
            capabilities,
        })
    }

    /// The rules R2S cannot change; `stage` decides whether the non-semantic imports and
    /// their extension (which R2S strips) may be there.
    fn check_form(&self, allowance: Allowance, stage: Stage) -> Result<(), BoundsError> {
        if self.version & 0xff00_00ff != 0 || self.version >> 16 != 1 || self.version > MAX_VERSION
        {
            return Err(form("a SPIR-V version other than 1.0-1.6"));
        }
        for &capability in &self.capabilities {
            match Capability::from_word(capability) {
                Some(Capability::DemoteToHelperInvocation) if !allowance.demote => {
                    return Err(form("demote (discard) is not allowed here"));
                }
                Some(_) => {}
                None => return Err(form("a capability outside the allowed table")),
            }
        }
        let mut entry_points = 0;
        for Instruction { opcode, operands } in &self.instructions {
            match *opcode {
                op::EXTENSION => {
                    let name = literal(operands)?;
                    let allowed = (name == NON_SEMANTIC_INFO && stage == Stage::Pre)
                        || (name == DEMOTE_EXTENSION && allowance.demote);
                    if !allowed {
                        return Err(form("an extension outside the allowed list"));
                    }
                }
                op::EXT_INST_IMPORT => {
                    let name = literal(operands.get(1..).unwrap_or_default())?;
                    let allowed = name == GLSL_STD_450
                        || (name.starts_with(NON_SEMANTIC) && stage == Stage::Pre);
                    if !allowed {
                        return Err(form("an import other than GLSL.std.450"));
                    }
                }
                op::ENTRY_POINT => {
                    entry_points += 1;
                    let model = operands.first().copied();
                    let name = literal(operands.get(2..).unwrap_or_default())?;
                    if model != Some(EXECUTION_MODEL_FRAGMENT) || name != b"main" {
                        return Err(form("the entry point must be the fragment stage main"));
                    }
                }
                op::EXECUTION_MODE | op::EXECUTION_MODE_ID => {
                    if operands.get(1) != Some(&ORIGIN_UPPER_LEFT) {
                        return Err(form("an execution mode other than OriginUpperLeft"));
                    }
                }
                op::SPEC_CONSTANT_TRUE..=op::SPEC_CONSTANT_OP => {
                    return Err(form("a specialization constant"));
                }
                op::DECORATE if operands.get(1) == Some(&DECORATION_SPEC_ID) => {
                    return Err(form("a specialization id"));
                }
                _ => {}
            }
        }
        if entry_points != 1 {
            return Err(form("the module must have exactly one entry point"));
        }
        Ok(())
    }

    /// No loop merge, call or branch back to a block already seen in its function: every
    /// cycle of a function's blocks has an edge to a block written before it. Linear in the
    /// module: each label's function is noted by its id (the caller holds the id bound to
    /// [`MAX_ID_BOUND`]; a label past the bound is not SPIR-V).
    fn check_flow(&self) -> Result<(), BoundsError> {
        let mut seen_in: Vec<u32> = vec![0; self.id_bound.min(MAX_ID_BOUND) as usize];
        let mut function = 1_u32;
        for Instruction { opcode, operands } in &self.instructions {
            let targets: Vec<u32> = match *opcode {
                op::LOOP_MERGE => return Err(BoundsError::Loop("a loop is left")),
                op::FUNCTION_CALL => return Err(BoundsError::Loop("a function call is left")),
                op::FUNCTION | op::FUNCTION_END => {
                    function += 1;
                    continue;
                }
                op::LABEL => {
                    if let Some(&label) = operands.first() {
                        *seen_in
                            .get_mut(label as usize)
                            .ok_or(form("a label past the id bound"))? = function;
                    }
                    continue;
                }
                op::BRANCH => operands.first().copied().into_iter().collect(),
                op::BRANCH_CONDITIONAL => operands.get(1..3).unwrap_or_default().to_vec(),
                // The selector, the default, then (literal, label) pairs: the literals are
                // one word, as no 64-bit integer capability is allowed.
                op::SWITCH => operands.iter().skip(1).step_by(2).copied().collect(),
                _ => continue,
            };
            if targets
                .iter()
                .any(|&t| seen_in.get(t as usize) == Some(&function))
            {
                return Err(BoundsError::Loop("a branch back"));
            }
        }
        Ok(())
    }

    /// Every instruction counts as one, the expanding ones as their weight; samples are the
    /// image sample, fetch and gather instructions (sparse or not), not the queries. A module
    /// of more instructions than [`MAX_INSTRUCTIONS`] is past the limit unweighed (each weighs
    /// at least 1; CX14-4): its count is its instruction count, and its samples are not
    /// counted.
    fn count(&self) -> Counts {
        if self.instructions.len() > MAX_INSTRUCTIONS as usize {
            return Counts {
                instructions: u32::try_from(self.instructions.len()).unwrap_or(u32::MAX),
                samples: 0,
            };
        }
        let glsl: HashSet<u32> = self
            .instructions
            .iter()
            .filter(|i| i.opcode == op::EXT_INST_IMPORT)
            .filter(|i| {
                literal(i.operands.get(1..).unwrap_or_default()).is_ok_and(|n| n == GLSL_STD_450)
            })
            .filter_map(|i| i.operands.first().copied())
            .collect();
        let mut counts = Counts::default();
        for Instruction { opcode, operands } in &self.instructions {
            let weight = match *opcode {
                op::EXT_INST => match operands.get(2..4) {
                    Some([set, GLSL_MATRIX_INVERSE]) if glsl.contains(set) => {
                        ExpandingWeight::MatrixInverse.weight()
                    }
                    Some([set, GLSL_DETERMINANT]) if glsl.contains(set) => {
                        ExpandingWeight::Determinant.weight()
                    }
                    _ => 1,
                },
                op::MATRIX_TIMES_MATRIX => ExpandingWeight::MatrixTimesMatrix.weight(),
                op::OUTER_PRODUCT => ExpandingWeight::OuterProduct.weight(),
                op::MATRIX_TIMES_VECTOR | op::VECTOR_TIMES_MATRIX => {
                    ExpandingWeight::MatrixTimesVector.weight()
                }
                _ => 1,
            };
            counts.instructions = counts.instructions.saturating_add(weight);
            if matches!(
                *opcode,
                op::IMAGE_SAMPLE_IMPLICIT_LOD..=op::IMAGE_DREF_GATHER
                    | op::IMAGE_SPARSE_SAMPLE_IMPLICIT_LOD..=op::IMAGE_SPARSE_DREF_GATHER
            ) {
                counts.samples = counts.samples.saturating_add(1);
            }
        }
        counts
    }
}

/// The bytes of a nul-terminated literal string packed in words (little-endian).
fn literal(words: &[u32]) -> Result<Vec<u8>, BoundsError> {
    let mut bytes = Vec::new();
    for word in words {
        for byte in word.to_le_bytes() {
            if byte == 0 {
                return Ok(bytes);
            }
            bytes.push(byte);
        }
    }
    Err(form("an unterminated literal string"))
}

#[cfg(test)]
pub(crate) mod test_asm;
#[cfg(test)]
mod tests;
