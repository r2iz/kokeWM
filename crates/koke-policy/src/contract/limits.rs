// SPDX-License-Identifier: GPL-3.0-or-later
//! The caps of version 4's declarations kokeWM announces at the handshake (m7-stage4-freeze
//! 1.7): a later kokeWM may raise them, never below version 4's first.

/// The caps of version 4's declarations kokeWM takes in a session (`Welcome`): a declaration
/// past one is refused. Version 4.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DeclarationLimits {
    /// The weighted cost of one effect program, in units (about an add each).
    pub effect_cost: u32,
    /// The user's effects that run at once; past them, an effect takes its fallback.
    pub concurrent_user_effects: u32,
    /// The effects declared at once.
    pub effects: u32,
    /// The bytes of one program's code.
    pub program_bytes: u32,
    /// The inputs of one program.
    pub program_inputs: u32,
    /// The weighted cost of a simulation's step program, in units.
    pub simulation_step_cost: u32,
    /// The weighted cost of each of a simulation's event programs, in units.
    pub simulation_event_cost: u32,
    /// The simulations declared at once.
    pub simulations: u32,
    /// The slots of one simulation's state.
    pub simulation_slots: u32,
    /// The rules of `SetSimulationRules`.
    pub simulation_rules: u32,
    /// The weighted cost of an overview mode's frame program, and of each driven value's
    /// target program, in units.
    pub overview_cost: u32,
    /// The weighted cost of an overview mode after its expansion, in units.
    pub overview_total_cost: u32,
    /// The overview modes declared at once.
    pub overview_modes: u32,
    /// The inputs of one overview mode.
    pub overview_inputs: u32,
    /// The bytes of one shader's SPIR-V words.
    pub shader_bytes: u32,
    /// The instructions of one shader after kokeWM's unrolling.
    pub shader_instructions: u32,
    /// The samples of one shader after kokeWM's unrolling.
    pub shader_samples: u32,
    /// The shaders a connection holds at once.
    pub shaders: u32,
    /// The bytes of the SPIR-V words a connection holds at once.
    pub shader_store_bytes: u32,
}
