// SPDX-License-Identifier: GPL-3.0-or-later
//! The caps of version 4's declarations this kokeWM takes and announces at the handshake
//! (`Welcome.declaration_limits`; m7-stage4-freeze 1.7: the effects', simulations', overview
//! modes' and shaders' rows). A later kokeWM may
//! raise them, never below these (version 4's first); a host bounds its declarations by what
//! it is told.

use crate::contract::DeclarationLimits;

/// The weighted cost of one effect program, in units (koke-ir checks it).
pub const MAX_EFFECT_COST: u32 = 4096;

/// The user's effects that run at once; past them, an effect takes its fallback (the app's).
pub const MAX_CONCURRENT_USER_EFFECTS: u32 = 8;

/// The effects the policy may declare at once (the app counts its set).
pub const MAX_EFFECTS: usize = 64;

/// The bytes of one program's code.
pub const MAX_PROGRAM_BYTES: usize = 64 * 1024;

/// The inputs of one program.
pub const MAX_PROGRAM_INPUTS: usize = 64;

/// The weighted cost of a simulation's step program, in units (koke-ir checks it).
pub const MAX_SIMULATION_STEP_COST: u32 = 4096;

/// The weighted cost of each of a simulation's event programs (init, grab, drag, release,
/// resize, scale, jump), in units (koke-ir checks it).
pub const MAX_SIMULATION_EVENT_COST: u32 = 8192;

/// The simulations the policy may declare at once (the app counts its set).
pub const MAX_SIMULATIONS: usize = 8;

/// The slots of one simulation's state, f64 and i32 together.
pub const MAX_SIMULATION_SLOTS: usize = 1024;

/// The rules of one `SetSimulationRules`.
pub const MAX_SIMULATION_RULES: usize = 256;

/// The weighted cost of an overview mode's frame program, and of each of its driven values'
/// target programs, in units (koke-ir checks it).
pub const MAX_OVERVIEW_COST: u32 = 8192;

/// The weighted cost of an overview mode after its expansion (each template's frame cost, 64
/// times for a `for_each` one, and its driven values' targets'), in units (the app sums it with
/// koke-ir's costs).
pub const MAX_OVERVIEW_TOTAL_COST: u32 = 65_536;

/// The overview modes the policy may declare at once (the app counts its set).
pub const MAX_OVERVIEW_MODES: usize = 16;

/// The inputs of one overview mode.
pub const MAX_OVERVIEW_INPUTS: usize = 64;

/// The bytes of one shader's SPIR-V words (`DeclareShader.spirv`; m7-stage4-freeze 1.7).
pub const MAX_SHADER_BYTES: usize = 960 * 1024;

/// The instructions of one shader after kokeWM's unrolling (R2S; the checker's).
pub const MAX_SHADER_INSTRUCTIONS: u32 = 4096;

/// The samples of one shader after kokeWM's unrolling (the checker's).
pub const MAX_SHADER_SAMPLES: u32 = 16;

/// The shaders a connection holds at once: those its current declarations name, those declared
/// since the reset before and those being checked (the app counts its store: `BUDGET`;
/// m7-stage4-freeze 1.5, 2026-11-16's A2).
pub const MAX_SHADERS: usize = 64;

/// The bytes of the SPIR-V words a connection holds at once (the app's: `BUDGET`).
pub const MAX_SHADER_STORE_BYTES: usize = 16 * 1024 * 1024;

/// The bytes of a shader's key (SHA-256).
pub const SHADER_KEY_BYTES: usize = 32;

/// The shader ABI this kokeWM speaks (m7-plan 4.7's ABI v1).
pub const SHADER_ABI: u32 = 1;

/// The user values of a plane effect's shader (`p[4]`): static params and `SHADER_PARAM`
/// outputs together.
pub const MAX_PLANE_SHADER_PARAMS: usize = 16;

/// The user values of a mesh effect's shader (`p0`): static params and `SHADER_PARAM`
/// outputs together (the app checks it, knowing the shader's kind by its key).
pub const MAX_MESH_SHADER_PARAMS: usize = 4;

/// The user values of a UI shader fill (`p[4]` of the UI fill ABI v1).
pub const MAX_UI_FILL_PARAMS: usize = 16;

/// The bytes of `ShaderRejected.log`.
pub const MAX_SHADER_LOG_BYTES: usize = 4096;

/// The caps a `Welcome` of version 4 announces.
pub fn announced() -> DeclarationLimits {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    DeclarationLimits {
        effect_cost: MAX_EFFECT_COST,
        concurrent_user_effects: MAX_CONCURRENT_USER_EFFECTS,
        effects: count(MAX_EFFECTS),
        program_bytes: count(MAX_PROGRAM_BYTES),
        program_inputs: count(MAX_PROGRAM_INPUTS),
        simulation_step_cost: MAX_SIMULATION_STEP_COST,
        simulation_event_cost: MAX_SIMULATION_EVENT_COST,
        simulations: count(MAX_SIMULATIONS),
        simulation_slots: count(MAX_SIMULATION_SLOTS),
        simulation_rules: count(MAX_SIMULATION_RULES),
        overview_cost: MAX_OVERVIEW_COST,
        overview_total_cost: MAX_OVERVIEW_TOTAL_COST,
        overview_modes: count(MAX_OVERVIEW_MODES),
        overview_inputs: count(MAX_OVERVIEW_INPUTS),
        shader_bytes: count(MAX_SHADER_BYTES),
        shader_instructions: MAX_SHADER_INSTRUCTIONS,
        shader_samples: MAX_SHADER_SAMPLES,
        shaders: count(MAX_SHADERS),
        shader_store_bytes: count(MAX_SHADER_STORE_BYTES),
    }
}

#[cfg(test)]
mod tests {
    use super::announced;
    use crate::contract::DeclarationLimits;

    /// m7-stage4-freeze 1.7's effects', simulations' and overview modes' rows, as version 4's first kokeWM
    /// announces them.
    #[test]
    fn the_caps_announced_are_the_freeze_table_s() {
        assert_eq!(
            announced(),
            DeclarationLimits {
                effect_cost: 4096,
                concurrent_user_effects: 8,
                effects: 64,
                program_bytes: 65_536,
                program_inputs: 64,
                simulation_step_cost: 4096,
                simulation_event_cost: 8192,
                simulations: 8,
                simulation_slots: 1024,
                simulation_rules: 256,
                overview_cost: 8192,
                overview_total_cost: 65_536,
                overview_modes: 16,
                overview_inputs: 64,
                shader_bytes: 983_040,
                shader_instructions: 4096,
                shader_samples: 16,
                shaders: 64,
                shader_store_bytes: 16_777_216,
            }
        );
    }
}
