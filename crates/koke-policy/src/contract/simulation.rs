// SPDX-License-Identifier: GPL-3.0-or-later
//! Simulations the policy declares and kokeWM runs while a window moves (version 4; ADR-032
//! decision 14, m7-plan 4.5, m7-stage4-freeze 1.3): the policy (C#) declares each simulation
//! once as programs of kokeWM's intermediate form (KIR1, bytes here) over a state of f64 and
//! i32 slots, with where its mesh is in that state; kokeWM steps it on its own 1/240 s grid
//! and draws the mesh. Rules choose, per window, a simulation, a continuing effect or nothing.

use super::animation::WindowMatch;
use super::effect::{EffectId, IrProgram};

/// Identifies a simulation the policy declared; the policy numbers them.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SimulationId(pub u32);

/// Where the mesh is in a simulation's state: the 16 control points of a bicubic Bézier patch,
/// row by row, each an f64 slot for x and one for y, and their velocities' slots.
#[derive(Clone, Debug, PartialEq)]
pub struct SimulationMesh {
    /// 32 slots: x0, y0, x1, y1, ...
    pub position: Vec<u32>,
    /// 32 slots, in the same order.
    pub velocity: Vec<u32>,
    /// Logical px/s per unit of a velocity slot; 0 (the wire's absence): 1.
    pub velocity_unit: f64,
}

/// The inputs a simulation's entries read.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum SimulationSymbol {
    /// The rest rectangle's left edge, global logical px.
    RestLeft,
    /// Its top edge.
    RestTop,
    /// Its right edge.
    RestRight,
    /// Its bottom edge.
    RestBottom,
    /// The grab point, global logical px.
    AnchorX,
    /// The grab point, global logical px.
    AnchorY,
    /// The pointer, global logical px.
    PointerX,
    /// The pointer, global logical px.
    PointerY,
    /// The pointer's velocity, px/s.
    PointerVelocityX,
    /// The pointer's velocity, px/s.
    PointerVelocityY,
    /// The step, s (1/240).
    Dt,
    /// The output's scale.
    Scale,
}

/// A simulation's declaration: its state, its mesh, its entries and its bounds.
#[derive(Clone, Debug, PartialEq)]
pub struct SimulationBody {
    /// The state's f64 slots (they come first).
    pub f64_slots: u32,
    /// The state's i32 slots (after the f64 ones).
    pub i32_slots: u32,
    /// Where the mesh is; `None` is refused.
    pub mesh: Option<SimulationMesh>,
    /// Sets the state up on the rest rectangle (required).
    pub init: Option<IrProgram>,
    /// One 1/240 s step (required).
    pub step: Option<IrProgram>,
    /// The window is grabbed (required).
    pub grab: Option<IrProgram>,
    /// The grabbed window follows the pointer; `None`: kokeWM only updates the inputs.
    pub drag: Option<IrProgram>,
    /// The window is let go (required).
    pub release: Option<IrProgram>,
    /// The rest rectangle changed size; `None`: kokeWM only updates the inputs.
    pub resize: Option<IrProgram>,
    /// The output's scale changed; `None`: kokeWM only updates the inputs.
    pub scale: Option<IrProgram>,
    /// A forced rest after a jump of the simulation clock or a catch-up past kokeWM's step cap
    /// or CPU budget, on the state as it is; `None`: kokeWM runs `init` again.
    pub jump: Option<IrProgram>,
    /// How far control points may leave the rest rectangle, logical px.
    pub reach: f32,
    /// The most sim time from release to rest, ms; `None`: the most kokeWM allows.
    pub settle_ms: Option<u32>,
}

impl SimulationBody {
    /// Each entry the body has, by its name in the contract, in the contract's order.
    pub fn entries(&self) -> impl Iterator<Item = (&'static str, &IrProgram)> {
        [
            ("init", &self.init),
            ("step", &self.step),
            ("grab", &self.grab),
            ("drag", &self.drag),
            ("release", &self.release),
            ("resize", &self.resize),
            ("scale", &self.scale),
            ("jump", &self.jump),
        ]
        .into_iter()
        .filter_map(|(name, program)| program.as_ref().map(|p| (name, p)))
    }
}

/// One simulation, whole: another of the same id replaces it.
#[derive(Clone, Debug, PartialEq)]
pub struct DeclareSimulation {
    /// Its id.
    pub id: SimulationId,
    /// `None`: the id is forgotten (windows that use it rest).
    pub body: Option<SimulationBody>,
    /// The default package's.
    pub default_package: bool,
}

/// What a rule has a window do while it is moved or resized.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SimulationChoice {
    /// This simulation.
    Simulation(SimulationId),
    /// This continuing effect (its kinds hold MOVE).
    Effect(EffectId),
    /// Nothing: later rules do not match.
    None,
}

/// A rule of what a window does while it is moved or resized: the first that matches holds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SimulationRule {
    /// To which windows; `None`: every window.
    pub window_match: Option<WindowMatch>,
    /// What they do.
    pub choice: SimulationChoice,
    /// A config.toml bool by its path: while it reads false, the rule is skipped; `None`
    /// (the wire's empty string): always on.
    pub enabled_by_config: Option<String>,
}
