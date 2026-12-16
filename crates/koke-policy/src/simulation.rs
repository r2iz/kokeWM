// SPDX-License-Identifier: GPL-3.0-or-later
//! The simulations the policy declares and the rules that choose them, as koke-policy takes
//! their shape (version 4; m7-plan 4.5; m7-stage4-freeze 1.3, 1.7): a batch's
//! `DeclareSimulation` and `SetSimulationRules` commands are checked one by one
//! ([`check_declaration`], [`check_rules`]) and kept, with the batch's resets, in their order
//! ([`SimulationChange`]) for the app, which applies the batch (the set and its count of
//! [`MAX_SIMULATIONS`](crate::limits::MAX_SIMULATIONS), the references of the rules to
//! simulations and continuing effects) and runs the programs with koke-ir (their types, slots
//! and weighted cost are koke-ir's to check: the programs stay bytes here).
//!
//! | What | Refused (`DeclarationsRefused`, INVALID) when | Changed |
//! |---|---|---|
//! | the state | over [`MAX_SIMULATION_SLOTS`] f64 and i32 slots | |
//! | the mesh | none; not [`MESH_SLOTS`] position and velocity slots; a slot not an f64 one, or one twice | a velocity unit of 0 (absent) is 1 |
//! | the velocity unit | not finite, or below 0 | |
//! | the entries | init, step, grab or release left out | |
//! | a program | code over [`MAX_PROGRAM_BYTES`]; inputs over [`MAX_PROGRAM_INPUTS`]; an input not a simulation symbol or a config value; a config path not a number's or a bool's, or over [`MAX_NAME`] bytes | |
//! | the reach | NaN or infinite | clamped to 0..=[`MAX_REACH`] |
//! | `settle_ms` | | at most [`MAX_SETTLE_MS`] |
//! | the rules (whole) | over [`MAX_SIMULATION_RULES`]; an app id over [`MAX_NAME`] bytes; `enabled_by_config` a path kokeWM does not know, not a bool's, or over [`MAX_NAME`] bytes | |
//!
//! A `DeclareSimulation` without a body forgets its id (nothing else is read). A refused
//! declaration is told as kind SIMULATION at its place in the batch with its id; refused rules
//! as kind SIMULATION_RULE at the place of the rule that refused them.

use std::collections::BTreeSet;

use crate::check::MAX_NAME;
use crate::config_symbols::{self, ConfigKind};
use crate::contract::{
    DeclarationKind, DeclarationRefusal, DeclareSimulation, IrProgram, IrSymbol,
    RefusedDeclaration, SimulationBody, SimulationId, SimulationMesh, SimulationRule,
};
use crate::limits::{MAX_PROGRAM_BYTES, MAX_PROGRAM_INPUTS};
pub use crate::limits::{MAX_SIMULATION_RULES, MAX_SIMULATION_SLOTS};

/// The position slots of a mesh, and its velocity slots: x and y of 16 control points.
pub const MESH_SLOTS: usize = 32;

/// The farthest a control point leaves the rest rectangle, logical px (U3, J-6424).
pub const MAX_REACH: f32 = 2048.0;

/// The most sim time from release to rest, ms (and what an absent `settle_ms` means).
pub const MAX_SETTLE_MS: u32 = 3000;

/// One simulation command of a batch, by its place in the batch, or the batch's
/// `ResetDeclarations` (which forgets every simulation and the rules for the commands after
/// it).
#[derive(Clone, Debug, PartialEq)]
pub enum SimulationChange {
    /// `ResetDeclarations`.
    Reset,
    /// A `DeclareSimulation` of the right shape, as [`check_declaration`] took it.
    Declare {
        /// Its place in the batch.
        index: u32,
        /// The declaration.
        declare: Box<DeclareSimulation>,
    },
    /// A `DeclareSimulation` of a wrong shape: the app keeps the declaration of `id` before it.
    Refused {
        /// Its place in the batch.
        index: u32,
        /// The simulation it declared.
        id: SimulationId,
        /// Why.
        why: InvalidSimulation,
    },
    /// A `SetSimulationRules` of the right shape: the rules, whole.
    Rules {
        /// Its place in the batch.
        index: u32,
        /// The rules, in order.
        rules: Vec<SimulationRule>,
    },
    /// A `SetSimulationRules` of a wrong shape: the app keeps the rules before it.
    RulesRefused {
        /// Its place in the batch.
        index: u32,
        /// Why, and at which rule.
        why: RefusedRules,
    },
}

impl SimulationChange {
    /// The refusal as kokeWM tells the policy of it; `None` for a change taken.
    pub fn told(&self) -> Option<RefusedDeclaration> {
        let (kind, index, detail, declared_id) = match self {
            Self::Refused { index, id, why } => (
                DeclarationKind::Simulation,
                *index,
                why.to_string(),
                Some(id.0),
            ),
            Self::RulesRefused { why, .. } => (
                DeclarationKind::SimulationRule,
                why.rule,
                why.why.to_string(),
                None,
            ),
            Self::Reset | Self::Declare { .. } | Self::Rules { .. } => return None,
        };
        Some(RefusedDeclaration {
            kind,
            index,
            detail,
            reason: Some(DeclarationRefusal::Invalid),
            image: Vec::new(),
            slot: None,
            declared_id,
            shader: Vec::new(),
        })
    }
}

/// Why a simulation's shape is refused.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum InvalidSimulation {
    /// Over [`MAX_SIMULATION_SLOTS`] slots.
    #[error("{0} slots, over {MAX_SIMULATION_SLOTS}")]
    Slots(u64),
    /// No mesh.
    #[error("no mesh")]
    NoMesh,
    /// Not [`MESH_SLOTS`] slots of the mesh's positions or velocities.
    #[error("{count} {which} slots of the mesh, not {MESH_SLOTS}")]
    MeshSlots {
        /// `"position"` or `"velocity"`.
        which: &'static str,
        /// How many.
        count: usize,
    },
    /// A mesh slot that is not one of the state's f64 slots.
    #[error("the mesh's slot {0} is not one of the state's f64 slots")]
    MeshSlotNotF64(u32),
    /// A mesh slot twice.
    #[error("the mesh's slot {0} twice")]
    MeshSlotTwice(u32),
    /// A velocity unit not finite, or below 0.
    #[error("a velocity unit of {0}")]
    VelocityUnit(f64),
    /// A required entry left out.
    #[error("no {0} entry")]
    MissingEntry(&'static str),
    /// An entry's code over [`MAX_PROGRAM_BYTES`].
    #[error("a {entry} program of {bytes} bytes, over {MAX_PROGRAM_BYTES}")]
    ProgramTooLong {
        /// The entry.
        entry: &'static str,
        /// Its code's bytes.
        bytes: usize,
    },
    /// An entry's inputs over [`MAX_PROGRAM_INPUTS`].
    #[error("a {entry} program of {count} inputs, over {MAX_PROGRAM_INPUTS}")]
    Inputs {
        /// The entry.
        entry: &'static str,
        /// Its inputs.
        count: usize,
    },
    /// An entry reads what a simulation cannot.
    #[error("the {entry} program reads {symbol:?}")]
    NotASimulationInput {
        /// The entry.
        entry: &'static str,
        /// What it reads.
        symbol: IrSymbol,
    },
    /// A config path no declaration may name.
    #[error("no config value {0:?}")]
    UnknownConfig(String),
    /// A config path of another kind than a number's or a bool's.
    #[error("the config value {0:?} is of another kind")]
    ConfigOfAnotherKind(String),
    /// A config path over [`MAX_NAME`] bytes.
    #[error("a config path of {0} bytes, over {MAX_NAME}")]
    ConfigTooLong(usize),
    /// The reach is NaN or infinite.
    #[error("its reach is not finite")]
    ReachNotFinite,
}

/// Why a `SetSimulationRules` is refused whole, and at which rule.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("rule {rule}: {why}")]
pub struct RefusedRules {
    /// The place of the rule that refused them.
    pub rule: u32,
    /// Why.
    pub why: InvalidRule,
}

/// Why a simulation rule is refused.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum InvalidRule {
    /// Past [`MAX_SIMULATION_RULES`] rules.
    #[error("past {MAX_SIMULATION_RULES} rules")]
    TooMany,
    /// An app id over [`MAX_NAME`] bytes.
    #[error("an app id of {0} bytes, over {MAX_NAME}")]
    AppIdTooLong(usize),
    /// `enabled_by_config` names no config value.
    #[error("no config value {0:?}")]
    UnknownConfig(String),
    /// `enabled_by_config` names a config value that is not a bool.
    #[error("the config value {0:?} is not a bool")]
    NotABool(String),
    /// `enabled_by_config` over [`MAX_NAME`] bytes.
    #[error("a config path of {0} bytes, over {MAX_NAME}")]
    ConfigTooLong(usize),
}

/// `declare` as kokeWM takes its shape (the module's table): normalized, or why not.
pub fn check_declaration(
    declare: DeclareSimulation,
) -> Result<DeclareSimulation, InvalidSimulation> {
    let DeclareSimulation {
        id,
        body,
        default_package,
    } = declare;
    Ok(DeclareSimulation {
        id,
        body: body.map(body_of).transpose()?,
        default_package,
    })
}

fn body_of(body: SimulationBody) -> Result<SimulationBody, InvalidSimulation> {
    let slots = u64::from(body.f64_slots) + u64::from(body.i32_slots);
    if slots > MAX_SIMULATION_SLOTS as u64 {
        return Err(InvalidSimulation::Slots(slots));
    }
    let mesh = mesh_of(body.mesh.clone(), body.f64_slots)?;
    for required in ["init", "step", "grab", "release"] {
        if !body.entries().any(|(entry, _)| entry == required) {
            return Err(InvalidSimulation::MissingEntry(required));
        }
    }
    for (entry, program) in body.entries() {
        program_of(entry, program)?;
    }
    if !body.reach.is_finite() {
        return Err(InvalidSimulation::ReachNotFinite);
    }
    Ok(SimulationBody {
        mesh: Some(mesh),
        reach: body.reach.clamp(0.0, MAX_REACH),
        settle_ms: body.settle_ms.map(|ms| ms.min(MAX_SETTLE_MS)),
        ..body
    })
}

/// `mesh` of a state of `f64_slots` f64 slots, its velocity unit's absence read as 1.
fn mesh_of(
    mesh: Option<SimulationMesh>,
    f64_slots: u32,
) -> Result<SimulationMesh, InvalidSimulation> {
    let mesh = mesh.ok_or(InvalidSimulation::NoMesh)?;
    for (which, slots) in [("position", &mesh.position), ("velocity", &mesh.velocity)] {
        if slots.len() != MESH_SLOTS {
            return Err(InvalidSimulation::MeshSlots {
                which,
                count: slots.len(),
            });
        }
    }
    let mut seen = BTreeSet::new();
    for &slot in mesh.position.iter().chain(&mesh.velocity) {
        if slot >= f64_slots {
            return Err(InvalidSimulation::MeshSlotNotF64(slot));
        }
        if !seen.insert(slot) {
            return Err(InvalidSimulation::MeshSlotTwice(slot));
        }
    }
    let unit = mesh.velocity_unit;
    let velocity_unit = if unit == 0.0 {
        1.0
    } else if unit.is_finite() && unit > 0.0 {
        unit
    } else {
        return Err(InvalidSimulation::VelocityUnit(unit));
    };
    Ok(SimulationMesh {
        velocity_unit,
        ..mesh
    })
}

/// `program`, entry `entry`'s: within the caps, reading simulation symbols and config numbers
/// and bools alone.
fn program_of(entry: &'static str, program: &IrProgram) -> Result<(), InvalidSimulation> {
    if program.code.len() > MAX_PROGRAM_BYTES {
        return Err(InvalidSimulation::ProgramTooLong {
            entry,
            bytes: program.code.len(),
        });
    }
    if program.inputs.len() > MAX_PROGRAM_INPUTS {
        return Err(InvalidSimulation::Inputs {
            entry,
            count: program.inputs.len(),
        });
    }
    for symbol in &program.inputs {
        match symbol {
            IrSymbol::Simulation(_) => {}
            IrSymbol::Config(path) => {
                if path.len() > MAX_NAME {
                    return Err(InvalidSimulation::ConfigTooLong(path.len()));
                }
                match config_symbols::kind_of(path) {
                    None => return Err(InvalidSimulation::UnknownConfig(path.clone())),
                    Some(ConfigKind::Number | ConfigKind::Bool) => {}
                    Some(_) => return Err(InvalidSimulation::ConfigOfAnotherKind(path.clone())),
                }
            }
            other => {
                return Err(InvalidSimulation::NotASimulationInput {
                    entry,
                    symbol: other.clone(),
                });
            }
        }
    }
    Ok(())
}

/// `rules` as kokeWM takes them (the module's table), or why not (they are refused whole).
pub fn check_rules(rules: Vec<SimulationRule>) -> Result<Vec<SimulationRule>, RefusedRules> {
    if rules.len() > MAX_SIMULATION_RULES {
        return Err(RefusedRules {
            rule: u32::try_from(MAX_SIMULATION_RULES).unwrap_or(u32::MAX),
            why: InvalidRule::TooMany,
        });
    }
    for (at, rule) in rules.iter().enumerate() {
        rule_of(rule).map_err(|why| RefusedRules {
            rule: u32::try_from(at).unwrap_or(u32::MAX),
            why,
        })?;
    }
    Ok(rules)
}

fn rule_of(rule: &SimulationRule) -> Result<(), InvalidRule> {
    if let Some(m) = &rule.window_match
        && m.app_id.len() > MAX_NAME
    {
        return Err(InvalidRule::AppIdTooLong(m.app_id.len()));
    }
    let Some(path) = &rule.enabled_by_config else {
        return Ok(());
    };
    if path.len() > MAX_NAME {
        return Err(InvalidRule::ConfigTooLong(path.len()));
    }
    match config_symbols::kind_of(path) {
        None => Err(InvalidRule::UnknownConfig(path.clone())),
        Some(ConfigKind::Bool) => Ok(()),
        Some(_) => Err(InvalidRule::NotABool(path.clone())),
    }
}

#[cfg(test)]
mod tests;
