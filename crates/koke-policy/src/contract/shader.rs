// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's fragment shaders (version 4; m7-plan 4.7; m7-stage4-freeze 1.5; ADR-032
//! decisions 5–9): sent once per connection by their keys, checked by kokeWM, and named by
//! the effects ([`super::EffectShader`]) and UI fills ([`super::ui::UiShaderFill`]) that draw
//! with them.

/// What a shader is for: which built-in vertex stage kokeWM checks it against. Version 4.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShaderKind {
    /// A window effect on a plane (`plane.vert`; the ABI v1 push of 152 + 104 bytes).
    WindowPlane,
    /// A window effect on a mesh (`mesh.vert`; the ABI v1 push of 240 + 16 bytes).
    WindowMesh,
    /// A UI node's fill (`plane.vert` over the node's cache; the UI fill ABI v1).
    UiFill,
}

impl ShaderKind {
    /// Its value on the wire, which its key hashes.
    pub fn wire_value(self) -> u32 {
        match self {
            Self::WindowPlane => 1,
            Self::WindowMesh => 2,
            Self::UiFill => 3,
        }
    }
}

/// A fragment shader the declarations name by its key, sent once per connection before its
/// first use. Its form is checked by [`crate::shader::check`]. Version 4.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DeclareShader {
    /// SHA-256 of `kokewm-shader-v1`, `abi` and `kind` (each a little-endian u32), then
    /// `spirv`.
    pub key: Vec<u8>,
    /// The ABI version (1).
    pub abi: u32,
    /// What it is for; `Err` holds a wire value this side does not know (or UNSPECIFIED), which
    /// the check refuses naming the key (m7-stage4-freeze 1.5's refusal table).
    pub kind: Result<ShaderKind, i32>,
    /// SPIR-V words, little-endian.
    pub spirv: Vec<u8>,
}

/// Why kokeWM's checks refused a shader. Version 4.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShaderRejection {
    /// Its form before the tools (version, capabilities, extensions, imports, execution modes,
    /// specialization constants, entry point, the type walk's caps).
    Form,
    /// `spirv-opt` or `spirv-val` refused it.
    Invalid,
    /// A loop, a branch back or a call is left after the unrolling.
    Loop,
    /// Past the instructions, samples or id bound.
    Limit,
    /// Its push block, bindings, input or output do not match the ABI.
    Interface,
    /// The checking child ran out of its time or memory.
    UnrollBudget,
    /// Making its pipeline ran out of the helper's time or memory.
    CompileBudget,
    /// The runtime SPIRV-Tools are not there.
    NoTools,
    /// The helper that makes its pipeline died.
    Driver,
    /// It was on trial when the device was lost or kokeWM went down.
    Quarantined,
}

/// kokeWM's checks refused a shader the host declared (kokeWM → host): an effect that names it
/// runs its fallback from its next start (or, after a hot reload, the shader it named before
/// while that one draws); a fill that names it draws transparent. Version 4.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShaderRejected {
    /// The `DeclareShader`'s key.
    pub key: Vec<u8>,
    /// Why.
    pub reason: ShaderRejection,
    /// The checker's words for why, at most [`crate::limits::MAX_SHADER_LOG_BYTES`] bytes.
    pub log: String,
}
